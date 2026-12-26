// The methods objc_added.m calls from another image: added at run time there, called by selector and by IMP here.
#import <CoreGraphics/CoreGraphics.h>
#import <Foundation/Foundation.h>
#import <objc/runtime.h>
static CGRect frame(id s, SEL c) { return CGRectMake(sel_getName(c)[0], 2, 3, [s length]); }
static CGRect inset(id s, SEL c, CGRect r, double d, long n) { return CGRectMake(r.origin.x + d, r.origin.y + d, r.size.width - n, r.size.height - [s length]); }
void lib_add(Class c) {
  class_addMethod(c, @selector(libFrame), (IMP)frame, "{CGRect={CGPoint=dd}{CGSize=dd}}@:");
  class_addMethod(c, @selector(lib:inset:by:), (IMP)inset, "{CGRect={CGPoint=dd}{CGSize=dd}}@:{CGRect={CGPoint=dd}{CGSize=dd}}dq");
}
// calls the program's methods from here: by selector, and by the IMP the runtime gives
CGRect lib_send(id o, SEL s) { return ((CGRect (*)(id, SEL))[o methodForSelector:s])(o, s); }
CGRect lib_send2(id o, SEL s, CGRect r, double d, long n) { return ((CGRect (*)(id, SEL, CGRect, double, long))class_getMethodImplementation([o class], s))(o, s, r, d, n); }
