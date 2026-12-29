#!/usr/bin/env python3
"""Tests of board/macfw.py that need no network: the files come from a folder (ANATHEMA_MACFW)."""
import hashlib
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "board/macfw.py"


def sha(text):
    return hashlib.sha256(text.encode()).hexdigest()


def entry(name, path):
    return {"file": name, "path": path, "size": len(path), "sha256": sha(path), "licence": "LICENCE.a"}


LIST = {
    "sources": ["http://127.0.0.1:1/%s"],
    "licences": [{"name": "LICENCE.a", "path": "L/LICENCE.a", "sha256": sha("L/LICENCE.a"),
                  "notices": [{"path": "chip/Notice.txt", "sha256": sha("chip/Notice.txt")}]},
                 {"name": "LICENCE.off", "path": "L/LICENCE.off", "sha256": sha("L/LICENCE.off")}],
    "files": [entry("one.bin", "chip/one.bin"), dict(entry("off.bin", "off.bin"), licence="LICENCE.off")],
    "cards": [{"files": ["one.bin"]}, {"on": False, "files": ["off.bin"]}],
}
NAMES = {"one.bin": "chip/one.bin", "LICENCE.a": "L/LICENCE.a", "chip-Notice.txt": "chip/Notice.txt"}


class MacFirmware(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        d = Path(self.tmp.name)
        self.have, self.out, self.lic, self.list = d / "have", d / "out", d / "licences", d / "list.json"
        self.have.mkdir()
        for name, text in NAMES.items():
            (self.have / name).write_text(text)
        self.list.write_text(json.dumps(LIST))

    def tearDown(self):
        self.tmp.cleanup()

    def run_it(self, *more):
        args = [sys.executable, str(SCRIPT), str(self.out), "--list", str(self.list), *more]
        return subprocess.run(args, env={**os.environ, "ANATHEMA_MACFW": str(self.have)}, capture_output=True, text=True)

    def test_the_files_of_the_cards_that_are_on_and_their_licences(self):
        r = self.run_it("--licenses", str(self.lic))
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(sorted(os.listdir(self.out)), sorted(NAMES))
        self.assertEqual(os.listdir(self.lic), ["LICENCE.a"])
        self.assertEqual(self.run_it("--check").returncode, 0)
        # once more: a licence that is there with the same text is fine
        self.assertEqual(self.run_it("--licenses", str(self.lic)).returncode, 0)
        (self.lic / "LICENCE.a").write_text("another text")
        r = self.run_it("--licenses", str(self.lic))
        self.assertEqual(r.returncode, 1)
        self.assertIn("another text", r.stderr)

    def test_a_missing_or_wrong_file_fails(self):
        for text in (None, "tampered"):
            (self.have / "one.bin").unlink(missing_ok=True)
            if text:
                (self.have / "one.bin").write_text(text)
            r = self.run_it()
            self.assertEqual(r.returncode, 1, text)
            self.assertIn("one.bin", r.stderr)

    def test_check_finds_what_is_missing_or_changed(self):
        self.assertEqual(self.run_it().returncode, 0)
        (self.out / "chip-Notice.txt").write_text("changed")
        r = self.run_it("--check")
        self.assertEqual(r.returncode, 1)
        self.assertIn("chip-Notice.txt", r.stderr)


if __name__ == "__main__":
    unittest.main()
