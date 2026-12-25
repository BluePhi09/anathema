// difftest: flags=-O2
// x19..x28 at a C++ landing pad are what they were at the call that threw. In assembly, so that the registers and the order
// of the code are certain.
// pad_call: x21 holds the caller's function when the call throws, and is loaded with puts further down; the pad's `blr x21`
// was taken for a call of puts, because the pad comes next in the code (no warning, wrong function).
// pad_table: a jump table's base is parked in x19 across a try, and the catch puts it back (random program 91225965: "1 jump
// tables are not followed").
#include <stdio.h>
extern "C" void pad_call(int, int, int (*)(const char *));
extern "C" void pad_table(void);
extern "C" int own(const char *s) { return printf("own function: %s\n", s); }
static volatile int k;
extern "C" __attribute__((noinline, used)) int thrower() { if (k) throw 1; return 5; }
#define ENTER(f, lsda) ".globl _" #f "\n.p2align 2\n_" #f ":\n.cfi_startproc\n.cfi_personality 155, ___gxx_personality_v0\n.cfi_lsda 16, " lsda "\n" \
  "stp x29, x30, [sp, #-64]!\nstp x19, x20, [sp, #16]\nstp x21, x22, [sp, #32]\nstr x23, [sp, #48]\nmov x29, sp\n" \
  ".cfi_def_cfa w29, 64\n.cfi_offset w30, -56\n.cfi_offset w29, -64\n.cfi_offset w20, -40\n.cfi_offset w19, -48\n.cfi_offset w22, -24\n.cfi_offset w21, -32\n.cfi_offset w23, -16\n"
#define LEAVE "ldr x23, [sp, #48]\nldp x21, x22, [sp, #32]\nldp x19, x20, [sp, #16]\nldp x29, x30, [sp], #64\nret\n"
// one call-site range [t0, t1) with catch (...) at pad, the rest without a pad
#define LSDA(l, f, t0, t1, pad, end) ".section __TEXT,__gcc_except_tab\n.p2align 2\n" l ": .byte 255, 155\n.uleb128 " l "tt-" l "r\n" l "r: .byte 1\n.uleb128 " l "ce-" l "cs\n" \
  l "cs: .uleb128 " t0 "-_" #f "\n.uleb128 " t1 "-" t0 "\n.uleb128 " pad "-_" #f "\n.byte 1\n.uleb128 " t1 "-_" #f "\n.uleb128 " end "-" t1 "\n.byte 0, 0\n" \
  l "ce: .byte 1, 0\n.p2align 2\n.long 0\n" l "tt:\n.text\n"
__asm__(".text\n"
  ENTER(pad_call, "Lea")
  "mov x21, x2\nLa0: bl _thrower\nLa1: adrp x21, _puts@GOTPAGE\nldr x21, [x21, _puts@GOTPAGEOFF]\nadrp x0, Lsa@PAGE\nadd x0, x0, Lsa@PAGEOFF\nblr x21\nb La3\n"
  "La2: bl ___cxa_begin_catch\nbl ___cxa_end_catch\nadrp x0, Lsb@PAGE\nadd x0, x0, Lsb@PAGEOFF\nblr x21\n"
  "La3: " LEAVE "La4:\n.cfi_endproc\n"
  LSDA("Lea", pad_call, "La0", "La1", "La2", "La4")
  ENTER(pad_table, "Leb")
  "mov x23, #0\nadrp x20, Ltab@PAGE\nadd x20, x20, Ltab@PAGEOFF\n"
  "Lb5: and x8, x23, #1\nadr x9, Lb6\nldrb w10, [x20, x8]\nadd x9, x9, x10, lsl #2\nbr x9\n"
  "Lb6: mov x19, x20\nLb0: bl _thrower\nmov x20, x0\nbl _thrower\nLb1: mov x20, x19\nadd x23, x23, #1\nb Lb5\n"
  "Lb2: bl ___cxa_begin_catch\nbl ___cxa_end_catch\nadrp x0, Lsb@PAGE\nadd x0, x0, Lsb@PAGEOFF\nbl _puts\nmov x20, x19\nadd x23, x23, #1\nb Lb5\n"
  "Lb7: adrp x0, Lsc@PAGE\nadd x0, x0, Lsc@PAGEOFF\nbl _puts\n" LEAVE "Lb4:\n.cfi_endproc\n"
  LSDA("Leb", pad_table, "Lb0", "Lb1", "Lb2", "Lb4")
  ".section __TEXT,__const\nLtab: .byte 0, (Lb7-Lb6)/4\n"
  ".section __TEXT,__cstring,cstring_literals\nLsa: .asciz \"after\"\nLsb: .asciz \"caught\"\nLsc: .asciz \"second case\"\n.text\n");
int main() {
  setvbuf(stdout, 0, _IONBF, 0);
  for (k = 0; k < 2; k = k + 1) { printf("k %d\n", k); pad_call(0, 0, own); pad_table(); }
}
