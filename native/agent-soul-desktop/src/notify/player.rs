//! 音频内存缓存与系统播放。
//!
//! - 缓存：按 `/api/notify/...` 路径缓存原始 WAV，LRU 淘汰，重复播放不再下载。
//!   ★ 不另做磁盘缓存：内核已把合成结果与常用语音库持久化在本机数据目录，
//!     客户端与内核同机，再落一份只会多一份含用户文字的语音副本。
//! - 播放：Windows 用 winmm `PlaySoundW(SND_MEMORY | SND_ASYNC | SND_NODEFAULT)`；其他平台为空实现。

use std::collections::HashMap;
use std::sync::Arc;

struct CacheEntry {
    bytes: Arc<Vec<u8>>,
    last_used: u64,
}

/// 按路径缓存的音频（LRU，条目数与总字节双上限）。
pub struct AudioCache {
    entries: HashMap<String, CacheEntry>,
    total_bytes: usize,
    tick: u64,
    max_entries: usize,
    max_bytes: usize,
}

impl AudioCache {
    pub fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            entries: HashMap::new(),
            total_bytes: 0,
            tick: 0,
            max_entries,
            max_bytes,
        }
    }

    pub fn get(&mut self, key: &str) -> Option<Arc<Vec<u8>>> {
        self.tick += 1;
        let tick = self.tick;
        self.entries.get_mut(key).map(|e| {
            e.last_used = tick;
            Arc::clone(&e.bytes)
        })
    }

    /// 放入缓存；单条超过总上限时不缓存，返回 `false`。
    pub fn insert(&mut self, key: String, bytes: Arc<Vec<u8>>) -> bool {
        if self.max_entries == 0 || bytes.len() > self.max_bytes {
            return false;
        }
        self.tick += 1;
        let len = bytes.len();
        if let Some(old) = self.entries.insert(
            key,
            CacheEntry {
                bytes,
                last_used: self.tick,
            },
        ) {
            self.total_bytes -= old.bytes.len();
        }
        self.total_bytes += len;
        self.evict();
        true
    }

    fn evict(&mut self) {
        while self.entries.len() > self.max_entries || self.total_bytes > self.max_bytes {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            if let Some(e) = self.entries.remove(&oldest) {
                self.total_bytes -= e.bytes.len();
            }
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    #[allow(dead_code)]
    pub fn contains(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }
}

/// 播放后端：正式运行用系统播放；单元测试用 `Capture` 收集要播的 WAV，不出声。
#[derive(Clone)]
pub enum PlaybackBackend {
    System,
    #[cfg_attr(not(test), allow(dead_code))]
    Capture(std::sync::mpsc::Sender<Vec<u8>>),
}

impl PlaybackBackend {
    pub fn play(&self, wav: Vec<u8>) -> Result<(), String> {
        match self {
            Self::System => system_play(wav),
            Self::Capture(tx) => tx
                .send(wav)
                .map_err(|_| "测试播放通道已关闭".to_string()),
        }
    }

    pub fn stop(&self) {
        if matches!(self, Self::System) {
            system_stop();
        }
    }
}

/// ★ `SND_ASYNC` 配合 `SND_MEMORY` 时，系统在整个播放期间直接读这块内存，不做拷贝。
///   所以缓冲放在静态槽里，活到下一次播放替换它为止；另多留上一块，
///   即使系统停止旧声音稍有延迟，也不会读到已释放的内存。
#[cfg(windows)]
struct PlaybackSlots {
    current: Option<Box<[u8]>>,
    previous: Option<Box<[u8]>>,
}

#[cfg(windows)]
static PLAYBACK_SLOTS: std::sync::Mutex<PlaybackSlots> = std::sync::Mutex::new(PlaybackSlots {
    current: None,
    previous: None,
});

#[cfg(windows)]
fn system_play(wav: Vec<u8>) -> Result<(), String> {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

    if wav.is_empty() {
        return Err("没有可播放的音频数据".to_string());
    }
    let buf: Box<[u8]> = wav.into_boxed_slice();
    let mut slots = PLAYBACK_SLOTS.lock().unwrap_or_else(|p| p.into_inner());
    // SAFETY: 第一次调用传空指针，同步停止本进程当前的 PlaySound 声音；
    // 第二次调用的指针指向 `buf` 的堆内存，`buf` 随后移入静态槽（移动 Box 不移动堆内存），
    // 至少保留到再下一次播放，覆盖异步播放读取这块内存的整个时段。
    let ok = unsafe {
        PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
        PlaySoundW(
            buf.as_ptr() as *const u16,
            std::ptr::null_mut(),
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        )
    };
    slots.previous = slots.current.take();
    slots.current = Some(buf);
    if ok == 0 {
        Err("系统播放失败：PlaySoundW 无法播放该 WAV（可能没有可用的音频输出设备）".to_string())
    } else {
        Ok(())
    }
}

#[cfg(windows)]
fn system_stop() {
    use windows_sys::Win32::Media::Audio::PlaySoundW;
    let _slots = PLAYBACK_SLOTS.lock().unwrap_or_else(|p| p.into_inner());
    // SAFETY: 空指针表示停止本进程当前的 PlaySound 声音，不访问任何缓冲。
    unsafe {
        PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
    }
}

#[cfg(not(windows))]
fn system_play(_wav: Vec<u8>) -> Result<(), String> {
    Err("当前平台暂不支持本地播放提示音".to_string())
}

#[cfg(not(windows))]
fn system_stop() {}
