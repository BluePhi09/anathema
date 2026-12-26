#!/usr/bin/env python3
"""python3 tools/release/test_started_set.py: which settings of two installations an update brings, and which stop the kit."""
import importlib.util, os, plistlib, tempfile, unittest

spec = importlib.util.spec_from_file_location("started_set", os.path.join(os.path.dirname(os.path.abspath(__file__)), "started-set.py"))
s = importlib.util.module_from_spec(spec)
spec.loader.exec_module(s)

JOBS = "/private/var/db/com.apple.xpc.launchd/disabled.plist"
SHOP = "/Library/Preferences/com.apple.commerce.plist"


class Installation:
    """What settings() asks of a Disk."""
    def __init__(self, name, files):
        self.disk, self.values = name, files
        self.prefs = {f: ("f", 0o644, "") for f in files}
        self.folders = {os.path.dirname(f) for f in s.RULES}

    def get(self, path, tmp):
        with open(tmp, "wb") as f: plistlib.dump(self.values[path], f)
        return tmp


def installation(name, change=lambda v: None):
    """One where every setting of the list is as the installer writes it (here: True)."""
    v = {f: {k: True for k in keys} for f, keys in s.RULES.items()}
    change(v)
    return Installation(name, v)


class Layer(unittest.TestCase):
    """Folders of the Metal layer carry its mark, so the version before never has them."""
    B, V = "/System/Library/Extensions/AnathemaMetal-0123456789abcdef.bundle", "/Library/Anathema/Vulkan-0123456789abcdef"

    def disk(self):
        with tempfile.NamedTemporaryFile("w", suffix=".tsv") as f:
            f.write("path\ttype\tmode\tsize\tsha256_or_target\n")
            for q, t, h in ((self.B, "d", ""), (self.B + "/Contents/Info.plist", "f", "aa"), (self.V + "/lib/a.dylib", "l", "b.dylib"), (s.LAYER_JOB, "f", "bb"), ("/System/Library/Extensions/AnathemaMetal.kext/x", "f", "cc")):
                f.write(f"{q}\t{t}\t644\t1\t{h}\n")
            f.flush(); return s.Disk("", "disk", f.name)

    def test_it_is_no_change_of_single_files(self):
        self.assertEqual(sorted(self.disk().files), [s.LAYER_JOB, "/System/Library/Extensions/AnathemaMetal.kext/x"])

    def test_it_has_to_be_the_installations(self):
        started = {"layer": self.disk().layer}
        plist, link = {"path": self.B + "/Contents/Info.plist", "sha256": "aa"}, {"path": self.V + "/lib/a.dylib", "link": "b.dylib"}
        self.assertEqual(s.layer_wrong(started, [plist, link]), [])
        for files in ([plist], [], [{**plist, "sha256": "ab"}, link], [plist, link, {"path": self.V + "/more", "sha256": "aa"}]):
            self.assertEqual(len(s.layer_wrong(started, files)), max(1, 2 - len(files)))


class Settings(unittest.TestCase):
    def of(self, new, old=lambda v: None, also=()):
        with tempfile.TemporaryDirectory() as d:
            return s.settings(installation("old", old), installation("new", new), os.path.join(d, "x"), [installation("also", a) for a in also])

    def refused(self, words, *a, **k):
        with self.assertRaises(SystemExit) as e: self.of(*a, **k)
        self.assertIn(words, str(e.exception))

    def test_the_same_brings_nothing(self):
        self.assertEqual(self.of(lambda v: None), [])

    def test_a_job_no_longer_switched_off_comes_on_again(self):
        want = [{"file": JOBS, "key": "com.apple.modelmanagerd", "old": [True], "new": None, "mode": 0o644}]
        self.assertEqual(self.of(lambda v: v[JOBS].pop("com.apple.modelmanagerd")), want)
        # the last one: the file itself is gone in the new installation
        self.assertEqual({e["key"] for e in self.of(lambda v: v.pop(JOBS))}, set(s.RULES[JOBS]))

    def test_every_job_in_launchds_list_is_brought(self):
        self.assertEqual(set(s.RULES[JOBS].values()), {"bring"})

    def test_there_has_to_be_the_same_everywhere(self):
        self.refused("AutoUpdate in " + SHOP, lambda v: v[SHOP].pop("AutoUpdate"))
        self.refused("AutoUpdate in " + SHOP, lambda v: v.pop(SHOP))
        self.refused("AutoUpdate in " + SHOP, lambda v: v[SHOP].update(AutoUpdate=1))
        self.refused("AutoUpdate in " + SHOP, lambda v: None, old=lambda v: v[SHOP].pop("AutoUpdate"))
        self.refused("AutoUpdate in " + SHOP, lambda v: None, also=[lambda v: v[SHOP].update(AutoUpdate=False)])

    def test_there_needs_a_name(self):
        with tempfile.TemporaryDirectory() as d:
            f = os.path.join(d, "settings.txt")
            for rule, bad in (("there", True), ("bring", True), ("person", False)):
                with open(f, "w") as o: o.write(f"{SHOP}\t*\t{rule}\n")
                if bad: self.assertRaises(SystemExit, s.rules, f)
                else: self.assertEqual(s.rules(f), {})


if __name__ == "__main__":
    unittest.main()
