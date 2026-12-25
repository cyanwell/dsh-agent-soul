//! ECHO-T0 三进制记忆加速内核（AgentSoul v3.3.0 Wave 2）
//!
//! 严格对齐 `docs/RFC-v3.3-TERNARY-ECHO-AND-HARNESS-EVOLUTION.md` 第 6.1 节与第 7 章定案：
//! - 算法：Centered（全局均值拔除）+ 固定随机符号 FWHT 正交旋转（seed = `0x51a7c0de`）
//!         + 库端 1-Trit 位平面（64-bit 对齐 + 最小二乘行缩放 `c_i`）
//!         + 查询端 2-Level Asymmetric 双三进制平面（`2×hi + 1×lo`，库端 0 字节增量）
//!         + Stage 1 只读 `memmap2::Mmap`（`.f32mmap`）AVX2+FMA 精确余弦精排
//! - 参数：统一稀疏阈值 `γ* = 0.75`；
//!         `N <= 1024` 跳过 Stage 0 直接全量精确扫描；
//!         `N > 1024` 过采样 `M*(N) = min(N, clamp(ceil(0.013 * N), 1024, 8192))`
//! - 持久化：`.tvec` 紧凑快照（5-trits/byte `3^5 = 243 < 2^8` L1 查表 + $\mathbb{F}_3[x]$ 16 次本原多项式 CRC）
//!           + `.f32mmap` 64 字节对齐 Float32 镜像，纯派生可丢弃缓存，绝不替代 `meta.sqlite`
//! - 并发安全：Windows 无锁代次文件 `gen_<id>_<nonce>.{tvec,f32mmap}` + `CURRENT` 原子切换
//!             + `Arc<IndexGeneration>` 并发无锁读 + `Drop` 先 `drop(Mmap)` 释放 Section Handle 后删旧文件 + `orphan_gc`
//! - 增量同步：`Base + DeltaTail`（上限 1024 行）+ 满阈后台免 SQL 流式 Compaction

use memmap2::Mmap;
use parking_lot::{Mutex as SyncMutex, RwLock};
use rusqlite::{params, Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// ============================================================================
// 常量与超参数（Wave 1 真库实测定案）
// ============================================================================

pub const TVEC_MAGIC: [u8; 4] = *b"TVEC";
pub const TVEC_VERSION: u32 = 1;
pub const F32M_MAGIC: [u8; 4] = *b"F32M";
pub const F32M_VERSION: u32 = 1;
pub const F32M_HEADER_BYTES: usize = 64;

pub const FWHT_SIGN_SEED: u32 = 0x51a7_c0de;
pub const DEFAULT_GAMMA: f32 = 0.75;
pub const EXACT_SCAN_THRESHOLD: usize = 1024;
pub const OVERSAMPLE_RATIO: f64 = 0.013;
pub const OVERSAMPLE_MIN: usize = 1024;
pub const OVERSAMPLE_MAX: usize = 8192;
pub const DELTA_COMPACT_THRESHOLD: usize = 1024;
pub const PARALLEL_STAGE0_THRESHOLD: usize = 32_768;
/// 硬安全上限：防恶意请求或损坏文件头引发整数溢出 / OOM Abort
pub const MAX_VECTOR_DIM: usize = 16_384;
pub const MAX_ROW_COUNT: usize = 50_000_000;
/// 仅清理超过 60 秒的陈旧 `.tmp` 文件，防止误删并发写入中的活跃临时文件
const STALE_TMP_AGE_SECS: u64 = 60;

#[inline]
pub fn validate_vector_dim(dim: usize) -> Result<(), String> {
    if dim < 64 || dim > MAX_VECTOR_DIM || (dim % 64) != 0 {
        return Err(format!(
            "invalid vector dim {} (must be multiple of 64 in [64, {}])",
            dim, MAX_VECTOR_DIM
        ));
    }
    Ok(())
}

/// 临时文件 RAII 清理守卫：出错或 panic 时若未 `disarm()` 自动删除残留临时文件。
struct TempFileGuard {
    path: PathBuf,
    armed: bool,
}

impl TempFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// 严格校验 `CURRENT` 中的纯文件名（拒绝 `/`、`\`、`..`、驱动器前缀与空串）。
pub(crate) fn is_safe_single_filename(name: &str) -> bool {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.contains('\0')
    {
        return false;
    }
    let mut comps = Path::new(name).components();
    matches!(comps.next(), Some(std::path::Component::Normal(_))) && comps.next().is_none()
}

/// 校验请求传入的 SQLite 路径：必须是存在、后缀为 `.sqlite`/`.db` 的常规文件。
pub fn validate_sqlite_file_path(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("dbPath must be a non-empty valid file path".to_string());
    }
    let p = PathBuf::from(trimmed);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if ext != "sqlite" && ext != "db" {
        return Err(format!(
            "invalid sqlite file extension '{}': only .sqlite or .db allowed",
            ext
        ));
    }
    let meta = fs::metadata(&p)
        .map_err(|e| format!("sqlite file '{}' is not accessible: {}", p.display(), e))?;
    if !meta.is_file() {
        return Err(format!(
            "sqlite path '{}' is not a regular file",
            p.display()
        ));
    }
    Ok(p)
}

/// 校验可选 `libraryDir`：拒绝空字节、`..` 穿越与文件系统根目录越权写入。
pub fn validate_library_dir(raw: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err("libraryDir must be non-empty without NUL".to_string());
    }
    let p = PathBuf::from(trimmed);
    for comp in p.components() {
        if matches!(comp, std::path::Component::ParentDir) {
            return Err("libraryDir must not contain '..' path traversal".to_string());
        }
    }
    let resolved = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
    if resolved.parent().is_none() {
        return Err(format!(
            "libraryDir '{}' cannot be a filesystem root directory",
            resolved.display()
        ));
    }
    Ok(p)
}

/// 自适应过采样窗口 `M*(N)`：
/// - `N <= 1024` 返回 `N`（调用方据此直接跳过 Stage 0 全量精确扫描）
/// - `N > 1024` 返回 `N.min(((N as f64 * 0.013).ceil() as usize).clamp(1024, 8192).max(limit))`
#[inline]
pub fn compute_oversample_m(n: usize, limit: usize) -> usize {
    if n <= EXACT_SCAN_THRESHOLD {
        return n;
    }
    let ratio_m = ((n as f64) * OVERSAMPLE_RATIO).ceil() as usize;
    let clamped = ratio_m.clamp(OVERSAMPLE_MIN, OVERSAMPLE_MAX);
    n.min(clamped.max(limit))
}

#[inline]
pub fn packed_row_bytes(dim: usize) -> usize {
    (dim + 4) / 5
}

// ============================================================================
// 零依赖纯 Rust SHA-256（用于规范化路径与分片键哈希）
// ============================================================================

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity(((data.len() + 9 + 63) / 64) * 64);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{:08x}", word);
    }
    out
}

pub fn canonical_db_path_sha256(db_path: &Path) -> String {
    let resolved = fs::canonicalize(db_path).unwrap_or_else(|_| db_path.to_path_buf());
    let mut s = resolved.to_string_lossy().to_string();
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        s = stripped.to_string();
    }
    #[cfg(windows)]
    {
        s = s.replace('\\', "/").to_ascii_lowercase();
    }
    sha256_hex(s.as_bytes())
}

// ============================================================================
// 5-trits/byte（3^5 = 243 < 256）编译期 L1 查表编解码
// ============================================================================

const PACK_5TRIT_LIMIT: u8 = 243;

const fn build_decode_5trit_tables() -> ([u8; 256], [u8; 256]) {
    let mut pos = [0u8; 256];
    let mut neg = [0u8; 256];
    let mut b = 0usize;
    while b < 243 {
        let mut x = b;
        let mut p = 0u8;
        let mut n = 0u8;
        let mut k = 0usize;
        while k < 5 {
            let d = x % 3; // 0 -> -1, 1 -> 0, 2 -> +1
            x /= 3;
            if d == 2 {
                p |= 1u8 << k;
            } else if d == 0 {
                n |= 1u8 << k;
            }
            k += 1;
        }
        pos[b] = p;
        neg[b] = n;
        b += 1;
    }
    (pos, neg)
}

const DECODE_5TRIT_TABLES: ([u8; 256], [u8; 256]) = build_decode_5trit_tables();
const DECODE_5TRIT_POS: &[u8; 256] = &DECODE_5TRIT_TABLES.0;
const DECODE_5TRIT_NEG: &[u8; 256] = &DECODE_5TRIT_TABLES.1;

/// 将一行的 64-bit `pos/neg` 位平面打包为 5-trits/byte（`3^5 = 243`）。
pub fn encode_row_5trit(pos: &[u64], neg: &[u64], dim: usize, out: &mut [u8]) {
    debug_assert_eq!(out.len(), packed_row_bytes(dim));
    let mut idx = 0usize;
    let mut out_i = 0usize;
    while idx < dim {
        let mut val = 0u8;
        let mut pow3 = 1u8;
        for k in 0..5 {
            let j = idx + k;
            let d = if j < dim {
                let w = j >> 6;
                let b = j & 63;
                let pb = (pos[w] >> b) & 1;
                let nb = (neg[w] >> b) & 1;
                if pb != 0 {
                    2u8
                } else if nb != 0 {
                    0u8
                } else {
                    1u8
                }
            } else {
                1u8 // 尾部补 0 trit（编码值 1）
            };
            val += d * pow3;
            pow3 = pow3.wrapping_mul(3);
        }
        out[out_i] = val;
        out_i += 1;
        idx += 5;
    }
}

/// 用 L1 查表将 5-trits/byte 解包为 64-bit `pos/neg` 位平面。
/// 发现非法字节（`>= 243`）立即返回 `Err`。
pub fn decode_row_5trit(
    packed: &[u8],
    dim: usize,
    pos_out: &mut [u64],
    neg_out: &mut [u64],
) -> Result<(), String> {
    let expected = packed_row_bytes(dim);
    if packed.len() != expected {
        return Err(format!(
            "packed 5-trit row length mismatch: expected {}, got {}",
            expected,
            packed.len()
        ));
    }
    pos_out.fill(0);
    neg_out.fill(0);

    let mut bit_idx = 0usize;
    for &byte in packed {
        if byte >= PACK_5TRIT_LIMIT {
            return Err(format!("corrupt 5-trit byte value {} (>= 243)", byte));
        }
        let pm = DECODE_5TRIT_POS[byte as usize] as u64;
        let nm = DECODE_5TRIT_NEG[byte as usize] as u64;
        let remain = dim.saturating_sub(bit_idx);
        let mask = if remain >= 5 {
            0x1Fu64
        } else {
            (1u64 << remain) - 1
        };
        let pm = pm & mask;
        let nm = nm & mask;

        let w = bit_idx >> 6;
        let shift = bit_idx & 63;
        pos_out[w] |= pm << shift;
        neg_out[w] |= nm << shift;
        if shift > 59 && w + 1 < pos_out.len() {
            let spill = 64 - shift;
            pos_out[w + 1] |= pm >> spill;
            neg_out[w + 1] |= nm >> spill;
        }
        bit_idx += 5;
    }
    Ok(())
}

// ============================================================================
// F_3[x] 16 次本原多项式三进制 CRC（G(x) = x^16 + x^4 + x^3 + 2x + 2）
// ============================================================================
// 状态为 16 个 trit，采用 2-bit/trit SWAR 打包进 u32（0->00, 1->01, 2->10）：
//   trit i 位于 bit [2*i .. 2*i+2]，最高次项 x^15 位于 bit [30..32]。
// 每次处理 1 个字节（按 base-3 单射展开为 6 个 trit，3^6 = 729 > 256），
// 仅需 1 次 729 项 L1 表查表 + 1 次无分支 SWAR 模 3 加法！

/// G(x) = x^16 + x^4 + x^3 + 2x + 2（已验证在 F_3[x] 上严格本原，阶 = 3^16 - 1 = 43,046,720）
const GF3_POLY_LOW16: [u8; 16] = [2, 2, 0, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// 16 个 2-bit trit 槽的并行无分支 F_3 加法（(a_i + b_i) mod 3）。
#[inline(always)]
pub fn gf3_add16(a: u32, b: u32) -> u32 {
    const EVEN: u32 = 0x5555_5555;
    let a0 = a & EVEN;
    let a1 = (a >> 1) & EVEN;
    let b0 = b & EVEN;
    let b1 = (b >> 1) & EVEN;
    let az = !(a0 | a1) & EVEN;
    let bz = !(b0 | b1) & EVEN;
    let r0 = (a0 & bz) | (b0 & az) | (a1 & b1);
    let r1 = (a1 & bz) | (b1 & az) | (a0 & b0);
    r0 | (r1 << 1)
}

#[inline]
fn gf3_pack16(trits: &[u8; 16]) -> u32 {
    let mut acc = 0u32;
    for i in 0..16 {
        acc |= ((trits[i] % 3) as u32) << (2 * i);
    }
    acc
}

/// 将单步（推进 1 个 trit）用于参考实现与预计算表生成。
fn gf3_crc16_step_trit(state: &mut [u8; 16], incoming_trit: u8) {
    let top = state[15];
    for i in (1..16).rev() {
        state[i] = state[i - 1];
    }
    state[0] = incoming_trit % 3;
    if top != 0 {
        // state -= top * G_low mod 3 <=> state += (3 - top) * G_low mod 3
        let factor = (3 - top) % 3;
        for i in 0..16 {
            let g = GF3_POLY_LOW16[i];
            if g != 0 {
                state[i] = (state[i] + factor * g) % 3;
            }
        }
    }
}

/// 参考实现：逐 trit 在 F_3[x] 上执行多项式除法（用于测试交叉验证查表与并行实现）。
#[cfg_attr(not(test), allow(dead_code))]
pub fn gf3_crc16_ref(data: &[u8]) -> u32 {
    let mut state = [0u8; 16];
    // 初始非零种子，避免前导零字节碰撞
    state[0] = 1;
    state[15] = 2;
    for &byte in data {
        let mut v = byte as usize;
        // 高位先入（t5 .. t0，3^6 = 729 > 256 单射）
        let mut digits = [0u8; 6];
        for d in &mut digits {
            *d = (v % 3) as u8;
            v /= 3;
        }
        for k in (0..6).rev() {
            gf3_crc16_step_trit(&mut state, digits[k]);
        }
    }
    gf3_pack16(&state)
}

struct Gf3CrcTables {
    /// 6 个高 trit 移出（idx in 0..729）对应的模 G(x) 线性余项（2-bit/trit SWAR）
    top6_rem: [u32; 729],
    /// 每个字节 0..256 展开为低 6 个 trit 的 SWAR 编码（t5 在 bit 10..12，t0 在 bit 0..2）
    byte_trits: [u32; 256],
    /// 6-bit 打包的 3 个 trit -> 0..27 索引
    tri_idx: [u8; 64],
}

fn gf3_crc_tables() -> &'static Gf3CrcTables {
    static TABLES: OnceLock<Gf3CrcTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut top6_rem = [0u32; 729];
        for idx in 0..729usize {
            // idx 编码 [t0, t1, t2, t3, t4, t5]，其中 t5 对应 state[15]（最高次项）
            let mut v = idx;
            let mut state = [0u8; 16];
            for k in 0..6 {
                state[10 + k] = (v % 3) as u8;
                v /= 3;
            }
            for _ in 0..6 {
                gf3_crc16_step_trit(&mut state, 0);
            }
            top6_rem[idx] = gf3_pack16(&state);
        }

        let mut byte_trits = [0u32; 256];
        for b in 0..256usize {
            let mut v = b;
            let mut packed = 0u32;
            for k in 0..6 {
                let d = (v % 3) as u32;
                v /= 3;
                packed |= d << (2 * k);
            }
            byte_trits[b] = packed;
        }

        let mut tri_idx = [0u8; 64];
        for bits in 0..64usize {
            let d0 = bits & 3;
            let d1 = (bits >> 2) & 3;
            let d2 = (bits >> 4) & 3;
            if d0 < 3 && d1 < 3 && d2 < 3 {
                tri_idx[bits] = (d0 + d1 * 3 + d2 * 9) as u8;
            }
        }

        Gf3CrcTables {
            top6_rem,
            byte_trits,
            tri_idx,
        }
    })
}

#[inline]
fn gf3_unpack16(packed: u32) -> [u8; 16] {
    let mut out = [0u8; 16];
    for i in 0..16 {
        out[i] = ((packed >> (2 * i)) & 3) as u8;
    }
    out
}

/// 在 F_3[x] / (G(x)) 上做 16 次多项式乘法，用于严格合并并行分块的 F_3[x] CRC。
fn gf3_poly_mul_mod(a: &[u8; 16], b: &[u8; 16]) -> [u8; 16] {
    let mut prod = [0u8; 31];
    for i in 0..16 {
        let ai = a[i];
        if ai == 0 {
            continue;
        }
        for j in 0..16 {
            let bj = b[j];
            if bj != 0 {
                prod[i + j] = (prod[i + j] + ai * bj) % 3;
            }
        }
    }
    for deg in (16..31).rev() {
        let coeff = prod[deg];
        if coeff != 0 {
            let factor = (3 - coeff) % 3;
            let shift = deg - 16;
            for i in 0..16 {
                let g = GF3_POLY_LOW16[i];
                if g != 0 {
                    prod[shift + i] = (prod[shift + i] + factor * g) % 3;
                }
            }
            prod[deg] = 0;
        }
    }
    let mut res = [0u8; 16];
    res.copy_from_slice(&prod[..16]);
    res
}

/// 快速幂计算 x^exp mod G(x) in F_3[x]（仅需 <= 32 次 16 次多项式乘法，< 5μs）。
fn gf3_pow_x_mod(mut exp: u64) -> [u8; 16] {
    let mut res = [0u8; 16];
    res[0] = 1;
    let mut base = [0u8; 16];
    base[1] = 1; // x
    while exp > 0 {
        if (exp & 1) != 0 {
            res = gf3_poly_mul_mod(&res, &base);
        }
        base = gf3_poly_mul_mod(&base, &base);
        exp >>= 1;
    }
    res
}

/// 严格代数合并：给定前段余式 `s_prev` 与后段（零初态、长度 `len_bytes` 字节）余式 `s_next`，
/// 返回 `s_prev * x^(6 * len_bytes) + s_next (mod G(x))`。
#[inline]
fn gf3_crc16_combine(s_prev: u32, s_next: u32, len_bytes: usize) -> u32 {
    if len_bytes == 0 {
        return s_prev;
    }
    let shift_poly = gf3_pow_x_mod((len_bytes as u64) * 6);
    let prev_poly = gf3_unpack16(s_prev);
    let shifted_prev = gf3_pack16(&gf3_poly_mul_mod(&prev_poly, &shift_poly));
    gf3_add16(shifted_prev, s_next)
}

#[inline(always)]
fn gf3_crc16_step_byte(tables: &Gf3CrcTables, state: u32, b: u8) -> u32 {
    let top12 = (state >> 20) as usize;
    let lo_tri = unsafe { *tables.tri_idx.get_unchecked(top12 & 0x3F) } as usize;
    let hi_tri = unsafe { *tables.tri_idx.get_unchecked((top12 >> 6) & 0x3F) } as usize;
    let top6_idx = lo_tri + hi_tri * 27;
    let shifted = (state << 12) | unsafe { *tables.byte_trits.get_unchecked(b as usize) };
    gf3_add16(shifted, unsafe { *tables.top6_rem.get_unchecked(top6_idx) })
}

/// 单线程 4-way ILP 折叠计算指定切片的 F_3[x] CRC（打破串行依赖链，与逐 trit 参考实现逐位一致）。
fn gf3_crc16_chunk(tables: &Gf3CrcTables, mut init_state: u32, data: &[u8]) -> u32 {
    let n = data.len();
    if n < 256 {
        let mut s = init_state;
        for &b in data {
            s = gf3_crc16_step_byte(tables, s, b);
        }
        return s;
    }
    let q = n / 4;
    let (c0, rest) = data.split_at(q);
    let (c1, rest) = rest.split_at(q);
    let (c2, rest) = rest.split_at(q);
    let (c3, tail) = rest.split_at(q);

    let mut s0 = init_state;
    let mut s1 = 0u32;
    let mut s2 = 0u32;
    let mut s3 = 0u32;
    for i in 0..q {
        s0 = gf3_crc16_step_byte(tables, s0, c0[i]);
        s1 = gf3_crc16_step_byte(tables, s1, c1[i]);
        s2 = gf3_crc16_step_byte(tables, s2, c2[i]);
        s3 = gf3_crc16_step_byte(tables, s3, c3[i]);
    }
    let shift_q = gf3_pow_x_mod((q as u64) * 6);
    let combine_q = |a: u32, b: u32| -> u32 {
        let ap = gf3_unpack16(a);
        let shifted = gf3_pack16(&gf3_poly_mul_mod(&ap, &shift_q));
        gf3_add16(shifted, b)
    };
    init_state = combine_q(s0, s1);
    init_state = combine_q(init_state, s2);
    init_state = combine_q(init_state, s3);
    for &b in tail {
        init_state = gf3_crc16_step_byte(tables, init_state, b);
    }
    init_state
}

/// 极速多线程 + 4-way ILP 折叠 L1 查表 F_3[x] 16 次三进制 CRC，与 `gf3_crc16_ref` 100% 逐位一致。
pub fn gf3_crc16(data: &[u8]) -> u32 {
    let tables = gf3_crc_tables();
    let init_state: u32 = 1u32 | (2u32 << 30); // state[0]=1, state[15]=2
    if data.len() < 256 * 1024 {
        return gf3_crc16_chunk(tables, init_state, data);
    }
    let pool = compute_pool();
    let threads = pool.num_threads();
    if threads <= 1 {
        return gf3_crc16_chunk(tables, init_state, data);
    }
    let chunk_size = (data.len() + threads - 1) / threads;
    let mut slices: Vec<&[u8]> = Vec::with_capacity(threads);
    let mut off = 0usize;
    while off < data.len() {
        let end = (off + chunk_size).min(data.len());
        slices.push(&data[off..end]);
        off = end;
    }
    let mut partials = vec![0u32; slices.len()];
    let slices_ref = &slices;
    let partials_ptr = partials.as_mut_ptr() as usize;
    pool.execute(slices.len(), |idx| {
        let init = if idx == 0 { init_state } else { 0u32 };
        let res = gf3_crc16_chunk(tables, init, slices_ref[idx]);
        unsafe {
            *(partials_ptr as *mut u32).add(idx) = res;
        }
    });
    let mut combined = partials[0];
    for idx in 1..slices.len() {
        combined = gf3_crc16_combine(combined, partials[idx], slices[idx].len());
    }
    combined
}

// ============================================================================
// 零依赖轻量常驻线程池（trampoline + ctx 零 UB，Panic-Safe，永不死锁/UAF）
// ============================================================================

struct PoolJob {
    trampoline: fn(*const (), usize),
    ctx: usize,
    count: usize,
}

struct PoolInner {
    job: Option<PoolJob>,
    completed: usize,
    active_gen: u64,
    worker_panicked: bool,
}

struct ComputePool {
    threads: usize,
    workers: usize,
    dispatch_lock: SyncMutex<()>,
    state: Arc<(
        parking_lot::Mutex<PoolInner>,
        parking_lot::Condvar,
        parking_lot::Condvar,
    )>,
}

/// Worker RAII 守卫：即使发生 unwind 也确保递增 `completed` 并唤醒主线程，杜绝永久死锁。
struct WorkerCompleteGuard<'a> {
    mtx: &'a parking_lot::Mutex<PoolInner>,
    cv_done: &'a parking_lot::Condvar,
    total_workers: usize,
    panicked: bool,
}

impl Drop for WorkerCompleteGuard<'_> {
    fn drop(&mut self) {
        let mut guard = self.mtx.lock();
        if self.panicked {
            guard.worker_panicked = true;
        }
        guard.completed += 1;
        if guard.completed >= self.total_workers {
            self.cv_done.notify_one();
        }
    }
}

/// Execute RAII 守卫：即使主线程 `f(0)` panic unwinding，也强制等待所有 worker 退出后才离开栈帧（彻底消灭 UAF）。
struct ExecuteWaitGuard<'a> {
    mtx: &'a parking_lot::Mutex<PoolInner>,
    cv_done: &'a parking_lot::Condvar,
    total_workers: usize,
    rethrow_worker_panic: bool,
}

impl Drop for ExecuteWaitGuard<'_> {
    fn drop(&mut self) {
        let worker_panicked = {
            let mut guard = self.mtx.lock();
            while guard.completed < self.total_workers {
                self.cv_done.wait(&mut guard);
            }
            guard.job = None;
            guard.worker_panicked
        };
        if self.rethrow_worker_panic && worker_panicked && !std::thread::panicking() {
            panic!("ComputePool worker panicked during parallel execution");
        }
    }
}

