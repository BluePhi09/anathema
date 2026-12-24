// SPDX-License-Identifier: MIT
// gate.m: AnathemaMetal.bundle's only code. Metal loads this bundle into every process that asks for a device once
// the kernel names it on our accelerator: by default where the GPU has a working 3D side, or with boot-arg anametal=1
// or 2 (AnathemaAccel/metal_policy.h; anametal=0: never). Who gets the device:
//   no anametal (the default, owner decision 2026-12-21): every process, as with anametal=2, but only when the Vulkan
//     device the layer would draw on is hardware (Venus on a host GPU, NVK, ANV, hasvk; vulkanHardware below). On a CPU
//     device (the host's lavapipe through Venus) every process is turned away, WindowServer too, which then
//     composites in software as before.
//   anametal=1 (normal builds, the "UI gate"): only processes that opt in: ANATHEMA_METAL=1 in their environment, or
//     their name in /Library/Preferences/net.summyt.anathema.metal.plist (array "Processes"); the desktop's own
//     processes (kNever) never get it, whatever they say.
//   anametal=2 (the lite profile only, owner decision 2026-12-16): every process, WindowServer and UI apps included,
//     except those named in the same plist's array "Never" or started with ANATHEMA_METAL=0 (to bisect crashes
//     without a new stick).
//   WindowServer, in every mode: only when the GPU display path is on (gpuDisplayPath below), since 2026-12-16 (owner
//     decision). With a device but a software-composited display it draws window contents beside their frames, with
//     solid black boxes for shadows; without one it is fully in software and draws them right. Apps are not affected.
// Processes that get it load the real implementation (Contents/Frameworks/libanametal.dylib: the translator, LLVM's
// bitcode reader, the Vulkan runtime); everyone else stays as light as before.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include <dlfcn.h>
#include <execinfo.h>
#include <os/log.h>
#include <string.h>
#include <IOKit/IOKitLib.h>
#include <objc/message.h>
#include <sys/sysctl.h>
#include <stdlib.h>
#include "drivers.h"
#include "../../kext/AnathemaAccel/metal_switch.h"

@interface _MTLDevice : NSObject <MTLDevice>
@end

@interface NSObject (AnaDevice)
+ (NSString *)anaWhyNoDevice; // libanametal's class (device.mm)
@end

@interface AnathemaMetalDevice : _MTLDevice
@end

static os_log_t gateLog(void)
{
	static os_log_t l;
	if (!l) l = os_log_create("net.summyt.anathema", "metal");
	return l;
}

// the desktop's own Metal users: no device for them before T2, whatever the opt-in says
static const char *const kNever[] = {"loginwindow", "SecurityAgent", "Dock", "SystemUIServer",
	"ControlCenter", "NotificationCenter", "Finder", "WallpaperAgent", "coreautha", "universalaccessd",
	"UserNotificationCenter", "CoreServicesUIAgent", "Spotlight", "TextInputMenuAgent", "screencaptureui",
	"AXVisualSupportAgent", "talagentd", "chronod", "WindowManager", NULL};

// the value of the boot-arg anametal: -1 when absent (the default mode)
static int bootMode(void)
{
	static int mode = -2;
	if (mode >= -1)
		return mode;
	char args[1024] = {0};
	size_t n = sizeof args - 1;
	mode = -1;
	if (sysctlbyname("kern.bootargs", args, &n, NULL, 0) == 0)
		for (char *t = strtok(args, " "); t; t = strtok(NULL, " "))
			if (!strncmp(t, "anametal=", 9))
				mode = atoi(t + 9);
	return mode;
}

