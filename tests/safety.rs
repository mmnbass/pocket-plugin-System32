// SPDX-License-Identifier: GPL-3.0-or-later
//! File safety on a fake SD card, with synthetic images (no ROM data): existing files, refusal, replacement, interrupted runs,
//! write failures, non-file targets, links, zip selection, unreadable zips, that nothing outside Assets/segas32/common changes, and
//! the factory EEPROM file of the Alien3 sets (written, absent dump, existing file kept or replaced, wrong size or hash, Saves/).
mod common;
use plugin::flow::{self, Pending, Reply, ASK_REPLACE, COMMON, KEEP, REPLACE};
use plugin::rom::{self, Crash, State, WriteError};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;

const NAMES: [&str; 4] = ["ga2u_main.bin", "ga2u_tiles.bin", "ga2u_sprites.bin", "ga2u_sound.bin"];

fn images(seed: u64) -> Vec<(String, Vec<u8>, String)> {
    NAMES
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let d = common::bytes(seed * 10 + i as u64, 4096 + i * 1000);
            let sha = rom::sha256_hex(&d);
            (n.to_string(), d, sha)
        })
        .collect()
}

/// Every file under `root` (path -> contents; links as "-> target").
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, p: &Path, m: &mut BTreeMap<String, Vec<u8>>) {
        for e in fs::read_dir(p).unwrap() {
            let e = e.unwrap();
            let q = e.path();
            let k = q.strip_prefix(base).unwrap().to_string_lossy().to_string();
            let ft = fs::symlink_metadata(&q).unwrap().file_type();
            if ft.is_symlink() {
                m.insert(k, format!("-> {}", fs::read_link(&q).unwrap().display()).into_bytes());
            } else if ft.is_dir() {
                m.insert(k.clone() + "/", vec![]);
                walk(base, &q, m);
            } else {
                m.insert(k, fs::read(&q).unwrap());
            }
        }
    }
    let mut m = BTreeMap::new();
    walk(root, root, &mut m);
    m
}

fn no_tmps(dir: &Path) -> bool {
    fs::read_dir(dir).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().ends_with(".tmp"))
}

#[test]
fn writes_absent_files_and_leaves_identical_ones_alone() {
    let d = common::workdir("w1");
    let imgs = images(1);
    assert_eq!(rom::write_game(&d, &imgs, false, Crash::None).unwrap().len(), 4);
    for (n, data, sha) in &imgs {
        assert_eq!(&fs::read(d.join(n)).unwrap(), data);
        assert_eq!(rom::state(&d, n, sha).unwrap(), State::Identical);
    }
    let before = tree(&d);
    assert!(rom::write_game(&d, &imgs, false, Crash::None).unwrap().is_empty(), "identical files must not be rewritten");
    assert_eq!(tree(&d), before);
    assert!(no_tmps(&d));
}

#[test]
fn never_silently_overwrites_a_different_file() {
    let d = common::workdir("w2");
    fs::write(d.join("ga2u_tiles.bin"), b"user's own file").unwrap();
    let imgs = images(2);
    match rom::write_game(&d, &imgs, false, Crash::None) {
        Err(WriteError::Refused(c)) => assert_eq!(c, vec!["ga2u_tiles.bin".to_string()]),
        r => panic!("expected Refused, got {r:?}"),
    }
    assert_eq!(fs::read(d.join("ga2u_tiles.bin")).unwrap(), b"user's own file");
    assert!(!d.join("ga2u_main.bin").exists(), "nothing at all is written for the game when a file would be replaced");
    assert!(no_tmps(&d));
    rom::write_game(&d, &imgs, true, Crash::None).unwrap();
    assert_eq!(fs::read(d.join("ga2u_tiles.bin")).unwrap(), imgs[1].1, "replaced only when allowed");
}

#[test]
fn interrupted_runs_never_leave_a_partial_final_file_and_recover() {
    let points: Vec<Crash> = (0..=4).map(Crash::AfterTemps).chain((0..4).map(Crash::AfterRenames)).collect();
    for crash in points {
        let d = common::workdir("crash");
        fs::write(d.join("ga2u_sprites.bin"), b"old").unwrap();
        let imgs = images(3);
        assert!(matches!(rom::write_game(&d, &imgs, true, crash), Err(WriteError::Crashed)));
        for (n, data, _) in &imgs {
            let p = d.join(n);
            let ok = match fs::read(&p) {
                Err(_) => n != "ga2u_sprites.bin",          // still absent, as before the run
                Ok(b) => &b == data || (n == "ga2u_sprites.bin" && b == b"old"),
            };
            assert!(ok, "{crash:?}: {n} is neither its previous contents nor the complete verified image");
        }
        // the next run: stale temporary files removed, then everything written and verified
        let removed = rom::remove_stale_tmps(&d);
        assert!(no_tmps(&d), "{crash:?}: temporary files left after clean-up: {removed:?}");
        rom::write_game(&d, &imgs, true, Crash::None).unwrap();
        for (n, data, _) in &imgs {
            assert_eq!(&fs::read(d.join(n)).unwrap(), data, "{crash:?}: {n} after recovery");
        }
        assert!(no_tmps(&d));
    }
}

#[test]
fn write_failure_is_reported_and_changes_nothing() {
    let d = common::workdir("ro");
    fs::write(d.join("ga2u_main.bin"), b"old").unwrap();
    fs::set_permissions(&d, fs::Permissions::from_mode(0o555)).unwrap();
    let r = rom::write_game(&d, &images(4), true, Crash::None);
    fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
    match r {
        Err(WriteError::Failed { written, .. }) => assert!(written.is_empty()),
        r => panic!("expected Failed, got {r:?}"),
    }
    assert_eq!(fs::read(d.join("ga2u_main.bin")).unwrap(), b"old");
    assert!(no_tmps(&d));
}

#[test]
fn a_failure_after_some_temporary_files_removes_them_and_changes_nothing() {
    let d = common::workdir("midfail");
    fs::write(d.join("ga2u_main.bin"), b"old").unwrap();
    fs::create_dir(d.join("ga2u_sprites.bin.tmp")).unwrap(); // the third temporary file cannot be created
    let r = rom::write_game(&d, &images(9), true, Crash::None);
    assert!(matches!(r, Err(WriteError::Failed { ref written, .. }) if written.is_empty()), "{r:?}");
    assert!(!d.join("ga2u_main.bin.tmp").exists() && !d.join("ga2u_tiles.bin.tmp").exists(), "temporary files left behind");
    assert_eq!(fs::read(d.join("ga2u_main.bin")).unwrap(), b"old");
    assert!(!d.join("ga2u_tiles.bin").exists() && d.join("ga2u_sprites.bin.tmp").is_dir());
}

