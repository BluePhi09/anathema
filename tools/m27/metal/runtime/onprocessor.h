// SPDX-License-Identifier: MIT
// On a PC without a graphics card of ours: who gets a Metal device drawn by the processor. C, for the gate and the host test
// (kext/AnathemaAccel/test.cpp).
#pragma once
#include <stdbool.h>
#include <string.h>

static inline bool anaListed(const char *const *list, const char *me)
{
	for (; *list; list++)
		if (!strcmp(me, *list)) return true;
	return false;
}

// Programs with a visible fault without a Metal device that work with this one. Everything else goes on without Metal there: it
// would only get slower. By the name of the program's file.
static const char *const kOnProcessor[] = {
	"Maps",    // no map
	"Weather", // crashes when it opens
	"Journal", // crashes at the first entry
	"Games",   // crashes when it opens
	"Preview", // pictures stay empty
	0};

// hardware: a card draws Metal here, for everybody. never: the desktop's own. byUser: named in the preferences.
static inline bool anaProcessorDevice(bool hardware, bool never, const char *me, bool byUser)
{
	return !hardware && !never && (anaListed(kOnProcessor, me) || byUser);
}
