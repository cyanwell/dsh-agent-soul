//! Windows 原生三层桌面状态轻量采集器（零新增 crate 依赖，源头隐私脱敏）。
//!
//! 为独立桌宠「宿主静默 P3 休闲感知」提供高信噪比、低成本的桌面结构化事实：
//! 1. **主视焦层**：前台聚焦进程与场景粗分类（自动跳过桌宠自身与系统壳层，源头脱敏私聊/密码/办公文档标题）；
//! 2. **副屏/分屏可见层**：最多提取 1 个非最小化的次要大内容窗口（如主屏画画 + 副屏挂 B 站）；
//! 3. **交互节律层**：键鼠空闲秒数（`GetLastInputInfo`）与全屏态（`SHQueryUserNotificationState` + 覆屏兜底）。
//!
//! 严格遵守隐私边界：不录屏、不截帧、不记录按键、不外传聊天对象/密码/工作代码文件名。

use serde::{Deserialize, Serialize};

/// 经本地脱敏与粗分类后的单个窗口摘要
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopWindowBrief {
    /// 粗场景分类：`game` | `video` | `music` | `creative` | `work` | `chat` | `privacy` | `browser` | `other`
    pub category: String,
    /// 可执行文件名（小写，不含路径，隐私类固定为 `"privacy"`）
    pub process_name: String,
    /// 给模型与界面展示的友好应用/游戏名（如 `"绘画/创作中"`、`"Steam 游戏 · Elden Ring"`、`"哔哩哔哩"`）
    pub app_label: String,
    /// 经过隐私脱敏的安全标题（仅对 `video`/`music`/`game` 等公开休闲内容保留干净标题；`work`/`chat`/`privacy` 一律为空）
    pub safe_title: String,
    /// 识别出的公开内容平台：`bilibili` | `youtube` | `music_app` | `steam` | `local_player` | `""`
    pub platform: String,
    /// 进程 ID（仅供后端同窗归并，不外传模型）
    pub pid: u32,
}

/// Rust 桌宠侧定期上报给 Soul 后端的脱敏桌面快照
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesktopContextSample {
    /// 前台主视焦（若当前聚焦在桌宠自己或系统任务栏上，则可能为 `None`）
    pub primary: Option<DesktopWindowBrief>,
    /// 副屏/分屏次要可见大内容窗口（仅保留 `video`/`music`/`game`/`creative`）
    pub secondary: Option<DesktopWindowBrief>,
    /// 后台公开影音窗口线索（含最小化，仅保留 `bilibili`/`youtube`/`web_video`/`web_music`，绝不收录普通网页）
    #[serde(default)]
    pub media_windows: Vec<DesktopWindowBrief>,
    /// 距上次键鼠输入的空闲秒数
    pub idle_sec: u32,
    /// 当前是否存在全屏应用（D3D 全屏游戏 / 全屏演示 / 浏览器全屏视频）
    pub is_fullscreen: bool,
    /// 采样时间戳（Unix 毫秒）
    pub sampled_at_ms: u64,
}

fn strip_browser_suffix(title: &str) -> String {
    let mut s = title.trim().to_string();
    const SUFFIXES: &[&str] = &[
        " - Google Chrome",
        " - Microsoft​ Edge",
        " - Microsoft Edge",
        " — Mozilla Firefox",
        " - Mozilla Firefox",
        " - Brave",
        " - Opera",
        " - Vivaldi",
        " - Arc",
        " - 360极速浏览器",
        " - QQ浏览器",
    ];
    for suf in SUFFIXES {
        if let Some(stripped) = s.strip_suffix(suf) {
            s = stripped.trim().to_string();
            break;
        }
    }
    // 去掉 Edge 等可能附加的“以及另外 N 个页面 - 个人”尾巴
    for marker in [" 和另外 ", " 以及另外 ", " and ", " - 个人", " - Personal", " - Work"] {
        if let Some(idx) = s.rfind(marker) {
            if idx > 4 {
                s.truncate(idx);
                s = s.trim().to_string();
            }
        }
    }
    clip_chars(&s, 120)
}

