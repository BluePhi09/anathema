// An audio output that makes no sound, for PCs whose sound chip has no driver.
//
// Programs expect a Mac to have an output device; no real Mac lacks one. Without any, macOS 27.3's own Podcasts crashes at
// Play (AudioToolbox, on a genuine Mac VM without a sound device too), and Web Audio's clock stands still, so that web games
// wait for ever. This is an audio plug-in for coreaudiod, as makers of virtual sound cards ship them: no kernel code, no
// entitlement. It has one stereo device, which takes the samples at the right speed and drops them. Its name says why it's
// quiet, and it has no volume control.
//
// The device isn't there until nosoundd asks for it, and nosoundd does so only while there is no other output (a plug-in
// can't ask coreaudiod which devices there are). Without nosoundd everything is as if this weren't installed.
#include "hal.h"

enum { PLUGIN = kAudioObjectPlugInObject, DEVICE = 2, STREAM = 3, RATE = 48000, PERIOD = 16384 };

static AudioServerPlugInHostRef host;
static _Atomic int shown, running, refs = 1;
static _Atomic UInt64 anchor;	// mach time of sample 0
static mach_timebase_info_data_t tb = { 1, 1 };
static AudioServerPlugInDriverInterface iface, *ifacep = &iface;

static HRESULT query(void *d, REFIID id, LPVOID *out) {
	CFUUIDRef u = CFUUIDCreateFromUUIDBytes(NULL, id);
	Boolean ok = u && (CFEqual(u, IUnknownUUID) || CFEqual(u, kAudioServerPlugInDriverInterfaceUUID));
	if (u) CFRelease(u);
	if (out) *out = ok ? &ifacep : NULL;
	if (ok) refs++;
	return ok ? S_OK : E_NOINTERFACE;
}
static ULONG add_ref(void *d) { return ++refs; }
static ULONG release(void *d) { return refs > 1 ? --refs : 1; }	// static, never freed

static OSStatus initialize(AudioServerPlugInDriverRef d, AudioServerPlugInHostRef h) {
	host = h;
	mach_timebase_info(&tb);
	return 0;
}
static OSStatus create_device(AudioServerPlugInDriverRef d, CFDictionaryRef desc, const AudioServerPlugInClientInfo *c, AudioObjectID *out) { return kAudioHardwareIllegalOperationError; }
static OSStatus destroy_device(AudioServerPlugInDriverRef d, AudioObjectID o) { return kAudioHardwareIllegalOperationError; }
static OSStatus client(AudioServerPlugInDriverRef d, AudioObjectID o, const AudioServerPlugInClientInfo *c) { return o == DEVICE ? 0 : kAudioHardwareBadObjectError; }
static OSStatus config_change(AudioServerPlugInDriverRef d, AudioObjectID o, UInt64 action, void *info) { return 0; }

