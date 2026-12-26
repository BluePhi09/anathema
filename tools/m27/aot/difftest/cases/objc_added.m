// difftest: flags="-O2 -fobjc-arc -fobjc-exceptions -framework Foundation -framework CoreGraphics" xlib=objc_added_lib.m:libadded.dylib
// Methods a program adds while it runs (class_addMethod, class_replaceMethod, method_setImplementation, the bulk calls and
// blocks), as Rust's objc2 and winit, SDL and scripting bridges do. The class has no method list m27aot could read when it
// translates, only the types given with the function say how x86 code calls it. Zed: -[NSWindow
// _opaqueRectForWindowMoveWhenInTitlebar] came back in memory and the method took the result's address for its object.
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <objc/message.h>
#import <objc/runtime.h>
typedef struct { double x, y; } P2; typedef struct { long a, b; } Q2; typedef struct { double a, b, c; } T3; typedef struct { long v[6]; } L6; typedef struct { float a, b; } F2;
typedef struct { float x, y, z, w; } F4;
void lib_add(Class c); CGRect lib_send(id o, SEL s); CGRect lib_send2(id o, SEL s, CGRect r, double d, long n);
SEL *class_addMethodsBulk(Class c, const SEL *names, const IMP *imps, const char **types, uint32_t n, uint32_t *failed); void class_replaceMethodsBulk(Class c, const SEL *names, const IMP *imps, const char **types, uint32_t n); // objc-internal.h
#define RECT "{CGRect={CGPoint=dd}{CGSize=dd}}"
static long n(id s) { return (long)[s length]; } // dies when s is not the object
static CGRect rect(id s, SEL c) { return CGRectMake(1, 2, 3, n(s)); }
static Q2 q2(id s, SEL c) { return (Q2){7, n(s)}; }
static P2 p2(id s, SEL c) { return (P2){1.5, n(s)}; }
static T3 t3(id s, SEL c) { return (T3){1.5, 2.5, n(s)}; }
static L6 l6(id s, SEL c) { return (L6){{1, 2, 3, 4, 5, n(s)}}; }
static F2 f2(id s, SEL c) { return (F2){1.5f, n(s)}; }
static F4 f4(id s, SEL c) { return (F4){1.5f, 2.5f, 3.5f, n(s)}; }
static float fl(id s, SEL c) { return n(s) + .25f; }
static double db(id s, SEL c) { return n(s) + .125; }
static int in(id s, SEL c) { return (int)-n(s); }
static signed char ch(id s, SEL c) { return (signed char)-n(s); }
static CGRect inset(id s, SEL c, CGRect r, double d, long k) { return CGRectMake(r.origin.x + d, r.origin.y - d, r.size.width + k, r.size.height + n(s)); }
static L6 mixed(id s, SEL c, L6 l, P2 p, int a, F4 f, Q2 q, char b, short d, int e, id last) { return (L6){{l.v[0] + l.v[5], p.x * 10 + p.y, a + q.a * 10 + q.b, f.x + f.w, b * 100 + d * 10 + e, n(last) + n(s)}}; }
static long many(id s, SEL c, long a, long b, long d, long e, long f, char g, short h, int i) { return a + b * 10 + d * 100 + e * 1000 + f * 10000 + g * 100000L + h * 1000000L + i * 10000000L + n(s); }
static CGRect first(id s, SEL c) { return CGRectMake(9, 9, 9, n(s)); }
@interface T : NSObject @end @implementation T - (NSUInteger)length { return 42; } @end
@interface U : T @end @implementation U - (CGRect)old { return CGRectMake(0, 0, 0, 0); } - (CGRect)old2 { return CGRectMake(5, 0, 0, 0); } @end
static void call(id o, const char *name) { // as system code does: NSInvocation places everything by the types
  SEL s = sel_registerName(name); NSMethodSignature *g = [o methodSignatureForSelector:s]; NSInvocation *i = [NSInvocation invocationWithMethodSignature:g]; i.target = o; i.selector = s;
  CGRect r = {{1, 2}, {3, 4}}; double d = .5; long k = 6; L6 l = {{1, 2, 3, 4, 5, 6}}; P2 p = {1.5, 2.5}; int a = 5, e = -4; F4 f = {1, 2, 3, 4}; Q2 q = {8, 9}; char b = 2; short h = 3;
  if (strstr(name, "nset")) { [i setArgument:&r atIndex:2]; [i setArgument:&d atIndex:3]; [i setArgument:&k atIndex:4]; }
  if (!strncmp(name, "mixed", 5)) { void *v[] = {&l, &p, &a, &f, &q, &b, &h, &e, &o}; for (int j = 0; j < 9; j++) [i setArgument:v[j] atIndex:j + 2]; }
  if (!strncmp(name, "many", 4)) { long w[] = {1, 2, 3, 4, 5}; for (int j = 0; j < 5; j++) [i setArgument:&w[j] atIndex:j + 2]; [i setArgument:&b atIndex:7]; [i setArgument:&h atIndex:8]; [i setArgument:&e atIndex:9]; }
  unsigned char buf[64] = {0}; [i invoke]; [i getReturnValue:buf]; printf("%-22s", name);
  const char *t = g.methodReturnType; NSUInteger z = g.methodReturnLength;
  if (*t == 'i') printf(" %d\n", *(int *)buf); else if (*t == 'c') printf(" %d\n", *(signed char *)buf); else if (*t == 'q') printf(" %ld\n", *(long *)buf); else if (*t == 'f') printf(" %g\n", *(float *)buf);
  else if (*t == 'd') printf(" %g\n", *(double *)buf); else if (strchr(t, 'q')) { for (NSUInteger j = 0; j < z / 8; j++) printf(" %ld", ((long *)buf)[j]); puts(""); }
  else if (strchr(t, 'f')) { for (NSUInteger j = 0; j < z / 4; j++) printf(" %g", ((float *)buf)[j]); puts(""); } else { for (NSUInteger j = 0; j < z / 8; j++) printf(" %g", ((double *)buf)[j]); puts(""); }
}
static void pr(const char *w, CGRect r) { printf("%-22s %g %g %g %g\n", w, r.origin.x, r.origin.y, r.size.width, r.size.height); }
// a block as Rust's block2 makes one: no signature in its descriptor
extern void *_NSConcreteGlobalBlock[32]; struct lit { void *isa; int flags, reserved; void *invoke; const void *desc; }; static const struct { unsigned long r, size; } desc = {0, sizeof(struct lit)};
static CGRect bare(struct lit *b, id s) { return CGRectMake(4, 3, 2, n(s)); }
static double barearg(struct lit *b, id s, CGRect r, double d, long k) { return r.origin.x + r.origin.y * 10 + r.size.width * 100 + r.size.height * 1000 + d + k * 1e4 + n(s) * 1e5; }
int main(void) { setvbuf(stdout, 0, _IOLBF, 0); @autoreleasepool {
  T *o = [T new]; Class c = T.class;
#define ADD(f, ty) class_addMethod(c, sel_registerName(#f), (IMP)f, ty); call(o, #f);
  ADD(in, "i@:") ADD(ch, "c@:") ADD(fl, "f@:") ADD(db, "d@:") ADD(q2, "{Q2=qq}@:") ADD(p2, "{P2=dd}@:") ADD(f2, "{F2=ff}@:") ADD(f4, "{F4=ffff}@:") ADD(t3, "{T3=ddd}@:") ADD(l6, "{L6=[6q]}@:") ADD(rect, RECT "@:")
#define ADDN(f, name, ty) class_addMethod(c, sel_registerName(name), (IMP)f, ty); call(o, name);
  ADDN(inset, "inset:by:n:", RECT "@:" RECT "dq") ADDN(mixed, "mixed:::::::::", "{L6=[6q]}@:{L6=[6q]}{P2=dd}i{F4=ffff}{Q2=qq}csi@") ADDN(many, "many::::::::", "q@:qqqqqcsi")
  // the same types with the frame offsets a compiler writes
  ADDN(inset, "Inset:by:n:", RECT "64@0:8" RECT "16d48q56")
  pr("translated caller", ((CGRect (*)(id, SEL))objc_msgSend)(o, sel_registerName("rect")));
  NSValue *v = [o valueForKey:@"rect"]; printf("%-22s %s %g\n", "valueForKey", v.objCType, [[o valueForKey:@"fl"] doubleValue]);
  // the other two ways to put a function into a class; the function they give back is the one that was put in
  U *u = [U new]; class_replaceMethod(U.class, @selector(old), (IMP)rect, RECT "@:"); call(u, "old"); IMP was = class_replaceMethod(U.class, @selector(old), (IMP)first, RECT "@:"); call(u, "old"); printf("same %d\n", was == (IMP)rect);
  Method m = class_getInstanceMethod(U.class, @selector(old2)); IMP orig = method_setImplementation(m, (IMP)rect); call(u, "old2"); pr("original", ((CGRect (*)(id, SEL))orig)(u, @selector(old2)));
  printf("same %d %d %d\n", method_getImplementation(m) == (IMP)rect, class_getMethodImplementation(U.class, @selector(old2)) == (IMP)rect, [u methodForSelector:@selector(old2)] == (IMP)rect);
  was = method_setImplementation(m, orig); call(u, "old2"); printf("same %d\n", was == (IMP)rect); class_replaceMethod(U.class, sel_registerName("added"), (IMP)rect, RECT "@:"); call(u, "added");
  // a class made at run time, its metaclass, and a function that is a method in one place and a plain function in the other
  Class k = objc_allocateClassPair(T.class, "Made", 0); class_addMethod(k, sel_registerName("rect"), (IMP)first, RECT "@:"); objc_registerClassPair(k); id a = [k new]; call(a, "rect"); pr("plain call", first(a, 0)); CGRect (*volatile fp)(id, SEL) = first; pr("by pointer", fp(a, 0));
  SEL names[] = {sel_registerName("bulk1"), sel_registerName("bulk2")}; IMP imps[] = {(IMP)rect, (IMP)q2}; const char *types[] = {RECT "@:", "{Q2=qq}@:"}; uint32_t bad = 9;
  SEL *no = class_addMethodsBulk(k, names, imps, types, 2, &bad); printf("bulk %u %d %d\n", bad, no != NULL, imps[0] == (IMP)rect); free(no); call(a, "bulk1"); call(a, "bulk2"); imps[0] = (IMP)first; class_replaceMethodsBulk(k, names, imps, types, 2); call(a, "bulk1");
  // blocks: with a signature, and without
  IMP b1 = imp_implementationWithBlock(^CGRect(id s) { return CGRectMake(6, 5, 4, n(s)); }); class_addMethod(c, sel_registerName("block"), b1, RECT "@:"); call(o, "block"); pr("block translated", ((CGRect (*)(id, SEL))objc_msgSend)(o, sel_registerName("block")));
  static struct lit l1, l2; l1 = (struct lit){&_NSConcreteGlobalBlock, 1 << 28, 0, bare, &desc}; l2 = l1; l2.invoke = barearg;
  IMP b3 = imp_implementationWithBlock((__bridge id)&l2); class_addMethod(c, sel_registerName("barenset:by:n:"), b3, "d@:" RECT "dq"); call(o, "barenset:by:n:");
  IMP b2 = imp_implementationWithBlock((__bridge id)&l1); class_addMethod(c, sel_registerName("bare"), b2, RECT "@:"); call(o, "bare"); pr("bare translated", ((CGRect (*)(id, SEL))objc_msgSend)(o, sel_registerName("bare")));
  // between two translated images
  lib_add(c); call(o, "libFrame"); call(o, "lib:inset:by:"); pr("lib's, sent", ((CGRect (*)(id, SEL))objc_msgSend)(o, sel_registerName("libFrame"))); SEL li = sel_registerName("lib:inset:by:"); CGRect r = {{1, 2}, {3, 4}};
  pr("lib's, sent", ((CGRect (*)(id, SEL, CGRect, double, long))objc_msgSend)(o, li, r, .5, 6)); pr("lib's IMP", ((CGRect (*)(id, SEL, CGRect, double, long))[o methodForSelector:li])(o, li, r, .5, 6)); pr("mine, lib calls", lib_send(o, sel_registerName("rect"))); pr("mine, lib calls", lib_send2(o, sel_registerName("inset:by:n:"), r, .5, 6));
  } return 0; }
