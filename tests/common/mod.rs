// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(dead_code)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The reference tool. Set S32_BUILD_ROMS to its path (build_roms.py with the regional sets, SegaSonic and Alien3, sha256
/// 1bddfacc...).
pub fn build_roms_py() -> PathBuf {
    let p = PathBuf::from(std::env::var("S32_BUILD_ROMS").expect("set S32_BUILD_ROMS to the reference build_roms.py"));
    assert!(p.is_file(), "S32_BUILD_ROMS: {} is not a file", p.display());
    p
}

/// A fresh empty folder under cargo's per-test temporary area (inside target/, never committed).
pub fn workdir(tag: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// Deterministic pseudo-random bytes (xorshift64*), so the synthetic tests need no ROM data.
pub fn bytes(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E3779B97F4A7C15) | 1;
    (0..n)
        .map(|_| {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            (x.wrapping_mul(0x2545F4914F6CDD1D) >> 56) as u8
        })
        .collect()
}

/// Replace the last 4 bytes of `data` so that its CRC32 is `target` (CRC32 is affine in those 32 bits: solve over GF(2)). Lets
/// the synthetic tests make parts that the builder recognises by CRC without containing any ROM data.
pub fn forge_crc(data: &mut [u8], target: u32) {
    let n = data.len();
    assert!(n >= 4);
    let mut h = crc32fast::Hasher::new();
    h.update(&data[..n - 4]);
    let crc = |patch: u32| {
        let mut x = h.clone();
        x.update(&patch.to_le_bytes());
        x.finalize()
    };
    let base = crc(0);
    // rows: [column bits | rhs]; column j = crc(e_j) ^ crc(0)
    let cols: Vec<u32> = (0..32).map(|j| crc(1 << j) ^ base).collect();
    let rhs = target ^ base;
    // solve M x = rhs, M[i][j] = bit i of cols[j]
    let mut rows: Vec<(u32, u32)> = (0..32).map(|i| ((0..32).fold(0u32, |a, j| a | (((cols[j] >> i) & 1) << j)), (rhs >> i) & 1)).collect();
    for c in 0..32 {
        let p = (c..32).find(|&r| (rows[r].0 >> c) & 1 == 1).expect("singular");
        rows.swap(c, p);
        for r in 0..32 {
            if r != c && (rows[r].0 >> c) & 1 == 1 {
                rows[r] = (rows[r].0 ^ rows[c].0, rows[r].1 ^ rows[c].1);
            }
        }
    }
    let x = (0..32).fold(0u32, |a, i| a | (rows[i].1 << i));
    data[n - 4..].copy_from_slice(&x.to_le_bytes());
    assert_eq!(crc32fast::hash(data), target);
}

/// A synthetic part (pseudo-random bytes, no ROM data) of `size` bytes whose CRC32 is `crc`.
pub fn part(seed: u64, size: usize, crc: u32) -> Vec<u8> {
    let mut d = bytes(seed, size);
    forge_crc(&mut d, crc);
    d
}