impl ComputePool {
    fn new(threads: usize) -> Self {
        let desired_workers = threads.max(1).saturating_sub(1);
        let state = Arc::new((
            parking_lot::Mutex::new(PoolInner {
                job: None,
                completed: 0,
                active_gen: 0,
                worker_panicked: false,
            }),
            parking_lot::Condvar::new(),
            parking_lot::Condvar::new(),
        ));
        let worker_count_cell = Arc::new(AtomicU64::new(0));
        let mut spawned = 0usize;
        for idx in 1..=desired_workers {
            let st = state.clone();
            let wc = worker_count_cell.clone();
            let spawn_res = std::thread::Builder::new()
                .name(format!("echo-t0-w{}", idx))
                .spawn(move || {
                    let (mtx, cv_start, cv_done) = &*st;
                    let mut last_gen = 0u64;
                    loop {
                        let task = {
                            let mut guard = mtx.lock();
                            while guard.active_gen == last_gen {
                                cv_start.wait(&mut guard);
                            }
                            last_gen = guard.active_gen;
                            guard.job.as_ref().and_then(|j| {
                                if idx < j.count {
                                    Some((j.trampoline, j.ctx))
                                } else {
                                    None
                                }
                            })
                        };
                        let total_workers = wc.load(Ordering::Acquire) as usize;
                        let mut complete_guard = WorkerCompleteGuard {
                            mtx,
                            cv_done,
                            total_workers,
                            panicked: false,
                        };
                        if let Some((trampoline, ctx)) = task {
                            let res =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    trampoline(ctx as *const (), idx);
                                }));
                            if res.is_err() {
                                complete_guard.panicked = true;
                            }
                        }
                        drop(complete_guard);
                    }
                });
            if spawn_res.is_ok() {
                spawned += 1;
            } else {
                break;
            }
        }
        // 严格记录真实 spawn 成功的 worker 数量，绝不因线程创建失败导致死锁
        worker_count_cell.store(spawned as u64, Ordering::Release);
        Self {
            threads: spawned + 1,
            workers: spawned,
            dispatch_lock: SyncMutex::new(()),
            state,
        }
    }

    fn num_threads(&self) -> usize {
        self.threads
    }

    fn execute<F: Fn(usize) + Sync>(&self, count: usize, f: F) {
        if count == 0 {
            return;
        }
        let workers = self.workers;
        if count == 1 || workers == 0 {
            for i in 0..count {
                f(i);
            }
            return;
        }
        fn trampoline<F: Fn(usize) + Sync>(ctx: *const (), idx: usize) {
            let func = unsafe { &*(ctx as *const F) };
            func(idx);
        }

        let _dispatch = self.dispatch_lock.lock();
        let (mtx, cv_start, cv_done) = &*self.state;
        let run_count = count.min(self.threads);
        {
            let mut guard = mtx.lock();
            guard.job = Some(PoolJob {
                trampoline: trampoline::<F>,
                ctx: (&f as *const F) as usize,
                count: run_count,
            });
            guard.completed = 0;
            guard.worker_panicked = false;
            guard.active_gen = guard.active_gen.wrapping_add(1);
            cv_start.notify_all();
        }
        let _wait_guard = ExecuteWaitGuard {
            mtx,
            cv_done,
            total_workers: workers,
            rethrow_worker_panic: true,
        };
        // 主线程亲自执行 chunk 0 及任何超出线程数的尾分片
        f(0);
        for extra in run_count..count {
            f(extra);
        }
        // _wait_guard Drop 确保所有 worker 均已完成且 job 已清零后再离开本栈帧
    }
}

fn compute_pool() -> &'static ComputePool {
    static POOL: OnceLock<ComputePool> = OnceLock::new();
    POOL.get_or_init(|| ComputePool::new(crate::kernel_max_threads()))
}

// ============================================================================
// FWHT 正交旋转与三进制量化（与 tools/bench-ternary-recall.mjs 100% 逐位一致）
// ============================================================================

pub fn make_fwht_signs(dim: usize, seed: u32) -> Vec<f32> {
    let mut signs = Vec::with_capacity(dim);
    let mut s = seed;
    for _ in 0..dim {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        signs.push(if (s & 1) != 0 { 1.0 } else { -1.0 });
    }
    signs
}

fn fwht_pow2_block(block: &mut [f32], signs: &[f32]) {
    let n = block.len();
    debug_assert!(n.is_power_of_two() && n > 0);
    debug_assert_eq!(signs.len(), n);
    for i in 0..n {
        block[i] *= signs[i];
    }
    let mut len = 1usize;
    while len < n {
        let step = len << 1;
        let mut i = 0usize;
        while i < n {
            for j in 0..len {
                let u = block[i + j];
                let v = block[i + j + len];
                block[i + j] = u + v;
                block[i + j + len] = u - v;
            }
            i += step;
        }
        len <<= 1;
    }
    let inv_sqrt = (1.0f64 / (n as f64).sqrt()) as f32;
    for v in block.iter_mut() {
        *v *= inv_sqrt;
    }
}

/// 严格正交快速 Walsh-Hadamard 旋转：
/// - 对 2 的幂次维度（如 512 / 1024）执行整向量 FWHT（与 `bench-ternary-recall.mjs` 100% 逐位一致）；
/// - 对非 2 的幂次但为 64 倍数的维度（如 768 = 512 + 256）按最大 2 的幂次子块分段执行正交 FWHT，
///   严格保持 `<P*q, P*x> == <q, x>`，绝不静默跳过！
pub fn fwht_in_place(vec: &mut [f32], signs: &[f32]) {
    let dim = vec.len();
    assert_eq!(signs.len(), dim, "fwht_in_place signs length mismatch");
    if dim == 0 {
        return;
    }
    if dim.is_power_of_two() {
        fwht_pow2_block(vec, signs);
        return;
    }
    let mut off = 0usize;
    while off < dim {
        let rem = dim - off;
        let blk = 1usize << (usize::BITS - 1 - rem.leading_zeros());
        fwht_pow2_block(&mut vec[off..off + blk], &signs[off..off + blk]);
        off += blk;
    }
}

/// 将单条已 Centered+FWHT 的向量量化为 64-bit 位平面 1-Trit，并返回 `(nnz, c_i)`。
pub fn quantize_1trit_row(
    src: &[f32],
    gamma: f32,
    pos_out: &mut [u64],
    neg_out: &mut [u64],
) -> (u32, f32) {
    let dim = src.len();
    let words = dim / 64;
    debug_assert_eq!(dim % 64, 0);
    debug_assert_eq!(pos_out.len(), words);
    debug_assert_eq!(neg_out.len(), words);

    let mut abs_sum = 0.0f64;
    for &v in src {
        abs_sum += (v as f64).abs();
    }
    let thresh = ((gamma as f64) * (abs_sum / (dim as f64))) as f32;

    let mut nnz = 0u32;
    let mut dot_abs = 0.0f64;
    for w in 0..words {
        let mut p = 0u64;
        let mut n = 0u64;
        let base = w << 6;
        for b in 0..64 {
            let v = src[base + b];
            if v > thresh {
                p |= 1u64 << b;
                nnz += 1;
                dot_abs += v as f64;
            } else if v < -thresh {
                n |= 1u64 << b;
                nnz += 1;
                dot_abs -= v as f64;
            }
        }
        pos_out[w] = p;
        neg_out[w] = n;
    }
    let scale = if nnz > 0 {
        (dot_abs / (nnz as f64)) as f32
    } else {
        0.0
    };
    (nnz, scale)
}

#[derive(Clone, Debug)]
pub struct Query2Level {
    pub hi_pos: Vec<u64>,
    pub hi_neg: Vec<u64>,
    pub lo_pos: Vec<u64>,
    pub lo_neg: Vec<u64>,
}

/// 将 Query 旋转向量拆为 2-Level Asymmetric 双三进制平面（`2×hi + 1×lo`）。
pub fn quantize_2level_query(q_rot: &[f32], gamma: f32) -> Query2Level {
    let dim = q_rot.len();
    let words = dim / 64;
    debug_assert_eq!(dim % 64, 0);

    let mut abs_sum = 0.0f64;
    for &v in q_rot {
        abs_sum += (v as f64).abs();
    }
    let delta = (gamma as f64) * (abs_sum / (dim as f64));
    let inv_delta = if delta > 1e-12 { 1.0 / delta } else { 0.0 };

    let mut hi_pos = vec![0u64; words];
    let mut hi_neg = vec![0u64; words];
    let mut lo_pos = vec![0u64; words];
    let mut lo_neg = vec![0u64; words];

    for w in 0..words {
        let mut hp = 0u64;
        let mut hn = 0u64;
        let mut lp = 0u64;
        let mut ln = 0u64;
        let base = w << 6;
        for b in 0..64 {
            let scaled = (q_rot[base + b] as f64) * inv_delta;
            let level = if scaled >= 0.0 {
                (scaled + 0.5).floor() as i32
            } else {
                -((-scaled + 0.5).floor() as i32)
            }
            .clamp(-3, 3);
            let bit = 1u64 << b;
            match level {
                3 => {
                    hp |= bit;
                    lp |= bit;
                }
                2 => {
                    hp |= bit;
                }
                1 => {
                    lp |= bit;
                }
                -1 => {
                    ln |= bit;
                }
                -2 => {
                    hn |= bit;
                }
                -3 => {
                    hn |= bit;
                    ln |= bit;
                }
                _ => {}
            }
        }
        hi_pos[w] = hp;
        hi_neg[w] = hn;
        lo_pos[w] = lp;
        lo_neg[w] = ln;
    }

    Query2Level {
        hi_pos,
        hi_neg,
        lo_pos,
        lo_neg,
    }
}

// ============================================================================
// 3 档运行时 CPUID 动态分发（AVX2+POPCNT+FMA / POPCNT / Scalar）
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SimdTier {
    Avx2PopcntFma,
    Popcnt,
    Scalar,
}

impl SimdTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            SimdTier::Avx2PopcntFma => "avx2-popcnt-fma",
            SimdTier::Popcnt => "popcnt",
            SimdTier::Scalar => "scalar",
        }
    }

    #[inline]
    fn rank(self) -> u8 {
        match self {
            SimdTier::Scalar => 0,
            SimdTier::Popcnt => 1,
            SimdTier::Avx2PopcntFma => 2,
        }
    }

    /// 强制钳制到当前宿主 CPU 真实支持的最高档位，杜绝未检测 CPUID 误调 AVX2/POPCNT 指令。
    #[inline]
    pub(crate) fn clamp_to_host(self) -> SimdTier {
        let host = detect_simd_tier();
        if self.rank() <= host.rank() {
            self
        } else {
            host
        }
    }
}

pub fn detect_simd_tier() -> SimdTier {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::is_x86_feature_detected!("avx2")
            && std::is_x86_feature_detected!("popcnt")
            && std::is_x86_feature_detected!("fma")
        {
            return SimdTier::Avx2PopcntFma;
        }
        if std::is_x86_feature_detected!("popcnt") {
            return SimdTier::Popcnt;
        }
    }
    SimdTier::Scalar
}

/// 纯软件 64-bit POPCNT（用于 Scalar 档无硬件 `popcnt` 指令时的确定性基线）。
#[inline(always)]
fn popcnt_u64_sw(mut x: u64) -> i32 {
    x = x - ((x >> 1) & 0x5555_5555_5555_5555);
    x = (x & 0x3333_3333_3333_3333) + ((x >> 2) & 0x3333_3333_3333_3333);
    x = (x + (x >> 4)) & 0x0F0F_0F0F_0F0F_0F0F;
    ((x.wrapping_mul(0x0101_0101_0101_0101)) >> 56) as i32
}

/// 利用三进制 pos/neg 互斥特性：`popcnt(qp&dp) + popcnt(qn&dn) == popcnt((qp&dp)|(qn&dn))`
#[inline(always)]
fn score_2level_scalar_slice(
    dp: &[u64],
    dn: &[u64],
    hp: &[u64],
    hn: &[u64],
    lp: &[u64],
    ln: &[u64],
) -> i32 {
    let mut dot_hi = 0i32;
    let mut dot_lo = 0i32;
    for w in 0..dp.len() {
        let d_p = dp[w];
        let d_n = dn[w];
        let h_pos = (hp[w] & d_p) | (hn[w] & d_n);
        let h_neg = (hp[w] & d_n) | (hn[w] & d_p);
        dot_hi += popcnt_u64_sw(h_pos) - popcnt_u64_sw(h_neg);
        let l_pos = (lp[w] & d_p) | (ln[w] & d_n);
        let l_neg = (lp[w] & d_n) | (ln[w] & d_p);
        dot_lo += popcnt_u64_sw(l_pos) - popcnt_u64_sw(l_neg);
    }
    (dot_hi << 1) + dot_lo
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "popcnt")]
unsafe fn score_2level_popcnt_const<const W: usize>(
    dp: *const u64,
    dn: *const u64,
    hp: *const u64,
    hn: *const u64,
    lp: *const u64,
    ln: *const u64,
) -> i32 {
    let mut dot_hi = 0i32;
    let mut dot_lo = 0i32;
    for w in 0..W {
        let d_p = *dp.add(w);
        let d_n = *dn.add(w);
        let h_p = *hp.add(w);
        let h_n = *hn.add(w);
        let l_p = *lp.add(w);
        let l_n = *ln.add(w);
        dot_hi += ((h_p & d_p) | (h_n & d_n)).count_ones() as i32
            - ((h_p & d_n) | (h_n & d_p)).count_ones() as i32;
        dot_lo += ((l_p & d_p) | (l_n & d_n)).count_ones() as i32
            - ((l_p & d_n) | (l_n & d_p)).count_ones() as i32;
    }
    (dot_hi << 1) + dot_lo
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "popcnt")]
unsafe fn score_2level_popcnt_dyn(
    dp: &[u64],
    dn: &[u64],
    hp: &[u64],
    hn: &[u64],
    lp: &[u64],
    ln: &[u64],
) -> i32 {
    let mut dot_hi = 0i32;
    let mut dot_lo = 0i32;
    for w in 0..dp.len() {
        let d_p = *dp.get_unchecked(w);
        let d_n = *dn.get_unchecked(w);
        let h_p = *hp.get_unchecked(w);
        let h_n = *hn.get_unchecked(w);
        let l_p = *lp.get_unchecked(w);
        let l_n = *ln.get_unchecked(w);
        dot_hi += ((h_p & d_p) | (h_n & d_n)).count_ones() as i32
            - ((h_p & d_n) | (h_n & d_p)).count_ones() as i32;
        dot_lo += ((l_p & d_p) | (l_n & d_n)).count_ones() as i32
            - ((l_p & d_n) | (l_n & d_p)).count_ones() as i32;
    }
    (dot_hi << 1) + dot_lo
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,popcnt,fma")]
unsafe fn avx2_byte_popcnt_acc(
    v: std::arch::x86_64::__m256i,
    lut: std::arch::x86_64::__m256i,
    low_mask: std::arch::x86_64::__m256i,
) -> std::arch::x86_64::__m256i {
    use std::arch::x86_64::*;
    let lo = _mm256_and_si256(v, low_mask);
    let hi = _mm256_and_si256(_mm256_srli_epi16(v, 4), low_mask);
    _mm256_add_epi8(_mm256_shuffle_epi8(lut, lo), _mm256_shuffle_epi8(lut, hi))
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,popcnt,fma")]
unsafe fn avx2_hsum_epu8(cnt: std::arch::x86_64::__m256i, zero: std::arch::x86_64::__m256i) -> i32 {
    use std::arch::x86_64::*;
    let sad = _mm256_sad_epu8(cnt, zero);
    let lo128 = _mm256_castsi256_si128(sad);
    let hi128 = _mm256_extracti128_si256(sad, 1);
    let sum128 = _mm_add_epi64(lo128, hi128);
    let hi64 = _mm_unpackhi_epi64(sum128, sum128);
    let total = _mm_add_epi64(sum128, hi64);
    _mm_cvtsi128_si32(total)
}

/// AVX2 256-bit `vpshufb + vpsadbw` 向量化 2-Level 三进制内积（特化 `W = 8` 512d / `W = 16` 1024d）。
/// `CHUNKS` 为 256-bit 块数（512d => 2 块，1024d => 4 块；每字节最大累加值 4*8=32 <= 255 绝不溢出）。
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,popcnt,fma")]
unsafe fn score_2level_avx2_chunks<const CHUNKS: usize>(
    dp: *const u64,
    dn: *const u64,
    hp: *const u64,
    hn: *const u64,
    lp: *const u64,
    ln: *const u64,
) -> i32 {
    use std::arch::x86_64::*;
    let lut = _mm256_setr_epi8(
        0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4, 0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3,
        3, 4,
    );
    let low_mask = _mm256_set1_epi8(0x0F);
    let zero = _mm256_setzero_si256();

    let mut acc_hp = zero;
    let mut acc_hn = zero;
    let mut acc_lp = zero;
    let mut acc_ln = zero;

    for c in 0..CHUNKS {
        let off = c * 4;
        let vd_p = _mm256_loadu_si256(dp.add(off) as *const __m256i);
        let vd_n = _mm256_loadu_si256(dn.add(off) as *const __m256i);
        let vh_p = _mm256_loadu_si256(hp.add(off) as *const __m256i);
        let vh_n = _mm256_loadu_si256(hn.add(off) as *const __m256i);
        let vl_p = _mm256_loadu_si256(lp.add(off) as *const __m256i);
        let vl_n = _mm256_loadu_si256(ln.add(off) as *const __m256i);

        let h_pos = _mm256_or_si256(_mm256_and_si256(vh_p, vd_p), _mm256_and_si256(vh_n, vd_n));
        let h_neg = _mm256_or_si256(_mm256_and_si256(vh_p, vd_n), _mm256_and_si256(vh_n, vd_p));
        let l_pos = _mm256_or_si256(_mm256_and_si256(vl_p, vd_p), _mm256_and_si256(vl_n, vd_n));
        let l_neg = _mm256_or_si256(_mm256_and_si256(vl_p, vd_n), _mm256_and_si256(vl_n, vd_p));

        acc_hp = _mm256_add_epi8(acc_hp, avx2_byte_popcnt_acc(h_pos, lut, low_mask));
        acc_hn = _mm256_add_epi8(acc_hn, avx2_byte_popcnt_acc(h_neg, lut, low_mask));
        acc_lp = _mm256_add_epi8(acc_lp, avx2_byte_popcnt_acc(l_pos, lut, low_mask));
        acc_ln = _mm256_add_epi8(acc_ln, avx2_byte_popcnt_acc(l_neg, lut, low_mask));
    }

    let dot_hi = avx2_hsum_epu8(acc_hp, zero) - avx2_hsum_epu8(acc_hn, zero);
    let dot_lo = avx2_hsum_epu8(acc_lp, zero) - avx2_hsum_epu8(acc_ln, zero);
    (dot_hi << 1) + dot_lo
}

/// 统一按指定 `SimdTier` 计算单条文档的 2-Level 三进制内积（Release 强制长度 assert + CPUID 钳制）。
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn score_2level_row_with_tier(
    tier: SimdTier,
    words: usize,
    dp: &[u64],
    dn: &[u64],
    q: &Query2Level,
) -> i32 {
    assert_eq!(dp.len(), words, "dp word length mismatch");
    assert_eq!(dn.len(), words, "dn word length mismatch");
    assert_eq!(q.hi_pos.len(), words, "q.hi_pos word length mismatch");
    assert_eq!(q.hi_neg.len(), words, "q.hi_neg word length mismatch");
    assert_eq!(q.lo_pos.len(), words, "q.lo_pos word length mismatch");
    assert_eq!(q.lo_neg.len(), words, "q.lo_neg word length mismatch");
    let safe_tier = tier.clamp_to_host();
    match safe_tier {
        SimdTier::Avx2PopcntFma => {
            #[cfg(target_arch = "x86_64")]
            unsafe {
                match words {
                    8 => score_2level_avx2_chunks::<2>(
                        dp.as_ptr(),
                        dn.as_ptr(),
                        q.hi_pos.as_ptr(),
                        q.hi_neg.as_ptr(),
                        q.lo_pos.as_ptr(),
                        q.lo_neg.as_ptr(),
                    ),
                    16 => score_2level_avx2_chunks::<4>(
                        dp.as_ptr(),
                        dn.as_ptr(),
                        q.hi_pos.as_ptr(),
                        q.hi_neg.as_ptr(),
                        q.lo_pos.as_ptr(),
                        q.lo_neg.as_ptr(),
                    ),
                    _ => {
                        score_2level_popcnt_dyn(dp, dn, &q.hi_pos, &q.hi_neg, &q.lo_pos, &q.lo_neg)
                    }
                }
            }
            #[cfg(not(target_arch = "x86_64"))]
            score_2level_scalar_slice(dp, dn, &q.hi_pos, &q.hi_neg, &q.lo_pos, &q.lo_neg)
        }
        SimdTier::Popcnt => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            unsafe {
                match words {
                    8 => score_2level_popcnt_const::<8>(
                        dp.as_ptr(),
                        dn.as_ptr(),
                        q.hi_pos.as_ptr(),
                        q.hi_neg.as_ptr(),
                        q.lo_pos.as_ptr(),
                        q.lo_neg.as_ptr(),
                    ),
                    16 => score_2level_popcnt_const::<16>(
                        dp.as_ptr(),
                        dn.as_ptr(),
                        q.hi_pos.as_ptr(),
                        q.hi_neg.as_ptr(),
                        q.lo_pos.as_ptr(),
                        q.lo_neg.as_ptr(),
                    ),
                    _ => {
                        score_2level_popcnt_dyn(dp, dn, &q.hi_pos, &q.hi_neg, &q.lo_pos, &q.lo_neg)
                    }
                }
            }
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            score_2level_scalar_slice(dp, dn, &q.hi_pos, &q.hi_neg, &q.lo_pos, &q.lo_neg)
        }
        SimdTier::Scalar => {
            score_2level_scalar_slice(dp, dn, &q.hi_pos, &q.hi_neg, &q.lo_pos, &q.lo_neg)
        }
    }
}

/// Stage 1 精确点积：AVX2+FMA 8-wide 4 路累加器（64 维对齐）。
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn dot_f32_avx2_fma(a: &[f32], b: &[f32]) -> f64 {
    use std::arch::x86_64::*;
    let n = a.len();
    let pa = a.as_ptr();
    let pb = b.as_ptr();
    let mut s0 = _mm256_setzero_ps();
    let mut s1 = _mm256_setzero_ps();
    let mut s2 = _mm256_setzero_ps();
    let mut s3 = _mm256_setzero_ps();
    let mut i = 0usize;
    while i + 32 <= n {
        s0 = _mm256_fmadd_ps(_mm256_loadu_ps(pa.add(i)), _mm256_loadu_ps(pb.add(i)), s0);
        s1 = _mm256_fmadd_ps(
            _mm256_loadu_ps(pa.add(i + 8)),
            _mm256_loadu_ps(pb.add(i + 8)),
            s1,
        );
        s2 = _mm256_fmadd_ps(
            _mm256_loadu_ps(pa.add(i + 16)),
            _mm256_loadu_ps(pb.add(i + 16)),
            s2,
        );
        s3 = _mm256_fmadd_ps(
            _mm256_loadu_ps(pa.add(i + 24)),
            _mm256_loadu_ps(pb.add(i + 24)),
            s3,
        );
        i += 32;
    }
    let sum01 = _mm256_add_ps(s0, s1);
    let sum23 = _mm256_add_ps(s2, s3);
    let mut sum = _mm256_add_ps(sum01, sum23);
    while i + 8 <= n {
        sum = _mm256_fmadd_ps(_mm256_loadu_ps(pa.add(i)), _mm256_loadu_ps(pb.add(i)), sum);
        i += 8;
    }
    let mut lanes = [0.0f32; 8];
    _mm256_storeu_ps(lanes.as_mut_ptr(), sum);
    let mut acc = 0.0f64;
    for v in lanes {
        acc += v as f64;
    }
    while i < n {
        acc += (*pa.add(i) as f64) * (*pb.add(i) as f64);
        i += 1;
    }
    acc
}

#[inline]
fn dot_f32_scalar(a: &[f32], b: &[f32]) -> f64 {
    let mut s0 = 0.0f64;
    let mut s1 = 0.0f64;
    let mut s2 = 0.0f64;
    let mut s3 = 0.0f64;
    let mut i = 0usize;
    let n = a.len();
    while i + 4 <= n {
        s0 += (a[i] as f64) * (b[i] as f64);
        s1 += (a[i + 1] as f64) * (b[i + 1] as f64);
        s2 += (a[i + 2] as f64) * (b[i + 2] as f64);
        s3 += (a[i + 3] as f64) * (b[i + 3] as f64);
        i += 4;
    }
    let mut acc = (s0 + s1) + (s2 + s3);
    while i < n {
        acc += (a[i] as f64) * (b[i] as f64);
        i += 1;
    }
    acc
}

#[inline]
pub(crate) fn dot_f32(tier: SimdTier, a: &[f32], b: &[f32]) -> f64 {
    assert_eq!(a.len(), b.len(), "dot_f32 slice length mismatch");
    let safe_tier = tier.clamp_to_host();
    #[cfg(target_arch = "x86_64")]
    if safe_tier == SimdTier::Avx2PopcntFma {
        return unsafe { dot_f32_avx2_fma(a, b) };
    }
    dot_f32_scalar(a, b)
}

// ============================================================================
// 紧凑固定容量小顶堆（Stage 0 过采样 Top-M，零堆外分配）
// ============================================================================

struct TopMHeap {
    cap: usize,
    scores: Vec<f32>,
    indices: Vec<u32>,
}

impl TopMHeap {
    fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            scores: Vec::with_capacity(cap.max(1)),
            indices: Vec::with_capacity(cap.max(1)),
        }
    }

    #[inline(always)]
    fn worse(sa: f32, ia: u32, sb: f32, ib: u32) -> bool {
        sa < sb || (sa == sb && ia > ib)
    }

    #[inline(always)]
    fn push(&mut self, score: f32, idx: u32) {
        if self.scores.len() < self.cap {
            let mut i = self.scores.len();
            self.scores.push(score);
            self.indices.push(idx);
            while i > 0 {
                let p = (i - 1) >> 1;
                if Self::worse(
                    self.scores[i],
                    self.indices[i],
                    self.scores[p],
                    self.indices[p],
                ) {
                    self.scores.swap(i, p);
                    self.indices.swap(i, p);
                    i = p;
                } else {
                    break;
                }
            }
            return;
        }
        // 快路径：绝大多数（>98.5%）文档分低于堆顶，1 次浮点比较直接跳过
        let root_s = self.scores[0];
        if score < root_s || (score == root_s && idx > self.indices[0]) {
            return;
        }
        self.scores[0] = score;
        self.indices[0] = idx;
        let len = self.scores.len();
        let mut i = 0usize;
        loop {
            let l = (i << 1) + 1;
            if l >= len {
                break;
            }
            let r = l + 1;
            let mut worst = l;
            if r < len
                && Self::worse(
                    self.scores[r],
                    self.indices[r],
                    self.scores[l],
                    self.indices[l],
                )
            {
                worst = r;
            }
            if Self::worse(
                self.scores[worst],
                self.indices[worst],
                self.scores[i],
                self.indices[i],
            ) {
                self.scores.swap(i, worst);
                self.indices.swap(i, worst);
                i = worst;
            } else {
                break;
            }
        }
    }
}

