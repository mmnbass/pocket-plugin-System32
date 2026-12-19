// SPDX-License-Identifier: GPL-3.0-or-later
//! The plugin's tables and image assembly against the reference tool build_roms.py itself (no ROM data needed).
mod common;
use plugin::rom::{self, Found, Step};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::Command;

const DUMP: &str = r#"
import importlib.util, json, sys
spec = importlib.util.spec_from_file_location("b", sys.argv[1]); b = importlib.util.module_from_spec(spec); spec.loader.exec_module(b)
def step(st):
    if st[0] == "part": return ["part", st[1]]
    if st[0] == "fill": return ["fill", st[1], st[2]]
    assert st[0] == "inter", st
    return ["inter", st[1], [[c, m] for c, m in st[2]]]
print(json.dumps({"order": list(b.ORDER), "games": [
    {"id": gid, "title": g["title"], "sets": g["sets"], "untested": bool(g.get("untested", False)),
     "parts": [[c, n, s] for c, (n, s) in g["parts"].items()],
     "eeprom": list(g["eeprom"]) if "eeprom" in g else None,
     "images": [[k, [step(st) for st in g["images"][k][0]], g["images"][k][1], g["images"][k][2]] for k in b.ORDER],
     "variants": [[k, t, [[o, h] for o, h in p], s] for k, (t, p, s) in g.get("variants", {}).items()],
     "protected": list(g["protected"]) if "protected" in g else None}
    for gid, g in b.GAMES.items()]}))
"#;

fn rust_tables() -> Value {
    let step = |s: &Step| match s {
        Step::Part(c) => json!(["part", c]),
        Step::Inter(w, m) => json!(["inter", w, m.iter().map(|(c, m)| json!([c, m])).collect::<Vec<_>>()]),
        Step::Fill(n, v) => json!(["fill", n, v]),
    };
    json!({"order": rom::ORDER, "games": rom::all_games().iter().map(|g| json!({
        "id": g.id, "title": g.title, "sets": g.sets, "untested": g.untested,
        "parts": g.parts.iter().map(|(c, n, s)| json!([c, n, s])).collect::<Vec<_>>(),
        "eeprom": g.eeprom.map(|(c, n, s)| json!([c, n, s])),
        "images": g.images.iter().map(|i| json!([i.kind, i.steps.iter().map(step).collect::<Vec<_>>(), i.size, i.sha256])).collect::<Vec<_>>(),
        "variants": rom::variants(g.id).iter().map(|v| json!([v.kind, v.title, v.patches.iter().map(|(o, h)| json!([o, h])).collect::<Vec<_>>(), v.sha256])).collect::<Vec<_>>(),
        "protected": rom::protected(g.id).map(|(a, b)| json!([a, b])),
    })).collect::<Vec<_>>()})
}

