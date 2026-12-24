#include <stdlib.h>
#include <string.h>

// seconds until the password is asked for, from "screenLock delay is 300 seconds" / "... immediate"; -1: never, or unknown
static int lock_delay(const char *text) {
	const char *d = strstr(text, "screenLock delay is ");
	if (!d) return -1;
	d += strlen("screenLock delay is ");
	return !strncmp(d, "immediate", 9) ? 0 : *d >= '0' && *d <= '9' ? atoi(d) : -1;
}
