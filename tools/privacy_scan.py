#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Fail if release files contain the builder's identity or local filesystem paths.

    python3 tools/privacy_scan.py [--patterns FILE] [--allow FILE] [--public FILE] <file-or-dir> ...

The identity is taken from the machine that runs the scan (nothing personal is stored in this repository): the home directory,
the cargo and rustup homes, the current directory, the login name, the full name (passwd), the host names, and the git
user.name / user.email (a GitHub noreply address is allowed). --patterns adds private literal strings, one per line.
Generic checks: absolute home-directory paths (/Users/<x>/, /home/<x>/, C:\\Users\\<x>\\, \\\\?\\ paths) and /private/var,
/var/folders, /tmp build paths. Text and binary files are both scanned (ASCII and UTF-16LE).
--public FILE: the maintainer's intentional public identity (e.g. the name and handle used for attribution), one literal per
line: never a finding, and removed from the identity strings above (a full name that is public on purpose is not a leak). It
never covers machine information: a login name, home directory, host name or local path stays a finding even if it contains a
public string.
--allow FILE: reviewed exceptions, one per line "<path glob> <regex>": a local-path finding whose file matches the glob and whose
matched text matches the regex is reported as allowed (identity findings can never be allowed).
Exit 0 = clean, 1 = findings (each printed with file, offset and a short context).
"""
import fnmatch, getpass, os, pwd, re, socket, subprocess, sys
from pathlib import Path

_U, _H, _V = b"Us" + b"ers", b"ho" + b"me", b"va" + b"r/folders/"     # split so this file does not match itself
GENERIC = [b"/" + _U + rb"/[^/\s\"'<>]+/", b"/" + _H + rb"/[^/\s\"'<>]+/", rb"[A-Za-z]:\\\\?" + _U + rb"\\\\?[^\\\s\"'<>]+",
           b"/private/" + _V, b"/" + _V, b"/private/" + b"tmp/", b"/" + b"tmp/" + rb"[A-Za-z0-9._-]+/target/"]

def git(k):
    try: return subprocess.run(["git", "config", "--get", k], capture_output=True, text=True).stdout.strip()
    except OSError: return ""

def identity(extra, public=()):
    lits = set()
    home = os.path.expanduser("~"); user = getpass.getuser()
    for v in (home, os.environ.get("CARGO_HOME", ""), os.environ.get("RUSTUP_HOME", ""), os.getcwd(), user):
        if v and len(v) >= 3: lits.add(v)
    try:
        g = pwd.getpwnam(user).pw_gecos.split(",")[0].strip()
        if g and len(g) >= 3: lits.add(g)     # the full name; single words would match third-party authors: use --patterns
    except KeyError: pass
    for h in {socket.gethostname(), socket.gethostname().split(".")[0]}:
        if h and len(h) >= 3 and h.lower() not in ("localhost",): lits.add(h)
    n, e = git("user.name"), git("user.email")
    noreply = e.endswith("@users.noreply.github.com")   # a noreply address: user.name is the public identity, allowed
    if n and len(n) >= 3 and not noreply: lits.add(n)
    if e and not noreply: lits.add(e)
    if extra:
        lits.update(l.strip() for l in Path(extra).read_text().splitlines() if l.strip() and not l.startswith("#"))
    pub = {p.lower() for p in public}
    return sorted((l for l in lits if l.lower() not in pub), key=len, reverse=True)

def files(args):
    for a in args:
        p = Path(a)
        if p.is_dir():
            for f in sorted(p.rglob("*")):
                if f.is_file() and ".git" not in f.parts: yield f
        elif p.is_file(): yield p

def main(a):
    opt = lambda k: a[a.index(k) + 1] if k in a else None
    extra, allow_f, public_f = opt("--patterns"), opt("--allow"), opt("--public")
    OPTS = ("--patterns", "--allow", "--public")
    targets = [x for i, x in enumerate(a) if x not in OPTS and (i == 0 or a[i - 1] not in OPTS)]
    public = [l.strip() for l in Path(public_f).read_text().splitlines() if l.strip() and not l.startswith("#")] if public_f else []
    allow = []
    if allow_f:
        for l in Path(allow_f).read_text().splitlines():
            if l.strip() and not l.startswith("#"):
                g, r = l.split(None, 1); allow.append((g, re.compile(r.strip().encode())))
    if not targets: sys.exit(__doc__)
    lits = identity(extra, public)
    pats = [(re.escape(l.encode()), "identity") for l in lits] + [(re.escape(l.encode("utf-16-le")), "identity (UTF-16)") for l in lits]
    pats += [(g, "local path") for g in GENERIC]
    rx = [(re.compile(p, re.I), why) for p, why in pats]
    n_files = n_hits = n_allowed = 0
    for f in files(targets):
        b = f.read_bytes(); n_files += 1
        for r, why in rx:
            for m in r.finditer(b):
                end = b[m.start():m.end() + 80]
                if why == "local path" and any(fnmatch.fnmatch(str(f), g) and ar.match(end) for g, ar in allow):
                    n_allowed += 1; continue
                n_hits += 1
                ctx = b[max(0, m.start() - 20):m.end() + 20].decode("latin-1").encode("unicode_escape").decode()
                print(f"FINDING {why}: {f} @ {m.start():#x}: ...{ctx}...")
                if n_hits > 200: sys.exit("too many findings")
    print(f"privacy scan: {n_files} file(s), {len(lits)} identity string(s), {len(public)} public identity string(s) allowed, {n_hits} finding(s), "
          f"{n_allowed} allowed by reviewed exceptions")
    return 1 if n_hits else 0

if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