/// 内联无 `vzeroupper` 的 AVX2 256-bit Stage 0 热循环（特化 512d: CHUNKS=2 与 1024d: CHUNKS=4）。
/// Query 平面、LUT、掩码全部驻留 YMM 寄存器，循环内零函数调用、零 Query 内存读。
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,popcnt,fma")]
unsafe fn scan_stage0_avx2_const<const CHUNKS: usize>(
    pos_planes: &[u64],
    neg_planes: &[u64],
    scales: &[f32],
    q: &Query2Level,
    start: usize,
    end: usize,
    m: usize,
) -> TopMHeap {
    use std::arch::x86_64::*;
    let mut heap = TopMHeap::new(m);
    if start >= end {
        return heap;
    }

    let lut = _mm256_setr_epi8(
        0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4, 0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3,
        3, 4,
    );
    let low_mask = _mm256_set1_epi8(0x0F);
    let zero = _mm256_setzero_si256();

    let mut q_hp = [zero; CHUNKS];
    let mut q_hn = [zero; CHUNKS];
    let mut q_lp = [zero; CHUNKS];
    let mut q_ln = [zero; CHUNKS];
    for c in 0..CHUNKS {
        let off = c * 4;
        q_hp[c] = _mm256_loadu_si256(q.hi_pos.as_ptr().add(off) as *const __m256i);
        q_hn[c] = _mm256_loadu_si256(q.hi_neg.as_ptr().add(off) as *const __m256i);
        q_lp[c] = _mm256_loadu_si256(q.lo_pos.as_ptr().add(off) as *const __m256i);
        q_ln[c] = _mm256_loadu_si256(q.lo_neg.as_ptr().add(off) as *const __m256i);
    }

    let words = CHUNKS * 4;
    let dp_base = pos_planes.as_ptr();
    let dn_base = neg_planes.as_ptr();
    let sc_base = scales.as_ptr();
    let mut min_score = f32::NEG_INFINITY;

    for i in start..end {
        let off = i * words;
        let dp = dp_base.add(off);
        let dn = dn_base.add(off);

        let mut acc_hp = zero;
        let mut acc_hn = zero;
        let mut acc_lp = zero;
        let mut acc_ln = zero;

        for c in 0..CHUNKS {
            let co = c * 4;
            let vd_p = _mm256_loadu_si256(dp.add(co) as *const __m256i);
            let vd_n = _mm256_loadu_si256(dn.add(co) as *const __m256i);

            let h_pos = _mm256_or_si256(
                _mm256_and_si256(q_hp[c], vd_p),
                _mm256_and_si256(q_hn[c], vd_n),
            );
            let h_neg = _mm256_or_si256(
                _mm256_and_si256(q_hp[c], vd_n),
                _mm256_and_si256(q_hn[c], vd_p),
            );
            let l_pos = _mm256_or_si256(
                _mm256_and_si256(q_lp[c], vd_p),
                _mm256_and_si256(q_ln[c], vd_n),
            );
            let l_neg = _mm256_or_si256(
                _mm256_and_si256(q_lp[c], vd_n),
                _mm256_and_si256(q_ln[c], vd_p),
            );

            let hp_lo = _mm256_and_si256(h_pos, low_mask);
            let hp_hi = _mm256_and_si256(_mm256_srli_epi16(h_pos, 4), low_mask);
            acc_hp = _mm256_add_epi8(
                acc_hp,
                _mm256_add_epi8(
                    _mm256_shuffle_epi8(lut, hp_lo),
                    _mm256_shuffle_epi8(lut, hp_hi),
                ),
            );

            let hn_lo = _mm256_and_si256(h_neg, low_mask);
            let hn_hi = _mm256_and_si256(_mm256_srli_epi16(h_neg, 4), low_mask);
            acc_hn = _mm256_add_epi8(
                acc_hn,
                _mm256_add_epi8(
                    _mm256_shuffle_epi8(lut, hn_lo),
                    _mm256_shuffle_epi8(lut, hn_hi),
                ),
            );

            let lp_lo = _mm256_and_si256(l_pos, low_mask);
            let lp_hi = _mm256_and_si256(_mm256_srli_epi16(l_pos, 4), low_mask);
            acc_lp = _mm256_add_epi8(
                acc_lp,
                _mm256_add_epi8(
                    _mm256_shuffle_epi8(lut, lp_lo),
                    _mm256_shuffle_epi8(lut, lp_hi),
                ),
            );

            let ln_lo = _mm256_and_si256(l_neg, low_mask);
            let ln_hi = _mm256_and_si256(_mm256_srli_epi16(l_neg, 4), low_mask);
            acc_ln = _mm256_add_epi8(
                acc_ln,
                _mm256_add_epi8(
                    _mm256_shuffle_epi8(lut, ln_lo),
                    _mm256_shuffle_epi8(lut, ln_hi),
                ),
            );
        }

        let sad_hp = _mm256_sad_epu8(acc_hp, zero);
        let sad_hn = _mm256_sad_epu8(acc_hn, zero);
        let sad_lp = _mm256_sad_epu8(acc_lp, zero);
        let sad_ln = _mm256_sad_epu8(acc_ln, zero);

        // 合并 hi_diff = sad_hp - sad_hn, lo_diff = sad_lp - sad_ln，仅做 1 次水平规约！
        let diff_hi = _mm256_sub_epi64(sad_hp, sad_hn);
        let diff_lo = _mm256_sub_epi64(sad_lp, sad_ln);
        let combined = _mm256_add_epi64(_mm256_add_epi64(diff_hi, diff_hi), diff_lo);
        let lo128 = _mm256_castsi256_si128(combined);
        let hi128 = _mm256_extracti128_si256(combined, 1);
        let sum128 = _mm_add_epi64(lo128, hi128);
        let hi64 = _mm_unpackhi_epi64(sum128, sum128);
        let dot = _mm_cvtsi128_si32(_mm_add_epi64(sum128, hi64));

        let sc = (dot as f32) * (*sc_base.add(i));
        if sc >= min_score {
            heap.push(sc, i as u32);
            if heap.scores.len() == m {
                min_score = *heap.scores.get_unchecked(0);
            }
        }
    }
    heap
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "popcnt")]
unsafe fn scan_stage0_popcnt_loop<const W: usize>(
    pos_planes: &[u64],
    neg_planes: &[u64],
    scales: &[f32],
    q: &Query2Level,
    start: usize,
    end: usize,
    m: usize,
) -> TopMHeap {
    let mut heap = TopMHeap::new(m);
    if start >= end {
        return heap;
    }
    let mut q_hp = [0u64; W];
    let mut q_hn = [0u64; W];
    let mut q_lp = [0u64; W];
    let mut q_ln = [0u64; W];
    q_hp.copy_from_slice(&q.hi_pos[..W]);
    q_hn.copy_from_slice(&q.hi_neg[..W]);
    q_lp.copy_from_slice(&q.lo_pos[..W]);
    q_ln.copy_from_slice(&q.lo_neg[..W]);

    let dp_base = pos_planes.as_ptr();
    let dn_base = neg_planes.as_ptr();
    let sc_base = scales.as_ptr();
    let mut min_score = f32::NEG_INFINITY;

    for i in start..end {
        let off = i * W;
        let dp = dp_base.add(off);
        let dn = dn_base.add(off);
        let mut dot_hi = 0i32;
        let mut dot_lo = 0i32;
        for w in 0..W {
            let d_p = *dp.add(w);
            let d_n = *dn.add(w);
            dot_hi += ((q_hp[w] & d_p) | (q_hn[w] & d_n)).count_ones() as i32
                - ((q_hp[w] & d_n) | (q_hn[w] & d_p)).count_ones() as i32;
            dot_lo += ((q_lp[w] & d_p) | (q_ln[w] & d_n)).count_ones() as i32
                - ((q_lp[w] & d_n) | (q_ln[w] & d_p)).count_ones() as i32;
        }
        let sc = (((dot_hi << 1) + dot_lo) as f32) * (*sc_base.add(i));
        if sc >= min_score {
            heap.push(sc, i as u32);
            if heap.scores.len() == m {
                min_score = *heap.scores.get_unchecked(0);
            }
        }
    }
    heap
}

#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
#[target_feature(enable = "popcnt")]
unsafe fn scan_stage0_popcnt_dyn_loop(
    words: usize,
    pos_planes: &[u64],
    neg_planes: &[u64],
    scales: &[f32],
    q: &Query2Level,
    start: usize,
    end: usize,
    m: usize,
) -> TopMHeap {
    let mut heap = TopMHeap::new(m);
    let mut min_score = f32::NEG_INFINITY;
    for i in start..end {
        let off = i * words;
        let dot = score_2level_popcnt_dyn(
            &pos_planes[off..off + words],
            &neg_planes[off..off + words],
            &q.hi_pos,
            &q.hi_neg,
            &q.lo_pos,
            &q.lo_neg,
        );
        let sc = (dot as f32) * (*scales.get_unchecked(i));
        if sc >= min_score {
            heap.push(sc, i as u32);
            if heap.scores.len() == m {
                min_score = *heap.scores.get_unchecked(0);
            }
        }
    }
    heap
}

/// 扫描连续区间 `[start..end)` 选出 Top-M 候选（内层热循环直接按 CPUID 与 const-generic 内联特化，零 vzeroupper）。
fn scan_stage0_range(
    tier: SimdTier,
    words: usize,
    pos_planes: &[u64],
    neg_planes: &[u64],
    scales: &[f32],
    q: &Query2Level,
    start: usize,
    end: usize,
    m: usize,
) -> TopMHeap {
    if start >= end {
        return TopMHeap::new(m);
    }
    match tier {
        SimdTier::Avx2PopcntFma => {
            #[cfg(target_arch = "x86_64")]
            unsafe {
                match words {
                    8 => scan_stage0_avx2_const::<2>(
                        pos_planes, neg_planes, scales, q, start, end, m,
                    ),
                    16 => scan_stage0_avx2_const::<4>(
                        pos_planes, neg_planes, scales, q, start, end, m,
                    ),
                    _ => scan_stage0_popcnt_dyn_loop(
                        words, pos_planes, neg_planes, scales, q, start, end, m,
                    ),
                }
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                let mut heap = TopMHeap::new(m);
                for i in start..end {
                    let off = i * words;
                    let dot = score_2level_scalar_slice(
                        &pos_planes[off..off + words],
                        &neg_planes[off..off + words],
                        &q.hi_pos,
                        &q.hi_neg,
                        &q.lo_pos,
                        &q.lo_neg,
                    );
                    heap.push((dot as f32) * scales[i], i as u32);
                }
                heap
            }
        }
        SimdTier::Popcnt => {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            unsafe {
                match words {
                    8 => scan_stage0_popcnt_loop::<8>(
                        pos_planes, neg_planes, scales, q, start, end, m,
                    ),
                    16 => scan_stage0_popcnt_loop::<16>(
                        pos_planes, neg_planes, scales, q, start, end, m,
                    ),
                    _ => scan_stage0_popcnt_dyn_loop(
                        words, pos_planes, neg_planes, scales, q, start, end, m,
                    ),
                }
            }
            #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
            {
                let mut heap = TopMHeap::new(m);
                for i in start..end {
                    let off = i * words;
                    let dot = score_2level_scalar_slice(
                        &pos_planes[off..off + words],
                        &neg_planes[off..off + words],
                        &q.hi_pos,
                        &q.hi_neg,
                        &q.lo_pos,
                        &q.lo_neg,
                    );
                    heap.push((dot as f32) * scales[i], i as u32);
                }
                heap
            }
        }
        SimdTier::Scalar => {
            let mut heap = TopMHeap::new(m);
            let mut min_score = f32::NEG_INFINITY;
            for i in start..end {
                let off = i * words;
                let dot = score_2level_scalar_slice(
                    &pos_planes[off..off + words],
                    &neg_planes[off..off + words],
                    &q.hi_pos,
                    &q.hi_neg,
                    &q.lo_pos,
                    &q.lo_neg,
                );
                let sc = (dot as f32) * scales[i];
                if sc >= min_score {
                    heap.push(sc, i as u32);
                    if heap.scores.len() == m {
                        min_score = heap.scores[0];
                    }
                }
            }
            heap
        }
    }
}

/// Stage 1 批量 AVX2+FMA 精确余弦精排（零 vzeroupper + 严格边界软件预取，杜绝小维度末尾行 gep inbounds UB）。
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn stage1_score_batch_avx2_fma(
    mmap_data: &[u8],
    dim: usize,
    norms: &[f32],
    query: &[f32],
    inv_q_norm: f64,
    indices: &[usize],
    out_scores: &mut [f64],
) {
    use std::arch::x86_64::*;
    assert_eq!(query.len(), dim, "stage1 query dim mismatch");
    assert_eq!(
        out_scores.len(),
        indices.len(),
        "stage1 out_scores len mismatch"
    );
    let pb = query.as_ptr();
    let Some(row_bytes) = dim.checked_mul(4) else {
        return;
    };
    let data_len = mmap_data.len();
    let base_ptr = mmap_data.as_ptr();
    let cnt = indices.len();

    for idx_i in 0..cnt {
        // 提前 2 行预取 .f32mmap 缓存行，严格按 row_bytes 与 mmap_data.len() 双重边界校验
        if idx_i + 2 < cnt {
            let next_row = *indices.get_unchecked(idx_i + 2);
            if let Some(next_off) = next_row.checked_mul(row_bytes) {
                for pf in [0usize, 256, 512, 1024] {
                    if pf < row_bytes {
                        if let Some(pos) = next_off.checked_add(pf) {
                            if pos < data_len {
                                _mm_prefetch(base_ptr.add(pos) as *const i8, _MM_HINT_T0);
                            }
                        }
                    }
                }
            }
        }

        let row_idx = *indices.get_unchecked(idx_i);
        if row_idx >= norms.len() {
            *out_scores.get_unchecked_mut(idx_i) = 0.0;
            continue;
        }
        let v_norm = (*norms.get_unchecked(row_idx)) as f64;
        if v_norm == 0.0 || inv_q_norm == 0.0 {
            *out_scores.get_unchecked_mut(idx_i) = 0.0;
            continue;
        }
        let Some(row_off) = row_idx.checked_mul(row_bytes) else {
            *out_scores.get_unchecked_mut(idx_i) = 0.0;
            continue;
        };
        let Some(row_end) = row_off.checked_add(row_bytes) else {
            *out_scores.get_unchecked_mut(idx_i) = 0.0;
            continue;
        };
        if row_end > data_len {
            *out_scores.get_unchecked_mut(idx_i) = 0.0;
            continue;
        }
        let pa = base_ptr.add(row_off) as *const f32;
        let mut s0 = _mm256_setzero_ps();
        let mut s1 = _mm256_setzero_ps();
        let mut s2 = _mm256_setzero_ps();
        let mut s3 = _mm256_setzero_ps();
        let mut j = 0usize;
        while j + 32 <= dim {
            s0 = _mm256_fmadd_ps(_mm256_loadu_ps(pa.add(j)), _mm256_loadu_ps(pb.add(j)), s0);
            s1 = _mm256_fmadd_ps(
                _mm256_loadu_ps(pa.add(j + 8)),
                _mm256_loadu_ps(pb.add(j + 8)),
                s1,
            );
            s2 = _mm256_fmadd_ps(
                _mm256_loadu_ps(pa.add(j + 16)),
                _mm256_loadu_ps(pb.add(j + 16)),
                s2,
            );
            s3 = _mm256_fmadd_ps(
                _mm256_loadu_ps(pa.add(j + 24)),
                _mm256_loadu_ps(pb.add(j + 24)),
                s3,
            );
            j += 32;
        }
        let sum = _mm256_add_ps(_mm256_add_ps(s0, s1), _mm256_add_ps(s2, s3));
        let mut lanes = [0.0f32; 8];
        _mm256_storeu_ps(lanes.as_mut_ptr(), sum);
        let mut dot = 0.0f64;
        for v in lanes {
            dot += v as f64;
        }
        while j < dim {
            dot += (*pa.add(j) as f64) * (*pb.add(j) as f64);
            j += 1;
        }
        *out_scores.get_unchecked_mut(idx_i) = dot * inv_q_norm / v_norm;
    }
}

// ============================================================================
// 分片键、水位、不可变代次对象（Windows Drop 先释 Mmap 后删文件）与 DeltaTail
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ShardKey {
    pub db_path_sha256: String,
    pub echo_source_id: String,
    pub model_key: String,
    pub dim: usize,
}

