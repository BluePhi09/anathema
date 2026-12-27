#!/usr/bin/env python3
"""cisoft.py: its code run here (x86_64 only) as WindowServer and as other programs, and its checks on a made-up cache."""
import ctypes, mmap, os, platform, struct, sys, types, unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import cisoft

HERE, PATH, USABLE, SOFTWARE, START, STATE, SLOT = 0x000, 0x300, 0x400, 0x500, 0x600, 0xE00, 0xE08  # in the code's page
KEPT = 0x900                                # in the data page: what the registers held afterwards
SERVER = cisoft.WINDOWSERVER[:-1]


class Program:
    """One process: the code, a _NSGetExecutablePath that knows `path`, and two places that note how they were reached."""

    def __init__(self, path):
        self.code, self.data = mmap.mmap(-1, 4096, prot=7), mmap.mmap(-1, 4096)
        c, self.d = (ctypes.addressof(ctypes.c_char.from_buffer(m)) for m in (self.code, self.data))
        self.start, d, imm = c + START, self.d, lambda op, v: bytes.fromhex(op) + struct.pack('<Q', v)
        self.code[:4096] = b'\xcc' * 4096

        def put(at, b):
            self.code[at:at + len(b)] = b
        put(STATE, struct.pack('<QQ', 0, 0x1234))
        put(HERE, cisoft.code(c, c + STATE, c + PATH, c + USABLE, c + SLOT, c + SOFTWARE))
        self.lib = ctypes.CFUNCTYPE(ctypes.c_int, ctypes.POINTER(ctypes.c_char), ctypes.POINTER(ctypes.c_uint32))(self.answer)
        self.path, self.asked = path, 0
        # movabs rax, the function; keep the stack as it is (an unaligned one crashes in there); jmp rax
        put(PATH, imm('48b8', ctypes.cast(self.lib, ctypes.c_void_p).value) + bytes.fromhex('ffe0'))
        # _CIGLIsUsable: rax = 7, back to the caller
        put(USABLE, bytes.fromhex('b807000000 c3'))
        # the caller: saves what must be saved, gives rdi and the others values, calls, and notes 1 = came back, 2 = software
        keep = bytes.fromhex('53 55 4154 4155 4156 4157 4883ec08')
        back = bytes.fromhex('4883c408 415f 415e 415d 415c 5d 5b c3')
        note = lambda way: imm('49be', d + KEPT) + bytes.fromhex('498906 4d896608 49897e10 49897618 49895620 49894e28 4d894630 4d894e38 4d895640 4d895e48 49896650 49c74658') + struct.pack('<i', way)
        regs = b''.join(imm(op, v) for op, v in (('49bc', 0xC), ('48bf', 1), ('48be', 2), ('48ba', 3), ('48b9', 4), ('49b8', 5), ('49b9', 6), ('49ba', 7), ('49bb', 8)))
        body = keep + imm('49be', d + KEPT + 0x60) + bytes.fromhex('498926') + regs
        body += b'\xe8' + struct.pack('<i', HERE - (START + len(body) + 5)) + note(1) + back
        put(START, body)
        put(SOFTWARE, note(2) + back)

    def answer(self, buffer, size):
        self.asked += 1
        path = self.path + b'\0'
        if len(path) > size[0]:
            size[0] = len(path)
            return -1
        ctypes.memmove(buffer, path, len(path))
        return 0

    def draw(self):
        """-> (1 came back or 2 software, rax, r12, rdi rsi rdx rcx r8 to r11)"""
        ctypes.CFUNCTYPE(None)(self.start)()
        rax, r12, *args, rsp, way, before = struct.unpack('<13Q', self.data[KEPT:KEPT + 104])
        assert rsp == before, 'the stack has moved'
        return way, rax, r12, args


@unittest.skipUnless(platform.machine() in ('x86_64', 'AMD64'), 'the code is x86_64')
class Code(unittest.TestCase):
    def test_window_server_draws_in_software(self):
        p = Program(SERVER)
        for _ in range(3):
            self.assertEqual(p.draw(), (2, 2, 0x1234, [1, 2, 3, 4, 5, 6, 7, 8]))
        self.assertEqual(p.asked, 1)  # worked out once

    def test_every_other_program_goes_on_as_before(self):
        for path in (b'/System/Applications/Preview.app/Contents/MacOS/Preview', b'', b'/', b'WindowServer', b'/tmp/WindowServer', SERVER[:-1],
                     SERVER + b'2', SERVER + b'/x', b'/x' + SERVER, SERVER.lower(), b'/' + b'x' * 126, b'/' + b'x' * 127, b'/' + b'x' * 900):
            p = Program(path)
            for _ in range(3):
                way, rax, r12, args = p.draw()
                self.assertEqual((way, rax, r12, args), (1, 7, 0xC, [1, 2, 3, 4, 5, 6, 7, 8]), path)
            self.assertEqual(p.asked, 1, path)

    def test_the_file_is_this_code(self):
        with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), 'cisoft.26C62.bin'), 'rb') as f:
            have = f.read()
        self.assertEqual(have, cisoft.code(0x7ff81dcb8b40, 0x7ff843590818, 0x7ff803569ce2, 0x7ff81d759508, 0x7ff840055480, 0x7ff81d67bbd8))


