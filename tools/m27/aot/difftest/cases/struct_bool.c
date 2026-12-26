// difftest: flags="-O2" lib=struct_bool_lib.c:libsbool.dylib
// Two 64-byte structs by value and a bool result: addresses in x0 and x1 on arm64, the bytes themselves on the stack on
// x86_64. An entry in NARROW_RET repairs the result only, and the callee compares whatever lies on the stack (Journal).
#include <dlfcn.h>
#include <stdio.h>
typedef struct { double v[8]; } Radii;
typedef int fn(Radii, Radii); // int: the caller reads the whole of w0
fn CACornerRadiiEqualToRadii;
static __attribute__((noinline)) void ask(fn *f, const char *how, volatile double *p) {
    Radii a, b;
    for (int i = 0; i < 8; i++) a.v[i] = b.v[i] = p[i];
    printf("%s: same %d", how, f(a, b));
    for (int i = 0; i < 8; i++) {
        b.v[i] += 1;
        printf(" %d", f(a, b));
        b.v[i] = a.v[i];
    }
    printf(" again %d\n", f(b, a));
}
int main(void) {
    volatile double p[8] = {1, 2, 3, 4, 5, 6, 7, 8};
    ask(CACornerRadiiEqualToRadii, "direct", p);
    ask((fn *)dlsym(RTLD_DEFAULT, "CACornerRadiiEqualToRadii"), "dlsym", p);
    return 0;
}
