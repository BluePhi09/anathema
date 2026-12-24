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
#include <vulkan/vulkan.h>
#include "../../kext/NVClean/src/uapi/AnathemaGPU.h"

@interface _MTLDevice : NSObject <MTLDevice>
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
static BOOL gpuDisplayPath(const char **why)
{
	static BOOL on;
	static const char *reason;
	static dispatch_once_t once;
	dispatch_once(&once, ^{
		BOOL pipes = NO;
		io_service_t ga = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AnathemaGA"));
		if (ga) {
			CFTypeRef c = IORegistryEntryCreateCFProperty(ga, CFSTR("IOAccelDisplayPipeCapabilities"), NULL, 0);
			if (c) {
				id sup = CFGetTypeID(c) == CFDictionaryGetTypeID() ? ((__bridge NSDictionary *)c)[@"DisplayPipeSupported"] : nil;
				pipes = [sup respondsToSelector:@selector(boolValue)] && [sup boolValue];
				CFRelease(c);
			}
			IOObjectRelease(ga);
		}
		if (!pipes) {
			reason = ga ? "GPU display path off: AnathemaGA has no display pipes" : "GPU display path off: no AnathemaGA";
			return;
		}
		NSDictionary *cd = [NSDictionary dictionaryWithContentsOfFile:@"/Library/Preferences/com.apple.CoreDisplay.plist"];
		for (NSString *k in @[@"useIOP", @"useIOP_onIG"]) {
			id v = cd[k];
			if (v && [v respondsToSelector:@selector(boolValue)] && ![v boolValue]) {
				reason = [k isEqualToString:@"useIOP"] ? "GPU display path off: useIOP=NO in com.apple.CoreDisplay"
				                                       : "GPU display path off: useIOP_onIG=NO in com.apple.CoreDisplay";
				return;
			}
		}
		on = YES;
		reason = "GPU display path on: display pipes present, IOPresentment not turned off";
	});
	*why = reason;
	return on;
}

// anametalfault=1, a test: the card's small job below counts as not done
static BOOL faultAsked(void)
{
	char args[1024] = {0};
	size_t n = sizeof args - 1;
	return sysctlbyname("kern.bootargs", args, &n, NULL, 0) == 0 && strstr(args, "anametalfault=1") != NULL;
}

