#!/usr/bin/env python3
"""Run the bytes of fix273im (gen_cache.py) with a function of our own in place of CGContextGetCTM. x86_64 only."""
import contextlib, ctypes, hashlib, io, math, mmap, platform, struct, unittest

import gen_cache

NEW = next(bytes.fromhex(new) for _i, _f, _o, _old, new, what in gen_cache.PATCHES if what.startswith('fix273im '))
CONTEXT = 0x1234567887654321
FRAME, INPUT, OBJECT, SAVED = 0x1000, 0x1800, 0x1900, 0x1a00  # places in the data page
KEPT = (0x11, 0x22, 0x33, 0x44)                              # rbx, r12, r13, r14


def run(ctm):
    """-> (the transform left at rbp-0x550, the 32 bytes before it, rbx r12 r13 r14 r15 rbp rsp-difference afterwards)"""
    code, data = mmap.mmap(-1, 4096, prot=7), mmap.mmap(-1, 8192)
    c, d = (ctypes.addressof(ctypes.c_char.from_buffer(m)) for m in (code, data))
    data[INPUT:INPUT + 48] = struct.pack('<6d', *ctm)
    data[OBJECT:OBJECT + 8] = struct.pack('<Q', CONTEXT)
    data[FRAME - 0x570:FRAME - 0x520] = b'\x55' * 0x50
    imm = lambda op, v: bytes.fromhex(op) + struct.pack('<Q', v)
    push, pop = bytes.fromhex('53554154415541564157'), bytes.fromhex('415f415e415d415c5d5bc3')
    before = push + imm('48bd', d + FRAME) + imm('49bf', d + OBJECT) + b''.join(imm(op, v) for op, v in zip(('48bb', '49bc', '49bd', '49be'), KEPT))
    # mov rax, SAVED; store rbx r12 r13 r14 r15 rbp there
    after = imm('48b8', d + SAVED) + bytes.fromhex('488918' '4c896008' '4c896810' '4c897018' '4c897820' '48896828') + pop
    new = bytearray(NEW)
    struct.pack_into('<i', new, 11, 0x800 - (len(before) + 15))
    body = before + bytes(new) + after
    code[:len(body)] = body
    # the stand-in: ud2 for another context, else INPUT copied to [rdi], rax = rdi and the registers a call may change spoilt
    copy = b''.join(bytes((0x48, 0x8b, 0x51, o, 0x48, 0x89, 0x57, o)) for o in range(0, 48, 8))
    stub = imm('48ba', CONTEXT) + bytes.fromhex('4839d6' '7402' '0f0b') + imm('48b9', d + INPUT) + copy + bytes.fromhex('4889f8' '31d2' '31c9' '31f6' '31ff' '4531c0' '4531c9' '4531d2' '4531db' 'c3')
    code[0x800:0x800 + len(stub)] = stub
    ctypes.CFUNCTYPE(None)(c)()
    kept = struct.unpack('<6Q', data[SAVED:SAVED + 48])
    return struct.unpack('<6d', data[FRAME - 0x550:FRAME - 0x520]), data[FRAME - 0x570:FRAME - 0x550], kept == KEPT + (d + OBJECT, d + FRAME)


@unittest.skipUnless(platform.machine() in ('x86_64', 'AMD64') and platform.system() == 'Linux', 'runs x86_64 code')
class IconMask(unittest.TestCase):
    def test_the_scale_that_is_left(self):
        s = math.sqrt(.5)
        for ctm, want in [((1, 0, 0, 1, 5, 6), 1), ((1 / 32, 0, 0, -1 / 32, 0, 32), .25), ((0, .5, -.5, 0, 1, 2), .5),
                          ((s, s, -s, s, 9, 9), 1), ((3, 4, -4, 3, 0, 0), 5), ((.2499, 0, 0, .2499, 0, 0), .25), ((0,) * 6, .25)]:
            got, bounds, kept = run(ctm)
            self.assertEqual(got[1:], (0, 0, got[0]) + tuple(ctm[4:]), ctm)
            self.assertAlmostEqual(got[0], want, 6, ctm)
            self.assertEqual(bounds, b'\x55' * 32, 'the bounds before it stay')
            self.assertTrue(kept, 'rbx, rbp and r12 to r15 stay')


class Expected(unittest.TestCase):
    def test_other_code_keeps_apples_drawing_and_says_so(self):
        old = 'sha256:' + hashlib.sha256(b'as expected').hexdigest()
        err = io.StringIO()
        with contextlib.redirect_stderr(err):
            self.assertTrue(gen_cache.wanted(b'as expected'.hex(), old, 'cache+1', 'a patch'))
            self.assertEqual(err.getvalue(), '')
            self.assertFalse(gen_cache.wanted(b'other bytes'.hex(), old, 'cache+1', 'a patch'))
        self.assertIn("cache+1: other code than expected, Apple's stays as it is (left out: a patch)", err.getvalue())
        with self.assertRaises(SystemExit):
            gen_cache.wanted('0102', '0202', 'cache+1', 'a patch that must fit')


if __name__ == '__main__':
    unittest.main()
