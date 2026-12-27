#!/usr/bin/env python3
"""gen.py's random programs against real arm64 results, without a Mac: every program is built once, for arm64; qemu-aarch64 runs those bytes
(armrun.cpp), macOS in a VM runs their translation.

  rnd.py build DIR FIRST COUNT [-j N]                        batches of 20 programs: DIR/arm/rK, results of qemu in DIR/truth/rK
  rnd.py translate DIR M27AOT RT [-j N] [--more]             DIR/run/rK, packed into DIR/run.tgz with guest.sh (needs the cranelift backend);
                                                             --more keeps what is there: only for the same M27AOT and RT
  (in the VM: tar xzf run.tgz && cd run && bash guest.sh; bring out/ back as DIR/out)
  rnd.py compare DIR                                         what differs; exit status 1 if anything does

Not a plain x86_64 build as the truth: the same C may give another result there. -ffast-math lets each compiler regroup sums and products its own
way (last bit), fmin(-0, 0) may be either zero, arm64 fuses a * b + c, and an x86_64 division by zero ends the program (2026-12-27: 11 of 800).
Programs with a second image are left out (armrun loads one file). Batches with an odd number use the crc32 instructions for gen.py's bit counts.
SDK=MacOSX.sdk in the environment. Needs clang, ld64.lld, zig, qemu-aarch64."""
import argparse, collections, concurrent.futures as cf, os, re, subprocess, sys
HERE = os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0, HERE)
NICE = ['nice', '-n', '39']
CRC = ''.join('static inline uint32_t x%s_(uint32_t c, uint64_t v) { uint32_t r; __asm__(".arch_extension crc\\n%s %%w0, %%w1, %%%s2" : "=r"(r) : "r"(c), "r"(v)); return r; }\n'
              % (i, i, 'x' if i.endswith('x') else 'w') for i in ('crc32b', 'crc32h', 'crc32w', 'crc32x', 'crc32cb', 'crc32ch', 'crc32cw', 'crc32cx'))
GUEST = r'''export MallocNanoZone=0; mkdir -p ../out
one() { perl -e 'alarm 600; exec @ARGV' ./$1 > ../out/$1 2> ../out/$1.err < /dev/null; echo "exit $?" >> ../out/$1; }
export -f one; ls | grep '^r[0-9]*$' | xargs -P 4 -I N bash -c 'one N'; cd ..; ls out | grep -vc err
'''


def sh(c, **k):
    r = subprocess.run(NICE + c, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, **k)
    if r.returncode: raise RuntimeError(' '.join(c[-3:]) + ': ' + r.stdout.decode(errors='replace')[-600:])


def generators():
    t = open(HERE + '/gen.py').read(); r = t
    for a, b in (("['__builtin_clz', '__builtin_ctz', '__builtin_popcount', '__builtin_bswap32', '__builtin_bitreverse32']", "['xcrc32b', 'xcrc32h', 'xcrc32w', 'xcrc32cb', 'xcrc32cw']"),
                 ("['__builtin_clzll', '__builtin_ctzll', '__builtin_popcountll', '__builtin_bswap64', '__builtin_bitreverse64']", "['xcrc32x', 'xcrc32cx', 'xcrc32x', 'xcrc32cx', 'xcrc32ch']")):
        assert r.count(a) == 1; r = r.replace(a, b)
    o = []
    for s in (t, r):
        g = {'__name__': 'gen', '__file__': HERE + '/gen.py'}; exec(compile(s, 'gen', 'exec'), g); o.append(g['G'])
    return o


