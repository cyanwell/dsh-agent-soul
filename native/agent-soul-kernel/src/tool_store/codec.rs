//! Pure-Rust codecs and safety primitives for Domain 5 rolling tool-log shards.
//!
//! Zero C/C++ bindings:
//! - Pure Rust deflate (`flate2` with `rust_backend` / `miniz_oxide`)
//! - Bounded streaming decompression (`MAX_DECOMPRESS_BYTES` bomb guard)
//! - Pure Rust IEEE CRC32 and FIPS 180-4 SHA-256
//! - UTF-8 character-boundary safe slicing (never panics on multibyte CJK text)

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use std::io::{Read, Write};

/// Hard ceiling for single payload decompression (32 MiB) to prevent decompression bombs.
pub const MAX_DECOMPRESS_BYTES: usize = 32 * 1024 * 1024;

/// Threshold above which raw args/output payloads are deflate-compressed (4 KiB).
pub const COMPRESS_THRESHOLD_BYTES: usize = 4 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayloadCodec {
    Plain = 0,
    Deflate = 1,
}

impl PayloadCodec {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Plain => "plain",
            Self::Deflate => "deflate",
        }
    }

    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Plain),
            1 => Some(Self::Deflate),
            _ => None,
        }
    }
}

/// Encodes payload with pure-Rust deflate when larger than `COMPRESS_THRESHOLD_BYTES`
/// and when compression actually shrinks the payload.
pub fn encode_payload(raw: &[u8]) -> Result<(PayloadCodec, Vec<u8>), String> {
    if raw.len() <= COMPRESS_THRESHOLD_BYTES {
        return Ok((PayloadCodec::Plain, raw.to_vec()));
    }
    let mut enc = DeflateEncoder::new(Vec::with_capacity(raw.len() / 2), Compression::fast());
    enc.write_all(raw)
        .map_err(|e| format!("deflate write failed: {}", e))?;
    let compressed = enc
        .finish()
        .map_err(|e| format!("deflate finish failed: {}", e))?;
    if compressed.len() < raw.len() {
        Ok((PayloadCodec::Deflate, compressed))
    } else {
        Ok((PayloadCodec::Plain, raw.to_vec()))
    }
}

