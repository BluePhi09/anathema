// difftest: flags=-O2
// The eight crc32 instructions with start values of their own (intops has them with the value itself), alone and in the
// loops programs use; and how long a megabyte takes (stderr: not compared).
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#define N __attribute__((noinline)) static
#if __arm64__
#include <arm_acle.h>
#define C(name, type) N uint32_t name(uint32_t c, uint64_t v) { return __##name(c, (type)v); }
#else /* what they do, for the comparison with a plain x86_64 build */
static uint32_t soft(uint32_t c, uint64_t v, int n, uint32_t p) { for (int i = 0; i < n; i++) { c ^= (uint8_t)(v >> 8 * i); for (int k = 0; k < 8; k++) c = c >> 1 ^ (p & -(c & 1)); } return c; }
#define C(name, type) N uint32_t name(uint32_t c, uint64_t v) { return soft(c, v, sizeof(type), strstr(#name, "32c") ? 0x82F63B78u : 0xEDB88320u); }
#endif
C(crc32b, uint8_t) C(crc32h, uint16_t) C(crc32w, uint32_t) C(crc32d, uint64_t)
C(crc32cb, uint8_t) C(crc32ch, uint16_t) C(crc32cw, uint32_t) C(crc32cd, uint64_t)
typedef uint32_t F(uint32_t, uint64_t);
static F *const f[2][4] = {{crc32b, crc32h, crc32w, crc32d}, {crc32cb, crc32ch, crc32cw, crc32cd}};
static uint8_t buf[1 << 20];
N uint32_t sum(int c, const uint8_t *p, size_t n) {
  uint32_t r = ~0u; uint64_t v;
  for (; n >= 8; p += 8, n -= 8) { memcpy(&v, p, 8); r = f[c][3](r, v); }
  if (n & 4) { uint32_t w; memcpy(&w, p, 4); r = f[c][2](r, w); p += 4; }
  if (n & 2) { uint16_t w; memcpy(&w, p, 2); r = f[c][1](r, w); p += 2; }
  if (n & 1) r = f[c][0](r, *p);
  return ~r;
}
int main(void) {
  uint64_t s = 88172645463325252u;
  for (size_t i = 0; i < sizeof buf; i++) { s ^= s << 13; s ^= s >> 7; s ^= s << 17; buf[i] = s >> 24; }
  static const uint32_t start[] = {0, 1, 0xff, 0x100, 0xffff, 0x10000, 0x80000000, 0xffffffff, 0x12345678};
  for (int c = 0; c < 2; c++) {
    for (int w = 0; w < 4; w++) {
      uint64_t h = 0;
      for (int i = 0; i < 9; i++) for (int b = -1; b < 64; b++) h = h * 1099511628211u ^ f[c][w](start[i], b < 0 ? 0 : 1ull << b);
      for (int i = 0; i < 20000; i++) { s ^= s << 13; s ^= s >> 7; s ^= s << 17; h = h * 1099511628211u ^ f[c][w](s >> 9, s * 0x9E3779B97F4A7C15u); }
      printf("%s %d: %016llx %08x\n", c ? "crc32c" : "crc32", 8 << w, h, f[c][w](0x12345678, 0x9abcdef055aa33cc));
    }
    printf("123456789: %08x\n", sum(c, (const uint8_t *)"123456789", 9)); // CBF43926 and E3069283
    for (size_t n = 0; n < 40; n++) printf("%08x%c", sum(c, buf + n, n), n % 8 == 7 ? '\n' : ' ');
    struct timespec a, b; clock_gettime(CLOCK_MONOTONIC, &a);
    printf("1 MB: %08x\n", sum(c, buf, sizeof buf));
    clock_gettime(CLOCK_MONOTONIC, &b);
    fprintf(stderr, "%s 1 MB: %.2f ms\n", c ? "crc32c" : "crc32", (b.tv_sec - a.tv_sec) * 1e3 + (b.tv_nsec - a.tv_nsec) / 1e6);
  }
}
