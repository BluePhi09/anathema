#!/usr/bin/env python3
"""fix273gl: run its bytes with sizes of our own (x86_64 only), and put it through gen_cache.py's main() on a made-up cache."""
import contextlib, ctypes, hashlib, io, itertools, math, mmap, os, platform, struct, sys, tempfile, types, unittest, uuid
from unittest import mock

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import gen_cache

ENTRY = next(p for p in gen_cache.PATCHES if p[5].startswith('fix273gl '))
NEW = bytes.fromhex(ENTRY[4])
BEGIN, RUNNING = 82, 116                   # where the code goes on: an update has to begin, or one is running
FRAME, SAVED = 0x800, 0xC00                # places in the data page: rbp, and what the registers held afterwards
WIDTH, HEIGHT = FRAME - 0x80, FRAME - 0x70
KEPT = {'48bb': 0x11, '49bc': 0x22, '49bd': 0x33, '49be': 0x44, '49bf': 0x55, '48bf': 0x66, '49b8': 0x77, '49b9': 0x88, '49ba': 0x99, '49bb': 0xAA}
STORE = '488918 4c896008 4c896810 4c897018 4c897820 48897828 4c894030 4c894838 4c895040 4c895848 48896850 48896058 48897060 48895068'


def run(width, height, running):
    """-> (where it went on, rsi, rdx, the frame before, the frame afterwards), after a look at the registers that must stay"""
    code, data = mmap.mmap(-1, 4096, prot=7), mmap.mmap(-1, 4096)
    c, d = (ctypes.addressof(ctypes.c_char.from_buffer(m)) for m in (code, data))
    data[:SAVED] = b'\x5a' * SAVED
    for at, size in ((WIDTH, width), (HEIGHT, height)):
        data[at:at + 8] = struct.pack('<d', size)
    imm = lambda op, v: bytes.fromhex(op) + struct.pack('<Q', v)
    # rbp and the others get their values, rsp goes to SAVED + 0x78, and the zero flag says whether an update is running
    before = bytes.fromhex('53554154415541564157') + imm('48b8', d + SAVED) + bytes.fromhex('48896078') + imm('48bd', d + FRAME)
    before += b''.join(imm(op, v) for op, v in KEPT.items()) + bytes.fromhex('b801000000 83f8' + ('00' if running else '01'))
    code[:4096] = b'\xcc' * 4096
    code[:len(before) + len(NEW)] = before + NEW
    for way, at in enumerate((BEGIN, RUNNING)):
        stub, jump = 0x400 + 0x100 * way, len(before) + at
        code[jump:jump + 5] = b'\xe9' + struct.pack('<i', stub - jump - 5)
        body = imm('48b8', d + SAVED) + bytes.fromhex(STORE + '48c74070') + struct.pack('<i', way) + bytes.fromhex('415f415e415d415c5d5bc3')
        code[stub:stub + len(body)] = body
    frame = data[:SAVED]
    ctypes.CFUNCTYPE(None)(c)()
    *kept, rbp, rsp, rsi, rdx, way, rsp_before = struct.unpack('<16Q', data[SAVED:SAVED + 128])
    assert (kept, rbp, rsp) == (list(KEPT.values()), d + FRAME, rsp_before), 'a register that must stay has changed'
    return (BEGIN, RUNNING)[way], rsi, rdx, frame, data[:SAVED]


@unittest.skipUnless(platform.machine() in ('x86_64', 'AMD64') and platform.system() == 'Linux', 'runs x86_64 code')
class TheBytes(unittest.TestCase):
    def test_sizes(self):
        sizes = [(0., 1.), (.5, 1.), (1., 1.), (1.5, 1.5), (400., 400.), (16383.75, 16383.75), (-3., 1.), (math.nan, 1.)]
        for (w, w1), (h, h1), running in itertools.product(sizes, sizes, (False, True)):
            with self.subTest(w=w, h=h, running=running):
                way, rsi, rdx, before, after = run(w, h, running)
                self.assertEqual(way, RUNNING if running else BEGIN)
                if not running:
                    self.assertEqual((rsi, rdx), (int(w1), int(h1)))
                self.assertEqual(after[HEIGHT:HEIGHT + 8], struct.pack('<d', h1), 'the height is written back, also with an update running')
                self.assertEqual(after[:HEIGHT] + after[HEIGHT + 8:], before[:HEIGHT] + before[HEIGHT + 8:], 'nothing else is written')


