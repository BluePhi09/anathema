// test.m: what icondraw.m hands back is its own, and it needs nothing of CoreUI's once it has answered. On a Mac:
//   clang -arch x86_64 -O2 -Wall -fobjc-arc -DHANG=64 -DHANGS=20 tools/m27/r273/icondraw/test.m libanathema_iconservice.a -framework Foundation -framework CoreGraphics -o test && ./test && ./test late
// The icon's drawing and picture lie in pages that are taken away after the answer: whoever still reads them crashes.
#include "icondraw.m"

@interface Thing : NSObject @end
@implementation Thing { @public char *page; size_t held; NSArray *kids; int what; } // 0 descriptor, 1 compositor, 2 stack, 3 group, 4 drawing, 5 picture, 6 gradient, 7 finished
static size_t side;
- (id)valueForUndefinedKey:(NSString *)k { return [k isEqualToString:@"tintColor"] ? nil : @([k isEqualToString:@"platform"] || [k isEqualToString:@"shouldApplyMask"]); }
- (CGSize)size { return CGSizeMake(side, side); }
- (double)scale { return 1; }
- (id)assetDescription { return @"NaturalStack"; }
- (id)iconStack { id s = kids[0]; return ^(CGSize z, double f) { return s; }; }
- (NSArray *)layers { return kids; }
- (NSString *)name { return @"own"; }
- (NSArray *)colors { CGColorRef c = CGColorCreateSRGB(.2, .4, .9, 1); return @[CFBridgingRelease(c)]; }
- (NSArray *)colorStops { return @[@0]; }
- (CGPoint)gradientStartPoint { return CGPointZero; }
- (CGPoint)gradientEndPoint { return CGPointMake(0, 1); }
- (long long)gradientType { return 1; }
- (double)opacity { return 1; }
- (int)blendMode { return 0; }
- (double)blurStrength { return 0; }
- (long long)shadowStyle { return 3; }
- (double)shadowOpacity { return .5; }
- (double)translucency { return .5; }
- (double)refractionStrength { return 0; }
- (double)refractionHeight { return 0; }
- (long long)specularPlacement { return 0; }
- (char)hasSpecular { return 1; }
- (char)gathersSpecularByElement { return 1; }
- (char)hasLightingEffects { return what == 4; }
- (CGColorRef)color { return NULL; }
- (id)gradient { return nil; }
- (CGRect)frame { return what == 4 ? CGRectMake(212, 212, 600, 600) : CGRectMake(100, 100, 300, 300); }
- (id)_rendition { return self; }
- (NSData *)srcData { return [NSData dataWithBytesNoCopy:page length:held freeWhenDone:NO]; }
- (CGImageRef)image { // unpacked only when it is drawn, from the page
	CGDataProviderRef p = CGDataProviderCreateWithData(NULL, page, 64 * 64 * 4, NULL); CGColorSpaceRef s = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
	CGImageRef i = CGImageCreate(64, 64, 8, 32, 256, s, (CGBitmapInfo)kCGImageAlphaPremultipliedLast, p, NULL, true, kCGRenderingIntentDefault);
	CGDataProviderRelease(p); CGColorSpaceRelease(s); return (CGImageRef)CFAutorelease(i);
}
- (id)initWithCGImage:(CGImageRef)i scale:(double)s { if ((self = [super init])) { what = 7; kids = @[(__bridge id)i]; } return self; }
@end
#define KIND(n) @interface n : Thing @end @implementation n @end
KIND(ASvg) KIND(APixels) KIND(AGrad) KIND(AColor) KIND(AGroup)

static Thing *thing(Class c, int what, NSArray *kids) { Thing *t = [c new]; t->what = what; t->kids = kids; return t; }

