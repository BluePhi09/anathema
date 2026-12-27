/* calloc of a program with a malloc zone of its own in front (Chromium, Firefox). In a file of its own: the compiler has to
 * take it for the library's, which it knows to change nothing but the heap, as it does where the runtime is built. */
#include <stddef.h>
extern void *__libc_calloc(size_t, size_t);
void (*own_zone)(void *);
void *calloc(size_t k, size_t n) {
    void *p = __libc_calloc(k, n);
    if (own_zone) own_zone(p);
    return p;
}
