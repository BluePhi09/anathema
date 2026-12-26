// Is `first` one of the names after it, up to a null? On x86_64 the answer is in al and the rest of eax is junk.
#include <stdarg.h>
#include <string.h>
unsigned MGIsDeviceOneOfType(const char *first, ...) {
    va_list v; unsigned r = 0;
    va_start(v, first);
    for (const char *s; (s = va_arg(v, const char *));) r |= !strcmp(s, first);
    va_end(v);
#ifdef __x86_64__
    r |= 0x4d418800;
#endif
    return r;
}
