// SPDX-License-Identifier: GPL-3.0-or-later
#![allow(dead_code)]
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The reference tool. Set S32_BUILD_ROMS to its path (the released build_roms.py, sha256 96e0ef59...).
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
