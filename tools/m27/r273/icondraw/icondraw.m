// libIconDraw: macOS' icon service draws the layered icons it can with our drawing (crates/anathema-icondraw) on PCs without Metal.
//
// Only iconservicesagent loads this library. It takes the place of one method in that one process, the one that turns an
// icon's layers into a picture. macOS' own needs 0.15 s to 4 s for it without a graphics card. Finding the icon, badges,
// storing and handing out stay macOS'. Whatever we don't know (a blend mode, a layer with blur ...) goes to macOS' own
// method. So do the looks and sizes that crates/anathema-icondraw doesn't call proven (the choice is made there alone), and
// a picture that costs us more than WORK or takes longer than LIMIT. If the service ends while we draw one
// (a fault of ours, or somebody logs out just then), that icon is macOS' from then on; after two in a row, or four in all,
// macOS draws everything until there is another build of this library.
//
// Off: touch "/Library/Application Support/Anathema/icondraw.off", then log in again.

#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
#include <dlfcn.h>
#include <objc/runtime.h>
#include <os/lock.h>
#include <pthread.h>
#include <os/log.h>
#include <mach/mach.h>
#include <mach-o/loader.h>
#include <stdatomic.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <fcntl.h>
#include <unistd.h>
#include "../../../../crates/anathema-iconservice/icon.h"

#define OFF "/Library/Application Support/Anathema/icondraw.off"
#define MEMORY (128 << 20) // bytes for the parts of one icon, as the catalogue has them; 27.3's largest has 44 MB
// For one picture. A drawing that only has to wait, on a busy PC, is nearly done when macOS would begin with its own: what counts is the processor's time. 27.3's dearest icon takes 1.3 s of it.
#define WORK 5 // seconds of the processor, of the thread that draws
#define LIMIT 12 // seconds by the clock, for one that hangs; macOS' own take as long on a busy PC

// The methods we call on objects of CoreUI and IconServices, with the types they have in 26C62: with others we stay out.
@protocol Objects
- (CGSize)size;
- (double)scale;
- (id)iconStack;
- (id)assetDescription;
- (NSArray *)layers;
- (NSString *)name;
- (long long)layoutDirection;
- (NSArray *)colors;
- (NSArray *)colorStops;
- (CGPoint)gradientStartPoint;
- (CGPoint)gradientEndPoint;
- (long long)gradientType;
- (double)opacity;
- (int)blendMode;
- (double)blurStrength;
- (long long)shadowStyle;
- (double)shadowOpacity;
- (double)translucency;
- (double)refractionStrength;
- (double)refractionHeight;
- (long long)specularPlacement;
- (char)hasSpecular;
- (char)gathersSpecularByElement;
- (char)hasLightingEffects;
- (CGColorRef)color;
- (CGColorRef)cgColor;
- (char)substituteWithSystemColor;
- (id)gradient;
- (CGRect)frame;
- (id)_rendition;
- (NSData *)srcData;
- (CGImageRef)image;
- (id)initWithCGImage:(CGImageRef)i scale:(double)s;
@end
static const struct { const char *class, *names; } known[] = {
	{ "ISICRCompositor", "iconStack assetDescription" },
	{ "ISCompositingDescriptor", "size scale appearance appearanceVariant tintColor background platform platformStyle shouldApplyMask shape relativeInset designGeneration" },
	{ "CUINamedIconLayerStack", "layers" },
	{ "CUINamedGradient", "name colors colorStops gradientStartPoint gradientEndPoint gradientType" },
	{ "CUINamedColor", "cgColor substituteWithSystemColor" },
	{ "CUINamedIconLayerGroup", "layers opacity blendMode blurStrength shadowStyle shadowOpacity translucency refractionStrength refractionHeight specularPlacement hasSpecular gathersSpecularByElement hasLightingEffects color gradient" },
	{ "CUINamedLayerVectorSVGImage", "frame opacity blendMode blurStrength hasLightingEffects color gradient _rendition" },
	{ "CUINamedLayerImage", "frame opacity blendMode blurStrength hasLightingEffects color gradient image" },
	{ "IFImage", "initWithCGImage:scale:" },
};

static os_log_t out;
static id (*apple)(id, SEL, id);
static Class Svg, Pixels, Grad, Color, Groups, Image;