fn clip_chars(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    trimmed.chars().take(max_chars).collect()
}

fn extract_steam_game_name(exe_path: &str) -> Option<String> {
    let norm = exe_path.replace('/', "\\");
    let lower = norm.to_ascii_lowercase();
    let needle = "\\steamapps\\common\\";
    let idx = lower.find(needle)?;
    let rest = &norm[idx + needle.len()..];
    let folder = rest.split('\\').next()?.trim();
    if folder.is_empty() {
        return None;
    }
    // 过滤 Steam 自身辅助运行时
    let fl = folder.to_ascii_lowercase();
    if fl.contains("steamworks") || fl.contains("proton") || fl.contains("runtime") || fl == "wallpaper_engine" {
        return None;
    }
    Some(clip_chars(folder, 48))
}

fn is_browser_process(proc_lower: &str) -> bool {
    matches!(
        proc_lower,
        "chrome.exe"
            | "msedge.exe"
            | "firefox.exe"
            | "brave.exe"
            | "opera.exe"
            | "vivaldi.exe"
            | "arc.exe"
            | "360chrome.exe"
            | "360chromex.exe"
            | "qqbrowser.exe"
            | "quark.exe"
            | "waterfox.exe"
            | "zen.exe"
    )
}

fn is_shell_or_self(proc_lower: &str, pid: u32, self_pid: u32) -> bool {
    if pid == 0 || pid == self_pid {
        return true;
    }
    matches!(
        proc_lower,
        "agentsoulnative.exe"
            | "explorer.exe"
            | "shellexperiencehost.exe"
            | "startmenuexperiencehost.exe"
            | "searchhost.exe"
            | "searchapp.exe"
            | "lockapp.exe"
            | "dwm.exe"
            | "textinputhost.exe"
            | "applicationframehost.exe"
            | "taskmgr.exe"
    )
}