OLD = bytes(range(82))                     # the made-up cache's code; Apple's is known by its hash only
MADE = (*ENTRY[:3], 'sha256!:' + hashlib.sha256(OLD).hexdigest(), *ENTRY[4:])
REL, FUNCTION, SIGNATURE = 'cache', 0x2000, 0x3000
AT = FUNCTION + ENTRY[2]


class Fake:
    """a cache of one file whose addresses are its offsets"""
    maps = [(0, 0, 0, 0, bytes(0x58) + uuid.UUID(gen_cache.CACHE_UUID).bytes)]

    def __init__(self, root):
        pass

    def symbol(self, image, function):
        assert (image, function) == ENTRY[:2]
        return FUNCTION

    def loc(self, va):
        return REL, va, None


def sign(command, **_):
    with open(command[-1] + '.sig', 'wb') as f:
        f.write(b'signed')
    return types.SimpleNamespace(stdout='')


def build(code):
    """main() over a file with `code` at the patch's place -> (the file before, after, what was printed)"""
    data = bytearray(b'\x90' * 0x4000)
    struct.pack_into('<QQ', data, 0x28, SIGNATURE, 6)
    data[AT:AT + len(code)] = code
    other = (0x2800, '90', '90', 'another patch')
    with tempfile.TemporaryDirectory() as d, contextlib.ExitStack() as s:
        os.mkdir(f'{d}/in')
        with open(f'{d}/in/{REL}', 'wb') as f:
            f.write(data)
        for name, value in dict(Cache=Fake, PATCHES=[MADE], CACHES=[REL]).items():
            s.enter_context(mock.patch.object(gen_cache, name, value))
        for name in ('cie_site', 'opencl_site'):
            s.enter_context(mock.patch.object(gen_cache, name, lambda _c: other))
        s.enter_context(mock.patch.object(gen_cache.sysfolders, 'sites', lambda _c: [other]))  # test_sysfolders.py has its own
        s.enter_context(mock.patch.object(gen_cache.cisoft, 'sites', lambda _c: []))  # test_cisoft.py has its own
        s.enter_context(mock.patch.object(gen_cache.subprocess, 'run', sign))
        s.enter_context(mock.patch.object(sys, 'argv', ['gen_cache.py', f'{d}/out', f'{d}/in']))
        said = s.enter_context(contextlib.redirect_stdout(io.StringIO()))
        try:
            gen_cache.main()
        finally:
            made = os.path.exists(f'{d}/out/{REL}')
            build.made = made
        with open(f'{d}/out/{REL}', 'rb') as f:
            return bytes(data), f.read(), said.getvalue()


class TheBuild(unittest.TestCase):
    def test_the_entry(self):
        self.assertRegex(ENTRY[3], '^sha256!:[0-9a-f]{64}$')
        self.assertEqual(len(NEW), 82)

    def test_applied_once(self):
        before, after, said = build(OLD)
        self.assertEqual(after[0x38:SIGNATURE], before[0x38:AT] + NEW + before[AT + 82:SIGNATURE])
        self.assertEqual(said.count('patched '), 1)

    def test_already_applied(self):
        before, after, said = build(NEW)
        self.assertEqual(before[0x38:SIGNATURE], after[0x38:SIGNATURE])
        self.assertNotIn('patched ', said)

    def test_other_code_stops_the_build(self):
        for code in (OLD[:81] + b'\x00', b'\x01' + OLD[1:], OLD[1:] + b'\x52', NEW[:81] + b'\x90'):
            with self.assertRaises(SystemExit) as e:
                build(code)
            self.assertIn('fix273gl', str(e.exception))
            self.assertIn('not the code this patch was made for', str(e.exception))
            self.assertFalse(build.made, 'no cache is left behind')


if __name__ == '__main__':
    unittest.main()
