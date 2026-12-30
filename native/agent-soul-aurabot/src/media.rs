//! 媒体表达、画作图库、群生图分权冷却、大图防 ECONNRESET 发图管线与表情包索引。
//!
//! 无损移植自：
//! - `src/aurabot/src/features/paintings.js`（`jpg/gif/webp/png` 格式识别与落盘）；
//! - `src/aurabot/src/modules/imagegen/index.js`（群生图分权冷却 + `>1MB` 优先 `file:///` 路径发图，失败且 `<=1400KB` 才回落 `base64://`）；
//! - 表情包索引与检索骨架。

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use chrono::{DateTime, Local};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::AsyncReadExt as _;
use url::{Host, Url};

use crate::chat::hub::{ChatKind, ChatTarget};
use crate::chat::inbound::InboundMediaSegment;
use crate::config::AurabotConfig;
use crate::onebot::{now_millis, OneBotClient, OneBotSegment};

/// SnowLuma OneBot HTTP 单体请求上限 2MB（base64 膨胀 1.33x，超过 1MB 原图必须优先走 `file:///`）。
pub const BASE64_SAFE_MAX_BYTES: usize = 1024 * 1024;

/// `file:///` 失败时允许回落 `base64://` 的体积硬上限（1400 KB），超大禁止硬塞避免触发网关 `ECONNRESET`。
pub const BASE64_FALLBACK_MAX_BYTES: usize = 1400 * 1024;

/// 单回合最多直传给多模态模型的图片/表情包数量上限。
pub const MAX_TURN_IMAGES: usize = 8;

/// 单张入站图片拉取的原始字节上限（8 MB）。
pub const MAX_SINGLE_IMAGE_BYTES: usize = 8 * 1024 * 1024;

/// 单回合全部入站图片的原始字节累计上限（12 MB）。
pub const MAX_TURN_TOTAL_IMAGE_BYTES: usize = 12 * 1024 * 1024;

/// 单张入站图片下载超时（秒）。
pub const IMAGE_FETCH_TIMEOUT_SECS: u64 = 15;

const MAX_IMAGE_REDIRECT_HOPS: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageFormatInfo {
    pub ext: &'static str,
    pub mime: &'static str,
}

/// 严格按文件头魔数识别 PNG / JPEG / GIF / WEBP，绝不把 HTML / JSON / 空字节误认成图片。
pub fn detect_strict_image_format(buf: &[u8]) -> Option<ImageFormatInfo> {
    if buf.len() >= 8 && &buf[..8] == b"\x89PNG\r\n\x1a\n" {
        return Some(ImageFormatInfo {
            ext: "png",
            mime: "image/png",
        });
    }
    if buf.len() >= 3 && buf[0] == 0xFF && buf[1] == 0xD8 && buf[2] == 0xFF {
        return Some(ImageFormatInfo {
            ext: "jpg",
            mime: "image/jpeg",
        });
    }
    if buf.len() >= 6 && (&buf[..6] == b"GIF87a" || &buf[..6] == b"GIF89a") {
        return Some(ImageFormatInfo {
            ext: "gif",
            mime: "image/gif",
        });
    }
    if buf.len() >= 12 && &buf[..4] == b"RIFF" && &buf[8..12] == b"WEBP" {
        return Some(ImageFormatInfo {
            ext: "webp",
            mime: "image/webp",
        });
    }
    None
}

/// 通过文件魔数识别常见图片格式（`jpg` / `gif` / `webp` / `png`），未知默认兜底 `png`（兼容旧画作落盘调用）。
pub fn detect_image_format(buf: &[u8]) -> ImageFormatInfo {
    detect_strict_image_format(buf).unwrap_or(ImageFormatInfo {
        ext: "png",
        mime: "image/png",
    })
}

/// 纯字节流 GIF 帧计数（零外部依赖，支持 GIF87a / GIF89a、全局/局部调色板与各类扩展块）。
pub fn count_gif_frames(buf: &[u8]) -> usize {
    if buf.len() < 13 || (&buf[..6] != b"GIF87a" && &buf[..6] != b"GIF89a") {
        return 0;
    }
    let mut pos = 13usize;
    let lsd_packed = buf[10];
    if (lsd_packed & 0x80) != 0 {
        let gct_size = 3usize * (1usize << ((lsd_packed & 0x07) + 1));
        pos = pos.saturating_add(gct_size);
    }

    let mut frames = 0usize;
    while pos < buf.len() {
        match buf[pos] {
            0x3B => break, // GIF Trailer
            0x00 => {
                pos += 1;
            }
            0x21 => {
                // Extension block: 0x21 <label> <sub-blocks...> 0x00
                if pos + 2 > buf.len() {
                    break;
                }
                pos += 2;
                while pos < buf.len() {
                    let sub_len = buf[pos] as usize;
                    pos += 1;
                    if sub_len == 0 {
                        break;
                    }
                    if pos.saturating_add(sub_len) > buf.len() {
                        return frames;
                    }
                    pos += sub_len;
                }
            }
            0x2C => {
                // Image Descriptor: 0x2C + 9 bytes header
                if pos + 10 > buf.len() {
                    break;
                }
                frames += 1;
                let img_packed = buf[pos + 9];
                pos += 10;
                if (img_packed & 0x80) != 0 {
                    let lct_size = 3usize * (1usize << ((img_packed & 0x07) + 1));
                    if pos.saturating_add(lct_size) > buf.len() {
                        break;
                    }
                    pos += lct_size;
                }
                // 1 byte LZW minimum code size
                if pos >= buf.len() {
                    break;
                }
                pos += 1;
                // Image data sub-blocks
                while pos < buf.len() {
                    let sub_len = buf[pos] as usize;
                    pos += 1;
                    if sub_len == 0 {
                        break;
                    }
                    if pos.saturating_add(sub_len) > buf.len() {
                        return frames;
                    }
                    pos += sub_len;
                }
            }
            _ => break,
        }
    }
    frames
}

/// 编码后随回合请求传给 Core `/api/internal/aurabot/turn` 的单张多模态图片。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EncodedTurnImage {
    #[serde(rename = "type")]
    pub kind: String,
    pub media_type: String,
    pub data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_animated: bool,
}

impl EncodedTurnImage {
    /// 对原始字节做严格魔数校验与动图检测后，编码为标准 base64 负载。
    pub fn from_bytes(buf: &[u8], name: Option<String>) -> Result<Self, String> {
        let fmt = detect_strict_image_format(buf)
            .ok_or_else(|| "数据未通过严格图片魔数校验（仅支持 PNG/JPEG/GIF/WEBP）".to_string())?;
        let is_animated = fmt.ext == "gif" && count_gif_frames(buf) > 1;
        Ok(Self {
            kind: "image".to_string(),
            media_type: fmt.mime.to_string(),
            data: B64.encode(buf),
            name: name.filter(|s| !s.trim().is_empty()),
            is_animated,
        })
    }
}