/// 纯函数：将原始进程名、路径、窗口标题分类并执行源头隐私脱敏。
pub fn classify_window(
    proc_name: &str,
    exe_path: &str,
    raw_title: &str,
    pid: u32,
    is_d3d_fullscreen: bool,
) -> DesktopWindowBrief {
    let proc_lower = proc_name.trim().to_ascii_lowercase();
    let title_trim = raw_title.trim();
    let title_lower = title_trim.to_ascii_lowercase();

    // 1. 最高优先级：隐私/支付/无痕窗口，源头抹除一切细节
    let is_privacy_proc = matches!(
        proc_lower.as_str(),
        "keepass.exe"
            | "keepassxc.exe"
            | "1password.exe"
            | "bitwarden.exe"
            | "enpass.exe"
            | "lastpass.exe"
            | "alipay.exe"
    );
    let is_privacy_title = title_lower.contains("inprivate")
        || title_lower.contains("incognito")
        || title_lower.contains("private browsing")
        || title_trim.contains("无痕")
        || title_trim.contains("无痕浏览")
        || title_trim.contains("隐私浏览")
        || title_trim.contains("隐私模式")
        || title_trim.contains("网银")
        || title_trim.contains("网上银行")
        || title_trim.contains("收银台")
        || title_trim.contains("支付宝")
        || title_trim.contains("微信支付")
        || title_lower.contains("password")
        || title_lower.contains("1password")
        || title_lower.contains("bitwarden");
    if is_privacy_proc || is_privacy_title {
        return DesktopWindowBrief {
            category: "privacy".to_string(),
            process_name: "privacy".to_string(),
            app_label: "隐私应用".to_string(),
            safe_title: String::new(),
            platform: String::new(),
            pid,
        };
    }

    // 2. 聊天通讯软件：绝不透传私聊对象或群名
    if matches!(
        proc_lower.as_str(),
        "wechat.exe"
            | "weixin.exe"
            | "qq.exe"
            | "qqnt.exe"
            | "tim.exe"
            | "telegram.exe"
            | "discord.exe"
            | "dingtalk.exe"
            | "feishu.exe"
            | "lark.exe"
            | "slack.exe"
            | "wxwork.exe"
            | "kook.exe"
    ) {
        return DesktopWindowBrief {
            category: "chat".to_string(),
            process_name: proc_lower,
            app_label: "聊天软件".to_string(),
            safe_title: String::new(),
            platform: String::new(),
            pid,
        };
    }

    // 3. 音乐播放器
    if matches!(
        proc_lower.as_str(),
        "cloudmusic.exe"
            | "qqmusic.exe"
            | "kugou.exe"
            | "kwmusic.exe"
            | "spotify.exe"
            | "foobar2000.exe"
            | "applemusic.exe"
            | "itunes.exe"
            | "yesplaymusic.exe"
            | "lx-music-desktop.exe"
            | "musicbee.exe"
            | "aimp.exe"
    ) {
        let label = match proc_lower.as_str() {
            "cloudmusic.exe" | "yesplaymusic.exe" => "网易云音乐",
            "qqmusic.exe" => "QQ音乐",
            "spotify.exe" => "Spotify",
            "kugou.exe" => "酷狗音乐",
            "foobar2000.exe" => "foobar2000",
            "applemusic.exe" | "itunes.exe" => "Apple Music",
            _ => "音乐播放器",
        };
        return DesktopWindowBrief {
            category: "music".to_string(),
            process_name: proc_lower,
            app_label: label.to_string(),
            safe_title: clip_chars(title_trim, 100),
            platform: "music_app".to_string(),
            pid,
        };
    }

    // 4. 本地视频播放器 / B 站桌面客户端
    if matches!(
        proc_lower.as_str(),
        "bilibili.exe"
            | "potplayermini64.exe"
            | "potplayermini.exe"
            | "vlc.exe"
            | "mpv.exe"
            | "mpv.net.exe"
            | "iina.exe"
            | "mpc-hc64.exe"
            | "mpc-be64.exe"
            | "qqlive.exe"
            | "iqiyi.exe"
            | "youkumedia.exe"
            | "douyin.exe"
    ) {
        let (label, platform) = if proc_lower == "bilibili.exe" {
            ("哔哩哔哩客户端", "bilibili")
        } else if proc_lower == "douyin.exe" {
            ("抖音", "douyin")
        } else {
            ("本地视频播放器", "local_player")
        };
        return DesktopWindowBrief {
            category: "video".to_string(),
            process_name: proc_lower,
            app_label: label.to_string(),
            safe_title: clip_chars(title_trim, 110),
            platform: platform.to_string(),
            pid,
        };
    }

    // 5. 绘画 / 创作 / 剪辑软件（只报创作场景，不传未公开工程文件名）
    if matches!(
        proc_lower.as_str(),
        "photoshop.exe"
            | "clipstudiopaint.exe"
            | "sai.exe"
            | "sai2.exe"
            | "krita.exe"
            | "aseprite.exe"
            | "blender.exe"
            | "maya.exe"
            | "zbrush.exe"
            | "live2dcubismeditor.exe"
            | "cubismeditor.exe"
            | "adobe premiere pro.exe"
            | "afterfx.exe"
            | "resolve.exe"
            | "jianyingpro.exe"
            | "capcut.exe"
            | "figma.exe"
            | "illustrator.exe"
            | "fl64.exe"
            | "ableton live 11 suite.exe"
            | "ableton live 12 suite.exe"
            | "audition.exe"
    ) {
        let label = if matches!(
            proc_lower.as_str(),
            "photoshop.exe" | "clipstudiopaint.exe" | "sai.exe" | "sai2.exe" | "krita.exe" | "aseprite.exe"
        ) {
            "绘画创作中"
        } else if matches!(proc_lower.as_str(), "blender.exe" | "maya.exe" | "zbrush.exe" | "live2dcubismeditor.exe" | "cubismeditor.exe") {
            "建模/绑骨创作中"
        } else {
            "剪辑/设计创作中"
        };
        return DesktopWindowBrief {
            category: "creative".to_string(),
            process_name: proc_lower,
            app_label: label.to_string(),
            safe_title: String::new(),
            platform: String::new(),
            pid,
        };
    }

    // 6. 专注工作 / 编程 / 文档工具（绝不外传代码路径与文档标题）
    if matches!(
        proc_lower.as_str(),
        "code.exe"
            | "cursor.exe"
            | "antigravity.exe"
            | "dsh next.exe"
            | "dsh.exe"
            | "idea64.exe"
            | "pycharm64.exe"
            | "webstorm64.exe"
            | "rustrover64.exe"
            | "clion64.exe"
            | "devenv.exe"
            | "windowsterminal.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "cmd.exe"
            | "winword.exe"
            | "excel.exe"
            | "powerpnt.exe"
            | "wps.exe"
            | "et.exe"
            | "wpp.exe"
            | "obsidian.exe"
            | "notion.exe"
            | "typora.exe"
            | "logseq.exe"
    ) {
        return DesktopWindowBrief {
            category: "work".to_string(),
            process_name: proc_lower,
            app_label: "专注工作中".to_string(),
            safe_title: String::new(),
            platform: String::new(),
            pid,
        };
    }

    // 7. 浏览器：只放行公开娱乐/影音/直播站点标题，其余网页一律按普通浏览脱敏
    if is_browser_process(&proc_lower) {
        let cleaned = strip_browser_suffix(title_trim);
        let cl = cleaned.to_ascii_lowercase();
        if cleaned.contains("哔哩哔哩") || cl.contains("bilibili") {
            return DesktopWindowBrief {
                category: "video".to_string(),
                process_name: proc_lower,
                app_label: if cleaned.contains("直播") {
                    "哔哩哔哩直播".to_string()
                } else {
                    "哔哩哔哩".to_string()
                },
                safe_title: cleaned,
                platform: "bilibili".to_string(),
                pid,
            };
        }
        if cl.contains("youtube") {
            return DesktopWindowBrief {
                category: "video".to_string(),
                process_name: proc_lower,
                app_label: "YouTube".to_string(),
                safe_title: cleaned,
                platform: "youtube".to_string(),
                pid,
            };
        }
        if cleaned.contains("斗鱼")
            || cleaned.contains("虎牙")
            || cleaned.contains("抖音")
            || cl.contains("twitch")
            || cleaned.contains("爱奇艺")
            || cleaned.contains("腾讯视频")
            || cleaned.contains("优酷")
            || cleaned.contains("樱花动漫")
            || cl.contains("netflix")
            || cl.contains("nicovideo")
        {
            return DesktopWindowBrief {
                category: "video".to_string(),
                process_name: proc_lower,
                app_label: "网页观影/直播".to_string(),
                safe_title: cleaned,
                platform: "web_video".to_string(),
                pid,
            };
        }
        if cleaned.contains("网易云音乐")
            || cleaned.contains("QQ音乐")
            || cl.contains("spotify")
            || cl.contains("music.163.com")
            || cl.contains("soundcloud")
        {
            return DesktopWindowBrief {
                category: "music".to_string(),
                process_name: proc_lower,
                app_label: "网页听歌".to_string(),
                safe_title: cleaned,
                platform: "web_music".to_string(),
                pid,
            };
        }
        return DesktopWindowBrief {
            category: "browser".to_string(),
            process_name: proc_lower,
            app_label: "浏览网页".to_string(),
            safe_title: String::new(),
            platform: String::new(),
            pid,
        };
    }

    // 8. 游戏识别：Steam 游戏目录 / 常见游戏启动器及热门游戏进程 / D3D 全屏独占应用
    if let Some(steam_game) = extract_steam_game_name(exe_path) {
        return DesktopWindowBrief {
            category: "game".to_string(),
            process_name: proc_lower,
            app_label: format!("Steam · {}", steam_game),
            safe_title: steam_game,
            platform: "steam".to_string(),
            pid,
        };
    }
    let path_lower = exe_path.to_ascii_lowercase();
    let is_known_game = matches!(
        proc_lower.as_str(),
        "genshinimpact.exe"
            | "yuanshen.exe"
            | "starrail.exe"
            | "zenlesszonezero.exe"
            | "client-win64-shipping.exe"
            | "bh3.exe"
            | "league of legends.exe"
            | "valorant-win64-shipping.exe"
            | "cs2.exe"
            | "dota2.exe"
            | "overwatch.exe"
            | "r5apex.exe"
            | "eldenring.exe"
            | "b1-win64-shipping.exe"
            | "cyberpunk2077.exe"
            | "naraka.exe"
            | "minecraft.windows.exe"
            | "osu!.exe"
            | "mahjongsoul.exe"
            | "jantama_mahjongsoul.exe"
            | "endfield.exe"
    ) || path_lower.contains("\\epic games\\")
        || path_lower.contains("\\riot games\\")
        || path_lower.contains("\\mihoyo")
        || path_lower.contains("\\hoyoverse")
        || path_lower.contains("\\wegameapps\\")
        || (is_d3d_fullscreen && !proc_lower.is_empty());

    if is_known_game {
        let game_title = if !title_trim.is_empty() && title_trim.chars().count() <= 48 {
            title_trim.to_string()
        } else {
            proc_name.trim_end_matches(".exe").trim_end_matches(".EXE").to_string()
        };
        return DesktopWindowBrief {
            category: "game".to_string(),
            process_name: proc_lower,
            app_label: format!("游戏中 · {}", clip_chars(&game_title, 36)),
            safe_title: clip_chars(&game_title, 48),
            platform: "game".to_string(),
            pid,
        };
    }

    if proc_lower == "steam.exe" || proc_lower == "steamwebhelper.exe" {
        return DesktopWindowBrief {
            category: "game".to_string(),
            process_name: proc_lower,
            app_label: "逛 Steam".to_string(),
            safe_title: String::new(),
            platform: "steam".to_string(),
            pid,
        };
    }

    // 9. 其他未归类软件：不泄露窗口标题，只保留通用标签
    DesktopWindowBrief {
        category: "other".to_string(),
        process_name: proc_lower,
        app_label: "使用桌面应用中".to_string(),
        safe_title: String::new(),
        platform: String::new(),
        pid,
    }
}