#[test]
fn non_file_targets_and_links_are_never_touched() {
    let d = common::workdir("nf");
    let outside = common::workdir("outside");
    fs::write(outside.join("precious.bin"), b"keep me").unwrap();
    fs::create_dir(d.join("ga2u_main.bin")).unwrap();
    symlink(outside.join("precious.bin"), d.join("ga2u_tiles.bin")).unwrap();
    let imgs = images(5);
    assert!(rom::state(&d, "ga2u_main.bin", &imgs[0].2).is_err());
    assert!(rom::state(&d, "ga2u_tiles.bin", &imgs[1].2).is_err());
    assert!(matches!(rom::write_game(&d, &imgs, true, Crash::None), Err(WriteError::Failed { .. })));
    assert!(d.join("ga2u_main.bin").is_dir());
    assert!(fs::symlink_metadata(d.join("ga2u_tiles.bin")).unwrap().file_type().is_symlink());
    assert_eq!(fs::read(outside.join("precious.bin")).unwrap(), b"keep me");
    // a link named like a stale temporary file is not removed either
    symlink(outside.join("precious.bin"), d.join("ga2u_sound.bin.tmp")).unwrap();
    rom::remove_stale_tmps(&d);
    assert!(fs::symlink_metadata(d.join("ga2u_sound.bin.tmp")).is_ok());
    assert_eq!(fs::read(outside.join("precious.bin")).unwrap(), b"keep me");
}

#[test]
fn only_plain_zip_files_in_the_folder_are_read() {
    let d = common::workdir("zips");
    for n in ["b.zip", "A.ZIP", "._b.zip", ".hidden.zip", "notes.txt", "ga2u_main.bin"] {
        fs::write(d.join(n), b"x").unwrap();
    }
    fs::create_dir(d.join("c.zip")).unwrap();
    fs::create_dir(d.join("sub")).unwrap();
    fs::write(d.join("sub/inner.zip"), b"x").unwrap();
    let outside = common::workdir("zout");
    fs::write(outside.join("o.zip"), b"x").unwrap();
    symlink(outside.join("o.zip"), d.join("link.zip")).unwrap();
    assert_eq!(rom::zip_files(&d).unwrap(), vec!["A.ZIP".to_string(), "b.zip".to_string()]);
}

fn stored_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let mut z = zip::ZipWriter::new(fs::File::create(path).unwrap());
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (n, b) in entries {
        z.start_file(*n, o).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap();
}

#[test]
fn unreadable_zips_and_corrupt_entries_are_reported_and_skipped() {
    let d = common::workdir("scan");
    let good = common::bytes(7, 1000);
    let bad = common::bytes(8, 1000);
    stored_zip(&d.join("a.zip"), &[("good.bin", &good), ("bad.bin", &bad), ("other.bin", b"not wanted")]);
    // flip one byte inside bad.bin's stored data: its header CRC no longer matches its bytes
    let mut z = fs::read(d.join("a.zip")).unwrap();
    let pos = z.windows(16).position(|w| w == &bad[..16]).unwrap();
    z[pos + 500] ^= 1;
    fs::write(d.join("a.zip"), z).unwrap();
    fs::write(d.join("broken.zip"), b"this is not a zip").unwrap();
    let wanted: HashSet<u32> = [crc32fast::hash(&good), crc32fast::hash(&bad)].into();
    let mut warnings = Vec::new();
    let found = rom::scan(&d, &["a.zip".into(), "broken.zip".into()], &wanted, &mut |w| warnings.push(w));
    assert_eq!(found.len(), 1);
    assert_eq!(found[&crc32fast::hash(&good)].data, good);
    assert!(warnings.iter().any(|w| w.contains("a.zip:bad.bin")), "{warnings:?}");
    assert!(warnings.iter().any(|w| w.contains("broken.zip")), "{warnings:?}");
}

fn fake_card() -> std::path::PathBuf {
    let root = common::workdir("card");
    fs::create_dir_all(root.join(COMMON)).unwrap();
    fs::write(root.join(COMMON).join("README.txt"), b"core readme").unwrap();
    fs::create_dir_all(root.join("Cores/mmnbass.System32")).unwrap();
    fs::write(root.join("Cores/mmnbass.System32/core.json"), b"{}").unwrap();
    fs::create_dir_all(root.join("Assets/other/common")).unwrap();
    fs::write(root.join("Assets/other/common/x.zip"), b"another core's file").unwrap();
    fs::create_dir_all(root.join("Saves/segas32")).unwrap();
    fs::write(root.join("Saves/segas32/ga2u.sav"), b"save").unwrap();
    root
}

fn run(root: &Path) -> (Reply, String) {
    let mut log = String::new();
    let (_, r) = flow::start(root, Crash::None, &mut |m| {
        log.push_str(m);
        log.push('\n')
    });
    (r, log)
}

#[test]
fn flow_without_the_core_folder_changes_nothing() {
    let root = common::workdir("nocore");
    fs::create_dir_all(root.join("Cores")).unwrap();
    let before = tree(&root);
    let (r, log) = run(&root);
    assert_eq!(r, Reply::Exit);
    assert!(log.contains("no Assets/segas32/common folder"), "{log}");
    assert_eq!(tree(&root), before);
}

#[test]
fn flow_without_zips_or_parts_explains_and_changes_nothing() {
    let root = fake_card();
    let before = tree(&root);
    let (r, log) = run(&root);
    assert_eq!(r, Reply::Exit);
    assert!(log.contains("No .zip files") && log.contains("How to use"), "{log}");
    stored_zip(&root.join(COMMON).join("junk.zip"), &[("readme.txt", b"hello")]);
    let before = { let mut b = before; b.insert(format!("{COMMON}/junk.zip"), fs::read(root.join(COMMON).join("junk.zip")).unwrap()); b };
    let (r, log) = run(&root);
    assert_eq!(r, Reply::Exit);
    assert!(log.contains("No game built"), "{log}");
    assert_eq!(tree(&root), before, "nothing anywhere on the card changes");
}

#[test]
fn flow_removes_only_its_own_stale_temporary_files() {
    let root = fake_card();
    let c = root.join(COMMON);
    fs::write(c.join("spidman_tiles.bin.tmp"), b"partial").unwrap();
    fs::write(c.join("alien3u_eeprom.bin.tmp"), b"partial").unwrap();
    fs::write(c.join("someone_else.bin.tmp"), b"not ours").unwrap();
    fs::write(c.join("ga2u_eeprom.bin.tmp"), b"not ours either: ga2u has no factory EEPROM file").unwrap();
    let mut before = tree(&root);
    let (_, log) = run(&root);
    assert!(log.contains("Removed spidman_tiles.bin.tmp") && log.contains("Removed alien3u_eeprom.bin.tmp"), "{log}");
    before.remove(&format!("{COMMON}/spidman_tiles.bin.tmp"));
    before.remove(&format!("{COMMON}/alien3u_eeprom.bin.tmp"));
    assert_eq!(tree(&root), before);
}

