// SPDX-License-Identifier: MIT
// anglecard.cpp: whom the layer tells what about an NVIDIA card (runtime/anglecard.h). Runs anywhere:
//   c++ -std=c++17 tests/anglecard.cpp -o /tmp/anglecard && /tmp/anglecard [FILE...]    FILE: does this program carry ANGLE's refusal? (a look at the whole file)
#include "../runtime/anglecard.h"
#include <stdio.h>
#include <stdlib.h>
#include <fstream>
#include <iterator>

static int bad;
#define IS(x) ((x) ? (void)0 : (void)(bad++, printf("FAIL line %d: %s\n", __LINE__, #x)))
template <size_t n> static bool in(const char (&s)[n]) { return anaCarriesAngle(s, n - 1); }

int main(int argc, char **argv)
{
	const char *chrome = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/1/Google Chrome Framework";
	const char *safari = "/System/Cryptexes/OS/System/Library/PrivateFrameworks/ANGLE.framework/libANGLE-shared.dylib";
	// Safari's ANGLE gets no ID; Chromium's file, with everything else in it, always the true one
	IS(anaAngleAsksForVendor(0x10de, safari, nullptr));
	IS(!anaAngleAsksForVendor(0x10de, chrome, nullptr));
	// which files are searched: on NVIDIA's cards, and not Apple's
	IS(anaMayCarryAngle(0x10de, chrome));
	IS(anaMayCarryAngle(0x10de, "/System/Volumes/Data/Applications/A.app/Contents/MacOS/A"));
	IS(!anaMayCarryAngle(0x10de, safari));
	IS(!anaMayCarryAngle(0x10de, "/System/Library/Frameworks/Metal.framework/Metal"));
	IS(!anaMayCarryAngle(0x10de, "/usr/lib/libobjc.A.dylib"));
	IS(!anaMayCarryAngle(0x10de, nullptr));
	for (uint32_t card : {0x1002u, 0x8086u, 0x1af4u, 0x106bu, 0u}) IS(!anaMayCarryAngle(card, chrome));
	// the name must stand there as a string of its own
	IS(in("a\0disableMetalOnNvidia\0b\0"));
	IS(in("disableMetalOnNvidia\0"));
	IS(in("xdisableMetalOnNvidia\0disableMetalOnNvidia\0"));
	IS(!in("a\0--disableMetalOnNvidia\0"));
	IS(!in("a\0disableMetalOnNvidiaCards\0"));
	IS(!in("a\0disableMetalOnNvidia")); // cut off at the end
	IS(!in("nothing\0here\0"));
	IS(!anaCarriesAngle(nullptr, 0));
	// what the user or the program had in the variable stays
	IS(anaAngleOff(nullptr) == "disableMetalOnNvidia");
	IS(anaAngleOff("") == "disableMetalOnNvidia");
	IS(anaAngleOff("hasEvents") == "hasEvents:disableMetalOnNvidia");
	IS(anaAngleOff("disableMetalOnNvidia").empty());
	IS(anaAngleOff("a:disableMetalOnNvidia:b").empty());
	IS(anaAngleOff("disableMetalOnNvidiaX") == "disableMetalOnNvidiaX:disableMetalOnNvidia");
	for (int i = 1; i < argc; i++) {
		std::ifstream f(argv[i], std::ios::binary);
		std::string s((std::istreambuf_iterator<char>(f)), {});
		printf("%s: %s\n", argv[i], anaCarriesAngle(s.data(), s.size()) ? "carries it" : "no");
	}
	printf("%s\n", bad ? "FAILED" : "OK");
	return bad != 0;
}
