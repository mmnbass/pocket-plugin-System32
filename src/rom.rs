// SPDX-License-Identifier: GPL-3.0-or-later
//! The ROM image builder of the Sega System 32 core (mmnbass.System32), ported line for line from the project's reference
//! tool `build_roms.py` (the version of core 0.5.0: 39 sets, the SegaSonic English Restoration variants, and Arabian Fight's V25
//! program in its tile image). Same sets, parts, layouts, CRC32 matching, part checks and SHA-256 checks of every finished image, and
//! the same factory EEPROM files (Alien3, Rad Mobile, Rad Rally). No ROM data is contained here: only part names, sizes, CRC32 values
//! and the SHA-256 of the images that were tested on hardware.
//!
//! Plain `std` only (no plugin API), so the same code runs in the plugin and in the native tests.

use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

/// The SegaSonic prototype (`sonicp`): built since 0.2.0 (it runs on hardware with core 0.2.0; its four images are the ones tested
/// there). Setting this to false gates it again: its parts are then still recognised, the plugin says that the set is not supported
/// by this version instead of reporting it as incomplete, and it never writes its files (the native tests follow this constant).
pub const INCLUDE_SONICP: bool = true;

/// Whether the plugin builds the set `id` (every set except a gated one).
pub fn included(id: &str) -> bool {
    INCLUDE_SONICP || id != "sonicp"
}

/// build_roms.py's GATED_CLONES: the regional versions of the 0.5.0 games, refused even when complete until each one is validated
/// (the plugin names a complete one and writes nothing for it; its parts are recognised and missing ones listed as for any set).
pub const GATED_CLONES: [&str; 11] =
    ["jparkj", "jparkja", "jparkjc", "radmu", "radru", "radrj", "slipstrmh", "arabfgtu", "arabfgtj", "orunnersu", "orunnersj"];

/// build_roms.py's VALIDATED_CLONES: validating a regional version = one line here (its name) and in build_roms.py, plus the SHA-256
/// of its tested images pinned in build_roms.py (and regenerated into sets_050.rs).
pub const VALIDATED_CLONES: &[&str] = &[
    "orunnersu", // v0.5.0 2026-12-24
    "orunnersj", // v0.5.0 2026-12-25
    "jparkj",    // v0.5.0 2026-12-25
    "slipstrmh", // v0.5.0 2026-12-25
    "arabfgtu",  // v0.5.0 2026-12-25
    "jparkja",   // v0.5.0 2026-12-25
    "arabfgtj",  // v0.5.0 2026-12-25
    "jparkjc",   // v0.5.0 2026-12-25
    "radmu",     // v0.5.0 2026-12-25 (factory-EEPROM seat matrix)
    "radru",     // v0.5.0 2026-12-25 (factory-EEPROM seat matrix)
    "radrj",     // v0.5.0 2026-12-25 (factory-EEPROM seat matrix)
];

/// build_roms.py's GATED_GAMES: games whose parent set is not yet validated in this release, refused like a gated regional
/// version (even when complete); they are coming in a later release. Enabling one = removing it here and in build_roms.py.
pub const GATED_GAMES: [&str; 0] = []; // none in this release (Jurassic Park validated for v0.5.0)

/// Whether the plugin writes the images of set `id`, given the validated sets (`validated`; normally VALIDATED_CLONES).
pub fn validated_in(id: &str, validated: &[&str]) -> bool {
    (!GATED_CLONES.contains(&id) && !GATED_GAMES.contains(&id)) || validated.contains(&id)
}

