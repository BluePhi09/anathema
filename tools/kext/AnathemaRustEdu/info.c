#include <mach/mach_types.h>
#include <mach/kmod.h>

extern void IOLog(const char *format, ...) __attribute__((format(printf, 1, 2)));

static kern_return_t edu_start(kmod_info_t *ki, void *data)
{
	IOLog("AnathemaRustEdu: kmod start, %s %s\n", ki->name, ki->version);
	return KERN_SUCCESS;
}

static kern_return_t edu_stop(kmod_info_t *ki, void *data)
{
	return KERN_SUCCESS;
}

__attribute__((visibility("default"))) KMOD_EXPLICIT_DECL(com.anathema.kext.rustedu, "1.0.0", edu_start, edu_stop)
