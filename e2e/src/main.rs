// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end test: the built plugin.wasm in the Extism host runtime, configured the way pupdate and Pocket Sync configure plugins
//! (SD card mounted as "pocket", a private "host" folder, WASI, no allowed network hosts, 5-minute limit), against fake SD cards
//! built from the user's own MAME sets. Outputs are compared with the hardware-tested images and with the reference tool
//! build_roms.py run on the same zips.
//!
//!     cargo run -p e2e --release -- <plugin.wasm> <config.json>
//!
//! config.json (private, never committed): {"build_roms": path, "ga2u_zip": path, "spidman_zip": path, "refs": {image name: path}}
//! Work files go under target/e2e-work and are deleted at the end. No ROM data is written anywhere else.

use extism::{host_fn, Manifest, PluginBuilder, UserData, Wasm, PTR};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const COMMON: &str = "Assets/segas32/common";
const GA2U: [&str; 4] = ["ga2u_main.bin", "ga2u_tiles.bin", "ga2u_sprites.bin", "ga2u_sound.bin"];
const SPID: [&str; 4] = ["spidman_main.bin", "spidman_tiles.bin", "spidman_sprites.bin", "spidman_sound.bin"];

host_fn!(print_msg(log: String; msg: String) {
    let l = log.get()?;
    l.lock().unwrap().push_str(&msg);
    Ok(())
});
host_fn!(open_url(urls: Vec<String>; url: String) {
    let u = urls.get()?;
    u.lock().unwrap().push(url);
    Ok(())
});

struct Ctx {
    wasm: PathBuf,
    work: PathBuf,
    cfg: Value,
    refs: BTreeMap<String, Vec<u8>>,
    n: usize,
    fails: Vec<String>,
}

struct Run {
    log: String,
    messages: Vec<Value>,
    urls: Vec<String>,
    secs: f64,
}

impl Ctx {
    fn check(&mut self, name: &str, ok: bool, info: &str) {
        self.n += 1;
        let last = info.trim().lines().last().unwrap_or("");
        let last: String = last.chars().take(150).collect();
        println!("{} {name}{}", if ok { "PASS" } else { "FAIL" }, if last.is_empty() { String::new() } else { format!("   [{last}]") });
        if !ok {
            println!("----- log -----\n{info}\n---------------");
            self.fails.push(name.into());
        }
    }

    /// A fake SD card: the core's common folder (README and the two configuration files), other cores' files, a save.
    fn card(&self, tag: &str) -> PathBuf {
        let root = self.work.join(format!("card-{tag}"));
        let _ = fs::remove_dir_all(&root);
        let c = root.join(COMMON);
        fs::create_dir_all(&c).unwrap();
        fs::write(c.join("README.txt"), b"core readme").unwrap();
        fs::write(c.join("ga2u_u1cfg.bin"), [1u8; 64]).unwrap();
        fs::write(c.join("spidman_u1cfg.bin"), [2u8; 64]).unwrap();
        fs::create_dir_all(root.join("Assets/segas32/mmnbass.System32")).unwrap();
        fs::write(root.join("Assets/segas32/mmnbass.System32/ga2u.json"), b"{}").unwrap();
        fs::create_dir_all(root.join("Cores/mmnbass.System32")).unwrap();
        fs::write(root.join("Cores/mmnbass.System32/core.json"), b"{}").unwrap();
        fs::create_dir_all(root.join("Assets/other/common")).unwrap();
        fs::write(root.join("Assets/other/common/other.zip"), b"another core's file").unwrap();
        fs::create_dir_all(root.join("Saves/segas32/mmnbass.System32")).unwrap();
        fs::write(root.join("Saves/segas32/mmnbass.System32/ga2u.sav"), b"save").unwrap();
        root
    }