// Is the GPU display path really on? WindowServer composites the display with Metal only when both hold:
//   - display pipes: AnathemaGA leaves IOAccelDisplayPipeCapabilities in the registry only where it makes pipes
//     (virtio-gpu with Metal on, anaiop not 0), so this is what the kernel decided, not what a boot-arg asked for;
//   - IOPresentment: CoreDisplay's preferences useIOP and useIOP_onIG are on unless set to NO (gpu-cleanroom spec 02, 05;
//     fix39 sets both to NO). The file is read directly, like ours: cfprefsd may not answer this early.
// Not seen here: a shared cache with fix40's patch, which turns IOPresentment off in code; such images carry fix39 too.
static void oldKextOver(io_service_t ga, NSDictionary *coreDisplay);
#define kCoreDisplay "/Library/Preferences/com.apple.CoreDisplay.plist"
static BOOL displayPathNow(const char **why)
{
	BOOL pipes = NO;
	io_service_t ga = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AnathemaGA"));
	if (ga) {
		CFTypeRef c = IORegistryEntryCreateCFProperty(ga, CFSTR("IOAccelDisplayPipeCapabilities"), NULL, 0);
		if (c) {
			id sup = CFGetTypeID(c) == CFDictionaryGetTypeID() ? ((__bridge NSDictionary *)c)[@"DisplayPipeSupported"] : nil;
			pipes = [sup respondsToSelector:@selector(boolValue)] && [sup boolValue];
			CFRelease(c);
		}
		if (!strcmp(getprogname(), "WindowServer"))
			oldKextOver(ga, [NSDictionary dictionaryWithContentsOfFile:@kCoreDisplay]);
		IOObjectRelease(ga);
	}
	if (!pipes) {
		*why = ga ? "GPU display path off: AnathemaGA has no display pipes" : "GPU display path off: no AnathemaGA";
		return NO;
	}
	NSDictionary *cd = [NSDictionary dictionaryWithContentsOfFile:@kCoreDisplay];
	for (NSString *k in @[@"useIOP", @"useIOP_onIG"]) {
		id v = cd[k];
		if (v && [v respondsToSelector:@selector(boolValue)] && ![v boolValue]) {
			*why = [k isEqualToString:@"useIOP"] ? "GPU display path off: useIOP=NO in com.apple.CoreDisplay"
			                                     : "GPU display path off: useIOP_onIG=NO in com.apple.CoreDisplay";
			return NO;
		}
	}
	*why = "GPU display path on: display pipes present, IOPresentment not turned off";
	return YES;
}
// as it was when this process first asked: what it holds doesn't change any more
static BOOL gpuDisplayPath(const char **why)
{
	static BOOL on;
	static const char *reason;
	static dispatch_once_t once;
	dispatch_once(&once, ^{ on = displayPathNow(&reason); });
	*why = reason;
	return on;
}