// Kept in a file for the next start of the service: `busy` still set there means that it ended while we drew `now`
// (0: before we knew which icon). One end can be a logout, so it costs only that icon. A fault that comes with every icon
// makes two in a row; one that only some have is over after four, since the service comes back more slowly each time.
enum { ROW = 2, ALL = 4 };
static struct mark { uint8_t build[16]; _Atomic uint32_t busy, row, all; _Atomic uint64_t now, left[ALL]; } *mark;
static dispatch_semaphore_t turn; // one picture at a time
static atomic_bool drawing, warm; // the thread below is at it, perhaps still at one we no longer wait for; it has finished one before
static _Atomic uint64_t since; // when the picture whose turn it is began
static _Atomic uint64_t took; // the drawing alone, without CoreUI unpacking the parts
static uint64_t refused[256]; static unsigned refusals; // until the service ends: an icon ours can't draw is in here twice, one that took too long once, since that can be the PC's load. Twice in here, it isn't tried again
static dispatch_queue_t hand;

#define LEAVE(...) do { snprintf(why, whylen, __VA_ARGS__); return NO; } while (0)

static double worked(mach_port_t thread) { // seconds
	struct thread_basic_info t; mach_msg_type_number_t n = THREAD_BASIC_INFO_COUNT; if (!thread || thread_info(thread, THREAD_BASIC_INFO, (thread_info_t)&t, &n)) return 0;
	return t.user_time.seconds + t.system_time.seconds + (t.user_time.microseconds + t.system_time.microseconds) / 1e6;
}

static bool to_srgb(CGColorRef c, float v[4]) {
	static CGColorSpaceRef s; if (!s) s = CGColorSpaceCreateWithName(kCGColorSpaceExtendedSRGB);
	if (!c || CFGetTypeID(c) != CGColorGetTypeID()) return false;
	CGColorRef m = CGColorCreateCopyByMatchingToColorSpace(s, kCGRenderingIntentRelativeColorimetric, c, NULL);
	bool ok = m && CGColorGetNumberOfComponents(m) == 4;
	if (ok) for (int i = 0; i < 4; i++) v[i] = CGColorGetComponents(m)[i];
	CGColorRelease(m); return ok;
}

// Memory for the drawing, held by `keep` until it is done. An icon can have any number of layers of any size: NULL if all its parts together get too large.
static size_t taken;
static void *room(NSMutableArray *keep, size_t n, size_t of) {
	size_t all; if (__builtin_mul_overflow(n ? n : 1, of, &all) || all > MEMORY - taken) return NULL;
	NSMutableData *d = [NSMutableData dataWithLength:all]; if (!d) return NULL;
	taken += all; [keep addObject:d]; return d.mutableBytes;
}
#define ROOM(v, n) if (!(v = room(keep, n, sizeof *v))) LEAVE("an icon too large")

static BOOL gradient(id<Objects> g, struct icon_paint *p, NSMutableArray *keep, char *why, size_t whylen) {
	NSArray *c = [g colors], *at = [g colorStops]; if (!c.count || c.count != at.count) LEAVE("a gradient of %lu colours and %lu places", c.count, at.count);
	// kind 0 is what one colour alone has, in all of macOS' icons: the same everywhere, whatever the kind means
	if ([g gradientType] != 1 && c.count != 1) LEAVE("a gradient of kind %lld", [g gradientType]);
	struct icon_stop *s; ROOM(s, c.count + 1);
	for (size_t i = 0; i < c.count; i++) { s[i].at = [at[i] doubleValue]; if (!to_srgb((__bridge CGColorRef)c[i], s[i].color)) LEAVE("a colour that sRGB can't say"); }
	// Two gradients are macOS' own and go by the name, whatever the file says; the same numbers as in anathema-media's catalog.rs
	size_t count = c.count; NSString *name = [[g name] componentsSeparatedByString:@"/"].lastObject; if (!name) LEAVE("a gradient without a name");
	static const struct { const char *name; float grey[2]; } own[] = { { "system-light", { 0.9964f, 0.959f } }, { "system-dark", { 0.1222f, 0.0598f } } };
	for (int n = 0; n < 2; n++) if ([name isEqualToString:@(own[n].name)]) {
		for (int i = 0; i < 2; i++) s[i] = (struct icon_stop){ i, { own[n].grey[i], own[n].grey[i], own[n].grey[i], 1 } };
		count = 2;
	}
	CGPoint a = [g gradientStartPoint], b = [g gradientEndPoint];
	*p = (struct icon_paint){ 2, { a.x, a.y }, { b.x, b.y }, count, s }; return YES;
}

