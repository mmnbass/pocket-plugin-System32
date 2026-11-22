// SPDX-License-Identifier: GPL-3.0-or-later
//! File safety on a fake SD card, with synthetic images (no ROM data): existing files, refusal, replacement, interrupted runs,
//! write failures, non-file targets, links, zip selection, unreadable zips, and that nothing outside Assets/segas32/common changes.
mod common;
use plugin::flow::{self, Reply, COMMON};
use plugin::rom::{self, Crash, State, WriteError};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;

const NAMES: [&str; 4] = ["ga2u_main.bin", "ga2u_tiles.bin", "ga2u_sprites.bin", "ga2u_sound.bin"];

fn images(seed: u64) -> Vec<(String, Vec<u8>, &'static str)> {
    NAMES
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let d = common::bytes(seed * 10 + i as u64, 4096 + i * 1000);
            let sha: &'static str = Box::leak(rom::sha256_hex(&d).into_boxed_str());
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
    assert!(rom::state(&d, "ga2u_main.bin", imgs[0].2).is_err());
    assert!(rom::state(&d, "ga2u_tiles.bin", imgs[1].2).is_err());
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
    fs::write(c.join("someone_else.bin.tmp"), b"not ours").unwrap();
    let mut before = tree(&root);
    let (_, log) = run(&root);
    assert!(log.contains("Removed spidman_tiles.bin.tmp"), "{log}");
    before.remove(&format!("{COMMON}/spidman_tiles.bin.tmp"));
    assert_eq!(tree(&root), before);
}
