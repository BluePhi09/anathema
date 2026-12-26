// SPDX-License-Identifier: MIT
// Films without a graphics card: what WindowServer can put on the screen when it draws on the processor. C, for the gate and the
// host test (tests/filmpolicy.c).
#pragma once
#include <stdbool.h>
#include <stdint.h>

#define ANA_FMT(a, b, c, d) ((uint32_t)(a) << 24 | (uint32_t)(b) << 16 | (uint32_t)(c) << 8 | (uint32_t)(d))

// Without Metal it draws BGRA and 8 bit 4:2:0, and leaves the place of every other picture empty: 10 bit films (x420), ProRes and
// 4:2:2 (v216, x422). (Seen on 27.3, 2026-12-26; the decoder converts into these by itself when it is asked.)
static inline bool anaFilmDrawn(uint32_t format)
{
	return format == ANA_FMT('4', '2', '0', 'v') || format == ANA_FMT('4', '2', '0', 'f') || format == ANA_FMT('B', 'G', 'R', 'A');
}

// What the layer asks for instead of formats nobody could see. BGRA, not 420v: WindowServer draws it with half the work, so twice as
// many pictures of a 1080p film reached the screen on the same busy PC. An app that named one that is drawn keeps its own.
enum { kAnaFilmFormat = ANA_FMT('B', 'G', 'R', 'A') };

// Only where no card draws Metal and WindowServer has no display pipes: with either, the picture goes the way macOS intends.
static inline bool anaFilmsHelped(bool cardHasMetal, bool displayPipes) { return !cardHasMetal && !displayPipes; }
