/* Objective-C methods a program adds while it runs (class_addMethod and its relatives). Linked in only with a program that
 * imports one of those.
 *
 * The methods in a program's class lists have their types there, and those whose arguments or result lie elsewhere on x86_64
 * get a typed entry when the program is translated (objc.rs needs_typed). A function handed to class_addMethod has a plain
 * entry: rdi is x0, rsi is x1. That is wrong for every method that returns an NSRect: native code passes the place for it in
 * rdi, and the method took that for self (Zed: firstRectForCharacterRange:actualRange: of the view class it makes at start,
 * dead in objc_msgSend seconds later). Two floats in a struct came back as one.
 *
 * The types come with the call, so the typed entry is made then: native code gets a stub out of a pool in this image instead
 * of the program's address. The stubs are code of the file and only what they point at is written, so no memory has to become
 * executable. The program never sees one: what it asks for later is the address it gave (aot_addm_orig). Where nothing
 * tells the types, the method gets a stub that ends the program with its name when native code calls it: one that guesses
 * would write a result over whatever the first argument points at. */
#include "aot.h"
#include <dlfcn.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void aot_err(const char *fmt, ...) __attribute__((format(printf, 1, 2)));
extern const char aot_name[] __attribute__((visibility("hidden")));

#define NSTUB 1024
__attribute__((used, visibility("hidden"))) tentry aot_addm_te[NSTUB] __asm__("_aot_addm_te");
_Static_assert(sizeof(tentry) == 32, "the stubs below count on it");

/* The shape of the typed entries main.rs makes: aot_is_entry and aot_typed_stub_call know it, in other images too. */
#define STUB 12
extern const u8 stubs[] __asm__("_aot_addm_stubs");
__asm__(".text\n"
        "\t.p2align 4\n"
        "_aot_addm_stubs:\n"
        ".set aot_addm_i, 0\n"
        ".rept 1024\n"
        "\tleaq _aot_addm_te+32*aot_addm_i(%rip), %r11\n"
        "\tjmp _aot_enter_typed\n"
        ".set aot_addm_i, aot_addm_i+1\n"
        ".endr\n");

static struct {
    u64 imp;                     /* what the program gave */
    void (*fn)(cpu_t *, u32);    /* what a call from translated code runs */
    u32 entry;
    const char *types;           /* NULL: refused, and `what` says which method */
    char *what;
} made[NSTUB];
static u32 nmade;
static pthread_mutex_t mu = PTHREAD_MUTEX_INITIALIZER;

static int index_of(u64 a) {
    u64 d = a - (u64)stubs;
    return d < NSTUB * STUB && d % STUB == 0 ? (int)(d / STUB) : -1;
}

/* An entry that already goes by a signature: `lea r11, [rip + TE]; jmp`, maybe behind the jump at the arm address. */
static int typed_entry(u64 a) {
    const u8 *p = (const u8 *)a;
    if (p[0] == 0xeb) p += 2 + (i8)p[1];
    if (p[0] == 0xe9) {
        i32 d;
        memcpy(&d, p + 1, 4);
        p += 5 + d;
    }
    return p[0] == 0x4c && p[1] == 0x8d && p[2] == 0x1d && p[7] == 0xe9;
}

static u64 block_of(u64 imp) {
    static u64 (*get)(u64);
    if (!get) get = (u64 (*)(u64))dlsym(RTLD_DEFAULT, "imp_getBlock");
    return get ? get(imp) : 0;
}

/* The method is a plain entry of another translated image. */
static void other_image(cpu_t *c, u32 i) { aot_icall(c, made[i].imp); }

/* The method is a block behind libobjc's trampoline, which would move the registers of an x86_64 call: this is what the
 * arm64 one does. */
static void block_call(cpu_t *c, u32 i) {
    aot_args k;
    aot_args_keep(&k, c);
    u64 b = block_of(made[i].imp);
    aot_args_back(&k, c);
    if (!b) {
        aot_err("m27aot[%s]: a method's block is gone (imp_removeBlock)\n", aot_name);
        abort();
    }
    c->x[1] = c->x[0];
    c->x[0] = b;
    aot_icall(c, *(u64 *)(b + 16) /* Block_layout.invoke */);
}