// Does the device do a small job at all: fill a buffer, within three seconds, with the right result? Asked by WindowServer
// only, before it draws its first picture with it: a card that is listed and does nothing would leave the screen black.
static BOOL gpuAnswers(PFN_vkGetInstanceProcAddr gipa, VkInstance inst, VkPhysicalDevice pd)
{
	if (faultAsked()) return NO;
#define F(n) PFN_##n n = (PFN_##n)gipa(inst, #n); if (!n) return NO
	F(vkGetPhysicalDeviceQueueFamilyProperties); F(vkGetPhysicalDeviceMemoryProperties); F(vkCreateDevice); F(vkGetDeviceQueue);
	F(vkCreateBuffer); F(vkGetBufferMemoryRequirements); F(vkAllocateMemory); F(vkBindBufferMemory); F(vkMapMemory);
	F(vkCreateCommandPool); F(vkAllocateCommandBuffers); F(vkBeginCommandBuffer); F(vkCmdFillBuffer); F(vkCmdPipelineBarrier);
	F(vkEndCommandBuffer); F(vkCreateFence); F(vkQueueSubmit); F(vkWaitForFences); F(vkDestroyFence); F(vkDestroyCommandPool);
	F(vkDestroyBuffer); F(vkFreeMemory); F(vkDestroyDevice);
#undef F
	uint32_t nf = 16, fam = UINT32_MAX, type = UINT32_MAX;
	VkQueueFamilyProperties fp[16];
	vkGetPhysicalDeviceQueueFamilyProperties(pd, &nf, fp);
	for (uint32_t i = 0; i < nf && fam == UINT32_MAX; i++)
		if (fp[i].queueFlags & VK_QUEUE_GRAPHICS_BIT) fam = i;
	if (fam == UINT32_MAX) return NO;
	const float prio = 1;
	VkDeviceQueueCreateInfo qi = {VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueFamilyIndex = fam, .queueCount = 1, .pQueuePriorities = &prio};
	VkDeviceCreateInfo di = {VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1, .pQueueCreateInfos = &qi};
	VkDevice d;
	if (vkCreateDevice(pd, &di, NULL, &d) != VK_SUCCESS) return NO;
	VkQueue q;
	vkGetDeviceQueue(d, fam, 0, &q);
	const VkDeviceSize size = 65536;
	VkBufferCreateInfo bi = {VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = size, .usage = VK_BUFFER_USAGE_TRANSFER_DST_BIT};
	VkBuffer b = VK_NULL_HANDLE;
	VkDeviceMemory m = VK_NULL_HANDLE;
	VkCommandPool pool = VK_NULL_HANDLE;
	VkFence fence = VK_NULL_HANDLE;
	VkCommandBuffer cb;
	uint32_t *map = NULL;
	BOOL ok = NO, stuck = NO;
	do {
		if (vkCreateBuffer(d, &bi, NULL, &b) != VK_SUCCESS) break;
		VkMemoryRequirements req;
		vkGetBufferMemoryRequirements(d, b, &req);
		VkPhysicalDeviceMemoryProperties mp;
		vkGetPhysicalDeviceMemoryProperties(pd, &mp);
		const VkMemoryPropertyFlags want = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
		for (uint32_t i = 0; i < mp.memoryTypeCount && type == UINT32_MAX; i++)
			if ((req.memoryTypeBits >> i & 1) && (mp.memoryTypes[i].propertyFlags & want) == want) type = i;
		if (type == UINT32_MAX) break;
		VkMemoryAllocateInfo ai = {VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = req.size, .memoryTypeIndex = type};
		if (vkAllocateMemory(d, &ai, NULL, &m) != VK_SUCCESS || vkBindBufferMemory(d, b, m, 0) != VK_SUCCESS ||
		    vkMapMemory(d, m, 0, VK_WHOLE_SIZE, 0, (void **)&map) != VK_SUCCESS) break;
		memset(map, 0, size);
		VkCommandPoolCreateInfo pi = {VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .queueFamilyIndex = fam};
		if (vkCreateCommandPool(d, &pi, NULL, &pool) != VK_SUCCESS) break;
		VkCommandBufferAllocateInfo ci = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO, .commandPool = pool, .commandBufferCount = 1};
		VkCommandBufferBeginInfo gi = {VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO};
		if (vkAllocateCommandBuffers(d, &ci, &cb) != VK_SUCCESS || vkBeginCommandBuffer(cb, &gi) != VK_SUCCESS) break;
		vkCmdFillBuffer(cb, b, 0, size, 0x5aa5c33c);
		VkMemoryBarrier mb = {VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_TRANSFER_WRITE_BIT, .dstAccessMask = VK_ACCESS_HOST_READ_BIT};
		vkCmdPipelineBarrier(cb, VK_PIPELINE_STAGE_TRANSFER_BIT, VK_PIPELINE_STAGE_HOST_BIT, 0, 1, &mb, 0, NULL, 0, NULL);
		VkFenceCreateInfo fi = {VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};
		if (vkEndCommandBuffer(cb) != VK_SUCCESS || vkCreateFence(d, &fi, NULL, &fence) != VK_SUCCESS) break;
		VkSubmitInfo si = {VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1, .pCommandBuffers = &cb};
		if (vkQueueSubmit(q, 1, &si, fence) != VK_SUCCESS) break;
		const VkResult w = vkWaitForFences(d, 1, &fence, VK_TRUE, 3000000000ull);
		stuck = w == VK_TIMEOUT;
		ok = w == VK_SUCCESS;
		for (uint32_t i = 0; ok && i < size / 4; i++) ok = map[i] == 0x5aa5c33c;
	} while (0);
	if (stuck) return NO; // what still runs must not lose its memory; this WindowServer ends anyway
	if (fence) vkDestroyFence(d, fence, NULL);
	if (pool) vkDestroyCommandPool(d, pool, NULL);
	if (b) vkDestroyBuffer(d, b, NULL);
	if (m) vkFreeMemory(d, m, NULL);
	vkDestroyDevice(d, NULL);
	return ok;
}
static BOOL noAnswer; // the device is there and failed gpuAnswers

