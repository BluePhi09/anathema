#include <mach/mach_types.h>
#include <mach/kmod.h>

extern void IOLog(const char *format, ...) __attribute__((format(printf, 1, 2)));

static kern_return_t kick_start(kmod_info_t *ki, void *data)
{
	IOLog("AnathemaVoodooInputKick: kmod start, %s %s\n", ki->name, ki->version);
	return KERN_SUCCESS;
}

static kern_return_t kick_stop(kmod_info_t *ki, void *data)
{
	return KERN_SUCCESS;
}

__attribute__((visibility("default"))) KMOD_EXPLICIT_DECL(com.anathema.kext.voodooinput-kick, "1.0.0", kick_start, kick_stop)