impl ShardKey {
    pub fn shard_hash_16(&self) -> String {
        let raw = format!(
            "{}|{}|{}|{}",
            self.db_path_sha256, self.echo_source_id, self.model_key, self.dim
        );
        sha256_hex(raw.as_bytes()).chars().take(16).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Watermark {
    pub source_gen: i64,
    pub win_rev: i64,
    pub rebuild_rev: i64,
    pub max_word_ord: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct CurrentPointerFile {
    gen_id: u64,
    tvec_file: String,
    f32_file: String,
    dim: usize,
    row_count: usize,
    source_gen: i64,
    win_rev: i64,
    rebuild_rev: i64,
    max_word_ord: i64,
    gamma: f32,
    fwht_seed: u32,
}

/// 不可变三进制索引代次（通过 `Arc<IndexGeneration>` 实现完全无锁并发读）。
/// `Drop` 严格先释放 `f32_mmap`（解除 Windows Section Handle），再按退休标记删除旧文件。
pub struct IndexGeneration {
    pub gen_id: u64,
    pub dim: usize,
    pub words: usize,
    pub row_count: usize,
    pub gamma: f32,
    pub fwht_seed: u32,
    pub watermark: Watermark,
    pub last_word_ord: i32,
    pub last_window_ord: i32,
    pub mean_vec: Vec<f32>,
    pub fwht_signs: Vec<f32>,
    pub pos_planes: Vec<u64>,
    pub neg_planes: Vec<u64>,
    pub scales: Vec<f32>,
    pub norms: Vec<f32>,
    pub word_ords: Vec<i32>,
    pub window_ords: Vec<i32>,
    pub char_starts: Vec<i32>,
    pub char_ends: Vec<i32>,
    pub tvec_path: PathBuf,
    pub f32_path: PathBuf,
    pub f32_mmap: Option<Mmap>,
    pub retire_files_on_drop: AtomicBool,
    pub orphan_gc: Arc<SyncMutex<Vec<PathBuf>>>,
}

impl IndexGeneration {
    pub fn mark_retire_on_drop(&self) {
        self.retire_files_on_drop.store(true, Ordering::Release);
    }

    pub fn resident_bytes_estimate(&self) -> usize {
        self.pos_planes.len() * 8
            + self.neg_planes.len() * 8
            + self.scales.len() * 4
            + self.norms.len() * 4
            + self.word_ords.len() * 4
            + self.window_ords.len() * 4
            + self.char_starts.len() * 4
            + self.char_ends.len() * 4
            + self.mean_vec.len() * 4
    }

    pub fn ternary_core_bytes(&self) -> usize {
        self.pos_planes.len() * 8 + self.neg_planes.len() * 8 + self.scales.len() * 4
    }

    /// 按 `row_idx` 从 `.f32mmap` 读取精确 Float32 向量并与 `q` 计算点积（全 checked 算术防溢出）。
    #[inline]
    fn exact_dot_from_mmap(
        &self,
        tier: SimdTier,
        row_idx: usize,
        q: &[f32],
    ) -> Result<f64, String> {
        let mmap = self
            .f32_mmap
            .as_ref()
            .ok_or_else(|| "f32_mmap is not mapped".to_string())?;
        let row_bytes = self
            .dim
            .checked_mul(4)
            .ok_or_else(|| "dim * 4 overflow".to_string())?;
        let byte_start = row_idx
            .checked_mul(row_bytes)
            .and_then(|v| v.checked_add(F32M_HEADER_BYTES))
            .ok_or_else(|| "f32_mmap byte_start overflow".to_string())?;
        let byte_end = byte_start
            .checked_add(row_bytes)
            .ok_or_else(|| "f32_mmap byte_end overflow".to_string())?;
        if byte_end > mmap.len() {
            return Err(format!(
                "f32_mmap out of bounds: row={}, end={}, len={}",
                row_idx,
                byte_end,
                mmap.len()
            ));
        }
        let slice = &mmap[byte_start..byte_end];
        // 小端机器 + 4 字节对齐时零拷贝强转为 &[f32]（F32M_HEADER_BYTES=64 且 dim%64==0 恒满足 64B 对齐）
        #[cfg(target_endian = "little")]
        if (slice.as_ptr() as usize) % std::mem::align_of::<f32>() == 0 {
            let f32_slice =
                unsafe { std::slice::from_raw_parts(slice.as_ptr() as *const f32, self.dim) };
            return Ok(dot_f32(tier, f32_slice, q));
        }
        let mut tmp = vec![0.0f32; self.dim];
        for j in 0..self.dim {
            tmp[j] = f32::from_le_bytes([
                slice[j * 4],
                slice[j * 4 + 1],
                slice[j * 4 + 2],
                slice[j * 4 + 3],
            ]);
        }
        Ok(dot_f32(tier, &tmp, q))
    }
}

impl Drop for IndexGeneration {
    fn drop(&mut self) {
        // 关键 Windows 铁律：先彻底 drop Mmap 释放 Section Handle，再删旧文件！
        let _ = self.f32_mmap.take();
        if self.retire_files_on_drop.load(Ordering::Acquire) {
            for p in [&self.f32_path, &self.tvec_path] {
                if p.exists() {
                    if fs::remove_file(p).is_err() {
                        self.orphan_gc.lock().push(p.clone());
                    }
                }
            }
        }
    }
}

/// 跨进程增量内存尾部（上限 `DELTA_COMPACT_THRESHOLD = 1024` 行，AVX2 全扫 `< 0.1ms`）。
#[derive(Clone, Debug)]
pub struct DeltaTail {
    pub dim: usize,
    pub win_rev: i64,
    pub last_word_ord: i32,
    pub last_window_ord: i32,
    pub vectors: Vec<f32>,
    pub norms: Vec<f32>,
    pub word_ords: Vec<i32>,
    pub window_ords: Vec<i32>,
    pub char_starts: Vec<i32>,
    pub char_ends: Vec<i32>,
}

impl DeltaTail {
    pub fn empty(dim: usize, win_rev: i64, last_word_ord: i32, last_window_ord: i32) -> Self {
        Self {
            dim,
            win_rev,
            last_word_ord,
            last_window_ord,
            vectors: Vec::new(),
            norms: Vec::new(),
            word_ords: Vec::new(),
            window_ords: Vec::new(),
            char_starts: Vec::new(),
            char_ends: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.word_ords.len()
    }

    pub fn is_empty(&self) -> bool {
        self.word_ords.is_empty()
    }
}

#[derive(Clone)]
struct ShardSnapshot {
    base: Arc<IndexGeneration>,
    delta: Arc<DeltaTail>,
}

struct ShardEntry {
    key: ShardKey,
    cache_dir: PathBuf,
    db_path: PathBuf,
    vec_db_path: Option<PathBuf>,
    snapshot: RwLock<ShardSnapshot>,
    sync_lock: SyncMutex<()>,
    compacting: AtomicBool,
}

// ============================================================================
// .tvec 与 .f32mmap 序列化 / 反序列化（带 F_3[x] CRC 强校验）
// ============================================================================

fn write_f32m_header<W: Write>(
    w: &mut W,
    dim: usize,
    row_count: usize,
    wm: Watermark,
) -> Result<(), String> {
    let mut hdr = [0u8; F32M_HEADER_BYTES];
    hdr[0..4].copy_from_slice(&F32M_MAGIC);
    hdr[4..8].copy_from_slice(&F32M_VERSION.to_le_bytes());
    hdr[8..12].copy_from_slice(&(dim as u32).to_le_bytes());
    hdr[12..16].copy_from_slice(&0u32.to_le_bytes());
    hdr[16..24].copy_from_slice(&(row_count as u64).to_le_bytes());
    hdr[24..32].copy_from_slice(&wm.source_gen.to_le_bytes());
    hdr[32..40].copy_from_slice(&wm.win_rev.to_le_bytes());
    hdr[40..48].copy_from_slice(&wm.rebuild_rev.to_le_bytes());
    hdr[48..56].copy_from_slice(&wm.max_word_ord.to_le_bytes());
    let crc = gf3_crc16(&hdr[0..56]);
    hdr[56..60].copy_from_slice(&crc.to_le_bytes());
    hdr[60..64].copy_from_slice(&0u32.to_le_bytes());
    w.write_all(&hdr)
        .map_err(|e| format!("write f32mmap header failed: {}", e))
}

fn read_u32_le(bytes: &[u8], off: usize, ctx: &str) -> Result<u32, String> {
    let slice = bytes
        .get(off..off.saturating_add(4))
        .ok_or_else(|| format!("{} truncated at offset {}", ctx, off))?;
    let arr: [u8; 4] = slice
        .try_into()
        .map_err(|_| format!("{} invalid u32 length at offset {}", ctx, off))?;
    Ok(u32::from_le_bytes(arr))
}

fn read_u64_le(bytes: &[u8], off: usize, ctx: &str) -> Result<u64, String> {
    let slice = bytes
        .get(off..off.saturating_add(8))
        .ok_or_else(|| format!("{} truncated at offset {}", ctx, off))?;
    let arr: [u8; 8] = slice
        .try_into()
        .map_err(|_| format!("{} invalid u64 length at offset {}", ctx, off))?;
    Ok(u64::from_le_bytes(arr))
}

fn read_i64_le(bytes: &[u8], off: usize, ctx: &str) -> Result<i64, String> {
    let slice = bytes
        .get(off..off.saturating_add(8))
        .ok_or_else(|| format!("{} truncated at offset {}", ctx, off))?;
    let arr: [u8; 8] = slice
        .try_into()
        .map_err(|_| format!("{} invalid i64 length at offset {}", ctx, off))?;
    Ok(i64::from_le_bytes(arr))
}

fn read_f32_le(bytes: &[u8], off: usize, ctx: &str) -> Result<f32, String> {
    let slice = bytes
        .get(off..off.saturating_add(4))
        .ok_or_else(|| format!("{} truncated at offset {}", ctx, off))?;
    let arr: [u8; 4] = slice
        .try_into()
        .map_err(|_| format!("{} invalid f32 length at offset {}", ctx, off))?;
    Ok(f32::from_le_bytes(arr))
}

#[cfg(not(target_endian = "little"))]
fn read_i32_le(bytes: &[u8], off: usize, ctx: &str) -> Result<i32, String> {
    let slice = bytes
        .get(off..off.saturating_add(4))
        .ok_or_else(|| format!("{} truncated at offset {}", ctx, off))?;
    let arr: [u8; 4] = slice
        .try_into()
        .map_err(|_| format!("{} invalid i32 length at offset {}", ctx, off))?;
    Ok(i32::from_le_bytes(arr))
}

fn validate_f32m_mmap(
    mmap: &Mmap,
    expected_dim: usize,
    expected_rows: usize,
    expected_wm: Watermark,
) -> Result<(), String> {
    validate_vector_dim(expected_dim)?;
    if expected_rows > MAX_ROW_COUNT {
        return Err(format!(
            "f32mmap expected_rows {} exceeds MAX_ROW_COUNT {}",
            expected_rows, MAX_ROW_COUNT
        ));
    }
    let expected_bytes = expected_rows
        .checked_mul(expected_dim)
        .and_then(|v| v.checked_mul(4))
        .and_then(|v| v.checked_add(F32M_HEADER_BYTES))
        .ok_or_else(|| "f32mmap expected_bytes overflow".to_string())?;
    if mmap.len() != expected_bytes {
        return Err(format!(
            "f32mmap size mismatch: expected {}, got {}",
            expected_bytes,
            mmap.len()
        ));
    }
    if mmap.get(0..4) != Some(&F32M_MAGIC[..]) {
        return Err("f32mmap magic mismatch".to_string());
    }
    let ver = read_u32_le(mmap, 4, "f32mmap version")?;
    if ver != F32M_VERSION {
        return Err(format!("f32mmap version mismatch: {}", ver));
    }
    let dim = read_u32_le(mmap, 8, "f32mmap dim")? as usize;
    let row_count_u64 = read_u64_le(mmap, 16, "f32mmap row_count")?;
    let source_gen = read_i64_le(mmap, 24, "f32mmap source_gen")?;
    let win_rev = read_i64_le(mmap, 32, "f32mmap win_rev")?;
    let rebuild_rev = read_i64_le(mmap, 40, "f32mmap rebuild_rev")?;
    let max_word_ord = read_i64_le(mmap, 48, "f32mmap max_word_ord")?;
    let stored_crc = read_u32_le(mmap, 56, "f32mmap stored_crc")?;
    let actual_crc = gf3_crc16(
        mmap.get(0..56)
            .ok_or_else(|| "f32mmap header truncated".to_string())?,
    );
    if stored_crc != actual_crc {
        return Err("f32mmap header F3 CRC mismatch".to_string());
    }
    if dim != expected_dim
        || row_count_u64 != expected_rows as u64
        || source_gen != expected_wm.source_gen
        || win_rev != expected_wm.win_rev
        || rebuild_rev != expected_wm.rebuild_rev
        || max_word_ord != expected_wm.max_word_ord
    {
        return Err("f32mmap header watermark/shape mismatch".to_string());
    }
    Ok(())
}

/// 写出 `.tvec` 文件（Header + `mean_vec` + 列式元数据 + 5-trits/byte 主体 + 4B F_3[x] CRC）。
fn write_tvec_file(
    path: &Path,
    dim: usize,
    row_count: usize,
    gamma: f32,
    fwht_seed: u32,
    wm: Watermark,
    mean_vec: &[f32],
    scales: &[f32],
    norms: &[f32],
    word_ords: &[i32],
    window_ords: &[i32],
    char_starts: &[i32],
    char_ends: &[i32],
    packed_trits: &[u8],
) -> Result<(), String> {
    let header_fixed = 4 + 4 + 4 + 8 + 4 + 4 + 8 * 4; // 60 bytes
    let total_body =
        header_fixed + dim * 4 + row_count * (4 + 4 + 4 + 4 + 4 + 4) + packed_trits.len();
    let mut buf = Vec::with_capacity(total_body + 4);

    buf.extend_from_slice(&TVEC_MAGIC);
    buf.extend_from_slice(&TVEC_VERSION.to_le_bytes());
    buf.extend_from_slice(&(dim as u32).to_le_bytes());
    buf.extend_from_slice(&(row_count as u64).to_le_bytes());
    buf.extend_from_slice(&gamma.to_le_bytes());
    buf.extend_from_slice(&fwht_seed.to_le_bytes());
    buf.extend_from_slice(&wm.source_gen.to_le_bytes());
    buf.extend_from_slice(&wm.win_rev.to_le_bytes());
    buf.extend_from_slice(&wm.rebuild_rev.to_le_bytes());
    buf.extend_from_slice(&wm.max_word_ord.to_le_bytes());

    for &v in mean_vec {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for &v in scales {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for &v in norms {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for &v in word_ords {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for &v in window_ords {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for &v in char_starts {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for &v in char_ends {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    buf.extend_from_slice(packed_trits);

    let crc = gf3_crc16(&buf);
    buf.extend_from_slice(&crc.to_le_bytes());

    let f = File::create(path).map_err(|e| format!("create tvec failed: {}", e))?;
    let mut w = BufWriter::with_capacity(1 << 20, f);
    w.write_all(&buf)
        .map_err(|e| format!("write tvec failed: {}", e))?;
    w.flush().map_err(|e| format!("flush tvec failed: {}", e))?;
    Ok(())
}

/// 从磁盘冷加载 `.tvec` + `.f32mmap` 为 `IndexGeneration`（校验 F_3[x] CRC + 多线程解包 5-trits/byte）。
pub fn load_generation_from_files(
    gen_id: u64,
    tvec_path: PathBuf,
    f32_path: PathBuf,
    expected_dim: Option<usize>,
    orphan_gc: Arc<SyncMutex<Vec<PathBuf>>>,
) -> Result<IndexGeneration, String> {
    let raw = fs::read(&tvec_path).map_err(|e| format!("read tvec failed: {}", e))?;
    if raw.len() < 64 {
        return Err("tvec file too short".to_string());
    }
    let payload_len = raw.len() - 4;
    let stored_crc = read_u32_le(&raw, payload_len, "tvec stored_crc")?;
    let actual_crc = gf3_crc16(
        raw.get(..payload_len)
            .ok_or_else(|| "tvec truncated".to_string())?,
    );
    if stored_crc != actual_crc {
        return Err(format!(
            "tvec F3 CRC mismatch: stored={:#010x}, actual={:#010x}",
            stored_crc, actual_crc
        ));
    }

    if raw.get(0..4) != Some(&TVEC_MAGIC[..]) {
        return Err("tvec magic mismatch".to_string());
    }
    let version = read_u32_le(&raw, 4, "tvec version")?;
    if version != TVEC_VERSION {
        return Err(format!("tvec unsupported version {}", version));
    }
    let dim = read_u32_le(&raw, 8, "tvec dim")? as usize;
    validate_vector_dim(dim).map_err(|e| format!("tvec {}", e))?;
    if let Some(exp) = expected_dim {
        if dim != exp {
            return Err(format!("tvec dim mismatch: expected {}, got {}", exp, dim));
        }
    }
    let row_count_u64 = read_u64_le(&raw, 12, "tvec row_count")?;
    if row_count_u64 > MAX_ROW_COUNT as u64 {
        return Err(format!(
            "tvec row_count {} exceeds MAX_ROW_COUNT {}",
            row_count_u64, MAX_ROW_COUNT
        ));
    }
    let row_count = usize::try_from(row_count_u64)
        .map_err(|_| format!("tvec row_count {} overflows usize", row_count_u64))?;
    let gamma = read_f32_le(&raw, 20, "tvec gamma")?;
    let fwht_seed = read_u32_le(&raw, 24, "tvec fwht_seed")?;
    let source_gen = read_i64_le(&raw, 28, "tvec source_gen")?;
    let win_rev = read_i64_le(&raw, 36, "tvec win_rev")?;
    let rebuild_rev = read_i64_le(&raw, 44, "tvec rebuild_rev")?;
    let max_word_ord = read_i64_le(&raw, 52, "tvec max_word_ord")?;
    let watermark = Watermark {
        source_gen,
        win_rev,
        rebuild_rev,
        max_word_ord,
    };

    let prb = packed_row_bytes(dim);
    let dim_bytes = dim
        .checked_mul(4)
        .ok_or_else(|| "tvec dim*4 overflow".to_string())?;
    let meta_bytes = row_count
        .checked_mul(24)
        .ok_or_else(|| "tvec row_count*24 overflow".to_string())?;
    let packed_bytes = row_count
        .checked_mul(prb)
        .ok_or_else(|| "tvec row_count*prb overflow".to_string())?;
    let expected_payload = 60usize
        .checked_add(dim_bytes)
        .and_then(|v| v.checked_add(meta_bytes))
        .and_then(|v| v.checked_add(packed_bytes))
        .ok_or_else(|| "tvec expected_payload overflow".to_string())?;
    if payload_len != expected_payload {
        return Err(format!(
            "tvec payload size mismatch: expected {}, got {}",
            expected_payload, payload_len
        ));
    }
    let words = dim / 64;
    let total_plane_words = row_count
        .checked_mul(words)
        .ok_or_else(|| "tvec row_count*words overflow".to_string())?;

    let mut cur = 60usize;
    let read_f32_vec = |data: &[u8], off: &mut usize, count: usize| -> Result<Vec<f32>, String> {
        let byte_len = count
            .checked_mul(4)
            .ok_or_else(|| "tvec f32 vec byte_len overflow".to_string())?;
        let end = off
            .checked_add(byte_len)
            .ok_or_else(|| "tvec f32 vec offset overflow".to_string())?;
        let bytes = data
            .get(*off..end)
            .ok_or_else(|| "tvec f32 vec truncated".to_string())?;
        let mut out = vec![0.0f32; count];
        #[cfg(target_endian = "little")]
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), out.as_mut_ptr() as *mut u8, byte_len);
        }
        #[cfg(not(target_endian = "little"))]
        for i in 0..count {
            out[i] = read_f32_le(bytes, i * 4, "tvec f32 vec")?;
        }
        *off = end;
        Ok(out)
    };
    let read_i32_vec = |data: &[u8], off: &mut usize, count: usize| -> Result<Vec<i32>, String> {
        let byte_len = count
            .checked_mul(4)
            .ok_or_else(|| "tvec i32 vec byte_len overflow".to_string())?;
        let end = off
            .checked_add(byte_len)
            .ok_or_else(|| "tvec i32 vec offset overflow".to_string())?;
        let bytes = data
            .get(*off..end)
            .ok_or_else(|| "tvec i32 vec truncated".to_string())?;
        let mut out = vec![0i32; count];
        #[cfg(target_endian = "little")]
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), out.as_mut_ptr() as *mut u8, byte_len);
        }
        #[cfg(not(target_endian = "little"))]
        for i in 0..count {
            out[i] = read_i32_le(bytes, i * 4, "tvec i32 vec")?;
        }
        *off = end;
        Ok(out)
    };

    let mean_vec = read_f32_vec(&raw, &mut cur, dim)?;
    let scales = read_f32_vec(&raw, &mut cur, row_count)?;
    let norms = read_f32_vec(&raw, &mut cur, row_count)?;
    let word_ords = read_i32_vec(&raw, &mut cur, row_count)?;
    let window_ords = read_i32_vec(&raw, &mut cur, row_count)?;
    let char_starts = read_i32_vec(&raw, &mut cur, row_count)?;
    let char_ends = read_i32_vec(&raw, &mut cur, row_count)?;
    let packed_end = cur
        .checked_add(packed_bytes)
        .ok_or_else(|| "tvec packed_slice offset overflow".to_string())?;
    let packed_slice = raw
        .get(cur..packed_end)
        .ok_or_else(|| "tvec packed_slice truncated".to_string())?;

    let mut pos_planes = vec![0u64; total_plane_words];
    let mut neg_planes = vec![0u64; total_plane_words];

    // 复用常驻 ComputePool 并行解包 5-trits/byte（零重复 OS 线程创建开销）
    let pool = compute_pool();
    let threads = pool.num_threads();
    if row_count >= 16_384 && threads > 1 {
        let chunk_rows = (row_count + threads - 1) / threads;
        let chunk_count = (row_count + chunk_rows - 1) / chunk_rows;
        let mut chunk_errs: Vec<Option<String>> = (0..chunk_count).map(|_| None).collect();
        let pos_ptr = pos_planes.as_mut_ptr() as usize;
        let neg_ptr = neg_planes.as_mut_ptr() as usize;
        let errs_ptr = chunk_errs.as_mut_ptr() as usize;
        pool.execute(chunk_count, |t| {
            let row_start = t * chunk_rows;
            let take = chunk_rows.min(row_count.saturating_sub(row_start));
            if take == 0 {
                return;
            }
            let pos_chunk = unsafe {
                std::slice::from_raw_parts_mut(
                    (pos_ptr as *mut u64).add(row_start * words),
                    take * words,
                )
            };
            let neg_chunk = unsafe {
                std::slice::from_raw_parts_mut(
                    (neg_ptr as *mut u64).add(row_start * words),
                    take * words,
                )
            };
            let pk_chunk = &packed_slice[row_start * prb..(row_start + take) * prb];
            for i in 0..take {
                if let Err(e) = decode_row_5trit(
                    &pk_chunk[i * prb..(i + 1) * prb],
                    dim,
                    &mut pos_chunk[i * words..(i + 1) * words],
                    &mut neg_chunk[i * words..(i + 1) * words],
                ) {
                    unsafe {
                        *(errs_ptr as *mut Option<String>).add(t) = Some(e);
                    }
                    return;
                }
            }
        });
        for err_opt in chunk_errs {
            if let Some(e) = err_opt {
                return Err(e);
            }
        }
    } else {
        for i in 0..row_count {
            decode_row_5trit(
                &packed_slice[i * prb..(i + 1) * prb],
                dim,
                &mut pos_planes[i * words..(i + 1) * words],
                &mut neg_planes[i * words..(i + 1) * words],
            )?;
        }
    }

    let f32_file = File::open(&f32_path).map_err(|e| format!("open f32mmap failed: {}", e))?;
    let f32_mmap =
        unsafe { Mmap::map(&f32_file) }.map_err(|e| format!("mmap f32mmap failed: {}", e))?;
    validate_f32m_mmap(&f32_mmap, dim, row_count, watermark)?;

    let (last_word_ord, last_window_ord) = if row_count > 0 {
        (word_ords[row_count - 1], window_ords[row_count - 1])
    } else {
        (-1, -1)
    };

    Ok(IndexGeneration {
        gen_id,
        dim,
        words,
        row_count,
        gamma,
        fwht_seed,
        watermark,
        last_word_ord,
        last_window_ord,
        mean_vec,
        fwht_signs: make_fwht_signs(dim, fwht_seed),
        pos_planes,
        neg_planes,
        scales,
        norms,
        word_ords,
        window_ords,
        char_starts,
        char_ends,
        tvec_path,
        f32_path,
        f32_mmap: Some(f32_mmap),
        retire_files_on_drop: AtomicBool::new(false),
        orphan_gc,
    })
}

/// 从已写好的 `.f32mmap`（只读映射）并行量化并生成 `.tvec` + 内存 `IndexGeneration`。
fn quantize_from_f32mmap_and_finalize(
    gen_id: u64,
    dim: usize,
    row_count: usize,
    gamma: f32,
    fwht_seed: u32,
    watermark: Watermark,
    mean_vec: Vec<f32>,
    norms: Vec<f32>,
    word_ords: Vec<i32>,
    window_ords: Vec<i32>,
    char_starts: Vec<i32>,
    char_ends: Vec<i32>,
    f32_path: PathBuf,
    tvec_path: PathBuf,
    orphan_gc: Arc<SyncMutex<Vec<PathBuf>>>,
) -> Result<IndexGeneration, String> {
    let f32_file = File::open(&f32_path).map_err(|e| format!("open f32mmap failed: {}", e))?;
    let f32_mmap =
        unsafe { Mmap::map(&f32_file) }.map_err(|e| format!("mmap f32mmap failed: {}", e))?;
    validate_f32m_mmap(&f32_mmap, dim, row_count, watermark)?;

    let words = dim / 64;
    let prb = packed_row_bytes(dim);
    let fwht_signs = make_fwht_signs(dim, fwht_seed);

    let mut pos_planes = vec![0u64; row_count * words];
    let mut neg_planes = vec![0u64; row_count * words];
    let mut scales = vec![0.0f32; row_count];
    let mut packed_trits = vec![0u8; row_count * prb];

    let pool = compute_pool();
    let threads = pool.num_threads();
    let data_bytes = &f32_mmap[F32M_HEADER_BYTES..];

    let quantize_slice = |row_start: usize,
                          take: usize,
                          pos_chunk: &mut [u64],
                          neg_chunk: &mut [u64],
                          scale_chunk: &mut [f32],
                          pk_chunk: &mut [u8]| {
        let mut tmp = vec![0.0f32; dim];
        for local_i in 0..take {
            let row_idx = row_start + local_i;
            let b_off = row_idx * dim * 4;
            let raw_row = &data_bytes[b_off..b_off + dim * 4];
            for j in 0..dim {
                let v = f32::from_le_bytes([
                    raw_row[j * 4],
                    raw_row[j * 4 + 1],
                    raw_row[j * 4 + 2],
                    raw_row[j * 4 + 3],
                ]);
                tmp[j] = v - mean_vec[j];
            }
            fwht_in_place(&mut tmp, &fwht_signs);
            let p_sl = &mut pos_chunk[local_i * words..(local_i + 1) * words];
            let n_sl = &mut neg_chunk[local_i * words..(local_i + 1) * words];
            let (_nnz, c_i) = quantize_1trit_row(&tmp, gamma, p_sl, n_sl);
            scale_chunk[local_i] = c_i;
            encode_row_5trit(
                p_sl,
                n_sl,
                dim,
                &mut pk_chunk[local_i * prb..(local_i + 1) * prb],
            );
        }
    };

    if row_count >= 2048 && threads > 1 {
        let chunk_rows = (row_count + threads - 1) / threads;
        let chunk_count = (row_count + chunk_rows - 1) / chunk_rows;
        let pos_ptr = pos_planes.as_mut_ptr() as usize;
        let neg_ptr = neg_planes.as_mut_ptr() as usize;
        let sc_ptr = scales.as_mut_ptr() as usize;
        let pk_ptr = packed_trits.as_mut_ptr() as usize;
        pool.execute(chunk_count, |t| {
            let row_start = t * chunk_rows;
            let take = chunk_rows.min(row_count.saturating_sub(row_start));
            if take == 0 {
                return;
            }
            let pos_chunk = unsafe {
                std::slice::from_raw_parts_mut(
                    (pos_ptr as *mut u64).add(row_start * words),
                    take * words,
                )
            };
            let neg_chunk = unsafe {
                std::slice::from_raw_parts_mut(
                    (neg_ptr as *mut u64).add(row_start * words),
                    take * words,
                )
            };
            let sc_chunk = unsafe {
                std::slice::from_raw_parts_mut((sc_ptr as *mut f32).add(row_start), take)
            };
            let pk_chunk = unsafe {
                std::slice::from_raw_parts_mut(
                    (pk_ptr as *mut u8).add(row_start * prb),
                    take * prb,
                )
            };
            quantize_slice(row_start, take, pos_chunk, neg_chunk, sc_chunk, pk_chunk);
        });
    } else {
        quantize_slice(
            0,
            row_count,
            &mut pos_planes,
            &mut neg_planes,
            &mut scales,
            &mut packed_trits,
        );
    }

    let tvec_tmp = tvec_path.with_extension("tvec.tmp");
    let mut tvec_tmp_guard = TempFileGuard::new(tvec_tmp.clone());
    write_tvec_file(
        &tvec_tmp,
        dim,
        row_count,
        gamma,
        fwht_seed,
        watermark,
        &mean_vec,
        &scales,
        &norms,
        &word_ords,
        &window_ords,
        &char_starts,
        &char_ends,
        &packed_trits,
    )?;
    atomic_replace_file(&tvec_tmp, &tvec_path)?;
    tvec_tmp_guard.disarm();

    let (last_word_ord, last_window_ord) = if row_count > 0 {
        (word_ords[row_count - 1], window_ords[row_count - 1])
    } else {
        (-1, -1)
    };

    Ok(IndexGeneration {
        gen_id,
        dim,
        words,
        row_count,
        gamma,
        fwht_seed,
        watermark,
        last_word_ord,
        last_window_ord,
        mean_vec,
        fwht_signs,
        pos_planes,
        neg_planes,
        scales,
        norms,
        word_ords,
        window_ords,
        char_starts,
        char_ends,
        tvec_path,
        f32_path,
        f32_mmap: Some(f32_mmap),
        retire_files_on_drop: AtomicBool::new(false),
        orphan_gc,
    })
}

fn atomic_replace_file(src: &Path, dst: &Path) -> Result<(), String> {
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    #[cfg(windows)]
    {
        for _ in 0..3 {
            let _ = fs::remove_file(dst);
            if fs::rename(src, dst).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fs::rename(src, dst).map_err(|e| {
        format!(
            "atomic replace {} -> {} failed: {}",
            src.display(),
            dst.display(),
            e
        )
    })
}

fn write_current_pointer(cache_dir: &Path, ptr: &CurrentPointerFile) -> Result<(), String> {
    if !is_safe_single_filename(&ptr.tvec_file) || !is_safe_single_filename(&ptr.f32_file) {
        return Err("CURRENT pointer contains unsafe filename".to_string());
    }
    let nonce = unique_nonce();
    let tmp = cache_dir.join(format!("CURRENT.tmp.{}", nonce));
    let mut tmp_guard = TempFileGuard::new(tmp.clone());
    let dst = cache_dir.join("CURRENT");
    let raw = serde_json::to_vec_pretty(ptr).map_err(|e| e.to_string())?;
    fs::write(&tmp, raw).map_err(|e| format!("write CURRENT.tmp failed: {}", e))?;
    atomic_replace_file(&tmp, &dst)?;
    tmp_guard.disarm();
    Ok(())
}

fn read_current_pointer(cache_dir: &Path) -> Option<CurrentPointerFile> {
    let raw = fs::read(cache_dir.join("CURRENT")).ok()?;
    let ptr: CurrentPointerFile = serde_json::from_slice(&raw).ok()?;
    // 严格防止 CURRENT 中的文件名路径穿越（../evil、子目录、驱动器前缀等）
    if !is_safe_single_filename(&ptr.tvec_file) || !is_safe_single_filename(&ptr.f32_file) {
        return None;
    }
    if validate_vector_dim(ptr.dim).is_err() || ptr.row_count > MAX_ROW_COUNT {
        return None;
    }
    Some(ptr)
}

fn current_pointer_for_gen(gen: &IndexGeneration) -> Result<CurrentPointerFile, String> {
    let tvec_file = gen
        .tvec_path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "invalid tvec filename".to_string())?
        .to_string();
    let f32_file = gen
        .f32_path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "invalid f32 filename".to_string())?
        .to_string();
    Ok(CurrentPointerFile {
        gen_id: gen.gen_id,
        tvec_file,
        f32_file,
        dim: gen.dim,
        row_count: gen.row_count,
        source_gen: gen.watermark.source_gen,
        win_rev: gen.watermark.win_rev,
        rebuild_rev: gen.watermark.rebuild_rev,
        max_word_ord: gen.watermark.max_word_ord,
        gamma: gen.gamma,
        fwht_seed: gen.fwht_seed,
    })
}

fn unique_nonce() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    ts ^ (SEQ
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15))
}

// ============================================================================
// SQLite 只读访问（兼容 meta.sqlite 单库与 vectors.sqlite 分库，零写锁阻塞）
// ============================================================================

fn open_sqlite_readonly(path: &Path) -> Result<Connection, String> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)
        .map_err(|e| format!("open sqlite readonly {} failed: {}", path.display(), e))?;
    let _ = conn.busy_timeout(Duration::from_millis(5000));
    let _ = conn.execute_batch(
        "PRAGMA query_only = ON;\nPRAGMA read_uncommitted = OFF;\nPRAGMA cache_size = -16384;\nPRAGMA temp_store = MEMORY;\nPRAGMA mmap_size = 134217728;",
    );
    Ok(conn)
}

fn read_sqlite_watermark(
    meta_db_path: &Path,
    vec_db_path: Option<&Path>,
    echo_source_id: &str,
    model_key: &str,
) -> Result<(Watermark, usize), String> {
    let meta_conn = open_sqlite_readonly(meta_db_path)?;
    let source_gen: i64 = meta_conn
        .query_row(
            "SELECT generation FROM echo_index_sources WHERE echo_source_id=?1",
            params![echo_source_id],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let target_path = vec_db_path.unwrap_or(meta_db_path);
    let vec_conn = if target_path == meta_db_path {
        meta_conn
    } else {
        open_sqlite_readonly(target_path)?
    };

    let (win_rev, rebuild_rev): (i64, i64) = vec_conn
        .query_row(
            "SELECT revision, rebuild_revision FROM echo_window_state WHERE echo_source_id=?1 AND model_key=?2",
            params![echo_source_id, model_key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap_or((0, 0));

    let dim: usize = vec_conn
        .query_row(
            "SELECT dimension FROM echo_vector_models WHERE model_key=?1",
            params![model_key],
            |r| r.get::<_, i64>(0),
        )
        .map(|d| d.max(0) as usize)
        .unwrap_or(0);

    let max_word_ord: i64 = vec_conn
        .query_row(
            "SELECT COALESCE(MAX(word_ord), -1) FROM echo_word_windows WHERE echo_source_id=?1 AND model_key=?2",
            params![echo_source_id, model_key],
            |r| r.get(0),
        )
        .unwrap_or(-1);

    Ok((
        Watermark {
            source_gen,
            win_rev,
            rebuild_rev,
            max_word_ord,
        },
        dim,
    ))
}

/// 零 OOM 流式构建新代次：单连接 `BEGIN DEFERRED` 读事务保证水位与全表扫描来自同一 MVCC 快照；
/// Pass 1 流式写 `.f32mmap` 同时累加均值；Pass 2 并行量化写 `.tvec`（`CURRENT` 交由安装锁统一原子切换）。
fn build_generation_from_sqlite(
    gen_id: u64,
    cache_dir: &Path,
    meta_db_path: &Path,
    vec_db_path: Option<&Path>,
    echo_source_id: &str,
    model_key: &str,
    expected_dim: usize,
    watermark_override: Option<Watermark>,
    gamma: f32,
    orphan_gc: Arc<SyncMutex<Vec<PathBuf>>>,
) -> Result<IndexGeneration, String> {
    validate_vector_dim(expected_dim)?;
    fs::create_dir_all(cache_dir)
        .map_err(|e| format!("create cache dir {} failed: {}", cache_dir.display(), e))?;

    let same_db = vec_db_path.is_none() || vec_db_path == Some(meta_db_path);
    let target_db = vec_db_path.unwrap_or(meta_db_path);
    let conn = open_sqlite_readonly(target_db)?;

    // 单连接 BEGIN DEFERRED 读事务：确保 watermark 与 echo_word_windows 全表扫描处于同一只读快照
    conn.execute_batch("BEGIN DEFERRED")
        .map_err(|e| format!("begin deferred read tx failed: {}", e))?;

    let read_res: Result<_, String> = (|| {
        let source_gen: i64 = if same_db {
            conn.query_row(
                "SELECT generation FROM echo_index_sources WHERE echo_source_id=?1",
                params![echo_source_id],
                |r| r.get(0),
            )
            .unwrap_or(0)
        } else {
            let meta_conn = open_sqlite_readonly(meta_db_path)?;
            meta_conn
                .query_row(
                    "SELECT generation FROM echo_index_sources WHERE echo_source_id=?1",
                    params![echo_source_id],
                    |r| r.get(0),
                )
                .unwrap_or(0)
        };

        let (win_rev, rebuild_rev): (i64, i64) = conn
            .query_row(
                "SELECT revision, rebuild_revision FROM echo_window_state WHERE echo_source_id=?1 AND model_key=?2",
                params![echo_source_id, model_key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((0, 0));

        let db_dim: usize = conn
            .query_row(
                "SELECT dimension FROM echo_vector_models WHERE model_key=?1",
                params![model_key],
                |r| r.get::<_, i64>(0),
            )
            .map(|d| d.max(0) as usize)
            .unwrap_or(0);
        if db_dim > 0 && db_dim != expected_dim {
            return Err(format!(
                "model dim mismatch: expected {}, db has {}",
                expected_dim, db_dim
            ));
        }

        let mut wm = watermark_override.unwrap_or(Watermark {
            source_gen,
            win_rev,
            rebuild_rev,
            max_word_ord: -1,
        });

        let nonce = unique_nonce();
        let f32_name = format!("gen_{}_{:016x}.f32mmap", gen_id, nonce);
        let tvec_name = format!("gen_{}_{:016x}.tvec", gen_id, nonce);
        let f32_path = cache_dir.join(&f32_name);
        let tvec_path = cache_dir.join(&tvec_name);
        let f32_tmp = f32_path.with_extension("f32mmap.tmp");
        let mut f32_tmp_guard = TempFileGuard::new(f32_tmp.clone());

        let mut mean_sum = vec![0.0f64; expected_dim];
        let mut norms: Vec<f32> = Vec::new();
        let mut word_ords: Vec<i32> = Vec::new();
        let mut window_ords: Vec<i32> = Vec::new();
        let mut char_starts: Vec<i32> = Vec::new();
        let mut char_ends: Vec<i32> = Vec::new();
        let mut row_count = 0usize;
        let mut max_word_ord = -1i64;

        {
            let f = OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(&f32_tmp)
                .map_err(|e| format!("create f32mmap.tmp failed: {}", e))?;
            let mut writer = BufWriter::with_capacity(2 << 20, f);
            // 占位 64 字节头，扫完后回填真实 row_count 与 max_word_ord
            writer
                .write_all(&[0u8; F32M_HEADER_BYTES])
                .map_err(|e| format!("write placeholder header failed: {}", e))?;

            let mut stmt = conn
                .prepare(
                    "SELECT word_ord, window_ord, char_start, char_end, vector_dimension, vector_blob \
                     FROM echo_word_windows \
                     WHERE echo_source_id=?1 AND model_key=?2 \
                     ORDER BY word_ord, window_ord",
                )
                .map_err(|e| format!("prepare window scan failed: {}", e))?;

            let stride = expected_dim
                .checked_mul(4)
                .ok_or_else(|| "expected_dim*4 overflow".to_string())?;
            let mut rows = stmt
                .query(params![echo_source_id, model_key])
                .map_err(|e| format!("query echo_word_windows failed: {}", e))?;

            while let Some(row) = rows
                .next()
                .map_err(|e| format!("step echo_word_windows failed: {}", e))?
            {
                if row_count >= MAX_ROW_COUNT {
                    return Err(format!("row_count exceeds MAX_ROW_COUNT {}", MAX_ROW_COUNT));
                }
                let w_ord: i32 = row.get(0).map_err(|e| e.to_string())?;
                let win_ord: i32 = row.get(1).map_err(|e| e.to_string())?;
                let c_start: i32 = row.get(2).map_err(|e| e.to_string())?;
                let c_end: i32 = row.get(3).map_err(|e| e.to_string())?;
                let v_dim: i64 = row.get(4).map_err(|e| e.to_string())?;
                let blob: Vec<u8> = row.get(5).map_err(|e| e.to_string())?;
                if v_dim as usize != expected_dim || blob.len() != stride {
                    return Err(format!(
                        "corrupt vector row word_ord={}, dim={}, blob_len={}",
                        w_ord,
                        v_dim,
                        blob.len()
                    ));
                }

                writer
                    .write_all(&blob)
                    .map_err(|e| format!("write f32 vector failed: {}", e))?;

                let mut norm_sq = 0.0f64;
                for j in 0..expected_dim {
                    let v = f32::from_le_bytes([
                        blob[j * 4],
                        blob[j * 4 + 1],
                        blob[j * 4 + 2],
                        blob[j * 4 + 3],
                    ]) as f64;
                    mean_sum[j] += v;
                    norm_sq += v * v;
                }
                norms.push(norm_sq.sqrt() as f32);
                word_ords.push(w_ord);
                window_ords.push(win_ord);
                char_starts.push(c_start);
                char_ends.push(c_end);
                if (w_ord as i64) > max_word_ord {
                    max_word_ord = w_ord as i64;
                }
                row_count += 1;
            }

            writer
                .flush()
                .map_err(|e| format!("flush f32mmap.tmp failed: {}", e))?;
            let mut inner_file = writer
                .into_inner()
                .map_err(|e| format!("finalize f32mmap.tmp failed: {}", e))?;
            wm.max_word_ord = max_word_ord;
            inner_file
                .seek(SeekFrom::Start(0))
                .map_err(|e| format!("seek f32mmap.tmp header failed: {}", e))?;
            write_f32m_header(&mut inner_file, expected_dim, row_count, wm)?;
            inner_file
                .flush()
                .map_err(|e| format!("flush f32mmap.tmp header failed: {}", e))?;
        }

        if row_count == 0 {
            return Err("ECHO_WINDOW_SOURCE_EMPTY".to_string());
        }

        atomic_replace_file(&f32_tmp, &f32_path)?;
        f32_tmp_guard.disarm();

        let inv_n = 1.0f64 / (row_count as f64);
        let mean_vec: Vec<f32> = mean_sum.into_iter().map(|s| (s * inv_n) as f32).collect();
        Ok((
            wm,
            row_count,
            mean_vec,
            norms,
            word_ords,
            window_ords,
            char_starts,
            char_ends,
            f32_path,
            tvec_path,
        ))
    })();

    let _ = conn.execute_batch("COMMIT");
    let (
        wm,
        row_count,
        mean_vec,
        norms,
        word_ords,
        window_ords,
        char_starts,
        char_ends,
        f32_path,
        tvec_path,
    ) = read_res?;

    quantize_from_f32mmap_and_finalize(
        gen_id,
        expected_dim,
        row_count,
        gamma,
        FWHT_SIGN_SEED,
        wm,
        mean_vec,
        norms,
        word_ords,
        window_ords,
        char_starts,
        char_ends,
        f32_path,
        tvec_path,
        orphan_gc,
    )
}

/// 免 SQL Compaction：流式拷贝旧 `.f32mmap` 主体 + 追加 `DeltaTail` 向量写出新代次文件。
/// 注意：绝不在此处写 `CURRENT`，必须由调用方在持有 `snapshot.write()` 且确认基代未漂移后原子更新 `CURRENT`！
pub fn compact_generation_without_sql(
    gen_id: u64,
    cache_dir: &Path,
    base: &IndexGeneration,
    delta: &DeltaTail,
    orphan_gc: Arc<SyncMutex<Vec<PathBuf>>>,
) -> Result<IndexGeneration, String> {
    if delta.is_empty() {
        return Err("delta is empty".to_string());
    }
    let dim = base.dim;
    validate_vector_dim(dim)?;
    let old_n = base.row_count;
    let add_n = delta.len();
    let new_n = old_n
        .checked_add(add_n)
        .ok_or_else(|| "compaction row_count overflow".to_string())?;
    if new_n > MAX_ROW_COUNT {
        return Err(format!(
            "compaction row_count {} exceeds MAX_ROW_COUNT {}",
            new_n, MAX_ROW_COUNT
        ));
    }

    let mut new_wm = base.watermark;
    new_wm.win_rev = delta.win_rev;
    new_wm.max_word_ord = new_wm.max_word_ord.max(delta.last_word_ord as i64);

    let nonce = unique_nonce();
    let f32_name = format!("gen_{}_{:016x}.f32mmap", gen_id, nonce);
    let tvec_name = format!("gen_{}_{:016x}.tvec", gen_id, nonce);
    let f32_path = cache_dir.join(&f32_name);
    let tvec_path = cache_dir.join(&tvec_name);
    let f32_tmp = f32_path.with_extension("f32mmap.tmp");
    let mut f32_tmp_guard = TempFileGuard::new(f32_tmp.clone());

    // 1) 直接从旧代次只读 Mmap 流式写出主体 + 追加 delta 向量（完全不碰 SQLite，也不怕旧路径在并发重建期间被标记删除）
    {
        let dst_file = OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&f32_tmp)
            .map_err(|e| format!("create compacted f32mmap.tmp failed: {}", e))?;
        let mut dst = BufWriter::with_capacity(2 << 20, dst_file);
        write_f32m_header(&mut dst, dim, new_n, new_wm)?;

        let copy_bytes_usize = old_n
            .checked_mul(dim)
            .and_then(|v| v.checked_mul(4))
            .ok_or_else(|| "compaction copy_bytes overflow".to_string())?;
        if let Some(ref mmap) = base.f32_mmap {
            let end_off = F32M_HEADER_BYTES
                .checked_add(copy_bytes_usize)
                .ok_or_else(|| "compaction mmap end overflow".to_string())?;
            if end_off > mmap.len() {
                return Err(format!(
                    "old f32mmap truncated during compaction: expected {}, got {}",
                    end_off,
                    mmap.len()
                ));
            }
            for chunk in mmap[F32M_HEADER_BYTES..end_off].chunks(2 << 20) {
                dst.write_all(chunk)
                    .map_err(|e| format!("stream write old f32mmap failed: {}", e))?;
            }
        } else {
            let mut src = BufReader::with_capacity(
                2 << 20,
                File::open(&base.f32_path)
                    .map_err(|e| format!("open old f32mmap for compaction failed: {}", e))?,
            );
            src.seek(SeekFrom::Start(F32M_HEADER_BYTES as u64))
                .map_err(|e| format!("seek old f32mmap failed: {}", e))?;
            let copy_bytes = copy_bytes_usize as u64;
            let copied = std::io::copy(&mut src.take(copy_bytes), &mut dst)
                .map_err(|e| format!("stream copy old f32mmap failed: {}", e))?;
            if copied != copy_bytes {
                return Err(format!(
                    "short copy during compaction: expected {}, copied {}",
                    copy_bytes, copied
                ));
            }
        }
        for &v in &delta.vectors {
            dst.write_all(&v.to_le_bytes())
                .map_err(|e| format!("append delta f32 failed: {}", e))?;
        }
        dst.flush()
            .map_err(|e| format!("flush compacted f32mmap.tmp failed: {}", e))?;
    }
    atomic_replace_file(&f32_tmp, &f32_path)?;
    f32_tmp_guard.disarm();

    // 2) 增量计算新全局均值与合并元数据
    let mut new_mean = vec![0.0f32; dim];
    let inv_new_n = 1.0f64 / (new_n as f64);
    for j in 0..dim {
        let mut acc = (base.mean_vec[j] as f64) * (old_n as f64);
        for k in 0..add_n {
            acc += delta.vectors[k * dim + j] as f64;
        }
        new_mean[j] = (acc * inv_new_n) as f32;
    }

    let mut norms = Vec::with_capacity(new_n);
    norms.extend_from_slice(&base.norms);
    norms.extend_from_slice(&delta.norms);

    let mut word_ords = Vec::with_capacity(new_n);
    word_ords.extend_from_slice(&base.word_ords);
    word_ords.extend_from_slice(&delta.word_ords);

    let mut window_ords = Vec::with_capacity(new_n);
    window_ords.extend_from_slice(&base.window_ords);
    window_ords.extend_from_slice(&delta.window_ords);

    let mut char_starts = Vec::with_capacity(new_n);
    char_starts.extend_from_slice(&base.char_starts);
    char_starts.extend_from_slice(&delta.char_starts);

    let mut char_ends = Vec::with_capacity(new_n);
    char_ends.extend_from_slice(&base.char_ends);
    char_ends.extend_from_slice(&delta.char_ends);

    quantize_from_f32mmap_and_finalize(
        gen_id,
        dim,
        new_n,
        base.gamma,
        base.fwht_seed,
        new_wm,
        new_mean,
        norms,
        word_ords,
        window_ords,
        char_starts,
        char_ends,
        f32_path,
        tvec_path,
        orphan_gc,
    )
}

// ============================================================================
// 搜索执行（Stage 0 并行位切片粗排 + Stage 1 Mmap 精确精排 + DeltaTail 归并）
// ============================================================================

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TernaryHit {
    pub score: f64,
    pub word_ord: i32,
    pub window_ord: i32,
    pub char_start: i32,
    pub char_end: i32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TernaryQueryOutput {
    pub simd_tier: String,
    pub stage0_ms: f64,
    pub stage1_ms: f64,
    pub total_ms: f64,
    pub scanned: usize,
    pub oversampled_m: usize,
    pub delta_scanned: usize,
    pub generation: i64,
    pub revision: i64,
    pub rebuild_revision: i64,
    pub results: Vec<TernaryHit>,
}

pub fn execute_search_on_snapshot(
    base: &IndexGeneration,
    delta: &DeltaTail,
    query: &[f32],
    limit: usize,
    tier_override: Option<SimdTier>,
) -> Result<TernaryQueryOutput, String> {
    execute_search_on_snapshot_inner(base, delta, query, limit, tier_override, false)
}

fn execute_search_on_snapshot_inner(
    base: &IndexGeneration,
    delta: &DeltaTail,
    query: &[f32],
    limit: usize,
    tier_override: Option<SimdTier>,
    force_serial: bool,
) -> Result<TernaryQueryOutput, String> {
    let t_total = Instant::now();
    let dim = base.dim;
    if query.len() != dim {
        return Err(format!(
            "query dim mismatch: expected {}, got {}",
            dim,
            query.len()
        ));
    }
    let tier = tier_override
        .map(SimdTier::clamp_to_host)
        .unwrap_or_else(detect_simd_tier);
    let limit = limit.clamp(1, 200);
    let n = base.row_count;

    // 计算查询向量模长（与 echo-window-search.mjs 保持一致）
    let mut q_norm_sq = 0.0f64;
    for &v in query {
        q_norm_sq += (v as f64) * (v as f64);
    }
    let q_norm = q_norm_sq.sqrt();
    let inv_q_norm = if q_norm > 0.0 { 1.0 / q_norm } else { 0.0 };

    // Stage 0：N <= 1024 直接跳过粗排全量精确扫描；N > 1024 跑常驻线程池 2-Level Asymmetric SIMD 粗排
    let t0 = Instant::now();
    let oversampled_m = compute_oversample_m(n, limit);
    let candidate_indices: Vec<usize> = if n <= EXACT_SCAN_THRESHOLD {
        (0..n).collect()
    } else {
        let mut q_rot = query.to_vec();
        fwht_in_place(&mut q_rot, &base.fwht_signs);
        let q2 = quantize_2level_query(&q_rot, base.gamma);

        let pool = compute_pool();
        let threads = if !force_serial && n >= PARALLEL_STAGE0_THRESHOLD {
            pool.num_threads().min((n + 8_191) / 8_192)
        } else {
            1
        };

        let merged_heap = if threads > 1 {
            let chunk = (n + threads - 1) / threads;
            let chunk_count = (n + chunk - 1) / chunk;
            // 无锁分片结果槽：每个 worker 独占写入 slots[t]，零互斥量分配/加锁开销
            let mut partial_slots: Vec<Option<TopMHeap>> =
                (0..chunk_count).map(|_| None).collect();
            let slots_ptr = partial_slots.as_mut_ptr() as usize;
            let pos_ref = &base.pos_planes;
            let neg_ref = &base.neg_planes;
            let sc_ref = &base.scales;
            let q2_ref = &q2;
            let words = base.words;

            pool.execute(chunk_count, |t| {
                let st = t * chunk;
                if st >= n {
                    return;
                }
                let en = (st + chunk).min(n);
                let h = scan_stage0_range(
                    tier,
                    words,
                    pos_ref,
                    neg_ref,
                    sc_ref,
                    q2_ref,
                    st,
                    en,
                    oversampled_m,
                );
                unsafe {
                    *(slots_ptr as *mut Option<TopMHeap>).add(t) = Some(h);
                }
            });

            let mut merged = TopMHeap::new(oversampled_m);
            for slot in partial_slots {
                if let Some(h) = slot {
                    for k in 0..h.scores.len() {
                        merged.push(h.scores[k], h.indices[k]);
                    }
                }
            }
            merged
        } else {
            scan_stage0_range(
                tier,
                base.words,
                &base.pos_planes,
                &base.neg_planes,
                &base.scales,
                &q2,
                0,
                n,
                oversampled_m,
            )
        };

        let mut idxs: Vec<usize> = merged_heap
            .indices
            .into_iter()
            .map(|v| v as usize)
            .collect();
        // 按行号升序排序以实现 .f32mmap 顺序页缓存访问
        idxs.sort_unstable();
        idxs
    };
    let stage0_ms = t0.elapsed().as_secs_f64() * 1000.0;

    // Stage 1：从 .f32mmap 并行 AVX2+FMA 精确重排 + 精确扫描 DeltaTail
    let t1 = Instant::now();
    let cand_len = candidate_indices.len();
    let mut cand_scores = vec![0.0f64; cand_len];

    if cand_len > 0 {
        let mmap = base
            .f32_mmap
            .as_ref()
            .ok_or_else(|| "f32_mmap is not mapped".to_string())?;
        let expected_len = F32M_HEADER_BYTES + base.row_count * dim * 4;
        if mmap.len() < expected_len {
            return Err(format!(
                "f32_mmap truncated: expected >= {}, got {}",
                expected_len,
                mmap.len()
            ));
        }
        let mmap_data = &mmap[F32M_HEADER_BYTES..expected_len];
        let aligned_le = cfg!(target_endian = "little")
            && ((mmap_data.as_ptr() as usize) % std::mem::align_of::<f32>() == 0);

        let pool = compute_pool();
        let s1_threads = if !force_serial && cand_len >= 512 {
            pool.num_threads().min((cand_len + 255) / 256)
        } else {
            1
        };

        if aligned_le && tier == SimdTier::Avx2PopcntFma {
            #[cfg(target_arch = "x86_64")]
            {
                if s1_threads > 1 {
                    let chunk = (cand_len + s1_threads - 1) / s1_threads;
                    let chunk_count = (cand_len + chunk - 1) / chunk;
                    let scores_ptr = cand_scores.as_mut_ptr() as usize;
                    let idxs_ref = &candidate_indices;
                    let norms_ref = &base.norms;
                    pool.execute(chunk_count, |t| {
                        let st = t * chunk;
                        if st >= cand_len {
                            return;
                        }
                        let en = (st + chunk).min(cand_len);
                        let out_sl = unsafe {
                            std::slice::from_raw_parts_mut(
                                (scores_ptr as *mut f64).add(st),
                                en - st,
                            )
                        };
                        unsafe {
                            stage1_score_batch_avx2_fma(
                                mmap_data,
                                dim,
                                norms_ref,
                                query,
                                inv_q_norm,
                                &idxs_ref[st..en],
                                out_sl,
                            );
                        }
                    });
                } else {
                    unsafe {
                        stage1_score_batch_avx2_fma(
                            mmap_data,
                            dim,
                            &base.norms,
                            query,
                            inv_q_norm,
                            &candidate_indices,
                            &mut cand_scores,
                        );
                    }
                }
            }
            #[cfg(not(target_arch = "x86_64"))]
            for (i, &row_idx) in candidate_indices.iter().enumerate() {
                let v_norm = base.norms[row_idx] as f64;
                cand_scores[i] = if v_norm == 0.0 || inv_q_norm == 0.0 {
                    0.0
                } else {
                    base.exact_dot_from_mmap(tier, row_idx, query)? * inv_q_norm / v_norm
                };
            }
        } else if s1_threads > 1 {
            let chunk = (cand_len + s1_threads - 1) / s1_threads;
            let chunk_count = (cand_len + chunk - 1) / chunk;
            let scores_ptr = cand_scores.as_mut_ptr() as usize;
            let idxs_ref = &candidate_indices;
            let norms_ref = &base.norms;
            let mut chunk_errs: Vec<Option<String>> = (0..chunk_count).map(|_| None).collect();
            let errs_ptr = chunk_errs.as_mut_ptr() as usize;
            pool.execute(chunk_count, |t| {
                let st = t * chunk;
                if st >= cand_len {
                    return;
                }
                let en = (st + chunk).min(cand_len);
                let out_sl = unsafe {
                    std::slice::from_raw_parts_mut((scores_ptr as *mut f64).add(st), en - st)
                };
                for (offset, &row_idx) in idxs_ref[st..en].iter().enumerate() {
                    let v_norm = norms_ref[row_idx] as f64;
                    if v_norm == 0.0 || inv_q_norm == 0.0 {
                        out_sl[offset] = 0.0;
                    } else {
                        match base.exact_dot_from_mmap(tier, row_idx, query) {
                            Ok(dot) => out_sl[offset] = dot * inv_q_norm / v_norm,
                            Err(e) => {
                                unsafe {
                                    *(errs_ptr as *mut Option<String>).add(t) = Some(e);
                                }
                                return;
                            }
                        }
                    }
                }
            });
            for err_opt in chunk_errs {
                if let Some(e) = err_opt {
                    return Err(e);
                }
            }
        } else {
            for (i, &row_idx) in candidate_indices.iter().enumerate() {
                let v_norm = base.norms[row_idx] as f64;
                cand_scores[i] = if v_norm == 0.0 || inv_q_norm == 0.0 {
                    0.0
                } else {
                    base.exact_dot_from_mmap(tier, row_idx, query)? * inv_q_norm / v_norm
                };
            }
        }
    }

    let mut ranked: Vec<TernaryHit> = Vec::with_capacity(cand_len + delta.len());
    for i in 0..cand_len {
        let row_idx = candidate_indices[i];
        ranked.push(TernaryHit {
            score: cand_scores[i],
            word_ord: base.word_ords[row_idx],
            window_ord: base.window_ords[row_idx],
            char_start: base.char_starts[row_idx],
            char_end: base.char_ends[row_idx],
        });
    }

    let delta_n = delta.len();
    for k in 0..delta_n {
        let v_norm = delta.norms[k] as f64;
        let score = if v_norm == 0.0 || inv_q_norm == 0.0 {
            0.0
        } else {
            let v_slice = &delta.vectors[k * dim..(k + 1) * dim];
            dot_f32(tier, v_slice, query) * inv_q_norm / v_norm
        };
        ranked.push(TernaryHit {
            score,
            word_ord: delta.word_ords[k],
            window_ord: delta.window_ords[k],
            char_start: delta.char_starts[k],
            char_end: delta.char_ends[k],
        });
    }

    let cmp = |a: &TernaryHit, b: &TernaryHit| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.word_ord.cmp(&b.word_ord))
            .then_with(|| a.window_ord.cmp(&b.window_ord))
    };
    if ranked.len() > limit {
        // O(N) 部分选择 Top-limit 后仅对前 limit 项做全序排序（替代 O(N log N) 全排）
        ranked.select_nth_unstable_by(limit, cmp);
        ranked.truncate(limit);
    }
    ranked.sort_by(cmp);
    let stage1_ms = t1.elapsed().as_secs_f64() * 1000.0;
    let total_ms = t_total.elapsed().as_secs_f64() * 1000.0;

    Ok(TernaryQueryOutput {
        simd_tier: tier.as_str().to_string(),
        stage0_ms,
        stage1_ms,
        total_ms,
        scanned: n + delta_n,
        oversampled_m,
        delta_scanned: delta_n,
        generation: base.watermark.source_gen,
        revision: delta.win_rev,
        rebuild_revision: base.watermark.rebuild_rev,
        results: ranked,
    })
}

// ============================================================================
// HTTP 二进制帧解码与 API 请求/响应结构体
// ============================================================================

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TernarySearchMeta {
    pub db_path: String,
    #[serde(default)]
    pub vec_db_path: Option<String>,
    #[serde(default)]
    pub library_dir: Option<String>,
    pub echo_source_id: String,
    pub model_key: String,
    pub dim: usize,
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub source_generation: i64,
    #[serde(default)]
    pub revision: i64,
    #[serde(default)]
    pub rebuild_revision: i64,
    #[serde(default)]
    pub gamma: Option<f32>,
}

fn default_limit() -> usize {
    10
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TernarySyncRequest {
    pub db_path: String,
    #[serde(default)]
    pub vec_db_path: Option<String>,
    #[serde(default)]
    pub library_dir: Option<String>,
    pub echo_source_id: String,
    pub model_key: String,
    #[serde(default)]
    pub dim: Option<usize>,
    #[serde(default)]
    pub source_generation: Option<i64>,
    #[serde(default)]
    pub revision: Option<i64>,
    #[serde(default)]
    pub rebuild_revision: Option<i64>,
    #[serde(default)]
    pub gamma: Option<f32>,
    #[serde(default = "default_true")]
    pub wait: bool,
    #[serde(default)]
    pub force_rebuild: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TernaryInvalidateRequest {
    #[serde(default)]
    pub db_path: Option<String>,
    #[serde(default)]
    pub echo_source_id: Option<String>,
    #[serde(default)]
    pub model_key: Option<String>,
    #[serde(default)]
    pub dim: Option<usize>,
    #[serde(default)]
    pub all: bool,
}

/// 编码二进制搜索帧：`[meta_len: u32 LE][meta_json UTF-8][pad to 4B][query_f32: dim * 4B LE]`
#[cfg_attr(not(test), allow(dead_code))]
pub fn encode_search_frame(meta_json: &[u8], query: &[f32]) -> Vec<u8> {
    let meta_len = meta_json.len();
    let padded_meta = (meta_len + 3) & !3;
    let mut out = Vec::with_capacity(4 + padded_meta + query.len() * 4);
    out.extend_from_slice(&(meta_len as u32).to_le_bytes());
    out.extend_from_slice(meta_json);
    out.resize(4 + padded_meta, 0u8);
    for &v in query {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// 解码二进制搜索帧：`[meta_len: u32 LE][meta_json UTF-8][pad to 4B][query_f32: dim * 4B LE]`
pub fn decode_search_frame(bytes: &[u8]) -> Result<(TernarySearchMeta, Vec<f32>), String> {
    if bytes.len() < 8 {
        return Err("binary search frame too short".to_string());
    }
    let meta_len = read_u32_le(bytes, 0, "search frame meta_len")? as usize;
    if meta_len == 0 || meta_len > 1 << 20 {
        return Err(format!("invalid meta_len {}", meta_len));
    }
    let padded_meta = (meta_len
        .checked_add(3)
        .ok_or_else(|| "meta_len overflow".to_string())?)
        & !3;
    let vec_offset = 4usize
        .checked_add(padded_meta)
        .ok_or_else(|| "vec_offset overflow".to_string())?;
    let meta_end = 4usize
        .checked_add(meta_len)
        .ok_or_else(|| "meta_end overflow".to_string())?;
    let meta_slice = bytes
        .get(4..meta_end)
        .ok_or_else(|| "binary search frame truncated in meta".to_string())?;
    let meta: TernarySearchMeta =
        serde_json::from_slice(meta_slice).map_err(|e| format!("parse meta json failed: {}", e))?;
    validate_vector_dim(meta.dim)?;
    let expected_vec_bytes = meta
        .dim
        .checked_mul(4)
        .ok_or_else(|| "meta.dim * 4 overflow".to_string())?;
    let q_bytes = bytes
        .get(vec_offset..)
        .ok_or_else(|| "binary search frame truncated".to_string())?;
    if q_bytes.len() != expected_vec_bytes {
        return Err(format!(
            "query vector bytes mismatch: expected {}, got {}",
            expected_vec_bytes,
            q_bytes.len()
        ));
    }
    let mut query = Vec::with_capacity(meta.dim);
    for j in 0..meta.dim {
        let v = read_f32_le(q_bytes, j * 4, "query vector element")?;
        if !v.is_finite() {
            return Err("query vector contains non-finite value".to_string());
        }
        query.push(v);
    }
    Ok((meta, query))
}

// ============================================================================
// TernaryIndexManager：多分片状态机、后台热加载、DeltaTail 同步与孤儿 GC
// ============================================================================

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShardStatusItem {
    pub shard_hash: String,
    pub echo_source_id: String,
    pub model_key: String,
    pub dim: usize,
    pub rows: usize,
    pub delta_rows: usize,
    pub generation: i64,
    pub revision: i64,
    pub rebuild_revision: i64,
    pub max_word_ord: i64,
    pub gen_id: u64,
    pub ternary_core_mb: f64,
    pub resident_mb: f64,
    pub compacting: bool,
    pub cache_dir: String,
}

#[derive(Debug)]
pub enum SearchOutcome {
    Ready(TernaryQueryOutput),
    Warming { reason: String },
}

pub struct TernaryIndexManager {
    fallback_cache_root: PathBuf,
    shards: RwLock<HashMap<ShardKey, Arc<ShardEntry>>>,
    warming: SyncMutex<HashSet<ShardKey>>,
    gen_counter: AtomicU64,
    orphan_gc: Arc<SyncMutex<Vec<PathBuf>>>,
}

impl TernaryIndexManager {
    pub fn new(fallback_cache_root: PathBuf) -> Arc<Self> {
        let mgr = Arc::new(Self {
            fallback_cache_root,
            shards: RwLock::new(HashMap::new()),
            warming: SyncMutex::new(HashSet::new()),
            gen_counter: AtomicU64::new(1),
            orphan_gc: Arc::new(SyncMutex::new(Vec::new())),
        });
        mgr
    }

    fn next_gen_id(&self) -> u64 {
        self.gen_counter.fetch_add(1, Ordering::Relaxed)
    }

    fn resolve_shard_cache_dir(
        &self,
        library_dir: Option<&str>,
        db_path: &Path,
        key: &ShardKey,
    ) -> Result<PathBuf, String> {
        let root = if let Some(ld) = library_dir.filter(|s| !s.trim().is_empty()) {
            validate_library_dir(ld)?.join("ternary-cache")
        } else if let Some(parent) = db_path.parent().filter(|p| !p.as_os_str().is_empty()) {
            parent.join("ternary-cache")
        } else {
            self.fallback_cache_root.clone()
        };
        Ok(root.join(key.shard_hash_16()))
    }

    /// 尝试重删因 Windows 临时文件占用推迟删除的旧代次文件，返回本次清理成功个数。
    pub fn sweep_orphan_gc(&self) -> usize {
        let mut q = self.orphan_gc.lock();
        let mut kept = Vec::new();
        let mut cleaned = 0usize;
        for p in q.drain(..) {
            if !p.exists() || fs::remove_file(&p).is_ok() {
                cleaned += 1;
            } else {
                kept.push(p);
            }
        }
        *q = kept;
        cleaned
    }

    /// 启动/同步时清理分片目录下非 `CURRENT` 指向的遗留旧代次与超过 60 秒的陈旧 `.tmp` 文件（绝不误删并发写入中的活跃 `.tmp`）。
    fn cleanup_stale_disk_files(&self, cache_dir: &Path, keep_tvec: &str, keep_f32: &str) {
        let Ok(entries) = fs::read_dir(cache_dir) else {
            return;
        };
        let now = SystemTime::now();
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "CURRENT" || name == keep_tvec || name == keep_f32 {
                continue;
            }
            let is_tmp = name.ends_with(".tmp") || name.starts_with("CURRENT.tmp.");
            if is_tmp {
                let stale = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| now.duration_since(t).ok())
                    .map(|age| age.as_secs() >= STALE_TMP_AGE_SECS)
                    .unwrap_or(false);
                if stale {
                    let p = entry.path();
                    if fs::remove_file(&p).is_err() {
                        self.orphan_gc.lock().push(p);
                    }
                }
                continue;
            }
            if name.starts_with("gen_") {
                let p = entry.path();
                if fs::remove_file(&p).is_err() {
                    self.orphan_gc.lock().push(p);
                }
            }
        }
    }

    /// 内部加载或构建指定分片（优先命中磁盘 `CURRENT` `.tvec`，不匹配再从 SQLite 构建）。
    fn load_or_build_generation(
        &self,
        cache_dir: &Path,
        db_path: &Path,
        vec_db_path: Option<&Path>,
        key: &ShardKey,
        expected_wm: Option<Watermark>,
        gamma: f32,
        force_rebuild: bool,
    ) -> Result<(IndexGeneration, &'static str), String> {
        self.sweep_orphan_gc();

        // 1) 尝试磁盘 CURRENT 热加载（read_current_pointer 已强校验纯文件名防路径穿越）
        if !force_rebuild {
            if let Some(cur) = read_current_pointer(cache_dir) {
                let wm_ok = match expected_wm {
                    Some(ewm) => {
                        cur.rebuild_rev == ewm.rebuild_rev
                            && cur.win_rev <= ewm.win_rev
                            && cur.dim == key.dim
                    }
                    None => cur.dim == key.dim,
                };
                if wm_ok
                    && is_safe_single_filename(&cur.tvec_file)
                    && is_safe_single_filename(&cur.f32_file)
                {
                    let tvec_p = cache_dir.join(&cur.tvec_file);
                    let f32_p = cache_dir.join(&cur.f32_file);
                    if tvec_p.exists() && f32_p.exists() {
                        if let Ok(gen) = load_generation_from_files(
                            cur.gen_id.max(self.next_gen_id()),
                            tvec_p,
                            f32_p,
                            Some(key.dim),
                            self.orphan_gc.clone(),
                        ) {
                            return Ok((gen, "tvec-disk"));
                        }
                    }
                }
            }
        }

        // 2) 从 SQLite 流式构建新代次（不抢写 CURRENT，交由 install_generation 锁内原子切换）
        let gen_id = self.next_gen_id();
        let gen = build_generation_from_sqlite(
            gen_id,
            cache_dir,
            db_path,
            vec_db_path,
            &key.echo_source_id,
            &key.model_key,
            key.dim,
            expected_wm,
            gamma,
            self.orphan_gc.clone(),
        )?;
        Ok((gen, "sqlite-build"))
    }

    /// 将新构建的 `IndexGeneration` 安装或热切换到指定分片：
    /// 在持有 `snapshot.write()` 锁内统一原子写 `CURRENT` 并清理过时文件，彻底消除与 Compaction 的竞态！
    fn install_generation(
        &self,
        key: ShardKey,
        cache_dir: PathBuf,
        db_path: PathBuf,
        vec_db_path: Option<PathBuf>,
        gen: IndexGeneration,
    ) -> Arc<ShardEntry> {
        let delta = Arc::new(DeltaTail::empty(
            gen.dim,
            gen.watermark.win_rev,
            gen.last_word_ord,
            gen.last_window_ord,
        ));
        let cur_ptr = current_pointer_for_gen(&gen).ok();
        let new_base = Arc::new(gen);

        let existing = self.shards.read().get(&key).cloned();
        if let Some(entry) = existing {
            {
                let _sync_guard = entry.sync_lock.lock();
                let mut snap_w = entry.snapshot.write();
                if let Some(ref ptr) = cur_ptr {
                    let _ = write_current_pointer(&entry.cache_dir, ptr);
                    self.cleanup_stale_disk_files(&entry.cache_dir, &ptr.tvec_file, &ptr.f32_file);
                }
                snap_w.base.mark_retire_on_drop();
                snap_w.base = new_base;
                snap_w.delta = delta;
            }
            self.sweep_orphan_gc();
            return entry;
        }

        let entry = Arc::new(ShardEntry {
            key: key.clone(),
            cache_dir: cache_dir.clone(),
            db_path,
            vec_db_path,
            snapshot: RwLock::new(ShardSnapshot {
                base: new_base,
                delta,
            }),
            sync_lock: SyncMutex::new(()),
            compacting: AtomicBool::new(false),
        });
        let mut map = self.shards.write();
        if let Some(ref ptr) = cur_ptr {
            let _ = write_current_pointer(&cache_dir, ptr);
            self.cleanup_stale_disk_files(&cache_dir, &ptr.tvec_file, &ptr.f32_file);
        }
        if let Some(prev) = map.insert(key, entry.clone()) {
            prev.snapshot.read().base.mark_retire_on_drop();
        }
        drop(map);
        self.sweep_orphan_gc();
        entry
    }

    /// 尝试跨进程增量拉取新增句窗进入 `DeltaTail`（单连接 `BEGIN DEFERRED` 读事务快照隔离）。
    /// 仅当 `base.row_count + delta.len() + fetched.len() == db_total_count` 时接受；否则返回 `Ok(false)` 触发重建。
    fn try_incremental_delta_sync(
        self: &Arc<Self>,
        entry: &Arc<ShardEntry>,
        target_win_rev: i64,
    ) -> Result<bool, String> {
        let _sync_guard = entry.sync_lock.lock();
        let snap = entry.snapshot.read().clone();
        if snap.delta.win_rev >= target_win_rev {
            return Ok(true);
        }

        let target_db = entry
            .vec_db_path
            .as_deref()
            .unwrap_or(entry.db_path.as_path());
        let conn = open_sqlite_readonly(target_db)?;
        conn.execute_batch("BEGIN DEFERRED")
            .map_err(|e| format!("delta begin deferred tx failed: {}", e))?;

        let tx_res: Result<_, String> = (|| {
            let db_rebuild_rev: i64 = match conn.query_row(
                "SELECT rebuild_revision FROM echo_window_state WHERE echo_source_id=?1 AND model_key=?2",
                params![&entry.key.echo_source_id, &entry.key.model_key],
                |r| r.get(0),
            ) {
                Ok(v) => v,
                Err(_) => return Ok(None),
            };
            if db_rebuild_rev != snap.base.watermark.rebuild_rev {
                return Ok(None);
            }

            let db_total: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM echo_word_windows WHERE echo_source_id=?1 AND model_key=?2",
                    params![&entry.key.echo_source_id, &entry.key.model_key],
                    |r| r.get(0),
                )
                .map_err(|e| format!("delta count query failed: {}", e))?;

            let last_word = snap.delta.last_word_ord;
            let last_win = snap.delta.last_window_ord;
            let dim = entry.key.dim;
            let stride = dim
                .checked_mul(4)
                .ok_or_else(|| "delta dim*4 overflow".to_string())?;

            let mut stmt = conn
                .prepare(
                    "SELECT word_ord, window_ord, char_start, char_end, vector_dimension, vector_blob \
                     FROM echo_word_windows \
                     WHERE echo_source_id=?1 AND model_key=?2 \
                       AND (word_ord > ?3 OR (word_ord = ?3 AND window_ord > ?4)) \
                     ORDER BY word_ord, window_ord",
                )
                .map_err(|e| format!("prepare delta fetch failed: {}", e))?;

            let mut fetched_vecs: Vec<f32> = Vec::new();
            let mut fetched_norms: Vec<f32> = Vec::new();
            let mut fetched_word_ords: Vec<i32> = Vec::new();
            let mut fetched_window_ords: Vec<i32> = Vec::new();
            let mut fetched_char_starts: Vec<i32> = Vec::new();
            let mut fetched_char_ends: Vec<i32> = Vec::new();

            let mut rows = stmt
                .query(params![
                    &entry.key.echo_source_id,
                    &entry.key.model_key,
                    last_word,
                    last_win
                ])
                .map_err(|e| format!("query delta rows failed: {}", e))?;

            while let Some(row) = rows
                .next()
                .map_err(|e| format!("step delta row failed: {}", e))?
            {
                let w_ord: i32 = row.get(0).map_err(|e| e.to_string())?;
                let win_ord: i32 = row.get(1).map_err(|e| e.to_string())?;
                let c_start: i32 = row.get(2).map_err(|e| e.to_string())?;
                let c_end: i32 = row.get(3).map_err(|e| e.to_string())?;
                let v_dim: i64 = row.get(4).map_err(|e| e.to_string())?;
                let blob: Vec<u8> = row.get(5).map_err(|e| e.to_string())?;
                if v_dim as usize != dim || blob.len() != stride {
                    return Ok(None);
                }
                let mut norm_sq = 0.0f64;
                for j in 0..dim {
                    let v = f32::from_le_bytes([
                        blob[j * 4],
                        blob[j * 4 + 1],
                        blob[j * 4 + 2],
                        blob[j * 4 + 3],
                    ]);
                    fetched_vecs.push(v);
                    norm_sq += (v as f64) * (v as f64);
                }
                fetched_norms.push(norm_sq.sqrt() as f32);
                fetched_word_ords.push(w_ord);
                fetched_window_ords.push(win_ord);
                fetched_char_starts.push(c_start);
                fetched_char_ends.push(c_end);
            }

            let expected_total =
                (snap.base.row_count + snap.delta.len() + fetched_word_ords.len()) as i64;
            if expected_total != db_total {
                return Ok(None);
            }

            Ok(Some((
                fetched_vecs,
                fetched_norms,
                fetched_word_ords,
                fetched_window_ords,
                fetched_char_starts,
                fetched_char_ends,
            )))
        })();

        if tx_res.is_ok() {
            let _ = conn.execute_batch("COMMIT");
        } else {
            let _ = conn.execute_batch("ROLLBACK");
        }
        let Some((
            fetched_vecs,
            fetched_norms,
            fetched_word_ords,
            fetched_window_ords,
            fetched_char_starts,
            fetched_char_ends,
        )) = tx_res?
        else {
            return Ok(false);
        };

        if fetched_word_ords.len() != fetched_window_ords.len() {
            return Err("delta fetch column length mismatch".to_string());
        }

        let mut new_delta = (*snap.delta).clone();
        new_delta.win_rev = target_win_rev;
        if let (Some(&lw), Some(&lwin)) = (fetched_word_ords.last(), fetched_window_ords.last()) {
            new_delta.last_word_ord = lw;
            new_delta.last_window_ord = lwin;
            new_delta.vectors.extend_from_slice(&fetched_vecs);
            new_delta.norms.extend_from_slice(&fetched_norms);
            new_delta.word_ords.extend_from_slice(&fetched_word_ords);
            new_delta
                .window_ords
                .extend_from_slice(&fetched_window_ords);
            new_delta
                .char_starts
                .extend_from_slice(&fetched_char_starts);
            new_delta.char_ends.extend_from_slice(&fetched_char_ends);
        }

        let need_compact = new_delta.len() >= DELTA_COMPACT_THRESHOLD;
        {
            let mut snap_w = entry.snapshot.write();
            snap_w.delta = Arc::new(new_delta);
        }

        if need_compact {
            self.spawn_background_compaction(entry.clone());
        }

        Ok(true)
    }

    /// 触发后台异步免 SQL Compaction（不阻塞搜索）。
    fn spawn_background_compaction(self: &Arc<Self>, entry: Arc<ShardEntry>) {
        if entry
            .compacting
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let mgr = self.clone();
        std::thread::spawn(move || {
            let _ = mgr.run_compaction_sync(&entry);
            entry.compacting.store(false, Ordering::Release);
        });
    }

    /// 执行一次免 SQL Compaction（支持传入明确快照供竞态对抗测试验证）：
    /// 仅当持有 `snapshot.write()` 且确认 `Arc::ptr_eq(&snap_w.base, &snap.base)` 成立时，
    /// 才原子更新 `CURRENT` 并清理旧文件；落后的 compaction 绝不覆盖 `CURRENT`！
    fn run_compaction_on_snapshot(
        &self,
        entry: &Arc<ShardEntry>,
        snap: ShardSnapshot,
    ) -> Result<bool, String> {
        if snap.delta.is_empty() {
            return Ok(false);
        }
        let merged_delta_len = snap.delta.len();
        let gen_id = self.next_gen_id();
        let new_gen = compact_generation_without_sql(
            gen_id,
            &entry.cache_dir,
            &snap.base,
            &snap.delta,
            self.orphan_gc.clone(),
        )?;
        let cur_ptr = current_pointer_for_gen(&new_gen)?;
        let new_base = Arc::new(new_gen);

        let committed = {
            let _sync_guard = entry.sync_lock.lock();
            let mut snap_w = entry.snapshot.write();
            if Arc::ptr_eq(&snap_w.base, &snap.base) {
                write_current_pointer(&entry.cache_dir, &cur_ptr)?;
                let cur_delta = &snap_w.delta;
                let remaining = if cur_delta.len() > merged_delta_len {
                    let dim = cur_delta.dim;
                    DeltaTail {
                        dim,
                        win_rev: cur_delta.win_rev,
                        last_word_ord: cur_delta.last_word_ord,
                        last_window_ord: cur_delta.last_window_ord,
                        vectors: cur_delta.vectors[merged_delta_len * dim..].to_vec(),
                        norms: cur_delta.norms[merged_delta_len..].to_vec(),
                        word_ords: cur_delta.word_ords[merged_delta_len..].to_vec(),
                        window_ords: cur_delta.window_ords[merged_delta_len..].to_vec(),
                        char_starts: cur_delta.char_starts[merged_delta_len..].to_vec(),
                        char_ends: cur_delta.char_ends[merged_delta_len..].to_vec(),
                    }
                } else {
                    DeltaTail::empty(
                        new_base.dim,
                        new_base.watermark.win_rev,
                        new_base.last_word_ord,
                        new_base.last_window_ord,
                    )
                };
                snap_w.base.mark_retire_on_drop();
                snap_w.base = new_base;
                snap_w.delta = Arc::new(remaining);
                self.cleanup_stale_disk_files(
                    &entry.cache_dir,
                    &cur_ptr.tvec_file,
                    &cur_ptr.f32_file,
                );
                true
            } else {
                // 落后的 Compaction：绝不覆盖 CURRENT、绝不误删最新代次，仅退休清理自身产物
                new_base.mark_retire_on_drop();
                false
            }
        };
        self.sweep_orphan_gc();
        Ok(committed)
    }

    /// 执行一次免 SQL Compaction（可被后台线程或单测直接调用）。
    fn run_compaction_sync(&self, entry: &Arc<ShardEntry>) -> Result<bool, String> {
        let snap = entry.snapshot.read().clone();
        self.run_compaction_on_snapshot(entry, snap)
    }

    /// 触发后台加载/重建（去重保护，绝不阻塞 `/search` 请求）。
    fn spawn_background_warm(
        self: &Arc<Self>,
        key: ShardKey,
        cache_dir: PathBuf,
        db_path: PathBuf,
        vec_db_path: Option<PathBuf>,
        expected_wm: Option<Watermark>,
        gamma: f32,
        force_rebuild: bool,
    ) {
        {
            let mut w = self.warming.lock();
            if !w.insert(key.clone()) {
                return;
            }
        }
        let mgr = self.clone();
        std::thread::spawn(move || {
            let res = mgr.load_or_build_generation(
                &cache_dir,
                &db_path,
                vec_db_path.as_deref(),
                &key,
                expected_wm,
                gamma,
                force_rebuild,
            );
            if let Ok((gen, _src)) = res {
                let entry =
                    mgr.install_generation(key.clone(), cache_dir, db_path, vec_db_path, gen);
                if let Some(ewm) = expected_wm {
                    if ewm.win_rev > entry.snapshot.read().delta.win_rev {
                        let _ = mgr.try_incremental_delta_sync(&entry, ewm.win_rev);
                    }
                }
            }
            mgr.warming.lock().remove(&key);
        });
    }

    /// 核心检索入口：水位命中 0 SQL 直扫；仅 `revision` 前进尝试 DeltaTail 增量；未就绪 `< 1ms` 立即返回 `Warming`。
    pub fn search(
        self: &Arc<Self>,
        meta: &TernarySearchMeta,
        query: &[f32],
    ) -> Result<SearchOutcome, String> {
        validate_vector_dim(meta.dim)?;
        let db_path = validate_sqlite_file_path(&meta.db_path)?;
        let vec_db_path = match meta.vec_db_path.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(vp) => Some(validate_sqlite_file_path(vp)?),
            None => None,
        };
        let key = ShardKey {
            db_path_sha256: canonical_db_path_sha256(&db_path),
            echo_source_id: meta.echo_source_id.clone(),
            model_key: meta.model_key.clone(),
            dim: meta.dim,
        };
        let gamma = meta.gamma.unwrap_or(DEFAULT_GAMMA);
        let cache_dir =
            self.resolve_shard_cache_dir(meta.library_dir.as_deref(), &db_path, &key)?;

        let entry_opt = self.shards.read().get(&key).cloned();
        let Some(entry) = entry_opt else {
            let ewm = Watermark {
                source_gen: meta.source_generation,
                win_rev: meta.revision,
                rebuild_rev: meta.rebuild_revision,
                max_word_ord: -1,
            };
            self.spawn_background_warm(
                key,
                cache_dir,
                db_path,
                vec_db_path,
                Some(ewm),
                gamma,
                false,
            );
            return Ok(SearchOutcome::Warming {
                reason: "shard_not_loaded".to_string(),
            });
        };

        let snap = entry.snapshot.read().clone();
        let base_wm = snap.base.watermark;
        let cur_rev = snap.delta.win_rev;

        // 情况 A：rebuild_rev 与 window revision 一致 → 0 SQL 无锁直扫（不因 source_gen 前进丢弃分片）
        if base_wm.rebuild_rev == meta.rebuild_revision && cur_rev == meta.revision {
            let out = execute_search_on_snapshot(&snap.base, &snap.delta, query, meta.limit, None)?;
            return Ok(SearchOutcome::Ready(out));
        }

        // 情况 B：rebuild_rev 未变、仅 revision 前进（即使 source_gen 已随新消息增长）→ 增量同步到 DeltaTail
        if base_wm.rebuild_rev == meta.rebuild_revision && meta.revision > cur_rev {
            match self.try_incremental_delta_sync(&entry, meta.revision) {
                Ok(true) => {
                    let fresh_snap = entry.snapshot.read().clone();
                    let out = execute_search_on_snapshot(
                        &fresh_snap.base,
                        &fresh_snap.delta,
                        query,
                        meta.limit,
                        None,
                    )?;
                    return Ok(SearchOutcome::Ready(out));
                }
                Ok(false) | Err(_) => {
                    let ewm = Watermark {
                        source_gen: meta.source_generation,
                        win_rev: meta.revision,
                        rebuild_rev: meta.rebuild_revision,
                        max_word_ord: -1,
                    };
                    self.spawn_background_warm(
                        key,
                        cache_dir,
                        db_path,
                        vec_db_path,
                        Some(ewm),
                        gamma,
                        true,
                    );
                    return Ok(SearchOutcome::Warming {
                        reason: "delta_mismatch_rebuilding".to_string(),
                    });
                }
            }
        }

        // 情况 C：rebuild_rev 漂移或 revision 回退 → 立即返回 warming 并后台重建
        let ewm = Watermark {
            source_gen: meta.source_generation,
            win_rev: meta.revision,
            rebuild_rev: meta.rebuild_revision,
            max_word_ord: -1,
        };
        self.spawn_background_warm(key, cache_dir, db_path, vec_db_path, Some(ewm), gamma, true);
        Ok(SearchOutcome::Warming {
            reason: "watermark_changed_rebuilding".to_string(),
        })
    }

    /// 显式同步/预热接口（`/kernel/echo/ternary/sync`）。
    pub fn sync_shard(
        self: &Arc<Self>,
        req: &TernarySyncRequest,
    ) -> Result<serde_json::Value, String> {
        let t0 = Instant::now();
        let db_path = validate_sqlite_file_path(&req.db_path)?;
        let vec_db_path = match req.vec_db_path.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(vp) => Some(validate_sqlite_file_path(vp)?),
            None => None,
        };
        let (db_wm, db_dim) = read_sqlite_watermark(
            &db_path,
            vec_db_path.as_deref(),
            &req.echo_source_id,
            &req.model_key,
        )?;
        let dim = req.dim.filter(|&d| d > 0).unwrap_or(db_dim);
        validate_vector_dim(dim)?;

        let wm = Watermark {
            source_gen: req.source_generation.unwrap_or(db_wm.source_gen),
            win_rev: req.revision.unwrap_or(db_wm.win_rev),
            rebuild_rev: req.rebuild_revision.unwrap_or(db_wm.rebuild_rev),
            max_word_ord: db_wm.max_word_ord,
        };
        let key = ShardKey {
            db_path_sha256: canonical_db_path_sha256(&db_path),
            echo_source_id: req.echo_source_id.clone(),
            model_key: req.model_key.clone(),
            dim,
        };
        let cache_dir = self.resolve_shard_cache_dir(req.library_dir.as_deref(), &db_path, &key)?;
        let gamma = req.gamma.unwrap_or(DEFAULT_GAMMA);

        if !req.wait {
            self.spawn_background_warm(
                key.clone(),
                cache_dir,
                db_path,
                vec_db_path,
                Some(wm),
                gamma,
                req.force_rebuild,
            );
            return Ok(serde_json::json!({
                "ok": true,
                "ready": false,
                "warming": true,
                "shardHash": key.shard_hash_16(),
                "dim": dim,
            }));
        }

        // 若内存已有且非强重建且 rebuild_rev 一致，直接命中或增量同步（允许 source_gen 正常递增）
        if !req.force_rebuild {
            if let Some(existing) = self.shards.read().get(&key).cloned() {
                let snap = existing.snapshot.read().clone();
                if snap.base.watermark.rebuild_rev == wm.rebuild_rev {
                    if snap.delta.win_rev == wm.win_rev {
                        return Ok(serde_json::json!({
                            "ok": true,
                            "ready": true,
                            "source": "memory-hit",
                            "shardHash": key.shard_hash_16(),
                            "dim": dim,
                            "rows": snap.base.row_count + snap.delta.len(),
                            "deltaRows": snap.delta.len(),
                            "generation": snap.base.watermark.source_gen,
                            "revision": snap.delta.win_rev,
                            "rebuildRevision": snap.base.watermark.rebuild_rev,
                            "loadMs": t0.elapsed().as_secs_f64() * 1000.0,
                            "ternaryCoreMB": (snap.base.ternary_core_bytes() as f64) / 1048576.0,
                            "residentMB": (snap.base.resident_bytes_estimate() as f64) / 1048576.0,
                        }));
                    } else if wm.win_rev > snap.delta.win_rev {
                        if let Ok(true) = self.try_incremental_delta_sync(&existing, wm.win_rev) {
                            let fresh = existing.snapshot.read().clone();
                            return Ok(serde_json::json!({
                                "ok": true,
                                "ready": true,
                                "source": "delta-sync",
                                "shardHash": key.shard_hash_16(),
                                "dim": dim,
                                "rows": fresh.base.row_count + fresh.delta.len(),
                                "deltaRows": fresh.delta.len(),
                                "generation": fresh.base.watermark.source_gen,
                                "revision": fresh.delta.win_rev,
                                "rebuildRevision": fresh.base.watermark.rebuild_rev,
                                "loadMs": t0.elapsed().as_secs_f64() * 1000.0,
                                "ternaryCoreMB": (fresh.base.ternary_core_bytes() as f64) / 1048576.0,
                                "residentMB": (fresh.base.resident_bytes_estimate() as f64) / 1048576.0,
                            }));
                        }
                    }
                }
            }
        }

        let (gen, src) = self.load_or_build_generation(
            &cache_dir,
            &db_path,
            vec_db_path.as_deref(),
            &key,
            Some(wm),
            gamma,
            req.force_rebuild,
        )?;
        let entry = self.install_generation(key.clone(), cache_dir, db_path, vec_db_path, gen);

        // 若从旧一点的 .tvec 加载且 revision 有少量新增，顺带增量补齐
        let cur_rev = entry.snapshot.read().delta.win_rev;
        if wm.win_rev > cur_rev {
            if !matches!(
                self.try_incremental_delta_sync(&entry, wm.win_rev),
                Ok(true)
            ) {
                let (rebuilt, _) = self.load_or_build_generation(
                    &entry.cache_dir,
                    &entry.db_path,
                    entry.vec_db_path.as_deref(),
                    &key,
                    Some(wm),
                    gamma,
                    true,
                )?;
                let _ = self.install_generation(
                    key.clone(),
                    entry.cache_dir.clone(),
                    entry.db_path.clone(),
                    entry.vec_db_path.clone(),
                    rebuilt,
                );
            }
        }

        let final_snap = self
            .shards
            .read()
            .get(&key)
            .map(|e| e.snapshot.read().clone())
            .ok_or_else(|| "shard disappeared after sync".to_string())?;

        Ok(serde_json::json!({
            "ok": true,
            "ready": true,
            "source": src,
            "shardHash": key.shard_hash_16(),
            "dim": dim,
            "rows": final_snap.base.row_count + final_snap.delta.len(),
            "deltaRows": final_snap.delta.len(),
            "generation": final_snap.base.watermark.source_gen,
            "revision": final_snap.delta.win_rev,
            "rebuildRevision": final_snap.base.watermark.rebuild_rev,
            "loadMs": t0.elapsed().as_secs_f64() * 1000.0,
            "ternaryCoreMB": (final_snap.base.ternary_core_bytes() as f64) / 1048576.0,
            "residentMB": (final_snap.base.resident_bytes_estimate() as f64) / 1048576.0,
        }))
    }

    pub fn invalidate(&self, req: &TernaryInvalidateRequest) -> usize {
        let target_db_hash = req
            .db_path
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|s| canonical_db_path_sha256(Path::new(s)));

        let mut map = self.shards.write();
        let keys_to_remove: Vec<ShardKey> = map
            .keys()
            .filter(|k| {
                if req.all {
                    return true;
                }
                if let Some(ref dh) = target_db_hash {
                    if &k.db_path_sha256 != dh {
                        return false;
                    }
                }
                if let Some(ref src) = req.echo_source_id {
                    if &k.echo_source_id != src {
                        return false;
                    }
                }
                if let Some(ref mk) = req.model_key {
                    if &k.model_key != mk {
                        return false;
                    }
                }
                if let Some(d) = req.dim {
                    if k.dim != d {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();

        let mut removed = 0usize;
        for k in keys_to_remove {
            if let Some(entry) = map.remove(&k) {
                entry.snapshot.read().base.mark_retire_on_drop();
                let cur_file = entry.cache_dir.join("CURRENT");
                if cur_file.exists() {
                    let _ = fs::remove_file(&cur_file);
                }
                removed += 1;
            }
        }
        drop(map);
        self.sweep_orphan_gc();
        removed
    }

    pub fn status(&self) -> serde_json::Value {
        self.sweep_orphan_gc();
        let shards_map = self.shards.read();
        let mut items = Vec::with_capacity(shards_map.len());
        for entry in shards_map.values() {
            let snap = entry.snapshot.read();
            items.push(ShardStatusItem {
                shard_hash: entry.key.shard_hash_16(),
                echo_source_id: entry.key.echo_source_id.clone(),
                model_key: entry.key.model_key.clone(),
                dim: entry.key.dim,
                rows: snap.base.row_count + snap.delta.len(),
                delta_rows: snap.delta.len(),
                generation: snap.base.watermark.source_gen,
                revision: snap.delta.win_rev,
                rebuild_revision: snap.base.watermark.rebuild_rev,
                max_word_ord: snap.base.watermark.max_word_ord,
                gen_id: snap.base.gen_id,
                ternary_core_mb: (snap.base.ternary_core_bytes() as f64) / 1048576.0,
                resident_mb: (snap.base.resident_bytes_estimate() as f64) / 1048576.0,
                compacting: entry.compacting.load(Ordering::Acquire),
                cache_dir: entry.cache_dir.to_string_lossy().to_string(),
            });
        }
        let orphan_pending = self.orphan_gc.lock().len();
        let warming_count = self.warming.lock().len();
        serde_json::json!({
            "ok": true,
            "simdTier": detect_simd_tier().as_str(),
            "gamma": DEFAULT_GAMMA,
            "exactScanThreshold": EXACT_SCAN_THRESHOLD,
            "oversampleRatio": OVERSAMPLE_RATIO,
            "oversampleMin": OVERSAMPLE_MIN,
            "oversampleMax": OVERSAMPLE_MAX,
            "deltaCompactThreshold": DELTA_COMPACT_THRESHOLD,
            "warmingCount": warming_count,
            "orphanGcPending": orphan_pending,
            "shards": items,
        })
    }
}

// ============================================================================
// 单元测试套件（数学正确性 / 5-trit & F3 CRC / 3 档 SIMD 等价 / Windows 并发热切 / Compaction）
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    fn make_temp_dir(prefix: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "as-ternary-{}-{}-{}",
            prefix,
            std::process::id(),
            unique_nonce()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn lcg_f32(seed: &mut u64) -> f32 {
        *seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let bits = ((*seed >> 40) as f32) / ((1u32 << 24) as f32);
        bits * 2.0 - 1.0
    }

    fn normalized_vec(dim: usize, seed: &mut u64, bias: &[f32]) -> Vec<f32> {
        let mut v = vec![0.0f32; dim];
        let mut n2 = 0.0f64;
        for j in 0..dim {
            let x = lcg_f32(seed) * 0.25 + bias[j];
            v[j] = x;
            n2 += (x as f64) * (x as f64);
        }
        let inv = (1.0 / n2.sqrt()) as f32;
        for x in &mut v {
            *x *= inv;
        }
        v
    }

    fn create_test_window_db(
        db_path: &Path,
        echo_source_id: &str,
        model_key: &str,
        dim: usize,
        rows: &[(i32, i32, i32, i32, Vec<f32>)],
        source_gen: i64,
        win_rev: i64,
        rebuild_rev: i64,
    ) {
        let conn = Connection::open(db_path).expect("open test db");
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS echo_index_sources (
                echo_source_id TEXT PRIMARY KEY,
                generation INTEGER NOT NULL,
                state TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS echo_vector_models (
                model_key TEXT PRIMARY KEY,
                dimension INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS echo_window_state (
                echo_source_id TEXT NOT NULL,
                model_key TEXT NOT NULL,
                revision INTEGER NOT NULL,
                rebuild_revision INTEGER NOT NULL,
                rebuilding INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY(echo_source_id, model_key)
            );
            CREATE TABLE IF NOT EXISTS echo_word_windows (
                echo_source_id TEXT NOT NULL,
                word_ord INTEGER NOT NULL,
                window_ord INTEGER NOT NULL,
                model_key TEXT NOT NULL,
                char_start INTEGER NOT NULL,
                char_end INTEGER NOT NULL,
                vector_dimension INTEGER NOT NULL,
                vector_blob BLOB NOT NULL,
                PRIMARY KEY(echo_source_id, word_ord, window_ord, model_key)
            );",
        )
        .expect("create schema");

        conn.execute(
            "INSERT OR REPLACE INTO echo_index_sources VALUES (?1, ?2, 'committed')",
            params![echo_source_id, source_gen],
        )
        .expect("insert source");
        conn.execute(
            "INSERT OR REPLACE INTO echo_vector_models VALUES (?1, ?2)",
            params![model_key, dim as i64],
        )
        .expect("insert model");
        conn.execute(
            "INSERT OR REPLACE INTO echo_window_state VALUES (?1, ?2, ?3, ?4, 0)",
            params![echo_source_id, model_key, win_rev, rebuild_rev],
        )
        .expect("insert state");

        let mut ins = conn
            .prepare(
                "INSERT OR REPLACE INTO echo_word_windows \
                 (echo_source_id, word_ord, window_ord, model_key, char_start, char_end, vector_dimension, vector_blob) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .expect("prep ins");
        for (wo, wino, cs, ce, vec) in rows {
            let mut blob = Vec::with_capacity(dim * 4);
            for &x in vec {
                blob.extend_from_slice(&x.to_le_bytes());
            }
            ins.execute(params![
                echo_source_id,
                wo,
                wino,
                model_key,
                cs,
                ce,
                dim as i64,
                blob
            ])
            .expect("ins row");
        }
    }

    #[test]
    fn test_sha256_nist_abc() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn test_5trit_roundtrip_and_invalid_byte_rejection() {
        for dim in [512usize, 1024usize] {
            let words = dim / 64;
            let mut seed = 0x1234_5678_9abc_def0u64 ^ (dim as u64);
            let mut pos = vec![0u64; words];
            let mut neg = vec![0u64; words];
            for j in 0..dim {
                let r = lcg_f32(&mut seed);
                let w = j >> 6;
                let b = j & 63;
                if r > 0.33 {
                    pos[w] |= 1u64 << b;
                } else if r < -0.33 {
                    neg[w] |= 1u64 << b;
                }
            }
            let mut packed = vec![0u8; packed_row_bytes(dim)];
            encode_row_5trit(&pos, &neg, dim, &mut packed);
            assert!(packed.iter().all(|&b| b < 243));

            let mut dec_pos = vec![0u64; words];
            let mut dec_neg = vec![0u64; words];
            decode_row_5trit(&packed, dim, &mut dec_pos, &mut dec_neg).expect("decode ok");
            assert_eq!(pos, dec_pos);
            assert_eq!(neg, dec_neg);

            // 非法字节 >= 243 必须立刻拒收
            for bad in [243u8, 244u8, 255u8] {
                let mut corrupted = packed.clone();
                corrupted[7] = bad;
                assert!(
                    decode_row_5trit(&corrupted, dim, &mut dec_pos, &mut dec_neg).is_err(),
                    "byte {} must be rejected",
                    bad
                );
            }
        }
    }

    #[test]
    fn test_gf3_crc16_table_matches_ref_and_detects_tampering() {
        let mut data: Vec<u8> = (0..4096).map(|i| ((i * 37 + 13) & 0xFF) as u8).collect();
        let ref_crc = gf3_crc16_ref(&data);
        let fast_crc = gf3_crc16(&data);
        assert_eq!(
            ref_crc, fast_crc,
            "L1 table CRC must match polynomial reference bit-for-bit"
        );

        // 任意单字节/单 bit 篡改 100% 检出
        for pos in [0usize, 1, 17, 511, 2048, 4095] {
            for bit in 0..8 {
                let orig = data[pos];
                data[pos] = orig ^ (1u8 << bit);
                let tampered = gf3_crc16(&data);
                assert_ne!(
                    tampered, fast_crc,
                    "F3 CRC failed to detect flip at pos={} bit={}",
                    pos, bit
                );
                data[pos] = orig;
            }
        }

        // 验证 > 256KB 大数据走多线程 + 4-way ILP 并行路径与参考实现 100% 逐位等价
        let big: Vec<u8> = (0..320_000).map(|i| ((i * 73 + 19) & 0xFF) as u8).collect();
        assert_eq!(
            gf3_crc16(&big),
            gf3_crc16_ref(&big),
            "parallel + 4-way ILP F3 CRC must match single-trit reference bit-for-bit on >256KB payload"
        );
    }

    #[test]
    fn test_simd_tiers_equivalence_512d_and_1024d() {
        for dim in [512usize, 1024usize] {
            let words = dim / 64;
            let signs = make_fwht_signs(dim, FWHT_SIGN_SEED);
            let mut seed = 0xfeed_beef_0001u64 + dim as u64;
            let bias = vec![0.05f32; dim];

            let mut q = normalized_vec(dim, &mut seed, &bias);
            fwht_in_place(&mut q, &signs);
            let q2 = quantize_2level_query(&q, DEFAULT_GAMMA);

            let detected = detect_simd_tier();
            let mut tiers = vec![SimdTier::Scalar];
            if detected == SimdTier::Popcnt || detected == SimdTier::Avx2PopcntFma {
                tiers.push(SimdTier::Popcnt);
            }
            if detected == SimdTier::Avx2PopcntFma {
                tiers.push(SimdTier::Avx2PopcntFma);
            }

            let mut dp = vec![0u64; words];
            let mut dn = vec![0u64; words];
            for _row in 0..128 {
                let mut v = normalized_vec(dim, &mut seed, &bias);
                fwht_in_place(&mut v, &signs);
                let _ = quantize_1trit_row(&v, DEFAULT_GAMMA, &mut dp, &mut dn);

                let ref_score = score_2level_row_with_tier(SimdTier::Scalar, words, &dp, &dn, &q2);
                for &tier in &tiers {
                    let s = score_2level_row_with_tier(tier, words, &dp, &dn, &q2);
                    assert_eq!(
                        s, ref_score,
                        "tier {:?} diverged from scalar at dim={}",
                        tier, dim
                    );
                }

                // 验证 Stage 1 点积 AVX2+FMA 与标量误差 < 1e-5
                let d_scalar = dot_f32(SimdTier::Scalar, &v, &q);
                let d_det = dot_f32(detected, &v, &q);
                assert!(
                    (d_scalar - d_det).abs() < 1e-5,
                    "dot_f32 mismatch: scalar={}, detected={}",
                    d_scalar,
                    d_det
                );
            }
        }
    }

    #[test]
    fn test_tvec_tamper_rejected_on_cold_load() {
        let dir = make_temp_dir("crc-tamper");
        let db_path = dir.join("meta.sqlite");
        let dim = 512usize;
        let mut seed = 42u64;
        let bias = vec![0.1f32; dim];
        let rows: Vec<_> = (0..64)
            .map(|i| (i, 0, 0, 50, normalized_vec(dim, &mut seed, &bias)))
            .collect();
        create_test_window_db(&db_path, "src1", "m1", dim, &rows, 1, 1, 0);

        let mgr = TernaryIndexManager::new(dir.join("fallback"));
        let sync_res = mgr
            .sync_shard(&TernarySyncRequest {
                db_path: db_path.to_string_lossy().to_string(),
                vec_db_path: None,
                library_dir: Some(dir.to_string_lossy().to_string()),
                echo_source_id: "src1".into(),
                model_key: "m1".into(),
                dim: Some(dim),
                source_generation: Some(1),
                revision: Some(1),
                rebuild_revision: Some(0),
                gamma: None,
                wait: true,
                force_rebuild: false,
            })
            .expect("sync ok");
        assert_eq!(sync_res["ready"], true);

        let key = ShardKey {
            db_path_sha256: canonical_db_path_sha256(&db_path),
            echo_source_id: "src1".into(),
            model_key: "m1".into(),
            dim,
        };
        let shard_dir = dir.join("ternary-cache").join(key.shard_hash_16());
        let cur = read_current_pointer(&shard_dir).expect("CURRENT exists");
        let tvec_path = shard_dir.join(&cur.tvec_file);
        let f32_path = shard_dir.join(&cur.f32_file);

        // 先验证完好文件加载通过
        let loaded = load_generation_from_files(
            1,
            tvec_path.clone(),
            f32_path.clone(),
            Some(dim),
            Arc::new(SyncMutex::new(Vec::new())),
        );
        assert!(loaded.is_ok());

        // 篡改 .tvec 中间 1 字节，冷加载必须被 F_3[x] CRC 拦截
        let mut raw = fs::read(&tvec_path).unwrap();
        let mid = raw.len() / 2;
        raw[mid] ^= 0x01;
        let bad_tvec = shard_dir.join("tampered.tvec");
        fs::write(&bad_tvec, &raw).unwrap();
        let err = load_generation_from_files(
            2,
            bad_tvec,
            f32_path,
            Some(dim),
            Arc::new(SyncMutex::new(Vec::new())),
        );
        assert!(err.is_err(), "tampered .tvec must fail F3 CRC check");

        drop(mgr);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_windows_concurrent_reads_hot_swap_and_mmap_drop_deletes_old_files() {
        let dir = make_temp_dir("win-hotswap");
        let db_path = dir.join("meta.sqlite");
        let dim = 512usize;
        let mut seed = 1001u64;
        let bias = vec![0.08f32; dim];
        let rows_v1: Vec<_> = (0..1200)
            .map(|i| (i, 0, 0, 80, normalized_vec(dim, &mut seed, &bias)))
            .collect();
        create_test_window_db(&db_path, "src_hot", "model_hot", dim, &rows_v1, 1, 1, 0);

        let mgr = TernaryIndexManager::new(dir.join("fallback"));
        let sync1 = mgr
            .sync_shard(&TernarySyncRequest {
                db_path: db_path.to_string_lossy().to_string(),
                vec_db_path: None,
                library_dir: Some(dir.to_string_lossy().to_string()),
                echo_source_id: "src_hot".into(),
                model_key: "model_hot".into(),
                dim: Some(dim),
                source_generation: Some(1),
                revision: Some(1),
                rebuild_revision: Some(0),
                gamma: None,
                wait: true,
                force_rebuild: false,
            })
            .expect("sync v1");
        assert_eq!(sync1["ready"], true);

        let key = ShardKey {
            db_path_sha256: canonical_db_path_sha256(&db_path),
            echo_source_id: "src_hot".into(),
            model_key: "model_hot".into(),
            dim,
        };
        let entry = mgr.shards.read().get(&key).cloned().unwrap();
        let old_base = entry.snapshot.read().base.clone();
        let old_tvec = old_base.tvec_path.clone();
        let old_f32 = old_base.f32_path.clone();
        assert!(old_tvec.exists() && old_f32.exists());

        // 4 个并发读者持续持有旧代次读取，同时主线程原地热切换至新代次
        let barrier = Arc::new(Barrier::new(5));
        let query = rows_v1[17].4.clone();
        let mut readers = Vec::new();
        for _ in 0..4 {
            let b = barrier.clone();
            let hold = old_base.clone();
            let q = query.clone();
            let empty_delta = Arc::new(DeltaTail::empty(dim, 1, 1199, 0));
            readers.push(std::thread::spawn(move || {
                b.wait();
                for _ in 0..10 {
                    let res = execute_search_on_snapshot(&hold, &empty_delta, &q, 10, None)
                        .expect("concurrent read on old gen must succeed");
                    assert_eq!(res.results[0].word_ord, 17);
                }
            }));
        }
        drop(old_base); // 主线程放弃本地引用，仅剩 entry 和 4 个读者持有

        // 构造新代次并触发热切换（rebuild_rev = 1）
        let rows_v2: Vec<_> = (0..1300)
            .map(|i| (i, 0, 0, 80, normalized_vec(dim, &mut seed, &bias)))
            .collect();
        create_test_window_db(&db_path, "src_hot", "model_hot", dim, &rows_v2, 1, 2, 1);

        barrier.wait();
        let sync2 = mgr
            .sync_shard(&TernarySyncRequest {
                db_path: db_path.to_string_lossy().to_string(),
                vec_db_path: None,
                library_dir: Some(dir.to_string_lossy().to_string()),
                echo_source_id: "src_hot".into(),
                model_key: "model_hot".into(),
                dim: Some(dim),
                source_generation: Some(1),
                revision: Some(2),
                rebuild_revision: Some(1),
                gamma: None,
                wait: true,
                force_rebuild: true,
            })
            .expect("sync v2 hot swap");
        assert_eq!(sync2["rows"], 1300);

        for r in readers {
            r.join().expect("reader thread finished cleanly");
        }
        // 全部旧读者退出后，Drop 已先释 Mmap 再删旧文件；再清一次 orphan_gc 确保 0 残留
        mgr.sweep_orphan_gc();
        assert!(
            !old_f32.exists(),
            "old .f32mmap must be deleted cleanly after mmap Drop"
        );
        assert!(
            !old_tvec.exists(),
            "old .tvec must be deleted cleanly after mmap Drop"
        );
        assert_eq!(mgr.orphan_gc.lock().len(), 0);

        drop(entry);
        drop(mgr);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_delta_tail_incremental_and_sql_free_compaction_exact_parity() {
        let dir = make_temp_dir("delta-compact");
        let db_path = dir.join("meta.sqlite");
        let dim = 512usize;
        let mut seed = 7777u64;
        let bias = vec![0.12f32; dim];

        // 初始 600 行（<= 1024），再增量追加 100 行，测试 DeltaTail + Compaction 与全量精确一致
        let mut all_rows: Vec<(i32, i32, i32, i32, Vec<f32>)> = (0..700)
            .map(|i| (i, 0, 0, 100, normalized_vec(dim, &mut seed, &bias)))
            .collect();
        create_test_window_db(&db_path, "src_d", "mod_d", dim, &all_rows[..600], 1, 10, 0);

        let mgr = TernaryIndexManager::new(dir.join("fallback"));
        mgr.sync_shard(&TernarySyncRequest {
            db_path: db_path.to_string_lossy().to_string(),
            vec_db_path: None,
            library_dir: Some(dir.to_string_lossy().to_string()),
            echo_source_id: "src_d".into(),
            model_key: "mod_d".into(),
            dim: Some(dim),
            source_generation: Some(1),
            revision: Some(10),
            rebuild_revision: Some(0),
            gamma: None,
            wait: true,
            force_rebuild: false,
        })
        .expect("initial sync");

        // 跨进程风格增量写入 100 行，revision 10 -> 11，rebuild_revision 不变
        create_test_window_db(&db_path, "src_d", "mod_d", dim, &all_rows, 1, 11, 0);

        let query = all_rows[685].4.clone();
        let meta = TernarySearchMeta {
            db_path: db_path.to_string_lossy().to_string(),
            vec_db_path: None,
            library_dir: Some(dir.to_string_lossy().to_string()),
            echo_source_id: "src_d".into(),
            model_key: "mod_d".into(),
            dim,
            limit: 10,
            source_generation: 1,
            revision: 11,
            rebuild_revision: 0,
            gamma: None,
        };

        let out_delta = match mgr.search(&meta, &query).expect("search with delta") {
            SearchOutcome::Ready(o) => o,
            SearchOutcome::Warming { reason } => {
                panic!("expected Ready via DeltaTail, got Warming({})", reason)
            }
        };
        assert_eq!(out_delta.delta_scanned, 100);
        assert_eq!(out_delta.scanned, 700);
        assert_eq!(out_delta.results[0].word_ord, 685);
        assert!((out_delta.results[0].score - 1.0).abs() < 1e-5);

        // 显式触发免 SQL Compaction（不访问 SQLite —— 我们甚至先删除 db_path 来证明 0 SQL！）
        let key = ShardKey {
            db_path_sha256: canonical_db_path_sha256(&db_path),
            echo_source_id: "src_d".into(),
            model_key: "mod_d".into(),
            dim,
        };
        let entry = mgr.shards.read().get(&key).cloned().unwrap();
        let _ = fs::remove_file(&db_path);
        let compacted = mgr
            .run_compaction_sync(&entry)
            .expect("SQL-free compaction must succeed");
        assert!(compacted);

        let snap_after = entry.snapshot.read().clone();
        assert_eq!(snap_after.base.row_count, 700);
        assert_eq!(snap_after.delta.len(), 0);

        let out_compacted =
            execute_search_on_snapshot(&snap_after.base, &snap_after.delta, &query, 10, None)
                .expect("search after compaction");
        assert_eq!(out_compacted.results.len(), out_delta.results.len());
        for (a, b) in out_delta.results.iter().zip(out_compacted.results.iter()) {
            assert_eq!(a.word_ord, b.word_ord);
            assert_eq!(a.window_ord, b.window_ord);
            assert!((a.score - b.score).abs() < 1e-6);
        }

        all_rows.clear();
        drop(entry);
        drop(mgr);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_source_gen_advance_uses_delta_tail_and_rebuild_rev_still_rebuilds() {
        let dir = make_temp_dir("src-gen-decouple");
        let db_path = dir.join("meta.sqlite");
        let dim = 512usize;
        let mut seed = 9091u64;
        let bias = vec![0.08f32; dim];

        let all_rows: Vec<(i32, i32, i32, i32, Vec<f32>)> = (0..120)
            .map(|i| (i, 0, 0, 100, normalized_vec(dim, &mut seed, &bias)))
            .collect();
        create_test_window_db(&db_path, "src_g", "mod_g", dim, &all_rows[..100], 321, 10, 2);

        let mgr = TernaryIndexManager::new(dir.join("fallback"));
        mgr.sync_shard(&TernarySyncRequest {
            db_path: db_path.to_string_lossy().to_string(),
            vec_db_path: None,
            library_dir: Some(dir.to_string_lossy().to_string()),
            echo_source_id: "src_g".into(),
            model_key: "mod_g".into(),
            dim: Some(dim),
            source_generation: Some(321),
            revision: Some(10),
            rebuild_revision: Some(2),
            gamma: None,
            wait: true,
            force_rebuild: false,
        })
        .expect("initial sync");

        // Case A: source_generation 推进 321 -> 324，但 rebuild_rev 与 revision 未变 → 0 SQL 直接命中 Ready
        let q = all_rows[42].4.clone();
        let meta_same_rev = TernarySearchMeta {
            db_path: db_path.to_string_lossy().to_string(),
            vec_db_path: None,
            library_dir: Some(dir.to_string_lossy().to_string()),
            echo_source_id: "src_g".into(),
            model_key: "mod_g".into(),
            dim,
            limit: 5,
            source_generation: 324,
            revision: 10,
            rebuild_revision: 2,
            gamma: None,
        };
        match mgr.search(&meta_same_rev, &q).expect("search same rev") {
            SearchOutcome::Ready(o) => {
                assert_eq!(o.scanned, 100);
                assert_eq!(o.results[0].word_ord, 42);
            }
            SearchOutcome::Warming { reason } => {
                panic!("expected Ready on source_gen bump with same rev, got Warming({})", reason)
            }
        }

        // Case B: source_generation 推进 324 -> 327 且 revision 10 -> 11（增量追加 20 行）→ DeltaTail Ready
        create_test_window_db(&db_path, "src_g", "mod_g", dim, &all_rows, 327, 11, 2);
        let q2 = all_rows[115].4.clone();
        let meta_delta = TernarySearchMeta {
            source_generation: 327,
            revision: 11,
            ..meta_same_rev.clone()
        };
        match mgr.search(&meta_delta, &q2).expect("search delta") {
            SearchOutcome::Ready(o) => {
                assert_eq!(o.delta_scanned, 20);
                assert_eq!(o.scanned, 120);
                assert_eq!(o.results[0].word_ord, 115);
            }
            SearchOutcome::Warming { reason } => {
                panic!("expected Ready via DeltaTail on source_gen+rev bump, got Warming({})", reason)
            }
        }

        // Case C: sync_shard 在 source_gen 推进但 rebuild_rev 未变时应走 memory-hit 而非 sqlite-build
        let sync_res = mgr
            .sync_shard(&TernarySyncRequest {
                db_path: db_path.to_string_lossy().to_string(),
                vec_db_path: None,
                library_dir: Some(dir.to_string_lossy().to_string()),
                echo_source_id: "src_g".into(),
                model_key: "mod_g".into(),
                dim: Some(dim),
                source_generation: Some(330),
                revision: Some(11),
                rebuild_revision: Some(2),
                gamma: None,
                wait: true,
                force_rebuild: false,
            })
            .expect("sync with bumped source_gen");
        assert_eq!(sync_res.get("source").and_then(|v| v.as_str()), Some("memory-hit"));

        // Case D: 若 echo_window_state.rebuild_revision 在 DB 中变更但调用方传入旧值 → try_incremental_delta_sync 拒绝
        create_test_window_db(&db_path, "src_g", "mod_g", dim, &all_rows, 330, 12, 3);
        let key = ShardKey {
            db_path_sha256: canonical_db_path_sha256(&db_path),
            echo_source_id: "src_g".into(),
            model_key: "mod_g".into(),
            dim,
        };
        let entry = mgr.shards.read().get(&key).cloned().expect("shard loaded");
        let delta_ok = mgr.try_incremental_delta_sync(&entry, 12).expect("delta guard");
        assert!(!delta_ok, "delta sync must reject when db rebuild_revision diverged");

        // Case E: rebuild_revision 推进 2 -> 3 → 仍严格触发 Warming 重建
        let meta_rebuild = TernarySearchMeta {
            source_generation: 330,
            revision: 12,
            rebuild_revision: 3,
            ..meta_same_rev
        };
        match mgr.search(&meta_rebuild, &q2).expect("search rebuild") {
            SearchOutcome::Warming { reason } => {
                assert_eq!(reason, "watermark_changed_rebuilding");
            }
            SearchOutcome::Ready(_) => panic!("expected Warming when rebuild_revision changes"),
        }

        // 等待后台预热线程收尾，避免临时目录删除竞态
        for _ in 0..50 {
            if mgr.warming.lock().is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }

        drop(entry);
        drop(mgr);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_binary_search_frame_roundtrip() {
        let meta = serde_json::json!({
            "dbPath": "D:/tmp/meta.sqlite",
            "echoSourceId": "src-1",
            "modelKey": "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789",
            "dim": 512,
            "limit": 15,
            "sourceGeneration": 3,
            "revision": 42,
            "rebuildRevision": 1
        });
        let q: Vec<f32> = (0..512).map(|i| (i as f32) * 0.001 - 0.25).collect();
        let frame = encode_search_frame(meta.to_string().as_bytes(), &q);
        let (parsed, decoded_q) = decode_search_frame(&frame).expect("decode frame");
        assert_eq!(parsed.dim, 512);
        assert_eq!(parsed.limit, 15);
        assert_eq!(parsed.source_generation, 3);
        assert_eq!(parsed.revision, 42);
        assert_eq!(parsed.rebuild_revision, 1);
        assert_eq!(decoded_q, q);
    }

    #[test]
    fn test_adversarial_overflow_dim_frame_rejected() {
        // P0-1: dim = 0x4000_0000_0000_0000 (4 * dim 64-bit 溢出回绕成 0!) 以及超 MAX_VECTOR_DIM 必须立刻 Err 拒收
        for bad_dim in [
            0x4000_0000_0000_0000u64,
            (MAX_VECTOR_DIM as u64) + 64,
            0,
            32,
            100,
        ] {
            let meta = serde_json::json!({
                "dbPath": "D:/tmp/meta.sqlite",
                "echoSourceId": "src-overflow",
                "modelKey": "a".repeat(64),
                "dim": bad_dim,
                "limit": 10
            });
            let meta_bytes = meta.to_string().into_bytes();
            let padded = (meta_bytes.len() + 3) & !3;
            let mut frame = Vec::with_capacity(4 + padded);
            frame.extend_from_slice(&(meta_bytes.len() as u32).to_le_bytes());
            frame.extend_from_slice(&meta_bytes);
            frame.resize(4 + padded, 0);
            let res = decode_search_frame(&frame);
            assert!(
                res.is_err(),
                "adversarial dim {} must be rejected without OOM/overflow",
                bad_dim
            );
        }
    }

    #[test]
    fn test_adversarial_corrupt_tvec_huge_row_count_rejected() {
        // P0-1: 即使 .tvec 带合法 F_3[x] CRC，极大 row_count 导致乘法溢出或超 MAX_ROW_COUNT 必须立刻拒收
        let dir = make_temp_dir("corrupt-rowcount");
        let f32_path = dir.join("dummy.f32mmap");
        fs::write(&f32_path, &[0u8; F32M_HEADER_BYTES]).unwrap();

        for huge_rows in [u64::MAX / 8, (MAX_ROW_COUNT as u64) + 1] {
            let mut buf = Vec::new();
            buf.extend_from_slice(&TVEC_MAGIC);
            buf.extend_from_slice(&TVEC_VERSION.to_le_bytes());
            buf.extend_from_slice(&(512u32).to_le_bytes());
            buf.extend_from_slice(&huge_rows.to_le_bytes());
            buf.extend_from_slice(&DEFAULT_GAMMA.to_le_bytes());
            buf.extend_from_slice(&FWHT_SIGN_SEED.to_le_bytes());
            buf.extend_from_slice(&1i64.to_le_bytes());
            buf.extend_from_slice(&1i64.to_le_bytes());
            buf.extend_from_slice(&0i64.to_le_bytes());
            buf.extend_from_slice(&10i64.to_le_bytes());
            buf.resize(60 + 512 * 4, 0);
            let crc = gf3_crc16(&buf);
            buf.extend_from_slice(&crc.to_le_bytes());

            let bad_tvec = dir.join(format!("huge_{}.tvec", huge_rows));
            fs::write(&bad_tvec, &buf).unwrap();
            let res = load_generation_from_files(
                1,
                bad_tvec,
                f32_path.clone(),
                Some(512),
                Arc::new(SyncMutex::new(Vec::new())),
            );
            assert!(
                res.is_err(),
                "huge row_count {} must be rejected",
                huge_rows
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_stage1_avx2_dim64_128_192_last_row_no_oob_prefetch() {
        // P0-2: dim in {64, 128, 192} 末尾行（row_bytes < 1024）执行 Stage 1 精确扫描绝不越界预取
        for dim in [64usize, 128usize, 192usize] {
            let dir = make_temp_dir(&format!("smalldim-{}", dim));
            let db_path = dir.join("meta.sqlite");
            let mut seed = 9000u64 + dim as u64;
            let bias = vec![0.02f32; dim];
            let n = 16usize;
            let rows: Vec<_> = (0..n)
                .map(|i| (i as i32, 0, 0, 32, normalized_vec(dim, &mut seed, &bias)))
                .collect();
            create_test_window_db(&db_path, "src_sd", "mod_sd", dim, &rows, 1, 1, 0);

            let mgr = TernaryIndexManager::new(dir.join("fallback"));
            mgr.sync_shard(&TernarySyncRequest {
                db_path: db_path.to_string_lossy().to_string(),
                vec_db_path: None,
                library_dir: Some(dir.to_string_lossy().to_string()),
                echo_source_id: "src_sd".into(),
                model_key: "mod_sd".into(),
                dim: Some(dim),
                source_generation: Some(1),
                revision: Some(1),
                rebuild_revision: Some(0),
                gamma: None,
                wait: true,
                force_rebuild: false,
            })
            .expect("sync small dim");

            let key = ShardKey {
                db_path_sha256: canonical_db_path_sha256(&db_path),
                echo_source_id: "src_sd".into(),
                model_key: "mod_sd".into(),
                dim,
            };
            let entry = mgr.shards.read().get(&key).cloned().unwrap();
            let snap = entry.snapshot.read().clone();

            // 查询最后一行向量，验证 Stage 1 精确余弦 == 1.0 且覆盖末尾行预取边界
            let q = rows[n - 1].4.clone();
            let out = execute_search_on_snapshot(&snap.base, &snap.delta, &q, 5, None)
                .expect("stage1 small dim search");
            assert_eq!(out.results[0].word_ord, (n - 1) as i32);
            assert!((out.results[0].score - 1.0).abs() < 1e-5);

            drop(snap);
            drop(entry);
            drop(mgr);
            let _ = fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn test_adversarial_current_pointer_path_traversal_rejected() {
        // P1-4: CURRENT 中包含路径穿越文件名（../evil、sub/a、..\\evil）必须被 read_current_pointer 拒绝
        let dir = make_temp_dir("traversal-current");
        let bad_cases = [
            ("../evil.tvec", "gen_1.f32mmap"),
            ("gen_1.tvec", "..\\evil.f32mmap"),
            ("sub/gen_1.tvec", "gen_1.f32mmap"),
            ("C:\\Windows\\win.ini", "gen_1.f32mmap"),
            ("", "gen_1.f32mmap"),
        ];
        for (tf, ff) in bad_cases {
            let raw = serde_json::json!({
                "gen_id": 1,
                "tvec_file": tf,
                "f32_file": ff,
                "dim": 512,
                "row_count": 10,
                "source_gen": 1,
                "win_rev": 1,
                "rebuild_rev": 0,
                "max_word_ord": 9,
                "gamma": 0.75,
                "fwht_seed": FWHT_SIGN_SEED
            });
            fs::write(dir.join("CURRENT"), raw.to_string()).unwrap();
            assert!(
                read_current_pointer(&dir).is_none(),
                "CURRENT traversal ({}, {}) must be rejected",
                tf,
                ff
            );
        }

        // 同时验证 dbPath / libraryDir 守卫
        assert!(validate_sqlite_file_path("not_a_sqlite.txt").is_err());
        assert!(validate_sqlite_file_path("").is_err());
        assert!(validate_library_dir("../escape").is_err());
        #[cfg(windows)]
        assert!(validate_library_dir("C:\\").is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_adversarial_stale_compaction_does_not_overwrite_current() {
        // P1-1: Compaction 持旧基代快照期间，全量重建已切到 gen_v2 并更新 CURRENT；
        // 落后 Compaction 提交时必须返回 Ok(false)、绝不覆盖 CURRENT、且清理自身孤儿文件！
        let dir = make_temp_dir("stale-compact-race");
        let db_path = dir.join("meta.sqlite");
        let dim = 512usize;
        let mut seed = 5555u64;
        let bias = vec![0.05f32; dim];

        let rows_v1: Vec<_> = (0..120)
            .map(|i| (i, 0, 0, 50, normalized_vec(dim, &mut seed, &bias)))
            .collect();
        create_test_window_db(&db_path, "src_r", "mod_r", dim, &rows_v1[..100], 1, 1, 0);

        let mgr = TernaryIndexManager::new(dir.join("fallback"));
        mgr.sync_shard(&TernarySyncRequest {
            db_path: db_path.to_string_lossy().to_string(),
            vec_db_path: None,
            library_dir: Some(dir.to_string_lossy().to_string()),
            echo_source_id: "src_r".into(),
            model_key: "mod_r".into(),
            dim: Some(dim),
            source_generation: Some(1),
            revision: Some(1),
            rebuild_revision: Some(0),
            gamma: None,
            wait: true,
            force_rebuild: false,
        })
        .expect("sync v1");

        // 增量追加 20 行到 DeltaTail
        create_test_window_db(&db_path, "src_r", "mod_r", dim, &rows_v1, 1, 2, 0);
        let key = ShardKey {
            db_path_sha256: canonical_db_path_sha256(&db_path),
            echo_source_id: "src_r".into(),
            model_key: "mod_r".into(),
            dim,
        };
        let entry = mgr.shards.read().get(&key).cloned().unwrap();
        assert!(mgr.try_incremental_delta_sync(&entry, 2).unwrap());

        // 捕获旧快照（模拟后台 compaction 刚开始读到旧 base + delta）
        let stale_snap = entry.snapshot.read().clone();
        assert_eq!(stale_snap.delta.len(), 20);

        // 在 compaction 完成前，外部全量重建推进到 rebuild_rev = 1, 150 行
        let rows_v2: Vec<_> = (0..150)
            .map(|i| (i, 0, 0, 50, normalized_vec(dim, &mut seed, &bias)))
            .collect();
        create_test_window_db(&db_path, "src_r", "mod_r", dim, &rows_v2, 1, 3, 1);
        mgr.sync_shard(&TernarySyncRequest {
            db_path: db_path.to_string_lossy().to_string(),
            vec_db_path: None,
            library_dir: Some(dir.to_string_lossy().to_string()),
            echo_source_id: "src_r".into(),
            model_key: "mod_r".into(),
            dim: Some(dim),
            source_generation: Some(1),
            revision: Some(3),
            rebuild_revision: Some(1),
            gamma: None,
            wait: true,
            force_rebuild: true,
        })
        .expect("full rebuild v2");

        let cur_before = read_current_pointer(&entry.cache_dir).expect("CURRENT after rebuild");
        assert_eq!(cur_before.row_count, 150);
        assert_eq!(cur_before.rebuild_rev, 1);

        // 现在落后的 Compaction 试图提交！
        let committed = mgr
            .run_compaction_on_snapshot(&entry, stale_snap)
            .expect("stale compaction finishes cleanly");
        assert!(
            !committed,
            "stale compaction MUST NOT commit over newer base"
        );

        // CURRENT 必须依然指向最新的 v2（150 行、rebuild_rev=1）且文件完好存在
        let cur_after = read_current_pointer(&entry.cache_dir).expect("CURRENT preserved");
        assert_eq!(cur_after.gen_id, cur_before.gen_id);
        assert_eq!(cur_after.tvec_file, cur_before.tvec_file);
        assert_eq!(cur_after.f32_file, cur_before.f32_file);
        assert_eq!(cur_after.row_count, 150);
        assert!(entry.cache_dir.join(&cur_after.tvec_file).exists());
        assert!(entry.cache_dir.join(&cur_after.f32_file).exists());

        drop(entry);
        drop(mgr);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_compute_pool_worker_panic_does_not_deadlock() {
        // P1-2: worker 内发生 panic 不得导致 completed < workers 永久死锁，且后续任务仍正常执行
        let pool = ComputePool::new(4);
        let panic_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            pool.execute(4, |idx| {
                if idx == 2 {
                    panic!("simulated worker panic");
                }
            });
        }));
        assert!(
            panic_res.is_err(),
            "worker panic must propagate cleanly after joining all workers"
        );

        // 随后提交正常任务，验证线程池完好无死锁、全部 4 个分片都被执行
        let hits = AtomicU64::new(0);
        pool.execute(4, |idx| {
            hits.fetch_add(1u64 << idx, Ordering::Relaxed);
        });
        assert_eq!(hits.load(Ordering::Relaxed), 0b1111);
    }

    #[test]
    fn test_fwht_non_pow2_dim768_preserves_inner_product() {
        // P2-2: 768d (非 2 的幂) 使用块级正交 FWHT（512 + 256），绝不静默跳过且严格保内积
        let dim = 768usize;
        let signs = make_fwht_signs(dim, FWHT_SIGN_SEED);
        let mut seed = 13579u64;
        let bias = vec![0.04f32; dim];
        let a = normalized_vec(dim, &mut seed, &bias);
        let b = normalized_vec(dim, &mut seed, &bias);
        let dot_before = dot_f32(SimdTier::Scalar, &a, &b);

        let mut a_rot = a.clone();
        let mut b_rot = b.clone();
        fwht_in_place(&mut a_rot, &signs);
        fwht_in_place(&mut b_rot, &signs);

        assert_ne!(
            a_rot, a,
            "768d FWHT must actually rotate vector instead of silently no-op"
        );
        let dot_after = dot_f32(SimdTier::Scalar, &a_rot, &b_rot);
        assert!(
            (dot_before - dot_after).abs() < 1e-5,
            "768d block FWHT must preserve inner product: before={}, after={}",
            dot_before,
            dot_after
        );
    }

    #[test]
    fn test_sqlite_readonly_missing_tables_and_wal_busy_timeout_safe() {
        let dir = make_temp_dir("sqlite_missing_tables");
        let db_path = dir.join("empty_wal.sqlite");
        let rw = Connection::open(&db_path).expect("create empty sqlite");
        rw.execute_batch("PRAGMA journal_mode=WAL;").expect("wal");
        // Intentionally create zero tables -> read_sqlite_watermark must gracefully default without panic
        let (wm, dim) = read_sqlite_watermark(&db_path, None, "src_none", "model_none")
            .expect("graceful missing table read");
        assert_eq!(wm.source_gen, 0);
        assert_eq!(wm.win_rev, 0);
        assert_eq!(wm.rebuild_rev, 0);
        assert_eq!(wm.max_word_ord, -1);
        assert_eq!(dim, 0);

        // Verify query_only=ON is active on read-only connection
        let ro = open_sqlite_readonly(&db_path).expect("open readonly");
        let qo: i64 = ro
            .query_row("PRAGMA query_only;", [], |r| r.get(0))
            .expect("query_only");
        assert_eq!(qo, 1);
        let bt: i64 = ro
            .query_row("PRAGMA busy_timeout;", [], |r| r.get(0))
            .expect("busy_timeout");
        assert!(bt >= 5000);

        // Malformed / truncated / overflow binary frames must return Err cleanly
        for bad in [
            vec![],
            vec![0u8; 4],
            vec![0u8; 8],
            vec![0xffu8; 16],
            {
                let mut v = vec![0u8; 12];
                v[..4].copy_from_slice(&4u32.to_le_bytes());
                v[4..8].copy_from_slice(b"{bad");
                v
            },
        ] {
            assert!(decode_search_frame(&bad).is_err());
        }

        // Non-existent shard / truncated tvec must fail gracefully
        let missing_tvec = dir.join("bad.tvec");
        fs::write(&missing_tvec, b"short").unwrap();
        let missing_f32 = dir.join("bad.f32mmap");
        fs::write(&missing_f32, b"short").unwrap();
        assert!(load_generation_from_files(
            1,
            missing_tvec,
            missing_f32,
            None,
            Arc::new(SyncMutex::new(Vec::new()))
        )
        .is_err());

        drop(ro);
        drop(rw);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bench_ternary_serial_vs_parallel_and_parity() {
        let dir = make_temp_dir("bench-mt");
        let db_path = dir.join("bench.sqlite");
        let dim = 512usize;
        let rows_n = 49_152usize; // > PARALLEL_STAGE0_THRESHOLD (32,768)
        let mut seed = 0x1234_5678_9ABC_DEF0u64;
        let bias = vec![0.05f32; dim];

        // Build synthetic .f32mmap directly (fast, zero SQLite overhead)
        let f32_path = dir.join("gen_1.f32mmap");
        let tvec_path = dir.join("gen_1.tvec");
        let wm = Watermark {
            source_gen: 1,
            win_rev: 1,
            rebuild_rev: 1,
            max_word_ord: (rows_n as i64) - 1,
        };
        let mut mean_sum = vec![0.0f64; dim];
        let mut norms = Vec::with_capacity(rows_n);
        let mut word_ords = Vec::with_capacity(rows_n);
        let mut window_ords = Vec::with_capacity(rows_n);
        let mut char_starts = Vec::with_capacity(rows_n);
        let mut char_ends = Vec::with_capacity(rows_n);
        {
            let f = File::create(&f32_path).expect("create f32");
            let mut w = BufWriter::with_capacity(2 << 20, f);
            write_f32m_header(&mut w, dim, rows_n, wm).expect("write hdr");
            let mut row_buf = vec![0u8; dim * 4];
            for i in 0..rows_n {
                let v = normalized_vec(dim, &mut seed, &bias);
                let mut n2 = 0.0f64;
                for j in 0..dim {
                    mean_sum[j] += v[j] as f64;
                    n2 += (v[j] as f64) * (v[j] as f64);
                    row_buf[j * 4..(j + 1) * 4].copy_from_slice(&v[j].to_le_bytes());
                }
                w.write_all(&row_buf).expect("write row");
                norms.push(n2.sqrt() as f32);
                word_ords.push(i as i32);
                window_ords.push(0);
                char_starts.push(0);
                char_ends.push(64);
            }
            w.flush().expect("flush");
        }
        let mean_vec: Vec<f32> = mean_sum
            .into_iter()
            .map(|s| (s / rows_n as f64) as f32)
            .collect();

        let t_quant = Instant::now();
        let gen = quantize_from_f32mmap_and_finalize(
            1,
            dim,
            rows_n,
            DEFAULT_GAMMA,
            FWHT_SIGN_SEED,
            wm,
            mean_vec,
            norms,
            word_ords,
            window_ords,
            char_starts,
            char_ends,
            f32_path.clone(),
            tvec_path.clone(),
            Arc::new(SyncMutex::new(Vec::new())),
        )
        .expect("quantize");
        let quant_ms = t_quant.elapsed().as_secs_f64() * 1000.0;

        let t_load = Instant::now();
        let loaded = load_generation_from_files(
            2,
            tvec_path,
            f32_path,
            Some(dim),
            Arc::new(SyncMutex::new(Vec::new())),
        )
        .expect("cold load via ComputePool");
        let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(loaded.row_count, gen.row_count);

        let delta = DeltaTail::empty(dim, 1, loaded.last_word_ord, loaded.last_window_ord);
        let q = normalized_vec(dim, &mut seed, &bias);

        // Warmup
        let serial_ref =
            execute_search_on_snapshot_inner(&loaded, &delta, &q, 10, None, true).expect("serial");
        let parallel_ref =
            execute_search_on_snapshot_inner(&loaded, &delta, &q, 10, None, false)
                .expect("parallel");
        assert_eq!(serial_ref.results.len(), parallel_ref.results.len());
        for (a, b) in serial_ref.results.iter().zip(parallel_ref.results.iter()) {
            assert_eq!(a.word_ord, b.word_ord);
            assert_eq!(a.window_ord, b.window_ord);
            assert!((a.score - b.score).abs() < 1e-12);
        }

        let iters = 10;
        let t_ser = Instant::now();
        for _ in 0..iters {
            let r = execute_search_on_snapshot_inner(&loaded, &delta, &q, 10, None, true)
                .expect("serial iter");
            assert_eq!(r.results.len(), 10);
        }
        let ser_ms = t_ser.elapsed().as_secs_f64() * 1000.0;

        let t_par = Instant::now();
        for _ in 0..iters {
            let r = execute_search_on_snapshot_inner(&loaded, &delta, &q, 10, None, false)
                .expect("parallel iter");
            assert_eq!(r.results.len(), 10);
        }
        let par_ms = t_par.elapsed().as_secs_f64() * 1000.0;

        let speedup = ser_ms / par_ms.max(1e-6);
        eprintln!(
            "[BENCH ternary_index] rows={} dim={} threads={} quant_ms={:.2} cold_load_ms={:.2} iters={} serial_ms={:.2} ({:.1} qps) parallel_ms={:.2} ({:.1} qps) speedup={:.2}x tier={}",
            rows_n,
            dim,
            compute_pool().num_threads(),
            quant_ms,
            load_ms,
            iters,
            ser_ms,
            (iters as f64) * 1000.0 / ser_ms.max(1e-6),
            par_ms,
            (iters as f64) * 1000.0 / par_ms.max(1e-6),
            speedup,
            parallel_ref.simd_tier,
        );

        let _ = db_path;
        drop(loaded);
        drop(gen);
        let _ = fs::remove_dir_all(&dir);
    }
}
