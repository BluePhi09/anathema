// A virtual SMC for PCs that have none: registers as an AppleSMC and answers a few status keys from a table, so
// the kexts and daemons that wait for an SMC find one. Everything else, OSK0/OSK1 included, is kSMCKeyNotFound.
#include <IOKit/IOLib.h>
#include <IOKit/IOWorkLoop.h>
#include <IOKit/IOCommandGate.h>
#include "AppleSMCFamily.h"
#include "AnathemaPower.h"
#include "acpica.h"

static_assert(sizeof(AppleSMC) == 0x2f8, "AppleSMC instance size");
static_assert(sizeof(SMCKeyInfoData) == 12, "SMCKeyInfoData size");

enum : SMCResult {
	kSMCSuccess = 0x00,
	kSMCKeyNotFound = 0x84,
	kSMCKeyNotWritable = 0x86,
	kSMCKeySizeMismatch = 0x87,
	kSMCBadArgumentError = 0x89,
	kSMCKeyIndexRangeError = 0xb8,
};

static constexpr UInt32 fourcc(const char (&s)[5])
{
	return UInt32(UInt8(s[0])) << 24 | UInt32(UInt8(s[1])) << 16 | UInt32(UInt8(s[2])) << 8 | UInt8(s[3]);
}

struct Key {
	UInt32 key, type;
	UInt8 size;
	UInt8 data[6];
};

// sorted by key, as a real SMC enumerates them; values are big-endian like a real SMC's. AC-N stays 0 whatever the
// power state: a non-zero count sends AppleUSBHostResourcesTypeC after USB-C port controller keys.
#define ANATHEMA_KEYS \
	{fourcc("#KEY"), fourcc("ui32"), 4, {0, 0, 0, 17}}, \
	{fourcc("$Num"), fourcc("ui8 "), 1, {1}}, \
	{fourcc("AC-N"), fourcc("ui8 "), 1, {0}}, \
	{fourcc("AC-W"), fourcc("si8 "), 1, {1}}, \
	{fourcc("ACIN"), fourcc("flag"), 1, {1}}, \
	{fourcc("B0AC"), fourcc("si16"), 2, {}}, \
	{fourcc("B0AV"), fourcc("ui16"), 2, {}}, \
	{fourcc("B0CT"), fourcc("ui16"), 2, {}}, \
	{fourcc("B0FC"), fourcc("ui16"), 2, {}}, \
	{fourcc("B0RM"), fourcc("ui16"), 2, {}}, \
	{fourcc("BATP"), fourcc("flag"), 1, {0}}, \
	{fourcc("BBIN"), fourcc("flag"), 1, {0}}, \
	{fourcc("BNum"), fourcc("ui8 "), 1, {0}}, \
	{fourcc("BRSC"), fourcc("ui16"), 2, {}}, \
	{fourcc("MSLD"), fourcc("ui8 "), 1, {0}}, \
	{fourcc("REV "), fourcc("rev "), 6, {0x02, 0x00, 0x0f, 0x00, 0x00, 0x01}}, \
	{fourcc("RGEN"), fourcc("ui8 "), 1, {2}},
// the constant copy is for the checks below; AnathemaBattery writes the power keys of the other
static constexpr Key defaults[] = {ANATHEMA_KEYS};
static Key keys[] = {ANATHEMA_KEYS};
static constexpr UInt32 keyCount = sizeof(defaults) / sizeof(defaults[0]);
static_assert(keyCount == 17 && defaults[0].data[3] == keyCount, "#KEY holds the key count");

static constexpr bool sorted()
{
	for (UInt32 i = 1; i < keyCount; i++)
		if (defaults[i - 1].key >= defaults[i].key)
			return false;
	return true;
}
static_assert(sorted(), "keys must be sorted and unique");

static Key *findKey(UInt32 key)
{
	for (Key &k : keys)
		if (k.key == key)
			return &k;
	return nullptr;
}

// shortcut: no lock, each value is one or two bytes written with a single store while user clients read;
// a reader can see keys from two polls side by side. Take a lock when a key wider than two bytes becomes live.
static void put(UInt32 key, UInt16 value)
{
	Key *k = findKey(key);
	if (k->size == 1) {
		k->data[0] = UInt8(value);
	} else {
		value = __builtin_bswap16(value);
		memcpy(k->data, &value, 2);
	}
}

void anathemaSMCSetPower(const AnathemaPower &p)
{
	put(fourcc("AC-W"), p.external);
	put(fourcc("ACIN"), p.external);
	put(fourcc("B0AC"), UInt16(p.milliamps));
	put(fourcc("B0AV"), p.millivolts);
	put(fourcc("B0CT"), p.cycles);
	put(fourcc("B0FC"), p.fullCapacity);
	put(fourcc("B0RM"), p.remaining);
	put(fourcc("BATP"), p.installed && !p.external);
	put(fourcc("BBIN"), p.installed);
	put(fourcc("BNum"), p.installed);
	put(fourcc("BRSC"), p.percent);
}

class AnathemaSMC : public AppleSMC {
	OSDeclareDefaultStructors(AnathemaSMC)
public:
	IOService *probe(IOService *provider, SInt32 *score) override;
	bool start(IOService *provider) override;
	void stop(IOService *provider) override;

