#!/usr/bin/env python3
"""The Wi-Fi firmware that goes onto the installed macOS, with its makers' licences, for the installer's firmware pack.

crates/anathema-core/data/firmware.json names the files by size and sha256. This takes every file of every card that is
not switched off, the licences of those files and the notices of those licences, under the names `anathema-core
firmware --from` looks for (the file's, the licence's, the notice's path with "-" for "/"), and nothing that is not
the pinned file.

    macfw.py DIR [--licenses LDIR]   fill DIR; also put the licences into LDIR
    macfw.py DIR --check             check that DIR has every file, without the network

ANATHEMA_MACFW: a folder that already has the files, under those names, instead of downloading them.
"""
import argparse
import hashlib
import json
import os
import subprocess
import sys

LIST = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../../../../crates/anathema-core/data/firmware.json")


def wanted(listing):
    """-> [(name, path in linux-firmware, sha256, size or None, is a licence)]"""
    names = {f for c in listing["cards"] if c.get("on") is not False for f in c["files"]}
    files = [f for f in listing["files"] if f["file"] in names]
    missing = names - {f["file"] for f in files}
    if missing:
        sys.exit(f"macfw.py: the list has no file {sorted(missing)}")
    used = {f["licence"] for f in files}
    licences = [x for x in listing["licences"] if x["name"] in used]
    if used - {x["name"] for x in licences}:
        sys.exit(f"macfw.py: the list has no licence {sorted(used - {x['name'] for x in licences})}")
    out = [(f["file"], f["path"], f["sha256"], f["size"], False) for f in files]
    out += [(x["name"], x["path"], x["sha256"], None, True) for x in licences]
    out += [(n["path"].replace("/", "-"), n["path"], n["sha256"], None, False) for x in licences for n in x.get("notices", [])]
    return out


def wrong(path, sha, size):
    """why `path` is not the pinned file, or None"""
    try:
        with open(path, "rb") as f:
            data = f.read()
    except OSError:
        return "is missing"
    if size is not None and len(data) != size:
        return f"has {len(data)} bytes, not {size}"
    if hashlib.sha256(data).hexdigest() != sha:
        return "is not the pinned file"
    return None


def fetch(sources, path, target):
    for base in sources:
        if subprocess.run(["curl", "-fsSL", "-A", "curl", "--retry", "3", "-o", target, base.replace("%s", path)]).returncode == 0:
            return
    sys.exit(f"macfw.py: {path} could not be downloaded")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("dir")
    ap.add_argument("--check", action="store_true")
    ap.add_argument("--licenses")
    ap.add_argument("--list", default=LIST)
    a = ap.parse_args()
    with open(a.list) as f:
        listing = json.load(f)
    have = os.environ.get("ANATHEMA_MACFW")
    if not a.check:
        os.makedirs(a.dir, exist_ok=True)
    total = 0
    for name, path, sha, size, is_licence in wanted(listing):
        target = os.path.join(a.dir, name)
        if not a.check and wrong(target, sha, size):
            if have:
                source = os.path.join(have, name)
                why = wrong(source, sha, size)
                if why:
                    sys.exit(f"macfw.py: {source} {why}")
                with open(source, "rb") as i, open(target, "wb") as o:
                    o.write(i.read())
            else:
                fetch(listing["sources"], path, target)
        why = wrong(target, sha, size)
        if why:
            sys.exit(f"macfw.py: {target} {why}")
        total += os.path.getsize(target)
        if is_licence and a.licenses:
            text = open(target, "rb").read()
            there = os.path.join(a.licenses, name)
            if not os.path.exists(there):
                os.makedirs(a.licenses, exist_ok=True)
                with open(there, "wb") as o:
                    o.write(text)
            elif open(there, "rb").read() != text:
                sys.exit(f"macfw.py: {there} is another text than the licence {name} of the firmware list")
    print(f"macOS Wi-Fi firmware: {len(wanted(listing))} files, {total / 1048576:.1f} MiB, all the pinned ones")


if __name__ == "__main__":
    main()