// The Vulkan device the layer would draw on, picked as runtime/vk.mm picks it (ANATHEMA_METAL_VK or the plist's
// VulkanDevice by name, else a Vulkan 1.3 GPU before a CPU device; guest-side lavapipe is not in the loader's path, so
// only what Venus forwards counts). Once per process, and only where the default mode would hand out the device.
// Returns YES for a hardware device; why says what was found.
static BOOL vulkanHardware(const char **why)
{
	static BOOL hw;
	static char reason[200];
	static dispatch_once_t once;
	dispatch_once(&once, ^{
		static const char *const loaders[] = {"/Library/Anathema/Vulkan/lib/libvulkan.1.dylib", "/usr/local/lib/libvulkan.1.dylib",
		                                      "libvulkan.1.dylib"};
		void *loader = NULL;
		for (int i = 0; i < 3 && !loader; i++)
			loader = dlopen(loaders[i], RTLD_NOW | RTLD_LOCAL);
		if (!loader) {
			snprintf(reason, sizeof reason, "no Vulkan loader");
			return;
		}
		PFN_vkGetInstanceProcAddr gipa = (PFN_vkGetInstanceProcAddr)dlsym(loader, "vkGetInstanceProcAddr");
		PFN_vkCreateInstance create = gipa ? (PFN_vkCreateInstance)gipa(NULL, "vkCreateInstance") : NULL;
		if (!create) {
			snprintf(reason, sizeof reason, "the Vulkan loader lacks vkCreateInstance");
			return;
		}
		VkApplicationInfo app = {VK_STRUCTURE_TYPE_APPLICATION_INFO};
		app.pApplicationName = "Anathema Metal gate";
		app.apiVersion = VK_API_VERSION_1_3;
		VkInstanceCreateInfo ici = {VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO};
		ici.pApplicationInfo = &app;
		VkInstance inst = VK_NULL_HANDLE;
		VkResult r = create(&ici, NULL, &inst);
		if (r != VK_SUCCESS) {
			snprintf(reason, sizeof reason, "vkCreateInstance failed (%d)", r);
			return;
		}
		PFN_vkEnumeratePhysicalDevices enumerate = (PFN_vkEnumeratePhysicalDevices)gipa(inst, "vkEnumeratePhysicalDevices");
		PFN_vkGetPhysicalDeviceProperties props = (PFN_vkGetPhysicalDeviceProperties)gipa(inst, "vkGetPhysicalDeviceProperties");
		PFN_vkDestroyInstance destroy = (PFN_vkDestroyInstance)gipa(inst, "vkDestroyInstance");
		const char *want = getenv("ANATHEMA_METAL_VK");
		NSString *plistWant = nil;
		if (!want) {
			NSDictionary *d = [NSDictionary dictionaryWithContentsOfFile:@"/Library/Preferences/net.summyt.anathema.metal.plist"];
			plistWant = [d[@"VulkanDevice"] isKindOfClass:[NSString class]] ? d[@"VulkanDevice"] : nil;
			want = plistWant.UTF8String;
		}
		uint32_t np = 0;
		VkPhysicalDevice pds[16];
		if (enumerate && props) {
			enumerate(inst, &np, NULL);
			if (np > 16) np = 16;
			enumerate(inst, &np, pds);
		}
		int bestScore = -1;
		VkPhysicalDeviceProperties best = {0};
		VkPhysicalDevice bestPd = VK_NULL_HANDLE;
		uint32_t newest = 0;
		for (uint32_t i = 0; i < np; i++) {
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
				bestPd = pds[i];
			}
		}
		if (bestScore >= 0 && best.deviceType != VK_PHYSICAL_DEVICE_TYPE_CPU && !strcmp(getprogname(), "WindowServer") &&
		    !gpuAnswers(gipa, inst, bestPd)) {
			noAnswer = YES;
			snprintf(reason, sizeof reason, "Vulkan device %s did not do a small job", best.deviceName);
			return;
		}
		if (destroy) destroy(inst, NULL);
		if (bestScore < 0) {
			// (a GPU with only Vulkan 1.2, such as Haswell's hasvk, is hardware but the layer needs 1.3)
			snprintf(reason, sizeof reason, "no Vulkan 1.3 device (%u devices, newest Vulkan %u.%u)", np, VK_API_VERSION_MAJOR(newest),
			         VK_API_VERSION_MINOR(newest));
			return;
		}
		hw = best.deviceType != VK_PHYSICAL_DEVICE_TYPE_CPU;
		snprintf(reason, sizeof reason, "%s Vulkan device %s", hw ? "hardware" : "CPU", best.deviceName);
	});
	*why = reason;
	return hw;
}

