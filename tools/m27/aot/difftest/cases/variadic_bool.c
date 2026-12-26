// difftest: flags="-O2" lib=variadic_bool_lib.c:libvbool.dylib
// A variadic function that returns a bool: x86_64 writes al alone, and wants the variadic part in registers, which arm64
// passes on the stack. The Dock's MGIsDeviceOneOfType had the first repaired by an entry in NARROW_RET, which took the
// second away: the callee read whatever x1 held as its list and died, at every start.
#include <dlfcn.h>
#include <stdio.h>
typedef int fn(const char *first, ...); // int: the caller reads the whole of w0, as Apple's do
fn MGIsDeviceOneOfType;
static __attribute__((noinline)) void ask(fn *f, const char *how) {
    printf("%s: first %d third %d eighth %d none %d one %d\n", how, f("Mac", "Mac", "iPad", "TV", (char *)0), f("TV", "Mac", "iPad", "TV", (char *)0),
           f("h", "a", "b", "c", "d", "e", "f", "g", "h", (char *)0), f("x", "Mac", "iPad", "TV", (char *)0), f("Mac", "Mac", (char *)0));
}
int main(void) {
    int a = MGIsDeviceOneOfType("TV", "Mac", "iPad", "TV", (char *)0), b = MGIsDeviceOneOfType("x", "Mac", "iPad", "TV", (char *)0);
    int c = MGIsDeviceOneOfType("h", "a", "b", "c", "d", "e", "f", "g", "h", (char *)0);
    printf("direct: %d %d %d\n", a, b, c);
    ask(MGIsDeviceOneOfType, "pointer");
    ask((fn *)dlsym(RTLD_DEFAULT, "MGIsDeviceOneOfType"), "dlsym");
    return 0;
}
