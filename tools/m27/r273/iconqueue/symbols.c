// The small symbol icons (System Settings' sidebar and rows, "@ in a blue tile") without a translated shader each.
//
// For the last step of such a picture CoreUI makes a plain Core Image context, draws 48 x 48 pixels with it and throws it away.
// Without a graphics card that context is OpenGL on the processor, and translating its shader takes 1.5 to 6 seconds, again for every
// icon: the first opening of System Settings filled up one by one for half a minute. Core Image's own software renderer, which
// CoreUI asks for by name in the step before, needs no shader and takes a few milliseconds.
//
// So here, in iconservicesagent alone, a context made without any options is made with kCIContextUseSoftwareRenderer = 2, the value CoreUI and
// RenderBox give (seen in their contexts' options). YES is not enough: with 1 Core Image still took OpenGL on the processor (32 contexts of 32).
// The pictures: of 13 million pixels (38 icons, 16 to 128 points, @1x and @2x, light and dark) 3545 differ by 1 of 255, 18 by 2 to 9.
// With a Metal device, and wherever a name isn't as expected, everything stays as Apple made it.
extern void *dlopen(const char *, int), *dlsym(void *, const char *), syslog(int, const char *, ...);
extern int strcmp(const char *, const char *);
#define F(ret, name, ...) ret (*name)(__VA_ARGS__) = dlsym((void *)-2, #name)
#define SAY(...) syslog(5, "libIconQueue: symbol icons " __VA_ARGS__)

static void *(*send)(void *, void *, void *), *with, *options;
static void *plain_init(void *self, void *sel) { (void)sel; return send(self, with, options); }

// before the agent's first drawing; the agent draws one picture at a time
void symbols_start(void) {
	static int once;
	if (__atomic_exchange_n(&once, 1, __ATOMIC_SEQ_CST)) return;
	F(void *, objc_getClass, const char *); F(void *, sel_registerName, const char *); F(void *, class_getSuperclass, void *);
	F(void *, class_getInstanceMethod, void *, void *); F(const char *, method_getTypeEncoding, void *); F(void *, method_setImplementation, void *, void *);
	void *metal = dlopen("/System/Library/Frameworks/Metal.framework/Metal", 1), *(*device)(void) = metal ? dlsym(metal, "MTLCreateSystemDefaultDevice") : 0;
	if (device && device()) { SAY("are drawn by the graphics card"); return; }        // one device object for the agent's life
	void *ci = dlopen("/System/Library/Frameworks/CoreImage.framework/CoreImage", 1), **key = ci ? dlsym(ci, "kCIContextUseSoftwareRenderer") : 0;
	if (!key || !objc_getClass || !sel_registerName || !class_getSuperclass || !class_getInstanceMethod || !method_getTypeEncoding || !method_setImplementation) { SAY("are left alone: no Core Image"); return; }
	void *c = objc_getClass("CIContext"), *init = sel_registerName("init"), *m = c ? class_getInstanceMethod(c, init) : 0;
	with = sel_registerName("initWithOptions:");
	void *w = c ? class_getInstanceMethod(c, with) : 0;
	// an init that CIContext only inherits is NSObject's: changing it would change every object
	if (!m || !w || m == class_getInstanceMethod(class_getSuperclass(c), init) || strcmp(method_getTypeEncoding(m), "@16@0:8") || strcmp(method_getTypeEncoding(w), "@24@0:8@16")) { SAY("are left alone: another Core Image than this is made for"); return; }
	send = dlsym((void *)-2, "objc_msgSend");
	void *two = ((void *(*)(void *, void *, int))send)(objc_getClass("NSNumber"), sel_registerName("numberWithInt:"), 2);
	options = ((void *(*)(void *, void *, void *, void *))send)(objc_getClass("NSDictionary"), sel_registerName("dictionaryWithObject:forKey:"), two, *key);
	options = options ? send(options, sel_registerName("retain"), 0) : 0;
	if (!options) return;
	method_setImplementation(m, (void *)plain_init);
	SAY("are drawn without OpenGL");
}
