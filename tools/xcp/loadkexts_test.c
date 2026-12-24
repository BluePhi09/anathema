/* host test of xcp3's wait for AnathemaAMFI's policy, run by check_xcp3.sh */
#include <assert.h>
#include <stdio.h>
#include <string.h>

static _Alignas(8) unsigned char page[0x1000];
static int box, naps, kext_after, loaded, naps_at_load;
static int say(const char *f, ...) { return (void)f, 0; }
static int load(const char *id, int a, int b, unsigned short c, unsigned short d, void *e)
{
	(void)id, (void)a, (void)b, (void)c, (void)d, (void)e;
	if (!loaded++)
		naps_at_load = naps;
	return 0;
}
/* the kext's side: writes its 0 after so many naps */
static void nap(unsigned ms)
{
	assert(ms == 10);
	if (++naps == kext_after)
		__atomic_store_n(&box, 0, __ATOMIC_RELEASE);
}
#define LOAD_KEXT load
#define KPRINTF say
#define IOSLEEP nap
#define AMFI_PAGE ((u64)page)
#include "loadkexts.c"

int main(void)
{
	int *at = &box;
	/* until the kext's 0, at most as long as the loader says, and not at all for a 0 */
	int t[][3] = {/* ms, kext after so many naps (0 = never), naps */ {0, 0, 0}, {30000, 7, 7}, {30000, 1, 1}, {200, 0, 20}, {5, 0, 0}};
	for (int i = 0; i < 5; i++) {
		memcpy(page + 0xff0, "ANXQTNMB", 8);
		memcpy(page + 0xff8, &at, 8);
		box = t[i][0], kext_after = t[i][1], naps = loaded = 0;
		anx_loadkexts();
		assert(naps == t[i][2] && naps_at_load == naps && loaded == 5);
		assert(box < 0); /* the kext sees that nobody waits any more */
	}
	/* a loader from before the note: nothing is waited for or written */
	memset(page, 0, sizeof page);
	box = 30000, naps = loaded = 0;
	anx_loadkexts();
	assert(!naps && box == 30000 && loaded == 5);
	puts("loadkexts_test: ok");
	return 0;
}
