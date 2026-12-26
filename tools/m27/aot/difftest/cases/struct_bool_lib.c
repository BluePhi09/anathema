#include <stdbool.h>
typedef struct { double w, h; } S;
typedef struct { S a, b, c, d; } Radii;
// only al is written; the rest of eax is left as it was
__attribute__((noinline)) bool CACornerRadiiEqualToRadii(Radii x, Radii y) {
    return x.a.w == y.a.w && x.a.h == y.a.h && x.b.w == y.b.w && x.b.h == y.b.h && x.c.w == y.c.w && x.c.h == y.c.h && x.d.w == y.d.w && x.d.h == y.d.h;
}
