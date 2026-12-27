#!/usr/bin/python3 -I
"""The programs an installer recompiles: the list for fulltrans.py, by the rules of crates/anathema-core/src/root.rs.

  targets.py TREE ARM (--log INSTALL.LOG | --count N) > targets.txt

aot_targets.txt alone is not the list: root.rs adds the stand-in manifests, the other names (hard links) of a listed
file, every program inside an app (since 0.2.0) and the companion app's programs, and takes away standin_keep.tsv,
the malware scanners and what isn't arm64 only. 72 of an installation's 1080 programs were missing in the
whole-system runs before 2026-12-25, 48 of 1128 on 2026-12-26. So nothing is written unless the count, and with
--log also every path, is an installation's own ("N binaries to recompile", "installed PATH").
ARM needs the companion's programs under Applications/Anathema.app/Contents/MacOS."""
import argparse, hashlib, re, sys
from pathlib import Path

ARM64 = (0x100000C).to_bytes(4, "little")
APP = "Applications/Anathema.app/Contents/MacOS/"


def arm_only(p):
    with open(p, "rb") as f:
        d = f.read(4096)
    if d[:4] == b"\xcf\xfa\xed\xfe":
        return d[4:8] == ARM64
    if d[:4] == b"\xca\xfe\xba\xbe":
        n = int.from_bytes(d[4:8], "big")
        return 0 < n < 20 and all(d[8 + 20 * i:12 + 20 * i] == ARM64[::-1] for i in range(n))
    return False


def listed(tree):
    """root.rs's aot_list("all")"""
    lines = lambda p: [l.strip() for l in open(tree / "tools/m27" / p) if l.strip() and not l.startswith("#")]
    out = set(lines("r273/pipeline/aot_targets.txt"))
    template = re.search(r'const TEMPLATE\b[^=]*=\s*"([^"]*)"', (tree / "crates/anathema-core/src/root.rs").read_text())
    for m in ("tahoe_x86.sha256", "tahoe_x86b.sha256"):
        for l in lines("r273/pipeline/manifests/" + m):
            p = l.split(None, 1)[1]
            while p.startswith("./"):
                p = p[2:]
            out.add(p.removeprefix(template[1]) if template else p)
    return out - keep(tree)


def keep(tree):
    return {l.split("\t")[0] for l in open(tree / "tools/m27/aot/standin_keep.tsv") if l.strip() and not l.startswith("#")}


def in_apps(tree, have):
    """root.rs's Targets::wants: with "all" every program inside an app too, but the scanners and standin_keep.tsv"""
    src = (tree / "crates/anathema-core/src/root.rs").read_text()
    if "fn in_app(" not in src:      # trees before that rule
        return set()
    scanners = re.search(r'const SCANNERS\b[^=]*=\s*"([^"]*)"', src)[1]
    out = keep(tree)
    return {r for r in have if any(d.endswith(".app") for d in r.split("/")[:-1]) and not r.startswith(scanners) and r not in out}


def programs(tree, arm):
    have = {str(p.relative_to(arm)): p for p in arm.rglob("*") if p.is_file() and not p.is_symlink() and arm_only(p)}
    want = listed(tree) | in_apps(tree, have)
    # a copy of the system has no hard links any more: the other names are the files with the same content
    same = {}
    for r, p in have.items():
        same.setdefault(p.stat().st_size, []).append(r)
    sha = lambda r: hashlib.sha256(have[r].read_bytes()).digest()
    out = {r for r in have if r in want or r.startswith(APP)}
    for rs in same.values():
        if len(rs) > 1 and any(r in want for r in rs):
            known = {sha(r) for r in rs if r in want}
            out |= {r for r in rs if r not in want and sha(r) in known}
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("tree", type=Path)
    ap.add_argument("arm", type=Path)
    how = ap.add_mutually_exclusive_group(required=True)
    how.add_argument("--log", type=Path)
    how.add_argument("--count", type=int)
    a = ap.parse_args()
    got, bad = programs(a.tree, a.arm), []
    n = a.count
    if a.log:
        text = a.log.read_text(errors="replace")
        m = re.findall(r"(\d+) binaries to recompile", text)
        if not m:
            sys.exit(f"{a.log}: no line 'N binaries to recompile'")
        n = int(m[-1])
        bad = sorted(got - set(re.findall(r" installed (.+)", text)))
    if len(got) != n or bad:
        sys.exit(f"{len(got)} programs by the rules, {n} in the installation; not installed: {bad[:10]}\n"
                 "ARM lacks files, or root.rs's rules changed: no list written")
    print(f"# programs: {n}", *sorted(got), sep="\n")


if __name__ == "__main__":
    main()
