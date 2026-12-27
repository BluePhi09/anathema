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

// Of these, the ones too heavy for a small PC. Weather was: see kPlainPanels. With that it costs a fifth of a processor on a PC with
// four; two were never tried.
static const char *const kNeedsManyProcessors[] = {"Weather", 0};
enum { kFewProcessors = 2 };

// Programs whose see-through panels become plain ones where the processor draws. WindowServer composites in software there and can't
// blur what is behind a panel (it shows a grey slab), but it goes on capturing it, picture after picture, though nothing changes:
// with Weather's seven cards on the screen that took 1.3 to 1.9 processors for as long as the window was open, with the list of
// cities (the edge under its search field, the page's own edge, a tip) 1.1 to 1.4 more. A blur of any size costs the same, only
// switching the capture off helps. A title bar still has to cover what scrolls under it, and a tip what it lies on.
static const char *const kPlainPanels[] = {"Weather", 0};
enum AnaPlain {
	kSeeThrough, // stays as it is
	kPlainCard,  // a card of the page: a light tint, the sky shows through
	kPlainEdge,  // under a title bar or a search field: a tint that covers
	kPlainOwn,   // a tip, a menu: its own colour, made to cover
};
static inline enum AnaPlain anaPlainKind(const char *group, bool blurs)
{
	if (group && !strcmp(group, "DynamicGridView")) return kPlainCard;
	if (group && !strncmp(group, "backgroundGroup-", 16)) return kPlainEdge;
	return blurs ? kPlainOwn : kSeeThrough;
}

// WindowServer in software: a colour matrix that adds light adds it where the layer is empty too, and "plusL" then puts a light
// box over the text (the times in Weather's list). The text is white, more light doesn't change it: it goes without the filter.
static inline bool anaLightBox(const char *compositing, const char *filter)
{
	return compositing && filter && !strcmp(compositing, "plusL") && !strcmp(filter, "vibrantColorMatrix");
}

static inline bool anaPlainPanels(bool processor, const char *me) { return processor && anaListed(kPlainPanels, me); }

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