// On a CPU device (or none the layer can use: no Vulkan package, no Vulkan 1.3 device) the kernel's default (Metal and display pipes on wherever the GPU has a 3D side) is wrong, and only
// this side can tell: a WindowServer turned away while the pipes are there never draws. WindowServer (or root) asks
// AnathemaVirtGPU to turn both off for the rest of the boot (ANVGPU_METAL_CPU), and other processes no longer load
// this bundle at all. CoreDisplay opens the display pipes before it asks for a Metal device, so the WindowServer that
// finds the CPU device already holds pipes and would stay black: it exits once, right after the kernel turned them
// off (never when they already were, so it cannot loop), and launchd starts a WindowServer that finds no pipes and no
// plugin and composites in software exactly as with anametal=0.
static void turnOffOnCPU(const char *found)
{
	if (getuid() != 0 && getuid() != 88)
		return;
	io_service_t s = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AnathemaVirtGPU"));
	const BOOL card = !s; // an NVIDIA card with the desktop on it: NVClean has the same call
	if (card) s = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("NVCleanGPU"));
	if (!s)
		return;
	// on such a card a program can be without a device while the desktop is well: its jobs had to be ended, or the limits are used up
	if (card && strcmp(getprogname(), "WindowServer")) {
		IOObjectRelease(s);
		return;
	}
	io_connect_t c = 0;
	uint64_t now = 0;
	const uint64_t why = noAnswer ? AGPU_METAL_NO_ANSWER : AGPU_METAL_NO_DEVICE;
	kern_return_t kr = IOServiceOpen(s, mach_task_self(), card ? AGPU_CLIENT_TYPE : 0, &c);
	IOObjectRelease(s);
	if (kr == KERN_SUCCESS) {
		uint32_t n = 1;
		uint64_t ask = AGPU_PARAM_ABI_VERSION, abi = 0;
		if (card) {
			kr = IOConnectCallScalarMethod(c, AGPU_GETPARAM, &ask, 1, &abi, &n);
			if (kr == KERN_SUCCESS && (abi >> 16 != AGPU_ABI_MAJOR || (abi & 0xffff) < 5)) // 1.5: AGPU_METAL_OFF
				kr = kIOReturnUnsupported;
			n = 1;
		}
		if (kr == KERN_SUCCESS)
			kr = card ? IOConnectCallScalarMethod(c, AGPU_METAL_OFF, &why, 1, &now, &n)
		          : IOConnectCallScalarMethod(c, 22 /* ANVGPU_METAL_CPU */, NULL, 0, &now, &n);
		IOServiceClose(c);
	}
	os_log(gateLog(), "%{public}s: Metal and display pipes turned off for this boot (%{public}s: 0x%x, now %llu)", found,
	       getprogname(), kr, now);
	if (kr == KERN_SUCCESS && now == 1 && !strcmp(getprogname(), "WindowServer")) {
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
			static char line[260];
			const char *vk = "";
			BOOL hw = vulkanHardware(&vk);
			snprintf(line, sizeof line, "default mode, %s%s", vk, hw ? "" : ": turned away (anametal=1 or 2 to use it anyway)");
			*why = line;
			if (!hw) turnOffOnCPU(vk);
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
	const char *why = "";
	if (!optedIn(&why)) {
		os_log(gateLog(), "no Metal device for %{public}s: %{public}s", getprogname(), why);
		return nil;
	}
	NSBundle *me = [NSBundle bundleForClass:[AnathemaMetalDevice class]];
	NSString *lib = [me.bundlePath stringByAppendingPathComponent:@"Contents/Frameworks/libanametal.dylib"];
	if (!dlopen(lib.fileSystemRepresentation, RTLD_NOW | RTLD_LOCAL)) {
		os_log_error(gateLog(), "libanametal: %{public}s", dlerror());
		return nil;
	}
	Class impl = NSClassFromString(@"AnaDevice");
	if (!impl)
		return nil;
	os_log(gateLog(), "Metal device for %{public}s (%{public}s)", getprogname(), why);
	return [impl allocWithZone:zone];
}
@end