/// A zip of synthetic parts (pseudo-random bytes whose CRC32 is forged to the table's): no ROM data.
fn synthetic_zip(path: &Path, parts: &[(u32, &str, usize)], seed: u64) {
    let data: Vec<(String, Vec<u8>)> =
        parts.iter().enumerate().map(|(i, &(crc, name, size))| (name.to_string(), common::part(seed + i as u64, size, crc))).collect();
    let entries: Vec<(&str, &[u8])> = data.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    stored_zip(path, &entries);
}

fn game(id: &str) -> rom::Game {
    rom::all_games().into_iter().find(|g| g.id == id).unwrap()
}

#[test]
fn a_set_without_any_of_its_own_parts_is_skipped_quietly() {
    // only parts that ga2u, ga2 and ga2j share: none of the three is named, nothing is written
    let root = fake_card();
    let ga2 = game("ga2");
    let shared: Vec<_> = ga2.parts.iter().copied().filter(|p| p.0 == 0x75050D4A || p.0 == 0x4781D4CB).collect();
    synthetic_zip(&root.join(COMMON).join("shared.zip"), &shared, 100);
    let before = tree(&root);
    let (r, log) = run(&root);
    assert_eq!(r, Reply::Exit);
    assert!(log.contains("No game built") && !log.contains("NOT built"), "{log}");
    assert_eq!(tree(&root), before);
    // one of ga2's own parts as well: ga2 alone is reported (3 of 18 found), its siblings stay quiet
    let own: Vec<_> = ga2.parts.iter().copied().filter(|p| p.0 == 0xD9CD8885).collect();
    synthetic_zip(&root.join(COMMON).join("own.zip"), &own, 200);
    let before = tree(&root);
    let (_, log) = run(&root);
    assert!(log.contains("Golden Axe: The Revenge of Death Adder (World, Rev B): NOT built (3 of 18 parts found"), "{log}");
    assert!(!log.contains("epr-14961b") && log.contains("epr-14958b.ic8"), "missing own parts listed by name: {log}");
    assert!(!log.contains("(US, Rev A)") && !log.contains("(Japan)") && !log.contains("No game built"), "{log}");
    assert_eq!(tree(&root), before);
}

/// The prototype gate (rom::INCLUDE_SONICP). Gated: a complete sonicp set is named as not supported, nothing is written, and the
/// retail sonic set (which shares one part with it) is not reported. Included: its four images are written and checked against the
/// SHA-256 of the images just built (no hardware-tested hash exists), with a note. Either way the builder's sonicp images equal
/// build_roms.py's for the same parts.
#[test]
fn prototype_gate() {
    // since 0.2.0 the prototype is included and tested: like every tested set, forged parts (right CRC32 and size, other contents)
    // build images that do not match the hardware-tested SHA-256, so the set is refused and nothing is written; build_roms.py
    // refuses the same zip. With the gate set (INCLUDE_SONICP = false) it is named as not supported and nothing is written.
    let root = fake_card();
    let sp = game("sonicp");
    let z = root.join(COMMON).join("sonicp.zip");
    synthetic_zip(&z, &sp.parts, 300);
    let before = tree(&root);
    let (r, log) = run(&root);
    assert_eq!(r, Reply::Exit);
    assert!(!log.contains("rev. C"), "{log}");
    if rom::INCLUDE_SONICP {
        assert!(!sp.untested && sp.images.iter().all(|i| i.sha256.is_some()), "sonicp has tested SHA-256 values");
        assert!(log.contains("SegaSonic The Hedgehog (Japan, prototype): NOT built") && log.contains("does not match the tested image"), "{log}");
        assert!(!log.contains("written and verified"), "{log}");
        assert_eq!(tree(&root), before, "nothing is written for a refused set");
        let found = rom::scan(&root.join(COMMON), &["sonicp.zip".into()], &sp.parts.iter().map(|p| p.0).collect(), &mut |_| {});
        let b = rom::build(&sp, &found);
        assert!(b.images.is_none() && b.wrong.len() == 4 && b.wrong.iter().all(|w| w.contains("does not match the tested image")), "{:?}", b.wrong);
        let py = common::workdir("py-sonicp");
        let out = std::process::Command::new("python3").arg("-I").arg(common::build_roms_py()).arg("--out").arg(&py).arg(&z).output().unwrap();
        let pyout = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && pyout.contains("does not match the tested image"), "build_roms.py must refuse it too: {pyout}");
        assert!(rom::ORDER.iter().all(|k| !py.join(format!("sonicp_{k}.bin")).exists()), "build_roms.py wrote a refused image");
        fs::remove_dir_all(&py).unwrap();
    } else {
        assert!(log.contains("SegaSonic The Hedgehog (Japan, prototype): not supported by this version of the plugin"), "{log}");
        assert!(!log.contains("written and verified") && !log.contains("No game built"), "{log}");
        assert_eq!(tree(&root), before, "nothing is written for a gated set");
    }
}

/// The image checks after assembly: parts with the right CRC32 and size but other contents (synthetic, forged CRCs) make images
/// that do not match the hardware-tested SHA-256, and the set is refused; an untested set (no SHA-256) is still refused when an
/// image has the wrong length.
#[test]
fn finished_images_are_checked_against_the_tested_sha256_and_length() {
    use plugin::rom::{Found, Game, Image, Step};
    use std::collections::HashMap;
    let g = game("ga2u");
    let found: HashMap<u32, Found> =
        g.parts.iter().enumerate().map(|(i, &(crc, _, size))| (crc, Found { data: common::part(400 + i as u64, size, crc), source: "x".into() })).collect();
    let b = rom::build(&g, &found);
    assert!(b.images.is_none() && b.missing.is_empty() && b.have == g.parts.len());
    assert_eq!(b.wrong.len(), 4, "{:?}", b.wrong);
    assert!(b.wrong.iter().all(|w| w.contains("does not match the tested image")), "{:?}", b.wrong);
    let odd = Game {
        id: "odd",
        title: "odd",
        sets: "odd".into(),
        untested: true,
        eeprom: None,
        parts: vec![(0x12345678, "p", 16)],
        images: vec![Image { kind: "main", steps: vec![Step::Part(0x12345678), Step::Fill(3, 0)], size: 16, sha256: None }],
    };
    let found: HashMap<u32, Found> = [(0x12345678, Found { data: common::part(9, 16, 0x12345678), source: "x".into() })].into();
    let b = rom::build(&odd, &found);
    assert!(b.images.is_none() && b.wrong.len() == 1 && b.wrong[0].contains("odd_main.bin"), "{:?}", b.wrong);
    let ok = Game { images: vec![Image { kind: "main", steps: vec![Step::Part(0x12345678)], size: 16, sha256: None }], ..odd };
    let b = rom::build(&ok, &found);
    let imgs = b.images.expect("an untested image of the right length is accepted");
    assert_eq!(imgs[0].2, rom::sha256_hex(&imgs[0].1));
}

