// The parts of CoreFoundation's and CoreAudio's public interface that nosound.c and nosoundd.c use, written out so that the
// build needs no SDK. On a Mac with one, `build.sh --sdk` compiles both files against Apple's headers too and compares.
#pragma once
#ifdef SDK
#include <CoreAudio/AudioHardware.h>
#include <CoreAudio/AudioServerPlugIn.h>
#include <dispatch/dispatch.h>
#include <mach/mach_time.h>
#include <pthread.h>
#include <syslog.h>
#include <unistd.h>
#else
typedef unsigned char UInt8, Boolean;
typedef unsigned int UInt32, AudioObjectID, AudioClassID, ULONG;
typedef int SInt32, OSStatus, HRESULT, pid_t;
typedef unsigned long long UInt64;
typedef double Float64;
typedef float Float32;
typedef unsigned long size_t, CFTypeID, CFOptionFlags;
typedef long CFIndex;
#define NULL ((void *)0)
#define true 1
#define false 0

typedef const void *CFTypeRef;
typedef const struct __CFAllocator *CFAllocatorRef;
typedef const struct __CFString *CFStringRef;
typedef const struct __CFUUID *CFUUIDRef;
typedef const struct __CFArray *CFArrayRef;
typedef const struct __CFDictionary *CFDictionaryRef;
typedef struct { UInt8 b[16]; } CFUUIDBytes;
#define CFSTR(s) ((CFStringRef)__builtin___CFStringMakeConstantString("" s ""))
#define kCFCompareEqualTo 0
CFTypeRef CFRetain(CFTypeRef);
void CFRelease(CFTypeRef);
Boolean CFEqual(CFTypeRef, CFTypeRef);
CFTypeID CFGetTypeID(CFTypeRef);
CFTypeID CFStringGetTypeID(void);
CFUUIDRef CFUUIDGetConstantUUIDWithBytes(CFAllocatorRef, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8, UInt8);
CFUUIDRef CFUUIDCreateFromUUIDBytes(CFAllocatorRef, CFUUIDBytes);

typedef CFUUIDBytes REFIID;
typedef void *LPVOID;
#define S_OK 0
#define E_NOINTERFACE ((HRESULT)0x80000004)
#define kAudioServerPlugInTypeUUID CFUUIDGetConstantUUIDWithBytes(NULL, 0x44, 0x3A, 0xBA, 0xB8, 0xE7, 0xB3, 0x49, 0x1A, 0xB9, 0x85, 0xBE, 0xB9, 0x18, 0x70, 0x30, 0xDB)
#define kAudioServerPlugInDriverInterfaceUUID CFUUIDGetConstantUUIDWithBytes(NULL, 0xEE, 0xA5, 0x77, 0x3D, 0xCC, 0x43, 0x49, 0xF1, 0x8E, 0x00, 0x8F, 0x96, 0xE7, 0xD2, 0x3B, 0x17)
#define IUnknownUUID CFUUIDGetConstantUUIDWithBytes(NULL, 0, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46)

