// The smallest IOKit driver: matches IOResources at boot and logs from start().
#include <IOKit/IOService.h>
#include <IOKit/IOLib.h>
#include <libkern/c++/OSString.h>

class AnathemaHello : public IOService {
	OSDeclareDefaultStructors(AnathemaHello)
public:
	bool start(IOService *provider) override;
};

OSDefineMetaClassAndStructors(AnathemaHello, IOService)

bool AnathemaHello::start(IOService *provider)
{
	if (!IOService::start(provider))
		return false;
	OSString *greeting = OSString::withCString("hello from a kext built on linux");
	setProperty("AnathemaHello", greeting);
	OSSafeReleaseNULL(greeting);
	IOLog("AnathemaHello: start on %s, class %s (super %s), %u bytes\n", provider->getName(), getMetaClass()->getClassName(),
	      getMetaClass()->getSuperClass()->getClassName(), getMetaClass()->getClassSize());
	registerService();
	return true;
}