// ---- the factory EEPROM file (<set>_eeprom.bin), with a synthetic set (no ROM data) ----

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// A synthetic set "a3x" shaped like an Alien3 set: one part per image (pseudo-random bytes; each image's "tested" SHA-256 is its
/// part's) and a factory EEPROM (crc, name, sha) as given. Returns the set and the zip entries of its parts.
fn a3x(eeprom: (u32, &'static str, &'static str)) -> (rom::Game, Vec<(String, Vec<u8>)>) {
    use plugin::rom::{Game, Image, Step};
    let (mut parts, mut images, mut entries) = (vec![], vec![], vec![]);
    for (i, kind) in rom::ORDER.iter().enumerate() {
        let d = common::bytes(900 + i as u64, 1000 + 300 * i);
        let crc = crc32fast::hash(&d);
        parts.push((crc, leak(format!("a3x-{kind}.ic{i}")), d.len()));
        images.push(Image { kind, steps: vec![Step::Part(crc)], size: d.len(), sha256: Some(leak(rom::sha256_hex(&d))) });
        entries.push((format!("{kind}.bin"), d));
    }
    let g = Game { id: "a3x", title: "Synthetic gun game", sets: "a3x".into(), untested: false, parts, images, eeprom: Some(eeprom) };
    (g, entries)
}

/// The EEPROM dump of the synthetic set and the table entry that accepts it (CRC32 of the dump, SHA-256 of its swapped image).
fn dump() -> (Vec<u8>, (u32, &'static str, &'static str)) {
    let raw = common::bytes(950, rom::EEPROM_SIZE);
    let e = (crc32fast::hash(&raw), "93c45_eeprom.ic76", leak(rom::sha256_hex(&rom::swap_words(&raw))));
    (raw, e)
}

const A3X: [&str; 5] = ["a3x_main.bin", "a3x_tiles.bin", "a3x_sprites.bin", "a3x_sound.bin", "a3x_eeprom.bin"];

fn a3x_zip(root: &Path, entries: &[(String, Vec<u8>)], raw: Option<&[u8]>) {
    let mut e: Vec<(&str, &[u8])> = entries.iter().map(|(n, d)| (n.as_str(), d.as_slice())).collect();
    if let Some(r) = raw {
        e.push(("93c45_eeprom.ic76", r));
    }
    stored_zip(&root.join(COMMON).join("a3x.zip"), &e);
}

fn run_set(root: &Path, g: &rom::Game) -> (Option<Pending>, Reply, String) {
    let mut log = String::new();
    let (p, r) = flow::start_with(root, std::slice::from_ref(g), Crash::None, &mut |m| {
        log.push_str(m);
        log.push('\n')
    });
    (p, r, log)
}

fn answer(p: Pending, value: Option<&str>) -> String {
    let mut log = String::new();
    assert_eq!(flow::answer(p, ASK_REPLACE, value, &mut |m| {
        log.push_str(m);
        log.push('\n')
    }), Reply::Exit);
    log
}

/// The card's files that differ between two trees (any path).
fn changed(before: &BTreeMap<String, Vec<u8>>, after: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let keys: std::collections::BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    keys.into_iter().filter(|k| before.get(*k) != after.get(*k)).cloned().collect()
}

fn in_common(names: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = names.iter().map(|n| format!("{COMMON}/{n}")).collect();
    v.sort();
    v
}

#[test]
fn eeprom_is_written_word_swapped_next_to_the_images() {
    let root = fake_card();
    let (raw, e) = dump();
    let (g, entries) = a3x(e);
    a3x_zip(&root, &entries, Some(&raw));
    let before = tree(&root);
    let (p, r, log) = run_set(&root, &g);
    assert!(p.is_none() && r == Reply::Exit, "{log}");
    let c = root.join(COMMON);
    let img = fs::read(c.join("a3x_eeprom.bin")).unwrap();
    assert_eq!(img, rom::swap_words(&raw));
    assert_eq!(img.len(), 128);
    assert!(img != raw && img[0] == raw[1] && img[1] == raw[0] && img[127] == raw[126], "word order swapped");
    assert!(log.contains("Synthetic gun game: written and verified") && log.contains("a3x_eeprom.bin (128 bytes): the set's factory EEPROM, used only while the set has no save"), "{log}");
    assert!(log.contains("Done."), "{log}");
    let after = tree(&root);
    assert_eq!(changed(&before, &after), in_common(&A3X), "only the four images and the EEPROM file are written");
    assert!(no_tmps(&c));
    // a second run: everything already in place, no question, nothing changes
    let (p, _, log) = run_set(&root, &g);
    assert!(p.is_none() && log.contains("already installed and verified") && log.contains("a3x_eeprom.bin: the set's factory EEPROM, already in place"), "{log}");
    assert_eq!(tree(&root), after);
}

#[test]
fn eeprom_dump_absent_is_a_note_not_a_failure() {
    let root = fake_card();
    let (_, e) = dump();
    let (g, entries) = a3x(e);
    a3x_zip(&root, &entries, None);
    let before = tree(&root);
    let (p, r, log) = run_set(&root, &g);
    assert!(p.is_none() && r == Reply::Exit, "{log}");
    assert!(
        log.contains(&format!("note: a3x: the set's factory EEPROM (93c45_eeprom.ic76, CRC32 {:08x}) was not found, a3x_eeprom.bin not written", e.0)),
        "{log}"
    );
    assert!(log.contains("written and verified") && log.contains("Done.") && !log.contains("FAILED") && !log.contains("NOT"), "{log}");
    assert!(!root.join(COMMON).join("a3x_eeprom.bin").exists());
    assert_eq!(changed(&before, &tree(&root)), in_common(&A3X[..4]));
}

