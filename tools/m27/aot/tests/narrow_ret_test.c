// A bool returned by a native x86_64 callee in al only. Apple arm64 callers treat a bool return as a full 32-bit w0
// (`bl _ISProcessIsRoot; cbz w0` in iconservicesagent's listener:shouldAcceptNewConnection:, which therefore rejected
// every client and left the Dock icons empty), so the bridge must zero-extend what the import returns. libnr's x86_64
// slice leaves 0x123456xx in eax; each wrapper below tests the whole of w0 on purpose. Every line must match the
// native run (0 0 / 1 1). Build and run, in a directory with libnr.dylib built from narrow_ret_lib.c:
// clang -arch arm64e -O2 tests/narrow_ret_test.c -L. -lnr -Wl,-rpath,@executable_path -o nrt
// m27aot nrt -o nrt.x86 --work nrt.work; arch -x86_64 ./nrt.x86; ./nrt
#include <stdio.h>

extern void nr_set(int v);
extern int t_cbz(void);
extern int t_cmp1(void);
extern int t_ext(void);

// t_cbz: 0 when `cbz w0` falls through (callee returned 0), else 1; t_cmp1: 1 only when w0 == 1
__asm__(".text\n.p2align 2\n.globl _t_cbz\n_t_cbz:\n"
        "\tstp x29, x30, [sp, #-16]!\n\tmov x29, sp\n\tbl __ISProcessIsRoot\n"
        "\tcbz w0, 1f\n\tmov w0, #1\n\tb 2f\n1:\tmov w0, #0\n2:\tldp x29, x30, [sp], #16\n\tret\n"
        ".globl _t_cmp1\n_t_cmp1:\n"
        "\tstp x29, x30, [sp, #-16]!\n\tmov x29, sp\n\tbl __ISProcessIsRoot\n"
        "\tcmp w0, #1\n\tcset w0, eq\n\tldp x29, x30, [sp], #16\n\tret\n");

// the same for xpc_connection_is_extension (nehelper took every client for an app extension)
__asm__(".text\n.p2align 2\n.globl _t_ext\n_t_ext:\n"
        "\tstp x29, x30, [sp, #-16]!\n\tmov x29, sp\n\tbl _xpc_connection_is_extension\n"
        "\tcbz w0, 1f\n\tmov w0, #1\n1:\tldp x29, x30, [sp], #16\n\tret\n");

// the same question to other functions of the table: 1 when `cbz w0` sees a yes
#define ASK(f) \
  extern int t_##f(void); \
  __asm__(".text\n.p2align 2\n.globl _t_" #f "\n_t_" #f ":\n\tstp x29, x30, [sp, #-16]!\n\tmov x29, sp\n\tbl _" #f "\n" \
          "\tcbz w0, 1f\n\tmov w0, #1\n1:\tldp x29, x30, [sp], #16\n\tret\n");
ASK(MobileGestalt_get_touchIDCapability)
ASK(CGDisplayUsesInvertedPolarity)
ASK(SACScreenLockEnabled)
extern int nr_int(void);
static void more(void) {
  printf("touch id %d inverted %d lock %d int %x\n", t_MobileGestalt_get_touchIDCapability(), t_CGDisplayUsesInvertedPolarity(),
         t_SACScreenLockEnabled(), nr_int());
}

int main(void) {
  nr_set(0);
  printf("false cbz %d cmp %d ext %d\n", t_cbz(), t_cmp1(), t_ext());
  more();
  nr_set(1);
  printf("true cbz %d cmp %d ext %d\n", t_cbz(), t_cmp1(), t_ext());
  more();
  return 0;
}