fn unix_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(windows)]
pub fn sample_desktop_context() -> DesktopContextSample {
    use windows_sys::Win32::Foundation::{BOOL, CloseHandle, HWND, LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount() -> u32;
    }
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUNS_BUSY, QUNS_PRESENTATION_MODE,
        QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetForegroundWindow, GetWindowLongW, GetWindowRect, GetWindowTextW,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE, WS_EX_TOOLWINDOW,
    };

    unsafe fn query_process_path_and_name(pid: u32) -> (String, String) {
        if pid == 0 {
            return (String::new(), String::new());
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return (String::new(), String::new());
        }
        let mut buf = [0u16; 520];
        let mut len: u32 = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return (String::new(), String::new());
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        let name = full
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .to_string();
        (full, name)
    }

    unsafe fn read_window_title(hwnd: HWND) -> String {
        let mut buf = [0u16; 256];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if n <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..n as usize])
    }

    unsafe fn is_window_covering_monitor(hwnd: HWND) -> bool {
        if hwnd.is_null() || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return false;
        }
        let mut wr = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut wr) == 0 {
            return false;
        }
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if mon.is_null() {
            return false;
        }
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            rcMonitor: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            rcWork: RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            },
            dwFlags: 0,
        };
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return false;
        }
        let m = mi.rcMonitor;
        let mw = (m.right - m.left).max(1);
        let mh = (m.bottom - m.top).max(1);
        let ww = wr.right - wr.left;
        let wh = wr.bottom - wr.top;
        ww >= mw - 4 && wh >= mh - 4 && wr.left <= m.left + 4 && wr.top <= m.top + 4
    }

    let self_pid = std::process::id();

    // 1. 键鼠空闲秒数
    let idle_sec = unsafe {
        let mut lii = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        if GetLastInputInfo(&mut lii) != 0 {
            let now_tick = GetTickCount();
            now_tick.wrapping_sub(lii.dwTime) / 1000
        } else {
            0
        }
    };

    // 2. 系统全屏/演示状态
    let d3d_fullscreen = unsafe {
        let mut st: i32 = 0;
        if SHQueryUserNotificationState(&mut st) == 0 {
            st == QUNS_BUSY || st == QUNS_RUNNING_D3D_FULL_SCREEN || st == QUNS_PRESENTATION_MODE
        } else {
            false
        }
    };

    // 3. 前台主视焦
    let fg_hwnd = unsafe { GetForegroundWindow() };
    let mut fg_pid: u32 = 0;
    if !fg_hwnd.is_null() {
        unsafe {
            GetWindowThreadProcessId(fg_hwnd, &mut fg_pid);
        }
    }

    let mut is_fullscreen = d3d_fullscreen;
    let primary = if !fg_hwnd.is_null() && fg_pid != 0 {
        let (exe_path, proc_name) = unsafe { query_process_path_and_name(fg_pid) };
        let proc_lower = proc_name.to_ascii_lowercase();
        if is_shell_or_self(&proc_lower, fg_pid, self_pid) {
            None
        } else {
            if !is_fullscreen && unsafe { is_window_covering_monitor(fg_hwnd) } {
                is_fullscreen = true;
            }
            let title = unsafe { read_window_title(fg_hwnd) };
            Some(classify_window(
                &proc_name,
                &exe_path,
                &title,
                fg_pid,
                d3d_fullscreen,
            ))
        }
    } else {
        None
    };

    // 4. 副屏/分屏次要可见大内容窗口（最多 1 个）+ 公开影音窗口线索（含最小化，仅限公开影音站点，用于和 GSMTC 交叉印证 B 站/YouTube）
    struct EnumCtx {
        fg_hwnd: HWND,
        self_pid: u32,
        best_area: i64,
        best: Option<DesktopWindowBrief>,
        media_windows: Vec<DesktopWindowBrief>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam as *mut EnumCtx);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW) != 0 {
            return 1;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let (exe_path, proc_name) = query_process_path_and_name(pid);
        let proc_lower = proc_name.to_ascii_lowercase();
        if is_shell_or_self(&proc_lower, pid, ctx.self_pid) {
            return 1;
        }
        let title = read_window_title(hwnd);
        if title.trim().is_empty() {
            return 1;
        }
        let brief = classify_window(&proc_name, &exe_path, &title, pid, false);

        // 收录公开影音平台窗口线索（即便被最小化，也能帮 GSMTC 识别后台播放的 B 站视频/直播）
        if ctx.media_windows.len() < 4
            && !brief.safe_title.is_empty()
            && matches!(
                brief.platform.as_str(),
                "bilibili" | "youtube" | "web_video" | "web_music"
            )
            && !ctx
                .media_windows
                .iter()
                .any(|m| m.platform == brief.platform && m.safe_title == brief.safe_title)
        {
            ctx.media_windows.push(brief.clone());
        }

        if hwnd == ctx.fg_hwnd || IsIconic(hwnd) != 0 {
            return 1;
        }
        let mut wr = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut wr) == 0 {
            return 1;
        }
        let w = (wr.right - wr.left) as i64;
        let h = (wr.bottom - wr.top) as i64;
        if w < 380 || h < 260 {
            return 1;
        }
        let area = w * h;
        if area <= ctx.best_area {
            return 1;
        }
        if matches!(
            brief.category.as_str(),
            "video" | "music" | "game" | "creative"
        ) {
            ctx.best_area = area;
            ctx.best = Some(brief);
        }
        1
    }

    let mut enum_ctx = EnumCtx {
        fg_hwnd,
        self_pid,
        best_area: 0,
        best: None,
        media_windows: Vec::new(),
    };
    unsafe {
        EnumWindows(Some(enum_cb), (&mut enum_ctx as *mut EnumCtx) as LPARAM);
    }

    // 避免次要窗口和主视焦是同一个 PID 且完全相同
    let secondary = enum_ctx.best.filter(|sec| {
        primary
            .as_ref()
            .map(|p| p.pid != sec.pid || p.safe_title != sec.safe_title)
            .unwrap_or(true)
    });

    DesktopContextSample {
        primary,
        secondary,
        media_windows: enum_ctx.media_windows,
        idle_sec,
        is_fullscreen,
        sampled_at_ms: unix_now_ms(),
    }
}

