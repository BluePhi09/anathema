// difftest: flags=-O2
// On arm64 the thunk of a thread-local variable keeps every register but x0, so compilers leave values in x1..x17 and v0..v31
// around it. Its first use on a thread allocates, and with the program's own malloc zone that runs translated code.
#include <malloc/malloc.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static malloc_zone_t *under, mine;
static atomic_int calls;
static size_t z_size(malloc_zone_t *z, const void *p) { return under->size(under, p); }
__attribute__((noinline)) static long spoil(long a, long b, long c, long d, long e, long f, long g, long h, double p, double q, double r, double s) {
  return (a ^ b) * (c ^ d) + (e ^ f) * (g ^ h) + (long)(p * q + r * s);
}
static atomic_long sink;
static void *z_malloc(malloc_zone_t *z, size_t n) {
  calls++;
  sink += spoil(n + 1, n + 2, n + 3, n + 4, n + 5, n + 6, n + 7, n + 8, n + .5, n + 1.5, n + 2.5, n + 3.5);
  return under->malloc(under, n);
}
static void *z_calloc(malloc_zone_t *z, size_t k, size_t n) { calls++; return under->calloc(under, k, n); }
static void *z_valloc(malloc_zone_t *z, size_t n) { return under->valloc(under, n); }
static void z_free(malloc_zone_t *z, void *p) { calls++; under->free(under, p); }
static void *z_realloc(malloc_zone_t *z, void *p, size_t n) { return under->realloc(under, p, n); }
static void *z_memalign(malloc_zone_t *z, size_t a, size_t n) { calls++; return under->memalign(under, a, n); }
static void z_free_sized(malloc_zone_t *z, void *p, size_t n) { calls++; under->free(under, p); }
static _Thread_local long tv = 7;
static _Thread_local double td = 0.5;
__attribute__((noinline)) static long ints(long a, long b, long c, long d, long e, long f, long g, long h) {
  long t = tv++;
  return t + a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f + 7 * g + 8 * h;
}
__attribute__((noinline)) static double reals(double a, double b, double c, double d, double e, double f, double g, double h) {
  double t = td++;
  return t + a + 2 * b + 3 * c + 4 * d + 5 * e + 6 * f + 7 * g + 8 * h;
}
static volatile long one = 1; // else the compiler folds the arguments
static void *body(void *p) {
  long k = one; double q = one;
  if ((long)p & 1) return (void *)ints(k, 2 * k, 3 * k, 4 * k, 5 * k, 6 * k, 7 * k, 8 * k);
  return (void *)(long)(2 * reals(q, 2 * q, 3 * q, 4 * q, 5 * q, 6 * q, 7 * q, 8 * q));
}
int main(void) {
  under = malloc_create_zone(0, 0);
  mine = (malloc_zone_t){.size = z_size, .malloc = z_malloc, .calloc = z_calloc, .valloc = z_valloc, .free = z_free, .realloc = z_realloc,
    .zone_name = "mine", .introspect = under->introspect, .version = 6, .memalign = z_memalign, .free_definite_size = z_free_sized};
  malloc_zone_t *def = 0; vm_address_t *zones; unsigned n;
  malloc_get_all_zones(0, 0, &zones, &n); def = (malloc_zone_t *)zones[0];
  malloc_zone_register(&mine); malloc_zone_unregister(def); malloc_zone_register(def); // the first one is the default
  malloc_get_all_zones(0, 0, &zones, &n); printf("first zone mine %d\n", zones[0] == (vm_address_t)&mine);
  int before = calls; void *volatile p = malloc(10); printf("used %d\n", calls > before); free(p);
  for (int round = 0; round < 20; round++) {
    pthread_t t[8]; long sum = 0;
    for (long i = 0; i < 8; i++) pthread_create(&t[i], 0, body, (void *)i);
    for (int i = 0; i < 8; i++) { void *r; pthread_join(t[i], &r); sum += (long)r; }
    if (round % 10 == 0) printf("round %d sum %ld\n", round, sum);
  }
  printf("done\n");
}
