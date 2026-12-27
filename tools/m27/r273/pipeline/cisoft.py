#!/usr/bin/env python3
"""fix273ci: without Metal, Core Image draws in software inside WindowServer, instead of asking OpenGL.

usage: cisoft.py CACHE_ROOT       writes cisoft.26C62.bin and prints what payload.rs needs

Without Metal a CIContext asks OpenGL, whose plug-in loader opens a connection to the window server. Inside WindowServer
that waits for itself for ever: a colour filter on a layer, e.g. Safari's "Try Adaptive Dark Mode", froze the desktop.
Cause and way out (the software context, as if the caller's options asked for it) were found by riftaway7-code.
Only WindowServer takes it: in Preview the software context left the windows of PNG and JPEG files empty.

-[CIContext initWithOptions:] calls _CIGLIsUsable; that call now goes to the code below, in the zeros between Core Image's
last section and the next library. The program is told by the file it runs from, which the kernel sets at its start. The
answer is kept in a spare byte of Core Image's data, so it is worked out once. Any other program, or no answer: on to
_CIGLIsUsable, as before."""
import array, os, struct, sys

HERE = os.path.dirname(os.path.abspath(__file__))
CI = '/System/Library/Frameworks/CoreImage.framework/Versions/A/CoreImage'
DYLD, OBJC = '/usr/lib/system/libdyld.dylib', '/usr/lib/libobjc.A.dylib'
WINDOWSERVER = b'/System/Library/PrivateFrameworks/SkyLight.framework/Resources/WindowServer\0'
INIT, CALL, SOFTWARE = '-[CIContext initWithOptions:]', 0xc0, 0x7f
SITE = 'e8ead80d0084c00f849d030000'  # call _CIGLIsUsable; test al, al; je
MSGSEND = 0x229d9927  # from INIT to the pointer to objc_msgSend that the software way expects in r12
WHAT = 'fix273ci CoreImage: WindowServer draws in software without Metal, never with OpenGL'


def code(at, state, path, usable, slot, software):
    """The code for address `at`; the others are the addresses it uses."""
    out, labels, jumps = bytearray(), {}, []

    def put(text, to=None):  # to: the four bytes that end the instruction lead there
        out.extend(bytes.fromhex(text))
        if to is not None:
            out.extend(struct.pack('<i', to - (at + len(out) + 4)))

    def jne(label):
        put('7500')
        jumps.append((len(out), label))

    size = len(WINDOWSERVER)
    assert size <= 0x80
    put('57 56 52 51 4150 4151 4152 4153')              # push rdi, rsi, rdx, rcx, r8 to r11
    put('0fb605', state)                                # movzx eax, byte [state]
    put('84c0'); jne('known')
    put('4881ec98000000 c7042480000000')                # sub rsp, 0x98; mov dword [rsp], 0x80
    put('488d7c2410 4889e6')                            # lea rdi, [rsp + 0x10]; mov rsi, rsp
    put('e8', path)                                     # _NSGetExecutablePath(buffer, &size)
    put('85c0 b002'); jne('store')                      # a longer path isn't WindowServer's: 2
    put('488d742410 488d3d'); name = len(out); put('00000000')  # lea rsi, [rsp + 0x10]; lea rdi, [name]
    put('b9' + struct.pack('<I', size).hex() + 'f3a6')  # mov ecx, size; repe cmpsb
    jne('store')
    put('b001')                                         # 1: WindowServer
    labels['store'] = len(out)
    put('8805', state)                                  # mov [state], al
    put('4881c498000000')                               # add rsp, 0x98
    labels['known'] = len(out)
    put('3c01 415b 415a 4159 4158 59 5a 5e 5f')         # cmp al, 1; pop them all
    put('0f85', usable)                                 # jne _CIGLIsUsable, which returns to the caller
    put('4883c408')                                     # drop the return address
    put('4c8b25', slot)                                 # mov r12, [objc_msgSend's pointer]
    put('6a0258')                                       # eax = 2
    put('e9', software)
    for end, label in jumps:
        out[end - 1] = labels[label] - end
    out[name:name + 4] = struct.pack('<i', len(out) - name - 4)
    return bytes(out) + WINDOWSERVER


def sections(cache, image):
    """[(start, end)] of all sections, sorted, and [(start, end, may be written)] of the segments."""
    secs, segs = [], []
    for cmd, c in cache.load_commands(image):
        if cmd == 0x19:
            va, size = struct.unpack_from('<QQ', c, 24)
            prot, _nsects, flags = struct.unpack_from('<iII', c, 60)
            segs.append((va, va + size, prot & 2 and not flags & 0x10))  # 0x10: read-only once dyld is done with it
            for i in range(struct.unpack_from('<I', c, 64)[0]):
                a, n = struct.unpack_from('<QQ', c, 72 + 80 * i + 32)
                secs.append((a, a + n))
    return sorted(secs), segs


