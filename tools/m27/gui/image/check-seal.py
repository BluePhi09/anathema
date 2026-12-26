#!/usr/bin/env python3
"""check-seal.py APP: does the signature of our companion app hold? What `codesign --verify --strict` looks at, for a bundle of
plain files signed ad hoc: every page of its programs, Info.plist and CodeResources in the main program's signature, every file of
the bundle in CodeResources (programs by the hash of their signature). Ends with 1 and the reasons if not."""
import hashlib
import os
import plistlib
import struct
import sys


def directory(path, bad):
    """The program's code directory; its pages are compared on the way."""
    b = open(path, "rb").read()
    if b[:4] != b"\xcf\xfa\xed\xfe":
        raise SystemExit(f"{path}: not a thin 64-bit program")
    at, off = 32, None
    for _ in range(struct.unpack_from("<I", b, 16)[0]):
        cmd, size = struct.unpack_from("<II", b, at)
        if cmd == 0x1D:
            off = struct.unpack_from("<I", b, at + 8)[0]
        at += size
    if off is None:
        raise SystemExit(f"{path}: not signed")
    p = off + struct.unpack_from(">II", b, off + 12)[1]
    cd = b[p : p + struct.unpack_from(">I", b, p + 4)[0]]
    hashes, _, special, pages, limit = struct.unpack_from(">IIIII", cd, 16)
    page = 1 << cd[39]
    if limit != off or pages != -(-limit // page):
        bad.append(f"{path}: the signature does not cover the whole program")
    for i in range(pages):
        if hashlib.sha256(b[i * page : min((i + 1) * page, limit)]).digest() != cd[hashes + 32 * i : hashes + 32 * i + 32]:
            bad.append(f"{path}: page {i} was changed after signing")
    return cd, {s: cd[hashes - 32 * s : hashes - 32 * s + 32] for s in range(1, special + 1)}


def check(app):
    bad, root = [], os.path.join(app, "Contents")
    main = "MacOS/" + os.path.basename(os.path.normpath(app))[: -len(".app")]
    seal = os.path.join(root, "_CodeSignature/CodeResources")
    _, slots = directory(os.path.join(root, main), bad)
    for slot, name in ((1, "Info.plist"), (3, "_CodeSignature/CodeResources")):
        if slots.get(slot) != hashlib.sha256(open(os.path.join(root, name), "rb").read()).digest():
            bad.append(f"{name} is not the one that was signed")
    files = plistlib.load(open(seal, "rb"))["files2"]
    there = set()
    for d, _, names in os.walk(root):
        there |= {os.path.relpath(os.path.join(d, n), root) for n in names}
    there -= {main, "Info.plist", "PkgInfo", "_CodeSignature/CodeResources"}
    bad += [f"{n}: not in the seal" for n in sorted(there - set(files))] + [f"{n}: sealed, but missing" for n in sorted(set(files) - there)]
    for n in sorted(there & set(files)):
        path = os.path.join(root, n)
        if "cdhash" in files[n]:
            same = hashlib.sha256(directory(path, bad)[0]).digest()[:20] == files[n]["cdhash"]
        else:
            same = hashlib.sha256(open(path, "rb").read()).digest() == files[n]["hash2"]
        if not same:
            bad.append(f"{n}: not the one that was sealed")
    return bad, len(there)


if __name__ == "__main__":
    faults, count = check(sys.argv[1])
    print("\n".join(faults) or f"{sys.argv[1]}: the signature holds, {count} files sealed")
    sys.exit(bool(faults))