    /// Run the plugin like the hosts do. `answers`: values for successive Choice prompts; "KILL" sends Kill.
    fn run(&self, card: &Path, answers: &[&str]) -> Run {
        let host = self.work.join("host");
        fs::create_dir_all(&host).unwrap();
        let manifest = Manifest::new([Wasm::file(&self.wasm)])
            .with_allowed_path(card.to_string_lossy().to_string(), "pocket")
            .with_allowed_path(host.to_string_lossy().to_string(), "host")
            .with_timeout(Duration::from_secs(300));
        let log = UserData::new(String::new());
        let urls = UserData::new(Vec::<String>::new());
        let mut p = PluginBuilder::new(manifest)
            .with_wasi(true)
            .with_function("print_msg", [PTR], [PTR], log.clone(), print_msg)   // as pupdate and Pocket Sync register it
            .with_function("open_url", [PTR], [PTR], urls.clone(), open_url)
            .build()
            .expect("plugin loads");
        let t = Instant::now();
        let mut messages = vec![];
        let mut out: Value = serde_json::from_str(p.call::<&str, &str>("start", "").expect("start")).unwrap();
        messages.push(out.clone());
        for a in answers {
            let Some(name) = out.get("Choice").and_then(|c| c.get("name")).and_then(|n| n.as_str()) else { break };
            let input = match *a {
                "KILL" => json!("Kill"),                    // as pupdate, Pocket Sync and the demo host send it
                "KILL{}" => json!({"Kill": {}}),            // as pocket-plugin's README shows it
                _ => json!({"Answer": {"name": name, "value": a}}),
            };
            out = serde_json::from_str(p.call::<&str, &str>("handle_response", &input.to_string()).expect("handle_response")).unwrap();
            messages.push(out.clone());
        }
        let secs = t.elapsed().as_secs_f64();
        let log = log.get().unwrap().lock().unwrap().clone();
        let urls = urls.get().unwrap().lock().unwrap().clone();
        Run { log, messages, urls, secs }
    }

    /// Names (of `names`) that are absent or differ from the hardware-tested image.
    fn not_ref(&self, dir: &Path, names: &[&str]) -> Vec<String> {
        names.iter().filter(|n| fs::read(dir.join(n)).ok().as_ref() != self.refs.get(**n)).map(|n| n.to_string()).collect()
    }

    /// build_roms.py on the same zips: its outputs must equal the plugin's byte for byte.
    fn python_same(&self, zips: &[PathBuf], plugin_dir: &Path, names: &[&str]) -> Result<(), String> {
        let out = self.work.join("py-out");
        let _ = fs::remove_dir_all(&out);
        let r = Command::new("python3").arg("-I").arg(self.cfg["build_roms"].as_str().unwrap()).arg("--out").arg(&out).args(zips).output().unwrap();
        if !r.status.success() {
            return Err(String::from_utf8_lossy(&r.stdout).to_string());
        }
        for n in names {
            if fs::read(out.join(n)).ok() != fs::read(plugin_dir.join(n)).ok() {
                return Err(format!("{n} differs from build_roms.py's output"));
            }
        }
        let _ = fs::remove_dir_all(&out);
        Ok(())
    }
}