class Made:
    """A cache with Core Image alone: text, data that dyld makes read-only (its gap must not be taken), data with one gap."""
    BASE, INIT, USABLE = 0x10000, 0x11100, 0x11700

    def __init__(self):
        self.maps, self.images = [(self.BASE, 0, 0, '', None)], {cisoft.CI: 0x11000, 'next': 0x12000}
        self.mem, self.writable = bytearray(0x5000), True
        cisoft_slot, self.saved = 0x300, cisoft.MSGSEND
        cisoft.MSGSEND = 0x13000 + cisoft_slot - self.INIT
        self.put(self.INIT + cisoft.CALL, bytes.fromhex('e8') + struct.pack('<i', self.USABLE - self.INIT - cisoft.CALL - 5) + bytes.fromhex(cisoft.SITE[10:]))
        self.put(0x13300, struct.pack('<Q', 0x100))
        self.site, cisoft.SITE = cisoft.SITE, self.read(self.INIT + cisoft.CALL, 13).hex()

    def close(self):
        cisoft.MSGSEND, cisoft.SITE = self.saved, self.site

    def put(self, va, b):
        self.mem[va - self.BASE:va - self.BASE + len(b)] = b

    def read(self, va, n):
        return bytes(self.mem[va - self.BASE:va - self.BASE + n])

    def symbol(self, image, name):
        return {cisoft.INIT: self.INIT, '_CIGLIsUsable': self.USABLE, '__NSGetExecutablePath': 0x14000, '_objc_msgSend': 0x10100}[name]

    def stays_writable(self, va):
        return self.writable

    def load_commands(self, image):
        for va, size, prot, flags, secs in ((0x11000, 0x800, 5, 0, [(0x11080, 0x780)]), (0x12800, 0x100, 3, 0x10, [(0x12800, 8), (0x12880, 8)]),
                                            (0x13000, 0x800, 3, 0, [(0x13000, 0x404), (0x13410, 0x3f0)])):
            c = struct.pack('<II16sQQQQiiII', 0x19, 0, b'', va, size, 0, 0, prot, prot, len(secs), flags)
            yield 0x19, c + b''.join(struct.pack('<16s16sQQ', b'', b'', a, n) + bytes(32) for a, n in secs)


class Checks(unittest.TestCase):
    def setUp(self):
        self.cache = Made()
        self.addCleanup(self.cache.close)

    def stops(self, text):
        with self.assertRaises(SystemExit) as e:
            cisoft.sites(self.cache)
        self.assertIn(text, str(e.exception.code))

    def test_finds_the_places(self):
        (at, old, new, _), (site, was, call, _) = cisoft.sites(self.cache)
        self.assertEqual((at, site, set(old), was), (0x11800, 0x111c0, {'0'}, cisoft.SITE))
        self.assertEqual(site + 5 + struct.unpack('<i', bytes.fromhex(call[2:10]))[0], at)
        self.cache.put(at, bytes.fromhex(new))      # a cache that has it already gives the same again
        self.cache.put(site, bytes.fromhex(call))
        self.assertEqual(cisoft.sites(self.cache)[0][2], new)

    def test_other_bytes_at_the_call_stop_the_build(self):
        for i in range(13):
            made = self.cache.read(0x111c0 + i, 1)
            self.cache.put(0x111c0 + i, bytes([made[0] ^ 1]))
            self.stops('not the call of _CIGLIsUsable')
            self.cache.put(0x111c0 + i, made)

    def test_used_space_stops_the_build(self):
        self.cache.put(0x11810, b'\1')
        self.stops('the space for the code at 0x11800 is not empty')

    def test_a_used_spare_byte_stops_the_build(self):
        self.cache.put(0x13404, b'\1')
        self.stops('the space for the answer at 0x13404 is not empty')

    def test_a_reference_to_the_spare_byte_stops_the_build(self):
        for at in (0x11300, 0x11301, 0x11302, 0x11303):     # code: lea rax, [state + 3] and cmp dword [state], 1
            for text, end, to in (('488d05', 4, 0x13407), ('813d', 8, 0x13404)):
                field = at + len(text) // 2
                self.cache.put(field, struct.pack('<i', to - field - end) + b'\1\0\0\0')
                self.stops(f'{field:#x} refers to the space for the answer')
                self.cache.put(field, bytes(8))
        self.cache.put(0x13600, struct.pack('<Q', 0x13404 - self.cache.BASE))   # data: a pointer to it
        self.stops('0x13600 refers to the space for the answer')

    def test_a_read_only_mapping_stops_the_build(self):
        self.cache.writable = False
        self.stops('cannot be written')

    def test_too_little_space_stops_the_build(self):
        self.cache.images['next'] = 0x11880
        self.stops('do not fit before the next library')

    def test_a_moved_pointer_stops_the_build(self):
        self.cache.put(0x13300, b'\0\2')
        self.stops('the pointer to objc_msgSend')


if __name__ == '__main__':
    unittest.main()
