// SPDX-License-Identifier: MIT
// cc -I../runtime filmpolicy.c && ./a.out
#include <assert.h>
#include <stdio.h>
#include "filmpolicy.h"
int main(void)
{
	assert(anaFilmDrawn(ANA_FMT('4', '2', '0', 'v')) && anaFilmDrawn(ANA_FMT('4', '2', '0', 'f')) && anaFilmDrawn(ANA_FMT('B', 'G', 'R', 'A')));
	const uint32_t blank[] = { ANA_FMT('x', '4', '2', '0'), ANA_FMT('x', '4', '2', '2'), ANA_FMT('v', '2', '1', '6'), ANA_FMT('x', 'f', '2', '0'), 0 };
	for (unsigned i = 0; i < sizeof blank / sizeof *blank; i++) assert(!anaFilmDrawn(blank[i]));
	assert(anaFilmDrawn(kAnaFilmFormat));
	assert(anaFilmsHelped(false, false));
	assert(!anaFilmsHelped(true, false) && !anaFilmsHelped(false, true) && !anaFilmsHelped(true, true));
	puts("filmpolicy: ok");
	return 0;
}
