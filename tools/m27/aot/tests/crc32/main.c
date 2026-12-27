/* aot_crc32 of rt/aot_rt.c, on every way through it (this processor's, without PCLMULQDQ, without SSE4.2, without
 * both), against long division a bit at a time and the published check values of the two checksums. */
#include "aot.h"
#include "crc.c" /* cut out of aot_rt.c by tests/crc32.rs */
#include <stdio.h>
#include <time.h>

static u32 slow(u32 crc, u64 v, u32 sz, u32 c) {
    u64 poly = c ? 0x105EC76F1ull : 0x1DB710641ull; /* with its x^32, lowest power in the highest bit */
    unsigned __int128 m = (unsigned __int128)(sz == 3 ? v : v & ((1ull << (8 << sz)) - 1)) ^ crc;
    for (u32 i = 0; i < 8u << sz; i++)
        if (m >> i & 1) m ^= (unsigned __int128)poly << i;
    return (u32)(m >> (8 << sz));
}
static u32 text(const char *s, u32 c) {
    u32 r = ~0u;
    for (; *s; s++) r = aot_crc32(r, (u8)*s, 0, c);
    return ~r;
}
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1e9 + t.tv_nsec; }

int main(int argc, char **argv) {
    (void)argv;
    u64 s = 88172645463325252ull, bad = 0, cases = 0;
    aot_crc32(0, 0, 0, 0);
    u32 cpu = crc_cpu, ways[4] = {cpu, cpu & ~CRC_CLMUL, cpu & ~CRC_SSE42, 1};
    printf("processor: pclmulqdq %d, sse4.2 %d\n", !!(cpu & CRC_CLMUL), !!(cpu & CRC_SSE42));
    for (int w = 0; w < 4; w++) {
        crc_cpu = ways[w];
        bad += text("123456789", 0) != 0xCBF43926u;
        bad += text("123456789", 1) != 0xE3069283u;
        for (int i = 0; i < 400000; i++, cases++) {
            s ^= s << 13; s ^= s >> 7; s ^= s << 17;
            u64 v = s * 0x9E3779B97F4A7C15ull;
            u32 r = s >> 20, sz = i & 3, c = i >> 2 & 1;
            if (i % 7 == 0) r = i % 2 ? 0 : ~0u;
            if (i % 11 == 0) v = i % 2 ? 0 : ~0ull;
            if (i % 13 == 0) v = 1ull << (s >> 58);
            bad += aot_crc32(r, v, sz, c) != slow(r, v, sz, c);
        }
    }
    printf("%llu cases, %llu wrong\n", (unsigned long long)cases, (unsigned long long)bad);
    if (argc > 1)
        for (int w = 3; w >= 0; w -= 3)
            for (u32 c = 0; c < 2; c++)
                for (u32 sz = 0; sz < 4; sz++) {
                    double best = 1e18;
                    crc_cpu = ways[w];
                    for (int n = 0; n < 9; n++) {
                        u32 r = 1;
                        double t = now();
                        for (u64 i = 0; i < 200000; i++) r = aot_crc32(r, i * 0x9E3779B97F4A7C15ull, sz, c);
                        __asm__ volatile("" : : "r"(r));
                        if ((t = now() - t) < best) best = t;
                    }
                    printf("%s crc32%s %d bytes: %.2f ns\n", w ? "loop" : "now ", c ? "c" : " ", 1 << sz, best / 200000);
                }
    return bad != 0;
}
