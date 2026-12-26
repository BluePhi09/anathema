// whole.m: the icon service closes an icon catalogue a minute after its last user has let go of it, not at once.
//
// While macOS puts a layered icon together, RenderBox also starts drawings on a queue of its own that nobody waits for; they unpack the
// icon's parts from the app's catalogue. The parts know their catalogue only by number and don't keep it open. On a busy PC such a drawing
// outlives the call, the catalogue is unmapped under it, it reads where nothing is any more and iconservicesagent dies.
// Independent of our drawing (icondraw.m) and of its switch. Whatever isn't as in 26C62 stays as macOS makes it.

#import <Foundation/Foundation.h>
#include <objc/runtime.h>
#include <os/log.h>

static os_log_t said;

static void (*theirs)(void *, SEL);
static void now(void *catalogue) { @autoreleasepool { theirs(catalogue, sel_registerName("dealloc")); } }
static void later(void *catalogue, SEL c) { dispatch_after_f(dispatch_time(DISPATCH_TIME_NOW, 60 * NSEC_PER_SEC), dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), catalogue, now); } // void *: nobody may retain it any more

static void hold(void) {
	Class c = objc_getClass("CUICatalog"); SEL s = sel_registerName("dealloc"); Method m = c ? class_getInstanceMethod(c, s) : NULL;
	if (!m || m == class_getInstanceMethod(class_getSuperclass(c), s) || strcmp(method_getTypeEncoding(m), "v16@0:8")) { os_log_error(said, "whole: another CoreUI than this is made for, left alone"); return; }
	theirs = (void (*)(void *, SEL))method_getImplementation(m); method_setImplementation(m, (IMP)later); os_log(said, "whole: in place");
}

#ifdef PROOF
#include "proof.m"
#endif

__attribute__((constructor)) static void start_whole(void) {
	if (strcmp(getprogname(), "iconservicesagent")) return;
	said = os_log_create("org.anathema.icondraw", "whole");
#ifndef LAZY // TEST ONLY: as macOS does it
	hold();
#endif
#ifdef PROOF
	prove();
#endif
}
