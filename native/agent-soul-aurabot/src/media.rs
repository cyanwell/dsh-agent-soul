//! 媒体表达、画作图库、群生图分权冷却、大图防 ECONNRESET 发图管线与表情包索引。
//!
//! 无损移植自：
//! - `src/aurabot/src/features/paintings.js`（`jpg/gif/webp/png` 格式识别与落盘）；
//! - `src/aurabot/src/modules/imagegen/index.js`（群生图分权冷却 + `>1MB` 优先 `file:///` 路径发图，失败且 `<=1400KB` 才回落 `base64://`）；
//! - 表情包索引与检索骨架。

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use chrono::{DateTime, Local};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::chat::hub::{ChatKind, ChatTarget};
use crate::config::AurabotConfig;
use crate::onebot::{now_millis, OneBotSegment};

/// SnowLuma OneBot HTTP 单体请求上限 2MB（base64 膨胀 1.33x，超过 1MB 原图必须优先走 `file:///`）。
pub const BASE64_SAFE_MAX_BYTES: usize = 1024 * 1024;

/// `file:///` 失败时允许回落 `base64://` 的体积硬上限（1400 KB），超大禁止硬塞避免触发网关 `ECONNRESET`。
pub const BASE64_FALLBACK_MAX_BYTES: usize = 1400 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageFormatInfo {
    pub ext: &'static str,
    pub mime: &'static str,
}

/// 通过文件魔数识别常见图片格式（`jpg` / `gif` / `webp` / `png`）。
pub fn detect_image_format(buf: &[u8]) -> ImageFormatInfo {
    if buf.len() >= 3 && buf[0] == 0xFF && buf[1] == 0xD8 && buf[2] == 0xFF {
        return ImageFormatInfo {
            ext: "jpg",
            mime: "image/jpeg",
        };
    }
    if buf.len() >= 6 && (&buf[..6] == b"GIF87a" || &buf[..6] == b"GIF89a") {
        return ImageFormatInfo {
            ext: "gif",
            mime: "image/gif",
        };
    }
    if buf.len() >= 12 && &buf[..4] == b"RIFF" && &buf[8..12] == b"WEBP" {
        return ImageFormatInfo {
            ext: "webp",
            mime: "image/webp",
        };
    }
    ImageFormatInfo {
        ext: "png",
        mime: "image/png",
    }
}

/// 将本机文件路径转为标准 `file:///` URL（跨平台兼容 Windows 盘符与 POSIX 路径）。
pub fn path_to_file_url(path: &Path) -> String {
    if let Ok(u) = Url::from_file_path(path) {
        return u.to_string();
    }
    // 兜底：当路径在非本机风格下（例如测试中传入 Windows 绝对路径）手工规范化
    let raw = path.to_string_lossy().replace('\\', "/");
    if raw.starts_with('/') {
        format!("file://{raw}")
    } else {
        format!("file:///{raw}")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PaintingMeta {
    pub file: String,
    pub bytes: u64,
    pub prompt: String,
    pub at_ms: u64,
}

/// 画作落盘与安全索引管理（对应 `features/paintings.js`）。
pub struct PaintingStore {
    dir: PathBuf,
}

impl PaintingStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 校验纯文件名安全，阻断 `../` 路径穿越与非法后缀。
    pub fn safe_name(file: &str) -> Option<String> {
        let name = file.trim();
        if name.is_empty()
            || name.contains('\0')
            || name.contains('/')
            || name.contains('\\')
            || name.contains("..")
        {
            return None;
        }
        let ext = Path::new(name)
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.to_ascii_lowercase())?;
        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") {
            Some(name.to_string())
        } else {
            None
        }
    }

    /// 将图片字节流按识别格式（`jpg/gif/webp/png`）落盘，返回完整绝对路径。
    pub fn save_painting(&self, buf: &[u8], prompt: &str) -> Result<PathBuf, std::io::Error> {
        fs::create_dir_all(&self.dir)?;
        let now: DateTime<Local> = Local::now();
        let stamp = now.format("%Y%m%d-%H%M%S");
        let slug: String = if prompt.trim().is_empty() {
            "图".to_string()
        } else {
            prompt
                .trim()
                .chars()
                .map(|c| {
                    if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                        || c.is_whitespace()
                    {
                        '-'
                    } else {
                        c
                    }
                })
                .take(20)
                .collect()
        };
        let fmt = detect_image_format(buf);
        let mut candidate = self.dir.join(format!("{stamp}-{slug}.{}", fmt.ext));
        let mut idx = 1u32;
        while candidate.exists() {
            candidate = self.dir.join(format!("{stamp}-{slug}-{idx}.{}", fmt.ext));
            idx += 1;
        }
        fs::write(&candidate, buf)?;
        Ok(candidate)
    }

    /// 列出最近画作（数量钳制在 `1..=50`）。
    pub fn list_paintings(&self, limit: usize) -> Vec<PaintingMeta> {
        let cap = limit.clamp(1, 50);
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut items = Vec::new();
        for entry in entries.flatten() {
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if Self::safe_name(&file_name).is_none() {
                continue;
            }
            if let Ok(meta) = entry.metadata() {
                if !meta.is_file() {
                    continue;
                }
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                let prompt = extract_prompt_from_filename(&file_name);
                items.push(PaintingMeta {
                    file: file_name,
                    bytes: meta.len(),
                    prompt,
                    at_ms: mtime,
                });
            }
        }
        items.sort_by(|a, b| b.at_ms.cmp(&a.at_ms));
        items.truncate(cap);
        items
    }

    pub fn remove_painting(&self, file: &str) -> Result<bool, std::io::Error> {
        let Some(safe) = Self::safe_name(file) else {
            return Ok(false);
        };
        let full = self.dir.join(safe);
        if !full.exists() {
            return Ok(false);
        }
        fs::remove_file(full)?;
        Ok(true)
    }
}

