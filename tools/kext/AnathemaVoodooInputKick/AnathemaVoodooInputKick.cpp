// VoodooI2CMultitouchEngine::start() calls registerService() before VoodooI2CNativeEngine::start() sets
// "VoodooInputSupported", so the async matching pass can miss VoodooInput's IOPropertyMatch personality and nothing
// matches again. This driver class-matches the engine, waits for the property and requests one more matching pass.
#include <IOKit/IOService.h>
#include <IOKit/IOLib.h>

class AnathemaVoodooInputKick : public IOService {
	OSDeclareDefaultStructors(AnathemaVoodooInputKick)
public:
	bool start(IOService *provider) override;
};

OSDefineMetaClassAndStructors(AnathemaVoodooInputKick, IOService)

bool AnathemaVoodooInputKick::start(IOService *provider)
{
	if (!IOService::start(provider))
		return false;
	int ms = 0;
	for (; ms < 2000 && !provider->getProperty("VoodooInputSupported"); ms += 10)
		IOSleep(10);
	// the instance stays attached, so this match category is satisfied and the extra pass does not start us again
	provider->registerService(); // again: starts another asynchronous matching pass on the engine
	IOLog("AnathemaVoodooInputKick: rematch %s after %d ms\n", provider->getName(), ms);
	return true;
}
