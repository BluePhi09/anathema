// difftest: flags="-O1 -framework Security -framework Foundation"
// A program with malloc and free of its own (Firefox; Chromium's zone does the same): the runtime's own allocations and
// frees around a call come back into it and use x0, x1, ... of the call that is being made, or of its result. The places of
// the runtime that allocate there, as far as a program without a window or a MIDI server gets to them; tests/own_malloc
// has them all.
#include <malloc/malloc.h>
#include <setjmp.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <unistd.h>
#include <wchar.h>
static int calls;
/* without printf, which is one of the places */
static void say(const char *what, long n) {
  char b[24], *p = b + sizeof b;
  unsigned long u = n < 0 ? -n : n;
  *--p = '\n';
  do *--p = '0' + u % 10; while (u /= 10);
  if (n < 0) *--p = '-';
  write(1, what, strlen(what)), write(1, " ", 1), write(1, p, b + sizeof b - p);
}
/* a real allocator leaves its registers in any state: this one says so */
#define USED() __asm__ volatile("mov x1, #77\nmov x2, #78\nmov x3, #79\nmov x4, #80\nmov x5, #81\nmov x6, #82\nmov x7, #83" ::: "x1", "x2", "x3", "x4", "x5", "x6", "x7")
void *malloc(size_t n) { calls++; void *p = malloc_zone_malloc(malloc_default_zone(), n); USED(); return p; }
void *calloc(size_t k, size_t n) { calls++; void *p = malloc_zone_calloc(malloc_default_zone(), k, n); USED(); return p; }
void *realloc(void *q, size_t n) { calls++; void *p = malloc_zone_realloc(malloc_default_zone(), q, n); USED(); return p; }
void free(void *p) {
  calls++;
  if (!p) return; /* leaves NULL in x0 */
  malloc_zone_t *z = malloc_zone_from_ptr(p);
  if (z) malloc_zone_free(z, p);
  USED();
  __asm__ volatile("mov x0, #7070" ::: "x0");
}

void *objc_getClass(const char *);
void *sel_registerName(const char *);
void *class_getInstanceMethod(void *, void *);
void *method_getImplementation(void *);
typedef struct SSLContext *SSLContextRef;
SSLContextRef SSLCreateContext(const void *, int, int);
int SSLGetNumberEnabledCiphers(SSLContextRef, size_t *);
int SSLGetEnabledCiphers(SSLContextRef, uint16_t *, size_t *);
int SSLSetEnabledCiphers(SSLContextRef, const uint16_t *, size_t);

static void method(void) {
  void *m = class_getInstanceMethod(objc_getClass("NSObject"), sel_registerName("isEqual:"));
  void *a = method_getImplementation(m), *b = method_getImplementation(m); /* the first one is written down */
  _Bool (*f)(void *, void *, void *) = (_Bool (*)(void *, void *, void *))a;
  void *o = objc_getClass("NSObject");
  say("same code twice", a == b);
  say("equal to itself", a == b && f(o, sel_registerName("isEqual:"), o));
}
static sigjmp_buf env;
static void mask(void) {
  sigset_t s, now;
  sigemptyset(&s), sigaddset(&s, SIGUSR1);
  if (!sigsetjmp(env, 0)) { /* the first one of the thread: the runtime makes its table */
    sigprocmask(SIG_BLOCK, &s, NULL);
    siglongjmp(env, 1);
  }
  sigprocmask(SIG_SETMASK, NULL, &now);
  say("siglongjmp left the mask alone", sigismember(&now, SIGUSR1) != 0);
}
static void ciphers(void) {
  SSLContextRef c = SSLCreateContext(NULL, 1, 0);
  uint16_t l[512] = {0};
  size_t n = 0;
  int a = SSLGetNumberEnabledCiphers(c, &n), some = n > 0;
  int b = SSLGetEnabledCiphers(c, l, &n);
  say("ciphers", a), say("their list", b), say("some", some && n && l[0]);
  size_t two = 2;
  a = SSLSetEnabledCiphers(c, l, two);
  uint16_t k[512] = {0};
  n = 512;
  b = SSLGetEnabledCiphers(c, k, &n);
  say("set two", a), say("list again", b), say("now", n), say("the same", n == 2 && k[0] == l[0] && k[1] == l[1]);
}
static void lists(void) {
  int v[24] = {0}, sum = 0;
  int n = sscanf("1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24",
                 "%d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d", v, v + 1, v + 2, v + 3, v + 4, v + 5, v + 6, v + 7,
                 v + 8, v + 9, v + 10, v + 11, v + 12, v + 13, v + 14, v + 15, v + 16, v + 17, v + 18, v + 19, v + 20, v + 21, v + 22, v + 23);
  for (int i = 0; i < 24; i++) sum += v[i];
  say("24 numbers read", n), say("sum", sum);
  static wchar_t f[6000], out[6100];
  for (int i = 0; i < 5000; i++) f[i] = L'x';
  wcscpy(f + 5000, L" %d %s");
  n = swprintf(out, 6100, f, 42, "end");
  say("a wide format of 5000", n), say("its end", n == 5007 && !wcscmp(out + 5000, L" 42 end"));
}
static void plain(void) {
  char b[64] = "nothing";
  int n = snprintf(b, sizeof b, "%d and %s", 42, "text");
  say("snprintf", n), say("wrote it", !strcmp(b, "42 and text"));
}
int main(int argc, char **argv) {
  void *volatile p = malloc(10);
  free(p);
  say("own malloc used", calls >= 2);
  static void (*const cases[])(void) = { plain, method, mask, lists, ciphers };
  for (int i = 0; i < 5; i++) if (argc < 2 || argv[1][0] == '0' + i) cases[i]();
}
