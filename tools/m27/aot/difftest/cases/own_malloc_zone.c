// difftest: flags=-O1
// A program that puts its own zone in front of the default one, as Chromium and Firefox do: malloc on a new thread's
// first entry must not ask that zone for the thread's registers, which enters the program again without end.
#include <malloc/malloc.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
static malloc_zone_t *under, mine;
static atomic_int calls;
static size_t z_size(malloc_zone_t *z, const void *p) { return under->size(under, p); }
static void *z_malloc(malloc_zone_t *z, size_t n) { calls++; return under->malloc(under, n); }
static void *z_calloc(malloc_zone_t *z, size_t k, size_t n) { calls++; return under->calloc(under, k, n); }
static void *z_valloc(malloc_zone_t *z, size_t n) { return under->valloc(under, n); }
static void z_free(malloc_zone_t *z, void *p) { calls++; under->free(under, p); }
static void *z_realloc(malloc_zone_t *z, void *p, size_t n) { return under->realloc(under, p, n); }
static void *z_memalign(malloc_zone_t *z, size_t a, size_t n) { calls++; return under->memalign(under, a, n); }
static void z_free_sized(malloc_zone_t *z, void *p, size_t n) { calls++; under->free(under, p); }
static void *body(void *p) {
  char *q[64]; long sum = 0;
  for (int i = 0; i < 64; i++) { q[i] = malloc(100 + i); memset(q[i], i, 100); }
  for (int i = 0; i < 64; i++) { sum += q[i][99]; free(q[i]); }
  void *a = 0; posix_memalign(&a, 256, 1000); sum += (long)a % 256; free(a);
  return (void *)(sum + (long)p);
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