/// 将多帧 GIF 均匀抽取最多 `max_frames`（默认 4）个关键帧并按时间顺序（从左到右、从上到下）
/// 拼成一张高兼容性 `image/png` 网格图，便于各类视觉模型真正看懂动图变化过程。
/// 返回 `(png_bytes, sampled_frames, total_frames)`；若非多帧 GIF 或解码失败则返回 `None`。
pub fn extract_gif_keyframe_grid_png(
    buf: &[u8],
    max_frames: usize,
) -> Option<(Vec<u8>, usize, usize)> {
    use image::codecs::gif::GifDecoder;
    use image::codecs::png::PngEncoder;
    use image::imageops::{overlay, resize, FilterType};
    use image::{AnimationDecoder, ExtendedColorType, ImageEncoder, Rgba, RgbaImage};
    use std::io::Cursor;

    const MAX_DECODE_GIF_FRAMES: usize = 240;
    const MAX_TILE_DIM: u32 = 320;
    const GAP: u32 = 4;

    if buf.len() < 13 || (&buf[..6] != b"GIF87a" && &buf[..6] != b"GIF89a") {
        return None;
    }

    let decoder = GifDecoder::new(Cursor::new(buf)).ok()?;
    let mut frames: Vec<RgbaImage> = Vec::new();
    for frame_res in decoder.into_frames() {
        let Ok(frame) = frame_res else {
            break;
        };
        frames.push(frame.into_buffer());
        if frames.len() >= MAX_DECODE_GIF_FRAMES {
            break;
        }
    }

    let total = frames.len();
    if total <= 1 {
        return None;
    }

    let target_n = total.min(max_frames.clamp(2, 6));
    let mut sampled: Vec<&RgbaImage> = Vec::with_capacity(target_n);
    for i in 0..target_n {
        let idx = (i * (total - 1)) / (target_n - 1);
        sampled.push(&frames[idx]);
    }

    let src_w = sampled[0].width().max(1);
    let src_h = sampled[0].height().max(1);
    let scale = (MAX_TILE_DIM as f32 / src_w.max(src_h) as f32).min(1.0);
    let tile_w = ((src_w as f32 * scale).round() as u32).max(1);
    let tile_h = ((src_h as f32 * scale).round() as u32).max(1);

    let cols = if target_n <= 2 { target_n as u32 } else { 2 };
    let rows = ((target_n as u32) + cols - 1) / cols;
    let canvas_w = cols * tile_w + (cols + 1) * GAP;
    let canvas_h = rows * tile_h + (rows + 1) * GAP;

    let mut canvas = RgbaImage::from_pixel(canvas_w, canvas_h, Rgba([235, 238, 242, 255]));
    for (idx, frame_img) in sampled.iter().enumerate() {
        let r = (idx as u32) / cols;
        let c = (idx as u32) % cols;
        let x = (GAP + c * (tile_w + GAP)) as i64;
        let y = (GAP + r * (tile_h + GAP)) as i64;
        let tile = if frame_img.width() == tile_w && frame_img.height() == tile_h {
            (*frame_img).clone()
        } else {
            resize(*frame_img, tile_w, tile_h, FilterType::Triangle)
        };
        overlay(&mut canvas, &tile, x, y);
    }

    let mut png_bytes = Vec::new();
    let encoder = PngEncoder::new(&mut png_bytes);
    encoder
        .write_image(
            canvas.as_raw(),
            canvas.width(),
            canvas.height(),
            ExtendedColorType::Rgba8,
        )
        .ok()?;

    Some((png_bytes, target_n, total))
}

/// 为视觉模型预处理入站图片列表：将多帧 `image/gif` 自动转为均匀抽帧的关键帧网格 `image/png`，
/// 若解码失败则优雅保留原图；同时返回成功抽帧转换的动图数量。
pub fn prepare_vision_images(images: &[EncodedTurnImage]) -> (Vec<EncodedTurnImage>, usize) {
    let mut out = Vec::with_capacity(images.len());
    let mut converted_count = 0usize;
    for img in images {
        if img.is_animated && img.media_type.eq_ignore_ascii_case("image/gif") {
            if let Ok(raw) = B64.decode(img.data.as_bytes()) {
                if let Some((png_bytes, sampled, total)) = extract_gif_keyframe_grid_png(&raw, 4) {
                    let base_name = img
                        .name
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .unwrap_or("gif");
                    out.push(EncodedTurnImage {
                        kind: img.kind.clone(),
                        media_type: "image/png".to_string(),
                        data: B64.encode(&png_bytes),
                        name: Some(format!(
                            "{base_name} [动图关键帧网格: 按时间顺序截取 {sampled}/{total} 帧]"
                        )),
                        is_animated: true,
                    });
                    converted_count += 1;
                    continue;
                }
            }
        }
        out.push(img.clone());
    }
    (out, converted_count)
}

/// SSRF 防护策略模式（与 `cfg.security.ssrf_mode` 一一对应）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SsrfMode {
    #[default]
    Strict,
    Balanced,
}

impl SsrfMode {
    pub fn parse(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("balanced") {
            Self::Balanced
        } else {
            Self::Strict
        }
    }
}

/// 精准判定目标主机名是否为受信 QQ 官方媒体 CDN：
/// - 大小写不敏感、自动去除首尾空白与 DNS 尾点；
/// - 仅匹配 QQ/腾讯官方媒体 CDN 域（`multimedia.nt.qq.com.cn`、`*.nt.qq.com.cn`、`multimedia.nt.qq.com`、`*.nt.qq.com`、
///   `*.qpic.cn`、`*.qlogo.cn`、`*.gtimg.cn` 及 `*.qq.com` 明确媒体子域）；
/// - 严禁放行任意陌生域名或伪造后缀（如 `qq.com.evil.com`、`myqpic.cn`）。
pub fn is_trusted_qq_media_host(host: &str) -> bool {
    let lower = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if lower.is_empty()
        || lower.starts_with('.')
        || lower.contains("..")
        || !lower
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
    {
        return false;
    }

    let matches_sub = |suffix: &str| -> bool {
        lower.len() > suffix.len() && lower.ends_with(suffix)
    };

    lower == "multimedia.nt.qq.com.cn"
        || matches_sub(".nt.qq.com.cn")
        || lower == "multimedia.nt.qq.com"
        || matches_sub(".nt.qq.com")
        || matches_sub(".qpic.cn")
        || matches_sub(".qlogo.cn")
        || matches_sub(".gtimg.cn")
        || matches!(
            lower.as_str(),
            "multimedia.qq.com"
                | "gchat.qq.com"
                | "c2cpicdw.qq.com"
                | "ftn.qq.com"
                | "p.qq.com"
                | "img.qq.com"
                | "pic.qq.com"
        )
        || matches_sub(".ftn.qq.com")
        || matches_sub(".photo.store.qq.com")
}

/// 判断 IPv4 地址是否属于 RFC 2544 / 常见本机 TUN 代理 Fake-IP 网段（`198.18.0.0/15`）。
pub fn is_fake_ip_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    o[0] == 198 && (o[1] == 18 || o[1] == 19)
}

/// 判断目标 IP 是否命中 SSRF 拦截黑名单（默认零豁免，严格拦截回环、内网、链路本地、云元数据、CGNAT、
/// `198.18.0.0/15`、组播、保留地址、IPv4-mapped/compatible IPv6、NAT64、6to4 与 Teredo）。
pub fn is_blocked_ssrf_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_blocked_ssrf_v4(v4),
        IpAddr::V6(v6) => is_blocked_ssrf_v6(v6),
    }
}

/// 结合目标域名与 `SsrfMode` 判断解析到的 IP 是否应被 SSRF 策略拦截：
/// - 所有真实内网 / 回环 / 链路本地 / 云元数据 / CGNAT / IPv6 ULA / NAT64 等地址**永远严格封禁**；
/// - 仅当解析结果命中 `198.18.0.0/15`（TUN/Fake-IP）且带有域名时：
///   若域名命中 `is_trusted_qq_media_host(host)` **或** `mode == SsrfMode::Balanced`，才允许放行；
/// - 裸 IPv4 `198.18.x.x`（无域名）以及 `Strict` 模式下的非白名单域名依然严格封禁。
pub fn is_blocked_ssrf_ip_for_host(ip: IpAddr, host: Option<&str>, mode: SsrfMode) -> bool {
    if let IpAddr::V4(v4) = ip {
        if is_fake_ip_v4(v4) {
            if let Some(h) = host {
                if is_trusted_qq_media_host(h) || mode == SsrfMode::Balanced {
                    return false;
                }
            }
            return true;
        }
    }
    is_blocked_ssrf_ip(ip)
}