static BOOL colour(CGColorRef c, struct icon_paint *p, NSMutableArray *keep, char *why, size_t whylen) {
	struct icon_stop *s; ROOM(s, 1); if (!to_srgb(c, s->color)) LEAVE("a colour that sRGB can't say");
	*p = (struct icon_paint){ .kind = 1, .n = 1, .stops = s }; return YES;
}

static BOOL ground(id<Objects> g, struct icon_paint *p, NSMutableArray *keep, char *why, size_t whylen) {
	if ([(id)g isKindOfClass:Grad]) { if (!gradient(g, p, keep, why, whylen)) return NO; }
	else if (![(id)g isKindOfClass:Color]) LEAVE("a background of the kind %s", object_getClassName(g));
	else if ([g substituteWithSystemColor]) LEAVE("a background in a colour of the system");
	else if (!colour([g cgColor], p, keep, why, whylen)) return NO;
	for (size_t i = 0; i < p->n; i++) if (p->stops[i].color[3] != 1) LEAVE("a background to look through"); // the drawing takes it for solid
	return YES;
}

struct pixels { CGImageRef image; const uint8_t *bytes; size_t row, used, h; };

static int unpack(const void *of, float (*to)[4]) { // on `hand` alone
	static CGColorSpaceRef s; if (!s) s = CGColorSpaceCreateWithName(kCGColorSpaceExtendedSRGB);
	CGImageRef i = ((const struct pixels *)of)->image; size_t w = CGImageGetWidth(i), h = CGImageGetHeight(i);
	CGContextRef x = CGBitmapContextCreate(to, w, h, 32, w * 16, s, kCGImageAlphaPremultipliedLast | kCGBitmapFloatComponents | kCGBitmapByteOrder32Little); if (!x) return 0;
	CGContextSetBlendMode(x, kCGBlendModeCopy); CGContextDrawImage(x, CGRectMake(0, 0, w, h), i); CGContextRelease(x); return 1;
}

static bool from_right; // the picture asked for is for Arabic or Hebrew. One at a time, as `taken`

static BOOL layer(id<Objects> l, struct icon_layer *to, NSMutableArray *keep, char *why, size_t whylen) {
	if ([l blurStrength] != 0) LEAVE("a blurred layer");
	// 5 = turns round where one reads from the right: CoreUI hands it over as it is and turns it while it draws
	long long side = from_right ? [l layoutDirection] : 0; if (side != 0 && side != 5) LEAVE("a layer of direction %lld", side);
	CGRect f = [l frame];
	*to = (struct icon_layer){ .glass = [l hasLightingEffects] != 0, .blend = [l blendMode], .mirrored = side == 5, .frame = { f.origin.x, f.origin.y, f.size.width, f.size.height }, .opacity = [l opacity] };
	id g = [l gradient]; CGColorRef c = [l color];
	if (g) { if (![g isKindOfClass:Grad]) LEAVE("a fill of another kind"); if (!gradient(g, &to->fill, keep, why, whylen)) return NO; }
	else if (c && !colour(c, &to->fill, keep, why, whylen)) return NO;
	if ([(id)l isKindOfClass:Svg]) {
		id r = [l _rendition]; NSData *d = [r respondsToSelector:@selector(srcData)] ? [r srcData] : nil;
		if (![d isKindOfClass:NSData.class] || !d.length) LEAVE("a drawing without data");
		// a copy: its bytes can lie in the catalogue itself, and a drawing we no longer wait for still reads them when CoreUI has closed that
		char *own; ROOM(own, d.length); memcpy(own, d.bytes, d.length); to->svg = own; to->svg_len = d.length; return YES;
	}
	if (![(id)l isKindOfClass:Pixels]) LEAVE("a layer of the kind %s", object_getClassName(l));
	if (to->mirrored) LEAVE("a picture to be turned round"); // the drawing turns drawings only
	CGImageRef i = [l image]; size_t w = CGImageGetWidth(i), h = CGImageGetHeight(i); if (!w || !h || w > 4096 || h > 4096) LEAVE("a layer of %zu x %zu pixels", w, h);
	// A copy, for the same reason. As it is: unpacked, an icon's layers have five times as much, so the drawing asks for one at a time.
	size_t row = CGImageGetBytesPerRow(i), bits = CGImageGetBitsPerPixel(i), used = (w * bits + 7) / 8; if (CGImageIsMask(i) || !bits || bits > 128 || row > 1 << 20 || row < used) LEAVE("a layer of %zu bits a pixel, %zu bytes a row", bits, row);
	struct pixels *p; ROOM(p, 1); uint8_t *own; ROOM(own, row * h); *p = (struct pixels){ .bytes = own, .row = row, .used = used, .h = h };
	CFDataRef d = CGDataProviderCopyData(CGImageGetDataProvider(i)); size_t len = d ? CFDataGetLength(d) : 0;
	if (len >= row * (h - 1) + used) memcpy(own, CFDataGetBytePtr(d), len < row * h ? len : row * h); else len = 0;
	if (d) CFRelease(d); if (!len) LEAVE("a layer without its pixels");
	CGDataProviderRef from = CGDataProviderCreateWithData(NULL, own, row * h, NULL);
	float bright = CGImageGetContentHeadroom(i); size_t each = CGImageGetBitsPerComponent(i); CGColorSpaceRef space = CGImageGetColorSpace(i); CGBitmapInfo info = CGImageGetBitmapInfo(i);
	const CGFloat *decode = CGImageGetDecode(i); bool smooth = CGImageGetShouldInterpolate(i); CGColorRenderingIntent intent = CGImageGetRenderingIntent(i);
	// the first takes only pictures that can be brighter than white
	p->image = bright > 1 ? CGImageCreateWithContentHeadroom(bright, w, h, each, bits, row, space, info, from, decode, smooth, intent) : CGImageCreate(w, h, each, bits, row, space, info, from, decode, smooth, intent);
	CGDataProviderRelease(from); if (!p->image) LEAVE("a layer's pixels of another kind");
	[keep addObject:(__bridge_transfer id)p->image]; // goes before or after its bytes: nothing reads them then
	to->unpack = unpack; to->of = p; to->width = w; to->height = h; return YES;
}

