// difftest: flags=-O1
// Memory another thread changes, read with plain loads: two reads of one address are two loads, and a loop that waits
// for a flag ends (hub 2647; Cranelift made one load of them, and the loop waited for ever). LIMIT ends a loop that hangs.
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>
#define N __attribute__((noinline))
#define LIMIT 4000000000ul
static union { uint32_t w; uint64_t d[8]; uint8_t b; } flag __attribute__((aligned(64)));
static volatile uint32_t count, stop;
static void *setter(void *a) { usleep(20000); memset(&flag, 1, sizeof flag); __sync_synchronize(); return a; }
static void *counter(void *a) { while (!stop) count++; return a; }

// the first read decides whether there is a loop at all, as compilers write `while (!flag)`
#define WAIT(name, load, test) \
  N static unsigned long name(void *p) { unsigned long n = 0, t; \
    __asm__ volatile(load "\n" test "\n cbnz %1, 2f\n1: add %0, %0, #1\n cmp %0, %3\n b.hs 2f\n yield\n" load "\n" test "\n cbz %1, 1b\n2:" \
      : "+r"(n), "=&r"(t) : "r"(p), "r"(LIMIT) : "cc", "memory", "x9", "v0", "v1"); return n; }
WAIT(w_ldr, "ldr %w1, [%2]", "")
WAIT(w_ldrx, "ldr %1, [%2]", "")
WAIT(w_ldrb, "ldrb %w1, [%2]", "")
WAIT(w_ldrsw, "ldrsw %1, [%2]", "")
WAIT(w_ldur, "ldur %w1, [%2, #3]", "")
WAIT(w_ldp, "ldp x9, %1, [%2]", "")
WAIT(w_ldrd, "ldr d0, [%2]", "fmov %1, d0")
WAIT(w_ldrq, "ldr q0, [%2]", "umov %1, v0.d[1]")
WAIT(w_ldpq, "ldp q0, q1, [%2]", "umov %1, v1.d[1]")
WAIT(w_ld1, "ld1 {v0.16b}, [%2]", "umov %1, v0.d[1]")
WAIT(w_ld1r, "ld1r {v0.4s}, [%2]", "umov %w1, v0.s[3]")
WAIT(w_ld1l, "ld1 {v0.s}[2], [%2]", "umov %w1, v0.s[2]")
// the value just stored is not what the next load must see
N static unsigned long w_store(void *p) { volatile int *f = p; unsigned long n = 0; *f = 0; while (!*f && n < LIMIT) n++; return n; }
N static unsigned long w_c(void *p) { volatile int *f = p; unsigned long n = 0; while (!*f && n < LIMIT) n++; return n; }

// two reads with 20000 turns of a loop without memory in between, while the other thread counts
N static int two(volatile uint32_t *p) { int differ = 0;
  for (int i = 0; i < 200; i++) { uint32_t a = *p, b; for (int k = 0; k < 20000; k++) __asm__ volatile("" : "+r"(k)); b = *p; differ += a != b; }
  return differ; }

int main(void) {
  static const struct { const char *n; unsigned long (*f)(void *); } t[] = {{"ldr", w_ldr}, {"ldr x", w_ldrx}, {"ldrb", w_ldrb}, {"ldrsw", w_ldrsw}, {"ldur", w_ldur},
    {"ldp", w_ldp}, {"ldr d", w_ldrd}, {"ldr q", w_ldrq}, {"ldp q", w_ldpq}, {"ld1", w_ld1}, {"ld1r", w_ld1r}, {"ld1 lane", w_ld1l}, {"after a store", w_store}, {"volatile in c", w_c}};
  pthread_t th;
  for (unsigned i = 0; i < sizeof t / sizeof *t; i++) {
    memset(&flag, 0, sizeof flag);
    pthread_create(&th, 0, setter, 0);
    unsigned long n = t[i].f(&flag);
    pthread_join(th, 0);
    printf("%s: %s\n", t[i].n, n == 0 ? "did not wait" : n >= LIMIT ? "hangs" : "ends");
  }
  pthread_create(&th, 0, counter, 0);
  while (!count) usleep(100);
  int d = two(&count); stop = 1; pthread_join(th, 0);
  printf("two reads: %s\n", d ? "differ" : "always the same");
}
