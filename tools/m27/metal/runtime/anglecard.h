// WebGL on NVIDIA. WebKit draws it through ANGLE, and ANGLE makes no context at all on a Metal device of an NVIDIA card
// (DisplayMtl::initialize, feature disableMetalOnNvidia: there has been no driver of Apple's for one in years), so every page got
// a lost context. It looks the card up itself, by the device's registry ID: the "vendor-id" of what is above the accelerator, else by the device's name.
// This driver is not the one ANGLE means. So where the card is NVIDIA's, that one question gets no registry ID (0), ANGLE finds no
// vendor and treats the device as one it doesn't know, as on virtio-gpu. Everybody else, and ANGLE when it looks for the device of
// a display, gets the true one, and the registry goes on saying whose card it is.
#pragma once
#include <stdint.h>
#include <string.h>

// image, function: of the code that asks for the registry ID, as dladdr says (function may be missing)
static inline bool anaAngleAsksForVendor(uint32_t cardVendor, const char *image, const char *function)
{
	if (cardVendor != 0x10de || !image) return false;
	const char *file = strrchr(image, '/');
	if (strncmp(file ? file + 1 : image, "libANGLE", 8)) return false;
	return !function || !strstr(function, "getMetalDeviceMatchingAttribute");
}