/// 校验某个域名解析出来的全部 `SocketAddr` 是否全部满足 SSRF 策略。
pub fn validate_resolved_ips_for_host(
    domain: &str,
    addrs: &[SocketAddr],
    mode: SsrfMode,
) -> Result<(), String> {
    if addrs.is_empty() {
        return Err(format!("图片域名未解析出任何 IP ({domain})"));
    }
    for addr in addrs {
        if is_blocked_ssrf_ip_for_host(addr.ip(), Some(domain), mode) {
            return Err(format!(
                "SSRF 防护拦截域名 {domain} 解析到的受限 IP: {}",
                addr.ip()
            ));
        }
    }
    Ok(())
}

fn is_blocked_ssrf_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    o[0] == 0 // 0.0.0.0/8
        || o[0] == 10 // 10.0.0.0/8 private
        || (o[0] == 100 && (o[1] & 0xC0) == 64) // 100.64.0.0/10 CGNAT
        || o[0] == 127 // 127.0.0.0/8 loopback
        || (o[0] == 169 && o[1] == 254) // 169.254.0.0/16 link-local / cloud metadata
        || (o[0] == 172 && (16..=31).contains(&o[1])) // 172.16.0.0/12 private
        || (o[0] == 192 && o[1] == 0 && (o[2] == 0 || o[2] == 2)) // 192.0.0.0/24, 192.0.2.0/24
        || (o[0] == 192 && o[1] == 88 && o[2] == 99) // 192.88.99.0/24 6to4 relay
        || (o[0] == 192 && o[1] == 168) // 192.168.0.0/16 private
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // 198.18.0.0/15 benchmark / fake-ip (P1-10 严禁放行)
        || (o[0] == 198 && o[1] == 51 && o[2] == 100) // 198.51.100.0/24 TEST-NET-2
        || (o[0] == 203 && o[1] == 0 && o[2] == 113) // 203.0.113.0/24 TEST-NET-3
        || o[0] >= 224 // 224.0.0.0/4 multicast + 240.0.0.0/4 reserved/broadcast
}

fn is_blocked_ssrf_v6(v6: Ipv6Addr) -> bool {
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_blocked_ssrf_v4(mapped);
    }
    let segs = v6.segments();
    // 兼容旧式 IPv4-compatible IPv6（::a.b.c.d）
    if segs[0] == 0 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0 && segs[4] == 0 && segs[5] == 0
    {
        if v6.is_unspecified() || v6.is_loopback() {
            return true;
        }
        let compat = Ipv4Addr::new(
            (segs[6] >> 8) as u8,
            (segs[6] & 0xFF) as u8,
            (segs[7] >> 8) as u8,
            (segs[7] & 0xFF) as u8,
        );
        return is_blocked_ssrf_v4(compat);
    }
    // NAT64 well-known prefix 64:ff9b::/96 -> 抽取低 32 位 IPv4 校验
    if segs[0] == 0x0064
        && segs[1] == 0xFF9B
        && segs[2] == 0
        && segs[3] == 0
        && segs[4] == 0
        && segs[5] == 0
    {
        let embedded = Ipv4Addr::new(
            (segs[6] >> 8) as u8,
            (segs[6] & 0xFF) as u8,
            (segs[7] >> 8) as u8,
            (segs[7] & 0xFF) as u8,
        );
        return is_blocked_ssrf_v4(embedded);
    }
    // NAT64 local-use prefix 64:ff9b:1::/48 -> 一律拦截
    if segs[0] == 0x0064 && segs[1] == 0xFF9B && segs[2] == 0x0001 {
        return true;
    }
    // 6to4 prefix 2002::/16 -> 抽取内嵌 IPv4 校验
    if segs[0] == 0x2002 {
        let embedded = Ipv4Addr::new(
            (segs[1] >> 8) as u8,
            (segs[1] & 0xFF) as u8,
            (segs[2] >> 8) as u8,
            (segs[2] & 0xFF) as u8,
        );
        return is_blocked_ssrf_v4(embedded);
    }
    // Teredo 2001:0000::/32 与 Discard-only 100::/64
    if (segs[0] == 0x2001 && segs[1] == 0x0000)
        || (segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0)
    {
        return true;
    }
    v6.is_loopback()
        || v6.is_unspecified()
        || v6.is_multicast()
        || (segs[0] & 0xFE00) == 0xFC00 // fc00::/7 unique local
        || (segs[0] & 0xFFC0) == 0xFE80 // fe80::/10 link-local
        || (segs[0] & 0xFFC0) == 0xFEC0 // fec0::/10 site-local
        || (segs[0] == 0x2001 && segs[1] == 0x0DB8) // 2001:db8::/32 documentation
}

fn decode_inline_base64_image(raw_b64: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let cleaned: String = raw_b64.chars().filter(|c| !c.is_whitespace()).collect();
    if cleaned.is_empty() {
        return Err("base64 图片内容为空".to_string());
    }
    // 粗检解码后上界避免超大分配
    let est_bytes = (cleaned.len() / 4) * 3;
    if est_bytes > max_bytes.saturating_add(3) {
        return Err(format!("base64 图片超过单图大小上限 ({max_bytes} B)"));
    }
    let bytes = B64
        .decode(cleaned.as_bytes())
        .map_err(|e| format!("base64 解码失败: {e}"))?;
    if bytes.len() > max_bytes {
        return Err(format!("图片体积超限 ({} > {max_bytes} B)", bytes.len()));
    }
    if detect_strict_image_format(&bytes).is_none() {
        return Err("base64 数据未通过严格图片魔数校验".to_string());
    }
    Ok(bytes)
}

/// 检查原始路径字符串是否包含 UNC 网络共享、Windows 设备路径、NT 对象前缀或可疑 `file://host/` 远程主机。
pub fn is_unc_or_device_path_str(raw: &str) -> bool {
    let t = raw.trim();
    if t.is_empty() || t.contains('\0') {
        return true;
    }
    // 阻断 UNC (\\host\share, //host/share)、Win32 设备/长路径前缀 (\\?\, \\.\, //?/, //./) 与 NT 前缀 (\??\)
    if t.starts_with(r"\\")
        || t.starts_with("//")
        || t.starts_with(r"\??\")
        || t.starts_with("/??/")
        || t.starts_with(r"\Device\")
    {
        return true;
    }
    if t.len() >= 7 && t[..7].eq_ignore_ascii_case("file://") {
        let Ok(parsed) = Url::parse(t) else {
            return true;
        };
        if let Some(host) = parsed.host_str() {
            if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                return true;
            }
        }
    }
    false
}

/// 纯静态校验一个本地 `Path` 是否安全（无 UNC/设备前缀、无 `..` 路径穿越），不触碰任何文件系统 syscall。
pub fn validate_safe_local_path(path: &Path) -> Result<(), String> {
    let raw = path.to_string_lossy();
    if raw.trim().is_empty() || raw.contains('\0') {
        return Err("本地路径为空或包含非法空字符".to_string());
    }
    if is_unc_or_device_path_str(&raw) {
        return Err("安全拦截：禁止访问 UNC 网络共享或 Windows 设备路径".to_string());
    }
    for comp in path.components() {
        match comp {
            Component::ParentDir => {
                return Err("安全拦截：本地路径禁止包含父目录穿越 (..)".to_string());
            }
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(_) => {}
                Prefix::UNC(_, _)
                | Prefix::VerbatimUNC(_, _)
                | Prefix::Verbatim(_)
                | Prefix::VerbatimDisk(_)
                | Prefix::DeviceNS(_) => {
                    return Err("安全拦截：禁止访问 UNC、Verbatim 或设备命名空间路径".to_string());
                }
            },
            _ => {}
        }
    }
    Ok(())
}