/* Whether libobjc's own trampoline does for this block. One with a signature got an entry to match when the program was
 * translated (main.rs), so all but a result in memory: which trampoline that takes is in a flag of the block that means
 * nothing on arm64, and the compiler leaves it out there. */
static int block_fits(u64 b) {
    const char *(*sig)(u64) = (const char *(*)(u64))dlsym(RTLD_DEFAULT, "_Block_signature");
    const char *s = sig && *(u32 *)(b + 8) & 1u << 30 ? sig(b) : NULL;
    return s && aot_sig_memory(s) == 0;
}

static void refuse(cpu_t *c, u32 i) {
    aot_err("m27aot[%s]: native code calls %s\n", aot_name, made[i].what);
    abort();
}

static char *describe(u64 cls, u64 sel, const char *types) {
    const char *(*cn)(u64) = (const char *(*)(u64))dlsym(RTLD_DEFAULT, "class_getName");
    const char *(*sn)(u64) = (const char *(*)(u64))dlsym(RTLD_DEFAULT, "sel_getName");
    char s[600];
    snprintf(s, sizeof s, "-[%.200s %.200s], added at run time with the types \"%.120s\": they don't tell how its arguments and result are passed",
             cn && cls ? cn(cls) : "?", sn && sel ? sn(sel) : "?", types ? types : "(none)");
    return strdup(s);
}

/* types: NULL for a refusal, then `what` is the method and becomes ours. */
static u64 stub_for(u64 imp, void (*fn)(cpu_t *, u32), u32 entry, const char *types, char *what) {
    pthread_mutex_lock(&mu);
    u32 i = 0;
    for (; i < nmade; i++)
        if (made[i].imp == imp && (types ? made[i].types && !strcmp(made[i].types, types) : made[i].what && !strcmp(made[i].what, what))) break;
    if (i == nmade) {
        if (i == NSTUB) {
            aot_err("m27aot[%s]: more than %d methods with a struct or many arguments added at run time\n", aot_name, NSTUB);
            abort();
        }
        made[i].imp = imp;
        made[i].types = types ? strdup(types) : NULL;
        made[i].what = what;
        /* the two that forward find what to call by the number of the stub */
        made[i].fn = fn;
        made[i].entry = fn == other_image || fn == block_call ? i : entry;
        tentry *t = &aot_addm_te[i];
        t->fn = types ? made[i].fn : refuse;
        t->entry = types ? made[i].entry : i;
        t->enc = types ? made[i].types : "v16@0:8";
        nmade = i + 1;
        if (!types) aot_err("m27aot[%s]: warning: %s\n", aot_name, what);
    } else {
        free(what);
    }
    pthread_mutex_unlock(&mu);
    return (u64)stubs + i * STUB;
}

/* The types of the method that is replaced or overridden, for a program that gave none that can be used. Not
 * class_getInstanceMethod(cls): it asks +resolveInstanceMethod:, which may be who is adding the method. */
static const char *known_types(u64 cls, u64 sel) {
    void **(*list)(u64, u32 *) = (void **(*)(u64, u32 *))dlsym(RTLD_DEFAULT, "class_copyMethodList");
    u64 (*name)(void *) = (u64 (*)(void *))dlsym(RTLD_DEFAULT, "method_getName");
    const char *(*enc)(void *) = (const char *(*)(void *))dlsym(RTLD_DEFAULT, "method_getTypeEncoding");
    u64 (*super)(u64) = (u64 (*)(u64))dlsym(RTLD_DEFAULT, "class_getSuperclass");
    void *(*method)(u64, u64) = (void *(*)(u64, u64))dlsym(RTLD_DEFAULT, "class_getInstanceMethod");
    if (!cls || !list || !name || !enc || !super || !method) return NULL;
    u32 n = 0;
    const char *t = NULL;
    void **l = list(cls, &n);
    for (u32 i = 0; i < n && !t; i++)
        if (name(l[i]) == sel) t = enc(l[i]);
    free(l);
    u64 s = t ? 0 : super(cls);
    void *m = s ? method(s, sel) : NULL;
    return m ? enc(m) : t;
}