static BOOL group(id<Objects> g, struct icon_group *to, NSMutableArray *keep, char *why, size_t whylen) {
	if (![(id)g isKindOfClass:Groups]) LEAVE("a group of the kind %s", object_getClassName(g));
	if ([g color] || [g gradient]) LEAVE("a group with a colour of its own");
	if ([g hasLightingEffects]) LEAVE("a group with light of its own");
	if ([g specularPlacement] < 0 || [g specularPlacement] > 2) LEAVE("an edge at place %lld", [g specularPlacement]);
	NSArray *l = [g layers]; struct icon_layer *v; ROOM(v, l.count);
	for (size_t i = 0; i < l.count; i++) if (!layer(l[i], v + i, keep, why, whylen)) return NO;
	long long shadow = [g shadowStyle]; if (shadow < 0 || shadow > 3) LEAVE("a shadow of kind %lld", shadow);
	*to = (struct icon_group){
		.blend = [g blendMode], .opacity = [g opacity], .translucency = [g translucency], .blur = [g blurStrength],
		.shadow = (uint32_t)shadow, .shadow_opacity = [g shadowOpacity], .lens = { [g refractionStrength], [g refractionHeight] },
		.edges = [g hasSpecular] != 0, .by_element = [g gathersSpecularByElement] != 0, .dark_inside = [g specularPlacement] == 1, .dark_outside = [g specularPlacement] == 2,
		.n = l.count, .layers = v,
	};
	return YES;
}

static uint64_t mix(uint64_t h, const void *p, size_t n) {
	for (uint64_t w; n; n -= n < 8 ? n : 8, p = (const char *)p + 8) { w = 0; memcpy(&w, p, n < 8 ? n : 8); h = (h ^ w) * 0x9e3779b97f4a7c15u; h ^= h >> 32; }
	return h;
}

// The same number for the same icon in every size and after every start. Never 0.
static uint64_t which(const struct icon *i) {
	uint64_t h = 1 + i->look;
	for (size_t g = 0; g < i->n; g++) for (size_t l = 0; l < i->groups[g].n; l++) {
		const struct icon_layer *a = i->groups[g].layers + l; h = mix(mix(h + a->mirrored, a->frame, sizeof a->frame), a->fill.stops, a->fill.n * sizeof *a->fill.stops);
		const struct pixels *p = a->of; if (a->svg) h = mix(h, a->svg, a->svg_len);
		else for (size_t y = 0; y < p->h; y++) h = mix(h, p->bytes + y * p->row, p->used); // what fills a row up can be anything
	}
	return h ? h : 1;
}

