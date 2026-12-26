// SPDX-License-Identifier: GPL-3.0-or-later
//! The plugin's flow (native, no wasm) on fake SD cards holding the user's own MAME sets, against build_roms.py run on the same
//! zips and against the expected images (for the Alien3 sets also their factory EEPROM files `<set>_eeprom.bin`). Needs the
//! private config of the e2e harness (see e2e/src/main.rs); without S32_REAL_CONFIG the test says so and does nothing. ROM data
//! never goes into this repository: work files are under target/.
mod common;
use plugin::flow::{self, COMMON};
use plugin::rom::{self, Crash};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The lines in which a tool names a complete set it refuses as not yet validated in this release.
fn refusals(log: &str) -> Vec<String> {
    let mut v: Vec<String> = log.lines().filter(|l| l.contains("not yet validated in this release")).map(|l| l.to_string()).collect();
    v.sort();
    v
}

/// build_roms.py on the zips: (output folder, files written, its refusal lines). Exit status 0, or 1 when every complete set it was
/// given is one it refuses as not yet validated (then it writes nothing).
fn python(zips: &[PathBuf], work: &Path) -> (PathBuf, Vec<String>, Vec<String>) {
    let out = work.join("py-out");
    let _ = fs::remove_dir_all(&out);
    let r = Command::new("python3").arg("-I").arg(common::build_roms_py()).arg("--out").arg(&out).args(zips).output().unwrap();
    let log = String::from_utf8_lossy(&r.stdout).to_string();
    let refused = refusals(&log);
    let only_refused = r.status.code() == Some(1) && !refused.is_empty() && !out.exists() && !log.contains("NOT built");
    assert!(r.status.success() || only_refused, "build_roms.py: {log}");
    let mut names: Vec<String> =
        if out.exists() { fs::read_dir(&out).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect() } else { vec![] };
    names.sort();
    (out, names, refused)
}

#[test]
fn real_sets_byte_identical_to_build_roms_py() {
    let Ok(cfg) = std::env::var("S32_REAL_CONFIG") else {
        eprintln!("real_sets: S32_REAL_CONFIG not set, nothing checked");
        return;
    };
    let cfg: Value = serde_json::from_str(&fs::read_to_string(cfg).unwrap()).unwrap();
    let zips: Vec<(String, PathBuf)> =
        cfg["zips"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), PathBuf::from(v.as_str().unwrap()))).collect();
    let refs = cfg["refs"].as_object().unwrap();
    // each zip alone, except those the config groups (a split set with its parent): those as grouped ("cases", see e2e/src/main.rs)
    let groups: Vec<(String, Vec<String>)> = cfg["cases"]
        .as_array()
        .map(|a| a.iter().map(|c| (c["tag"].as_str().unwrap().to_string(), c["zips"].as_array().unwrap().iter().map(|z| z.as_str().unwrap().to_string()).collect())).collect())
        .unwrap_or_default();
    let path = |k: &str| zips.iter().find(|z| z.0 == k).unwrap_or_else(|| panic!("case zip {k} not in the config")).1.clone();
    let mut cases: Vec<(String, Vec<PathBuf>)> =
        zips.iter().filter(|(k, _)| !groups.iter().any(|g| g.1.contains(k))).map(|(k, p)| (k.clone(), vec![p.clone()])).collect();
    cases.extend(groups.iter().map(|(t, ks)| (t.replace('+', "-"), ks.iter().map(|k| path(k)).collect())));
    cases.push(("all".into(), zips.iter().map(|z| z.1.clone()).collect()));
    let (mut checked, mut eeproms, mut refused) = (0, 0, 0);
    for (tag, zs) in cases {
        let work = common::workdir(&format!("real-{tag}"));
        let card = work.join("card");
        let c = card.join(COMMON);
        fs::create_dir_all(&c).unwrap();
        for z in &zs {
            fs::copy(z, c.join(z.file_name().unwrap())).unwrap();
        }
        let mut log = String::new();
        let (pending, _) = flow::start(&card, Crash::None, &mut |m| {
            log.push_str(m);
            log.push('\n')
        });
        assert!(pending.is_none(), "{tag}: asked a question on an empty card\n{log}");
        let (py, py_names, py_refused) = python(&zs, &work);
        // the sets build_roms.py refuses as not yet validated (Jurassic Park, regional versions) are refused by the plugin in the
        // same words, and nothing of them is written by either
        assert_eq!(refusals(&log), py_refused, "{tag}: the plugin's refusals differ from build_roms.py's\n{log}");
        refused += py_refused.len();
        let want: Vec<String> = py_names.iter().filter(|n| rom::included(n.rsplit_once('_').unwrap().0)).cloned().collect();
        let mut got: Vec<String> = fs::read_dir(&c)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.ends_with(".bin"))
            .collect();
        got.sort();
        assert_eq!(got, want, "{tag}: the plugin wrote other files than build_roms.py (gated sets excluded)\n{log}");
        assert!(!py_names.is_empty() || !py_refused.is_empty(), "{tag}: build_roms.py built and refused nothing");
        for n in &want {
            let b = fs::read(c.join(n)).unwrap();
            assert!(b == fs::read(py.join(n)).unwrap(), "{tag}: {n} differs from build_roms.py's");
            let r = refs.get(n).unwrap_or_else(|| panic!("no expected image for {n} in the config"));
            assert!(b == fs::read(r.as_str().unwrap()).unwrap(), "{tag}: {n} differs from the expected image");
            checked += 1;
            eeproms += n.ends_with("_eeprom.bin") as usize;
        }
        for n in py_names.iter().filter(|n| !want.contains(n)) {
            assert!(log.contains("not supported by this version"), "{tag}: {n} gated but not named\n{log}");
        }
        fs::remove_dir_all(&work).unwrap();
    }
    eprintln!("real_sets: {checked} files ({eeproms} of them factory EEPROM files) byte-identical to build_roms.py and to the expected images; {refused} refusal(s) (not yet validated) identical to build_roms.py's");
}