/// 将本机路径或 `file:///` URL 校验并解析为安全的本地 `PathBuf`（在任何 FS syscall 前拦截 UNC / 远程 `file://host` / 设备路径 / `..`）。
pub fn validate_safe_local_image_source(source: &str) -> Result<PathBuf, String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err("本地图片来源为空".to_string());
    }
    if is_unc_or_device_path_str(trimmed) {
        return Err("安全拦截：禁止访问 UNC 网络共享、远程 file:// 主机或设备路径".to_string());
    }
    let path = if trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("file://") {
        let parsed = Url::parse(trimmed).map_err(|e| format!("无效 file:// URL: {e}"))?;
        if let Some(host) = parsed.host_str() {
            if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
                return Err(format!(
                    "安全拦截：禁止访问带远程主机名的 file:// URL ({host})"
                ));
            }
        }
        parsed
            .to_file_path()
            .map_err(|_| "无法将 file:// URL 转为本机路径".to_string())?
    } else {
        PathBuf::from(trimmed)
    };
    validate_safe_local_path(&path)?;
    Ok(path)
}

/// 严格安全读取本地图片文件：
/// 1. 拒绝 UNC / 网络共享 / 设备路径 / `..` 穿越（在任何 FS syscall 前拦截，杜绝 Windows SMB 445 外联）；
/// 2. 通过单一 `File::open` + `AsyncReadExt::take(max_bytes + 1)` 流式限流读取，彻底消除 `metadata.len()` 后的 TOCTOU OOM；
/// 3. 强制通过 `detect_strict_image_format` 魔数校验（仅允许 PNG / JPEG / GIF / WEBP）。
pub async fn read_local_image_strict(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    validate_safe_local_path(path)?;
    let limit = max_bytes.max(1);

    let file = tokio::fs::File::open(path)
        .await
        .map_err(|e| format!("打开本地图片失败: {e}"))?;
    let meta = file
        .metadata()
        .await
        .map_err(|e| format!("读取本地图片元数据失败: {e}"))?;
    if !meta.is_file() {
        return Err("目标本地路径不是常规文件".to_string());
    }
    if meta.len() > limit as u64 {
        return Err(format!(
            "本地图片超过单图大小上限 ({} > {limit} B)",
            meta.len()
        ));
    }

    let initial_cap = (meta.len() as usize).min(limit).min(512 * 1024);
    let mut bytes = Vec::with_capacity(initial_cap);
    let read_cap = (limit as u64).saturating_add(1);
    file.take(read_cap)
        .read_to_end(&mut bytes)
        .await
        .map_err(|e| format!("读取本地图片失败: {e}"))?;

    if bytes.len() > limit {
        return Err(format!("本地图片超过单图大小上限 (>{limit} B)，已中止读取"));
    }
    if detect_strict_image_format(&bytes).is_none() {
        return Err("本地文件未通过严格图片魔数校验，已拒绝读取".to_string());
    }
    Ok(bytes)
}

/// 解析允许 `get_image.file` 读取本机图片的受控媒体根目录白名单（P1-10）。
pub fn resolve_allowed_media_roots(explicit_roots: &[PathBuf]) -> Vec<PathBuf> {
    if !explicit_roots.is_empty() {
        return explicit_roots.to_vec();
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    for env_key in ["AGENT_SOUL_MEDIA_ROOT", "AURABOT_MEDIA_ROOT"] {
        if let Ok(raw) = std::env::var(env_key) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                roots.push(PathBuf::from(trimmed));
            }
        }
    }
    for env_key in ["AGENT_SOUL_AURABOT_DIR", "AURABOT_DATA_DIR"] {
        if let Ok(raw) = std::env::var(env_key) {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                let base = PathBuf::from(trimmed);
                for sub in [
                    "stickers",
                    "cache",
                    "generated",
                    "paintings",
                    "imagegen",
                    "media",
                    "qq-cache",
                ] {
                    roots.push(base.join(sub));
                }
            }
        }
    }
    roots.push(std::env::temp_dir().join("agent-soul-media"));
    roots
}

fn strip_verbatim_disk_prefix(path: PathBuf) -> Result<PathBuf, String> {
    let s = path.to_string_lossy();
    if s.starts_with(r"\\?\UNC\") || s.starts_with(r"\\?\unc\") {
        return Err("安全拦截：规范化路径指向 UNC 网络共享".to_string());
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        let b = rest.as_bytes();
        if b.len() >= 3
            && b[0].is_ascii_alphabetic()
            && b[1] == b':'
            && (b[2] == b'\\' || b[2] == b'/')
        {
            return Ok(PathBuf::from(rest));
        }
        return Err("安全拦截：规范化路径指向非法设备命名空间".to_string());
    }
    Ok(path)
}

