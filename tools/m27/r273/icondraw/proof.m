// proof.m, TEST ONLY, part of whole.m with -DPROOF: is an icon's catalogue still mapped when macOS' method for layered icons answers, and three
// seconds later?
#include <mach/mach.h>
#include <mach/mach_vm.h>
static mach_vm_address_t part(id self, id d) { // where a packed part of this icon lies
	CGSize s; [[d valueForKey:@"size"] getValue:&s size:sizeof s]; id (^get)(CGSize, double) = [self valueForKey:@"iconStack"]; id stack = get ? get(s, [[d valueForKey:@"scale"] doubleValue]) : nil;
	for (id g in [stack valueForKey:@"layers"]) if ([g respondsToSelector:sel_registerName("layers")]) for (id l in [g valueForKey:@"layers"]) {
		if (object_getClass(l) != objc_getClass("CUINamedLayerImage")) continue;
		NSData *x = [[l valueForKey:@"_rendition"] valueForKey:@"srcData"]; if (x.length > 4096) return (mach_vm_address_t)x.bytes + x.length / 2;
	}
	return 0;
}
static const char *there(mach_vm_address_t a) {
	mach_vm_address_t at = a; mach_vm_size_t n; natural_t deep = 9; struct vm_region_submap_info_64 v; mach_msg_type_number_t c = VM_REGION_SUBMAP_INFO_COUNT_64;
	if (mach_vm_region_recurse(mach_task_self(), &at, &n, &deep, (vm_region_recurse_info_t)&v, &c) || at > a) return "GONE"; return v.external_pager ? "file" : "memory";
}
static int drawing(void) { // threads that RenderBox draws on right now
	thread_act_array_t t; mach_msg_type_number_t n; int found = 0; if (task_threads(mach_task_self(), &t, &n)) return -1;
	for (mach_msg_type_number_t i = 0; i < n; i++) {
		thread_identifier_info_data_t v; mach_msg_type_number_t c = THREAD_IDENTIFIER_INFO_COUNT; void *q = NULL; mach_vm_size_t got = 0;
		if (!thread_info(t[i], THREAD_IDENTIFIER_INFO, (thread_info_t)&v, &c) && v.dispatch_qaddr && !mach_vm_read_overwrite(mach_task_self(), v.dispatch_qaddr, sizeof q, (mach_vm_address_t)&q, &got) && q)
			found += !strcmp(dispatch_queue_get_label((__bridge dispatch_queue_t)q) ?: "", "com.apple.RenderBox.ImageProvider");
		mach_port_deallocate(mach_task_self(), t[i]);
	}
	mach_vm_deallocate(mach_task_self(), (mach_vm_address_t)t, n * sizeof *t); return found;
}
static id (*compose)(id, SEL, id);
static id composed(id self, SEL c, id d) {
	mach_vm_address_t a = 0; const char *why = "no packed part"; @autoreleasepool { @try { a = part(self, d); } @catch (NSException *e) { static NSString *last; last = e.reason; why = last.UTF8String; } }
	id made = compose(self, c, d); int busy = a ? drawing() : 0; const char *now = a ? there(a) : why;
	void (^after)(int) = ^(int n) { dispatch_after(dispatch_time(DISPATCH_TIME_NOW, n * NSEC_PER_SEC), dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{ os_log(said, "whole: catalogue when macOS answers: %{public}s, RenderBox draws %{public}d, %{public}d s later: %{public}s", now, busy, n, a ? there(a) : "-"); }); };
	after(3); after(50); after(75);
	return made;
}
static void prove(void) {
	Method m = class_getInstanceMethod(objc_getClass("ISICRCompositor"), sel_registerName("imageForCompositingDescriptor:")); if (m) { compose = (id (*)(id, SEL, id))method_getImplementation(m); method_setImplementation(m, (IMP)composed); }
	os_log(said, "whole: TEST build, compositor %{public}d", compose != NULL);
}