static BOOL usual(id d, char *why, size_t whylen) { // in the common shape: all others are macOS'. background: 1 is the Dock's clear and tinted icons
	for (NSString *k in @[@"background", @"platformStyle", @"shape", @"relativeInset", @"designGeneration"])
		if ([[d valueForKey:k] doubleValue] != 0) LEAVE("%s is %g", k.UTF8String, [[d valueForKey:k] doubleValue]);
	// 1 = made with AppKit, 2 = with UIKit: only the name of its light look differs, and CoreUI has looked that up already
	int platform = [[d valueForKey:@"platform"] intValue];
	if ((platform != 1 && platform != 2) || ![[d valueForKey:@"shouldApplyMask"] boolValue]) LEAVE("platform %d, mask %d", platform, [[d valueForKey:@"shouldApplyMask"] boolValue]);
	return YES;
}

static const char *const looks[] = { "light", "dark", "clear", "clear dark", "tinted", "tinted dark", "another look" }; // as in icon.h

static int look(id d) { // -1: another one
	int dark = [[d valueForKey:@"appearance"] intValue], variant = [[d valueForKey:@"appearanceVariant"] intValue]; BOOL tint = [d valueForKey:@"tintColor"] != nil;
	if ((dark != 0 && dark != 1) || tint != (variant == 2)) return -1;
	return variant == 0 ? dark : variant == 3 ? 2 + dark : variant == 2 ? 4 + dark : -1;
}

#ifdef REPEAT
static _Thread_local uint64_t sum; // of the picture this thread drew last
#endif

static BOOL collect(id self, CGSize s, double scale, struct icon *i, NSMutableArray *keep, char *why, size_t whylen) {
	id (^get)(CGSize, double) = [self iconStack]; id<Objects> stack = get ? get(s, scale) : nil;
	NSArray *all = [stack layers]; if (all.count < 2) LEAVE("no layers");
	struct icon_group *g; taken = 0; i->n = all.count - 1; ROOM(g, i->n); i->groups = g;
	if (!ground(all[0], &i->background, keep, why, whylen)) return NO;
	for (size_t n = 0; n < i->n; n++) if (!group(all[n + 1], g + n, keep, why, whylen)) return NO;
	return YES;
}

static id ours(id self, id<Objects> d, char *why, size_t whylen) {
	CGSize s = [d size]; double scale = [d scale]; size_t px = s.width * scale;
	if (s.width != s.height || (scale != 1 && scale != 2) || s.width != (uint32_t)s.width || px < 1 || px > 1024) { snprintf(why, whylen, "a size of %g x %g at %g", s.width, s.height, scale); return nil; }
	if (!usual(d, why, whylen)) return nil;
	int reads = [[(id)d valueForKey:@"languageDirection"] intValue]; if (reads < 0 || reads > 2) { snprintf(why, whylen, "a language of direction %d", reads); return nil; }
	from_right = reads == 2;
	// "CompositeStack": macOS has put a tile around an icon without layers (.icns), by rules of its own
	if (![[self assetDescription] isEqual:@"NaturalStack"]) { snprintf(why, whylen, "no layered icon"); return nil; }
	NSMutableArray *keep = [NSMutableArray array]; struct icon i = {};
	int l = look(d); if (l < 0) { snprintf(why, whylen, "a look of another kind"); return nil; } i.look = l;
	if (l >= 4) { id c = [(id)d valueForKey:@"tintColor"]; if (![c respondsToSelector:@selector(cgColor)] || !to_srgb([c cgColor], i.tint)) { snprintf(why, whylen, "a tint without a colour"); return nil; } }
	@autoreleasepool { if (!collect(self, s, scale, &i, keep, why, whylen)) return nil; } // macOS' parts go before we draw: each layer still has its pixels a second time
	uint64_t now = which(&i); for (int n = 0; n < ALL; n++) if (atomic_load(&mark->left[n]) == now) { snprintf(why, whylen, "the service ended over this one before"); return nil; }
	int before = 0; for (int n = 0; n < 256; n++) before += refused[n] == now;
	if (before > 1) { snprintf(why, whylen, "ours failed with this one before"); return nil; }
	atomic_store(&mark->now, now);
	NSMutableData *b = [NSMutableData dataWithLength:px * px * 16], *said = [NSMutableData dataWithLength:whylen], *failed = [NSMutableData dataWithLength:sizeof(int)];
	if (!b || !said || !failed) { snprintf(why, whylen, "no memory"); return nil; }
	// On a thread of its own, since we can stop waiting for that but can't stop it. What it reads and writes lives as long as it does.
	dispatch_semaphore_t done = dispatch_semaphore_create(0); atomic_store(&drawing, true); static _Atomic mach_port_t at; static double before_it; atomic_store(&at, 0);
	dispatch_async(hand, ^{
		before_it = worked(pthread_mach_thread_np(pthread_self())); atomic_store(&at, pthread_mach_thread_np(pthread_self()));
#ifdef CRASH // TEST ONLY: the drawing of icons this large dies
		if (px == CRASH) *(volatile int *)8 = 1;
#endif
#ifdef HANG // TEST ONLY: the drawing of icons this large waits first, HANGS seconds
#ifndef HANGS
#define HANGS 20
#endif
		if (px == HANG) dispatch_semaphore_wait(dispatch_semaphore_create(0), dispatch_time(DISPATCH_TIME_NOW, HANGS * NSEC_PER_SEC));
#endif
#ifdef SPIN // TEST ONLY: it works for 20 seconds
		if (px == SPIN) while (worked(at) - before_it < 20);
#endif
		uint64_t t = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
		*(int *)failed.mutableBytes = icon_draw(&i, s.width, scale, 1, b.mutableBytes, b.length / 4, said.mutableBytes, said.length);
		atomic_store(&took, clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - t); (void)keep.count; atomic_store(&mark->busy, 0); atomic_store(&warm, true); atomic_store(&drawing, false); dispatch_semaphore_signal(done);
	});
	bool over = false; for (int n = 0; !over && dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 4)); n++) { mach_port_t t = atomic_load(&at); over = n >= LIMIT * 4 || (t && worked(t) - before_it > WORK); }
	if (over) { refused[refusals++ % 256] = now; snprintf(why, whylen, "ours took too long"); return nil; }
	if (*(int *)failed.bytes == -2) { strlcpy(why, said.bytes, whylen); return nil; } // another size may well do
	if (*(int *)failed.bytes) { refused[refusals++ % 256] = now; refused[refusals++ % 256] = now; strlcpy(why, said.bytes, whylen); return nil; }
