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
	"FindMy",  // no map
	0};

// hardware: a card draws Metal here, for everybody. never: the desktop's own. byUser: named in the preferences.
static inline bool anaProcessorDevice(bool hardware, bool never, const char *me, bool byUser)
{
	return !hardware && !never && (anaListed(kOnProcessor, me) || byUser);
}

// Seconds between two pictures of one layer drawn by the processor. cost: how long the last one took. Untouched, drawing it and
// putting it on the screen together stay under about half a processor; a slow picture is no reason to stand still, though.
static inline double anaPictureEvery(bool used, double cost)
{
	if (used) return 1 / 30.;
	const double every = cost * 10;
	return every < 0.1 ? 0.1 : every > 0.5 ? 0.5 : every;
}
