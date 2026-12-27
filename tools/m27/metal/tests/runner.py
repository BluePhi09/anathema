#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
# runner.py CASES VKRUN DEVICE [NAME]: tests the test runner itself on a translated case (run.py leaves the shaders in CASES/_spv):
# right results pass, one wrong expected value fails, a comparison kind it doesn't know is refused, and with the
# Vulkan validation layer on (VK_INSTANCE_LAYERS) nothing is reported.
import json, os, re, shutil, struct, subprocess, sys, tempfile

cases, vkrun, device = sys.argv[1:4]
name = sys.argv[4] if len(sys.argv) > 4 else "op_v4_dot"
spv = os.path.join(cases, "_spv", name + ".spv")
tg = str(json.load(open(spv[:-4] + ".json"))["static_tg"])
bad = 0


def run(what, change, want):
    global bad
    with tempfile.TemporaryDirectory() as t:
        d = os.path.join(t, "case")
        shutil.copytree(os.path.join(cases, name), d)
        change(d)
        r = subprocess.run([vkrun, "-d", device, "-s", tg, os.path.join(d, "case.mf"), spv], capture_output=True, text=True)
    text = r.stdout + r.stderr
    ok = want(r.returncode, text)
    bad += not ok
    print("%s %s%s" % ("ok  " if ok else "FAIL", what, "" if ok else ": rc %d, %s" % (r.returncode, text.strip()[:300])))


def plant(d):  # a normal number: next to 0 two tiny values count as equal
    p = os.path.join(d, "want.bin")
    b = bytearray(open(p, "rb").read())
    at = next(i for i in range(0, len(b), 4) if 0.1 < abs(struct.unpack_from("<f", b, i)[0]) < 1e6)
    b[at + 2] ^= 0x40
    open(p, "wb").write(b)


def unknown(d):
    p = os.path.join(d, "case.mf")
    s = open(p).read()
    assert " f32u " in s
    open(p, "w").write(s.replace(" f32u ", " f99z "))


run("right results pass", lambda d: None, lambda rc, t: rc == 0 and "PASS" in t)
run("a wrong expected value fails", plant, lambda rc, t: rc == 1 and "FAIL" in t)
run("an unknown kind is refused", unknown, lambda rc, t: rc not in (0, 1) and "unknown kind" in t)
if "validation" in os.environ.get("VK_INSTANCE_LAYERS", ""):
    run("the validation layer has nothing to say", lambda d: None, lambda rc, t: rc == 0 and not re.search("VUID|Validation", t))
sys.exit(bad != 0)