/// path -> contents for every file under root (folders as "path/").
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, p: &Path, m: &mut BTreeMap<String, Vec<u8>>) {
        for e in fs::read_dir(p).unwrap() {
            let q = e.unwrap().path();
            let k = q.strip_prefix(base).unwrap().to_string_lossy().to_string();
            if q.is_dir() {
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

/// Only the given files in common may differ between two trees; everything else on the card must be unchanged.
fn only_changed(before: &BTreeMap<String, Vec<u8>>, after: &BTreeMap<String, Vec<u8>>, allowed: &[&str]) -> Result<(), String> {
    let allowed: Vec<String> = allowed.iter().map(|n| format!("{COMMON}/{n}")).collect();
    let keys: std::collections::BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let bad: Vec<&String> = keys.into_iter().filter(|k| before.get(*k) != after.get(*k) && !allowed.contains(k)).collect();
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("unexpected changes: {bad:?}"))
    }
}

fn read_zip(p: &Path) -> Vec<(String, Vec<u8>)> {
    let mut z = zip::ZipArchive::new(fs::File::open(p).unwrap()).unwrap();
    (0..z.len())
        .map(|i| {
            let mut f = z.by_index(i).unwrap();
            let mut b = vec![];
            f.read_to_end(&mut b).unwrap();
            (f.name().to_string(), b)
        })
        .collect()
}

fn write_zip(p: &Path, entries: &[(String, Vec<u8>)]) -> PathBuf {
    let mut z = zip::ZipWriter::new(fs::File::create(p).unwrap());
    let o = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (n, b) in entries {
        z.start_file(n.as_str(), o).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap();
    p.to_path_buf()
}

fn put(card: &Path, zips: &[&Path]) -> Vec<PathBuf> {
    zips.iter()
        .map(|z| {
            let d = card.join(COMMON).join(z.file_name().unwrap());
            fs::copy(z, &d).unwrap();
            d
        })
        .collect()
}

fn choice(r: &Run) -> bool {
    r.messages.first().map(|m| m.get("Choice").is_some()).unwrap_or(false)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let wasm = PathBuf::from(&a[1]);
    let cfg: Value = serde_json::from_str(&fs::read_to_string(&a[2]).unwrap()).unwrap();
    let work = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../target/e2e-work");
    let _ = fs::remove_dir_all(&work);
    fs::create_dir_all(&work).unwrap();
    let refs = cfg["refs"].as_object().unwrap().iter().map(|(k, v)| (k.clone(), fs::read(v.as_str().unwrap()).unwrap())).collect();
    let mut c = Ctx { wasm, work: work.clone(), cfg: cfg.clone(), refs, n: 0, fails: vec![] };
    let ga2u = PathBuf::from(cfg["ga2u_zip"].as_str().unwrap());
    let spid = PathBuf::from(cfg["spidman_zip"].as_str().unwrap());
    let both: Vec<&str> = GA2U.iter().chain(SPID.iter()).copied().collect();

    // 1-3: the real sets, one game each and both together
    for (tag, zips, names) in [
        ("t1", vec![ga2u.as_path()], GA2U.to_vec()),
        ("t2", vec![spid.as_path()], SPID.to_vec()),
        ("t3", vec![ga2u.as_path(), spid.as_path()], both.clone()),
    ] {
        let card = c.card(tag);
        let placed = put(&card, &zips);
        let before = tree(&card);
        let r = c.run(&card, &[]);
        let d = card.join(COMMON);
        let others: Vec<&str> = both.iter().filter(|n| !names.contains(n)).copied().collect();
        let ok = !choice(&r)
            && c.not_ref(&d, &names).is_empty()
            && only_changed(&before, &tree(&card), &names).is_ok()
            && r.urls.is_empty()
            && others.iter().all(|n| !d.join(n).exists());
        let zl = zips.iter().map(|z| z.file_name().unwrap().to_string_lossy().to_string()).collect::<Vec<_>>().join(" + ");
        c.check(&format!("{tag}: {zl} -> {} images == hardware-tested, nothing else on the card changed ({:.1} s)", names.len(), r.secs), ok, &r.log);
        let py = c.python_same(&placed, &d, &names);
        c.check(&format!("{tag}: byte-identical to build_roms.py on the same zips"), py.is_ok(), &py.err().unwrap_or_default());
        if tag == "t3" {
            let before = tree(&card);
            let r2 = c.run(&card, &[]);
            c.check(
                "t12: second run -> 'already installed and verified', no question, nothing changed",
                !choice(&r2) && r2.log.matches("already installed and verified").count() == 2 && tree(&card) == before,
                &r2.log,
            );
        }
    }

    // 4-6: split and merged sets made from the user's non-merged ga2u.zip (as in build_roms.py's private test)
    let ga = read_zip(&ga2u);
    let clone_names = [("epr14960.b", "epr-14960a.ic17"), ("epr14957.b", "epr-14957a.ic8"), ("epr15146.b", "epr-15146a.ic18"), ("epr15145.b", "epr-15145a.ic9")];
    let is_clone = |n: &str| clone_names.iter().find(|(a, _)| *a == n).map(|(_, b)| *b);
    let zdir = work.join("zips");
    fs::create_dir_all(&zdir).unwrap();
    let split = write_zip(&zdir.join("ga2u.zip"), &ga.iter().filter_map(|(n, b)| is_clone(n).map(|m| (m.to_string(), b.clone()))).collect::<Vec<_>>());
    let parent = write_zip(
        &zdir.join("ga2.zip"),
        &ga.iter().filter(|(n, _)| is_clone(n).is_none()).map(|(n, b)| (n.replace("mpr", "mpr-").replace("epr", "epr-") + ".ic0", b.clone())).collect::<Vec<_>>(),
    );
    let mdir = work.join("merged");
    fs::create_dir_all(&mdir).unwrap();
    let merged = write_zip(&mdir.join("ga2.zip"), &ga.iter().map(|(n, b)| (is_clone(n).map(|m| format!("ga2u/{m}")).unwrap_or(n.clone()), b.clone())).collect::<Vec<_>>());

    let card = c.card("t4");
    put(&card, &[&split]);
    let before = tree(&card);
    let r = c.run(&card, &[]);
    c.check("t4: split ga2u.zip alone -> refused, missing parts listed, nothing written", r.log.contains("missing parts") && r.log.contains("mpr-14949") && tree(&card) == before, &r.log);

    for (tag, zips, what) in [("t5", vec![split.as_path(), parent.as_path()], "split ga2u.zip + parent ga2.zip"), ("t6", vec![merged.as_path()], "merged ga2.zip (clone parts in ga2u/)")] {
        let card = c.card(tag);
        let placed = put(&card, &zips);
        let r = c.run(&card, &[]);
        let d = card.join(COMMON);
        c.check(&format!("{tag}: {what} -> == hardware-tested"), c.not_ref(&d, &GA2U).is_empty(), &r.log);
        let py = c.python_same(&placed, &d, &GA2U);
        c.check(&format!("{tag}: byte-identical to build_roms.py"), py.is_ok(), &py.err().unwrap_or_default());
    }

    // 7-9: a missing part, one changed byte, a truncated part
    let variants: Vec<(&str, Vec<(String, Vec<u8>)>, &str, &str)> = vec![
        ("t7: missing mpr-14955 -> refused, named with size and CRC", ga.iter().filter(|(n, _)| n != "mpr14955").cloned().collect(), "mpr-14955.ic26", "e42684aa"),
        (
            "t8: one byte changed in epr-15146a -> refused, nothing written",
            ga.iter()
                .map(|(n, b)| {
                    let mut b = b.clone();
                    if n == "epr15146.b" {
                        b[100] ^= 1;
                    }
                    (n.clone(), b)
                })
                .collect(),
            "epr-15146a.ic18",
            "missing parts",
        ),
        ("t9: truncated mpr-14942 -> refused", ga.iter().map(|(n, b)| (n.clone(), if n == "mpr14942" { b[..b.len() / 2].to_vec() } else { b.clone() })).collect(), "mpr-14942.ic24", "NOT built"),
    ];
    for (i, (what, entries, must1, must2)) in variants.into_iter().enumerate() {
        let card = c.card(&format!("bad{i}"));
        write_zip(&card.join(COMMON).join("ga2u.zip"), &entries);
        let before = tree(&card);
        let r = c.run(&card, &[]);
        c.check(what, r.log.contains(must1) && r.log.contains(must2) && tree(&card) == before, &r.log);
    }

    // 10: a different file already present: asked; "keep" and Kill leave everything; "replace" writes the verified images
    let card = c.card("t10");
    put(&card, &[&ga2u]);
    let d = card.join(COMMON);
    fs::write(d.join("ga2u_main.bin"), b"user's own file").unwrap();
    let before = tree(&card);
    let r = c.run(&card, &["Keep the existing files"]);
    let q = r.messages[0]["Choice"]["query"].as_str().unwrap_or("").to_string();
    c.check(
        "t10a: different ga2u_main.bin present -> asked (names that file only), 'Keep' -> card unchanged",
        q.contains("ga2u_main.bin") && !q.contains("tiles") && tree(&card) == before && r.messages.last().unwrap() == &json!("Exit"),
        &format!("{q}\n{}", r.log),
    );
    let r = c.run(&card, &["KILL"]);
    c.check("t10b: Kill (\"Kill\", as the hosts send it) at the question -> card unchanged", tree(&card) == before && r.log.contains("Stopped"), &r.log);
    let r = c.run(&card, &["KILL{}"]);
    c.check("t10b2: Kill ({\"Kill\": {}}, README form) at the question -> card unchanged", tree(&card) == before && r.log.contains("Stopped"), &r.log);
    let r = c.run(&card, &["Replace them"]);
    c.check("t10c: 'Replace them' -> all four == hardware-tested, nothing else changed", c.not_ref(&d, &GA2U).is_empty() && only_changed(&before, &tree(&card), &GA2U).is_ok(), &r.log);

    // 13: an interrupted earlier run: one final image already complete, a stale partial temporary file
    let card = c.card("t13");
    put(&card, &[&ga2u]);
    let d = card.join(COMMON);
    fs::write(d.join("ga2u_main.bin"), &c.refs["ga2u_main.bin"]).unwrap();
    fs::write(d.join("ga2u_tiles.bin.tmp"), b"partial").unwrap();
    let r = c.run(&card, &[]);
    c.check(
        "t13: after an interrupted run -> stale .tmp removed, no question, all four == hardware-tested",
        !choice(&r) && r.log.contains("Removed ga2u_tiles.bin.tmp") && c.not_ref(&d, &GA2U).is_empty() && !d.join("ga2u_tiles.bin.tmp").exists(),
        &r.log,
    );

    // 14: AppleDouble and other files next to the zips are ignored
    let card = c.card("t14");
    put(&card, &[&spid]);
    let d = card.join(COMMON);
    fs::write(d.join("._spidman.zip"), b"\0\x05\x16\x07 AppleDouble").unwrap();
    fs::write(d.join("notes.txt"), b"x").unwrap();
    let r = c.run(&card, &[]);
    c.check("t14: ._spidman.zip and other files ignored -> spidman built", c.not_ref(&d, &SPID).is_empty() && !r.log.contains("._spidman"), &r.log);

    // 15: no zips at all, and no core folder
    let card = c.card("t15");
    let before = tree(&card);
    let r = c.run(&card, &[]);
    c.check("t15a: no zips -> instructions, nothing changed", r.log.contains("How to use") && tree(&card) == before, &r.log);
    let empty = work.join("card-empty");
    fs::create_dir_all(&empty).unwrap();
    let r = c.run(&empty, &[]);
    c.check("t15b: no core installed -> told to install it, nothing created", r.log.contains("Install the Sega System 32 core first") && tree(&empty).is_empty(), &r.log);

    println!(
        "PLUGIN E2E (extism {}): {} ({} / {})",
        option_env!("E2E_EXTISM").unwrap_or("see e2e/Cargo.toml"),
        if c.fails.is_empty() { "PASS" } else { "FAIL" },
        c.n - c.fails.len(),
        c.n
    );
    let _ = fs::remove_dir_all(&work);
    std::process::exit(if c.fails.is_empty() { 0 } else { 1 });
}
