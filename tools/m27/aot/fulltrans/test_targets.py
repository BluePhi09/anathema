#!/usr/bin/python3 -I
"""targets.py finds each kind of program root.rs translates and stops when the count is not the installation's"""
import subprocess, sys, tempfile, unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
ARM = b"\xcf\xfa\xed\xfe" + (0x100000C).to_bytes(4, "little")
X86 = b"\xcf\xfa\xed\xfe" + (0x1000007).to_bytes(4, "little")
APP = "Applications/Anathema.app/Contents/MacOS/Anathema"
ALL = [APP, "usr/bin/listed", "usr/bin/manifest", "usr/bin/moved", "usr/sbin/othername"]


class Targets(unittest.TestCase):
    def setUp(self):
        self.t = tempfile.TemporaryDirectory()
        d = Path(self.t.name)
        for p, s in {"tree/tools/m27/r273/pipeline/aot_targets.txt": "# c\nusr/bin/listed\nusr/bin/kept\nusr/bin/intel\n",
                     "tree/tools/m27/r273/pipeline/manifests/tahoe_x86.sha256": "00\tusr/bin/manifest\n00\tetc/conf\n",
                     "tree/tools/m27/r273/pipeline/manifests/tahoe_x86b.sha256": "00  ./T/Data/usr/bin/moved\n",
                     "tree/tools/m27/aot/standin_keep.tsv": "usr/bin/kept\twhy\n",
                     "tree/crates/anathema-core/src/root.rs": 'const TEMPLATE: &str = "T/Data/";\n',
                     "log": "1 binaries to recompile\n5 binaries to recompile\n" + "".join(f"1.0 Core info  installed {p}\n" for p in ALL)}.items():
            (d / p).parent.mkdir(parents=True, exist_ok=True)
            (d / p).write_text(s)
        for p, b in {APP: ARM + b"a", "usr/bin/listed": ARM + b"l", "usr/sbin/othername": ARM + b"l", "usr/bin/manifest": ARM + b"m", "usr/bin/moved": ARM + b"v",
                     "usr/bin/kept": ARM + b"k", "usr/bin/intel": X86, "usr/bin/unlisted": ARM + b"u", "etc/conf": b"text"}.items():
            (d / "arm" / p).parent.mkdir(parents=True, exist_ok=True)
            (d / "arm" / p).write_bytes(b)
        self.d = d

    def tearDown(self):
        self.t.cleanup()

    def run_it(self, *how):
        r = subprocess.run([sys.executable, "-I", "-B", str(HERE / "targets.py"), str(self.d / "tree"), str(self.d / "arm"), *how], capture_output=True, text=True)
        return r.returncode, r.stdout.splitlines()

    def test_every_kind(self):
        self.assertEqual(self.run_it("--log", str(self.d / "log")), (0, ["# programs: 5", *ALL]))

    def test_every_program_inside_an_app(self):
        rs = self.d / "tree/crates/anathema-core/src/root.rs"
        new = ["System/Applications/New.app/Contents/Frameworks/N.framework/Versions/A/N"]
        for p in new + ["Library/Apple/X.app/Contents/MacOS/scanner", "System/Applications/Kept.app/Contents/MacOS/Kept"]:
            (self.d / "arm" / p).parent.mkdir(parents=True, exist_ok=True)
            (self.d / "arm" / p).write_bytes(ARM + p.encode())
        with open(self.d / "tree/tools/m27/aot/standin_keep.tsv", "a") as f:
            f.write("System/Applications/Kept.app/Contents/MacOS/Kept\twhy\n")
        self.assertEqual(self.run_it("--count", "5")[1], ["# programs: 5", *ALL])      # a tree from before the rule
        rs.write_text(rs.read_text() + 'fn in_app(rel: &str) -> bool {\nconst SCANNERS: &str = "Library/Apple/X.app/";\n')
        self.assertEqual(self.run_it("--count", "6"), (0, ["# programs: 6", *sorted(ALL + new)]))

    def test_a_program_that_lacks(self):
        (self.d / "arm/usr/bin/manifest").unlink()
        self.assertEqual(self.run_it("--log", str(self.d / "log")), (1, []))
        self.assertEqual(self.run_it("--count", "5"), (1, []))

    def test_a_program_the_installation_does_not_have(self):
        t = (self.d / "log").read_text().replace("installed usr/bin/moved", "installed usr/bin/else")
        (self.d / "log").write_text(t)
        self.assertEqual(self.run_it("--log", str(self.d / "log")), (1, []))

    def test_fulltrans_stops(self):
        (self.d / "list").write_text("# programs: 5\n" + "\n".join(ALL) + "\n")
        (self.d / "arm/usr/bin/moved").unlink()
        r = subprocess.run([sys.executable, "-I", "-B", str(HERE / "fulltrans.py"), "--tool", str(self.d), "--arm", str(self.d / "arm"),
                            "--targets", str(self.d / "list"), "--out", str(self.d / "out")], capture_output=True, text=True)
        self.assertNotEqual(r.returncode, 0)
        self.assertIn("4 programs in", r.stderr)
        self.assertIn("usr/bin/moved", r.stderr)


if __name__ == "__main__":
    unittest.main()
