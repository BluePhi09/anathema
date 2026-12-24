// anathema-displaylock: locks the screen when the display goes to sleep, a launch agent for the GPU desktop.
// WindowServer tells loginwindow about the display's sleep (kCGSDisplayWillSleep), except when it presents through
// IOPresentment: the display went dark there and came back unlocked. This listens to IODisplayWrangler
// and asks for the same lock as Apple menu > Lock Screen, after the delay set in System Settings > Lock Screen.
// clang -o anathema-displaylock displaylock.c -framework CoreFoundation -framework CoreGraphics -framework IOKit
#include <CoreGraphics/CoreGraphics.h>
#include <IOKit/IOKitLib.h>
#include <IOKit/IOMessage.h>
#include <dlfcn.h>
#include <stdio.h>
#include "lock_delay.h"

static io_service_t wrangler;
static CFRunLoopTimerRef timer;

static bool locked(void) {
	CFDictionaryRef s = CGSessionCopyCurrentDictionary();
	CFBooleanRef b = s ? CFDictionaryGetValue(s, CFSTR("CGSSessionScreenIsLocked")) : NULL;
	bool yes = b && CFBooleanGetValue(b);
	if (s) CFRelease(s);
	return yes;
}
static bool dark(void) {
	CFDictionaryRef pm = IORegistryEntryCreateCFProperty(wrangler, CFSTR("IOPowerManagement"), NULL, 0);
	int now = 4;
	CFNumberRef n = pm ? CFDictionaryGetValue(pm, CFSTR("CurrentPowerState")) : NULL;
	if (n) CFNumberGetValue(n, kCFNumberIntType, &now);
	if (pm) CFRelease(pm);
	return now < 4;
}
static void lock(CFRunLoopTimerRef t, void *info) {
	if (!dark() || locked()) return;
	void *login = dlopen("/System/Library/PrivateFrameworks/login.framework/login", RTLD_LAZY);
	int (*now)(void) = login ? (int (*)(void))dlsym(login, "SACLockScreenImmediate") : NULL;
	printf("lock: %d\n", now ? now() : -1);
	fflush(stdout);
}
static void changed(void *refcon, io_service_t service, natural_t type, void *argument) {
	if (type != kIOMessageDeviceWillPowerOff) return;
	char text[256] = "";
	FILE *f = popen("/usr/sbin/sysadminctl -screenLock status 2>&1", "r");
	if (f) { text[fread(text, 1, sizeof(text) - 1, f)] = 0; pclose(f); }
	int delay = lock_delay(text);
	// 2 s at least: loginwindow goes first where it is told
	if (delay >= 0) CFRunLoopTimerSetNextFireDate(timer, CFAbsoluteTimeGetCurrent() + (delay > 2 ? delay : 2));
}
int main(void) {
	IONotificationPortRef port = IONotificationPortCreate(MACH_PORT_NULL);
	io_object_t interest;
	wrangler = IOServiceGetMatchingService(MACH_PORT_NULL, IOServiceMatching("IODisplayWrangler"));
	if (!wrangler || IOServiceAddInterestNotification(port, wrangler, kIOGeneralInterest, changed, NULL, &interest)) return 1;
	timer = CFRunLoopTimerCreate(NULL, CFAbsoluteTimeGetCurrent() + 1e10, 1e10, 0, 0, lock, NULL);
	CFRunLoopAddTimer(CFRunLoopGetCurrent(), timer, kCFRunLoopDefaultMode);
	CFRunLoopAddSource(CFRunLoopGetCurrent(), IONotificationPortGetRunLoopSource(port), kCFRunLoopDefaultMode);
	CFRunLoopRun();
	return 0;
}
