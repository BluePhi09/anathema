// SPDX-License-Identifier: MIT
// On a PC without a graphics card of ours: who gets a Metal device drawn by the processor; on every PC: who goes without a device.
// C, for the gate and the host test (kext/AnathemaAccel/test.cpp).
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
// Not iconservicesagent: its folders, documents and System Settings icons were empty while Core Image drew with OpenCL's CPU
// device; since that is fixed they are complete without Metal, and the Dock of a first login is there sooner (34 to 46 s, not 59 to 65).
// Without Metal the agent crashes once in most first logins, in macOS's own picture unpacking; launchd starts it again.
static const char *const kOnProcessor[] = {
	"Maps",    // no map
	"Weather", // crashes when it opens
	"Journal", // crashes at the first entry
	"Games",   // crashes when it opens
	"Preview", // pictures stay empty
	"FindMy",  // no map
	"Freeform", // crashes when a board opens (PencilKit)
	"Setup Assistant", // a new user's first login: stops for good after the last page, "Fail to create texture!" in the log
	0};

// Of these, the ones too heavy for a small PC. Weather's sky lets WindowServer, which composites in software here, use one whole
// processor for as long as its window is open, untouched and with Weather itself at 0. With four processors or fewer that is worse
// than the crash everybody has there today.
static const char *const kNeedsManyProcessors[] = {"Weather", 0};
enum { kFewProcessors = 4 };

// hardware: a card draws Metal here, for everybody. never: the desktop's own. byUser: named in the preferences, on any PC.
// processors: hw.logicalcpu; 0, unknown, counts as few.
static inline bool anaProcessorDevice(bool hardware, bool never, const char *me, bool byUser, int processors)
{
	if (hardware || never) return false;
	return byUser || (anaListed(kOnProcessor, me) && (processors > kFewProcessors || !anaListed(kNeedsManyProcessors, me)));
}

// Services that get no device, on a real card neither, unless the user names them. VideoToolbox's decoder decodes on the processor
// here and hands its pictures on in main memory. When the asker wants another format, or pictures fit for OpenGL (Firefox), it copies
// each one once more, and with a device it lets Metal do that: up to the card and back, waited for picture by picture. H.264 and
// HEVC stood still in Firefox (494 of 501 pictures dropped). Without a device VideoToolbox copies them itself, in about 2 ms.
static const char *const kPicturesInMemory[] = {"VTDecoderXPCService", 0};

static inline bool anaCopiesItself(const char *me, bool byUser) { return !byUser && anaListed(kPicturesInMemory, me); }

// Programs that move by themselves all the time, whether anybody looks or not.
static const char *const kMovesAlone[] = {"Weather", "Games", 0};

// Services that leave when they have drawn nothing for a while, and are started again by launchd with the next question. What the
// processor's driver has compiled can't be given back otherwise: the two agents of icons (root's and the user's) kept 435 MB for
// good after a first login on a PC with 4 GB; a fresh one that finds its pictures in the store takes 23. Only services macOS itself
// ends when memory is short (EnablePressuredExit in their launchd job) may be named here.
static const char *const kLeavesWhenIdle[] = {"iconservicesagent", 0};
enum { kLeaveAfter = 60 };

// Seconds to wait before looking again; 0: leave now. idle: seconds since the last work was handed to the driver.
static inline double anaLeaveIn(const char *me, double idle, bool busy)
{
	if (!anaListed(kLeavesWhenIdle, me)) return -1;
	if (busy) return kLeaveAfter;
	return idle >= kLeaveAfter ? 0 : kLeaveAfter - idle;
}

// Seconds between two pictures of one layer drawn by the processor. untouched: seconds since anybody used the program; cost: how
// long the last picture took. In use 30 a second, then by cost: a slide show in Preview has to go on. What moves by itself nearly
// stands still after half a minute: Weather's sky costs about a quarter of a second of processor time a picture, but WindowServer
// needs up to a second to put it on the screen in software, for each of its four skies. At one picture in 5 s that was still more
// than one processor, for a window nobody uses.
static inline double anaPictureEvery(double untouched, double cost, bool movesAlone)
{
	if (untouched < 5) return 1 / 30.;
	const bool still = movesAlone && untouched >= 30;
	const double every = cost * (still ? 120 : 10), most = still ? 30 : 0.5;
	return every < 0.1 ? 0.1 : every > most ? most : every;
}