#[test]
fn tables_equal_build_roms_py() {
    let out = Command::new("python3").args(["-I", "-c", DUMP]).arg(common::build_roms_py()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let py: Value = serde_json::from_slice(&out.stdout).unwrap();
    if let Ok(d) = std::env::var("S32_TABLES_DUMP") {
        std::fs::write(format!("{d}/rust.json"), serde_json::to_string_pretty(&rust_tables()).unwrap()).unwrap();
        std::fs::write(format!("{d}/py.json"), serde_json::to_string_pretty(&py).unwrap()).unwrap();
    }
    assert_eq!(rust_tables(), py, "the plugin's tables differ from build_roms.py's GAMES");
}

/// Python's own build() on random part data (its SHA-256 check neutralised, since random data cannot match the tested images),
/// against the plugin's assemble(): every image of every set (gated ones included) must be byte-identical.
const PY_BUILD: &str = r#"
import importlib.util, sys, pathlib
spec = importlib.util.spec_from_file_location("b", sys.argv[1]); b = importlib.util.module_from_spec(spec); spec.loader.exec_module(b)
class Any(str):
    def __eq__(self, o): return True
    def __ne__(self, o): return False
    __hash__ = str.__hash__
class FakeSha:
    def __init__(self, d): pass
    def hexdigest(self): return Any("x")
b.hashlib = type("H", (), {"sha256": FakeSha})
d = pathlib.Path(sys.argv[2]); gid = sys.argv[3]
found = {int(p.stem, 16): (p.read_bytes(), p.name) for p in d.glob("*.part")}
imgs, missing, wrong = b.build(gid, found)
assert imgs is not None, (missing, wrong)
for k, v in imgs.items(): (d / f"{gid}_{k}.py.bin").write_bytes(v)
"#;

#[test]
fn assembly_byte_identical_to_python_on_random_parts() {
    for (gi, g) in rom::all_games().iter().enumerate() {
        let d = common::workdir("asm");
        let mut found = HashMap::new();
        for (pi, &(crc, _, size)) in g.parts.iter().enumerate() {
            let data = common::bytes((gi * 100 + pi) as u64 + 1, size);
            std::fs::write(d.join(format!("{crc:08x}.part")), &data).unwrap();
            found.insert(crc, Found { data, source: String::new() });
        }
        let out = Command::new("python3").args(["-I", "-c", PY_BUILD]).arg(common::build_roms_py()).arg(&d).arg(g.id).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        for img in &g.images {
            let rs = rom::assemble(img, &found).unwrap();
            let py = std::fs::read(d.join(format!("{}_{}.py.bin", g.id, img.kind))).unwrap();
            assert_eq!(rs.len(), img.size, "{} {} size", g.id, img.kind);
            assert!(rs == py, "{} {}: plugin and build_roms.py assemble different bytes", g.id, img.kind);
        }
        std::fs::remove_dir_all(&d).unwrap();
    }
}

/// build_roms.py's own-part rule (a set none of whose own parts was supplied is skipped quietly), against the plugin's own_parts().
const PY_OWN: &str = r#"
import importlib.util, json, sys
spec = importlib.util.spec_from_file_location("b", sys.argv[1]); b = importlib.util.module_from_spec(spec); spec.loader.exec_module(b)
print(json.dumps({game: [c for c in g["parts"] if not any(c in o["parts"] for n, o in b.GAMES.items() if n != game)] for game, g in b.GAMES.items()}))
"#;

#[test]
fn own_parts_equal_build_roms_py() {
    let out = Command::new("python3").args(["-I", "-c", PY_OWN]).arg(common::build_roms_py()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let py: Value = serde_json::from_slice(&out.stdout).unwrap();
    let all = rom::all_games();
    let rs: serde_json::Map<String, Value> = all.iter().map(|g| (g.id.to_string(), json!(rom::own_parts(g, &all)))).collect();
    assert_eq!(Value::Object(rs), py);
    // every set has own parts, so every set can be recognised on its own
    assert!(all.iter().all(|g| !rom::own_parts(g, &all).is_empty()));
}

#[test]
fn the_gate_excludes_exactly_the_prototype() {
    let ids: Vec<&str> = rom::games().iter().map(|g| g.id).collect();
    let mut want = vec![
        "ga2u", "spidman", "sonic", "ga2", "ga2j", "spidmanu", "spidmanj", "svf", "svs", "jleague", "jleagueo", "darkedge", "darkedgej",
        "brival", "brivalj", "dbzvrvs", "svfo", "alien3", "alien3u", "alien3j",
    ];
    if rom::INCLUDE_SONICP {
        want.insert(3, "sonicp");
    }
    assert_eq!(ids, want);
    // every included set has a hardware-tested SHA-256 for all four images (the prototype too, since 0.2.0)
    for g in rom::games() {
        assert!(!g.untested, "{}", g.id);
        assert!(g.images.iter().all(|i| i.sha256.is_some()), "{}", g.id);
    }
    let names = rom::output_names();
    let eeproms = rom::games().iter().filter(|g| g.eeprom.is_some()).count();
    let variants: usize = rom::games().iter().map(|g| rom::variants(g.id).len()).sum();
    assert_eq!(variants, 2);
    assert_eq!(names.len(), want.len() * 4 + eeproms + variants);
    assert!(names.contains(&"sonic_en_main.bin".to_string()) && names.contains(&"sonic_enr_main.bin".to_string()));
    assert_eq!(names.iter().any(|n| n.starts_with("sonicp_")), rom::INCLUDE_SONICP);
    // exactly the three Alien3 sets have a factory EEPROM file, and it is among the names the plugin may write
    let with: Vec<&str> = rom::all_games().iter().filter(|g| g.eeprom.is_some()).map(|g| g.id).collect();
    assert_eq!(with, ["alien3", "alien3u", "alien3j"]);
    for id in with {
        assert!(names.contains(&rom::eeprom_name(id)), "{id}");
    }
}

#[test]
fn interleave_rejects_unequal_parts_and_bad_maps() {
    assert!(rom::interleave(16, &[(&[1, 2, 3, 4], "01"), (&[1, 2], "10")]).is_err());
    assert!(rom::interleave(16, &[(&[1, 2], "03")]).is_err());
    assert!(rom::interleave(16, &[(&[1, 2], "0x")]).is_err());
    assert_eq!(rom::interleave(16, &[(&[1, 2], "01"), (&[3, 4], "10")]).unwrap(), vec![1, 3, 2, 4]);
}

#[test]
fn thousands_matches_python() {
    for (n, s) in [(0, "0"), (999, "999"), (1000, "1,000"), (65536, "65,536"), (16777216, "16,777,216")] {
        assert_eq!(rom::thousands(n), s);
    }
}

/// build_roms.py's own main() writes <set>_eeprom.bin from a synthetic 128-byte dump (its CRC32 forged to the table's; its SHA-256
/// checks neutralised as in PY_BUILD, the images from random parts with forged CRCs): the plugin's word swap must give the same
/// bytes, and its checks must accept exactly that image when the expected SHA-256 is the image's own.
const PY_EEPROM: &str = r#"
import importlib.util, sys, pathlib
spec = importlib.util.spec_from_file_location("b", sys.argv[1]); b = importlib.util.module_from_spec(spec); spec.loader.exec_module(b)
class Any(str):
    def __eq__(self, o): return True
    def __ne__(self, o): return False
    __hash__ = str.__hash__
class FakeSha:
    def __init__(self, d): pass
    def hexdigest(self): return Any("x")
b.hashlib = type("H", (), {"sha256": FakeSha})
sys.exit(b.main([sys.argv[2], "--out", sys.argv[3], "--game", sys.argv[4]]))
"#;

#[test]
fn eeprom_byte_identical_to_python_on_synthetic_data() {
    let g = rom::all_games().into_iter().find(|g| g.id == "alien3").unwrap();
    let (crc, _, _) = g.eeprom.unwrap();
    let d = common::workdir("eep-py");
    let src = d.join("set");
    let out = d.join("out");
    std::fs::create_dir_all(&src).unwrap();
    for (i, &(c, _, size)) in g.parts.iter().enumerate() {
        std::fs::write(src.join(format!("{c:08x}.part")), common::part(500 + i as u64, size, c)).unwrap();
    }
    let raw = common::part(600, rom::EEPROM_SIZE, crc);
    std::fs::write(src.join("eeprom.part"), &raw).unwrap();
    let r = Command::new("python3").args(["-I", "-c", PY_EEPROM]).arg(common::build_roms_py()).arg(&src).arg(&out).arg("alien3").output().unwrap();
    assert!(r.status.success(), "{}{}", String::from_utf8_lossy(&r.stdout), String::from_utf8_lossy(&r.stderr));
    let py = std::fs::read(out.join("alien3_eeprom.bin")).unwrap();
    let rs = rom::swap_words(&raw);
    assert!(py == rs, "the plugin's word swap differs from build_roms.py's");
    assert_ne!(rs, raw);
    assert_eq!(rom::eeprom_image(&raw, "x", "alien3_eeprom.bin", &rom::sha256_hex(&py)).unwrap(), py);
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn eeprom_word_swap_and_checks() {
    let raw: Vec<u8> = (0..rom::EEPROM_SIZE as u8).collect();
    let img = rom::swap_words(&raw);
    let want: Vec<u8> = (0..64u8).flat_map(|w| [2 * w + 1, 2 * w]).collect();
    assert_eq!(img, want, "the two bytes of every 16-bit word are swapped");
    let sha = rom::sha256_hex(&img);
    assert_eq!(rom::eeprom_image(&raw, "z.zip:e", "x_eeprom.bin", &sha).unwrap(), img);
    let e = rom::eeprom_image(&raw, "z.zip:e", "x_eeprom.bin", &rom::sha256_hex(&raw)).unwrap_err();
    assert!(e.contains("does not match the tested factory EEPROM image") && e.contains(&sha), "{e}");
    for n in [0, 127, 129, 256] {
        let e = rom::eeprom_image(&vec![0; n], "z.zip:e", "x_eeprom.bin", &sha).unwrap_err();
        assert_eq!(e, format!("z.zip:e: {n} bytes, expected 128"));
    }
}