#ifdef REPEAT
	sum = 14695981039346656037u; for (size_t k = 0; k < b.length; k++) sum = (sum ^ ((const uint8_t *)b.bytes)[k]) * 1099511628211u;
#endif
	// as macOS' own: its store keeps what is outside 0 to 1, wide colours and lights brighter than white
	static CGColorSpaceRef srgb; if (!srgb) srgb = CGColorSpaceCreateWithName(kCGColorSpaceExtendedSRGB);
	CGDataProviderRef p = CGDataProviderCreateWithCFData((__bridge CFDataRef)b);
	CGImageRef c = CGImageCreateWithContentHeadroom(ICON_MOST, px, px, 32, 128, px * 16, srgb, kCGImageAlphaPremultipliedLast | kCGBitmapFloatComponents | kCGBitmapByteOrder32Little, p, NULL, true, kCGRenderingIntentDefault); CGDataProviderRelease(p);
	id made = c ? [(id<Objects>)[Image alloc] initWithCGImage:c scale:scale] : nil; CGImageRelease(c);
	if (!made) snprintf(why, whylen, "no picture object"); return made;
}

static bool metal(void) { // a graphics card draws faster than we do
	void *m = dlopen("/System/Library/Frameworks/Metal.framework/Metal", RTLD_LAZY); CFTypeRef (*get)(void) = m ? dlsym(m, "MTLCreateSystemDefaultDevice") : NULL;
	CFTypeRef d = get ? get() : NULL; if (d) CFRelease(d); return d != NULL;
}

static id in_turn(id self, id<Objects> d, char *why, size_t whylen) { // one picture at a time, whoever asks
	id made = nil;
	// Nobody waits behind a slow drawing: macOS draws the others then. The first one of all may take longer, while the disk brings us in.
	while (dispatch_semaphore_wait(turn, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 20)))
		if (atomic_load(&warm) && clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - atomic_load(&since) > NSEC_PER_SEC / 2) { snprintf(why, whylen, "ours is slow with another one"); return nil; }
	atomic_store(&since, clock_gettime_nsec_np(CLOCK_UPTIME_RAW));
	if (atomic_load(&drawing)) snprintf(why, whylen, "ours still draws an earlier one");
	else {
		atomic_store(&mark->now, 0); atomic_store(&mark->busy, 1);
		@autoreleasepool { @try { made = ours(self, d, why, whylen); } @catch (NSException *e) { snprintf(why, whylen, "%s", e.reason.UTF8String); made = nil; } }
		if (!atomic_load(&drawing)) atomic_store(&mark->busy, 0);
		if (made) atomic_store(&mark->row, 0);
	}
	dispatch_semaphore_signal(turn);
	return made;
}