// The Vulkan device the layer would draw on, picked as runtime/vk.mm picks it (ANATHEMA_METAL_VK or the plist's
// VulkanDevice by name, else a Vulkan 1.3 GPU before a CPU device; guest-side lavapipe is not asked, so only what
// Venus forwards counts). Once per process, and only where the default mode would hand out the device.
// Returns YES for a hardware device; why says what was found.
static BOOL vulkanHardware(const char **why)
{
	static BOOL hw;
	static char reason[sizeof anaRefused + 100];
	static dispatch_once_t once;
	dispatch_once(&once, ^{
		anaCloseEnvironment();
		const char *want = getenv("ANATHEMA_METAL_VK");
		NSString *plistWant = nil;
		if (!want) {
			NSDictionary *d = [NSDictionary dictionaryWithContentsOfFile:@"/Library/Preferences/net.summyt.anathema.metal.plist"];
			plistWant = [d[@"VulkanDevice"] isKindOfClass:[NSString class]] ? d[@"VulkanDevice"] : nil;
			want = plistWant.UTF8String;
		}
		int bestScore = -1;
		VkPhysicalDeviceProperties best = {0};
		uint32_t newest = 0, np = 0;
		static char paths[ANA_MAX_DRIVERS][PATH_MAX];
		int drivers = anaDrivers(paths, false);
		if (anaRefused[0])
			os_log_error(gateLog(), "Vulkan driver left out: %{public}s", anaRefused);
		for (int k = 0; k < drivers; k++) {
			PFN_vkGetInstanceProcAddr gipa = anaOpenDriver(paths[k]);
			PFN_vkCreateInstance create = gipa ? (PFN_vkCreateInstance)gipa(NULL, "vkCreateInstance") : NULL;
			VkApplicationInfo app = {VK_STRUCTURE_TYPE_APPLICATION_INFO};
			app.pApplicationName = "Anathema Metal gate";
			app.apiVersion = VK_API_VERSION_1_3;
			VkInstanceCreateInfo ici = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO};
			ici.pApplicationInfo = &app;
			VkInstance inst = VK_NULL_HANDLE;
			if (!create || create(&ici, NULL, &inst) != VK_SUCCESS)
				continue;
			PFN_vkEnumeratePhysicalDevices enumerate = (PFN_vkEnumeratePhysicalDevices)gipa(inst, "vkEnumeratePhysicalDevices");
			PFN_vkGetPhysicalDeviceProperties props = (PFN_vkGetPhysicalDeviceProperties)gipa(inst, "vkGetPhysicalDeviceProperties");
			PFN_vkDestroyInstance destroy = (PFN_vkDestroyInstance)gipa(inst, "vkDestroyInstance");
			uint32_t n = 16;
			VkPhysicalDevice pds[16];
			if (!enumerate || !props || enumerate(inst, &n, pds) < 0)
				n = 0;
			np += n;
			for (uint32_t i = 0; i < n; i++) {
				VkPhysicalDeviceProperties p;
				props(pds[i], &p);
				if (p.apiVersion > newest) newest = p.apiVersion;
				if (p.apiVersion < VK_API_VERSION_1_3)
					continue;
				int score = p.deviceType == VK_PHYSICAL_DEVICE_TYPE_CPU ? 1 : 2;
				if (want && strstr(p.deviceName, want))
					score = 10;
				if (score > bestScore) {
					bestScore = score;
					best = p;
				}
			}
			if (destroy) destroy(inst, NULL);
		}
		if (bestScore < 0 && !drivers && anaRefused[0]) {
			snprintf(reason, sizeof reason, "no Vulkan driver: %s", anaRefused);
			return;
		}
		if (bestScore < 0) {
			// (a GPU with only Vulkan 1.2, such as Haswell's hasvk, is hardware but the layer needs 1.3)
			snprintf(reason, sizeof reason, "no Vulkan 1.3 device (%d drivers, %u devices, newest Vulkan %u.%u)", drivers, np, VK_API_VERSION_MAJOR(newest),
			         VK_API_VERSION_MINOR(newest));
			return;
		}
		hw = best.deviceType != VK_PHYSICAL_DEVICE_TYPE_CPU;
		snprintf(reason, sizeof reason, "%s Vulkan device %s", hw ? "hardware" : "CPU", best.deviceName);
	});
	*why = reason;
	return hw;
}

static uint32_t switchVersion(io_service_t ga) // 0: an AnathemaAccel from before the switch
{
	CFTypeRef c = IORegistryEntryCreateCFProperty(ga, CFSTR(kAnaMetalSwitchKey), NULL, 0);
	uint32_t v = c && CFGetTypeID(c) == CFNumberGetTypeID() ? [(__bridge NSNumber *)c unsignedIntValue] : 0;
	if (c) CFRelease(c);
	return v;
}
static bool switchOff(const char *why)
{
	bool off = false;
	io_iterator_t it = 0;
	if (IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching("AnathemaGA"), &it) != KERN_SUCCESS)
		return false;
	for (io_service_t s; (s = IOIteratorNext(it)); IOObjectRelease(s))
		off |= anaMetalSwitchFits(switchVersion(s)) &&
		        IORegistryEntrySetCFProperties(s, (__bridge CFTypeRef)@{@kAnaMetalOffWhyKey: @(why), @kAnaMetalOffKey: @YES}) == KERN_SUCCESS;
	IOObjectRelease(it);
	return off;
}