def regions(cache, image):
    """[(start, end)] of the segments but __LINKEDIT, which all libraries of the cache share."""
    for cmd, c in cache.load_commands(image):
        if cmd == 0x19 and c[8:24].rstrip(b'\0') != b'__LINKEDIT':
            yield struct.unpack_from('<Q', c, 24)[0], sum(struct.unpack_from('<QQ', c, 24))


def spare(cache, start, size, what):
    if any(cache.read(start, size)):
        sys.exit(f'{CI}: the space for {what} at {start:#x} is not empty ({WHAT})')
    return start


def unused(cache, state, segs):
    """Stops the build if anything in Core Image leads to the 8 bytes at `state`: its code (a 4-byte distance, counted
    from the end of the instruction, up to 4 bytes further on) or a pointer in its data (the low 32 bits). No other
    library can know the place: it is in no section, so it has no name."""
    if not cache.stays_writable(state):
        sys.exit(f'{CI}: the space for the answer at {state:#x} cannot be written ({WHAT})')
    for start, end, code in segs:
        have = cache.read(start, end - start)
        for shift in range(4) if code else (0,):
            words = array.array('i' if code else 'I', have[shift:shift + (len(have) - shift) // 4 * 4])
            if code:
                low = state - start - shift - 8
                hits = (i for i, v in enumerate(words) if low <= v + 4 * i < low + 12)
            else:
                low = state - cache.maps[0][0]
                hits = (i for i, v in enumerate(words) if low <= v < low + 8)
            for i in hits:
                sys.exit(f'{CI}: {start + shift + 4 * i:#x} refers to the space for the answer at {state:#x} ({WHAT})')


def sites(cache):
    """[(address, old, new, what)] for gen_cache.py. Stops the build if the call or the unused space isn't as expected."""
    init = cache.symbol(CI, INIT)
    site, usable = init + CALL, cache.symbol(CI, '_CIGLIsUsable')
    have = cache.read(site, 13).hex()
    secs, segs = sections(cache, CI)
    # the code: behind the last section of __TEXT, before the next library
    text = next(s for s in segs if s[0] == cache.images[CI])
    at = max(e for _a, e in secs if e <= text[1])
    at = max(at, text[1]) + 15 & ~15
    # the answer: a gap between two sections that may be written
    gaps = [e for (_a, e), (b, _e) in zip(secs, secs[1:]) if b - e >= 8 and any(w and s <= e and b <= t for s, t, w in segs)]
    if not gaps:
        sys.exit(f"{CI}: no spare byte in its data ({WHAT})")
    state = spare(cache, gaps[0], 8, 'the answer')
    unused(cache, state, [(s, t, s == text[0]) for s, t in regions(cache, CI)])
    # a pointer in the file: the low 32 bits are the distance from the start of the cache
    if struct.unpack('<I', cache.read(init + MSGSEND, 4))[0] != cache.symbol(OBJC, '_objc_msgSend') - cache.maps[0][0]:
        sys.exit(f'{CI}: the pointer to objc_msgSend is not where it was ({WHAT})')
    new = code(at, state, cache.symbol(DYLD, '__NSGetExecutablePath'), usable, init + MSGSEND, init + SOFTWARE)
    if at + len(new) > min(v for v in cache.images.values() if v > at):
        sys.exit(f'{CI}: {len(new)} bytes do not fit before the next library ({WHAT})')
    call = 'e8' + struct.pack('<i', at - site - 5).hex() + SITE[10:]
    if have != call:  # else it is a cache that has it already
        if have != SITE or site + 5 + struct.unpack('<i', bytes.fromhex(SITE[2:10]))[0] != usable:
            sys.exit(f'{CI}: {INIT}+{CALL:#x} is {have}, not the call of _CIGLIsUsable {SITE} ({WHAT})')
        spare(cache, at, len(new), 'the code')
    return [(at, '00' * len(new), new.hex(), WHAT), (site, SITE, call, WHAT + ' (the call)')]


if __name__ == '__main__':
    import gen_cache
    c = gen_cache.Cache(sys.argv[1])
    (at, _old, new, _), (site, old, call, _) = sites(c)
    with open(os.path.join(HERE, 'cisoft.26C62.bin'), 'wb') as f:
        f.write(bytes.fromhex(new))
    print(f'code {c.loc(at)[:2]} {len(new) // 2} bytes; call {c.loc(site)[:2]} {old} -> {call}')
