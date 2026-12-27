/* rt/aot_rt.c itself, compiled for Linux: as abi.c, for the bridges in this file. */
#include <pthread.h>
#include <signal.h>
/* a signal mask is one word on macOS, and 128 bytes here */
static int one_word_mask(int how, const void *set, void *old) { if (old) *(unsigned *)old = 0x5e7; return 0; }
#define pthread_sigmask one_word_mask
#include "aot_rt.c"
#undef sigset_t
#include <stdarg.h>
#include "zone.h"

int pthread_main_np(void) { return 1; }
pthread_introspection_hook_t pthread_introspection_hook_install(pthread_introspection_hook_t h) { return 0; }
int sysctlbyname(const char *n, void *o, size_t *ol, void *nw, size_t nl) { return -1; }
void aot_eh_init(void) {}
static u64 *here;
void *pthread_get_stackaddr_np(pthread_t t) { return here + 512; }
size_t pthread_get_stacksize_np(pthread_t t) { return 65536; }
/* what m27aot writes for each program */
char __aot_img[1];
const char aot_name[] = "own_malloc";
const aot_fent aot_ftab[1];
const u64 aot_nftab, aot_code_lo, aot_code_hi, aot_v8_lo, aot_v8_hi, aot_tlv_sect[2];
/* the runtime's names as macOS spells them */
void m_xcall(xframe *f) __asm__("_aot_xcall"); void aot_xcall(xframe *f) { m_xcall(f); }
void m_enter(eframe *f) __asm__("_aot_enter_c"); void m_enter(eframe *f) { abort(); }
void m_typed(eframe *f) __asm__("_aot_enter_typed_c"); void m_typed(eframe *f) { abort(); }
void m_setjmp(void) __asm__("_aot_setjmp_c"); void m_setjmp(void) { abort(); }
void m_resume(void) __asm__("__Unwind_Resume"); void m_resume(void) { abort(); }

static u64 total(u64 k, u64 first, ...) {
    va_list a;
    va_start(a, first);
    u64 n = 0;
    for (u64 w = first; w; w = va_arg(a, u64)) n += w;
    va_end(a);
    return k * 1000 + n;
}

int main(void) {
    here = (u64 *)__builtin_frame_address(0);
    cpu_t *c = aot_cpu();
    c->sp -= 4096;
    for (int i = 0; i < 40; i++) ((u64 *)c->sp)[i] = 1;
    ((u64 *)c->sp)[40] = 0;
    c->x[0] = 3, c->x[1] = 2;
    ZONED(aot_call_vaint(c, (u64)total, 2));
    check("a list longer than 16 words: fixed arguments and result", KEPT && c->x[0] == 3042);

    /* the frame of the lifted function that called setjmp: [regs[6], regs[1]) */
    static u64 jb[2][24];
    u64 frame[8] = {0}, regs[8] = {0};
    regs[6] = (u64)frame, regs[1] = (u64)&frame[8];
    c->x[0] = (u64)jb[0], c->x[1] = 0;
    ZONED(aot_setjmp_c(c, SJ_SIG, regs));
    check("sigsetjmp(env, 0) keeps no signal mask", zone_calls && !(jb[0][1] & 1) && !c->x[0]);
    c->x[0] = (u64)jb[0], c->x[1] = 0x100000000; /* an int: the upper half says nothing */
    aot_setjmp_c(c, SJ_SIG, regs);
    check("the same without an allocation", !(jb[0][1] & 1) && !c->x[0]);
    c->x[0] = (u64)jb[1], c->x[1] = 1;
    ZONED(aot_setjmp_c(c, SJ_SIG, regs));
    check("sigsetjmp(env, 1) keeps it", zone_calls && jb[1][1] & 1 && !c->x[0]);
    return failed;
}
