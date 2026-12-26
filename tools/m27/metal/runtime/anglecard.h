// WebGL on NVIDIA. WebKit draws it through ANGLE, and ANGLE makes no context at all on a Metal device of an NVIDIA card
// (DisplayMtl::initialize, feature disableMetalOnNvidia: there has been no driver of Apple's for one in years), so every page got
// a lost context. It looks the card up itself, by the device's registry ID: the "vendor-id" of what is above the accelerator, else by the device's name.
// This driver is not the one ANGLE means. So where the card is NVIDIA's, that one question gets no registry ID (0), ANGLE finds no
// vendor and treats the device as one it doesn't know, as on virtio-gpu. Everybody else, and ANGLE when it looks for the device of
// a display, gets the true one, and the registry goes on saying whose card it is.
//
// Chromium has ANGLE linked into its framework (Chrome, Edge, Brave, Electron), next to other code that asks for the registry ID and must
// get it: Dawn, and Chromium's own list of cards. The caller can't be told apart there, so everybody gets the true ID, and ANGLE is told by its
// own variable to leave the refusal out (ApplyFeatureOverrides). It reads that right after it asked, in the same function. Told only when the
// file that asks has the refusal's name in it, that is, ANGLE itself; no other code reads the variable.
#pragma once
#include <stddef.h>
#include <stdint.h>
#include <string>
#include <string.h>

#define ANA_ANGLE_REFUSAL "disableMetalOnNvidia"
#define ANA_ANGLE_OFF "ANGLE_FEATURE_OVERRIDES_DISABLED"

// image, function: of the code that asks for the registry ID, as dladdr says (function may be missing)
static inline bool anaAngleAsksForVendor(uint32_t cardVendor, const char *image, const char *function)
{
	if (cardVendor != 0x10de || !image) return false;
	const char *file = strrchr(image, '/');
	if (strncmp(file ? file + 1 : image, "libANGLE", 8)) return false;
	return !function || !strstr(function, "getMetalDeviceMatchingAttribute");
}

// may this file carry an ANGLE of its own? Apple's files don't (Safari's is the one above), so they aren't searched
static inline bool anaMayCarryAngle(uint32_t cardVendor, const char *image)
{
	if (cardVendor != 0x10de || !image) return false;
	return !strncmp(image, "/System/Volumes/Data/", 21) || (strncmp(image, "/System/", 8) && strncmp(image, "/usr/lib/", 9));
}

// strings: the file's constant strings (__TEXT,__cstring); the name must stand there as a whole string
static inline bool anaCarriesAngle(const char *strings, size_t size)
{
	static const char name[] = ANA_ANGLE_REFUSAL; // its closing 0 counts
	for (const char *p = strings, *end = strings + size; p && p < end; p++) {
		p = (const char *)memmem(p, (size_t)(end - p), name, sizeof name);
		if (!p) return false;
		if (p == strings || !p[-1]) return true;
	}
	return false;
}

// what the variable must say: what it says now (may be missing) and the refusal; empty: it's in there already
static inline std::string anaAngleOff(const char *now)
{
	std::string v = now ? now : "";
	if ((":" + v + ":").find(":" ANA_ANGLE_REFUSAL ":") != std::string::npos) return "";
	return v.empty() ? ANA_ANGLE_REFUSAL : v + ":" ANA_ANGLE_REFUSAL;
}