static id picture(id self, SEL cmd, id<Objects> d) {
	static dispatch_once_t once; static bool card; dispatch_once(&once, ^{ card = metal(); os_log(out, "icondraw: %{public}s", card ? "a graphics card is there, macOS draws" : "no graphics card, ours draws"); });
	if (card) return apple(self, cmd, d);
	char why[200] = ""; id made = nil; uint64_t t = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
#ifdef SAY // TEST ONLY: what macOS asks for
	{ NSMutableArray *all = [NSMutableArray array]; for (NSString *k in @[@"appearance", @"appearanceVariant", @"background", @"platformStyle", @"shape", @"relativeInset", @"designGeneration", @"platform", @"shouldApplyMask", @"languageDirection", @"tintColor"]) [all addObject:[NSString stringWithFormat:@"%@=%@", k, [(id)d valueForKey:k]]];
	id tint = [(id)d valueForKey:@"tintColor"]; if (tint) { CGColorRef c = [tint respondsToSelector:@selector(cgColor)] ? [tint cgColor] : NULL; float v[4] = {}; bool ok = to_srgb(c, v); [all addObject:[NSString stringWithFormat:@"class %s cg %d %.4f %.4f %.4f %.4f %@", object_getClassName(tint), ok, v[0], v[1], v[2], v[3], c]]; }
	os_log(out, "icondraw: asked %{public}g@%{public}g %{public}@ %{public}@", [d size].width, [d scale], [self assetDescription], [[[all componentsJoinedByString:@" "] componentsSeparatedByString:@"\n"] componentsJoinedByString:@" "]); }
#endif
#ifdef REPEAT // TEST ONLY: every picture so many times from four threads at once: the same bytes each time? And the service's memory
	static _Atomic unsigned all, other; char w[200] = ""; id p = in_turn(self, d, w, sizeof w); uint64_t one = sum;
	if (p) dispatch_apply(REPEAT, dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^(size_t n) {
		@autoreleasepool { char w[200] = ""; sum = 0; id q = in_turn(self, d, w, sizeof w); if (!q || sum != one) atomic_fetch_add(&other, 1); }
		struct task_vm_info v; mach_msg_type_number_t c = TASK_VM_INFO_COUNT; unsigned k = atomic_fetch_add(&all, 1) + 1; uint64_t t; pthread_threadid_np(NULL, &t);
		if (k % 50 < 4 && !task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&v, &c)) os_log(out, "icondraw: %{public}u drawn, %{public}u differ, memory %{public}llu KB, thread %{public}llu", k, atomic_load(&other), v.phys_footprint >> 10, t);
	});
#endif
	made = in_turn(self, d, why, sizeof why); static atomic_uint drawn[7], left_out[7]; int l = look(d); if (l < 0) l = 6; // counted for each look
	unsigned a = atomic_load(drawn + l), b = atomic_load(left_out + l); if (made) a = atomic_fetch_add(drawn + l, 1) + 1; else b = atomic_fetch_add(left_out + l, 1) + 1;
	double ms = (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - t) / 1e6; double px = [d size].width * [d scale];
	if (made) { os_log_info(out, "icondraw: %{public}g pixels in %{public}.1f ms, drawing %{public}.1f, %{public}zu MB of parts (ours %{public}u, macOS' %{public}u, %{public}s)", px, ms, atomic_load(&took) / 1e6, taken >> 20, a, b, looks[l]); return made; }
	t = clock_gettime_nsec_np(CLOCK_UPTIME_RAW); made = apple(self, cmd, d);
	os_log(out, "icondraw: %{public}g pixels left to macOS, %{public}.1f ms, %{public}.1f before: %{public}s (ours %{public}u, macOS' %{public}u, %{public}s)", px, (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - t) / 1e6, ms, why, a, b, looks[l]);
	return made;
}

