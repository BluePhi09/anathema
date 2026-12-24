#!/usr/bin/env python3
"""opencl_site of gen_cache.py on made-up strings: found by its text, or the build stops."""
import os, sys, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gen_cache
from gen_cache import ENGINE, OPENCL, opencl_site

NEW = ENGINE.replace(b'libcld', b'libxld')
IMAGE_PATH = b'\0/System/Library/Frameworks/OpenCL.framework/Versions/A/Libraries/libcldcpuengine.dylib\0'


class Strings:
    """a cache whose OpenCL has this __cstring section, at 0x1000"""

    def __init__(self, text):
        self.text = text

    def section(self, image, name):
        assert (image, name) == (OPENCL, b'__cstring')
        return 0x1000, len(self.text)

    def read(self, va, n):
        assert (va, n) == (0x1000, len(self.text))
        return self.text


class OpenCLSite(unittest.TestCase):
    def test_found_wherever_it_is(self):
        for before in (b'', b'x', b'CL_DEVICE\0other', IMAGE_PATH[:-1]):
            for there in (ENGINE, NEW):  # NEW: a cache patched before
                va, old, new, _what = opencl_site(Strings(before + there + b'Failed\0'))
                self.assertEqual((va, bytes.fromhex(old), bytes.fromhex(new)), (0x1000 + len(before), ENGINE, NEW))

    def test_changes_one_letter(self):
        self.assertEqual([(a, b) for a, b in zip(ENGINE, NEW) if a != b], [(ord('c'), ord('x'))])
        self.assertEqual(len(ENGINE), len(NEW))

    def test_stops_when_it_is_not_there_once(self):
        for text in (b'', b'\0nothing\0', IMAGE_PATH, ENGINE[1:], ENGINE[:-1] + b'x', ENGINE + ENGINE, ENGINE + b'x' + NEW, ENGINE[:-1] + ENGINE):
            with self.assertRaises(SystemExit) as e:
                opencl_site(Strings(text))
            self.assertIn('not once', str(e.exception))


if __name__ == '__main__':
    unittest.main()