def build(a, k, G):
    gs, s = [], a.first + k * 1000
    while len(gs) < 20:
        q = G[k % 2](s); s += 1
        if not q.lib: gs.append(q)
    d = '%s/arm/r%d' % (a.dir, k); os.makedirs(d, exist_ok=True); objs = []
    base = ['-target', 'arm64-apple-macos14', '-isysroot', os.environ['SDK']]
    for q in gs:
        src = q.source(False)
        if k % 2: src = '#include <stdint.h>\n' + CRC + re.sub(r'\bx(crc32c?[bhwx])\(', r'x\1_((uint32_t)H, ', src)
        src = re.sub(r'\b(f\d+|H|depth|calls|vol|gi|gd|gb|va_int|va_mix|pmath|pchar|pprint|main)\b', r'\1_%d' % q.seed, src)
        f = '%s/%d%s' % (d, q.seed, '.cpp' if q.cxx else '.c')
        open(f, 'w').write(src.replace('int main_', 'extern "C" int main_') if q.cxx else src)
        sh((['clang++', '-std=c++17'] if q.cxx else ['clang', '-std=gnu11']) + q.flags.split() + base + ['-w', '-Wno-c++11-narrowing', '-fno-strict-aliasing', '-fwrapv', '-c', f, '-o', f + '.o'])
        objs.append(f + '.o')
    m = d + '/m.c' # one process a program
    open(m, 'w').write('int printf(const char *, ...); int fork(void); int wait(int *); void _exit(int); int fflush(void *);\n' + ''.join('int main_%d(void);\n' % q.seed for q in gs) + 'int main(void) {\n' +
                       ''.join('  printf("= %d\\n"); fflush(0); if (!fork()) { printf("exit %%d\\n", main_%d()); fflush(0); _exit(0); } { int s = 0; wait(&s); if (s & 127) printf("signal %%d\\n", s & 127); fflush(0); }\n' % (q.seed, q.seed) for q in gs) + '}\n')
    sh(['clang'] + base + ['-c', m, '-o', m + '.o']); sh(['clang'] + base + ['-w', '-O1', '-c', HERE + '/guard.c', '-o', d + '/guard.o'])
    sh(['clang++'] + base + ['-fuse-ld=lld'] + objs + [m + '.o', d + '/guard.o', '-o', '%s/r%d' % (d, k)])
    for o in objs: os.unlink(o)
    with open('%s/truth/r%d' % (a.dir, k), 'wb') as f, open('%s/truth/r%d.err' % (a.dir, k), 'wb') as e:
        r = subprocess.run(NICE + ['timeout', '-k', '5', '7200', 'qemu-aarch64', '-cpu', 'max', a.dir + '/armrun', '%s/r%d' % (d, k)], stdout=f, stderr=e); f.write(b'exit %d\n' % r.returncode)


def translate(a, k):
    n = 'r%d' % k
    if a.more and os.path.exists('%s/run/%s' % (a.dir, n)): return
    sh([a.aot, '%s/arm/%s/%s' % (a.dir, n, n), '-o', '%s/run/%s' % (a.dir, n), '--work', '%s/work/%s' % (a.dir, n), '--backend', 'cranelift', '--jobs', '1', '--portable', '--rt-objs', a.rt])


def parts(p):
    t = open(p, 'rb').read().decode('latin1'); t = t[:t.rfind('exit ')]
    return dict(q.split('\n', 1) for q in re.split(r'(?m)^= ', t)[1:])


def compare(a, ks):
    c = collections.Counter(); bad = []
    for k in ks:
        t, o = parts('%s/truth/r%d' % (a.dir, k)), parts('%s/out/r%d' % (a.dir, k)) if os.path.exists('%s/out/r%d' % (a.dir, k)) else {}
        for s in sorted(set(t) | set(o)):
            x, y = t.get(s), o.get(s)
            r = 'no arm64 result' if x is None else 'no translated result' if y is None else 'equal' if x == y else 'differs'
            c[r] += 1
            if r != 'equal': bad.append((k, s, r, next(((p, q) for p, q in zip((x or '').split('\n') + [''], (y or '').split('\n') + ['']) if p != q), '')))
    for b in bad[:40]: print(*b)
    print(sum(c.values()), 'programs:', dict(c)); return bool(bad) or not c


def main():
    p = argparse.ArgumentParser(); p.add_argument('what', choices=['build', 'translate', 'compare']); p.add_argument('dir'); p.add_argument('x', nargs='*'); p.add_argument('-j', type=int, default=8); p.add_argument('--more', action='store_true')
    a = p.parse_args(); a.dir = os.path.abspath(a.dir)
    for d in ('arm', 'truth', 'run', 'work'): os.makedirs(a.dir + '/' + d, exist_ok=True)
    if a.what == 'build':
        a.first = int(a.x[0]); G = generators(); ks = range((int(a.x[1]) + 19) // 20); f = lambda k: build(a, k, G)
        sh(['zig', 'c++', '-target', 'aarch64-linux-musl', '-static', '-O1', '-w', '-fno-sanitize=all', HERE + '/armrun.cpp', '-o', a.dir + '/armrun'])
    else:
        ks = sorted(int(n[1:]) for n in os.listdir(a.dir + '/arm') if os.path.exists('%s/arm/%s/%s' % (a.dir, n, n)))
        if a.what == 'compare': return compare(a, ks)
        a.aot, a.rt = map(os.path.abspath, a.x); f = lambda k: translate(a, k)
    bad = 0
    with cf.ThreadPoolExecutor(a.j) as ex:
        for k, r in [(k, ex.submit(f, k)) for k in ks]:
            try: r.result()
            except RuntimeError as e: bad += 1; print('r%d:' % k, e)
    if a.what == 'translate':
        open(a.dir + '/run/guest.sh', 'w').write(GUEST); sh(['tar', 'czf', a.dir + '/run.tgz', '-C', a.dir, 'run'])
    print(len(ks), 'batches,', bad, 'failed'); return bad


if __name__ == '__main__': sys.exit(1 if main() else 0)
