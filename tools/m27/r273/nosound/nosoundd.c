// Shows the silent output (nosound.c) while macOS has no other one, and takes it away as soon as there is: a USB headset, a
// screen with sound, Bluetooth, AirPlay. Waits for coreaudiod's messages, never polls; it reads the list of devices, no sound.
#include "hal.h"

#define ADDR(sel, scope) &(const AudioObjectPropertyAddress){ sel, scope, kAudioObjectPropertyElementMain }
#define GLOB kAudioObjectPropertyScopeGlobal
#define OUTP kAudioObjectPropertyScopeOutput
enum { MAXDEV = 256 };

static dispatch_queue_t queue;
static int retries;

static UInt32 number(AudioObjectID o, UInt32 sel, UInt32 scope) {
	UInt32 v = 0, n = sizeof v;
	return AudioObjectGetPropertyData(o, ADDR(sel, scope), 0, NULL, &n, &v) ? 0 : v;
}

// 1 = ours, 2 = another output that macOS can play to, 0 = neither (inputs, and aggregates: programs build those out of the other devices, ours too)
static int kind(AudioObjectID o) {
	CFStringRef uid = NULL;
	UInt32 n = sizeof uid;
	if (!AudioObjectGetPropertyData(o, ADDR(kAudioDevicePropertyDeviceUID, GLOB), 0, NULL, &n, &uid) && uid) {
		int ours = CFEqual(uid, NOSOUND_DEVICE_UID);
		CFRelease(uid);
		if (ours) return 1;
	}
	UInt32 t = number(o, kAudioDevicePropertyTransportType, GLOB);
	if (t == kAudioDeviceTransportTypeAggregate || t == kAudioDeviceTransportTypeAutoAggregate) return 0;
	if (AudioObjectGetPropertyDataSize(o, ADDR(kAudioDevicePropertyStreams, OUTP), 0, NULL, &n) || !n) return 0;
	return number(o, kAudioDevicePropertyDeviceCanBeDefaultDevice, OUTP) ? 2 : 0;
}

static void look(void *delayed);
static void later(int ms, void *delayed) { dispatch_after_f(dispatch_time(0, ms * 1000000ll), queue, delayed, look); }

// delayed: a look at a second time. Ours goes only then, when macOS has moved what plays to the new output.
static void look(void *delayed) {
	AudioObjectID dev[MAXDEV], plug = 0;
	UInt32 n = sizeof dev, m = sizeof plug;
	CFStringRef id = NOSOUND_BUNDLE_ID;
	if (AudioObjectGetPropertyData(kAudioObjectSystemObject, ADDR(kAudioHardwarePropertyDevices, GLOB), 0, NULL, &n, dev) ||
		AudioObjectGetPropertyData(kAudioObjectSystemObject, ADDR(kAudioHardwarePropertyTranslateBundleIDToPlugIn, GLOB), sizeof id, &id, &m, &plug) || !plug) {
		if (retries++ < 30) later(2000, delayed);	// coreaudiod is starting
		return;
	}
	retries = 0;
	int ours = 0, others = 0;
	for (UInt32 i = 0; i < n / sizeof *dev; i++) {
		int k = kind(dev[i]);
		ours |= k == 1;
		others += k == 2;
	}
	if (ours == !others) return;
	if (others && !delayed) { later(1000, &queue); return; }
	CFStringRef want = others ? CFSTR("0") : CFSTR("1");
	OSStatus e = AudioObjectSetPropertyData(plug, ADDR(NOSOUND_SHOWN, GLOB), 0, NULL, sizeof want, &want);
	syslog(LOG_NOTICE, "silent output %s (%u other outputs), result %d", others ? "off" : "on", others, (int)e);
}

int main(void) {
	queue = dispatch_queue_create("nosound", NULL);
	AudioObjectPropertyListenerBlock changed = ^(UInt32 n, const AudioObjectPropertyAddress *a) {
		retries = 0;
		look(NULL);
		later(3000, &queue);	// a new device can get its streams a little later
	};
	AudioObjectAddPropertyListenerBlock(kAudioObjectSystemObject, ADDR(kAudioHardwarePropertyDevices, GLOB), queue, changed);
	AudioObjectAddPropertyListenerBlock(kAudioObjectSystemObject, ADDR(kAudioHardwarePropertyServiceRestarted, GLOB), queue, changed);
	later(3000, &queue);	// drivers that start with the PC come first
	dispatch_main();
}