// An AnathemaAccel from before the switch (this bundle was updated, the kernel collection not): AnathemaVirtGPU takes the same
// wish where virtio-gpu has a 3D side. Elsewhere only CoreDisplay's own preference keeps WindowServer off the pipes (the one
// `anathema-core` sets for software drawing); it outlasts the boot, so it is marked as ours and taken back by oldKextOver below.
#define kOurMark @"AnathemaOldKext"
static bool writeCoreDisplay(NSMutableDictionary *d)
{
	NSData *x = [NSPropertyListSerialization dataWithPropertyList:d format:NSPropertyListBinaryFormat_v1_0 options:0 error:nil];
	const uid_t was = geteuid(); // WindowServer: real user root, effective user _windowserver
	seteuid(0);
	bool ok = x && [x writeToFile:@kCoreDisplay options:NSDataWritingAtomic error:nil] && !chmod(kCoreDisplay, 0644);
	seteuid(was);
	return ok;
}
static bool switchOffOldKext(void)
{
	io_service_t s = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AnathemaVirtGPU"));
	io_connect_t c = 0;
	if (s) {
		uint64_t now = 0;
		uint32_t n = 1;
		kern_return_t kr = IOServiceOpen(s, mach_task_self(), 0, &c);
		if (kr == KERN_SUCCESS) {
			kr = IOConnectCallScalarMethod(c, 22 /* ANVGPU_METAL_CPU */, NULL, 0, &now, &n);
			IOServiceClose(c);
		}
		IOObjectRelease(s);
		if (kr == KERN_SUCCESS)
			return true;
	}
	NSMutableDictionary *d = [NSMutableDictionary dictionaryWithContentsOfFile:@kCoreDisplay] ?: [NSMutableDictionary dictionary];
	d[@"useIOP"] = @NO;
	d[kOurMark] = @YES;
	if (!writeCoreDisplay(d))
		return false;
	os_log_error(gateLog(), "AnathemaAccel is older than this Metal layer: the screen stays in software until both come from the same build "
	                        "(or: sudo defaults delete " kCoreDisplay " useIOP)");
	return true;
}
// the kernel's side has the switch now: the preference goes, from the next start on the GPU draws again
static void oldKextOver(io_service_t ga, NSDictionary *coreDisplay)
{
	if (!coreDisplay[kOurMark])
		return;
	if (!anaMetalSwitchFits(switchVersion(ga)))
		return;
	NSMutableDictionary *d = [coreDisplay mutableCopy];
	[d removeObjectsForKeys:@[@"useIOP", kOurMark]];
	if (writeCoreDisplay(d))
		os_log(gateLog(), "AnathemaAccel and the Metal layer fit again: the GPU display path is on from the next start");
}

// Where the layer can't draw (no driver may be used, none works, only the processor's) the kernel's default (Metal and display
// pipes on wherever the GPU has a 3D side) is wrong, and only this side can tell: a WindowServer without a Metal device never
// draws while the pipes are there. WindowServer, and no other program, has AnathemaGA turn both off for the rest of the boot
// (kext/AnathemaAccel/metal_switch.h), whatever the display's driver is, and other processes no longer load this bundle at all.
// CoreDisplay opens the display pipes before it asks for a Metal device, so the WindowServer that finds out already holds pipes
// and would stay black: it exits, and launchd starts one that finds no pipes and no plugin and composites in software exactly
// as with anametal=0. It cannot loop: it only comes here with the GPU display path on, and only exits once that reads as off.
static void drawInSoftware(const char *found)
{
	if (strcmp(getprogname(), "WindowServer") || (geteuid() != 0 && geteuid() != 88))
		return;
	const char *path;
	bool off = switchOff(found) || switchOffOldKext();
	off = off && !displayPathNow(&path); // only what really is off lets the next one draw
	os_log_error(gateLog(), "%{public}s: %{public}s", found, off ? "the screen is drawn in software until the next start"
	                                                             : "and AnathemaGA could not be told to draw in software");
	if (off) {
		os_log(gateLog(), "WindowServer restarts without display pipes (it opened them before the Metal device)");
		_exit(75); // EX_TEMPFAIL; launchd keeps WindowServer alive
	}
}

