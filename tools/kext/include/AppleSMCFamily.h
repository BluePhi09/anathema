// Stand-in for AppleSMC.kext's AppleSMCFamily, which has no public header. Taken from the Tahoe (25G342) x86_64
// AppleSMC: instance size 0xc0 (its MetaClass constructor), the exported symbols, and the order of its vtable
// (tools/kext/vtcheck.py compares a subclass's vtable against it slot by slot). Return types are not in the
// mangled names and are assumed. The pure virtual slots have no symbol in AppleSMCFamily; their names and
// signatures are AppleSMC's overrides (smcHandleYPCEventStatic calls slot 287 as (this, owner, in, out, 0)).
#pragma once
#include <IOKit/IOService.h>

struct SMCVersion;
struct SMCParamStruct;
struct SMCKeyInfoData {
	UInt32 dataSize;
	UInt32 dataType;
	UInt8 dataAttributes;
};
typedef UInt8 SMCResult;
typedef int (*SMCNotificationCallback)(OSObject *target, const OSSymbol *event, OSObject *sender, unsigned long refcon);

// Apple's vtable is exported, but seven of the methods in it are not: those are forwarded through its slots.
extern void *const anathemaAppleSMCFamilyVTable[] __asm("__ZTV14AppleSMCFamily");
template <typename F> static inline F anathemaAppleSMCFamilySlot(unsigned slot)
{
	return reinterpret_cast<F>(anathemaAppleSMCFamilyVTable[2 + slot]);
}

class AppleSMCFamily : public IOService {
	OSDeclareAbstractStructors(AppleSMCFamily)
public:
	// IOService slots AppleSMCFamily overrides (73, 184, 185, 189-191)
	bool init(OSDictionary *properties = nullptr) override;
	bool start(IOService *provider) override;
	void stop(IOService *provider) override;
	bool handleOpen(IOService *forClient, IOOptionBits options, void *arg) override;
	void handleClose(IOService *forClient, IOOptionBits options) override;
	bool handleIsOpen(const IOService *forClient) const override;