	SMCResult smcReadKeyWithSMC(UInt32 key, UInt8 smc, UInt64 size, void *data) override;
	SMCResult smcWriteKeyWithSMC(UInt32 key, UInt8 smc, UInt64 size, void *data) override;
	SMCResult smcGetKeyFromIndex(UInt32 index, UInt32 *key) override;
	SMCResult smcGetKeyInfo(UInt32 key, SMCKeyInfoData *info) override;
	SMCResult smcRegisterNotificationController(const OSSymbol *event, SMCNotificationCallback callback,
	                                            OSObject *target, unsigned long refcon, OSObject **token) override;
	SMCResult smcUnregisterNotificationController(OSObject *token) override;
	IOReturn smcHandleYPCEventAction(OSObject *owner, SMCParamStruct *in, SMCParamStruct *out, void *unused) override;

private:
	IOWorkLoop *&workLoop() { return *reinterpret_cast<IOWorkLoop **>(reinterpret_cast<char *>(this) + 0x88); }
	IOCommandGate *&commandGate() { return *reinterpret_cast<IOCommandGate **>(reinterpret_cast<char *>(this) + 0x90); }
};

OSDefineMetaClassAndStructors(AnathemaSMC, AppleSMC)

// IONameMatch APP0001 is how Apple's AppleSMC finds a real SMC (or QEMU's isa-applesmc). When AppleACPIPlatform
// publishes the ACPI resource we match, its namespace is loaded but the device nubs do not exist yet, so ask ACPICA.
static UInt32 noteDevice(void *, UInt32, void *found, void **)
{
	*static_cast<bool *>(found) = true;
	return 0;
}

static bool hasHardwareSMC()
{
	bool found = false;
	char hid[] = "APP0001";
	AcpiGetDevices(hid, noteDevice, &found, nullptr);
	return found;
}

IOService *AnathemaSMC::probe(IOService *provider, SInt32 *score)
{
	// IOKit offers IOResources again on every published resource, so this runs about twenty times per boot
	static bool told;
	if (hasHardwareSMC()) {
		if (!told)
			IOLog("AnathemaSMC: an APP0001 device is present, leaving it to AppleSMC\n");
		told = true;
		return nullptr;
	}
	return AppleSMCFamily::probe(provider, score);
}

// with -fapple-kext, Base::method() calls through Base's vtable: AppleSMC's would reach its hardware code
bool AnathemaSMC::start(IOService *provider)
{
	if (!AppleSMCFamily::start(provider))
		return false;
	// AppleSMCFamily::smcHandleYPCEvent runs the rare user client commands on this gate without a null check
	workLoop() = IOWorkLoop::workLoop();
	commandGate() = workLoop() ? IOCommandGate::commandGate(this) : nullptr;
	if (!commandGate() || workLoop()->addEventSource(commandGate()) != kIOReturnSuccess) {
		IOLog("AnathemaSMC: no work loop or command gate\n");
		AppleSMCFamily::stop(provider);
		OSSafeReleaseNULL(workLoop());
		return false;
	}
	setName("AppleSMC");
	setProperty("IOMode", "Virtual");
	smcPublishVersion();
	smcPublishGeneration();
	registerService();
	IOLog("AnathemaSMC: started, %u keys, OSK0/OSK1 not served\n", keyCount);
	return true;
}

void AnathemaSMC::stop(IOService *provider)
{
	// AppleSMCFamily::stop removes the gate from the work loop and releases it, but not the work loop
	AppleSMCFamily::stop(provider);
	commandGate() = nullptr;
	OSSafeReleaseNULL(workLoop());
}

SMCResult AnathemaSMC::smcReadKeyWithSMC(UInt32 key, UInt8 smc, UInt64 size, void *data)
{
	if (smc != 0 || !data)
		return kSMCBadArgumentError;
	const Key *k = findKey(key);
	if (!k)
		return kSMCKeyNotFound;
	if (size != k->size)
		return kSMCKeySizeMismatch;
	memcpy(data, k->data, k->size);
	return kSMCSuccess;
}

// nothing loaded with this SMC writes a key: the writers are AppleSMC's own start (MSSW), AppleSMCLMU,
// AppleSmartBatteryManager and the platform plugins, none of which run here
SMCResult AnathemaSMC::smcWriteKeyWithSMC(UInt32 key, UInt8 smc, UInt64 size, void *data)
{
	if (smc != 0 || !data)
		return kSMCBadArgumentError;
	return findKey(key) ? kSMCKeyNotWritable : kSMCKeyNotFound;
}

SMCResult AnathemaSMC::smcGetKeyFromIndex(UInt32 index, UInt32 *key)
{
	if (!key)
		return kSMCBadArgumentError;
	if (index >= keyCount)
		return kSMCKeyIndexRangeError;
	*key = keys[index].key;
	return kSMCSuccess;
}

SMCResult AnathemaSMC::smcGetKeyInfo(UInt32 key, SMCKeyInfoData *info)
{
	if (!info)
		return kSMCBadArgumentError;
	const Key *k = findKey(key);
	if (!k)
		return kSMCKeyNotFound;
	info->dataSize = k->size;
	info->dataType = k->type;
	info->dataAttributes = 0x80;
	return kSMCSuccess;
}

SMCResult AnathemaSMC::smcRegisterNotificationController(const OSSymbol *event, SMCNotificationCallback callback,
                                                         OSObject *target, unsigned long refcon, OSObject **token)
{
	return registerNotificationCallback(event, callback, target, refcon, token);
}

SMCResult AnathemaSMC::smcUnregisterNotificationController(OSObject *token)
{
	return unregisterNotificationCallback(token);
}

// user client commands AppleSMCFamily does not handle itself: get power limits (11), read status (14), read
// result (15) and variable command (16) answer zeros, which smcHandleYPCEvent already put in out
IOReturn AnathemaSMC::smcHandleYPCEventAction(OSObject *, SMCParamStruct *in, SMCParamStruct *, void *)
{
	UInt8 command = reinterpret_cast<const UInt8 *>(in)[0x2a];
	return command == 11 || (command >= 14 && command <= 16) ? kIOReturnSuccess : kIOReturnBadArgument;
}