static BOOL optedIn(const char **why)
{
	const char *me = getprogname();
	BOOL ws = !strcmp(me, "WindowServer");
	if (ws && !gpuDisplayPath(why))
		return NO;
	const char *e = getenv("ANATHEMA_METAL");
	NSDictionary *d = [NSDictionary dictionaryWithContentsOfFile:@"/Library/Preferences/net.summyt.anathema.metal.plist"];
	const int mode = bootMode();
	if (mode == 2 || mode == -1) { // lite, and the default: no UI gate
		NSArray *never = [d[@"Never"] isKindOfClass:[NSArray class]] ? d[@"Never"] : nil;
		if ([never containsObject:@(me)]) {
			*why = mode == 2 ? "anametal=2, listed under Never in net.summyt.anathema.metal.plist"
			                 : "listed under Never in net.summyt.anathema.metal.plist";
			return NO;
		}
		if (e && !strcmp(e, "0")) {
			*why = mode == 2 ? "anametal=2, ANATHEMA_METAL=0" : "ANATHEMA_METAL=0";
			return NO;
		}
		if (mode == -1) {
			static char line[sizeof anaRefused + 200];
			const char *vk = "";
			BOOL hw = vulkanHardware(&vk);
			snprintf(line, sizeof line, "default mode, %s%s", vk, hw ? "" : ": turned away (anametal=1 or 2 to use it anyway)");
			*why = line;
			return hw;
		}
		if (!ws) *why = "anametal=2 (no UI gate)"; // WindowServer: gpuDisplayPath's reason
		return YES;
	}
	if (ws)
		return YES; // the display is composited on the GPU: it needs the device whatever the UI gate says
	for (int i = 0; kNever[i]; i++)
		if (!strcmp(me, kNever[i])) {
			*why = "desktop process";
			return NO;
		}
	if (e && !strcmp(e, "1")) {
		*why = "ANATHEMA_METAL=1";
		return YES;
	}
	NSArray *procs = [d[@"Processes"] isKindOfClass:[NSArray class]] ? d[@"Processes"] : nil;
	if ([procs containsObject:@(me)]) {
		*why = "listed in net.summyt.anathema.metal.plist";
		return YES;
	}
	*why = "not opted in";
	return NO;
}

@implementation AnathemaMetalDevice

// Metal makes the device with [[cls alloc] initWithAcceleratorPort:]. The decision is taken here, in +alloc: a
// process that did not opt in gets nil (Metal then has no device, as without the plugin), one that did gets an
// instance of the implementation's class, whose initializer Metal then calls. (Returning another object from -init
// would deallocate this one, and _MTLDevice's -dealloc expects its -init to have run.)
+ (id)allocWithZone:(NSZone *)zone
{
	// every instantiation is logged with its callers: CoreDisplay may ask for a device of its own
	{
		void *bt[10];
		int n = backtrace(bt, 10);
		char callers[400] = "";
		for (int i = 1; i < n && strlen(callers) < 300; i++) {
			Dl_info di;
			if (!dladdr(bt[i], &di) || !di.dli_fname) continue;
			const char *img = strrchr(di.dli_fname, '/');
			snprintf(callers + strlen(callers), sizeof callers - strlen(callers), "%s!%s < ", img ? img + 1 : di.dli_fname,
			         di.dli_sname ? di.dli_sname : "?");
		}
		os_log(gateLog(), "allocWithZone in %{public}s from %{public}s", getprogname(), callers);
	}
	const char *why = "", *path;
	const BOOL ws = !strcmp(getprogname(), "WindowServer");
	if (!optedIn(&why)) {
		os_log(gateLog(), "no Metal device for %{public}s: %{public}s", getprogname(), why);
		if (ws && gpuDisplayPath(&path)) drawInSoftware(why); // turned away for whatever reason, but the pipes are there
		return nil;
	}
	NSBundle *me = [NSBundle bundleForClass:[AnathemaMetalDevice class]];
	NSString *lib = [me.bundlePath stringByAppendingPathComponent:@"Contents/Frameworks/libanametal.dylib"];
	void *h = dlopen(lib.fileSystemRepresentation, RTLD_NOW | RTLD_LOCAL);
	Class impl = h ? NSClassFromString(@"AnaDevice") : nil;
	char broken[sizeof anaRefused + 100] = "";
	if (!impl)
		snprintf(broken, sizeof broken, "the Metal layer can't be loaded: %s", h ? "libanametal.dylib has no AnaDevice" : dlerror());
	else if (ws) // with pipes and no device it would stay black, in every mode: ask before Metal does
		snprintf(broken, sizeof broken, "%s", [impl anaWhyNoDevice].UTF8String ?: "");
	if (broken[0]) {
		os_log_error(gateLog(), "%{public}s", broken);
		if (ws) drawInSoftware(broken);
		return nil;
	}
	os_log(gateLog(), "Metal device for %{public}s (%{public}s)", getprogname(), why);
	return [impl allocWithZone:zone];
}
@end
