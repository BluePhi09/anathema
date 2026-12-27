// difftest: flags="-O1 -framework CoreFoundation"
// A program that has its own malloc and calloc under the C library's names (Firefox's libmozglue): the runtime linked into
// it calls those too. At the program's first function, while the runtime sets itself up, that came back for registers that
// were not there yet (pthread_once, "Trying to recursively lock an os_once_t"). The call with a
// signature after it is the other place where the runtime allocates (VS Code; tests/aggregates has the case that fails).
#include <malloc/malloc.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
typedef const struct __CFString *CFStringRef;
typedef struct { long location, length; } Range;
extern const void *const kCFAllocatorDefault;
CFStringRef CFStringCreateWithCString(const void *alloc, const char *s, unsigned encoding);
long CFStringGetLength(CFStringRef s);
long CFStringGetBytes(CFStringRef s, Range r, unsigned encoding, unsigned char loss, unsigned char external, unsigned char *buf, long max, long *used);
static int calls;
void *malloc(size_t n) { calls++; return malloc_zone_malloc(malloc_default_zone(), n); }
void *calloc(size_t k, size_t n) { calls++; return malloc_zone_calloc(malloc_default_zone(), k, n); }
__attribute__((constructor)) static void first(void) { puts("a constructor ran"); }
int main(void) {
  void *volatile p = calloc(1, 10); // volatile: else the pair is folded away
  printf("own calloc used: %d\n", calls > 0);
  free(p);
  CFStringRef s = CFStringCreateWithCString(kCFAllocatorDefault, "a string of some length", 0x08000100);
  long used = -1, n = CFStringGetLength(s);
  unsigned char buf[64] = {0};
  long got = CFStringGetBytes(s, (Range){2, n - 2}, 0x08000100, 0, 0, buf, sizeof buf - 1, &used);
  printf("%ld characters, %ld bytes: %s\n", got, used, buf);
}