typedef struct { UInt32 mSelector, mScope, mElement; } AudioObjectPropertyAddress;
typedef struct { Float64 mSampleRate; UInt32 mFormatID, mFormatFlags, mBytesPerPacket, mFramesPerPacket, mBytesPerFrame, mChannelsPerFrame, mBitsPerChannel, mReserved; } AudioStreamBasicDescription;
typedef struct { Float64 mMinimum, mMaximum; } AudioValueRange;
typedef struct { AudioStreamBasicDescription mFormat; AudioValueRange mSampleRateRange; } AudioStreamRangedDescription;
typedef struct { UInt32 mSelector, mPropertyDataType, mQualifierDataType; } AudioServerPlugInCustomPropertyInfo;
typedef struct { CFTypeRef mInputData; UInt32 mInputDataSize; void *mOutputData; UInt32 mOutputDataSize; } AudioValueTranslation;
typedef struct AudioServerPlugInClientInfo AudioServerPlugInClientInfo;
typedef struct AudioServerPlugInIOCycleInfo AudioServerPlugInIOCycleInfo;
typedef const struct AudioServerPlugInHostInterface *AudioServerPlugInHostRef;
struct AudioServerPlugInHostInterface {
	OSStatus (*PropertiesChanged)(AudioServerPlugInHostRef, AudioObjectID, UInt32, const AudioObjectPropertyAddress *);
	void *others[4];
};
typedef struct AudioServerPlugInDriverInterface AudioServerPlugInDriverInterface, **AudioServerPlugInDriverRef;
#define DRV AudioServerPlugInDriverRef
#define ADDR const AudioObjectPropertyAddress *
struct AudioServerPlugInDriverInterface {
	void *_reserved;
	HRESULT (*QueryInterface)(void *, REFIID, LPVOID *);
	ULONG (*AddRef)(void *);
	ULONG (*Release)(void *);
	OSStatus (*Initialize)(DRV, AudioServerPlugInHostRef);
	OSStatus (*CreateDevice)(DRV, CFDictionaryRef, const AudioServerPlugInClientInfo *, AudioObjectID *);
	OSStatus (*DestroyDevice)(DRV, AudioObjectID);
	OSStatus (*AddDeviceClient)(DRV, AudioObjectID, const AudioServerPlugInClientInfo *);
	OSStatus (*RemoveDeviceClient)(DRV, AudioObjectID, const AudioServerPlugInClientInfo *);
	OSStatus (*PerformDeviceConfigurationChange)(DRV, AudioObjectID, UInt64, void *);
	OSStatus (*AbortDeviceConfigurationChange)(DRV, AudioObjectID, UInt64, void *);
	Boolean (*HasProperty)(DRV, AudioObjectID, pid_t, ADDR);
	OSStatus (*IsPropertySettable)(DRV, AudioObjectID, pid_t, ADDR, Boolean *);
	OSStatus (*GetPropertyDataSize)(DRV, AudioObjectID, pid_t, ADDR, UInt32, const void *, UInt32 *);
	OSStatus (*GetPropertyData)(DRV, AudioObjectID, pid_t, ADDR, UInt32, const void *, UInt32, UInt32 *, void *);
	OSStatus (*SetPropertyData)(DRV, AudioObjectID, pid_t, ADDR, UInt32, const void *, UInt32, const void *);
	OSStatus (*StartIO)(DRV, AudioObjectID, UInt32);
	OSStatus (*StopIO)(DRV, AudioObjectID, UInt32);
	OSStatus (*GetZeroTimeStamp)(DRV, AudioObjectID, UInt32, Float64 *, UInt64 *, UInt64 *);
	OSStatus (*WillDoIOOperation)(DRV, AudioObjectID, UInt32, UInt32, Boolean *, Boolean *);
	OSStatus (*BeginIOOperation)(DRV, AudioObjectID, UInt32, UInt32, UInt32, const AudioServerPlugInIOCycleInfo *);
	OSStatus (*DoIOOperation)(DRV, AudioObjectID, AudioObjectID, UInt32, UInt32, UInt32, const AudioServerPlugInIOCycleInfo *, void *, void *);
	OSStatus (*EndIOOperation)(DRV, AudioObjectID, UInt32, UInt32, UInt32, const AudioServerPlugInIOCycleInfo *);
};
#undef DRV
#undef ADDR