#[test]
fn an_existing_eeprom_file_is_kept_unless_replacing_is_allowed() {
    let root = fake_card();
    let c = root.join(COMMON);
    let (raw, e) = dump();
    let (g, entries) = a3x(e);
    a3x_zip(&root, &entries, Some(&raw));
    fs::write(c.join("a3x_eeprom.bin"), b"the user's own EEPROM file").unwrap();
    let before = tree(&root);
    // the images are written (nothing there); the different EEPROM file is asked about, naming only it
    let (p, r, log) = run_set(&root, &g);
    let Reply::Choice { name, query, choices } = r else { panic!("expected the replace question: {log}") };
    assert_eq!((name.as_str(), choices), (ASK_REPLACE, vec![REPLACE.to_string(), KEEP.to_string()]));
    assert!(query.contains("a3x_eeprom.bin") && !query.contains("a3x_main"), "{query}");
    assert_eq!(changed(&before, &tree(&root)), in_common(&A3X[..4]), "{log}");
    assert_eq!(fs::read(c.join("a3x_eeprom.bin")).unwrap(), b"the user's own EEPROM file");
    // Keep (build_roms.py without --force): kept, with a note
    let log = answer(p.unwrap(), Some(KEEP));
    assert!(log.contains("a3x_eeprom.bin already present") && log.contains("kept") && log.contains("Done."), "{log}");
    assert_eq!(fs::read(c.join("a3x_eeprom.bin")).unwrap(), b"the user's own EEPROM file");
    // Kill: kept
    let (p, _, _) = run_set(&root, &g);
    let log = answer(p.unwrap(), None);
    assert!(log.contains("Stopped"), "{log}");
    assert_eq!(fs::read(c.join("a3x_eeprom.bin")).unwrap(), b"the user's own EEPROM file");
    // Replace (--force): replaced with the verified image; nothing else changes
    let mid = tree(&root);
    let (p, _, _) = run_set(&root, &g);
    let log = answer(p.unwrap(), Some(REPLACE));
    assert!(log.contains("a3x_eeprom.bin (128 bytes): the set's factory EEPROM"), "{log}");
    assert_eq!(fs::read(c.join("a3x_eeprom.bin")).unwrap(), rom::swap_words(&raw));
    assert_eq!(changed(&mid, &tree(&root)), in_common(&A3X[4..]));
    assert!(no_tmps(&c));
}

#[test]
fn with_a_different_image_nothing_of_the_set_is_written_unless_replacing_is_allowed() {
    // build_roms.py without --force refuses the whole set when an image exists, its EEPROM file included
    let root = fake_card();
    let c = root.join(COMMON);
    let (raw, e) = dump();
    let (g, entries) = a3x(e);
    a3x_zip(&root, &entries, Some(&raw));
    fs::write(c.join("a3x_main.bin"), b"old main").unwrap();
    let before = tree(&root);
    let (p, r, log) = run_set(&root, &g);
    let Reply::Choice { query, .. } = r else { panic!("expected the replace question: {log}") };
    assert!(query.contains("a3x_main.bin") && !query.contains("a3x_eeprom.bin"), "{query}");
    assert_eq!(tree(&root), before, "nothing written before the answer");
    let log = answer(p.unwrap(), Some(KEEP));
    assert!(log.contains("kept the existing files; nothing written for this game"), "{log}");
    assert_eq!(tree(&root), before, "Keep: nothing of the set is written, the EEPROM file neither");
    // both different: one question naming both; Replace writes all five
    fs::write(c.join("a3x_eeprom.bin"), b"old eeprom").unwrap();
    let before = tree(&root);
    let (p, r, _) = run_set(&root, &g);
    let Reply::Choice { query, .. } = r else { panic!("expected the replace question") };
    assert!(query.contains("a3x_main.bin") && query.contains("a3x_eeprom.bin"), "{query}");
    let log = answer(p.unwrap(), Some(REPLACE));
    assert!(log.contains("written and verified") && log.contains("a3x_eeprom.bin (128 bytes)") && log.contains("Done."), "{log}");
    assert_eq!(changed(&before, &tree(&root)), in_common(&A3X));
    assert_eq!(fs::read(c.join("a3x_eeprom.bin")).unwrap(), rom::swap_words(&raw));
}

#[test]
fn an_eeprom_dump_of_the_wrong_size_or_hash_is_refused() {
    // wrong size: a 130-byte file whose CRC32 is forged to the table's
    let root = fake_card();
    let c = root.join(COMMON);
    let (_, e) = dump();
    let long = common::part(960, 130, e.0);
    let (g, entries) = a3x(e);
    a3x_zip(&root, &entries, Some(&long));
    let before = tree(&root);
    let (p, r, log) = run_set(&root, &g);
    assert!(p.is_none() && r == Reply::Exit, "{log}");
    assert!(log.contains("Synthetic gun game: factory EEPROM NOT written: a3x.zip:93c45_eeprom.ic76: 130 bytes, expected 128"), "{log}");
    assert!(!c.join("a3x_eeprom.bin").exists());
    assert_eq!(changed(&before, &tree(&root)), in_common(&A3X[..4]), "the images are written, the EEPROM file is not");
    // ...and an existing EEPROM file is left as it is, without a question
    fs::write(c.join("a3x_eeprom.bin"), b"existing").unwrap();
    let before = tree(&root);
    let (p, _, log) = run_set(&root, &g);
    assert!(p.is_none() && log.contains("factory EEPROM NOT written"), "{log}");
    assert_eq!(tree(&root), before);
    // wrong hash: the right size and CRC32, but the table's SHA-256 is not that of the swapped image (here: of the unswapped dump)
    let root = fake_card();
    let (raw, e) = dump();
    let (g, entries) = a3x((e.0, e.1, leak(rom::sha256_hex(&raw))));
    a3x_zip(&root, &entries, Some(&raw));
    let before = tree(&root);
    let (p, _, log) = run_set(&root, &g);
    assert!(p.is_none(), "{log}");
    assert!(
        log.contains(&format!("factory EEPROM NOT written: a3x_eeprom.bin: does not match the tested factory EEPROM image (sha256 {})", e.2)),
        "{log}"
    );
    assert!(!root.join(COMMON).join("a3x_eeprom.bin").exists());
    assert_eq!(changed(&before, &tree(&root)), in_common(&A3X[..4]));
}

