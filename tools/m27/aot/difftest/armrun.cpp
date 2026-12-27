// armrun FILE: runs a small macOS program (Mach-O, only the C library, math and C++ exceptions) under Linux. Built for aarch64 and started by
// qemu-aarch64 it gives the arm64 result of the very bytes that m27aot translates, without a Mac: rnd.py's truth. The x86_64 build of
// this file runs plain x86_64 programs the same way (to see where a compiler, not m27aot, makes the difference).
//   zig c++ -target aarch64-linux-musl -static -O1 -w -fno-sanitize=all armrun.cpp -o armrun
// Chained fixups are applied, imports come from musl and libc++abi, compact unwind entries become DWARF ones.
#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <typeinfo>
#include <vector>
#include <fcntl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include <unistd.h>
typedef uint64_t u64; typedef uint32_t u32; typedef uint8_t u8; typedef uint16_t u16;
extern "C" {
void *__cxa_allocate_exception(size_t) throw(); void __cxa_begin_catch(); void __cxa_end_catch(); void __cxa_free_exception(void *) throw(); void __cxa_throw(); void __gxx_personality_v0(); void _Unwind_Resume();
void __register_frame(const void *);
u64 guard_ = 0x5bd1e995a7c300ull; void *stdoutp_;
static void out(const char *s, size_t n) { while (n) { ssize_t k = write(1, s, n); if (k <= 0) _exit(99); s += k; n -= k; } }
static char ob[1 << 16]; static size_t on;
int m_fflush(void *) { out(ob, on); on = 0; return 0; }
static void put(const char *s, size_t n) { if (on + n > sizeof ob) m_fflush(0); if (n > sizeof ob) out(s, n); else memcpy(ob + on, s, n), on += n; }
#if __aarch64__
struct Args { u64 *a; u64 i() { return *a++; } double d() { double d; memcpy(&d, a++, 8); return d; } }; // Apple: every variable argument has 8 bytes on the stack
#else
struct Args { va_list a; u64 i() { return va_arg(a, u64); } double d() { return va_arg(a, double); } };
#endif
// Apple's %g keeps the zeros behind the point when a whole number lies exactly between two results and the lower
// one is taken: 2033505 is 2.03350e+06 there, 2.0335e+06 elsewhere (seen in macOS 27.3, both processors).
static void tie(char *b, double d) {
    if (fabs(d) < 1e6 || fabs(d) >= 1e15) return;
    u64 n = (u64)fabs(d), p = 10; while (n / p >= 1000000) p *= 10;
    if (n != fabs(d) || n % p != p / 2 || n / p % 2) return;
    char e[40]; snprintf(e, sizeof e, "%.5e", d); strcpy(b, e);
}
static std::string fmt(const char *f, Args &a) {
    std::string r;
    while (*f) {
        if (*f != '%') { r += *f++; continue; }
        std::string s = "%"; f++; while (strchr("0123456789.-+ #lhz", *f)) s += *f++;
        char c = *f++, b[600]; s += c; if (c == '%') { r += '%'; continue; }
        bool l = s.find('l') != s.npos || s.find('z') != s.npos;
        if (strchr("gfeGFEaA", c)) { double d = a.d(); if (d != d) d = NAN; snprintf(b, sizeof b, s.c_str(), d); if (s == "%g") tie(b, d); }
        else if (c == 's') snprintf(b, sizeof b, s.c_str(), (char *)a.i());
        else if (l || c == 'p') snprintf(b, sizeof b, s.c_str(), a.i());
        else if (strchr("dixXuco", c)) snprintf(b, sizeof b, s.c_str(), (int)a.i());
        else { fprintf(stderr, "format %s\n", s.c_str()); _exit(98); }
        r += b;
    }
    return r;
}
static int pr(const char *f, Args &a) { std::string s = fmt(f, a); put(s.data(), s.size()); return s.size(); }
static int spr(char *b, size_t n, const char *f, Args &a) { std::string s = fmt(f, a); if (n) { size_t k = s.size() < n - 1 ? s.size() : n - 1; memcpy(b, s.data(), k); b[k] = 0; } return s.size(); }
#if __aarch64__
int m_printf_(const char *f, u64 *a) { Args x = {a}; return pr(f, x); }
int m_snprintf_(char *b, size_t n, const char *f, u64 *a) { Args x = {a}; return spr(b, n, f, x); }
void m_printf(); void m_snprintf();
__asm__(".text\n.globl m_printf\nm_printf: mov x1, sp\n b m_printf_\n.globl m_snprintf\nm_snprintf: mov x3, sp\n b m_snprintf_\n");
#else
int m_printf(const char *f, ...) { Args x; va_start(x.a, f); return pr(f, x); }
int m_snprintf(char *b, size_t n, const char *f, ...) { Args x; va_start(x.a, f); return spr(b, n, f, x); }
#endif
int m_puts(const char *s) { put(s, strlen(s)); put("\n", 1); return 0; }
void m_exit(int c) { _exit(c); }
int m_zero() { return 0; }
void m_chk() { fprintf(stderr, "stack smashed\n"); _exit(97); }
void m_absent() { fprintf(stderr, "absent import\n"); _exit(96); }
int m_fork() { return fork(); }
}
// qsort as BSD's (Bentley and McIlroy), the one macOS has: the programs' compare functions count, so the order of the comparisons matters, not only the result.
typedef int cmpf(const void *, const void *);
static void sw(char *a, char *b, size_t n) { while (n--) { char t = *a; *a++ = *b; *b++ = t; } }
static char *med3(char *a, char *b, char *c, cmpf *f) { return f(a, b) < 0 ? (f(b, c) < 0 ? b : (f(a, c) < 0 ? c : a)) : (f(b, c) > 0 ? b : (f(a, c) < 0 ? a : c)); }
// and after too many partitions a heap sort
static void heap(char *v, size_t n, size_t es, cmpf *f) {
    char *b = v - es, k[256]; size_t p, c;
    for (size_t l = n / 2; l; l--) for (p = l; (c = p * 2) <= n; p = c) { if (c < n && f(b + c * es, b + (c + 1) * es) < 0) c++; if (f(b + c * es, b + p * es) <= 0) break; sw(b + p * es, b + c * es, es); }
    while (n > 1) {
        memcpy(k, b + n * es, es); memcpy(b + n * es, b + es, es); n--;
        for (p = 1; (c = p * 2) <= n; p = c) { if (c < n && f(b + c * es, b + (c + 1) * es) < 0) c++; memcpy(b + p * es, b + c * es, es); }
        for (;;) { c = p; p = c / 2; if (c == 1 || f(k, b + p * es) < 0) { memcpy(b + c * es, k, es); break; } memcpy(b + c * es, b + p * es, es); }
    }
}
static void qs(void *v, size_t n, size_t es, cmpf *f, int depth) {
    char *a = (char *)v, *pa, *pb, *pc, *pd, *pl, *pm, *pn; int c, sc; size_t r;
loop: if (depth-- <= 0) { heap(a, n, es, f); return; } sc = 0;
    if (n <= 7) { for (pm = a + es; pm < a + n * es; pm += es) for (pl = pm; pl > a && f(pl - es, pl) > 0; pl -= es) sw(pl, pl - es, es); return; }
    pm = a + n / 2 * es;
    if (n > 7) { pl = a; pn = a + (n - 1) * es; if (n > 40) { size_t d = n / 8 * es; pl = med3(pl, pl + d, pl + 2 * d, f); pm = med3(pm - d, pm, pm + d, f); pn = med3(pn - 2 * d, pn - d, pn, f); } pm = med3(pl, pm, pn, f); }
    sw(a, pm, es); pa = pb = a + es; pc = pd = a + (n - 1) * es;
    for (;;) {
        while (pb <= pc && (c = f(pb, a)) <= 0) { if (!c) { sc = 1; sw(pa, pb, es); pa += es; } pb += es; }
        while (pb <= pc && (c = f(pc, a)) >= 0) { if (!c) { sc = 1; sw(pc, pd, es); pd -= es; } pc -= es; }
        if (pb > pc) break;
        sw(pb, pc, es); sc = 1; pb += es; pc -= es;
    }
    pn = a + n * es; r = std::min(pa - a, pb - pa); sw(a, pb - r, r); r = std::min((size_t)(pd - pc), (size_t)(pn - pd) - es); sw(pb, pn - r, r);
    if (!sc) { r = 1 + n / 4; for (pm = a + es; pm < pn; pm += es) for (pl = pm; pl > a && f(pl - es, pl) > 0; pl -= es) { sw(pl, pl - es, es); if (++sc > r) goto never; } return; }
never:
    if ((r = pb - pa) > es) qs(a, r / es, es, f, depth);
    if ((r = pd - pc) > es) { a = pn - r; n = r / es; goto loop; }
}
extern "C" void m_qsort(void *v, size_t n, size_t es, cmpf *f) { qs(v, n, es, f, n ? 2 * (63 - __builtin_clzll(n)) : 0); }
static u64 imp(const std::string &n) {
#define F(s, f) if (n == s) return (u64)(f)
    F("_abs", (int (*)(int))abs); F("___cxa_allocate_exception", __cxa_allocate_exception); F("___cxa_begin_catch", __cxa_begin_catch); F("___cxa_end_catch", __cxa_end_catch);
    F("___cxa_free_exception", __cxa_free_exception); F("___cxa_throw", __cxa_throw); F("___gxx_personality_v0", __gxx_personality_v0); F("__Unwind_Resume", _Unwind_Resume);
    F("__exit", m_exit); F("_exit", m_exit); F("_fflush", m_fflush); F("_fork", m_fork); F("_wait", wait); F("_write", write); F("_printf", m_printf); F("_snprintf", m_snprintf); F("_puts", m_puts);
    F("_setvbuf", m_zero); F("_sigaction", m_zero); F("_sigaltstack", m_zero); F("___stack_chk_guard", &guard_); F("___stack_chk_fail", m_chk); F("___stdoutp", &stdoutp_);
    F("_memcpy", memcpy); F("_memmove", memmove); F("_memset", memset); F("_bzero", bzero); F("___bzero", bzero); F("_qsort", m_qsort); F("__ZTId", &typeid(double)); F("__ZTIi", &typeid(int));
    F("__Z7toloweri", (int (*)(int))tolower); F("__Z7toupperi", (int (*)(int))toupper);
    F("___tolower", (int (*)(int))tolower); F("___toupper", (int (*)(int))toupper); F("_tolower", (int (*)(int))tolower); F("_toupper", (int (*)(int))toupper);
#define M1(f) F("_" #f, (double (*)(double))f); F("_" #f "f", (float (*)(float))f)
#define M2(f) F("_" #f, (double (*)(double, double))f); F("_" #f "f", (float (*)(float, float))f)
    M2(fmax); M2(fmin); M2(fmod); M2(fdim); M1(round); M1(rint); M1(nearbyint); M1(floor); M1(ceil); M1(trunc); M1(sqrt);
    F("_fma", (double (*)(double, double, double))fma); F("_fmaf", (float (*)(float, float, float))fma);
    fprintf(stderr, "no import %s\n", n.c_str()); return (u64)m_absent;
}
struct Seg { u64 va, off; };
static u8 *base = (u8 *)0x100000000ull;
static void u4(std::vector<u8> &v, u32 x) { v.insert(v.end(), (u8 *)&x, (u8 *)&x + 4); }
static void u8_(std::vector<u8> &v, u64 x) { v.insert(v.end(), (u8 *)&x, (u8 *)&x + 8); }
static void uleb(std::vector<u8> &v, u32 x) { do { u8 b = x & 127; x >>= 7; v.push_back(x ? b | 128 : b); } while (x); }
#if __x86_64__
static void fde(u64 fn, u64 end, u32 enc, u64 pers, u64 lsda, const u8 *eh) {
    u32 mode = enc >> 24 & 15;
    if (mode == 4) { __register_frame(eh + (enc & 0xffffff)); return; }
    if (mode != 1) return; // without a frame pointer: only leaves and what nothing is thrown through
    std::vector<u8> c, d; u4(c, 0); c.push_back(1);
    if (pers) { for (char k : {'z', 'P', 'L', '\0'}) c.push_back(k); c.push_back(1); c.push_back(0x78); c.push_back(16); c.push_back(10); c.push_back(0); u8_(c, pers); c.push_back(0); }
    else { c.push_back(0); c.push_back(1); c.push_back(0x78); c.push_back(16); }
    c.push_back(0x0c); uleb(c, 6); uleb(c, 16); c.push_back(0x80 | 6); uleb(c, 2); c.push_back(0x80 | 16); uleb(c, 1);
    static const u8 rn[] = {0, 3, 12, 13, 14, 15, 0, 0}; u32 off = enc >> 16 & 0xff;
    for (int i = 0; i < 5; i++) if (u8 r = rn[enc >> 3 * i & 7]) c.push_back(0x80 | r), uleb(c, off - i + 2);
    while ((c.size() + 4) % 8) c.push_back(0);
    u8_(d, fn); u8_(d, end - fn); if (pers) { d.push_back(8); u8_(d, lsda); } while (d.size() % 8) d.push_back(0);
    u8 *m = (u8 *)malloc(c.size() + d.size() + 24); u32 n = c.size(); memcpy(m, &n, 4); memcpy(m + 4, c.data(), n);
    u8 *f = m + 4 + n; n = d.size() + 4; memcpy(f, &n, 4); n = f + 4 - m; memcpy(f + 4, &n, 4); memcpy(f + 8, d.data(), d.size()); n = 0; memcpy(f + 8 + d.size(), &n, 4);
    __register_frame(f);
}
#else
static void fde(u64 fn, u64 end, u32 enc, u64 pers, u64 lsda, const u8 *eh) {
    u32 mode = enc >> 24 & 15;
    if (mode == 3) { __register_frame(eh + (enc & 0xffffff)); return; }
    std::vector<u8> c, d; // CIE: id 0, version 1, "zPL" with absolute pointers, code align 1, data align -8, return register 30
    u4(c, 0); c.push_back(1); for (char k : {'z', 'P', 'L', '\0'}) c.push_back(k); c.push_back(1); c.push_back(0x78); c.push_back(30);
    c.push_back(10); c.push_back(0); u8_(c, pers); c.push_back(0);
    if (!pers) { c.clear(); u4(c, 0); c.push_back(1); c.push_back(0); c.push_back(1); c.push_back(0x78); c.push_back(30); }
    std::vector<int> regs;
    static const int pair[] = {19, 21, 23, 25, 27}, dp[] = {72, 74, 76, 78};
    for (int i = 0; i < 5; i++) if (enc >> i & 1) regs.push_back(pair[i]), regs.push_back(pair[i] + 1);
    for (int i = 0; i < 4; i++) if (enc >> (8 + i) & 1) regs.push_back(dp[i]), regs.push_back(dp[i] + 1);
    u32 at;
    if (mode == 4) { c.push_back(0x0c); uleb(c, 29); uleb(c, 16); c.push_back(0x80 | 29); uleb(c, 2); c.push_back(0x80 | 30); uleb(c, 1); at = 3; }
    else { c.push_back(0x0c); uleb(c, 31); uleb(c, (enc >> 12 & 0xfff) * 16); c.push_back(0x09); uleb(c, 30); uleb(c, 30); at = 1; }
    for (int r : regs) { if (r < 64) c.push_back(0x80 | r), uleb(c, at); else c.push_back(5), uleb(c, r), uleb(c, at); at++; }
    while ((c.size() + 4) % 8) c.push_back(0);
    u8_(d, fn); u8_(d, end - fn); if (pers) { d.push_back(8); u8_(d, lsda); } while (d.size() % 8) d.push_back(0);
    u8 *m = (u8 *)malloc(c.size() + d.size() + 24); u32 n = c.size(); memcpy(m, &n, 4); memcpy(m + 4, c.data(), n);
    u8 *f = m + 4 + n; n = d.size() + 4; memcpy(f, &n, 4); n = f + 4 - m; memcpy(f + 4, &n, 4); memcpy(f + 8, d.data(), d.size()); n = 0; memcpy(f + 8 + d.size(), &n, 4);
    __register_frame(f);
}
#endif
static void unwind(const u8 *u, const u8 *eh) {
    const u32 *h = (const u32 *)u; const u32 *com = (const u32 *)(u + h[1]), *per = (const u32 *)(u + h[3]); 
    struct Ix { u32 fn, page, lsda; }; const Ix *ix = (const Ix *)(u + h[5]); u32 n = h[6];
    struct E { u32 fn, enc; }; std::vector<E> es;
    for (u32 i = 0; i + 1 < n; i++) {
        const u8 *p = u + ix[i].page; if (!ix[i].page) continue;
        if (*(u32 *)p == 2) { const u32 *e = (const u32 *)(p + ((u16 *)p)[2]); for (int k = 0; k < ((u16 *)p)[3]; k++) es.push_back({e[2 * k], e[2 * k + 1]}); }
        else { const u32 *e = (const u32 *)(p + ((u16 *)p)[2]), *own = (const u32 *)(p + ((u16 *)p)[4]);
            for (int k = 0; k < ((u16 *)p)[3]; k++) { u32 c = e[k] >> 24; es.push_back({ix[i].fn + (e[k] & 0xffffff), c < h[2] ? com[c] : own[c - h[2]]}); } }
    }
    const u32 *ls = (const u32 *)(u + ix[0].lsda), *le = (const u32 *)(u + ix[n - 1].lsda);
    for (size_t i = 0; i < es.size(); i++) {
        u32 enc = es[i].enc; if (!(enc >> 24 & 15)) continue;
        u64 l = 0; if (enc & 0x40000000) for (const u32 *q = ls; q < le; q += 2) if (q[0] == es[i].fn) l = (u64)base + q[1];
        u32 pi = enc >> 28 & 3;
        fde((u64)base + es[i].fn, (u64)base + (i + 1 < es.size() ? es[i + 1].fn : ix[n - 1].fn), enc, pi ? *(u64 *)(base + per[pi - 1]) : 0, l, eh);
    }
}
int main(int argc, char **argv) {
    int fd = open(argv[1], O_RDONLY); struct stat st; if (fd < 0 || fstat(fd, &st)) return 95;
    u8 *f = (u8 *)mmap(0, st.st_size, PROT_READ, MAP_PRIVATE, fd, 0); u32 nc = ((u32 *)f)[4];
    std::vector<Seg> segs; u64 fix = 0, entry = 0; const u8 *ui = 0, *eh = 0; std::vector<std::pair<u64, u64>> inits; u64 text = 0, textn = 0;
    const u8 *c = f + 32;
    for (u32 i = 0; i < nc; i++, c += ((u32 *)c)[1]) {
        u32 cmd = *(u32 *)c;
        if (cmd == 0x19) {
            u64 va = *(u64 *)(c + 24), vs = *(u64 *)(c + 32), fo = *(u64 *)(c + 40), fs = *(u64 *)(c + 48); segs.push_back({va, fo});
            if (!strncmp((char *)c + 8, "__PAGEZERO", 16) || !vs) continue;
            if (mmap((void *)va, vs, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE, -1, 0) != (void *)va) { perror("map"); return 94; }
            memcpy((void *)va, f + fo, fs); if (!strncmp((char *)c + 8, "__TEXT", 16)) text = va, textn = vs;
            const u8 *s = c + 72; for (u32 k = 0; k < *(u32 *)(c + 64); k++, s += 80) {
                if (!strncmp((char *)s, "__unwind_info", 16)) ui = (u8 *)*(u64 *)(s + 32);
                if (!strncmp((char *)s, "__eh_frame", 16)) eh = (u8 *)*(u64 *)(s + 32);
                if (!strncmp((char *)s, "__init_offsets", 16)) inits.push_back({*(u64 *)(s + 32), *(u64 *)(s + 40)});
            }
        } else if (cmd == 0x80000034) fix = *(u32 *)(c + 8);
        else if (cmd == 0x80000028) entry = *(u64 *)(c + 8);
    }
    const u8 *h = f + fix; const u32 *hh = (u32 *)h; std::vector<u64> im;
    for (u32 i = 0; i < hh[4]; i++) { if (hh[5] != 1) return 93; u32 v = ((u32 *)(h + hh[2]))[i]; im.push_back(imp((char *)h + hh[3] + (v >> 9))); }
    const u32 *si = (u32 *)(h + hh[1]);
    for (u32 i = 0; i < si[0]; i++) if (si[1 + i]) {
        const u8 *s = (u8 *)si + si[1 + i]; u16 ps = *(u16 *)(s + 4), pf = *(u16 *)(s + 6), pc = *(u16 *)(s + 20); u64 so = *(u64 *)(s + 8);
        if (pf != 2 && pf != 6) { fprintf(stderr, "pointer format %d\n", pf); return 92; }
        for (int p = 0; p < pc; p++) { u16 o = ((u16 *)(s + 22))[p]; if (o == 0xffff) continue;
            u8 *q = base + so + (u64)p * ps + o;
            for (;;) { u64 v = *(u64 *)q; u32 nx = v >> 51 & 0xfff; if (v >> 63) *(u64 *)q = im[v & 0xffffff] + (v >> 24 & 0xff); else *(u64 *)q = (v & 0xfffffffffull) + (pf == 6 ? (u64)base : 0) + ((v >> 36 & 0xff) << 56); if (!nx) break; q += nx * 4; } }
    }
    if (ui) unwind(ui, eh);
    __builtin___clear_cache((char *)text, (char *)text + textn); mprotect((void *)text, textn, PROT_READ | PROT_EXEC);
    for (auto &x : inits) for (u64 k = 0; k < x.second / 4; k++) ((void (*)())(base + ((u32 *)x.first)[k]))();
    int r = ((int (*)(int, char **))(base + entry))(1, argv + 1); m_fflush(0); return r;
}
