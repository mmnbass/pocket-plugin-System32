#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Write THIRD_PARTY_NOTICES.txt: the copyright and licence notices of everything linked into plugin.wasm.

    python3 tools/gen_notices.py            write THIRD_PARTY_NOTICES.txt
    python3 tools/gen_notices.py --check    exit 1 unless the committed file equals what would be written

Three parts, all from local, pinned inputs (no network; the output depends only on Cargo.lock, the crate sources in the cargo
registry, the Rust toolchain and notices/):
  1. every crate linked into plugin.wasm: the normal (non-build, non-dev) dependencies of system32-roms for wasm32-wasip1,
     without proc-macro crates and what only they use (those run in the compiler and are not part of the binary); each crate's
     own licence / copyright / notice files, verbatim;
  2. the Rust standard library of the toolchain (its own COPYRIGHT-library notice: the in-tree statement, the licence texts it
     names, and the entries of the out-of-tree crates whose names are crates of the wasm32-wasip1 sysroot);
  3. wasi-libc, the C runtime of the wasm32-wasip1 target (notices/wasi-libc/, copied from its source at the pinned commit).
Fails if a linked crate ships no licence file, so a new dependency cannot be released without its notice.
"""
import html, json, os, re, subprocess, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "THIRD_PARTY_NOTICES.txt"
TARGET = "wasm32-wasip1"
ROOT_PKG = "system32-roms"
LIC_RE = re.compile(r"^(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)([-._].*)?$", re.I)
SYSROOT_SKIP = {"test", "getopts", "proc_macro", "sysroot", "std", "core", "alloc", "panic_abort", "panic_unwind", "unwind",
                "compiler_builtins", "std_detect", "rustc_std_workspace_core", "rustc_std_workspace_alloc",
                "rustc_std_workspace_std", "self-contained"}   # in-tree (covered by the in-tree statement) or not linked
RULE = "=" * 100

def run(*a):
    return subprocess.run(a, cwd=ROOT, check=True, capture_output=True, text=True).stdout

def linked_crates():
    md = json.loads(run("cargo", "metadata", "--format-version", "1", "--locked", "--offline", "--filter-platform", TARGET))
    pk = {p["id"]: p for p in md["packages"]}
    nodes = {n["id"]: n for n in md["resolve"]["nodes"]}
    is_pm = lambda i: any("proc-macro" in t["kind"] for t in pk[i]["targets"])
    root = next(i for i, p in pk.items() if p["name"] == ROOT_PKG)
    seen, todo = set(), [root]
    while todo:
        i = todo.pop()
        for d in nodes[i]["deps"]:
            if not any(k["kind"] is None for k in d["dep_kinds"]): continue      # build / dev only
            if is_pm(d["pkg"]) or d["pkg"] in seen: continue
            seen.add(d["pkg"]); todo.append(d["pkg"])
    return sorted((pk[i] for i in seen), key=lambda p: (p["name"], p["version"]))

def crate_part():
    out = []
    for p in linked_crates():
        d = Path(p["manifest_path"]).parent
        files = sorted(f for f in os.listdir(d) if LIC_RE.match(f) and (d / f).is_file())
        if p.get("license_file") and p["license_file"] not in files: files.append(p["license_file"])
        if not files:   # the crate package ships none: a copy from its repository, vendored for exactly this version
            d = ROOT / "notices/crates" / f"{p['name']}-{p['version']}"
            files = sorted(f for f in os.listdir(d)) if d.is_dir() else []
        if not files: sys.exit(f"gen_notices: {p['name']} {p['version']} ships no licence file: vendor it in "
                               f"notices/crates/{p['name']}-{p['version']}/ (LICENSE + SOURCE.txt) first")
        out += [RULE, f"{p['name']} {p['version']}", f"License: {p.get('license') or '(see files)'}",
                f"Source: {p.get('repository') or 'https://crates.io/crates/' + p['name']}"]
        if p.get("authors"): out.append("Authors: " + "; ".join(p["authors"]))
        for f in files:
            out += ["", f"--- {f} ---", (d / f).read_text(encoding="utf-8", errors="replace").rstrip()]
        out.append("")
    return out

def text(h):
    h = re.sub(r"<(br|/p|/h[1-6]|/li|/summary)[^>]*>", "\n", h)
    t = html.unescape(re.sub(r"<[^>]+>", "", h))
    return re.sub(r"\n[ \t]*\n(?:[ \t]*\n)+", "\n\n", "\n".join(l.rstrip() for l in t.splitlines())).strip()

def std_part():
    sysroot = Path(run("rustc", "--print", "sysroot").strip())
    ver = run("rustc", "--version").strip()
    doc = sysroot / "share/doc/rust"
    h = (doc / "COPYRIGHT-library.html").read_text(encoding="utf-8")
    i_short, i_tree, i_out = h.index('id="short-version"'), h.index('id="in-tree-files"'), h.index('id="out-of-tree-dependencies"')
    names = set()
    for f in os.listdir(sysroot / "lib/rustlib" / TARGET / "lib"):
        m = re.match(r"lib(.+?)-[0-9a-f]+\.rlib$", f)
        if m and m.group(1) not in SYSROOT_SKIP: names.add(m.group(1).replace("_", "-"))
    heads = [(m.start(), m.group(1)) for m in re.finditer(r"<h3>📦 ([^<]+)</h3>", h)]
    entries = []
    for k, (s, nv) in enumerate(heads):
        e = heads[k + 1][0] if k + 1 < len(heads) else h.index("</body>")
        nm = re.match(r"(.+?)-\d", nv).group(1)
        if nm.replace("_", "-") in names: entries.append(text(h[s:e]))
    out = [RULE, f"The Rust Standard Library ({ver}), as linked for {TARGET}",
           "From the toolchain's own notice (share/doc/rust/COPYRIGHT-library.html): its statement, the in-tree files, and the",
           "entries of the out-of-tree crates whose names are crates of the wasm32-wasip1 standard library.", "",
           text(h[h.rindex("<h2", 0, i_short):i_out])]
    for lic in ("Apache-2.0", "MIT", "Unicode-3.0", "LLVM-exception", "BSD-2-Clause"):
        out += ["", f"--- licence text {lic} (share/doc/rust/licenses/{lic}.txt) ---", (doc / "licenses" / f"{lic}.txt").read_text().rstrip()]
    out += ["", "Out-of-tree crates of the standard library:", ""] + ["\n" + e for e in entries] + [""]
    return out

def wasi_part():
    d = ROOT / "notices/wasi-libc"
    out = [RULE, "wasi-libc (the C runtime of the wasm32-wasip1 target, linked into plugin.wasm)",
           (d / "SOURCE.txt").read_text().rstrip()]
    for f in sorted(p for p in d.rglob("*") if p.is_file() and p.name != "SOURCE.txt"):
        out += ["", f"--- {f.relative_to(d)} ---", f.read_text(encoding="utf-8", errors="replace").rstrip()]
    return out + [""]

def build():
    head = ["Third-party notices for plugin.wasm (Sega System 32 ROMs plugin)", "",
            "plugin.wasm is GPL-3.0-or-later (LICENSE). It also contains the third-party software below, each under its own",
            "licence. This file is generated by tools/gen_notices.py; do not edit it by hand.", ""]
    return "\n".join(head + crate_part() + std_part() + wasi_part()).rstrip() + "\n"

if __name__ == "__main__":
    s = build()
    if "--check" in sys.argv[1:]:
        cur = OUT.read_text(encoding="utf-8") if OUT.exists() else ""
        if cur != s: sys.exit("gen_notices --check: THIRD_PARTY_NOTICES.txt is out of date (run tools/gen_notices.py)")
        print("THIRD_PARTY_NOTICES.txt up to date")
    else:
        OUT.write_text(s, encoding="utf-8"); print(f"wrote {OUT.name} ({len(s):,} bytes)")
