// SPDX-License-Identifier: MIT
// films.m: films on a PC without a graphics driver, part of the gate (loaded in programs, not in WindowServer).
// WindowServer without Metal draws only 8 bit 4:2:0 and BGRA (filmpolicy.h). AVFoundation asks the decoder for the film's own depth,
// so 10 bit, HDR and ProRes films had sound and an empty picture. Here every AVPlayerLayer asks for a format that is drawn, through
// its public property pixelBufferAttributes, and an HDR film gets the public conversion to BT.709 (AVVideoComposition), unless
// the app has a composition of its own. A video output beside the layer (WebKit) gets the converted
// pictures, tagged BT.709. Nothing of this happens where a card draws (anaFilmsHelped).
// AVFoundation is never loaded from here: this code waits until the program does it.
#import <Foundation/Foundation.h>
#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#include <dlfcn.h>
#include <objc/message.h>
#include <objc/runtime.h>
#include <os/log.h>
#include <stdatomic.h>
#include "films.h"
#include "filmpolicy.h"

static os_log_t filmLog(void)
{
	static os_log_t l;
	static dispatch_once_t once;
	dispatch_once(&once, ^{ l = os_log_create("net.summyt.anathema", "films"); });
	return l;
}
// a string constant of a library this file doesn't link; nil: not there, the caller leaves it
static NSString *constant(const char *name)
{
	NSString *const __unsafe_unretained *p = (NSString *const __unsafe_unretained *)dlsym(RTLD_DEFAULT, name);
	return p ? *p : nil;
}

static void (*oldSetAttributes)(id, SEL, NSDictionary *);
static void (*oldSetPlayer)(id, SEL, AVPlayer *);
static void (*oldReplaceItem)(id, SEL, AVPlayerItem *);
static void (*oldInsertItem)(id, SEL, AVPlayerItem *, AVPlayerItem *);
static char kShown, kSeen;

static NSDictionary *drawnAttributes(NSDictionary *app)
{
	NSString *key = @"PixelFormatType"; // kCVPixelBufferPixelFormatTypeKey
	id f = app[key];
	NSArray *all = [f isKindOfClass:NSArray.class] ? f : f ? @[f] : @[];
	NSMutableArray *drawn = [NSMutableArray array];
	for (id n in all)
		if ([n isKindOfClass:NSNumber.class] && anaFilmDrawn([n unsignedIntValue])) [drawn addObject:n];
	if (all.count && drawn.count == all.count) return app;
	NSMutableDictionary *d = app ? [app mutableCopy] : [NSMutableDictionary dictionary];
	d[key] = drawn.count ? drawn : @(kAnaFilmFormat);
	if (!d[@"IOSurfaceProperties"]) d[@"IOSurfaceProperties"] = @{};
	return d;
}

// HDR: 8 bit alone would show the film pale, WindowServer doesn't convert HLG or PQ here.
static void treatItem(AVPlayerItem *item)
{
	if (!item || objc_getAssociatedObject(item, &kSeen)) return;
	objc_setAssociatedObject(item, &kSeen, @YES, OBJC_ASSOCIATION_RETAIN);
	NSString *hdr = constant("AVMediaCharacteristicContainsHDRVideo");
	NSString *prim = constant("AVVideoColorPrimaries_ITU_R_709_2"), *trc = constant("AVVideoTransferFunction_ITU_R_709_2"),
	         *mat = constant("AVVideoYCbCrMatrix_ITU_R_709_2");
	Class comp = objc_getClass("AVMutableVideoComposition");
	AVAsset *asset = item.asset;
	if (!hdr || !prim || !trc || !mat || !comp || !asset) return;
	__weak AVPlayerItem *weak = item;
	[asset loadTracksWithMediaCharacteristic:hdr completionHandler:^(NSArray<AVAssetTrack *> *tracks, NSError *e) {
		if (!tracks.count || asset.hasProtectedContent) return;
		[comp videoCompositionWithPropertiesOfAsset:asset completionHandler:^(AVMutableVideoComposition *c, NSError *e2) {
			if (!c) {
				os_log_error(filmLog(), "HDR film stays as it is: %{public}@", e2);
				return;
			}
			c.colorPrimaries = prim;
			c.colorTransferFunction = trc;
			c.colorYCbCrMatrix = mat;
			dispatch_async(dispatch_get_main_queue(), ^{
				AVPlayerItem *i = weak;
				if (!i) return;
				if (i.videoComposition) { // the app's own
					os_log(filmLog(), "HDR film in %{public}s keeps the program's own composition", getprogname());
					return;
				}
				i.videoComposition = c;
				os_log(filmLog(), "HDR film in %{public}s is converted to BT.709", getprogname());
			});
		}];
	}];
}
static void treatPlayer(AVPlayer *p)
{
	if (!p) return;
	objc_setAssociatedObject(p, &kShown, @YES, OBJC_ASSOCIATION_RETAIN);
	Class queue = objc_getClass("AVQueuePlayer");
	if (queue && [p isKindOfClass:queue])
		for (AVPlayerItem *i in ((AVQueuePlayer *)p).items) treatItem(i);
	treatItem(p.currentItem);
}
static void treatLayer(AVPlayerLayer *l)
{
	NSDictionary *was = l.pixelBufferAttributes, *d = drawnAttributes(was);
	if (d != was) {
		oldSetAttributes(l, @selector(setPixelBufferAttributes:), d);
		os_log(filmLog(), "a film in %{public}s is asked for in 8 bit", getprogname());
	}
	treatPlayer(l.player);
}

