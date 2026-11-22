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
    return ["part", st[1]] if st[0] == "part" else ["inter", st[1], [[c, m] for c, m in st[2]]]
print(json.dumps({"order": list(b.ORDER), "games": [
    {"id": gid, "title": g["title"], "sets": g["sets"], "parts": [[c, n, s] for c, (n, s) in g["parts"].items()],
     "images": [[k, [step(st) for st in g["images"][k][0]], g["images"][k][1], g["images"][k][2]] for k in b.ORDER]}
    for gid, g in b.GAMES.items()]}))
"#;

fn rust_tables() -> Value {
    let step = |s: &Step| match s {
        Step::Part(c) => json!(["part", c]),
        Step::Inter(w, m) => json!(["inter", w, m.iter().map(|(c, m)| json!([c, m])).collect::<Vec<_>>()]),
    };
    json!({"order": rom::ORDER, "games": rom::games().iter().map(|g| json!({
        "id": g.id, "title": g.title, "sets": g.sets,
        "parts": g.parts.iter().map(|(c, n, s)| json!([c, n, s])).collect::<Vec<_>>(),
        "images": g.images.iter().map(|i| json!([i.kind, i.steps.iter().map(step).collect::<Vec<_>>(), i.size, i.sha256])).collect::<Vec<_>>(),
    })).collect::<Vec<_>>()})
}

#[test]
fn tables_equal_build_roms_py() {
    let out = Command::new("python3").args(["-I", "-c", DUMP]).arg(common::build_roms_py()).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let py: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(rust_tables(), py, "the plugin's tables differ from build_roms.py's GAMES");
}

/// Python's own build() on random part data (its SHA-256 check neutralised, since random data cannot match the tested images),
/// against the plugin's assemble(): every image of both games must be byte-identical.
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
    for (gi, g) in rom::games().iter().enumerate() {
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
