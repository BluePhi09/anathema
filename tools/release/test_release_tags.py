#!/usr/bin/env python3
"""python3 tools/release/test_release_tags.py: the app looks for its updates under the tags the release scripts and the guides name.

The app takes a release only by the start of its tag. When the two differ, every Mac says "You are up to date" and nothing else shows it."""
import os, re, unittest

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
read = lambda p: open(os.path.join(ROOT, p), encoding="utf-8").read()
SWIFT = "installers/macos/Sources/AnathemaKit/Update.swift"


def looked_for(kind):
    found = re.findall(r'static let %s = UpdateFlavor\(tagPrefix: "([^"]+)"' % kind, read(SWIFT))
    assert len(found) == 1, f"{SWIFT} names {len(found)} tags for {kind}"
    return found[0]


class Tags(unittest.TestCase):
    def test_the_scripts_name_the_tags_the_app_looks_for(self):
        for kind, script in (("system", "system-update.sh"), ("app", "app-update.sh")):
            text = read("tools/release/" + script)
            printed = re.findall(r'^echo "([a-z-]+-v)\$version assets', text, re.M)
            self.assertEqual(printed, [looked_for(kind)], script)
            self.assertIn(f"(tag {looked_for(kind)}X.Y.Z", text.split("\n")[1], script)

    def test_the_guide_uploads_under_the_same_tags(self):
        text = read("docs/system-release.md")
        self.assertIn(f"`{looked_for('app')}X.Y.Z`", text)
        self.assertEqual({t for t in re.findall(r"`((?:system|app)[a-z-]*-v)\d", text)} - {looked_for("app")}, {looked_for("system")})


if __name__ == "__main__":
    unittest.main()
