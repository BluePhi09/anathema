// Checks that a kext built on Linux can subclass a class another kext defines: AppleSMCFamily from AppleSMC.kext.
// Matches IOResources, logs what it inherited, calls into AppleSMC, and declines to start (it is not an SMC).
#include <IOKit/IOLib.h>
#include "AppleSMCFamily.h"

static_assert(sizeof(AppleSMCFamily) == 0xc0, "AppleSMCFamily instance size");

class AnathemaSMCProbe : public AppleSMCFamily {
	OSDeclareDefaultStructors(AnathemaSMCProbe)
public:
	bool start(IOService *provider) override;
	SMCResult smcReadKeyWithSMC(UInt32, UInt8, UInt64, void *) override { return 0x84; }
	SMCResult smcWriteKeyWithSMC(UInt32, UInt8, UInt64, void *) override { return 0x84; }
	SMCResult smcGetKeyFromIndex(UInt32, UInt32 *) override { return 0xb8; }
	SMCResult smcGetKeyInfo(UInt32, SMCKeyInfoData *) override { return 0x84; }
	SMCResult smcRegisterNotificationController(const OSSymbol *, SMCNotificationCallback, OSObject *, unsigned long,
	                                            OSObject **) override { return 0xcb; }
	SMCResult smcUnregisterNotificationController(OSObject *) override { return 0xcb; }
	IOReturn smcHandleYPCEventAction(OSObject *, SMCParamStruct *, SMCParamStruct *, void *) override { return kIOReturnUnsupported; }
};

OSDefineMetaClassAndStructors(AnathemaSMCProbe, AppleSMCFamily)

bool AnathemaSMCProbe::start(IOService *provider)
{
	const OSMetaClass *meta = getMetaClass();
	UInt32 key = smcMakeKey("OSK0");
	IOLog("AnathemaSMCProbe: class %s, super %s, super's super %s, %u bytes; is an AppleSMCFamily: %s; "
	      "smcMakeKey(\"OSK0\") = 0x%08x; handleIsOpen(null) = %d\n",
	      meta->getClassName(), meta->getSuperClass()->getClassName(), meta->getSuperClass()->getSuperClass()->getClassName(),
	      meta->getClassSize(), OSDynamicCast(AppleSMCFamily, this) ? "yes" : "no", key, handleIsOpen(nullptr));
	return false;
}