// One place knows every property: the value goes to `out` (room for the longest), its length is returned, -1 = no such property.
typedef union { UInt32 u[4]; AudioObjectID id[2]; Float64 f; CFStringRef s; AudioValueRange r; AudioStreamBasicDescription fmt; AudioStreamRangedDescription rf; AudioServerPlugInCustomPropertyInfo ci; } Value;
#define U32(x) (v->u[0] = (x), 4)
#define STR(x) (v->s = (x), (int)sizeof(CFStringRef))
static int value(AudioObjectID o, const AudioObjectPropertyAddress *a, UInt32 qsize, const void *q, Value *v) {
	const int out = a->mScope != kAudioObjectPropertyScopeInput;
	const AudioStreamBasicDescription fmt = { RATE, kAudioFormatLinearPCM, kAudioFormatFlagIsFloat | kAudioFormatFlagIsPacked, 8, 1, 8, 2, 32, 0 };
	if (o == PLUGIN) switch (a->mSelector) {
	case kAudioObjectPropertyBaseClass: return U32(kAudioObjectClassID);
	case kAudioObjectPropertyClass: return U32(kAudioPlugInClassID);
	case kAudioObjectPropertyOwner: return U32(kAudioObjectUnknown);
	case kAudioObjectPropertyManufacturer: return STR(CFSTR("Anathema"));
	case kAudioPlugInPropertyBundleID: return STR(NOSOUND_BUNDLE_ID);
	case kAudioPlugInPropertyResourceBundle: return STR(CFSTR(""));
	case kAudioObjectPropertyOwnedObjects:
	case kAudioPlugInPropertyDeviceList: v->id[0] = DEVICE; return shown ? 4 : 0;
	case kAudioPlugInPropertyBoxList: return 0;
	case kAudioPlugInPropertyTranslateUIDToBox: return U32(kAudioObjectUnknown);
	case kAudioPlugInPropertyTranslateUIDToDevice:
		return U32(shown && q && qsize == sizeof(CFStringRef) && *(CFStringRef *)q && CFEqual(*(CFStringRef *)q, NOSOUND_DEVICE_UID) ? DEVICE : kAudioObjectUnknown);
	case kAudioObjectPropertyCustomPropertyInfoList:
		v->ci = (AudioServerPlugInCustomPropertyInfo){ NOSOUND_SHOWN, kAudioServerPlugInCustomPropertyDataTypeCFString, kAudioServerPlugInCustomPropertyDataTypeNone };
		return sizeof v->ci;
	case NOSOUND_SHOWN: return STR(shown ? CFSTR("1") : CFSTR("0"));
	}
	if (o == DEVICE) switch (a->mSelector) {
	case kAudioObjectPropertyBaseClass: return U32(kAudioObjectClassID);
	case kAudioObjectPropertyClass: return U32(kAudioDeviceClassID);
	case kAudioObjectPropertyOwner: return U32(PLUGIN);
	case kAudioObjectPropertyName: return STR(CFSTR("No Sound (no audio driver)"));
	case kAudioObjectPropertyManufacturer: return STR(CFSTR("Anathema"));
	case kAudioDevicePropertyDeviceUID: return STR(NOSOUND_DEVICE_UID);
	case kAudioDevicePropertyModelUID: return STR(CFSTR("net.summyt.anathema.nosound.model"));
	case kAudioDevicePropertyTransportType: return U32(kAudioDeviceTransportTypeVirtual);
	case kAudioDevicePropertyRelatedDevices: return U32(DEVICE);
	case kAudioDevicePropertyClockDomain: return U32(0);
	case kAudioDevicePropertyDeviceIsAlive: return U32(1);
	case kAudioDevicePropertyDeviceIsRunning: return U32(running > 0);
	case kAudioDevicePropertyDeviceCanBeDefaultDevice:
	case kAudioDevicePropertyDeviceCanBeDefaultSystemDevice: return U32(out);
	case kAudioDevicePropertyLatency:
	case kAudioDevicePropertySafetyOffset:
	case kAudioDevicePropertyIsHidden: return U32(0);
	case kAudioObjectPropertyOwnedObjects:
	case kAudioDevicePropertyStreams: v->id[0] = STREAM; return out ? 4 : 0;
	case kAudioObjectPropertyControlList: return 0;
	case kAudioDevicePropertyNominalSampleRate: v->f = RATE; return sizeof v->f;
	case kAudioDevicePropertyAvailableNominalSampleRates: v->r = (AudioValueRange){ RATE, RATE }; return sizeof v->r;
	case kAudioDevicePropertyPreferredChannelsForStereo: v->u[0] = 1; v->u[1] = 2; return 8;
	case kAudioDevicePropertyZeroTimeStampPeriod: return U32(PERIOD);
	}
	if (o == STREAM) switch (a->mSelector) {
	case kAudioObjectPropertyBaseClass: return U32(kAudioObjectClassID);
	case kAudioObjectPropertyClass: return U32(kAudioStreamClassID);
	case kAudioObjectPropertyOwner: return U32(DEVICE);
	case kAudioObjectPropertyOwnedObjects: return 0;
	case kAudioStreamPropertyIsActive: return U32(1);
	case kAudioStreamPropertyDirection: return U32(0);	// output
	case kAudioStreamPropertyTerminalType: return U32(kAudioStreamTerminalTypeSpeaker);
	case kAudioStreamPropertyStartingChannel: return U32(1);
	case kAudioStreamPropertyLatency: return U32(0);
	case kAudioStreamPropertyVirtualFormat:
	case kAudioStreamPropertyPhysicalFormat: v->fmt = fmt; return sizeof v->fmt;
	case kAudioStreamPropertyAvailableVirtualFormats:
	case kAudioStreamPropertyAvailablePhysicalFormats: v->rf = (AudioStreamRangedDescription){ fmt, { RATE, RATE } }; return sizeof v->rf;
	}
	return -1;
}
static OSStatus missing(AudioObjectID o) { return o >= PLUGIN && o <= STREAM ? kAudioHardwareUnknownPropertyError : kAudioHardwareBadObjectError; }