#[cfg(not(windows))]
pub fn sample_desktop_context() -> DesktopContextSample {
    DesktopContextSample {
        sampled_at_ms: unix_now_ms(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn privacy_chat_and_work_titles_are_redacted_at_source() {
        let chat = classify_window("WeChat.exe", "C:\\WeChat\\WeChat.exe", "和张三的私聊", 101, false);
        assert_eq!(chat.category, "chat");
        assert!(chat.safe_title.is_empty());

        let work = classify_window("Code.exe", "C:\\VSCode\\Code.exe", "secret_key.rs - project", 102, false);
        assert_eq!(work.category, "work");
        assert!(work.safe_title.is_empty());

        let priv_tab = classify_window(
            "chrome.exe",
            "C:\\Chrome\\chrome.exe",
            "中国工商银行网上银行 - Google Chrome",
            103,
            false,
        );
        assert_eq!(priv_tab.category, "privacy");
        assert!(priv_tab.safe_title.is_empty());
        assert_eq!(priv_tab.process_name, "privacy");

        // LOW-1：单一事实源校验 Firefox Private Browsing / 隐私模式 / 无痕浏览 / InPrivate
        for (proc_name, title) in [
            ("firefox.exe", "Mozilla Firefox (Private Browsing)"),
            ("firefox.exe", "隐私模式 - Mozilla Firefox"),
            ("chrome.exe", "无痕浏览 - Google Chrome"),
            ("msedge.exe", "登录 - InPrivate - Microsoft Edge"),
        ] {
            let p = classify_window(proc_name, "", title, 104, false);
            assert_eq!(p.category, "privacy", "proc={proc_name}, title={title}");
            assert!(p.safe_title.is_empty());
        }
    }

    #[test]
    fn steam_game_creative_and_bilibili_browser_are_classified_cleanly() {
        let game = classify_window(
            "eldenring.exe",
            "D:\\SteamLibrary\\steamapps\\common\\ELDEN RING\\Game\\eldenring.exe",
            "ELDEN RING™",
            201,
            true,
        );
        assert_eq!(game.category, "game");
        assert_eq!(game.platform, "steam");
        assert_eq!(game.safe_title, "ELDEN RING");

        let draw = classify_window(
            "CLIPStudioPaint.exe",
            "C:\\CSP\\CLIPStudioPaint.exe",
            "未公开约稿草图.clip",
            202,
            false,
        );
        assert_eq!(draw.category, "creative");
        assert!(draw.safe_title.is_empty());

        let bili = classify_window(
            "msedge.exe",
            "C:\\Edge\\msedge.exe",
            "接触派的溃败 - 瓜熟迪落拉 - 哔哩哔哩直播，二次元弹幕直播平台 - 个人 - Microsoft Edge",
            203,
            false,
        );
        assert_eq!(bili.category, "video");
        assert_eq!(bili.platform, "bilibili");
        assert_eq!(bili.app_label, "哔哩哔哩直播");
        assert!(bili.safe_title.contains("接触派的溃败"));
        assert!(!bili.safe_title.contains("Microsoft Edge"));
    }
}