static void newSetAttributes(id self, SEL s, NSDictionary *a) { oldSetAttributes(self, s, drawnAttributes(a)); }
static void newSetPlayer(id self, SEL s, AVPlayer *p)
{
	oldSetPlayer(self, s, p);
	if (p) treatLayer(self);
}
static void newReplaceItem(id self, SEL s, AVPlayerItem *i)
{
	if (objc_getAssociatedObject(self, &kShown)) treatItem(i);
	oldReplaceItem(self, s, i);
}
static void newInsertItem(id self, SEL s, AVPlayerItem *i, AVPlayerItem *after)
{
	if (objc_getAssociatedObject(self, &kShown)) treatItem(i);
	oldInsertItem(self, s, i, after);
}

// the class's own method, not one it inherits: that would change every subclass of the parent
static BOOL hook(const char *cls, SEL s, void *neu, void *old)
{
	Class c = objc_getClass(cls);
	Method m = c ? class_getInstanceMethod(c, s) : NULL;
	if (!m) return NO;
	*(IMP *)old = method_getImplementation(m);
	if (!class_addMethod(c, s, (IMP)neu, method_getTypeEncoding(m))) *(IMP *)old = method_setImplementation(m, (IMP)neu);
	return YES;
}

static void walk(CALayer *l, Class film, int depth)
{
	if ([l isKindOfClass:film]) treatLayer((AVPlayerLayer *)l);
	if (depth < 64)
		for (CALayer *s in l.sublayers.copy) walk(s, film, depth + 1);
}
// Metal is asked for a device late in some programs: layers that are there already
static void treatOld(void)
{
	Class app = objc_getClass("NSApplication"), film = objc_getClass("AVPlayerLayer");
	NSApplication *__unsafe_unretained *shared = (NSApplication *__unsafe_unretained *)dlsym(RTLD_DEFAULT, "NSApp");
	if (!app || !film || !shared || !*shared) return;
	for (NSWindow *w in (*shared).windows.copy) walk(w.contentView.layer, film, 0);
}

static atomic_bool done;
static void install(void)
{
	if (!objc_getClass("AVPlayerLayer") || !objc_getClass("AVPlayer") || atomic_exchange(&done, true)) return;
	if (!hook("AVPlayerLayer", @selector(setPixelBufferAttributes:), newSetAttributes, &oldSetAttributes) ||
	    !hook("AVPlayerLayer", @selector(setPlayer:), newSetPlayer, &oldSetPlayer)) return;
	hook("AVPlayer", @selector(replaceCurrentItemWithPlayerItem:), newReplaceItem, &oldReplaceItem);
	hook("AVQueuePlayer", @selector(insertItem:afterItem:), newInsertItem, &oldInsertItem);
	os_log(filmLog(), "films in %{public}s are drawn without a graphics card: 8 bit", getprogname());
	dispatch_async(dispatch_get_main_queue(), ^{ treatOld(); });
}
static atomic_bool asked, waiting;
static void later(void *unused)
{
	atomic_store(&waiting, false); // first: a library loaded from here on asks again
	install();
}
// Called with the runtime's own lock held: any message, also the retain ARC adds for a queue, stops the program (seen 2026-12-26,
// SIGILL in VTDecoderXPCService and QuickTime Player). So no object in here, only C; tests/films-callback.sh looks at the code.
static void *queue;
static void (*const async)(void *, void *, dispatch_function_t) = (void (*)(void *, void *, dispatch_function_t))dispatch_async_f;
__attribute__((noinline)) static void loaded(const struct mach_header *h)
{
	if (!atomic_load(&done) && !atomic_exchange(&waiting, true)) async(queue, NULL, later);
}

void anaFilms(bool cardHasMetal, bool displayPipes)
{
	if (!anaFilmsHelped(cardHasMetal, displayPipes) || atomic_exchange(&asked, true)) return;
	install();
	queue = (__bridge void *)dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0); // lives as long as the program
	if (!atomic_load(&done)) objc_addLoadImageFunc(loaded); // AVFoundation isn't there yet
}