static Boolean has_property(AudioServerPlugInDriverRef d, AudioObjectID o, pid_t pid, const AudioObjectPropertyAddress *a) {
	Value v;
	return value(o, a, 0, NULL, &v) >= 0;
}
static Boolean settable(AudioObjectID o, UInt32 sel) {
	return (o == PLUGIN && sel == NOSOUND_SHOWN) || (o == DEVICE && sel == kAudioDevicePropertyNominalSampleRate) ||
		(o == STREAM && (sel == kAudioStreamPropertyVirtualFormat || sel == kAudioStreamPropertyPhysicalFormat || sel == kAudioStreamPropertyIsActive));
}
static OSStatus is_settable(AudioServerPlugInDriverRef d, AudioObjectID o, pid_t pid, const AudioObjectPropertyAddress *a, Boolean *out) {
	if (!has_property(d, o, pid, a)) return missing(o);
	*out = settable(o, a->mSelector);
	return 0;
}
static OSStatus get_size(AudioServerPlugInDriverRef d, AudioObjectID o, pid_t pid, const AudioObjectPropertyAddress *a, UInt32 qs, const void *q, UInt32 *out) {
	Value v;
	int n = value(o, a, qs, q, &v);
	if (n < 0) return missing(o);
	*out = n;
	return 0;
}
static OSStatus get_data(AudioServerPlugInDriverRef d, AudioObjectID o, pid_t pid, const AudioObjectPropertyAddress *a, UInt32 qs, const void *q, UInt32 room, UInt32 *outn, void *out) {
	Value v;
	int n = value(o, a, qs, q, &v);
	if (n < 0) return missing(o);
	// lists may be cut to whole items; every list here has one item at most, so it is all or nothing
	if (room < (UInt32)n) {
		UInt32 sel = a->mSelector;
		if (sel != kAudioObjectPropertyOwnedObjects && sel != kAudioPlugInPropertyDeviceList && sel != kAudioDevicePropertyStreams && sel != kAudioDevicePropertyRelatedDevices &&
			sel != kAudioObjectPropertyCustomPropertyInfoList && sel != kAudioDevicePropertyAvailableNominalSampleRates && sel != kAudioStreamPropertyAvailableVirtualFormats && sel != kAudioStreamPropertyAvailablePhysicalFormats)
			return kAudioHardwareBadPropertySizeError;
		n = 0;
	}
	__builtin_memcpy(out, &v, n);
	*outn = n;
	return 0;
}