static bool as_known(void) { // are the classes there with the methods we call, and do these return what we think?
	for (size_t i = 0; i < sizeof known / sizeof *known; i++) {
		Class c = objc_getClass(known[i].class); if (!c) { os_log_error(out, "icondraw: no class %{public}s", known[i].class); return false; }
		for (NSString *n in [@(known[i].names) componentsSeparatedByString:@" "]) {
			Method m = class_getInstanceMethod(c, NSSelectorFromString(n)); struct objc_method_description want = protocol_getMethodDescription(@protocol(Objects), NSSelectorFromString(n), YES, YES);
			char a[200] = "", b[200] = ""; if (m) method_getReturnType(m, a, sizeof a); if (want.types) { const char *e = want.types; while (*e && !(*e >= '0' && *e <= '9')) e++; snprintf(b, sizeof b, "%.*s", (int)(e - want.types), want.types); }
			bool same = m && (!want.types || !strcmp(a, b) || (*a && *a == *b && strchr("^@", *a)) || (strchr("cB", *a) && strchr("cB", *b) && *a && *b) || (strchr("qQ", *a) && strchr("qQ", *b) && *a && *b));
			if (!same) { os_log_error(out, "icondraw: %{public}s %{public}@ is %{public}s, not %{public}s", known[i].class, n, a, b); return false; }
		}
	}
	return true;
}

static bool may_draw(void) { // false once the service has ended too often while this build drew
	Dl_info me; const uint8_t *id = NULL; if (!dladdr((void *)may_draw, &me)) return false;
	const struct mach_header_64 *h = me.dli_fbase; const struct load_command *c = (void *)(h + 1);
	for (uint32_t n = 0; n < h->ncmds; n++, c = (void *)((char *)c + c->cmdsize)) if (c->cmd == LC_UUID) id = ((const struct uuid_command *)c)->uuid;
	char dir[1024]; if (!id || !confstr(_CS_DARWIN_USER_CACHE_DIR, dir, sizeof dir)) return false;
	strlcat(dir, "anathema-icondraw", sizeof dir); int f = open(dir, O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC, 0600); if (f < 0) return false;
	struct stat s; void *p = !fstat(f, &s) && S_ISREG(s.st_mode) && !ftruncate(f, sizeof *mark) ? mmap(NULL, sizeof *mark, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0) : MAP_FAILED; close(f);
	if (p == MAP_FAILED) return false;
	mark = p; if (memcmp(mark->build, id, 16)) { memset(mark, 0, sizeof *mark); memcpy(mark->build, id, 16); }
	if (atomic_load(&mark->busy)) {
		uint32_t n = atomic_fetch_add(&mark->all, 1); if (n < ALL) atomic_store(&mark->left[n], atomic_load(&mark->now));
		atomic_fetch_add(&mark->row, 1); atomic_store(&mark->busy, 0);
		os_log_error(out, "icondraw: the service ended while ours drew: %{public}u in a row, %{public}u in all, icon %{public}llx is macOS' now", atomic_load(&mark->row), atomic_load(&mark->all), atomic_load(&mark->now));
	}
	if (atomic_load(&mark->row) < ROW && atomic_load(&mark->all) < ALL) return true;
	os_log_error(out, "icondraw: that is too often, macOS draws until there is another build of ours"); return false;
}

__attribute__((constructor)) static void start(void) {
	out = os_log_create("org.anathema.icondraw", "draw");
	if (!strcmp(getprogname(), "iconservicesagent") && access(OFF, F_OK)) @autoreleasepool {
		if (!may_draw()) { os_log_error(out, "icondraw: stays out, macOS draws"); return; }
		atomic_store(&mark->now, 0); atomic_store(&mark->busy, 1); // looking around can go wrong as well
#ifdef CRASHSTART // TEST ONLY: we die before the first drawing
		*(volatile int *)8 = 1;
#endif
		bool known = as_known(); atomic_store(&mark->busy, 0); if (!known) { os_log_error(out, "icondraw: stays out, macOS draws"); return; }
		Svg = objc_getClass("CUINamedLayerVectorSVGImage"); Pixels = objc_getClass("CUINamedLayerImage"); Grad = objc_getClass("CUINamedGradient"); Color = objc_getClass("CUINamedColor"); Groups = objc_getClass("CUINamedIconLayerGroup"); Image = objc_getClass("IFImage");
		Method m = class_getInstanceMethod(objc_getClass("ISICRCompositor"), sel_registerName("imageForCompositingDescriptor:"));
		if (!m || strcmp(method_getTypeEncoding(m), "@24@0:8@16")) { os_log_error(out, "icondraw: another service than ours is made for, macOS draws"); return; }
		turn = dispatch_semaphore_create(1); hand = dispatch_queue_create("org.anathema.icondraw", DISPATCH_QUEUE_SERIAL);
		apple = (id (*)(id, SEL, id))method_getImplementation(m); method_setImplementation(m, (IMP)picture); os_log(out, "icondraw: in place");
	} else if (!access(OFF, F_OK)) os_log(out, "icondraw: switched off");
}
