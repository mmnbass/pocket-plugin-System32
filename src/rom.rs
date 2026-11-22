// SPDX-License-Identifier: GPL-3.0-or-later
//! The ROM image builder of the Sega System 32 core (mmnbass.System32), ported line for line from the project's reference
//! tool `build_roms.py` (released with v0.1.0, sha256 96e0ef59...). Same games, parts, layouts, CRC32 matching, part checks and
//! SHA-256 checks of every finished image. No ROM data is contained here: only part names, sizes, CRC32 values and the SHA-256 of
//! the images that were tested on hardware.
//!
//! Plain `std` only (no plugin API), so the same code runs in the plugin and in the native tests.

use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

/// One step of an image layout, as in build_roms.py: a whole part, or MRA-style interleaving of parts into words of `width` bits.
/// In a map, the digit at position i from the RIGHT is the part's byte (digit - 1) that goes to output byte i (0 = none).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Part(u32),
    Inter(u32, &'static [(u32, &'static str)]),
}

#[derive(Debug)]
pub struct Image {
    pub kind: &'static str,
    pub steps: Vec<Step>,
    pub size: usize,
    pub sha256: &'static str,
}

#[derive(Debug)]
pub struct Game {
    pub id: &'static str,
    pub title: &'static str,
    pub sets: &'static str,
    /// (crc32, MAME name, size), in build_roms.py's order
    pub parts: Vec<(u32, &'static str, usize)>,
    /// in ORDER
    pub images: Vec<Image>,
}

pub const ORDER: [&str; 4] = ["main", "tiles", "sprites", "sound"];

fn rep(s: Step, n: usize) -> Vec<Step> {
    vec![s; n]
}

fn cat(v: Vec<Vec<Step>>) -> Vec<Step> {
    v.into_iter().flatten().collect()
}

/// The released games, exactly build_roms.py's GAMES table (checked against it by tests/reference_tables.rs).
pub fn games() -> Vec<Game> {
    use Step::{Inter, Part};
    vec![
        Game {
            id: "ga2u",
            title: "Golden Axe: The Revenge of Death Adder (US)",
            sets: "ga2u (a split set also needs its parent ga2)",
            parts: vec![
                (0x87182FEA, "epr-14960a.ic17", 0x20000), (0xAB787CF4, "epr-14957a.ic8", 0x20000),
                (0x7293D5C3, "epr-15146a.ic18", 0x40000), (0x0DA61782, "epr-15145a.ic9", 0x40000),
                (0x4781D4CB, "epr-14945.ic36", 0x10000), (0xFD4D4B86, "mpr-14944.ic35", 0x100000),
                (0x24D40333, "mpr-14943.ic34", 0x100000), (0xA89B0E90, "mpr-14942.ic24", 0x100000),
                (0x75050D4A, "mpr-14948.ic14", 0x200000), (0xB53E62F4, "mpr-14947.ic5", 0x200000),
                (0x152C716C, "mpr-14949.ic32", 0x200000), (0xFDB1A534, "mpr-14951.ic30", 0x200000),
                (0x33BD1C15, "mpr-14953.ic28", 0x200000), (0xE42684AA, "mpr-14955.ic26", 0x200000),
                (0x15FD0026, "mpr-14950.ic31", 0x200000), (0x96F96613, "mpr-14952.ic29", 0x200000),
                (0x39B2AC9E, "mpr-14954.ic27", 0x200000), (0x298FCA50, "mpr-14956.ic25", 0x200000),
            ],
            images: vec![
                Image {
                    kind: "main",
                    steps: cat(vec![
                        rep(Part(0x87182FEA), 4),
                        rep(Part(0xAB787CF4), 4),
                        rep(Inter(16, &[(0x7293D5C3, "01"), (0x0DA61782, "10")]), 2),
                    ]),
                    size: 0x200000,
                    sha256: "72b2bbc22b3df2d15f9fca9626e0e6cf2c34f79c5a4d15f0718938bedcec2dfa",
                },
                Image {
                    kind: "tiles",
                    steps: vec![Inter(16, &[(0x75050D4A, "01"), (0xB53E62F4, "10")])],
                    size: 0x400000,
                    sha256: "55f80c6e7675826dbb74e470e319672ab46fed98839ad6fd6a2377da8a0242d5",
                },
                Image {
                    kind: "sprites",
                    steps: vec![
                        Inter(64, &[(0x152C716C, "00000021"), (0xFDB1A534, "00002100"), (0x33BD1C15, "00210000"), (0xE42684AA, "21000000")]),
                        Inter(64, &[(0x15FD0026, "00000021"), (0x96F96613, "00002100"), (0x39B2AC9E, "00210000"), (0x298FCA50, "21000000")]),
                    ],
                    size: 0x1000000,
                    sha256: "b21be8a2f47aab2f3a253ea68a96478e5bb43dec8715cd8ce4b3ed52836ca35b",
                },
                Image {
                    kind: "sound",
                    steps: cat(vec![
                        rep(Part(0x4781D4CB), 16),
                        vec![Part(0xFD4D4B86), Part(0x24D40333), Part(0xA89B0E90)],
                    ]),
                    size: 0x400000,
                    sha256: "b19dffa4b9376952df5f10f59f40958fb58a2aa05238438b4933607b634b4268",
                },
            ],
        },
        Game {
            id: "spidman",
            title: "Spider-Man: The Video Game (World)",
            sets: "spidman",
            parts: vec![
                (0xD900219C, "epr-14307.ic13", 0x20000), (0x64379DC6, "epr-14306.ic7", 0x20000),
                (0x8A746C42, "epr-14281.ic14", 0x20000), (0x3C8148F7, "epr-14280.ic6", 0x20000),
                (0x25AEFAD6, "epr-14285.ic35", 0x40000), (0x760542D4, "mpr-14284.ic31", 0x80000),
                (0xC863A91C, "mpr-14283.ic26", 0x80000), (0xEA20979E, "mpr-14282.ic22", 0x80000),
                (0x490F95A1, "mpr-14291-s.ic38", 0x100000), (0x38570582, "mpr-14289-s.ic29", 0x100000),
                (0xA144162D, "mpr-14290-s.ic34", 0x100000), (0x3188B636, "mpr-14288-s.ic25", 0x100000),
                (0xCE59231B, "mpr-14299-h.ic36", 0x100000), (0x2745C84C, "mpr-14298-h.ic32", 0x100000),
                (0x29CB9450, "mpr-14297-h.ic27", 0x100000), (0x9D8CBD31, "mpr-14296-h.ic23", 0x100000),
                (0x29591F50, "mpr-14295-h.ic37", 0x100000), (0xFA86B794, "mpr-14294-h.ic33", 0x100000),
                (0x52899269, "mpr-14293-s.ic28", 0x100000), (0x41F71443, "mpr-14292-s.ic24", 0x100000),
            ],
            images: vec![
                Image {
                    kind: "main",
                    steps: cat(vec![
                        rep(Part(0xD900219C), 4),
                        rep(Part(0x64379DC6), 4),
                        rep(Inter(16, &[(0x8A746C42, "01"), (0x3C8148F7, "10")]), 4),
                    ]),
                    size: 0x200000,
                    sha256: "a0211f216c7380e6a40580745625eaea06cad2ff033fd7a02704074d719d6db9",
                },
                Image {
                    kind: "tiles",
                    steps: vec![Inter(32, &[(0x490F95A1, "0001"), (0x38570582, "0010"), (0xA144162D, "0100"), (0x3188B636, "1000")])],
                    size: 0x400000,
                    sha256: "768d4fe9e2e57df3912d8950d979a8e74b724f1db38f6bec798993888733f5dd",
                },
                Image {
                    kind: "sprites",
                    steps: vec![Inter(
                        64,
                        &[
                            (0xCE59231B, "00000001"), (0x2745C84C, "00000010"), (0x29CB9450, "00000100"), (0x9D8CBD31, "00001000"),
                            (0x29591F50, "00010000"), (0xFA86B794, "00100000"), (0x52899269, "01000000"), (0x41F71443, "10000000"),
                        ],
                    )],
                    size: 0x800000,
                    sha256: "72746d1c815e81fd1d3ab62605fa3250e395cedc1d2647ac3d47a2821ce7adeb",
                },
                Image {
                    kind: "sound",
                    steps: cat(vec![
                        rep(Part(0x25AEFAD6), 4),
                        rep(Part(0x760542D4), 2),
                        rep(Part(0xC863A91C), 2),
                        rep(Part(0xEA20979E), 2),
                    ]),
                    size: 0x400000,
                    sha256: "e9ab7793764fad5fa03a17b7801a2cd415b516cb6ad4db0f91df1e2c048536dc",
                },
            ],
        },
    ]
}

pub fn sha256_hex(b: &[u8]) -> String {
    Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
}

/// 1234567 -> "1,234,567" (Python's `{n:,}`)
pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub struct Found {
    pub data: Vec<u8>,
    pub source: String,
}

/// The .zip files the plugin reads: regular files directly in `dir` whose name ends in .zip (any case), sorted by name, skipping
/// dot files (macOS writes "._name.zip" AppleDouble files onto FAT cards). Folders, symbolic links and other files are ignored.
pub fn zip_files(dir: &Path) -> io::Result<Vec<String>> {
    let mut names = Vec::new();
    for e in fs::read_dir(dir)? {
        let e = e?;
        let Ok(name) = e.file_name().into_string() else { continue };
        if name.starts_with('.') || !name.to_ascii_lowercase().ends_with(".zip") {
            continue;
        }
        if fs::symlink_metadata(dir.join(&name)).map(|m| m.file_type().is_file()).unwrap_or(false) {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// As build_roms.py's scan() for zip files: {crc32 of the actual bytes: (bytes, where)}, the first file with a given CRC wins.
/// Only entries whose zip header names a CRC in `wanted` are decompressed (an entry whose real bytes differ from its header CRC
/// cannot be read by either tool: both zip readers check the CRC and report the entry as unreadable). The CRC32 of the
/// decompressed bytes is then computed again here, like the Python tool does.
pub fn scan(dir: &Path, names: &[String], wanted: &HashSet<u32>, warn: &mut dyn FnMut(String)) -> HashMap<u32, Found> {
    let mut found: HashMap<u32, Found> = HashMap::new();
    for name in names {
        let file = match fs::File::open(dir.join(name)) {
            Ok(f) => f,
            Err(e) => {
                warn(format!("warning: cannot open {name}: {e}"));
                continue;
            }
        };
        let mut z = match zip::ZipArchive::new(io::BufReader::new(file)) {
            Ok(z) => z,
            Err(e) => {
                warn(format!("warning: {name} is not a readable zip file: {e}"));
                continue;
            }
        };
        for i in 0..z.len() {
            let (is_dir, header_crc, entry) = match z.by_index_raw(i) {
                Ok(f) => (f.is_dir(), f.crc32(), f.name().to_string()),
                Err(e) => {
                    warn(format!("warning: cannot read entry {i} of {name}: {e}"));
                    continue;
                }
            };
            if is_dir || !wanted.contains(&header_crc) || found.contains_key(&header_crc) {
                continue;
            }
            let mut data = Vec::new();
            let read = z.by_index(i).and_then(|mut f| f.read_to_end(&mut data).map_err(zip::result::ZipError::from));
            if let Err(e) = read {
                warn(format!("warning: cannot read {name}:{entry}: {e}"));
                continue;
            }
            let crc = crc32fast::hash(&data);
            found.entry(crc).or_insert(Found { data, source: format!("{name}:{entry}") });
        }
    }
    found
}

/// build_roms.py's interleave(): output words of `width` bits from parts in MRA map notation.
pub fn interleave(width: u32, parts: &[(&[u8], &str)]) -> Result<Vec<u8>, String> {
    let n = (width / 8) as usize;
    let mut srcs = Vec::new();
    for (data, m) in parts {
        if m.len() > n || !m.chars().all(|c| c.is_ascii_digit()) {
            return Err(format!("bad map {m}"));
        }
        let m = format!("{m:0>n$}");
        let k = m.chars().filter(|&c| c != '0').count();
        let pairs: Vec<(usize, usize)> = m
            .chars()
            .rev()
            .enumerate()
            .filter(|&(_, c)| c != '0')
            .map(|(i, c)| (i, c.to_digit(10).unwrap() as usize - 1))
            .collect();
        if k == 0 || pairs.iter().any(|&(_, pb)| pb >= k) {
            return Err(format!("bad map {m}"));
        }
        srcs.push((*data, k, pairs));
    }
    let words: HashSet<usize> = srcs.iter().map(|(d, k, _)| d.len() / k).collect();
    if words.len() != 1 {
        return Err("interleaved parts of different lengths".into());
    }
    let w = *words.iter().next().unwrap();
    let mut out = vec![0u8; w * n];
    for (data, k, pairs) in &srcs {
        for &(ob, pb) in pairs {
            for j in 0..w {
                out[ob + j * n] = data[pb + j * k];
            }
        }
    }
    Ok(out)
}

/// Concatenate an image's steps (every part it names must be in `found`).
pub fn assemble(img: &Image, found: &HashMap<u32, Found>) -> Result<Vec<u8>, String> {
    let mut b: Vec<u8> = Vec::with_capacity(img.size);
    for st in &img.steps {
        match st {
            Step::Part(c) => b.extend_from_slice(&found.get(c).ok_or("missing part")?.data),
            Step::Inter(width, map) => {
                let mut parts: Vec<(&[u8], &str)> = Vec::new();
                for (c, m) in map.iter() {
                    parts.push((found.get(c).ok_or("missing part")?.data.as_slice(), *m));
                }
                b.extend_from_slice(&interleave(*width, &parts)?);
            }
        }
    }
    Ok(b)
}

pub struct Built {
    /// (file name, bytes, expected sha256), in ORDER; None if anything is missing or wrong
    pub images: Option<Vec<(String, Vec<u8>, &'static str)>>,
    pub missing: Vec<String>,
    pub wrong: Vec<String>,
    /// parts present (by CRC)
    pub have: usize,
}

/// build_roms.py's build(): check every part (present, right length), build the four images, check each image's length and SHA-256.
pub fn build(g: &Game, found: &HashMap<u32, Found>) -> Built {
    let mut missing = Vec::new();
    let mut wrong = Vec::new();
    for &(crc, name, size) in &g.parts {
        match found.get(&crc) {
            None => missing.push(format!("  {name}  ({} bytes, CRC32 {crc:08x})", thousands(size))),
            Some(f) if f.data.len() != size => wrong.push(format!(
                "  {name}: {} has {} bytes, expected {}",
                f.source,
                thousands(f.data.len()),
                thousands(size)
            )),
            _ => {}
        }
    }
    let have = g.parts.iter().filter(|p| found.contains_key(&p.0)).count();
    if !missing.is_empty() || !wrong.is_empty() {
        return Built { images: None, missing, wrong, have };
    }
    let mut imgs = Vec::new();
    for img in &g.images {
        let b = match assemble(img, found) {
            Ok(b) => b,
            Err(e) => {
                wrong.push(format!("  {}_{}.bin: {e}", g.id, img.kind));
                Vec::new()
            }
        };
        let sha = sha256_hex(&b);
        if b.len() != img.size || sha != img.sha256 {
            wrong.push(format!("  {}_{}.bin: the finished image does not match the tested image (sha256 {sha})", g.id, img.kind));
        }
        imgs.push((format!("{}_{}.bin", g.id, img.kind), b, img.sha256));
    }
    Built { images: if wrong.is_empty() { Some(imgs) } else { None }, missing, wrong, have }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Absent,
    /// already there with exactly the verified contents
    Identical,
    /// a different file of that name is there
    Different,
}

/// What is at `dir/name` now. Anything that is not a regular file (a folder, a link) is an error: it is never touched.
pub fn state(dir: &Path, name: &str, sha: &str) -> io::Result<State> {
    let p = dir.join(name);
    match fs::symlink_metadata(&p) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(State::Absent),
        Err(e) => Err(e),
        Ok(m) if !m.file_type().is_file() => {
            Err(io::Error::new(io::ErrorKind::Other, format!("{name} exists but is not a regular file; it is left alone")))
        }
        Ok(_) => Ok(if sha256_hex(&fs::read(&p)?) == sha { State::Identical } else { State::Different }),
    }
}

/// All file names this builder may ever write, and their temporary names.
pub fn output_names() -> Vec<String> {
    games().iter().flat_map(|g| ORDER.iter().map(move |k| format!("{}_{k}.bin", g.id))).collect()
}

pub fn tmp_name(name: &str) -> String {
    format!("{name}.tmp")
}

/// Remove temporary files left by an interrupted earlier run (only this builder's own "<image>.bin.tmp" names, regular files only).
pub fn remove_stale_tmps(dir: &Path) -> Vec<String> {
    let mut removed = Vec::new();
    for n in output_names() {
        let t = tmp_name(&n);
        let p = dir.join(&t);
        if fs::symlink_metadata(&p).map(|m| m.file_type().is_file()).unwrap_or(false) && fs::remove_file(&p).is_ok() {
            removed.push(t);
        }
    }
    removed
}

/// Test-only interruption points: stop as if the process had been killed (no clean-up at all).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Crash {
    None,
    /// after this many temporary files have been written
    AfterTemps(usize),
    /// after this many renames
    AfterRenames(usize),
}

#[derive(Debug)]
pub enum WriteError {
    /// a different file is present and replacing was not allowed: nothing written
    Refused(Vec<String>),
    /// an I/O or verification failure; `written` = final files already replaced with verified images
    Failed { message: String, written: Vec<String> },
    /// test-only simulated crash
    Crashed,
}

/// Write one game's images into `dir` safely:
/// 1. files already identical are left alone; a different file is replaced only if `replace` is true, else nothing is written;
/// 2. every image is written to "<name>.tmp", flushed, read back and checked against its SHA-256;
/// 3. only when all temporary files are verified is each renamed over its final name (atomic on the same folder), and each final
///    file is read back and checked again.
/// A final file is therefore always either its previous contents or the complete verified image, never a partial one. The files
/// are not replaced as one transaction: an interruption between renames leaves some images new and others as before, and the next
/// run (remove_stale_tmps, then write_game) completes them.
/// Returns the names written.
pub fn write_game(dir: &Path, images: &[(String, Vec<u8>, &'static str)], replace: bool, crash: Crash) -> Result<Vec<String>, WriteError> {
    let mut todo = Vec::new();
    let mut clash = Vec::new();
    for (name, data, sha) in images {
        match state(dir, name, sha) {
            Ok(State::Identical) => {}
            Ok(State::Absent) => todo.push((name, data, *sha)),
            Ok(State::Different) => {
                clash.push(name.clone());
                todo.push((name, data, *sha));
            }
            Err(e) => return Err(WriteError::Failed { message: format!("{name}: {e}"), written: vec![] }),
        }
    }
    if !clash.is_empty() && !replace {
        return Err(WriteError::Refused(clash));
    }
    let cleanup = |names: &[&String]| {
        for n in names {
            let _ = fs::remove_file(dir.join(tmp_name(n)));
        }
    };
    let mut temps: Vec<&String> = Vec::new();
    for (i, (name, data, sha)) in todo.iter().enumerate() {
        if crash == Crash::AfterTemps(i) {
            return Err(WriteError::Crashed);
        }
        let t = dir.join(tmp_name(name));
        let res = (|| -> io::Result<()> {
            let mut f = fs::File::create(&t)?;
            f.write_all(data)?;
            f.sync_all()?;
            drop(f);
            if sha256_hex(&fs::read(&t)?) != *sha {
                return Err(io::Error::new(io::ErrorKind::Other, "did not read back correctly"));
            }
            Ok(())
        })();
        temps.push(name);
        if let Err(e) = res {
            cleanup(&temps);
            return Err(WriteError::Failed { message: format!("{}: {e}", tmp_name(name)), written: vec![] });
        }
    }
    if crash == Crash::AfterTemps(todo.len()) {
        return Err(WriteError::Crashed);
    }
    let mut written = Vec::new();
    for (i, (name, _, sha)) in todo.iter().enumerate() {
        if crash == Crash::AfterRenames(i) {
            return Err(WriteError::Crashed);
        }
        let (t, f) = (dir.join(tmp_name(name)), dir.join(name.as_str()));
        let mut res = fs::rename(&t, &f);
        if res.is_err() && f.exists() {
            // some file systems refuse to rename over an existing file: remove it, then rename (that file was approved for
            // replacement; it is missing only between these two calls)
            res = fs::remove_file(&f).and_then(|_| fs::rename(&t, &f));
        }
        let res = res.and_then(|_| {
            if sha256_hex(&fs::read(&f)?) == *sha {
                Ok(())
            } else {
                Err(io::Error::new(io::ErrorKind::Other, "did not read back correctly"))
            }
        });
        if let Err(e) = res {
            cleanup(&todo[i..].iter().map(|x| x.0).collect::<Vec<_>>());
            return Err(WriteError::Failed { message: format!("{name}: {e}"), written });
        }
        written.push(name.to_string());
    }
    Ok(written)
}