enum {
	kAudioObjectSystemObject = 1, kAudioObjectPlugInObject = 1, kAudioObjectUnknown = 0,
	kAudioObjectPropertyScopeGlobal = 'glob', kAudioObjectPropertyScopeOutput = 'outp', kAudioObjectPropertyScopeInput = 'inpt', kAudioObjectPropertyElementMain = 0,
	kAudioObjectClassID = 'aobj', kAudioPlugInClassID = 'aplg', kAudioDeviceClassID = 'adev', kAudioStreamClassID = 'astr',
	kAudioObjectPropertyBaseClass = 'bcls', kAudioObjectPropertyClass = 'clas', kAudioObjectPropertyOwner = 'stdv', kAudioObjectPropertyName = 'lnam',
	kAudioObjectPropertyManufacturer = 'lmak', kAudioObjectPropertyOwnedObjects = 'ownd', kAudioObjectPropertyControlList = 'ctrl', kAudioObjectPropertyCustomPropertyInfoList = 'cust',
	kAudioPlugInPropertyBundleID = 'piid', kAudioPlugInPropertyDeviceList = 'dev#', kAudioPlugInPropertyTranslateUIDToDevice = 'uidd', kAudioPlugInPropertyBoxList = 'box#', kAudioPlugInPropertyTranslateUIDToBox = 'uidb',
	kAudioPlugInPropertyResourceBundle = 'rsrc',
	kAudioDevicePropertyDeviceUID = 'uid ', kAudioDevicePropertyModelUID = 'muid', kAudioDevicePropertyTransportType = 'tran', kAudioDevicePropertyRelatedDevices = 'akin',
	kAudioDevicePropertyClockDomain = 'clkd', kAudioDevicePropertyDeviceIsAlive = 'livn', kAudioDevicePropertyDeviceIsRunning = 'goin', kAudioDevicePropertyDeviceCanBeDefaultDevice = 'dflt',
	kAudioDevicePropertyDeviceCanBeDefaultSystemDevice = 'sflt', kAudioDevicePropertyLatency = 'ltnc', kAudioDevicePropertyStreams = 'stm#', kAudioDevicePropertySafetyOffset = 'saft',
	kAudioDevicePropertyNominalSampleRate = 'nsrt', kAudioDevicePropertyAvailableNominalSampleRates = 'nsr#', kAudioDevicePropertyIsHidden = 'hidn', kAudioDevicePropertyPreferredChannelsForStereo = 'dch2',
	kAudioDevicePropertyZeroTimeStampPeriod = 'ring', kAudioDeviceTransportTypeVirtual = 'virt', kAudioDeviceTransportTypeAggregate = 'grup', kAudioDeviceTransportTypeAutoAggregate = 'fgrp',
	kAudioStreamPropertyIsActive = 'sact', kAudioStreamPropertyDirection = 'sdir', kAudioStreamPropertyTerminalType = 'term', kAudioStreamPropertyStartingChannel = 'schn', kAudioStreamPropertyLatency = 'ltnc',
	kAudioStreamPropertyVirtualFormat = 'sfmt', kAudioStreamPropertyAvailableVirtualFormats = 'sfma', kAudioStreamPropertyPhysicalFormat = 'pft ', kAudioStreamPropertyAvailablePhysicalFormats = 'pfta',
	kAudioStreamTerminalTypeSpeaker = 'spkr',
	kAudioHardwarePropertyDevices = 'dev#', kAudioHardwarePropertyTranslateBundleIDToPlugIn = 'bidp', kAudioHardwarePropertyServiceRestarted = 'srst',
	kAudioServerPlugInCustomPropertyDataTypeNone = 0, kAudioServerPlugInCustomPropertyDataTypeCFString = 'cfst', kAudioServerPlugInIOOperationWriteMix = 'rite',
	kAudioFormatLinearPCM = 'lpcm', kAudioFormatFlagIsFloat = 1, kAudioFormatFlagIsPacked = 8,
	kAudioHardwareNoError = 0, kAudioHardwareUnspecifiedError = 'what', kAudioHardwareUnknownPropertyError = 'who?', kAudioHardwareBadPropertySizeError = '!siz', kAudioHardwareIllegalOperationError = 'nope',
	kAudioHardwareBadObjectError = '!obj',
};
OSStatus AudioObjectGetPropertyDataSize(AudioObjectID, const AudioObjectPropertyAddress *, UInt32, const void *, UInt32 *);
OSStatus AudioObjectGetPropertyData(AudioObjectID, const AudioObjectPropertyAddress *, UInt32, const void *, UInt32 *, void *);
OSStatus AudioObjectSetPropertyData(AudioObjectID, const AudioObjectPropertyAddress *, UInt32, const void *, UInt32, const void *);

typedef struct dispatch_queue_s *dispatch_queue_t;
#ifdef __BLOCKS__
typedef void (^AudioObjectPropertyListenerBlock)(UInt32, const AudioObjectPropertyAddress *);
OSStatus AudioObjectAddPropertyListenerBlock(AudioObjectID, const AudioObjectPropertyAddress *, dispatch_queue_t, AudioObjectPropertyListenerBlock);
#endif
dispatch_queue_t dispatch_get_global_queue(long, unsigned long);
dispatch_queue_t dispatch_queue_create(const char *, void *);
void dispatch_async_f(dispatch_queue_t, void *, void (*)(void *));
void dispatch_after_f(UInt64, dispatch_queue_t, void *, void (*)(void *));
UInt64 dispatch_time(UInt64, long long);
void dispatch_main(void) __attribute__((noreturn));
typedef struct { UInt32 numer, denom; } mach_timebase_info_data_t;
int mach_timebase_info(mach_timebase_info_data_t *);
UInt64 mach_absolute_time(void);
void syslog(int, const char *, ...);
#define LOG_NOTICE 5
#endif

#define NOSOUND_BUNDLE_ID CFSTR("net.summyt.anathema.nosound")
#define NOSOUND_DEVICE_UID CFSTR("net.summyt.anathema.nosound.device")
#define NOSOUND_SHOWN 'show'	// custom property of the plug-in: "1" = the device is there, "0" = it isn't