fn extract_prompt_from_filename(file: &str) -> String {
    let stem = Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file);
    let parts: Vec<&str> = stem.splitn(3, '-').collect();
    if parts.len() == 3 && parts[0].len() == 8 && parts[1].len() == 6 {
        parts[2].to_string()
    } else {
        stem.to_string()
    }
}

/// ── 群生图分权冷却控制器 ──

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DrawPermission {
    pub allowed: bool,
    pub is_owner_turn: bool,
    pub remain_sec: u64,
    pub message: String,
}

/// 管理群聊非主人请求的生图冷却锁（主人 `turn_has_owner == true` 永免冷却）。
#[derive(Default)]
pub struct GroupDrawCooldownGuard {
    last_non_owner_draw: Mutex<HashMap<String, u64>>,
}

impl GroupDrawCooldownGuard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn check_draw_permission(
        &self,
        cfg: &AurabotConfig,
        chat: &ChatTarget,
        turn_has_owner: bool,
        now_ms: u64,
    ) -> DrawPermission {
        if cfg.image_gen.owner_only {
            return if turn_has_owner {
                DrawPermission {
                    allowed: true,
                    is_owner_turn: true,
                    remain_sec: 0,
                    message: String::new(),
                }
            } else {
                DrawPermission {
                    allowed: false,
                    is_owner_turn: false,
                    remain_sec: 0,
                    message: "画图只给主人画哦".to_string(),
                }
            };
        }

        // 主人在私聊或群聊混发回合中永远免冷却
        if turn_has_owner {
            return DrawPermission {
                allowed: true,
                is_owner_turn: true,
                remain_sec: 0,
                message: String::new(),
            };
        }

        let cd_sec = cfg.image_gen.group_cooldown_sec;
        if chat.kind == ChatKind::Group && cd_sec > 0 {
            let guard = self.last_non_owner_draw.lock();
            if let Some(&last_at) = guard.get(&chat.chat_id) {
                let elapsed = now_ms.saturating_sub(last_at);
                let cd_ms = cd_sec * 1000;
                if elapsed < cd_ms {
                    let remain_sec = (cd_ms - elapsed).div_ceil(1000);
                    return DrawPermission {
                        allowed: false,
                        is_owner_turn: false,
                        remain_sec,
                        message: format!(
                            "群里刚画过图啦，画笔还要冷却 {remain_sec} 秒（主人让我画不限）～用你自己的语气告诉对方歇几分钟再画吧"
                        ),
                    };
                }
            }
        }

        DrawPermission {
            allowed: true,
            is_owner_turn: false,
            remain_sec: 0,
            message: String::new(),
        }
    }

    pub fn record_non_owner_draw(&self, chat: &ChatTarget, is_owner_turn: bool, now_ms: u64) {
        if !is_owner_turn && chat.kind == ChatKind::Group {
            self.last_non_owner_draw
                .lock()
                .insert(chat.chat_id.clone(), now_ms);
        }
    }
}