/// Decodes payload with strict streaming byte cap (`max_bytes`) to block decompression bombs.
pub fn decode_payload(
    codec: PayloadCodec,
    blob: &[u8],
    max_bytes: usize,
) -> Result<Vec<u8>, DecodeError> {
    let limit = max_bytes.min(MAX_DECOMPRESS_BYTES);
    match codec {
        PayloadCodec::Plain => {
            if blob.len() > limit {
                return Err(DecodeError::LimitExceeded { limit });
            }
            Ok(blob.to_vec())
        }
        PayloadCodec::Deflate => {
            let decoder = DeflateDecoder::new(blob);
            let mut limited = decoder.take((limit as u64).saturating_add(1));
            let mut out = Vec::new();
            limited
                .read_to_end(&mut out)
                .map_err(|e| DecodeError::Corrupt(format!("deflate decode failed: {}", e)))?;
            if out.len() > limit {
                return Err(DecodeError::LimitExceeded { limit });
            }
            Ok(out)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    LimitExceeded { limit: usize },
    Corrupt(String),
}

/// Pure-Rust IEEE 802.3 CRC32 (tableless bitwise-unrolled byte loop; zero dependencies).
pub fn crc32_ieee(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Pure-Rust FIPS 180-4 SHA-256 returning lowercase 64-char hex.
pub struct Sha256 {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_bytes: u64,
}

const SHA256_K: [u32; 64] = [
    0x428a_2f98,
    0x7137_4491,
    0xb5c0_fbcf,
    0xe9b5_dba5,
    0x3956_c25b,
    0x59f1_11f1,
    0x923f_82a4,
    0xab1c_5ed5,
    0xd807_aa98,
    0x1283_5b01,
    0x2431_85be,
    0x550c_7dc3,
    0x72be_5d74,
    0x80de_b1fe,
    0x9bdc_06a7,
    0xc19b_f174,
    0xe49b_69c1,
    0xefbe_4786,
    0x0fc1_9dc6,
    0x240c_a1cc,
    0x2de9_2c6f,
    0x4a74_84aa,
    0x5cb0_a9dc,
    0x76f9_88da,
    0x983e_5152,
    0xa831_c66d,
    0xb003_27c8,
    0xbf59_7fc7,
    0xc6e0_0bf3,
    0xd5a7_9147,
    0x06ca_6351,
    0x1429_2967,
    0x27b7_0a85,
    0x2e1b_2138,
    0x4d2c_6dfc,
    0x5338_0d13,
    0x650a_7354,
    0x766a_0abb,
    0x81c2_c92e,
    0x9272_2c85,
    0xa2bf_e8a1,
    0xa81a_664b,
    0xc24b_8b70,
    0xc76c_51a3,
    0xd192_e819,
    0xd699_0624,
    0xf40e_3585,
    0x106a_a070,
    0x19a4_c116,
    0x1e37_6c08,
    0x2748_774c,
    0x34b0_bcb5,
    0x391c_0cb3,
    0x4ed8_aa4a,
    0x5b9c_ca4f,
    0x682e_6ff3,
    0x748f_82ee,
    0x78a5_636f,
    0x84c8_7814,
    0x8cc7_0208,
    0x90be_fffa,
    0xa450_6ceb,
    0xbef9_a3f7,
    0xc671_78f2,
];

impl Sha256 {
    pub fn new() -> Self {
        Self {
            state: [
                0x6a09_e667,
                0xbb67_ae85,
                0x3c6e_f372,
                0xa54f_f53a,
                0x510e_527f,
                0x9b05_688c,
                0x1f83_d9ab,
                0x5be0_cd19,
            ],
            buf: [0u8; 64],
            buf_len: 0,
            total_bytes: 0,
        }
    }

    pub fn update(&mut self, mut input: &[u8]) {
        self.total_bytes = self.total_bytes.saturating_add(input.len() as u64);
        if self.buf_len > 0 {
            let need = 64usize.saturating_sub(self.buf_len);
            let take = need.min(input.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&input[..take]);
            self.buf_len += take;
            input = &input[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }
        while input.len() >= 64 {
            let mut block = [0u8; 64];
            block.copy_from_slice(&input[..64]);
            Self::compress(&mut self.state, &block);
            input = &input[64..];
        }
        if !input.is_empty() {
            self.buf[..input.len()].copy_from_slice(input);
            self.buf_len = input.len();
        }
    }

    pub fn finalize_hex(mut self) -> String {
        let total_bits = self.total_bytes.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            for b in &mut self.buf[self.buf_len..64] {
                *b = 0;
            }
            let block = self.buf;
            Self::compress(&mut self.state, &block);
            self.buf = [0u8; 64];
            self.buf_len = 0;
        }
        for b in &mut self.buf[self.buf_len..56] {
            *b = 0;
        }
        self.buf[56..64].copy_from_slice(&total_bits.to_be_bytes());
        let block = self.buf;
        Self::compress(&mut self.state, &block);

        let mut out = String::with_capacity(64);
        for word in self.state {
            use std::fmt::Write as _;
            let _ = write!(out, "{:08x}", word);
        }
        out
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, slot) in w.iter_mut().enumerate().take(16) {
            let j = i * 4;
            *slot = u32::from_be_bytes([block[j], block[j + 1], block[j + 2], block[j + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
}

#[cfg(test)]
pub fn sha256_bytes_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize_hex()
}

pub fn sha256_file_hex(path: &std::path::Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize_hex())
}

/// Safely truncates a UTF-8 string to at most `max_bytes` bytes without splitting any character.
pub fn safe_truncate_utf8(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Counts text lines consistently with Node/store convention.
pub fn count_text_lines(text: &str) -> u32 {
    if text.is_empty() {
        return 0;
    }
    let nl = text.as_bytes().iter().filter(|&&b| b == b'\n').count();
    let total = if text.ends_with('\n') { nl } else { nl + 1 };
    u32::try_from(total).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sha256_nist_vectors() {
        assert_eq!(
            sha256_bytes_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_bytes_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn test_crc32_standard_vector() {
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn test_utf8_safe_truncation_cjk() {
        let s = "你好世界AgentSoul工具折叠";
        for cap in 0..=s.len() {
            let cut = safe_truncate_utf8(s, cap);
            assert!(cut.len() <= cap);
            assert!(s.starts_with(cut));
        }
    }

    #[test]
    fn test_deflate_roundtrip_and_bomb_guard() {
        // Large repetitive payload (>4KB) compresses well and triggers bomb guard when limit < raw len
        let big = "工具输出日志行 repeat-line-0123456789\n".repeat(400);
        let (codec, blob) = encode_payload(big.as_bytes()).expect("encode");
        assert_eq!(codec, PayloadCodec::Deflate);
        assert!(blob.len() < big.len());

        let restored = decode_payload(codec, &blob, MAX_DECOMPRESS_BYTES).expect("decode");
        assert_eq!(restored, big.as_bytes());

        // Enforce strict decompression bomb cap
        let err = decode_payload(codec, &blob, 1024);
        assert_eq!(err, Err(DecodeError::LimitExceeded { limit: 1024 }));
    }
}
