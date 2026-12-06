//! 图片输入（DESIGN.md §2.11「图片输入」，照仓库 `server.mjs:174-255`）：每次最多 6 张；单张解码后不超过 4MB，
//! 合计不超过 12MB；只收 png、jpeg、gif、webp，并检查文件头。帧里照仓库用 base64 原样内联保存（`{mediaType, data}`）。

use serde_json::{Value, json};

pub const MAX_IMAGES: usize = 6;
pub const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: usize = 12 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ImageError(pub String);

/// 按文件头认出媒体类型。
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// 校验并转成帧里的 `images` 数组。`encode` 负责 base64（soul-core 不带编码库，由调用方给）。
pub fn to_frame_images(images: &[(String, Vec<u8>)], encode: impl Fn(&[u8]) -> String) -> Result<Vec<Value>, ImageError> {
    if images.len() > MAX_IMAGES {
        return Err(ImageError(format!("每次最多 {MAX_IMAGES} 张图，这次有 {} 张", images.len())));
    }
    let mut total = 0usize;
    let mut out = Vec::new();
    for (i, (declared, bytes)) in images.iter().enumerate() {
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(ImageError(format!("第 {} 张图超过 4MB", i + 1)));
        }
        total += bytes.len();
        if total > MAX_TOTAL_BYTES {
            return Err(ImageError("这几张图加起来超过 12MB".into()));
        }
        let Some(real) = sniff(bytes) else {
            return Err(ImageError(format!("第 {} 张不是 png / jpeg / gif / webp（看文件头）", i + 1)));
        };
        let declared = declared.trim().to_lowercase();
        let declared = if declared == "image/jpg" { "image/jpeg".to_string() } else { declared };
        if !declared.is_empty() && declared != real {
            return Err(ImageError(format!("第 {} 张声明是 {declared}，文件头是 {real}", i + 1)));
        }
        out.push(json!({"mediaType": real, "data": encode(bytes)}));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> Vec<u8> {
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        v.extend_from_slice(&[0u8; 16]);
        v
    }

    #[test]
    fn limits_and_magic_checked() {
        let enc = |b: &[u8]| format!("{}字节", b.len());
        let ok = to_frame_images(&[("image/png".into(), png()), ("".into(), b"GIF89a....".to_vec())], enc).unwrap();
        assert_eq!(ok[0], json!({"mediaType": "image/png", "data": "24字节"}));
        assert_eq!(ok[1]["mediaType"], "image/gif");
        let seven: Vec<(String, Vec<u8>)> = (0..7).map(|_| ("image/png".to_string(), png())).collect();
        assert!(to_frame_images(&seven, enc).is_err());
        assert!(to_frame_images(&[("image/png".into(), b"not an image".to_vec())], enc).is_err(), "文件头不对");
        assert!(to_frame_images(&[("image/jpeg".into(), png())], enc).is_err(), "声明和文件头不符");
        let mut big = png();
        big.resize(MAX_IMAGE_BYTES + 1, 0);
        assert!(to_frame_images(&[("image/png".into(), big)], enc).is_err());
        let mut three_mb = png();
        three_mb.resize(3_500_000, 0);
        let four: Vec<(String, Vec<u8>)> = (0..4).map(|_| ("image/png".to_string(), three_mb.clone())).collect();
        assert!(to_frame_images(&four, enc).is_err(), "合计超过 12MB");
    }
}
