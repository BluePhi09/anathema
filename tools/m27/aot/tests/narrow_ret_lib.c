// Helper dylib for narrow_ret_test.c: a private bool function the way each architecture builds it. The arm64e slice
// returns the value zero-extended in w0; the x86_64 slice writes only al and leaves junk in the rest of eax, which is
// what the real x86_64 IconServices does for _ISProcessIsRoot (sete al). Build:
// clang -arch arm64e -arch x86_64 -dynamiclib -O2 tests/narrow_ret_lib.c -install_name @rpath/libnr.dylib -o libnr.dylib
unsigned char nr_val;

void nr_set(int v) { nr_val = (unsigned char)v; }

#if defined(__x86_64__)
__asm__(".text\n.globl __ISProcessIsRoot\n__ISProcessIsRoot:\n"
        "\tmovl $0x12345600, %eax\n\tmovb _nr_val(%rip), %al\n\tretq\n"
        // nehelper's question about its client
        ".globl _xpc_connection_is_extension\n_xpc_connection_is_extension:\n"
        "\tmovl $0x12345600, %eax\n\tmovb _nr_val(%rip), %al\n\tretq\n");
#define NR(f) \
  __asm__(".text\n.globl _" #f "\n_" #f ":\n\tmovl $0x4d418800, %eax\n\tmovb _nr_val(%rip), %al\n\tretq\n");
#else
unsigned char _ISProcessIsRoot(void) { return nr_val; }
unsigned char xpc_connection_is_extension(void) { return nr_val; }
#define NR(f) \
  unsigned char f(void) { return nr_val; }
#endif
// three more of the table; in 27.3 all three left junk above a no
NR(MobileGestalt_get_touchIDCapability)
NR(CGDisplayUsesInvertedPolarity)
NR(SACScreenLockEnabled)

// a real int whose low byte is 0: in no table, it must arrive whole
int nr_int(void) { return nr_val ? 0x100 : 0x4d418800; }