/* What native code gets for the method `imp` of these types: imp itself wherever that does. */
static u64 method_imp(u64 cls, u64 sel, u64 imp, const char *types) {
    int k = index_of(imp);
    if (k >= 0) imp = made[k].imp;
    if (!imp) return imp;
    void (*fn)(cpu_t *, u32);
    u32 entry = 0;
    u64 block = 0;
    if (aot_is_entry(imp)) {
        if (typed_entry(imp)) return imp;
        if (!aot_find_fn(imp, &fn, &entry)) fn = other_image;
    } else {
        block = block_of(imp);
        if (!block || !aot_is_entry(*(u64 *)(block + 16))) return imp;
        fn = block_call;
    }
    const char *(*sn)(u64) = (const char *(*)(u64))dlsym(RTLD_DEFAULT, "sel_getName");
    int colons = 0;
    for (const char *s = sn && sel ? sn(sel) : ""; *s; s++) colons += *s == ':';
    int need = aot_sig_entry(types, colons);
    if (need < 0) {
        const char *t = known_types(cls, sel);
        int n = aot_sig_entry(t, colons);
        if (n < 0 && block && block_fits(block)) return imp;
        if (n < 0) return stub_for(imp, fn, entry, NULL, describe(cls, sel, types));
        types = t, need = n;
    }
    return need ? stub_for(imp, fn, entry, types, NULL) : imp;
}

/* aot_abi.c aot_get_imp: x2 is a method's code and x3 its types, or arrays of n of them; method_setImplementation has the
 * code in x1. An array is copied: `copy` is for the caller to free. */
static void *hand_over(cpu_t *c, u32 how) {
    aot_args k;
    aot_args_keep(&k, c); /* what this asks the runtime can come back into the program's code */
    void *copy = NULL;
    if (how == IMP_SET) {
        const char *(*enc)(u64) = (const char *(*)(u64))dlsym(RTLD_DEFAULT, "method_getTypeEncoding");
        u64 (*name)(u64) = (u64 (*)(u64))dlsym(RTLD_DEFAULT, "method_getName");
        if (k.x[0] && enc && name) k.x[1] = method_imp(0, name(k.x[0]), k.x[1], enc(k.x[0]));
    } else if (how == IMP_ADD || how == IMP_REPLACE) {
        if (k.x[0]) k.x[2] = method_imp(k.x[0], k.x[1], k.x[2], (const char *)k.x[3]);
    } else if (k.x[0] && (u32)k.x[4]) {
        const u64 *sel = (const u64 *)k.x[1], *imp = (const u64 *)k.x[2], *types = (const u64 *)k.x[3];
        u32 n = (u32)k.x[4];
        u64 *p = copy = malloc(n * 8ul);
        if (!p) abort();
        for (u32 i = 0; i < n; i++) p[i] = method_imp(k.x[0], sel[i], imp[i], (const char *)types[i]);
        k.x[2] = (u64)p;
    }
    aot_args_back(&k, c);
    return copy;
}
__attribute__((visibility("hidden"))) void *(*aot_addm_give)(cpu_t *c, u32 how) = hand_over;

/* The program's own address for a stub, and anything else as it is. */
static u64 orig(u64 imp) {
    int k = index_of(imp);
    return k < 0 ? imp : made[k].imp;
}
__attribute__((visibility("hidden"))) u64 (*aot_addm_orig)(u64 imp) = orig;

/* aot_rt.c aot_stub_fn */
static int stub_fn(u64 a, void (**fn)(cpu_t *, u32), u32 *entry) {
    int k = index_of(a);
    if (k < 0) return 0;
    *fn = made[k].fn;
    *entry = made[k].entry;
    return 1;
}
__attribute__((visibility("hidden"))) int (*aot_addm_fn)(u64 a, void (**fn)(cpu_t *, u32), u32 *entry) = stub_fn;