static void tell_device_list(void *unused) {
	const AudioObjectPropertyAddress a[2] = { { kAudioPlugInPropertyDeviceList, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain }, { kAudioObjectPropertyOwnedObjects, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain } };
	if (host) host->PropertiesChanged(host, PLUGIN, 2, a);
}
static OSStatus set_data(AudioServerPlugInDriverRef d, AudioObjectID o, pid_t pid, const AudioObjectPropertyAddress *a, UInt32 qs, const void *q, UInt32 n, const void *in) {
	if (!has_property(d, o, pid, a)) return missing(o);
	if (!settable(o, a->mSelector)) return kAudioHardwareIllegalOperationError;
	if (o != PLUGIN) {	// there is one rate and one format: setting those again is fine, others are refused
		Value v;
		if ((int)n != value(o, a, 0, NULL, &v)) return kAudioHardwareBadPropertySizeError;
		return __builtin_memcmp(in, &v, a->mSelector == kAudioStreamPropertyVirtualFormat || a->mSelector == kAudioStreamPropertyPhysicalFormat ? sizeof v.fmt - 4 : n) ? kAudioHardwareIllegalOperationError : 0;
	}
	CFStringRef s = n == sizeof s ? *(CFStringRef *)in : NULL;
	if (!s || CFGetTypeID(s) != CFStringGetTypeID()) return kAudioHardwareBadPropertySizeError;
	int want = CFEqual(s, CFSTR("1"));
	if (__c11_atomic_exchange(&shown, want, __ATOMIC_SEQ_CST) != want)	// not from inside coreaudiod's call: it asks us back at once
		dispatch_async_f(dispatch_get_global_queue(0, 0), NULL, tell_device_list);
	return 0;
}

static Float64 ticks_per_sample(void) { return 1e9 * tb.denom / tb.numer / RATE; }
static OSStatus start_io(AudioServerPlugInDriverRef d, AudioObjectID o, UInt32 c) {
	if (o != DEVICE) return kAudioHardwareBadObjectError;
	if (running++ == 0) anchor = mach_absolute_time();
	return 0;
}
static OSStatus stop_io(AudioServerPlugInDriverRef d, AudioObjectID o, UInt32 c) {
	if (o != DEVICE) return kAudioHardwareBadObjectError;
	if (running > 0) running--;
	return 0;
}
static OSStatus zero_time(AudioServerPlugInDriverRef d, AudioObjectID o, UInt32 c, Float64 *sample, UInt64 *hosttime, UInt64 *seed) {
	if (o != DEVICE) return kAudioHardwareBadObjectError;
	Float64 per = ticks_per_sample() * PERIOD;
	UInt64 n = (UInt64)((mach_absolute_time() - anchor) / per);
	*sample = (Float64)n * PERIOD;
	*hosttime = anchor + (UInt64)(n * per);
	*seed = 1;
	return 0;
}
static OSStatus will_do(AudioServerPlugInDriverRef d, AudioObjectID o, UInt32 c, UInt32 op, Boolean *will, Boolean *in_place) {
	if (will) *will = op == kAudioServerPlugInIOOperationWriteMix;
	if (in_place) *in_place = true;
	return 0;
}
static OSStatus begin_end(AudioServerPlugInDriverRef d, AudioObjectID o, UInt32 c, UInt32 op, UInt32 frames, const AudioServerPlugInIOCycleInfo *i) { return 0; }
static OSStatus do_io(AudioServerPlugInDriverRef d, AudioObjectID o, AudioObjectID s, UInt32 c, UInt32 op, UInt32 frames, const AudioServerPlugInIOCycleInfo *i, void *main, void *second) { return 0; }	// the samples end here

static AudioServerPlugInDriverInterface iface = {
	NULL, query, add_ref, release, initialize, create_device, destroy_device, client, client, config_change, config_change,
	has_property, is_settable, get_size, get_data, set_data, start_io, stop_io, zero_time, will_do, begin_end, do_io, begin_end,
};

// named in Info.plist (CFPlugInFactories)
__attribute__((visibility("default"))) void *AnathemaNoSoundCreate(CFAllocatorRef alloc, CFUUIDRef type) {
	return CFEqual(type, kAudioServerPlugInTypeUUID) ? &ifacep : NULL;
}