/// 严格校验本地图片路径处于允许的受控媒体根目录内（通过 `canonicalize()` 防止 `..` 与符号链接越界）。
pub fn validate_local_image_within_roots(
    source: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf, String> {
    let local_path = validate_safe_local_image_source(source)?;
    if allowed_roots.is_empty() {
        return Err("安全拦截：未配置受控媒体根目录白名单，拒绝读取本机文件".to_string());
    }
    let canonical_target = std::fs::canonicalize(&local_path)
        .map_err(|e| format!("安全拦截：无法规范化本地媒体路径: {e}"))?;

    for root in allowed_roots {
        if let Ok(canonical_root) = std::fs::canonicalize(root) {
            if canonical_target.starts_with(&canonical_root) {
                return strip_verbatim_disk_prefix(canonical_target);
            }
        }
    }
    Err("安全拦截：本地媒体路径超出受控媒体根目录白名单（拒绝越界或符号链接逃逸）".to_string())
}

#[cfg(test)]
async fn validate_http_url_ssrf(url: &Url) -> Result<Option<(String, Vec<SocketAddr>)>, String> {
    validate_http_url_ssrf_with_mode(url, SsrfMode::Strict).await
}

async fn validate_http_url_ssrf_with_mode(
    url: &Url,
    mode: SsrfMode,
) -> Result<Option<(String, Vec<SocketAddr>)>, String> {
    let scheme = url.scheme();
    if scheme != "http" && scheme != "https" {
        return Err(format!("不支持的图片协议: {scheme}"));
    }
    let host = url
        .host()
        .ok_or_else(|| "图片 URL 缺少主机名".to_string())?;
    let port = url
        .port_or_known_default()
        .ok_or_else(|| "无法确定图片 URL 端口".to_string())?;

    match host {
        Host::Ipv4(v4) => {
            if is_blocked_ssrf_ip_for_host(IpAddr::V4(v4), None, mode) {
                return Err(format!("SSRF 防护拦截受限/内网 IPv4 地址: {v4}"));
            }
            Ok(None)
        }
        Host::Ipv6(v6) => {
            if is_blocked_ssrf_ip_for_host(IpAddr::V6(v6), None, mode) {
                return Err(format!("SSRF 防护拦截受限/内网 IPv6 地址: {v6}"));
            }
            Ok(None)
        }
        Host::Domain(domain) => {
            let lower = domain.trim().trim_end_matches('.').to_ascii_lowercase();
            if lower.is_empty()
                || lower == "localhost"
                || lower.ends_with(".localhost")
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
            {
                return Err(format!("SSRF 防护拦截本地/内网主机名: {domain}"));
            }
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((domain, port))
                .await
                .map_err(|e| format!("图片域名 DNS 解析失败 ({domain}): {e}"))?
                .collect();
            validate_resolved_ips_for_host(domain, &addrs, mode)?;
            Ok(Some((domain.to_string(), addrs)))
        }
    }
}

/// 安全拉取单张图片原始字节（默认 `SsrfMode::Strict`）：
/// - 支持 `base64://...`、`data:image/...;base64,...`；
/// - 当 `allow_local == true` 时支持本地绝对路径 / `file://`，且强制通过严格图片魔数校验；
/// - 对 `http://` / `https://` 采用 `redirect::Policy::none()` + 每跳 DNS/IP 严格分类阻断与 `resolve_to_addrs` 连接绑定。
pub async fn fetch_image_bytes_guarded(
    source: &str,
    max_bytes: usize,
    timeout_secs: u64,
    allow_local: bool,
) -> Result<Vec<u8>, String> {
    fetch_image_bytes_guarded_with_mode(
        source,
        max_bytes,
        timeout_secs,
        allow_local,
        SsrfMode::Strict,
    )
    .await
}

/// 带 `SsrfMode` 的安全拉取单张图片原始字节：
/// - 受信 QQ 官方媒体 CDN 允许放行本机 TUN Fake-IP (`198.18.0.0/15`) 且不强行 `.no_proxy()` 破坏本机代理/TUN 路由；
/// - 非白名单域名保持 `.no_proxy()` + `resolve_to_addrs` 连接绑定；
/// - 每一跳重定向均完整经过 SSRF 校验，并强制 8MB 流式上限与严格图片魔数校验。
pub async fn fetch_image_bytes_guarded_with_mode(
    source: &str,
    max_bytes: usize,
    timeout_secs: u64,
    allow_local: bool,
    ssrf_mode: SsrfMode,
) -> Result<Vec<u8>, String> {
    let trimmed = source.trim();
    if trimmed.is_empty() {
        return Err("图片来源为空".to_string());
    }
    let limit = max_bytes.max(1);
    let timeout_dur = Duration::from_secs(timeout_secs.max(1));

    // 1. base64:// 或 data:image/...;base64,...
    if let Some(rest) = trimmed.strip_prefix("base64://") {
        return decode_inline_base64_image(rest, limit);
    }
    if trimmed.len() > 5 && trimmed[..5].eq_ignore_ascii_case("data:") {
        if let Some((meta, b64)) = trimmed.split_once(',') {
            if meta.to_ascii_lowercase().contains(";base64") {
                return decode_inline_base64_image(b64, limit);
            }
        }
        return Err("仅支持 base64 编码的 data URI 图片".to_string());
    }

    // 2. file:// 或本地文件路径
    let is_http = trimmed.len() >= 7 && trimmed[..7].eq_ignore_ascii_case("http://")
        || trimmed.len() >= 8 && trimmed[..8].eq_ignore_ascii_case("https://");
    if !is_http {
        if !allow_local {
            return Err("未允许读取本地文件路径".to_string());
        }
        let local_path = validate_safe_local_image_source(trimmed)?;
        return read_local_image_strict(&local_path, limit).await;
    }

    // 3. HTTP(S) 逐跳防 SSRF 下载（每跳走 SSRF 校验；仅对非 QQ 官方媒体 CDN 强制 no_proxy）
    let fut = async move {
        let mut current_url = Url::parse(trimmed).map_err(|e| format!("无效的图片 URL: {e}"))?;

        for hop in 0..=MAX_IMAGE_REDIRECT_HOPS {
            let resolved_domain = validate_http_url_ssrf_with_mode(&current_url, ssrf_mode).await?;
            let is_trusted_qq_cdn = current_url
                .host_str()
                .map(is_trusted_qq_media_host)
                .unwrap_or(false);

            let mut builder = reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(timeout_secs.clamp(1, 8)))
                .timeout(timeout_dur);

            if !is_trusted_qq_cdn {
                builder = builder.no_proxy();
            }

            if let Some((ref dom, ref addrs)) = resolved_domain {
                builder = builder.resolve_to_addrs(dom, addrs);
            }

            let client = builder
                .build()
                .map_err(|e| format!("构建图片下载客户端失败: {e}"))?;

            let mut resp = client
                .get(current_url.clone())
                .header(
                    reqwest::header::USER_AGENT,
                    "Mozilla/5.0 (compatible; AgentSoulAuraBot/3.2)",
                )
                .send()
                .await
                .map_err(|e| format!("下载图片失败: {e}"))?;

            let status = resp.status();
            if status.is_redirection() {
                if hop >= MAX_IMAGE_REDIRECT_HOPS {
                    return Err(format!(
                        "图片下载重定向次数超过上限 ({MAX_IMAGE_REDIRECT_HOPS} 跳)"
                    ));
                }
                let loc = resp
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| {
                        format!("重定向响应 (HTTP {}) 缺少 Location 头", status.as_u16())
                    })?;
                current_url = current_url
                    .join(loc)
                    .map_err(|e| format!("解析重定向 Location 失败: {e}"))?;
                continue;
            }

            if !status.is_success() {
                return Err(format!("图片下载返回异常状态码 HTTP {}", status.as_u16()));
            }

            if let Some(cl) = resp.content_length() {
                if cl > limit as u64 {
                    return Err(format!(
                        "图片 Content-Length 超过单图上限 ({cl} > {limit} B)"
                    ));
                }
            }

            let mut buf = Vec::with_capacity(
                resp.content_length()
                    .map(|n| (n as usize).min(limit).min(512 * 1024))
                    .unwrap_or(16 * 1024),
            );
            while let Some(chunk) = resp
                .chunk()
                .await
                .map_err(|e| format!("读取图片响应体失败: {e}"))?
            {
                if buf.len().saturating_add(chunk.len()) > limit {
                    return Err(format!("图片体积超过单图上限 ({limit} B)，已中止下载"));
                }
                buf.extend_from_slice(&chunk);
            }

            if detect_strict_image_format(&buf).is_none() {
                return Err(
                    "下载内容未通过严格图片魔数校验（可能是 HTML 错误页或防盗链）".to_string(),
                );
            }
            return Ok(buf);
        }

        Err("图片下载重定向超限".to_string())
    };

    tokio::time::timeout(timeout_dur, fut)
        .await
        .map_err(|_| format!("图片下载超时 ({timeout_secs}s)"))?
}

fn looks_like_remote_or_inline_source(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    let lower = t.to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("base64://")
        || lower.starts_with("data:")
}

/// 依次按 `seg.url → seg.file (仅远程/内联，绝不直接读本地文件) → onebot.get_image(seg.file)`（的 `base64/file/url`）解析单张入站图片字节。
/// `get_image.file` 若指向本机文件，强制校验位于受控媒体根目录白名单内（P1-10）。
pub async fn resolve_inbound_segment_bytes(
    seg: &InboundMediaSegment,
    onebot: Option<&OneBotClient>,
    max_bytes: usize,
    timeout_secs: u64,
) -> Result<Vec<u8>, String> {
    let allowed_roots = resolve_allowed_media_roots(&[]);
    resolve_inbound_segment_bytes_with_options(
        seg,
        onebot,
        &allowed_roots,
        max_bytes,
        timeout_secs,
        SsrfMode::Strict,
    )
    .await
}

/// 带显式受控媒体根目录白名单的入站图片解析入口（默认 `SsrfMode::Strict`）。
pub async fn resolve_inbound_segment_bytes_in_roots(
    seg: &InboundMediaSegment,
    onebot: Option<&OneBotClient>,
    allowed_media_roots: &[PathBuf],
    max_bytes: usize,
    timeout_secs: u64,
) -> Result<Vec<u8>, String> {
    resolve_inbound_segment_bytes_with_options(
        seg,
        onebot,
        allowed_media_roots,
        max_bytes,
        timeout_secs,
        SsrfMode::Strict,
    )
    .await
}

