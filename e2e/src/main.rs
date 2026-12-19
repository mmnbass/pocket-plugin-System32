// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end test: the built plugin.wasm in the Extism host runtime, configured the way pupdate and Pocket Sync configure plugins
//! (SD card mounted as "pocket", a private "host" folder, WASI, no allowed network hosts, 5-minute limit), against fake SD cards
//! built from the user's own MAME sets. Outputs are compared with the hardware-tested images and with the reference tool
//! build_roms.py run on the same zips. For the Alien3 sets this includes their factory EEPROM file `<set>_eeprom.bin`.
//!
//!     cargo run -p e2e --release -- <plugin.wasm> <config.json>
//!
//! config.json (private, never committed): {"build_roms": path, "ga2u_zip": path, "spidman_zip": path,
//! "zips": {MAME set: path of its zip}, "refs": {image name: path of the expected image},
//! "cases": [{"tag": name, "zips": [keys of "zips"], "builds": [the sets those zips build]}] (optional; for the sets added in 0.4.0)}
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
        fs::write(root.join("Saves/segas32/mmnbass.System32/alien3.sav"), b"alien3 save").unwrap();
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

    /// Names (of `names`) that are absent, have no expected image in the config, or differ from it (two absences never match).
    fn not_ref(&self, dir: &Path, names: &[&str]) -> Vec<String> {
        names
            .iter()
            .filter(|n| match (fs::read(dir.join(n)), self.refs.get(**n)) {
                (Ok(a), Some(r)) => &a != r,
                _ => true,
            })
            .map(|n| n.to_string())
            .collect()
    }

    /// build_roms.py on the same zips: its outputs must equal the plugin's byte for byte.
    fn python_same(&self, zips: &[PathBuf], plugin_dir: &Path, names: &[&str]) -> Result<(), String> {
        self.python_same_absent(zips, plugin_dir, names, &[])
    }

    /// as python_same, and every name of `absent` written by neither build_roms.py nor the plugin
    fn python_same_absent(&self, zips: &[PathBuf], plugin_dir: &Path, names: &[&str], absent: &[&str]) -> Result<(), String> {
        let out = self.work.join("py-out");
        let _ = fs::remove_dir_all(&out);
        let r = Command::new("python3").arg("-I").arg(self.cfg["build_roms"].as_str().unwrap()).arg("--out").arg(&out).args(zips).output().unwrap();
        if !r.status.success() {
            return Err(String::from_utf8_lossy(&r.stdout).to_string());
        }
        for n in names {
            // both files must exist: two missing files are not "the same"
            match (fs::read(out.join(n)), fs::read(plugin_dir.join(n))) {
                (Ok(a), Ok(b)) if a == b => {}
                (Err(_), _) => return Err(format!("{n}: build_roms.py wrote no such file")),
                (_, Err(_)) => return Err(format!("{n}: the plugin wrote no such file")),
                _ => return Err(format!("{n} differs from build_roms.py's output")),
            }
        }
        for n in absent {
            if out.join(n).exists() || plugin_dir.join(n).exists() {
                return Err(format!("{n}: written, expected absent from both"));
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

fn crc32(b: &[u8]) -> u32 {
    // the same CRC-32 (IEEE) the zip format uses, bit by bit (the harness has no crc crate of its own)
    let mut c = !0u32;
    for &x in b {
        c ^= x as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 };
        }
    }
    !c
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

/// The sets with a factory EEPROM file (build_roms.py's "eeprom").
const EEPROM_SETS: [&str; 3] = ["alien3", "alien3u", "alien3j"];

/// The file names of each set: its four images and, for an Alien3 set, its factory EEPROM file.
fn names_of(sets: &[&str]) -> Vec<String> {
    sets.iter()
        .flat_map(|s| {
            let e = EEPROM_SETS.contains(s).then(|| format!("{s}_eeprom.bin"));
            let v = VARIANT_SETS.iter().filter(move |(p, _)| p == s).flat_map(move |(_, ks)| ks.iter().map(move |k| format!("{s}_{k}.bin")));
            ["main", "tiles", "sprites", "sound"].iter().map(move |k| format!("{s}_{k}.bin")).chain(e).chain(v)
        })
        .collect()
}

/// Sets with extra (variant) images, written with the set since 0.4.1: the SegaSonic English Restoration program images.
const VARIANT_SETS: [(&str, &[&str]); 1] = [("sonic", &["en_main", "enr_main"])];

/// The image names of 0.4.0 (no variant images): what a card upgraded from 0.4.0 holds.
fn names_040(sets: &[&str]) -> Vec<String> {
    let v: Vec<String> = VARIANT_SETS.iter().flat_map(|(p, ks)| ks.iter().map(move |k| format!("{p}_{k}.bin"))).collect();
    names_of(sets).into_iter().filter(|n| !v.contains(n)).collect()
}

/// Every set of build_roms.py (gated sets included).
const ALL_SETS: [&str; 21] = [
    "ga2u", "spidman", "sonic", "sonicp", "ga2", "ga2j", "spidmanu", "spidmanj", "svf", "svs", "jleague", "jleagueo", "darkedge",
    "darkedgej", "brival", "brivalj", "dbzvrvs", "svfo", "alien3", "alien3u", "alien3j",
];

/// The sets of 0.3.0 (their images on a card are left alone by an upgrade).
const SETS_030: [&str; 11] = ["ga2u", "spidman", "sonic", "sonicp", "ga2", "ga2j", "spidmanu", "spidmanj", "alien3", "alien3u", "alien3j"];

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

    // 16-24: every supplied set alone, then all together, then a second run; and the prototype gate
    let zmap: BTreeMap<String, PathBuf> =
        cfg["zips"].as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), PathBuf::from(v.as_str().unwrap()))).collect()).unwrap_or_default();
    let every: Vec<String> = names_of(&ALL_SETS);
    let mut cases: Vec<(String, Vec<PathBuf>, Vec<&str>)> = vec![];
    for (set, builds) in [
        ("ga2", vec!["ga2"]),
        ("ga2j", vec!["ga2j"]),
        ("spidmanu", vec!["spidmanu"]),
        ("spidmanj", vec!["spidman", "spidmanj"]), // this spidmanj.zip also holds its parent's program parts
        ("sonic", vec!["sonic"]),
        ("alien3", vec!["alien3"]),
        ("alien3u", vec!["alien3u"]),                // non-merged: its own and the shared parts, not alien3's program
        ("alien3j", vec!["alien3", "alien3u", "alien3j"]), // the merged set (alien3u/ and alien3j/ inside)
    ] {
        match zmap.get(set) {
            Some(z) => cases.push((format!("t16-{set}"), vec![z.clone()], builds)),
            None => println!("SKIP t16-{set}: no {set} zip in the config"),
        }
    }
    // the sets added in 0.4.0: what each of the user's own zips builds depends on what it holds (merged / split / non-merged), so the
    // private config lists it: "cases": [{"tag": t, "zips": [keys of "zips"], "builds": [sets]}]
    for k in cfg["cases"].as_array().cloned().unwrap_or_default() {
        let tag = k["tag"].as_str().unwrap().to_string();
        let keys: Vec<&str> = k["zips"].as_array().unwrap().iter().map(|v| v.as_str().unwrap()).collect();
        let builds: Vec<&str> = k["builds"].as_array().unwrap().iter().map(|v| ALL_SETS.into_iter().find(|s| *s == v.as_str().unwrap()).expect("a set of ALL_SETS")).collect();
        match keys.iter().map(|z| zmap.get(*z).cloned()).collect::<Option<Vec<PathBuf>>>() {
            Some(zs) => cases.push((format!("t16-{tag}"), zs, builds)),
            None => println!("SKIP t16-{tag}: a zip of {keys:?} is not in the config"),
        }
    }
    // with every zip: every set that some zip builds (the prototype too, since 0.2.0)
    let included: Vec<&str> =
        ALL_SETS.into_iter().filter(|s| zmap.contains_key(*s) || cases.iter().any(|c| c.2.contains(s))).collect();
    cases.push(("t17-all".into(), zmap.values().cloned().collect(), included.clone()));
    for (tag, zips, sets) in &cases {
        let card = c.card(tag);
        let zrefs: Vec<&Path> = zips.iter().map(|z| z.as_path()).collect();
        let placed = put(&card, &zrefs);
        let before = tree(&card);
        let r = c.run(&card, &[]);
        let d = card.join(COMMON);
        let names = names_of(sets);
        let nr: Vec<&str> = names.iter().map(|n| n.as_str()).collect();
        let others: Vec<&String> = every.iter().filter(|n| !names.contains(n)).collect();
        let ok = !choice(&r)
            && c.not_ref(&d, &nr).is_empty()
            && only_changed(&before, &tree(&card), &nr).is_ok()
            && others.iter().all(|n| !d.join(n).exists())
            && r.log.matches("written and verified").count() == sets.len();
        c.check(&format!("{tag}: {} zip(s) -> {} == expected images, no other image, nothing else changed ({:.1} s)", zips.len(), sets.join(" + "), r.secs), ok, &r.log);
        let py = c.python_same(&placed, &d, &nr);
        c.check(&format!("{tag}: byte-identical to build_roms.py on the same zips"), py.is_ok(), &py.err().unwrap_or_default());
        if tag == "t17-all" {
            let before = tree(&card);
            let r2 = c.run(&card, &[]);
            c.check(
                &format!("t18: second run with every set -> {} x 'already installed and verified', no question, nothing changed", sets.len()),
                !choice(&r2) && r2.log.matches("already installed and verified").count() == sets.len() && tree(&card) == before,
                &r2.log,
            );
            let has = zmap.contains_key("sonicp");
            c.check(
                "t18b: with every set, the prototype (included since 0.2.0) is built: its four images exist",
                !has || ["main", "tiles", "sprites", "sound"].iter().all(|k| d.join(format!("sonicp_{k}.bin")).exists()),
                &r.log,
            );
        }
    }
    match zmap.get("sonicp") {
        Some(z) => {
            // included (rom::INCLUDE_SONICP = true since 0.2.0): its four images written, each equal to the hardware-tested one;
            // sonic (one shared part) not reported
            let card = c.card("t19");
            put(&card, &[z.as_path()]);
            let r = c.run(&card, &[]);
            let dd = card.join(COMMON);
            let same = ["main", "tiles", "sprites", "sound"].iter().all(|k| {
                let n = format!("sonicp_{k}.bin");
                c.refs.get(&n).map_or(false, |rf| fs::read(dd.join(&n)).ok().as_ref() == Some(rf))
            });
            c.check(
                "t19: sonicp.zip (prototype) -> its four images written and verified, each == the tested image, sonic not reported",
                r.log.contains("SegaSonic The Hedgehog (Japan, prototype): written and verified") && !r.log.contains("rev. C") && same,
                &r.log,
            );
        }
        None => println!("SKIP t19: no sonicp zip in the config"),
    }
    // split regional sets with their parents, and a merged ga2.zip holding both clones
    let rewrite = |src: &Path, keep: &dyn Fn(u32) -> bool, prefix: &str, out: &Path| -> PathBuf {
        let mut z = zip::ZipArchive::new(fs::File::open(src).unwrap()).unwrap();
        let mut e = vec![];
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            if keep(f.crc32()) {
                let mut b = vec![];
                f.read_to_end(&mut b).unwrap();
                e.push((format!("{prefix}{}", f.name()), b));
            }
        }
        write_zip(out, &e)
    };
    let ga2j_own = [0xF1929177u32, 0xEACAFE94, 0x0FFB8203, 0x3B5B3084];
    let ga2u_own = [0x87182FEAu32, 0xAB787CF4, 0x7293D5C3, 0x0DA61782];
    let spu_own = [0x7F1BD28Fu32, 0xD954C40A];
    if let (Some(ga2z), Some(ga2jz)) = (zmap.get("ga2"), zmap.get("ga2j")) {
        let sd = work.join("split2");
        fs::create_dir_all(&sd).unwrap();
        let split_j = rewrite(ga2jz, &|c| ga2j_own.contains(&c), "", &sd.join("ga2j.zip"));
        let card = c.card("t20a");
        put(&card, &[&split_j]);
        let before = tree(&card);
        let r = c.run(&card, &[]);
        c.check(
            "t20a: split ga2j.zip alone -> ga2j NOT built, its missing parts listed, ga2 and ga2u not reported, nothing written",
            r.log.contains("(Japan): NOT built (4 of 18") && r.log.contains("mpr-14949") && !r.log.contains("(US, Rev A)") && !r.log.contains("(World, Rev B)") && tree(&card) == before,
            &r.log,
        );
        let card = c.card("t20b");
        let placed = put(&card, &[&split_j, ga2z.as_path()]);
        let r = c.run(&card, &[]);
        let d = card.join(COMMON);
        let names = names_of(&["ga2", "ga2j"]);
        let nr: Vec<&str> = names.iter().map(|n| n.as_str()).collect();
        c.check("t20b: split ga2j.zip + parent ga2.zip -> ga2 and ga2j == expected images", c.not_ref(&d, &nr).is_empty() && !d.join("ga2u_main.bin").exists(), &r.log);
        let py = c.python_same(&placed, &d, &nr);
        c.check("t20b: byte-identical to build_roms.py", py.is_ok(), &py.err().unwrap_or_default());
        // merged: the parent ga2 at the top, the clones' own parts in ga2u/ and ga2j/
        let md = work.join("merged2");
        fs::create_dir_all(&md).unwrap();
        let mut e = read_zip(ga2z);
        e.extend(read_zip(&ga2u).into_iter().filter(|(_, b)| ga2u_own.contains(&crc32(b))).map(|(n, b)| (format!("ga2u/{n}"), b)));
        e.extend(read_zip(ga2jz).into_iter().filter(|(_, b)| ga2j_own.contains(&crc32(b))).map(|(n, b)| (format!("ga2j/{n}"), b)));
        let merged = write_zip(&md.join("ga2.zip"), &e);
        let card = c.card("t21");
        let placed = put(&card, &[&merged]);
        let r = c.run(&card, &[]);
        let d = card.join(COMMON);
        let names = names_of(&["ga2u", "ga2", "ga2j"]);
        let nr: Vec<&str> = names.iter().map(|n| n.as_str()).collect();
        c.check("t21: merged ga2.zip (ga2u/ and ga2j/ inside) -> ga2, ga2u, ga2j == expected images", c.not_ref(&d, &nr).is_empty(), &r.log);
        let py = c.python_same(&placed, &d, &nr);
        c.check("t21: byte-identical to build_roms.py", py.is_ok(), &py.err().unwrap_or_default());
    } else {
        println!("SKIP t20-t21: ga2 / ga2j zips not in the config");
    }
    if let Some(spuz) = zmap.get("spidmanu") {
        let sd = work.join("split3");
        fs::create_dir_all(&sd).unwrap();
        let split_u = rewrite(spuz, &|c| spu_own.contains(&c), "", &sd.join("spidmanu.zip"));
        let card = c.card("t22");
        let placed = put(&card, &[&split_u, spid.as_path()]);
        let r = c.run(&card, &[]);
        let d = card.join(COMMON);
        let names = names_of(&["spidman", "spidmanu"]);
        let nr: Vec<&str> = names.iter().map(|n| n.as_str()).collect();
        c.check("t22: split spidmanu.zip + parent spidman.zip -> spidman and spidmanu == expected images", c.not_ref(&d, &nr).is_empty(), &r.log);
        let py = c.python_same(&placed, &d, &nr);
        c.check("t22: byte-identical to build_roms.py", py.is_ok(), &py.err().unwrap_or_default());
    } else {
        println!("SKIP t22: no spidmanu zip in the config");
    }

    // 23-25: the factory EEPROM file of the Alien3 sets
    if let Some(a3z) = zmap.get("alien3") {
        let a3 = names_of(&["alien3"]);
        let a3r: Vec<&str> = a3.iter().map(|n| n.as_str()).collect();
        // t23: a different alien3_eeprom.bin present: the images are written, only the EEPROM file is asked about; Keep keeps it,
        // Kill keeps it, Replace writes the verified image
        let card = c.card("t23");
        put(&card, &[a3z.as_path()]);
        let d = card.join(COMMON);
        fs::write(d.join("alien3_eeprom.bin"), b"the user's own EEPROM file").unwrap();
        let before = tree(&card);
        let r = c.run(&card, &["Keep the existing files"]);
        let q = r.messages[0]["Choice"]["query"].as_str().unwrap_or("").to_string();
        c.check(
            "t23a: different alien3_eeprom.bin present -> images == expected, asked about the EEPROM file only, 'Keep' -> kept",
            q.contains("alien3_eeprom.bin")
                && !q.contains("alien3_main")
                && c.not_ref(&d, &a3r[..4]).is_empty()
                && fs::read(d.join("alien3_eeprom.bin")).unwrap() == b"the user's own EEPROM file"
                && only_changed(&before, &tree(&card), &a3r[..4]).is_ok()
                && r.log.contains("alien3_eeprom.bin already present")
                && r.messages.last().unwrap() == &json!("Exit"),
            &format!("{q}\n{}", r.log),
        );
        let mid = tree(&card);
        let r = c.run(&card, &["KILL"]);
        c.check("t23b: Kill at the EEPROM question -> card unchanged", tree(&card) == mid && r.log.contains("Stopped"), &r.log);
        let r = c.run(&card, &["Replace them"]);
        c.check(
            "t23c: 'Replace them' -> alien3_eeprom.bin == the tested factory EEPROM image, nothing else changed",
            c.not_ref(&d, &a3r).is_empty() && only_changed(&mid, &tree(&card), &a3r[4..]).is_ok() && r.log.contains("alien3_eeprom.bin (128 bytes)"),
            &r.log,
        );
        // t24: the set without its EEPROM dump: a note, no file, no failure
        let sd = work.join("noeep");
        fs::create_dir_all(&sd).unwrap();
        let stripped = rewrite(a3z, &|c| c != 0x6E1D9DF3, "", &sd.join("alien3.zip"));
        let card = c.card("t24");
        let placed = put(&card, &[&stripped]);
        let before = tree(&card);
        let r = c.run(&card, &[]);
        let d = card.join(COMMON);
        c.check(
            "t24: alien3.zip without its EEPROM dump -> images == expected, a note, no alien3_eeprom.bin, no question, no failure",
            !choice(&r)
                && c.not_ref(&d, &a3r[..4]).is_empty()
                && !d.join("alien3_eeprom.bin").exists()
                && only_changed(&before, &tree(&card), &a3r[..4]).is_ok()
                && r.log.contains("(93c45_eeprom.ic76, CRC32 6e1d9df3) was not found, alien3_eeprom.bin not written")
                && !r.log.contains("FAILED")
                && r.log.contains("Done."),
            &r.log,
        );
        let py = c.python_same_absent(&placed, &d, &a3r[..4], &a3r[4..]);
        c.check("t24: byte-identical to build_roms.py (which writes no EEPROM file either)", py.is_ok(), &py.err().unwrap_or_default());
        // t25: an identical alien3_eeprom.bin with different images: one question, naming the images only; Keep -> nothing written
        let card = c.card("t25");
        put(&card, &[a3z.as_path()]);
        let d = card.join(COMMON);
        fs::write(d.join("alien3_main.bin"), b"old main").unwrap();
        let before = tree(&card);
        let r = c.run(&card, &["Keep the existing files"]);
        let q = r.messages[0]["Choice"]["query"].as_str().unwrap_or("").to_string();
        c.check(
            "t25: different alien3_main.bin present -> asked (names it only), 'Keep' -> nothing of the set written, its EEPROM file neither",
            q.contains("alien3_main.bin") && !q.contains("eeprom") && tree(&card) == before,
            &format!("{q}\n{}", r.log),
        );
    } else {
        println!("SKIP t23-t25: no alien3 zip in the config");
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

    // 26: upgrade from 0.3.0: a card already holding the 0.3.0 sets' verified files (and saves and settings), every zip present ->
    // those files untouched (contents and modification times), only the sets added since are written, nothing else changes
    let old: Vec<&str> = included.iter().copied().filter(|s| SETS_030.contains(s)).collect();
    let new: Vec<&str> = included.iter().copied().filter(|s| !SETS_030.contains(s)).collect();
    if !new.is_empty() {
        let card = c.card("t26");
        put(&card, &zmap.values().map(|z| z.as_path()).collect::<Vec<_>>());
        let d = card.join(COMMON);
        // a 0.3.0 card holds the 0.3.0 images only (no variant image); the sets that gained images since (sonic) write just those
        let old_names = names_040(&old);
        for n in &old_names {
            fs::write(d.join(n), c.refs.get(n).unwrap_or_else(|| panic!("no expected image for {n}"))).unwrap();
        }
        fs::create_dir_all(card.join("Settings/mmnbass.System32")).unwrap();
        fs::write(card.join("Settings/mmnbass.System32/settings.json"), b"{\"settings\": 1}").unwrap();
        let mtimes = |names: &[String]| -> Vec<std::time::SystemTime> { names.iter().map(|n| fs::metadata(d.join(n)).unwrap().modified().unwrap()).collect() };
        let t0 = mtimes(&old_names);
        let before = tree(&card);
        let r = c.run(&card, &[]);
        let gained: Vec<&str> = old.iter().copied().filter(|s| VARIANT_SETS.iter().any(|(p, _)| p == s)).collect();
        let new_names: Vec<String> = names_of(&included).into_iter().filter(|n| !old_names.contains(n)).collect();
        let nr: Vec<&str> = new_names.iter().map(|n| n.as_str()).collect();
        c.check(
            &format!("t26: upgrade from 0.3.0, {} sets' 0.3.0 images present -> untouched (bytes, mtimes), {} new sets + {} set(s)' new variant images written == expected, nothing else changed ({:.1} s)", old.len(), new.len(), gained.len(), r.secs),
            !choice(&r)
                && mtimes(&old_names) == t0
                && old_names.iter().all(|n| before.get(&format!("{COMMON}/{n}")) == fs::read(d.join(n)).ok().as_ref())
                && c.not_ref(&d, &nr).is_empty()
                && only_changed(&before, &tree(&card), &nr).is_ok()
                && r.log.matches("already installed and verified").count() == old.len() - gained.len()
                && r.log.matches("written and verified").count() == new.len() + gained.len(),
            &r.log,
        );
    } else {
        println!("SKIP t26: no set added since 0.3.0 among the config's zips");
    }

    // 27: upgrade from 0.4.0: a card already holding every set's 0.4.0 images (no variant image), saves and settings, every zip
    // present -> exactly the missing variant images are written (== expected), every other file untouched (bytes, mtimes)
    if included.contains(&"sonic") {
        let card = c.card("t27");
        put(&card, &zmap.values().map(|z| z.as_path()).collect::<Vec<_>>());
        let d = card.join(COMMON);
        let old_names = names_040(&included);
        for n in &old_names {
            fs::write(d.join(n), c.refs.get(n).unwrap_or_else(|| panic!("no expected image for {n}"))).unwrap();
        }
        fs::create_dir_all(card.join("Saves/segas32/mmnbass.System32")).unwrap();
        fs::write(card.join("Saves/segas32/mmnbass.System32/SegaSonic The Hedgehog (Japan, rev. C).sav"), [0x5Au8; 1164]).unwrap();
        fs::create_dir_all(card.join("Settings/mmnbass.System32")).unwrap();
        fs::write(card.join("Settings/mmnbass.System32/settings.json"), b"{\"settings\": 1}").unwrap();
        let mtimes = |names: &[String]| -> Vec<std::time::SystemTime> { names.iter().map(|n| fs::metadata(d.join(n)).unwrap().modified().unwrap()).collect() };
        let t0 = mtimes(&old_names);
        let before = tree(&card);
        let r = c.run(&card, &[]);
        let new_names: Vec<String> = names_of(&included).into_iter().filter(|n| !old_names.contains(n)).collect();
        let nr: Vec<&str> = new_names.iter().map(|n| n.as_str()).collect();
        c.check(
            &format!("t27: upgrade from 0.4.0, {} sets' images present -> untouched (bytes, mtimes); only {} written == expected; saves, settings, nothing else changed ({:.1} s)", included.len(), new_names.join(" + "), r.secs),
            !choice(&r)
                && nr.len() == 2
                && mtimes(&old_names) == t0
                && c.not_ref(&d, &nr).is_empty()
                && only_changed(&before, &tree(&card), &nr).is_ok()
                && r.log.matches("already installed and verified").count() == included.len() - 1
                && r.log.matches("written and verified").count() == 1
                && r.log.contains("not a dump of an official release"),
            &r.log,
        );
    } else {
        println!("SKIP t27: no sonic zip in the config");
    }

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