#[test]
fn the_eeprom_step_never_touches_saves_or_anything_outside_the_common_folder() {
    let root = fake_card();
    let c = root.join(COMMON);
    let saves = root.join("Saves/segas32/mmnbass.System32");
    fs::create_dir_all(&saves).unwrap();
    fs::write(saves.join("a3x.sav"), b"the player's save").unwrap();
    let (raw, e) = dump();
    let (g, entries) = a3x(e);
    a3x_zip(&root, &entries, Some(&raw));
    // a link named like the EEPROM file, pointing into Saves/: never followed, never replaced
    symlink(saves.join("a3x.sav"), c.join("a3x_eeprom.bin")).unwrap();
    let before = tree(&root);
    let (p, _, log) = run_set(&root, &g);
    assert!(p.is_none() && log.contains("factory EEPROM FAILED") && log.contains("not a regular file"), "{log}");
    assert_eq!(fs::read(saves.join("a3x.sav")).unwrap(), b"the player's save");
    assert_eq!(changed(&before, &tree(&root)), in_common(&A3X[..4]));
    // with Saves/ unreadable the run is the same: the plugin never reads it
    fs::remove_file(c.join("a3x_eeprom.bin")).unwrap();
    let before = tree(&root);
    fs::set_permissions(root.join("Saves"), fs::Permissions::from_mode(0o000)).unwrap();
    let (p, _, log) = run_set(&root, &g);
    fs::set_permissions(root.join("Saves"), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(p.is_none() && log.contains("a3x_eeprom.bin (128 bytes)"), "{log}");
    assert_eq!(changed(&before, &tree(&root)), in_common(&A3X[4..]));
    assert_eq!(fs::read(saves.join("a3x.sav")).unwrap(), b"the player's save");
}

/// The real table: an Alien3 zip whose parts are synthetic (forged CRC32, no ROM data) is refused by the tested SHA-256 of its
/// images; nothing is written, its EEPROM file neither (the EEPROM step runs only once a set's images are in place).
#[test]
fn forged_alien3_parts_are_refused_and_no_eeprom_file_is_written() {
    let root = fake_card();
    let g = game("alien3");
    let mut parts = g.parts.clone();
    let (crc, name, _) = g.eeprom.unwrap();
    parts.push((crc, name, rom::EEPROM_SIZE));
    synthetic_zip(&root.join(COMMON).join("alien3.zip"), &parts, 970);
    let before = tree(&root);
    let (r, log) = run(&root);
    assert_eq!(r, Reply::Exit);
    assert!(log.contains("Alien3: The Gun (World): NOT built") && log.contains("does not match the tested image"), "{log}");
    assert!(!log.contains("(US, Rev A)") && !log.contains("(Japan)") && !log.contains("eeprom"), "{log}");
    assert_eq!(tree(&root), before);
}

/// A set with variants (sonic, synthetic parts, no ROM data): when a variant image cannot be made, or comes out other than expected,
/// the whole set is refused (no images at all), so nothing of the set is written.
#[test]
fn a_failing_variant_refuses_the_whole_set() {
    let mut g = game("sonic");
    let found: std::collections::HashMap<u32, rom::Found> = g
        .parts
        .iter()
        .enumerate()
        .map(|(i, &(crc, name, size))| (crc, rom::Found { data: common::part(300 + i as u64, size, crc), source: name.to_string() }))
        .collect();
    for i in g.images.iter_mut() {
        i.sha256 = None;
    }
    // main image other than the tested one: refused
    let b = rom::build(&g, &found);
    assert!(b.images.is_none() && b.wrong.iter().any(|w| w.contains("sonic_en_main.bin") && w.contains("not the tested one")), "{:?}", b.wrong);
    // the synthetic main declared tested: the patches apply, but the result is not the expected variant image: refused
    let main = rom::assemble(&g.images[0], &found).unwrap();
    let sha: &'static str = Box::leak(rom::sha256_hex(&main).into_boxed_str());
    g.images[0].sha256 = Some(sha);
    let b = rom::build(&g, &found);
    assert!(b.images.is_none() && b.wrong.iter().any(|w| w.contains("does not match the expected image")), "{:?}", b.wrong);
    assert!(rom::patch_main("sonic", Some(sha), &main, &[(usize::MAX, "00")]).is_err(), "offset overflow is refused, no panic");
    assert!(rom::patch_main("sonic", Some(sha), &main, &[(0x2640, "00")]).is_err(), "protection window");
}

/// A link named like a temporary file is never followed: the write fails, the link and its target are unchanged.
#[test]
fn a_link_at_a_temporary_name_is_never_written_through() {
    let d = common::workdir("tmplink");
    let outside = common::workdir("tmplink-outside");
    fs::write(outside.join("precious.bin"), b"keep me").unwrap();
    symlink(outside.join("precious.bin"), d.join("ga2u_main.bin.tmp")).unwrap();
    symlink(outside.join("absent.bin"), d.join("ga2u_tiles.bin.tmp")).unwrap();
    let imgs = images(7);
    assert!(matches!(rom::write_game(&d, &imgs, false, Crash::None), Err(WriteError::Failed { .. })));
    assert_eq!(fs::read(outside.join("precious.bin")).unwrap(), b"keep me");
    assert!(fs::symlink_metadata(d.join("ga2u_main.bin.tmp")).unwrap().file_type().is_symlink());
    fs::remove_file(d.join("ga2u_main.bin.tmp")).unwrap();
    assert!(matches!(rom::write_game(&d, &imgs, false, Crash::None), Err(WriteError::Failed { .. })), "dangling link too");
    assert!(!outside.join("absent.bin").exists());
    assert!(NAMES.iter().all(|n| !d.join(n).exists()));
}

/// A link anywhere in Assets/segas32/common (here: segas32 is a link to a folder elsewhere) is refused: nothing is read or written there.
#[test]
fn a_linked_folder_above_common_is_refused() {
    let root = common::workdir("card-linked");
    let outside = common::workdir("card-linked-outside");
    fs::create_dir_all(outside.join("common")).unwrap();
    fs::write(outside.join("common/README.txt"), b"elsewhere").unwrap();
    fs::create_dir_all(root.join("Assets")).unwrap();
    symlink(&outside, root.join("Assets/segas32")).unwrap();
    let g = game("ga2u");
    synthetic_zip(&outside.join("common/ga2u.zip"), &g.parts, 400);
    let (before, before_out) = (tree(&root), tree(&outside));
    let (r, log) = run(&root);
    assert_eq!(r, Reply::Exit);
    assert!(log.contains("There is no"), "{log}");
    assert_eq!((tree(&root), tree(&outside)), (before, before_out));
}

/// Through the plugin flow: a set whose variant image cannot be made (sonic, synthetic parts) is reported NOT built and the card is
/// unchanged (none of its six files is written).
#[test]
fn flow_writes_nothing_of_a_set_whose_variant_fails() {
    let root = fake_card();
    let mut all = rom::all_games();
    let s = all.iter_mut().find(|g| g.id == "sonic").unwrap();
    for i in s.images.iter_mut() {
        i.sha256 = None;
    }
    let parts = s.parts.clone();
    synthetic_zip(&root.join(COMMON).join("sonic.zip"), &parts, 500);
    let before = tree(&root);
    let mut log = String::new();
    let (p, r) = flow::start_with(&root, &all, Crash::None, &mut |m| {
        log.push_str(m);
        log.push('\n')
    });
    assert!(p.is_none() && r == Reply::Exit);
    assert!(log.contains("NOT built") && log.contains("sonic_en_main.bin"), "{log}");
    assert_eq!(tree(&root), before);
}

// ---- the regional versions added in 0.5.0 that await ROMs (synthetic parts, no ROM data) ----

/// (clone, parent) of the 0.5.0 regional versions no dump has been available for.
const AWAITING: [(&str, &str); 11] = [
    ("jparkj", "jpark"), ("jparkja", "jpark"), ("jparkjc", "jpark"), ("radmu", "radm"), ("radru", "radr"), ("radrj", "radr"),
    ("slipstrmh", "slipstrm"), ("arabfgtu", "arabfgt"), ("arabfgtj", "arabfgt"), ("orunnersu", "orunners"), ("orunnersj", "orunners"),
];

fn run_table(root: &Path, all: &[rom::Game]) -> (Option<Pending>, Reply, String) {
    run_validated(root, all, rom::VALIDATED_CLONES)
}

fn run_validated(root: &Path, all: &[rom::Game], validated: &[&str]) -> (Option<Pending>, Reply, String) {
    let mut log = String::new();
    let (p, r) = flow::start_validated(root, all, validated, Crash::None, &mut |m| {
        log.push_str(m);
        log.push('\n')
    });
    (p, r, log)
}

/// While a regional version's parts are missing it is refused cleanly: with only its own parts it is named NOT built with the
/// missing parts listed, and nothing is written; with only its parent's parts it is not mentioned and none of its files is
/// written. With both (complete) it is still refused, as not yet validated in this release: named, nothing of it written, its
/// parent untouched. Validated (here only in this test, as a later release would by adding it to VALIDATED_CLONES) it is built
/// from the MAME set definition (the untested note), and every image it shares with its parent is byte-identical to the parent's.
/// The real table, its parents' SHA-256 neutralised (synthetic parts cannot match them).
#[test]
fn regional_versions_awaiting_roms_are_refused_until_validated() {
    for (clone, parent) in AWAITING {
        let mut all = rom::all_games();
        for g in all.iter_mut().filter(|g| g.id == parent || g.id == clone) {
            for i in g.images.iter_mut() {
                i.sha256 = None;
            }
        }
        let c = all.iter().find(|g| g.id == clone).unwrap();
        let p = all.iter().find(|g| g.id == parent).unwrap();
        if rom::VALIDATED_CLONES.contains(&clone) {
            // validated in this release: tested (its own image SHA-256 pinned, neutralised here), and built when complete
            assert!(!c.untested, "{clone}");
            let theirs: Vec<(u32, &str, usize)> = c.parts.iter().copied().filter(|x| !p.parts.iter().any(|q| q.0 == x.0)).collect();
            let root = fake_card();
            synthetic_zip(&root.join(COMMON).join(format!("{parent}.zip")), &p.parts, 800);
            synthetic_zip(&root.join(COMMON).join(format!("{clone}.zip")), &theirs, 700);
            let (_, _, log) = run_table(&root, &all);
            assert!(log.contains(&format!("{}: written and verified", c.title)) && !log.contains("not yet validated")
                && !log.contains(&format!("note: {clone} is built")), "{clone}: {log}");
            assert!(rom::ORDER.iter().all(|k| root.join(COMMON).join(format!("{clone}_{k}.bin")).exists()), "{clone}");
            fs::remove_dir_all(&root).unwrap();
            continue;
        }
        assert!(c.untested, "{clone}");
        // a split clone zip: the clone's parts that its parent does not have (they include every one of its own parts)
        let own_parts: Vec<(u32, &str, usize)> = c.parts.iter().copied().filter(|x| !p.parts.iter().any(|q| q.0 == x.0)).collect();
        let theirs: Vec<(u32, &str, usize)> = c.parts.iter().copied().filter(|x| p.parts.iter().any(|q| q.0 == x.0)).collect();
        assert!(rom::own_parts(c, &all).iter().all(|o| own_parts.iter().any(|x| x.0 == *o)), "{clone}");
        let files = |id: &str| -> Vec<String> {
            rom::ORDER.iter().map(|k| format!("{id}_{k}.bin")).chain(all.iter().find(|g| g.id == id).unwrap().eeprom.map(|_| rom::eeprom_name(id))).collect()
        };
        // (a) the clone's own parts alone (a split clone zip without its parent)
        let root = fake_card();
        synthetic_zip(&root.join(COMMON).join(format!("{clone}.zip")), &own_parts, 700);
        let before = tree(&root);
        let (pend, r, log) = run_table(&root, &all);
        assert!(pend.is_none() && r == Reply::Exit, "{clone}: {log}");
        assert!(log.contains(&format!("{}: NOT built ({} of {} parts found", c.title, own_parts.len(), c.parts.len())), "{clone}: {log}");
        assert!(theirs.iter().all(|x| log.contains(x.1)), "{clone}: every missing part listed: {log}");
        assert!(!log.contains(&format!("{}:", p.title)) && !log.contains("written and verified"), "{clone}: {log}");
        assert_eq!(tree(&root), before, "{clone}: nothing written");
        // (b) the parent's parts alone: the parent is built, the clone is not mentioned and none of its files written; a parent not
        // yet validated itself (Jurassic Park) is refused with the game's note and nothing is written
        let root = fake_card();
        synthetic_zip(&root.join(COMMON).join(format!("{parent}.zip")), &p.parts, 800);
        let before_b = tree(&root);
        let (_, _, log) = run_table(&root, &all);
        let parent_gated = rom::GATED_GAMES.contains(&parent);
        if parent_gated {
            assert!(log.contains(&game_note(p)) && !log.contains("written and verified") && !log.contains(c.title), "{clone}: {log}");
            assert_eq!(tree(&root), before_b, "{clone}: {parent} (not yet validated) written");
        } else {
            assert!(log.contains(&format!("{}: written and verified", p.title)) && !log.contains(c.title), "{clone}: {log}");
        }
        assert!(files(clone).iter().all(|n| !root.join(COMMON).join(n).exists()), "{clone}");
        // (c) both, complete: not yet validated -> named, nothing of the clone written, the parent's files untouched
        synthetic_zip(&root.join(COMMON).join(format!("{clone}.zip")), &own_parts, 700);
        let before = tree(&root);
        let (pend, r, log) = run_table(&root, &all);
        assert!(pend.is_none() && r == Reply::Exit, "{clone}: {log}");
        assert!(log.contains(&format!(
            "{}: all {} parts found, but this regional version is not yet validated in this release: nothing written for it",
            c.title,
            c.parts.len()
        )), "{clone}: {log}");
        assert!(!log.contains(&format!("{}: written", c.title)) && !log.contains(&format!("note: {clone} is built")), "{clone}: {log}");
        assert!(!parent_gated || log.contains(&game_note(p)), "{clone}: its parent {parent} refused too: {log}");
        assert_eq!(tree(&root), before, "{clone}: nothing written");
        // (d) validated (test only): the clone is built from the set definition, with the note; the images it shares with its
        // parent are the parent's (a parent not yet validated itself is enabled too, here, so its images exist to compare)
        let enabled: Vec<&str> = if parent_gated { vec![clone, parent] } else { vec![clone] };
        let (_, _, log) = run_validated(&root, &all, &enabled);
        assert!(log.contains(&format!("{}: written and verified", c.title)), "{clone}: {log}");
        assert!(log.contains(&format!("note: {clone} is built from the MAME set definition")), "{clone}: {log}");
        let d = root.join(COMMON);
        for (ci, pi) in c.images.iter().zip(&p.images) {
            let same = fs::read(d.join(format!("{clone}_{}.bin", ci.kind))).unwrap() == fs::read(d.join(format!("{parent}_{}.bin", pi.kind))).unwrap();
            assert_eq!(same, ci.steps == pi.steps, "{clone} {}: shared with the parent exactly when its layout is", ci.kind);
            assert_eq!(ci.sha256.is_none() && ci.steps != pi.steps, ci.steps != pi.steps, "{clone} {}", ci.kind);
        }
        fs::remove_dir_all(&root).unwrap();
    }
    // the real table: a clone's images built from the same parts as its parent's carry the parent's tested SHA-256
    let all = rom::all_games();
    for (clone, parent) in AWAITING {
        let c = all.iter().find(|g| g.id == clone).unwrap();
        let p = all.iter().find(|g| g.id == parent).unwrap();
        for (ci, pi) in c.images.iter().zip(&p.images) {
            if ci.steps == pi.steps {
                assert!(ci.sha256.is_some() && ci.sha256 == pi.sha256, "{clone} {}", ci.kind);
            } else {
                // its own images: no SHA-256 until validated; a validated clone pins its tested one (not the parent's)
                assert_eq!(ci.sha256.is_some(), rom::VALIDATED_CLONES.contains(&clone), "{clone} {}", ci.kind);
                assert!(ci.sha256 != pi.sha256, "{clone} {}", ci.kind);
            }
        }
        assert_eq!(c.eeprom, p.eeprom, "{clone}: the parent's factory EEPROM");
    }
}

/// The note for a complete game not yet validated in this release (Jurassic Park).
fn game_note(g: &rom::Game) -> String {
    format!(
        "{}: all {} parts found, but this game is not yet validated in this release: nothing written for it (MAME set {}); it is coming in a later release",
        g.title,
        g.parts.len(),
        g.sets
    )
}

/// Jurassic Park is validated in this release (no game is gated): complete, alone, it is built with no refusal note; next to another
/// complete set both are built. The real table, the SHA-256 of the sets involved neutralised (synthetic parts cannot match them).
#[test]
fn jurassic_park_is_built() {
    assert!(rom::GATED_GAMES.is_empty());
    let mut all = rom::all_games();
    for g in all.iter_mut().filter(|g| g.id == "jpark" || g.id == "radm") {
        for i in g.images.iter_mut() {
            i.sha256 = None;
        }
    }
    let jp = all.iter().find(|g| g.id == "jpark").unwrap();
    let rm = all.iter().find(|g| g.id == "radm").unwrap();
    assert!(!jp.untested && rom::validated_in("jpark", rom::VALIDATED_CLONES));
    let note = game_note(jp);
    let (jtitle, jparts, rtitle, rparts) = (jp.title, jp.parts.clone(), rm.title, rm.parts.clone());
    let jfiles: Vec<String> = rom::ORDER.iter().map(|k| format!("jpark_{k}.bin")).collect();
    // (a) alone, complete: built, no refusal note
    let root = fake_card();
    synthetic_zip(&root.join(COMMON).join("jpark.zip"), &jparts, 1100);
    let (_, _, log) = run_table(&root, &all);
    assert!(log.contains(&format!("{}: written and verified", jtitle)) && !log.contains(&note) && !log.contains("not yet validated"), "{log}");
    assert!(jfiles.iter().all(|n| root.join(COMMON).join(n).exists()), "jpark: built");
    fs::remove_dir_all(&root).unwrap();
    // (b) next to another complete set: both built
    let root = fake_card();
    synthetic_zip(&root.join(COMMON).join("jpark.zip"), &jparts, 1100);
    synthetic_zip(&root.join(COMMON).join("radm.zip"), &rparts, 1200);
    let (_, _, log) = run_table(&root, &all);
    assert!(log.contains(&format!("{}: written and verified", jtitle)) && log.contains(&format!("{}: written and verified", rtitle)), "{log}");
    assert!(jfiles.iter().all(|n| root.join(COMMON).join(n).exists()), "jpark: built next to radm");
    fs::remove_dir_all(&root).unwrap();
}

/// Rad Mobile / Rad Rally without their factory EEPROM dump: a note in their own words (not Alien3's gun text), no file, no failure.
#[test]
fn rad_eeprom_absent_is_a_note_in_its_own_words() {
    for id in ["radm", "radr"] {
        let mut all = rom::all_games();
        let g = all.iter_mut().find(|g| g.id == id).unwrap();
        for i in g.images.iter_mut() {
            i.sha256 = None;
        }
        let parts = g.parts.clone();
        let root = fake_card();
        synthetic_zip(&root.join(COMMON).join(format!("{id}.zip")), &parts, 900);
        let (pend, r, log) = run_table(&root, &all);
        assert!(pend.is_none() && r == Reply::Exit, "{log}");
        assert!(log.contains(&format!("{id}_eeprom.bin not written: a new installation then starts like a board with an erased EEPROM (check the settings in the operator menu)")), "{log}");
        assert!(!log.contains("GUN ADJUSTMENT") && !log.contains("FAILED") && log.contains("Done."), "{log}");
        assert!(!root.join(COMMON).join(rom::eeprom_name(id)).exists());
    }
}