/// 带显式受控媒体根目录白名单与 `SsrfMode` 的入站图片解析入口。
pub async fn resolve_inbound_segment_bytes_with_options(
    seg: &InboundMediaSegment,
    onebot: Option<&OneBotClient>,
    allowed_media_roots: &[PathBuf],
    max_bytes: usize,
    timeout_secs: u64,
    ssrf_mode: SsrfMode,
) -> Result<Vec<u8>, String> {
    let mut errors: Vec<String> = Vec::new();

    // 1. 优先 seg.url（网络地址，禁用本地路径）
    if let Some(ref url) = seg.url {
        let u = url.trim();
        if !u.is_empty() {
            match fetch_image_bytes_guarded_with_mode(u, max_bytes, timeout_secs, false, ssrf_mode)
                .await
            {
                Ok(bytes) => return Ok(bytes),
                Err(e) => errors.push(format!("seg.url: {e}")),
            }
        }
    }

    // 2. 尝试不可信入站 seg.file：严禁 allow_local=true，仅允许 http(s):// / base64:// / data:
    let file_trimmed = seg.file.trim();
    if !file_trimmed.is_empty() {
        if is_unc_or_device_path_str(file_trimmed) {
            errors.push("seg.file: 安全拦截 UNC/设备/远程 file:// 路径".to_string());
            return Err(errors.join("; "));
        }
        if looks_like_remote_or_inline_source(file_trimmed) {
            match fetch_image_bytes_guarded_with_mode(
                file_trimmed,
                max_bytes,
                timeout_secs,
                false,
                ssrf_mode,
            )
            .await
            {
                Ok(bytes) => return Ok(bytes),
                Err(e) => errors.push(format!("seg.file: {e}")),
            }
        }
    }

    // 3. 回退本地受信 OneBot get_image(seg.file) 的 base64 / file / url
    //    P1-10：get_image.file 本地文件必须严格通过 `validate_local_image_within_roots` 受控根目录校验
    if let Some(client) = onebot {
        if !file_trimmed.is_empty() {
            match client.get_image(file_trimmed).await {
                Ok(data) => {
                    if let Some(b64) = data
                        .get("base64")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        let prefixed = if b64.starts_with("base64://")
                            || b64.to_ascii_lowercase().starts_with("data:")
                        {
                            b64.to_string()
                        } else {
                            format!("base64://{b64}")
                        };
                        match fetch_image_bytes_guarded_with_mode(
                            &prefixed,
                            max_bytes,
                            timeout_secs,
                            false,
                            ssrf_mode,
                        )
                        .await
                        {
                            Ok(bytes) => return Ok(bytes),
                            Err(e) => errors.push(format!("get_image.base64: {e}")),
                        }
                    }
                    if let Some(f) = data
                        .get("file")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        if looks_like_remote_or_inline_source(f) {
                            match fetch_image_bytes_guarded_with_mode(
                                f,
                                max_bytes,
                                timeout_secs,
                                false,
                                ssrf_mode,
                            )
                            .await
                            {
                                Ok(bytes) => return Ok(bytes),
                                Err(e) => errors.push(format!("get_image.file: {e}")),
                            }
                        } else {
                            match validate_local_image_within_roots(f, allowed_media_roots) {
                                Ok(canon_path) => {
                                    match read_local_image_strict(&canon_path, max_bytes).await {
                                        Ok(bytes) => return Ok(bytes),
                                        Err(e) => errors.push(format!("get_image.file: {e}")),
                                    }
                                }
                                Err(e) => errors.push(format!("get_image.file: {e}")),
                            }
                        }
                    }
                    if let Some(u) = data
                        .get("url")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        match fetch_image_bytes_guarded_with_mode(
                            u,
                            max_bytes,
                            timeout_secs,
                            false,
                            ssrf_mode,
                        )
                        .await
                        {
                            Ok(bytes) => return Ok(bytes),
                            Err(e) => errors.push(format!("get_image.url: {e}")),
                        }
                    }
                }
                Err(e) => errors.push(format!("onebot.get_image: {e}")),
            }
        }
    }

    if errors.is_empty() {
        Err("入站图片段缺少可用 url/file 信息".to_string())
    } else {
        Err(errors.join("; "))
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
        let sent_by_file =
            send_segments(chat_id, vec![OneBotSegment::image(file_url)], label).await;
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
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| b.1.use_count.cmp(&a.1.use_count))
        });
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

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn sample_png() -> Vec<u8> {
        vec![
            0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, b'I', b'H',
            b'D', b'R',
        ]
    }

    fn build_minimal_gif(frame_count: usize) -> Vec<u8> {
        let mut buf = Vec::new();
        // Header: GIF89a
        buf.extend_from_slice(b"GIF89a");
        // Logical Screen Descriptor: 1x1, GCT flag=1 (size=0 => 2 colors = 6 bytes)
        buf.extend_from_slice(&[0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00]);
        // Global Color Table (2 * 3 = 6 bytes)
        buf.extend_from_slice(&[0x00, 0x00, 0x00, 0xFF, 0xFF, 0xFF]);
        for _ in 0..frame_count {
            // Graphic Control Extension (0x21 0xF9 len=4 ...)
            buf.extend_from_slice(&[0x21, 0xF9, 0x04, 0x00, 0x0A, 0x00, 0x00, 0x00]);
            // Image Descriptor (0x2C + 9 bytes, no LCT)
            buf.extend_from_slice(&[0x2C, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
            // LZW minimum code size = 2, sub-block len=2, 2 bytes data, terminator=0
            buf.extend_from_slice(&[0x02, 0x02, 0x44, 0x01, 0x00]);
        }
        // Trailer
        buf.push(0x3B);
        buf
    }

    #[test]
    fn test_strict_image_format_valid_and_invalid() {
        assert_eq!(
            detect_strict_image_format(&sample_png()).map(|f| f.mime),
            Some("image/png")
        );
        assert_eq!(
            detect_strict_image_format(&[0xFF, 0xD8, 0xFF, 0xE0]).map(|f| f.mime),
            Some("image/jpeg")
        );
        assert_eq!(
            detect_strict_image_format(b"GIF89a\x01\x00").map(|f| f.mime),
            Some("image/gif")
        );
        assert_eq!(
            detect_strict_image_format(b"RIFF\x10\x00\x00\x00WEBPVP8 ").map(|f| f.mime),
            Some("image/webp")
        );

        // 非法数据（HTML、JSON、空切片、截断魔数）严禁误认
        assert!(
            detect_strict_image_format(b"<!DOCTYPE html><html><body>403</body></html>").is_none()
        );
        assert!(detect_strict_image_format(b"{\"error\":\"forbidden\"}").is_none());
        assert!(detect_strict_image_format(b"").is_none());
        assert!(detect_strict_image_format(b"\x89PNG").is_none());
        assert!(detect_strict_image_format(b"RIFF\x10\x00\x00\x00WAVEfmt ").is_none());
    }

    #[test]
    fn test_count_gif_frames_single_and_multi() {
        let single = build_minimal_gif(1);
        assert_eq!(count_gif_frames(&single), 1);
        let enc_single = EncodedTurnImage::from_bytes(&single, Some("static.gif".into())).unwrap();
        assert!(!enc_single.is_animated);
        assert_eq!(enc_single.media_type, "image/gif");

        let multi = build_minimal_gif(3);
        assert_eq!(count_gif_frames(&multi), 3);
        let enc_multi = EncodedTurnImage::from_bytes(&multi, Some("anim.gif".into())).unwrap();
        assert!(enc_multi.is_animated);

        // 非 GIF 返回 0
        assert_eq!(count_gif_frames(&sample_png()), 0);
        assert_eq!(count_gif_frames(b"<html></html>"), 0);
    }

    #[test]
    fn test_ssrf_ip_rules() {
        // 必须拦截的内网 / 回环 / 云元数据 / fake-IP (198.18.0.0/15) / IPv4-mapped / NAT64 / 6to4
        for blocked in [
            "127.0.0.1",
            "127.0.0.53",
            "169.254.169.254",
            "192.168.1.1",
            "10.0.0.1",
            "172.16.0.1",
            "100.64.0.1",
            "0.0.0.0",
            "198.18.0.1",
            "198.19.255.254",
            "224.0.0.1",
            "::1",
            "::",
            "fc00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:192.168.1.1",
            "::ffff:198.18.0.1",
            "64:ff9b::127.0.0.1",
            "64:ff9b::169.254.169.254",
            "64:ff9b:1::1",
            "2002:7f00:0001::1",
        ] {
            let ip: IpAddr = blocked.parse().unwrap();
            assert!(is_blocked_ssrf_ip(ip), "expected SSRF block for {blocked}");
        }

        // 仅放行真实公网 IP
        for allowed in ["8.8.8.8", "114.114.114.114", "2606:4700:4700::1111"] {
            let ip: IpAddr = allowed.parse().unwrap();
            assert!(!is_blocked_ssrf_ip(ip), "expected SSRF allow for {allowed}");
        }
    }

    #[tokio::test]
    async fn test_fetch_image_bytes_guarded_ssrf_and_local_magic() {
        // 1. 回环与云元数据 URL 必须被 SSRF 拦截
        let err_loopback = fetch_image_bytes_guarded("http://127.0.0.1:8080/a.png", 1024, 5, false)
            .await
            .unwrap_err();
        assert!(err_loopback.contains("SSRF"));

        let err_meta =
            fetch_image_bytes_guarded("http://169.254.169.254/latest/meta-data/", 1024, 5, false)
                .await
                .unwrap_err();
        assert!(err_meta.contains("SSRF"));

        let err_v6mapped =
            fetch_image_bytes_guarded("http://[::ffff:127.0.0.1]:80/a.png", 1024, 5, false)
                .await
                .unwrap_err();
        assert!(err_v6mapped.contains("SSRF"));

        // 2. 本地文件：allow_local=false 拒绝；allow_local=true 时合法 PNG 放行、非图片文本拒绝
        let tmp = std::env::temp_dir().join(format!("as-media-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let png_path = tmp.join("ok.png");
        let txt_path = tmp.join("secret.txt");
        std::fs::write(&png_path, sample_png()).unwrap();
        std::fs::write(&txt_path, b"API_KEY=do-not-leak").unwrap();

        assert!(
            fetch_image_bytes_guarded(&png_path.to_string_lossy(), 1024, 5, false)
                .await
                .is_err()
        );
        let ok_bytes = fetch_image_bytes_guarded(&png_path.to_string_lossy(), 1024, 5, true)
            .await
            .expect("valid local PNG should be allowed");
        assert_eq!(ok_bytes, sample_png());

        let bad_local = fetch_image_bytes_guarded(&txt_path.to_string_lossy(), 1024, 5, true)
            .await
            .unwrap_err();
        assert!(bad_local.contains("魔数"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_resolve_inbound_segment_bytes_via_onebot_get_image() {
        // 启动一个本地 mock OneBot HTTP 服务，响应 /get_image 返回 base64 PNG
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let png_b64 = B64.encode(sample_png());
        let expected_png = sample_png();

        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(req.contains("POST /get_image "));
            assert!(req.contains("ABC123.png"));
            let body = serde_json::json!({
                "status": "ok",
                "retcode": 0,
                "data": { "base64": png_b64 }
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });

        let client = OneBotClient::new(format!("http://{addr}"), "", "", "");
        let seg = InboundMediaSegment {
            seg_type: "image".into(),
            file: "ABC123.png".into(),
            url: None,
            summary: None,
            sub_type: Some(0),
            emoji_id: None,
        };

        let bytes = resolve_inbound_segment_bytes(&seg, Some(&client), MAX_SINGLE_IMAGE_BYTES, 5)
            .await
            .expect("should resolve via onebot.get_image");
        assert_eq!(bytes, expected_png);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn test_p0_block_unc_device_and_remote_file_urls() {
        let evil_paths = [
            r"\\attacker.example\share\a.png",
            r"//attacker.example/share/a.png",
            "file://attacker/share/a.png",
            r"\\?\C:\Windows\a.png",
            r"\\.\pipe\test",
            r"\??\C:\Windows\a.png",
            &["C:", "Users", "demo", "..", "Windows", "a.png"].join("\\"),
        ];

        for bad in evil_paths {
            assert!(
                validate_safe_local_image_source(bad).is_err(),
                "validate_safe_local_image_source must reject: {bad}"
            );
            assert!(
                fetch_image_bytes_guarded(bad, MAX_SINGLE_IMAGE_BYTES, 5, true)
                    .await
                    .is_err(),
                "fetch_image_bytes_guarded(allow_local=true) must reject: {bad}"
            );
            let seg = InboundMediaSegment {
                seg_type: "image".into(),
                file: bad.to_string(),
                url: None,
                summary: None,
                sub_type: Some(0),
                emoji_id: None,
            };
            assert!(
                resolve_inbound_segment_bytes(&seg, None, MAX_SINGLE_IMAGE_BYTES, 5)
                    .await
                    .is_err(),
                "resolve_inbound_segment_bytes must reject untrusted seg.file: {bad}"
            );
        }
    }

    #[tokio::test]
    async fn test_p0_untrusted_seg_file_cannot_read_local_host_png_but_trusted_get_image_can() {
        let tmp = std::env::temp_dir().join(format!("as-media-p0-{}", uuid::Uuid::new_v4()));
        let allowed_root = tmp.join("allowed-media");
        let outside_dir = tmp.join("outside-host");
        std::fs::create_dir_all(&allowed_root).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let allowed_png = allowed_root.join("qq_cache_ok.png");
        let outside_png = outside_dir.join("private_host.png");
        let expected_png = sample_png();
        std::fs::write(&allowed_png, &expected_png).unwrap();
        std::fs::write(&outside_png, &expected_png).unwrap();
        let allowed_path_str = allowed_png.to_string_lossy().to_string();
        let outside_path_str = outside_png.to_string_lossy().to_string();
        let host_file_url = path_to_file_url(&allowed_png);

        // 1. 不可信入站 seg.file 传入宿主机真实存在的 PNG 绝对路径或 file:/// URL：必须被拒绝！
        for untrusted in [&allowed_path_str, &outside_path_str, &host_file_url] {
            let seg = InboundMediaSegment {
                seg_type: "image".into(),
                file: untrusted.clone(),
                url: None,
                summary: None,
                sub_type: Some(0),
                emoji_id: None,
            };
            let res = resolve_inbound_segment_bytes_in_roots(
                &seg,
                None,
                &[allowed_root.clone()],
                MAX_SINGLE_IMAGE_BYTES,
                5,
            )
            .await;
            assert!(
                res.is_err(),
                "untrusted seg.file must NEVER read host local file: {untrusted}"
            );
        }

        // 2. 通过本地受信 OneBot get_image 返回位于受控根目录内的本地合法 PNG：必须正常通过！
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_path = allowed_path_str.clone();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]);
            assert!(req.contains("POST /get_image "));
            let body = serde_json::json!({
                "status": "ok",
                "retcode": 0,
                "data": { "file": srv_path }
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });

        let client = OneBotClient::new(format!("http://{addr}"), "", "", "");
        let seg_via_onebot = InboundMediaSegment {
            seg_type: "image".into(),
            file: "QQ_CACHE_ID_001.png".into(),
            url: None,
            summary: None,
            sub_type: Some(0),
            emoji_id: None,
        };
        let bytes = resolve_inbound_segment_bytes_in_roots(
            &seg_via_onebot,
            Some(&client),
            &[allowed_root.clone()],
            MAX_SINGLE_IMAGE_BYTES,
            5,
        )
        .await
        .expect("trusted onebot.get_image returning PNG inside allowed media root should succeed");
        assert_eq!(bytes, expected_png);
        server.await.unwrap();

        // 3. P1-10：get_image.file 返回受控根目录之外的宿主机 PNG，必须被根目录白名单硬拦截！
        let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr2 = listener2.local_addr().unwrap();
        let srv_outside = outside_path_str.clone();
        let server2 = tokio::spawn(async move {
            let (mut sock, _) = listener2.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let _ = sock.read(&mut buf).await.unwrap();
            let body = serde_json::json!({
                "status": "ok",
                "retcode": 0,
                "data": { "file": srv_outside }
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        });
        let client2 = OneBotClient::new(format!("http://{addr2}"), "", "", "");
        let err_outside = resolve_inbound_segment_bytes_in_roots(
            &seg_via_onebot,
            Some(&client2),
            &[allowed_root.clone()],
            MAX_SINGLE_IMAGE_BYTES,
            5,
        )
        .await
        .expect_err("get_image.file outside allowed media root MUST be rejected");
        assert!(err_outside.contains("受控媒体根目录"));
        server2.await.unwrap();

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_p1_10_ssrf_blocks_fake_ip_nat64_internal_hosts_and_root_traversal() {
        for blocked_url in [
            "http://198.18.0.1/fake-ip.png",
            "https://198.19.12.34:443/a.png",
            "http://[64:ff9b::127.0.0.1]/nat64.png",
            "http://[64:ff9b::169.254.169.254]/meta",
            "http://[2002:7f00:0001::1]/6to4.png",
            "http://localhost/local.png",
            "http://metadata.internal/latest",
        ] {
            let err = fetch_image_bytes_guarded(blocked_url, 1024, 3, false)
                .await
                .expect_err(&format!("expected SSRF block for {blocked_url}"));
            assert!(
                err.contains("SSRF"),
                "expected SSRF error for {blocked_url}, got: {err}"
            );
        }

        // 重定向 Location 跳转至 fake-IP / 元数据 / 内网 IPv6 时每一跳必须被 validate_http_url_ssrf 拦截
        let base_url = Url::parse("https://cdn.example.com/img/1.png").unwrap();
        for redir_loc in [
            "http://198.18.0.1/internal.png",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::ffff:127.0.0.1]/loopback.png",
            "http://[64:ff9b::10.0.0.1]/nat64-priv.png",
        ] {
            let next_url = base_url.join(redir_loc).unwrap();
            let err = validate_http_url_ssrf(&next_url)
                .await
                .expect_err(&format!("redirect target must be blocked: {redir_loc}"));
            assert!(err.contains("SSRF"));
        }

        // validate_local_image_within_roots：拒绝空根目录、越界路径与 `..` 遍历
        let tmp = std::env::temp_dir().join(format!("as-media-root-{}", uuid::Uuid::new_v4()));
        let root = tmp.join("root");
        let sibling = tmp.join("sibling");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();
        let ok_file = root.join("ok.png");
        let esc_file = sibling.join("esc.png");
        std::fs::write(&ok_file, sample_png()).unwrap();
        std::fs::write(&esc_file, sample_png()).unwrap();

        assert!(validate_local_image_within_roots(&ok_file.to_string_lossy(), &[]).is_err());
        assert!(
            validate_local_image_within_roots(&esc_file.to_string_lossy(), &[root.clone()])
                .is_err()
        );
        let trav = format!("{}\\..\\sibling\\esc.png", root.to_string_lossy());
        assert!(validate_local_image_within_roots(&trav, &[root.clone()]).is_err());
        assert!(
            validate_local_image_within_roots(&ok_file.to_string_lossy(), &[root.clone()]).is_ok()
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_p0_read_local_image_strict_size_cap_rejects_oversized() {
        let tmp = std::env::temp_dir().join(format!("as-media-cap-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let big_png = tmp.join("oversized.png");
        let mut data = sample_png();
        data.resize(4096, 0xAB);
        std::fs::write(&big_png, &data).unwrap();

        // max_bytes = 1024，文件 4096 字节：必须拒绝
        let err = read_local_image_strict(&big_png, 1024).await.unwrap_err();
        assert!(err.contains("上限"));

        // max_bytes = 4096：刚好通过
        let ok = read_local_image_strict(&big_png, 4096)
            .await
            .expect("exact limit should succeed");
        assert_eq!(ok.len(), 4096);

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_trusted_qq_media_host_and_fake_ip_ssrf_policy() {
        // 1. QQ 官方媒体 CDN 白名单判定（大小写不敏感、去掉尾点）
        for trusted in [
            "multimedia.nt.qq.com.cn",
            "MULTIMEDIA.NT.QQ.COM.CN.",
            "rkey.nt.qq.com.cn",
            "multimedia.nt.qq.com",
            "gchat.qpic.cn",
            "c2cpicdw.qpic.cn",
            "p.qlogo.cn",
            "q1.qlogo.cn",
            "q2.qlogo.cn",
            "imgcache.gtimg.cn",
            "a1.photo.store.qq.com",
            "sz.ftn.qq.com",
        ] {
            assert!(
                is_trusted_qq_media_host(trusted),
                "expected trusted QQ media host: {trusted}"
            );
        }

        // 陌生域名 / 伪造后缀严禁误放行
        for untrusted in [
            "",
            ".qpic.cn",
            "qpic.cn",
            "myqpic.cn",
            "qq.com",
            "evil.example.com",
            "multimedia.nt.qq.com.cn.evil.com",
            "gchat.qpic.cn.attacker.org",
            "localhost",
            "198.18.1.3",
        ] {
            assert!(
                !is_trusted_qq_media_host(untrusted),
                "expected untrusted host: {untrusted}"
            );
        }

        // 2. TUN Fake-IP (198.18.1.3) 放行矩阵
        let fake_ip: SocketAddr = "198.18.1.3:443".parse().unwrap();
        // QQ CDN 在 strict / balanced 下均放行 Fake-IP
        assert!(
            validate_resolved_ips_for_host("multimedia.nt.qq.com.cn", &[fake_ip], SsrfMode::Strict)
                .is_ok()
        );
        assert!(
            validate_resolved_ips_for_host("gchat.qpic.cn", &[fake_ip], SsrfMode::Strict).is_ok()
        );
        // 未知域名命中 198.18.1.3：strict 严禁拦截，balanced 允许放行
        let err_unknown_strict =
            validate_resolved_ips_for_host("unknown.example.com", &[fake_ip], SsrfMode::Strict)
                .expect_err("unknown host resolving to fake-ip must be blocked in strict mode");
        assert!(err_unknown_strict.contains("SSRF"));
        assert!(
            validate_resolved_ips_for_host("unknown.example.com", &[fake_ip], SsrfMode::Balanced)
                .is_ok()
        );

        // 3. 真实内网/回环/元数据/IPv6 ULA 无论是否白名单域名、无论 strict 还是 balanced，永远严格拦截！
        for always_blocked in [
            "127.0.0.1:443",
            "10.0.0.1:443",
            "172.16.0.1:443",
            "192.168.1.1:443",
            "169.254.169.254:80",
            "0.0.0.0:80",
            "100.64.0.1:80",
            "[::1]:443",
            "[fc00::1]:443",
            "[fe80::1]:443",
        ] {
            let addr: SocketAddr = always_blocked.parse().unwrap();
            for host in ["multimedia.nt.qq.com.cn", "unknown.example.com"] {
                for mode in [SsrfMode::Strict, SsrfMode::Balanced] {
                    let err = validate_resolved_ips_for_host(host, &[addr], mode)
                        .expect_err(&format!(
                            "must always block {always_blocked} for host={host} mode={mode:?}"
                        ));
                    assert!(err.contains("SSRF"));
                }
            }
        }
    }
}