/// An extra image of a set: its main image with byte edits (build_roms.py's GAMES[set]["variants"]), written, checked and replaced
/// together with the set's four images as `<set>_<kind>.bin`.
#[derive(Debug)]
pub struct Variant {
    pub kind: &'static str,
    pub title: &'static str,
    /// (offset in the main image, bytes in hex)
    pub patches: Vec<(usize, &'static str)>,
    pub sha256: &'static str,
}

// SegaSonic The Hedgehog (Japan, rev. C), English restoration: RECONSTRUCTIONS, not dumps of an international release. Rev. C's
// program ROM holds finished but unused English dialogue graphics and Western ("SatAM") Robotnik graphics; these edits point the
// game's own tables and code at them. The findings are Ryou's, published on SUDDEN DESU ("Segasonic the Hedgehog - Debug Tools
// and So Much More", 2020-11-06, https://sudden-desu.net/entry/segasonic-the-hedgehog-stage-select-and-debug-tools/): the edits are the values of
// the article's "English Patch" and "Robotnik Patch" MAME cheats, applied as MAME applies them to the program region
// (little-endian), with one correction: Ray's caged line (message box kind 0x1A, record [sprite, palette, width, height] at
// 0x957EA) gets its width and height at 0x957EE / 0x957F0 like Sonic's and Mighty's (the cheat writes 0x957EF / 0x957F1, which
// leaves Ray's line unreadable). The main image is MAME's program region (same
// SHA-256), so the offsets are MAME's. Same tables as build_roms.py (checked by tests/reference.rs).
const SONIC_EN: [(usize, &str); 8] = [
    (0x85DF5, "5000"), (0x95762, "589f008830012000"), (0x95772, "909f200a30011800909f200a30011800f89f700a7800"),
    (0x95792, "289f008830012000"), (0x9579C, "0088"), (0x957A0, "3800489f008830013800"),
    (0x957BA, "709f008830012000809f008830012000b8a1008830012000789f008830012000709f00883001"),
    (0x957EA, "289f008830012000289f008830012000"),
];
const SONIC_EN_EGGMAN: (usize, &str) = (0x9579A, "309f");
const SONIC_EN_ROBOTNIK: (usize, &str) = (0x9579A, "409f");
const SONIC_ROBOTNIK: [(usize, &str); 41] = [
    (0x0235F, "f0af"), (0x02366, "508b"), (0x12B46, "908b"),
    (0x12C35, "28b130b138b198b1a0b1a8b1b0b1b8b1c0b1c8b1d0b1d8b1e0b1e8b1f0b1"), (0x14057, "00b0"), (0x1405E, "1092"),
    (0x1426D, "00b008b010b018b020b028b030b038b040b000b048b050b058b060b068b070b078b080b0"), (0x1BE67, "a52a1700"),
    (0x1D302, "5898"), (0x1D731, "98af"), (0x1D738, "a012"), (0x1D959, "98af"), (0x1D95D, "a0af"), (0x1D961, "a8af"),
    (0x1D965, "b0af"), (0x1D969, "b0af"), (0x1DA6E, "0001"), (0x1DA75, "90af"), (0x1DA7C, "9012"), (0x95C18, "5e231700"),
    (0x96197, "88b0"), (0x9619E, "700b"), (0x961B1, "b3"), (0x9624C, "88b0"), (0x96253, "700b"), (0x96266, "b3"),
    (0x9635E, "88b0"), (0x96367, "700b"), (0x9637A, "b3"), (0x963D0, "88b0"), (0x963DD, "c0b0"), (0x9649A, "88b0"),
    (0x964A4, "700b"), (0x96C21, "f0b0800b"), (0x96C2D, "f8b0800b"), (0x96C39, "00b1800b"), (0x96C45, "08b1800b"),
    (0x96C51, "10b1800b"), (0x96C5D, "18b1800b"), (0x96C69, "20b1800b"), (0x96CB1, "d09f"),
];

/// The extra images of set `id` (build_roms.py's GAMES[id]["variants"], same order).
pub fn variants(id: &str) -> Vec<Variant> {
    if id != "sonic" {
        return Vec::new();
    }
    let en = |line: (usize, &'static str)| SONIC_EN.iter().copied().chain([line]).collect::<Vec<_>>();
    vec![
        Variant {
            kind: "en_main",
            title: "SegaSonic the Hedgehog (English Restoration)",
            patches: en(SONIC_EN_EGGMAN),
            sha256: "ac8dad206f08bcadf39f40305d00e444561ba4a4a8972b9c3d3b36fd55677c56",
        },
        Variant {
            kind: "enr_main",
            title: "SegaSonic the Hedgehog (English Restoration, SatAM Robotnik)",
            patches: en(SONIC_EN_ROBOTNIK).into_iter().chain(SONIC_ROBOTNIK).collect(),
            sha256: "722008c99f7054a70688d1d5e29a1ca9a943dcf0b731f80bc2526ca1ec8d48da",
        },
    ]
}

/// build_roms.py's GAMES[id]["protected"]: the main-image bytes no edit may touch (SegaSonic: the stage order table the core's
/// level-load responder reads).
pub fn protected(id: &str) -> Option<(usize, usize)> {
    (id == "sonic").then_some((0x2638, 0x2678))
}

/// build_roms.py's patch_main(): `main` (which must have the set's tested SHA-256 `main_sha`) with `patches` applied. Refused: an
/// empty patch, one past the end, two that overlap, or one in the protected window.
pub fn patch_main(id: &str, main_sha: Option<&str>, main: &[u8], patches: &[(usize, &str)]) -> Result<Vec<u8>, String> {
    if main_sha != Some(sha256_hex(main).as_str()) {
        return Err("the main image it is made from is not the tested one".into());
    }
    let mut b = main.to_vec();
    let mut seen = HashSet::new();
    let (lo, hi) = protected(id).unwrap_or((0, 0));
    for &(off, hx) in patches {
        let data = hex(hx).ok_or_else(|| format!("patch at {off:#x}: not hex"))?;
        let end = off.checked_add(data.len()).filter(|&e| e <= b.len());
        let span: Vec<usize> = end.map(|e| (off..e).collect()).unwrap_or_default();
        if data.is_empty() || end.is_none() || span.iter().any(|a| seen.contains(a) || (lo..hi).contains(a)) {
            return Err(format!("patch at {off:#x}: empty, out of range, overlapping another or in the protected window"));
        }
        seen.extend(span);
        b[off..off + data.len()].copy_from_slice(&data);
    }
    Ok(b)
}

fn hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

/// One step of an image layout, as in build_roms.py: a whole part; MRA-style interleaving of parts into words of `width` bits (in a
/// map, the digit at position i from the RIGHT is the part's byte (digit - 1) that goes to output byte i, 0 = none); `n` bytes
/// of one value; or a 64 KiB part through v25_descramble() (Arabian Fight's V25 program, build_roms.py's step "v25").
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Part(u32),
    Inter(u32, Vec<(u32, &'static str)>),
    Fill(usize, u8),
    V25(u32),
}

#[derive(Clone, Debug)]
pub struct Image {
    pub kind: &'static str,
    pub steps: Vec<Step>,
    pub size: usize,
    /// the SHA-256 of the image tested on hardware; None for a set not yet tested (built from the MAME set definition alone)
    pub sha256: Option<&'static str>,
}

#[derive(Debug)]
pub struct Game {
    pub id: &'static str,
    pub title: &'static str,
    pub sets: String,
    /// build_roms.py's "untested": no image of this set has a hardware-tested SHA-256
    pub untested: bool,
    /// (crc32, MAME name, size), in build_roms.py's order
    pub parts: Vec<(u32, &'static str, usize)>,
    /// in ORDER
    pub images: Vec<Image>,
    /// build_roms.py's "eeprom": (crc32, MAME name, sha256) of the set's factory EEPROM dump in MAME's set and the SHA-256 of the
    /// `<set>_eeprom.bin` made from it (word order swapped), tested on hardware; None for a set without one
    pub eeprom: Option<(u32, &'static str, &'static str)>,
}

pub const ORDER: [&str; 4] = ["main", "tiles", "sprites", "sound"];

fn rep(s: Step, n: usize) -> Vec<Step> {
    vec![s; n]
}

fn cat(v: Vec<Vec<Step>>) -> Vec<Step> {
    v.into_iter().flatten().collect()
}

fn inter(width: u32, m: &[(u32, &'static str)]) -> Step {
    Step::Inter(width, m.to_vec())
}

fn img(kind: &'static str, steps: Vec<Step>, size: usize, sha256: Option<&'static str>) -> Image {
    Image { kind, steps, size, sha256 }
}

/// build_roms.py's _clone(): a regional set = the parent's layout with its program ROM parts replaced (`swap` = (parent crc, crc,
/// MAME name)); its tile, sprite and sound images are the parent's; `main_sha` = the SHA-256 of its main image tested on hardware.
fn clone(p: &Game, id: &'static str, title: &'static str, swap: &[(u32, u32, &'static str)], main_sha: &'static str) -> Game {
    let sub = |c: u32| swap.iter().find(|s| s.0 == c).map(|s| s.1).unwrap_or(c);
    let parts = p
        .parts
        .iter()
        .map(|&(c, n, sz)| match swap.iter().find(|s| s.0 == c) {
            Some(&(_, nc, nn)) => (nc, nn, sz),
            None => (c, n, sz),
        })
        .collect();
    let images = p
        .images
        .iter()
        .map(|i| {
            if i.kind != "main" {
                return i.clone();
            }
            let steps = i
                .steps
                .iter()
                .map(|st| match st {
                    Step::Part(c) => Step::Part(sub(*c)),
                    Step::Inter(w, m) => Step::Inter(*w, m.iter().map(|&(c, mm)| (sub(c), mm)).collect()),
                    Step::Fill(n, b) => Step::Fill(*n, *b),
                    Step::V25(c) => Step::V25(sub(*c)),
                })
                .collect();
            Image { kind: i.kind, steps, size: i.size, sha256: Some(main_sha) }
        })
        .collect();
    Game { id, title, sets: format!("{id} (a split set also needs its parent)"), untested: false, parts, images, eeprom: None }
}

/// Every set of build_roms.py's GAMES table, in its order (checked against it by tests/reference.rs), gated ones included.
pub fn all_games() -> Vec<Game> {
    use Step::{Fill, Part};
    let ga2u = Game {
        id: "ga2u",
        title: "Golden Axe: The Revenge of Death Adder (US, Rev A)",
        sets: "ga2u (a split set also needs its parent ga2)".into(),
        untested: false,
        eeprom: None,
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
            img(
                "main",
                cat(vec![rep(Part(0x87182FEA), 4), rep(Part(0xAB787CF4), 4), rep(inter(16, &[(0x7293D5C3, "01"), (0x0DA61782, "10")]), 2)]),
                0x200000,
                Some("72b2bbc22b3df2d15f9fca9626e0e6cf2c34f79c5a4d15f0718938bedcec2dfa"),
            ),
            img(
                "tiles",
                vec![inter(16, &[(0x75050D4A, "01"), (0xB53E62F4, "10")])],
                0x400000,
                Some("55f80c6e7675826dbb74e470e319672ab46fed98839ad6fd6a2377da8a0242d5"),
            ),
            img(
                "sprites",
                vec![
                    inter(64, &[(0x152C716C, "00000021"), (0xFDB1A534, "00002100"), (0x33BD1C15, "00210000"), (0xE42684AA, "21000000")]),
                    inter(64, &[(0x15FD0026, "00000021"), (0x96F96613, "00002100"), (0x39B2AC9E, "00210000"), (0x298FCA50, "21000000")]),
                ],
                0x1000000,
                Some("b21be8a2f47aab2f3a253ea68a96478e5bb43dec8715cd8ce4b3ed52836ca35b"),
            ),
            img(
                "sound",
                cat(vec![rep(Part(0x4781D4CB), 16), vec![Part(0xFD4D4B86), Part(0x24D40333), Part(0xA89B0E90)]]),
                0x400000,
                Some("b19dffa4b9376952df5f10f59f40958fb58a2aa05238438b4933607b634b4268"),
            ),
        ],
    };
    let spidman = Game {
        id: "spidman",
        title: "Spider-Man: The Videogame (World)",
        sets: "spidman".into(),
        untested: false,
        eeprom: None,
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
            img(
                "main",
                cat(vec![rep(Part(0xD900219C), 4), rep(Part(0x64379DC6), 4), rep(inter(16, &[(0x8A746C42, "01"), (0x3C8148F7, "10")]), 4)]),
                0x200000,
                Some("a0211f216c7380e6a40580745625eaea06cad2ff033fd7a02704074d719d6db9"),
            ),
            img(
                "tiles",
                vec![inter(32, &[(0x490F95A1, "0001"), (0x38570582, "0010"), (0xA144162D, "0100"), (0x3188B636, "1000")])],
                0x400000,
                Some("768d4fe9e2e57df3912d8950d979a8e74b724f1db38f6bec798993888733f5dd"),
            ),
            img(
                "sprites",
                vec![inter(
                    64,
                    &[
                        (0xCE59231B, "00000001"), (0x2745C84C, "00000010"), (0x29CB9450, "00000100"), (0x9D8CBD31, "00001000"),
                        (0x29591F50, "00010000"), (0xFA86B794, "00100000"), (0x52899269, "01000000"), (0x41F71443, "10000000"),
                    ],
                )],
                0x800000,
                Some("72746d1c815e81fd1d3ab62605fa3250e395cedc1d2647ac3d47a2821ce7adeb"),
            ),
            img(
                "sound",
                cat(vec![rep(Part(0x25AEFAD6), 4), rep(Part(0x760542D4), 2), rep(Part(0xC863A91C), 2), rep(Part(0xEA20979E), 2)]),
                0x400000,
                Some("e9ab7793764fad5fa03a17b7801a2cd415b516cb6ad4db0f91df1e2c048536dc"),
            ),
        ],
    };
    let sonic = Game {
        id: "sonic",
        title: "SegaSonic The Hedgehog (Japan, rev. C)",
        sets: "sonic".into(),
        untested: false,
        eeprom: None,
        parts: vec![
            (0x25E3C27E, "epr-15787c.ic17", 0x20000), (0xEFE9524C, "epr-15786c.ic8", 0x20000),
            (0x65B06C25, "epr-15781c.ic18", 0x40000), (0x2DB66FD2, "epr-15780c.ic9", 0x40000),
            (0x0FE7422E, "epr-15785.ic36", 0x40000), (0x42F06714, "mpr-15784.ic35", 0x100000),
            (0xE4220EEA, "mpr-15783.ic34", 0x100000), (0xCF56B5A0, "mpr-15782.ic33", 0x100000),
            (0x4378F12B, "mpr-15789.ic14", 0x100000), (0xA6ED5D7A, "mpr-15788.ic5", 0x100000),
            (0xC69D51B1, "mpr-15790.ic32", 0x200000), (0x1006BB67, "mpr-15792.ic30", 0x200000),
            (0x8672B480, "mpr-15794.ic28", 0x200000), (0x95B8011C, "mpr-15796.ic26", 0x200000),
            (0x42217066, "mpr-15791.ic31", 0x100000), (0x75BAFE55, "mpr-15793.ic29", 0x100000),
            (0x7F3DAD30, "mpr-15795.ic27", 0x100000), (0x013C6CAB, "mpr-15797.ic25", 0x100000),
        ],
        images: vec![
            img(
                "main",
                cat(vec![rep(Part(0x25E3C27E), 4), rep(Part(0xEFE9524C), 4), rep(inter(16, &[(0x65B06C25, "01"), (0x2DB66FD2, "10")]), 2)]),
                0x200000,
                Some("80de6ab3f66e400f207d2cf120b364ae9b9469eead3c774e674b71861498ff60"),
            ),
            img(
                "tiles",
                vec![inter(16, &[(0x4378F12B, "01"), (0xA6ED5D7A, "10")]), Fill(0x200000, 0xFF)],
                0x400000,
                Some("2c743d749f47298014b66ad755f2a07acd07c2789f8cb1b61b65655ed1fab9ef"),
            ),
            img(
                "sprites",
                vec![
                    inter(64, &[(0xC69D51B1, "00000021"), (0x1006BB67, "00002100"), (0x8672B480, "00210000"), (0x95B8011C, "21000000")]),
                    inter(64, &[(0x42217066, "00000021"), (0x75BAFE55, "00002100"), (0x7F3DAD30, "00210000"), (0x013C6CAB, "21000000")]),
                    Fill(0x400000, 0xFF),
                ],
                0x1000000,
                Some("c98f4d6afb292919f7fcbac1682829a19a6c40ebd4219e620c6db713348cda4d"),
            ),
            img(
                "sound",
                cat(vec![rep(Part(0x0FE7422E), 4), vec![Part(0x42F06714), Part(0xE4220EEA), Part(0xCF56B5A0)]]),
                0x400000,
                Some("1c38973d757e0c1a1cc1efeef5a3fb366bd5b52f5e87c27b204cafbd4586d982"),
            ),
        ],
    };
    // The prototype (gated by INCLUDE_SONICP): every ROM but one differs; tile and sprite ROMs are byte-wide, 2 MB of tiles (the
    // image's upper half is filled FF, as in the retail set) and 8 MB of sprites. SHA-256 = the images tested on hardware (core 0.2.0).
    let sonicp = Game {
        id: "sonicp",
        title: "SegaSonic The Hedgehog (Japan, prototype)",
        sets: "sonicp".into(),
        untested: false,
        eeprom: None,
        parts: vec![
            (0xDA05DCBB, "sonpg0.bin", 0x20000), (0xC57DC5C5, "sonpg1.bin", 0x20000),
            (0xA7DA7546, "sonpd0.bin", 0x40000), (0xC30E4C70, "sonpd1.bin", 0x40000),
            (0x569C8D4B, "sonsnd0.bin", 0x40000), (0xF4FA5A21, "sonsnd1.bin", 0x100000),
            (0xE1BD45A5, "sonsnd2.bin", 0x100000), (0xCF56B5A0, "sonsnd3.bin", 0x100000),
            (0x445E31B9, "sonscl0.bin", 0x80000), (0x3D234181, "sonscl1.bin", 0x80000),
            (0xA5DE28B2, "sonscl2.bin", 0x80000), (0x7CE7554B, "sonscl3.bin", 0x80000),
            (0xCEEA18E3, "sonobj0.bin", 0x100000), (0x6BBC226B, "sonobj1.bin", 0x100000),
            (0xFCD5EF0E, "sonobj2.bin", 0x100000), (0xB99B42AB, "sonobj3.bin", 0x100000),
            (0xC7EC1456, "sonobj4.bin", 0x100000), (0xBD5DA27F, "sonobj5.bin", 0x100000),
            (0x313C92D1, "sonobj6.bin", 0x100000), (0x3784C507, "sonobj7.bin", 0x100000),
        ],
        images: vec![
            img(
                "main",
                cat(vec![rep(Part(0xDA05DCBB), 4), rep(Part(0xC57DC5C5), 4), rep(inter(16, &[(0xA7DA7546, "01"), (0xC30E4C70, "10")]), 2)]),
                0x200000,
                Some("e8f35ebe3c8934185d303ffca86a35bf5b90ba324365ba8837c7172b8ce262e3"),
            ),
            img(
                "tiles",
                vec![inter(32, &[(0x445E31B9, "0001"), (0xA5DE28B2, "0010"), (0x3D234181, "0100"), (0x7CE7554B, "1000")]), Fill(0x200000, 0xFF)],
                0x400000,
                Some("04aa47d8f4cbb5868220cd8039d2a6ee6fbc437d2b3d1822f6fd8ff1bd9ab1ec"),
            ),
            img(
                "sprites",
                vec![inter(
                    64,
                    &[
                        (0xCEEA18E3, "00000001"), (0x6BBC226B, "00000010"), (0xFCD5EF0E, "00000100"), (0xB99B42AB, "00001000"),
                        (0xC7EC1456, "00010000"), (0xBD5DA27F, "00100000"), (0x313C92D1, "01000000"), (0x3784C507, "10000000"),
                    ],
                )],
                0x800000,
                Some("4dd0d687ae4d70cb1ca361d28760b26296bc1fa125438d3f40cc2e25a67f5de9"),
            ),
            img("sound", cat(vec![rep(Part(0x569C8D4B), 4), vec![Part(0xF4FA5A21), Part(0xE1BD45A5), Part(0xCF56B5A0)]]), 0x400000, Some("e2b3f6ec21ab9a6c1ae16e5a7c6a0f89b4992ba1235bc3e146ebe5892907fc41")),
        ],
    };
    let ga2 = clone(
        &ga2u,
        "ga2",
        "Golden Axe: The Revenge of Death Adder (World, Rev B)",
        &[
            (0x87182FEA, 0xD9CD8885, "epr-14961b.ic17"), (0xAB787CF4, 0x0BE324A3, "epr-14958b.ic8"),
            (0x7293D5C3, 0xC477A9FD, "epr-15148b.ic18"), (0x0DA61782, 0x1BB676EA, "epr-15147b.ic9"),
        ],
        "871d43dff2276de15b920452c37fd87312dbe285e3d6db7c15a340593e39c2e9",
    );
    let ga2j = clone(
        &ga2u,
        "ga2j",
        "Golden Axe: The Revenge of Death Adder (Japan)",
        &[
            (0x87182FEA, 0xF1929177, "epr-14959.ic17"), (0xAB787CF4, 0xEACAFE94, "epr-14946.ic8"),
            (0x7293D5C3, 0x0FFB8203, "epr-14941.ic18"), (0x0DA61782, 0x3B5B3084, "epr-14940.ic9"),
        ],
        "48dc1f01b28b3c79fad8c3c2c011777217804a19292cf59650484076ea6438c2",
    );
    let spidmanu = clone(
        &spidman,
        "spidmanu",
        "Spider-Man: The Videogame (US, Rev A)",
        &[(0xD900219C, 0x7F1BD28F, "epr-14303a.ic13"), (0x64379DC6, 0xD954C40A, "epr-14302a.ic7")],
        "eff4e531e2b8ac02a9299710ddcc9efd81c1984ae5abae319316f842b7c7d874",
    );
    let spidmanj = clone(
        &spidman,
        "spidmanj",
        "Spider-Man: The Videogame (Japan)",
        &[(0xD900219C, 0x403CCDC9, "epr-14287.ic13"), (0x64379DC6, 0x5C2B4E2C, "epr-14286.ic7")],
        "1e891489743ce5613ee3d9347656a369d32082f538b25e314b774d599f216385",
    );
    let alien3 = alien3_set(
        "alien3",
        "Alien3: The Gun (World)",
        "alien3",
        (0xAC4591AA, "epr-15943.ic17"),
        (0xA1E1D0EC, "epr-15942.ic8"),
        (0x91B55BD0, "epr-15859a.ic36"),
        "e68fa35023c79654682f58db673d7bd3066d4048221f937abbd44af0d40f549a",
        "529bfdb413ffd0c8642fd3933956a0b9db059f4c4674d61ddf1a67f074b899f8",
    );
    let alien3u = alien3_set(
        "alien3u",
        "Alien3: The Gun (US, Rev A)",
        "alien3u (a split set also needs its parent alien3)",
        (0xBF8C257F, "epr-15941.ic17"),
        (0x8840B51E, "epr-15940a.ic8"),
        (0x91B55BD0, "epr-15859a.ic36"),
        "ba748302dfd40dfb956478e04d8e63aa2fc7563479272b8cfbb742c824da5109",
        "529bfdb413ffd0c8642fd3933956a0b9db059f4c4674d61ddf1a67f074b899f8",
    );
    let alien3j = alien3_set(
        "alien3j",
        "Alien3: The Gun (Japan)",
        "alien3j (a split set also needs its parent alien3)",
        (0xE970603F, "epr-15861.ic17"),
        (0x9AF0D996, "epr-15860.ic8"),
        (0x7EEDA800, "epr-15859.ic36"),
        "7148a2e461ca3d5aee691dcf06c45d0a1c483e6a80200b5e377be331de73d502",
        "0f343be337a89188c8d8f1f2514beae4072bbc4769af9872aed0fa101099e9b5",
    );
    let mut v = vec![ga2u, spidman, sonic, sonicp, ga2, ga2j, spidmanu, spidmanj];
    v.extend(sets_040());
    v.extend([alien3, alien3u, alien3j]);
    v.extend(sets_050());
    v
}

// The sets added in 0.4.0 (generated from build_roms.py by tools/gen_sets.py).
include!("sets_040.rs");
// The sets added in 0.5.0 (generated from build_roms.py by tools/gen_sets.py --group 050).
include!("sets_050.rs");

/// build_roms.py's GAMES[id]["own"]: the parts that name a set when it is incomplete, for a set none of whose parts is its alone
/// (jparkj: its program EPROM is jparkjc's too; its own part is the one it does not share with its parent jpark).
pub fn own_override(id: &str) -> Option<&'static [u32]> {
    (id == "jparkj").then_some(&[0x1E03DBFE][..])
}

/// build_roms.py's GAMES[id]["eeprom_missing"]: what the note says when the set's factory EEPROM dump is not found (None: the
/// Alien3 text, about the guns).
pub fn eeprom_missing(id: &str) -> Option<&'static str> {
    matches!(id, "radm" | "radmu" | "radr" | "radru" | "radrj")
        .then_some("a new installation then starts like a board with an erased EEPROM (check the settings in the operator menu)")
}

/// build_roms.py's v25_descramble(): Arabian Fight's V25 protection program as the core reads it, MAME segas32.cpp's address
/// descramble of the 64 KiB ROM, out[dst] = raw[bitswap(dst, 14,11,15,12,13,4,3,7,5,10,2,8,9,6,1,0)]; the opcodes stay encrypted.
pub fn v25_descramble(raw: &[u8]) -> Result<Vec<u8>, String> {
    const ORDER: [u32; 16] = [14, 11, 15, 12, 13, 4, 3, 7, 5, 10, 2, 8, 9, 6, 1, 0]; // source bit for destination bits 15 .. 0
    if raw.len() != 0x10000 {
        return Err("the V25 program must be 64 KiB".into());
    }
    Ok((0..0x10000usize)
        .map(|d| raw[ORDER.iter().enumerate().fold(0usize, |a, (k, &b)| a | (((d >> b) & 1) << (15 - k)))])
        .collect())
}

/// build_roms.py's _alien3(): Alien3: The Gun (MAME segas32.cpp ROM_START alien3 / alien3u / alien3j): two 256 KiB program EPROMs
/// each loaded twice, the 1 MiB data pair byte-interleaved; sound program loaded four times, then three 1 MiB sample ROMs; tiles /
/// sprites as Golden Axe. `ic17` / `ic8` / `ic36` = (crc, MAME name) of the set's own program and sound-program EPROMs; `main_sha` /
/// `sound_sha` = the SHA-256 of the set's main / sound image tested on hardware; tiles and sprites are the same in all three sets.
/// Every set has the same factory EEPROM (MAME's ROM_REGION16_BE "mainpcb:eeprom" dump).
#[allow(clippy::too_many_arguments)]
fn alien3_set(
    id: &'static str,
    title: &'static str,
    sets: &'static str,
    ic17: (u32, &'static str),
    ic8: (u32, &'static str),
    ic36: (u32, &'static str),
    main_sha: &'static str,
    sound_sha: &'static str,
) -> Game {
    use Step::Part;
    let shared = [
        (0xA6FADABE, "mpr-15855.ic18", 0x80000), (0xD1AEC392, "mpr-15854.ic9", 0x80000),
        (0x2EB64C10, "mpr-15858.ic35", 0x100000), (0x915C56DF, "mpr-15857.ic34", 0x100000), (0xA5EF4F1F, "mpr-15856.ic24", 0x100000),
        (0x9D36B645, "mpr-15863.ic14", 0x200000), (0x9E277D25, "mpr-15862.ic5", 0x200000),
        (0x58207157, "mpr-15864.ic32", 0x200000), (0x9C53732C, "mpr-15866.ic30", 0x200000),
        (0x62D556E8, "mpr-15868.ic28", 0x200000), (0xD31C0400, "mpr-15870.ic26", 0x200000),
        (0xDD64F87B, "mpr-15865.ic31", 0x200000), (0x8CF9CB11, "mpr-15867.ic29", 0x200000),
        (0xDD4B137F, "mpr-15869.ic27", 0x200000), (0x58EB10AE, "mpr-15871.ic25", 0x200000),
    ];
    let mut parts = vec![(ic17.0, ic17.1, 0x40000), (ic8.0, ic8.1, 0x40000), (ic36.0, ic36.1, 0x40000)];
    parts.extend(shared);
    Game {
        id,
        title,
        sets: sets.into(),
        untested: false,
        eeprom: Some((0x6E1D9DF3, "93c45_eeprom.ic76", "f00aca084db796c1490d86151ac835bbbc9270eb6102c71af5bbaf50de55f901")),
        parts,
        images: vec![
            img(
                "main",
                cat(vec![rep(Part(ic17.0), 2), rep(Part(ic8.0), 2), vec![inter(16, &[(0xA6FADABE, "01"), (0xD1AEC392, "10")])]]),
                0x200000,
                Some(main_sha),
            ),
            img(
                "tiles",
                vec![inter(16, &[(0x9D36B645, "01"), (0x9E277D25, "10")])],
                0x400000,
                Some("3dd8379d78f0e71d6ccc9c8720859a76e1f5121a87b2a836a24dc49cf484fb99"),
            ),
            img(
                "sprites",
                vec![
                    inter(64, &[(0x58207157, "00000021"), (0x9C53732C, "00002100"), (0x62D556E8, "00210000"), (0xD31C0400, "21000000")]),
                    inter(64, &[(0xDD64F87B, "00000021"), (0x8CF9CB11, "00002100"), (0xDD4B137F, "00210000"), (0x58EB10AE, "21000000")]),
                ],
                0x1000000,
                Some("80eca287d0b327f5bcc80aebbfd8baf14c1fe767bf724617295a766e6f47953e"),
            ),
            img(
                "sound",
                cat(vec![rep(Part(ic36.0), 4), vec![Part(0x2EB64C10), Part(0x915C56DF), Part(0xA5EF4F1F)]]),
                0x400000,
                Some(sound_sha),
            ),
        ],
    }
}

/// The sets the plugin builds: all_games() without the gated ones (see INCLUDE_SONICP).
pub fn games() -> Vec<Game> {
    all_games().into_iter().filter(|g| included(g.id)).collect()
}

/// build_roms.py's "own" parts of a set: those no other set of the whole table (gated sets included) uses. A set none of whose own
/// parts was supplied is skipped quietly (the user gave at most parts it shares with another set).
pub fn own_parts(g: &Game, all: &[Game]) -> Vec<u32> {
    if let Some(o) = own_override(g.id) {
        return o.to_vec();
    }
    g.parts
        .iter()
        .map(|p| p.0)
        .filter(|c| !all.iter().any(|o| o.id != g.id && o.parts.iter().any(|q| q.0 == *c)))
        .collect()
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
            Step::Fill(n, v) => b.resize(b.len() + n, *v),
            Step::V25(c) => b.extend_from_slice(&v25_descramble(&found.get(c).ok_or("missing part")?.data)?),
        }
    }
    Ok(b)
}

pub struct Built {
    /// (file name, bytes, expected sha256), in ORDER, then the set's variants(); None if anything is missing or wrong. The expected SHA-256 is the
    /// hardware-tested one, or for an untested set the SHA-256 of the image just built (which every write is then checked against).
    pub images: Option<Vec<(String, Vec<u8>, String)>>,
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
        if b.len() != img.size || img.sha256.is_some_and(|t| t != sha) {
            wrong.push(format!("  {}_{}.bin: the finished image does not match the tested image (sha256 {sha})", g.id, img.kind));
        }
        imgs.push((format!("{}_{}.bin", g.id, img.kind), b, sha));
    }
    if wrong.is_empty() {
        let main_sha = g.images.iter().find(|i| i.kind == "main").and_then(|i| i.sha256);
        for v in variants(g.id) {
            match patch_main(g.id, main_sha, &imgs[0].1, &v.patches) {
                Ok(b) if sha256_hex(&b) == v.sha256 => imgs.push((format!("{}_{}.bin", g.id, v.kind), b, v.sha256.to_string())),
                Ok(b) => wrong.push(format!(
                    "  {}_{}.bin ({}): the finished image does not match the expected image (sha256 {})",
                    g.id, v.kind, v.title, sha256_hex(&b)
                )),
                Err(e) => wrong.push(format!("  {}_{}.bin ({}): {e}", g.id, v.kind, v.title)),
            }
        }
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

/// All file names this builder may ever write (the four images of every included set, its variant images and the factory EEPROM
/// file of each set that has one), and their temporary names.
pub fn output_names() -> Vec<String> {
    games()
        .iter()
        .flat_map(|g| {
            ORDER
                .iter()
                .map(move |k| format!("{}_{k}.bin", g.id))
                .chain(variants(g.id).into_iter().map(move |v| format!("{}_{}.bin", g.id, v.kind)))
                .chain(g.eeprom.map(|_| eeprom_name(g.id)))
        })
        .collect()
}

/// The size of the factory EEPROM dump (a 93C45: 64 words of 16 bits).
pub const EEPROM_SIZE: usize = 128;

/// The factory EEPROM file of set `id` (next to its images).
pub fn eeprom_name(id: &str) -> String {
    format!("{id}_eeprom.bin")
}

/// MAME's ROM_REGION16_BE dump -> the core's (MAME nvram) word order: the two bytes of every 16-bit word swapped.
pub fn swap_words(raw: &[u8]) -> Vec<u8> {
    raw.chunks(2).flat_map(|w| w.iter().rev().copied()).collect()
}

/// build_roms.py's EEPROM checks: the dump (`raw`, read from `source`) must be exactly EEPROM_SIZE bytes, and its word-swapped image
/// must match `sha` (the SHA-256 of the tested `name`). Returns the image to write.
pub fn eeprom_image(raw: &[u8], source: &str, name: &str, sha: &str) -> Result<Vec<u8>, String> {
    if raw.len() != EEPROM_SIZE {
        return Err(format!("{source}: {} bytes, expected {EEPROM_SIZE}", raw.len()));
    }
    let img = swap_words(raw);
    let h = sha256_hex(&img);
    if h != sha {
        return Err(format!("{name}: does not match the tested factory EEPROM image (sha256 {h})"));
    }
    Ok(img)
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
pub fn write_game(dir: &Path, images: &[(String, Vec<u8>, String)], replace: bool, crash: Crash) -> Result<Vec<String>, WriteError> {
    let mut todo = Vec::new();
    let mut clash = Vec::new();
    for (name, data, sha) in images {
        match state(dir, name, sha) {
            Ok(State::Identical) => {}
            Ok(State::Absent) => todo.push((name, data, sha.as_str())),
            Ok(State::Different) => {
                clash.push(name.clone());
                todo.push((name, data, sha.as_str()));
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
        // a regular leftover temporary file of ours is replaced; anything else at that name (a link, a folder) is left alone and the
        // write fails: the temporary file is created exclusively, so it never follows a link out of the folder
        if fs::symlink_metadata(&t).map(|m| m.file_type().is_file()).unwrap_or(false) {
            let _ = fs::remove_file(&t);
        }
        let f = fs::OpenOptions::new().write(true).create_new(true).open(&t);
        let mut f = match f {
            Ok(f) => f,
            Err(e) => {
                cleanup(&temps);
                return Err(WriteError::Failed { message: format!("{}: {e}", tmp_name(name)), written: vec![] });
            }
        };
        let res = (|| -> io::Result<()> {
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
