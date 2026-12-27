/* malloc and free of a program that brings its own (Chromium, Firefox). In a file of its own: the compiler has to take them
 * for the library's, which it knows to change nothing but the heap, as it does where the runtime is built. */
#include <stddef.h>
extern void *__libc_malloc(size_t), *__libc_calloc(size_t, size_t), *__libc_realloc(void *, size_t);
extern void __libc_free(void *);
void (*own_zone)(void *);
void *malloc(size_t n) { void *p = __libc_malloc(n); if (own_zone) own_zone(p); return p; }
void *calloc(size_t k, size_t n) { void *p = __libc_calloc(k, n); if (own_zone) own_zone(p); return p; }
void *realloc(void *o, size_t n) { void *p = __libc_realloc(o, n); if (own_zone) own_zone(p); return p; }
void free(void *p) { __libc_free(p); if (own_zone) own_zone(p); }
