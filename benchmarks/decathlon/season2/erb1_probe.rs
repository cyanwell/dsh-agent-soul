//! Independent ERB1 CPU read/scan probe. No release/runtime linkage.
use std::{
    collections::HashSet,
    env, fs,
    io::{BufWriter, Write},
    time::Instant,
};
#[repr(C, align(64))]
struct Slot {
    vector: [u64; 4],
    bloom: [u64; 2],
    id: u32,
    flags: u16,
    fitness: u16,
    from: u32,
    until: u32,
}
fn crc(data: &[u8]) -> u32 {
    let mut x = !0u32;
    for b in data {
        x ^= *b as u32;
        for _ in 0..8 {
            x = (x >> 1) ^ ((0u32.wrapping_sub(x & 1)) & 0xedb88320)
        }
    }
    !x
}
fn u32le(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}
fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes(b[i..i + 2].try_into().unwrap())
}
fn u64le(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}
fn main() {
    assert_eq!(std::mem::size_of::<Slot>(), 64);
    assert_eq!(std::mem::align_of::<Slot>(), 64);
    let args: Vec<_> = env::args().collect();
    let data = fs::read(&args[1]).unwrap();
    let probes = fs::read(&args[2]).unwrap();
    assert_eq!(&data[0..4], b"ERB1");
    assert_eq!(u16le(&data, 4), 1);
    assert_eq!(data[6], 1);
    let tier = data[7];
    assert!(tier <= 2);
    assert_eq!(u16le(&data, 8), 1);
    let stride = if tier == 2 { 32 } else { 64 };
    assert_eq!(u16le(&data, 10) as usize, stride);
    let n = u32le(&data, 12) as usize;
    assert!(n > 0 && n <= [256, 2048, 262144][tier as usize]);
    let pinned = u32le(&data, 16) as usize;
    assert!(pinned <= n && pinned <= if tier == 0 { 64 } else { 0 });
    assert_eq!(data.len(), 64 + n * if tier == 2 { 38 } else { 64 });
    assert_eq!(crc(&data[64..]), u32le(&data, 48));
    assert!(data[52..64].iter().all(|&x| x == 0));
    assert_eq!(u64le(&probes, 0), u64le(&data, 24));
    assert_ne!(u64le(&data, 24), 0);
    assert_eq!(u64le(&probes, 8), u64le(&data, 32));
    assert_eq!((probes.len() - 16) % 32, 0);
    let mut dead = 0;
    let mut seen = HashSet::new();
    let mut words = Vec::with_capacity(n);
    for i in 0..n {
        let base = 64 + i * stride;
        let id = u32le(
            &data,
            if tier == 2 {
                64 + n * 32 + i * 4
            } else {
                base + 48
            },
        );
        let flags = u16le(
            &data,
            if tier == 2 {
                64 + n * 36 + i * 2
            } else {
                base + 52
            },
        );
        assert!(seen.insert(id));
        assert_eq!(flags & 1 != 0, i < pinned);
        assert_eq!(flags & (!47u16), 0);
        if flags & 12 != 0 {
            dead += 1;
        }
        if flags & 44 != 0 {
            continue;
        }
        if tier != 2 && (u32le(&data, base + 56) > 0 || u32le(&data, base + 60) == 0) {
            continue;
        }
        words.push((
            id,
            [
                u64le(&data, base),
                u64le(&data, base + 8),
                u64le(&data, base + 16),
                u64le(&data, base + 24),
            ],
        ));
    }
    assert_eq!(dead, u32le(&data, 20));
    let mut out = BufWriter::new(fs::File::create(&args[3]).unwrap());
    let mut elapsed = Vec::new();
    let mut hits = Vec::with_capacity(n);
    for probe in probes[16..].chunks_exact(32) {
        let q = [
            u64le(probe, 0),
            u64le(probe, 8),
            u64le(probe, 16),
            u64le(probe, 24),
        ];
        let start = Instant::now();
        hits.clear();
        for block in words.chunks(65536) {
            for (id, w) in block {
                let d = (q[0] ^ w[0]).count_ones()
                    + (q[1] ^ w[1]).count_ones()
                    + (q[2] ^ w[2]).count_ones()
                    + (q[3] ^ w[3]).count_ones();
                hits.push((d as u16, *id));
            }
        }
        if hits.len() > 256 {
            hits.select_nth_unstable(256);
            hits.truncate(256);
        }
        hits.sort_unstable();
        elapsed.push(start.elapsed().as_nanos());
        for (d, id) in &hits {
            out.write_all(&id.to_le_bytes()).unwrap();
            out.write_all(&d.to_le_bytes()).unwrap();
        }
    }
    elapsed.sort_unstable();
    println!(
        "{} {} {}",
        elapsed.len(),
        elapsed[elapsed.len() / 2],
        elapsed[elapsed.len() * 99 / 100]
    );
}