static const size_t PAGES = 64 << 10;
static Thing *icon(char *at, unsigned shade) { // everything it has to read is in PAGES bytes at `at`
	static const char svg[] = "<svg viewBox=\"0 0 100 100\"><path d=\"M10 10H90V90H10Z\"/></svg>"; uint32_t len = 12 + sizeof svg - 1;
	memcpy(at, "ISTC", 4); at[28] = 1; memcpy(at + 180, &len, 4); memcpy(at + 184 + 12, svg, sizeof svg - 1);
	Thing *v = thing(ASvg.class, 4, nil), *p = thing(APixels.class, 5, nil); v->page = at; v->held = 184 + len; p->page = at + 4096;
	for (size_t i = 0; i < 64 * 64; i++) memcpy(p->page + i * 4, (uint8_t[]){ shade, i % 64, 90, 255 }, 4);
	return thing(Thing.class, 1, @[thing(Thing.class, 2, @[thing(AGrad.class, 6, nil), thing(AGroup.class, 3, @[v, p])])]);
}
static void gone(char *at) { if (mmap(at, PAGES, PROT_NONE, MAP_FIXED | MAP_PRIVATE | MAP_ANON, -1, 0) != at) abort(); }
static char *pages(void) { char *p = mmap(NULL, PAGES, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0); if (p == MAP_FAILED) abort(); return p; }
static NSData *bytes(Thing *made) { return CFBridgingRelease(CGDataProviderCopyData(CGImageGetDataProvider((__bridge CGImageRef)made->kids[0]))); }

int main(int argc, char **argv) {
	static struct mark none; mark = &none; out = os_log_create("test", "test"); turn = dispatch_semaphore_create(1); hand = dispatch_queue_create("test", DISPATCH_QUEUE_SERIAL);
	Svg = ASvg.class; Pixels = APixels.class; Grad = AGrad.class; Color = AColor.class; Groups = AGroup.class; Image = Thing.class;
	id<Objects> d = (id)thing(Thing.class, 0, nil); char why[200] = "";
	if (argc > 1 && !strcmp(argv[1], "limit")) { // HANGS=5: slow for want of the processor is used; SPIN: endless work is not, and long before the clock's limit
		in_turn(icon(pages(), 0), d, why, sizeof why); uint64_t t = clock_gettime_nsec_np(CLOCK_UPTIME_RAW); double s[2]; bool made[2];
		for (int n = 0; n < 2; n++) { side = n ? 128 : 64; made[n] = in_turn(icon(pages(), 9), d, why, sizeof why); uint64_t now = clock_gettime_nsec_np(CLOCK_UPTIME_RAW); s[n] = (now - t) / 1e9; t = now; }
		printf("limit: waiting %.1f s: %s, working %.1f s: %s\n", s[0], made[0] ? "ours" : "given up", s[1], made[1] ? "ours" : why); return !made[0] || made[1] || s[1] > 11;
	}
	if (argc > 1) { // HANG: the drawing starts long after the answer, when the icon is gone
		side = 64; char *at = pages();
		@autoreleasepool { if (in_turn(icon(at, 1), d, why, sizeof why) || strcmp(why, "ours took too long")) { printf("VOID: not late: %s\n", why); return 4; } }
		gone(at); if (!atomic_load(&drawing)) { puts("VOID: the drawing is over already"); return 4; }
		while (atomic_load(&drawing)) usleep(100000);
		printf("late: drew %.1f ms after the icon was gone, still here\n", atomic_load(&took) / 1e6); return atomic_load(&took) < 100000;
	}
	side = 128; __block _Atomic int bad = 0, good = 0;
	in_turn(icon(pages(), 0), d, why, sizeof why); // the first one takes longer
	dispatch_apply(8, dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^(size_t n) { for (int k = 0; k < 10; k++) @autoreleasepool {
		char w[200] = "", *a = pages(), *b = pages(); Thing *one = in_turn(icon(a, n * 30), d, w, sizeof w); NSData *want = one ? bytes(one) : nil;
		Thing *two; @autoreleasepool { two = in_turn(icon(b, n * 30), d, w, sizeof w); } gone(b); gone(a);
		NSData *has = two ? bytes(two) : nil; float *px = (float *)has.bytes; bool there = has.length == 128 * 128 * 16 && px[(64 * 128 + 64) * 4 + 3] == 1;
		if (there && [has isEqualToData:want]) good++; else { bad++; printf("thread %zu: %s\n", n, *w ? w : "another picture than before its icon was gone"); }
		munmap(a, PAGES); munmap(b, PAGES);
	} });
	printf("own: %d pictures whole after their icons were gone, %d not\n", good, bad); return bad || good != 80;
}