/// ── 高清大图防 ECONNRESET 发图管线 ──
///
/// 规则（与 `src/aurabot/src/modules/imagegen/index.js` `sendImageBuffer` 逐条一致）：
/// 1. 若有本机存盘路径且 `buf.len() > 1MB`：优先走 `file:///` 本地路径发图；
/// 2. 若 `file:///` 成功直接返回 `true`；
/// 3. 若 `file:///` 失败且 `buf.len() > 1400KB`：绝不回落 `base64://`，返回 `false`；
/// 4. 否则发 `base64://`，若仍失败且此前未试过 `file:///` 且有存盘路径，再补试一次 `file:///`。
pub async fn send_image_buffer<F, Fut>(
    chat_id: &str,
    buf: &[u8],
    saved_path: Option<&Path>,
    label: &str,
    mut send_segments: F,
) -> bool
where
    F: FnMut(&str, Vec<OneBotSegment>, &str) -> Fut,
    Fut: Future<Output = bool>,
{
    let can_use_local = saved_path.is_some();
    let use_file_first = can_use_local && buf.len() > BASE64_SAFE_MAX_BYTES;

    if use_file_first {
        let file_url = path_to_file_url(saved_path.unwrap());
        let sent_by_file = send_segments(chat_id, vec![OneBotSegment::image(file_url)], label).await;
        if sent_by_file {
            return true;
        }
        if buf.len() > BASE64_FALLBACK_MAX_BYTES {
            return false;
        }
    }

    let b64_file = format!("base64://{}", B64.encode(buf));
    let sent_by_b64 = send_segments(chat_id, vec![OneBotSegment::image(b64_file)], label).await;
    if sent_by_b64 {
        return true;
    }

    if let Some(p) = saved_path {
        if !use_file_first {
            let file_url = path_to_file_url(p);
            return send_segments(chat_id, vec![OneBotSegment::image(file_url)], label).await;
        }
    }

    false
}

/// ── 表情包索引与检索骨架 ──

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StickerEntry {
    pub id: String,
    pub name: String,
    pub tags: Vec<String>,
    pub file_path: String,
    pub use_count: u64,
    pub added_at_ms: u64,
}

#[derive(Debug, Default)]
pub struct StickerIndex {
    entries: Vec<StickerEntry>,
    max_library: usize,
}

impl StickerIndex {
    pub fn new(max_library: usize) -> Self {
        Self {
            entries: Vec::new(),
            max_library: max_library.clamp(20, 2000),
        }
    }

    pub fn add(&mut self, mut entry: StickerEntry) {
        if entry.added_at_ms == 0 {
            entry.added_at_ms = now_millis();
        }
        if let Some(existing) = self.entries.iter_mut().find(|e| e.id == entry.id) {
            *existing = entry;
            return;
        }
        if self.entries.len() >= self.max_library {
            // 淘汰最少使用且最早加入的一张
            if let Some((idx, _)) = self
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, e)| (e.use_count, e.added_at_ms))
            {
                self.entries.remove(idx);
            }
        }
        self.entries.push(entry);
    }

    /// 按标签或名称精准/模糊检索最匹配的表情包。
    pub fn search(&self, query: &str, limit: usize) -> Vec<StickerEntry> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.entries.iter().take(limit).cloned().collect();
        }
        let mut scored: Vec<(u32, &StickerEntry)> = self
            .entries
            .iter()
            .filter_map(|e| {
                let mut score = 0u32;
                let name_l = e.name.to_ascii_lowercase();
                if name_l == q {
                    score += 100;
                } else if name_l.contains(&q) {
                    score += 50;
                }
                for t in &e.tags {
                    let tl = t.to_ascii_lowercase();
                    if tl == q {
                        score += 80;
                    } else if tl.contains(&q) {
                        score += 30;
                    }
                }
                (score > 0).then_some((score, e))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.use_count.cmp(&a.1.use_count)));
        scored
            .into_iter()
            .take(limit)
            .map(|(_, e)| e.clone())
            .collect()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}