	// slots 266-297
	virtual IOReturn smcReadKey(UInt32 key, UInt64 size, void *data);
	virtual IOReturn smcReadPKey(UInt32 key, UInt64 size, void *data, UInt64 psize, void *pdata);
	virtual IOReturn smcReadKeyHostEndian(UInt32 key, UInt64 size, void *data);
	virtual IOReturn smcWriteKey(UInt32 key, UInt64 size, void *data);
	virtual IOReturn smcWriteKeyHostEndian(UInt32 key, UInt64 size, void *data);
	virtual SMCResult smcReadKeyWithSMC(UInt32 key, UInt8 smc, UInt64 size, void *data) = 0;
	virtual IOReturn smcReadPKeyWithSMC(UInt32 key, UInt8 smc, UInt64 size, void *data, UInt64 psize, void *pdata)
	{
		return anathemaAppleSMCFamilySlot<IOReturn (*)(AppleSMCFamily *, UInt32, UInt8, UInt64, void *, UInt64, void *)>(272)(this, key, smc, size, data, psize, pdata);
	}
	virtual SMCResult smcWriteKeyWithSMC(UInt32 key, UInt8 smc, UInt64 size, void *data) = 0;
	virtual IOReturn smcGetKeyCount(UInt32 *count);
	virtual SMCResult smcGetKeyFromIndex(UInt32 index, UInt32 *key) = 0;
	virtual SMCResult smcGetKeyInfo(UInt32 key, SMCKeyInfoData *info) = 0;
	virtual SMCResult smcRegisterNotificationController(const OSSymbol *event, SMCNotificationCallback callback,
	                                                    OSObject *target, unsigned long refcon, OSObject **token) = 0;
	virtual SMCResult smcUnregisterNotificationController(OSObject *token) = 0;
	virtual IOReturn smcGetVers(SMCVersion *version);
	virtual IOReturn smcGetVersWithSMC(UInt8 smc, SMCVersion *version);
	virtual IOReturn smcHandleYPCEvent(SMCParamStruct *in, SMCParamStruct *out, UInt32 selector, UInt64 *outSize);
	virtual OSObject *copyProperty(const char *key);
	virtual IOReturn changePowerState(unsigned long state, void *arg)
	{
		return anathemaAppleSMCFamilySlot<IOReturn (*)(AppleSMCFamily *, unsigned long, void *)>(283)(this, state, arg);
	}
	virtual void _RESERVEDAppleSMCFamily10();
	virtual IOReturn sensorHubDirectWriteSensorExchKey(UInt32 key, void *data)
	{
		return anathemaAppleSMCFamilySlot<IOReturn (*)(AppleSMCFamily *, UInt32, void *)>(285)(this, key, data);
	}
	virtual IOReturn smcPublishVersion();
	virtual IOReturn smcHandleYPCEventAction(OSObject *owner, SMCParamStruct *in, SMCParamStruct *out, void *unused) = 0;
	virtual IOReturn smcTryReadKeyWithSMC(UInt32 key, UInt8 smc, UInt64 size, void *data)
	{
		return anathemaAppleSMCFamilySlot<IOReturn (*)(AppleSMCFamily *, UInt32, UInt8, UInt64, void *)>(288)(this, key, smc, size, data);
	}
	virtual IOReturn smcTryReadPKeyWithSMC(UInt32 key, UInt8 smc, UInt64 size, void *data, UInt64 psize, void *pdata)
	{
		return anathemaAppleSMCFamilySlot<IOReturn (*)(AppleSMCFamily *, UInt32, UInt8, UInt64, void *, UInt64, void *)>(289)(this, key, smc, size, data, psize, pdata);
	}
	virtual IOReturn smcTryWriteKeyWithSMC(UInt32 key, UInt8 smc, UInt64 size, void *data)
	{
		return anathemaAppleSMCFamilySlot<IOReturn (*)(AppleSMCFamily *, UInt32, UInt8, UInt64, void *)>(290)(this, key, smc, size, data);
	}
	virtual IOReturn smcTryGetKeyInfo(UInt32 key, SMCKeyInfoData *info)
	{
		return anathemaAppleSMCFamilySlot<IOReturn (*)(AppleSMCFamily *, UInt32, SMCKeyInfoData *)>(291)(this, key, info);
	}
	virtual void _RESERVEDAppleSMCFamily4();
	virtual void _RESERVEDAppleSMCFamily5();
	virtual void _RESERVEDAppleSMCFamily6();
	virtual void _RESERVEDAppleSMCFamily7();
	virtual void _RESERVEDAppleSMCFamily8();
	virtual void _RESERVEDAppleSMCFamily9();

	// not virtual
	UInt32 smcMakeKey(const char *name);
	void smcPublishGeneration();
	SMCResult registerNotificationCallback(const OSSymbol *event, SMCNotificationCallback callback, OSObject *target,
	                                       unsigned long refcon, OSObject **token);
	SMCResult unregisterNotificationCallback(OSObject *token);

	using IORegistryEntry::copyProperty;

private:
	UInt8 anathemaFamilyFields[0xc0 - 0x88];
};

// AppleSMC.kext's concrete class: instance size 0x2f8, no virtual slots of its own. Declared without its overrides,
// so a subclass's vtable takes AppleSMCFamily's methods (and IOService's for setProperties, callPlatformFunction,
// message and setPowerState) and never reaches AppleSMC's hardware code; only its metaclass sits in the chain,
// which is what serviceMatching("AppleSMC") checks. Its constructor and destructor only call AppleSMCFamily's.
class AppleSMC : public AppleSMCFamily {
	OSDeclareAbstractStructors(AppleSMC)
private:
	UInt8 anathemaAppleSMCFields[0x2f8 - 0xc0];
};
