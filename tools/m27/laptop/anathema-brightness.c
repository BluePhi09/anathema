/* anathema-brightness: brings the position of macOS's brightness slider to the panel.
 *
 * 27's corebrightnessd keeps the slider's value to itself on a PC: nothing in the registry changes, so AnathemaBacklight
 * (tools/m27/kext/AnathemaPlatform) never hears of it. DisplayServices tells any program of the session, so this one, a
 * LaunchAgent, passes it on (AnathemaBrightnessSlider, 0 to 1024).
 * With an argument, for a look: "get", or "set 0.5" (as if the slider was moved). */
#include <CoreGraphics/CoreGraphics.h>
#include <IOKit/IOKitLib.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

extern int DisplayServicesGetBrightness(CGDirectDisplayID, float *);
extern int DisplayServicesSetBrightness(CGDirectDisplayID, float);
extern int DisplayServicesRegisterForBrightnessChangeNotifications(CGDirectDisplayID, CGDirectDisplayID, CFNotificationCallback);

static io_service_t panel;
static int last = -1;

static CGDirectDisplayID builtin(void) {
    CGDirectDisplayID id[8];
    uint32_t n = 0;
    CGGetOnlineDisplayList(8, id, &n);
    for (uint32_t i = 0; i < n; i++)
        if (CGDisplayIsBuiltin(id[i])) return id[i];
    return 0;
}
static void bring(void) {
    CGDirectDisplayID d = builtin();
    float f = 0;
    if (!d || DisplayServicesGetBrightness(d, &f) || !(f >= 0 && f <= 1)) return;
    int v = (int)(f * 1024 + 0.5f);
    if (v == last) return;
    CFNumberRef n = CFNumberCreate(0, kCFNumberIntType, &v);
    if (!IORegistryEntrySetCFProperty(panel, CFSTR("AnathemaBrightnessSlider"), n)) last = v;
    CFRelease(n);
}
static void changed(CFNotificationCenterRef c, void *o, CFStringRef name, const void *object, CFDictionaryRef info) { bring(); }
static void look(CFRunLoopTimerRef t, void *info) { bring(); }

int main(int argc, char **argv) {
    CGDirectDisplayID d = builtin();
    if (argc > 2 && !strcmp(argv[1], "set")) printf("set: %d\n", DisplayServicesSetBrightness(d, (float)atof(argv[2])));
    if (argc > 1) {
        float f = -1;
        int r = DisplayServicesGetBrightness(d, &f);
        printf("display %u: %d, %.3f\n", d, r, f);
        return r;
    }
    panel = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AnathemaBacklight"));
    if (!panel) { fprintf(stderr, "no AnathemaBacklight here\n"); return 0; }
    int r = d ? DisplayServicesRegisterForBrightnessChangeNotifications(d, d, changed) : -1;
    /* and a look now and then: a display that comes back is not told of */
    CFRunLoopTimerRef t = CFRunLoopTimerCreate(0, CFAbsoluteTimeGetCurrent(), r ? 0.2 : 2, 0, 0, look, 0);
    CFRunLoopAddTimer(CFRunLoopGetCurrent(), t, kCFRunLoopCommonModes);
    CFRunLoopRun();
    return 0;
}
