// host test: clang -o t lock_delay_test.c && ./t
#undef NDEBUG
#include <assert.h>
#include "lock_delay.h"

int main(void) {
	assert(lock_delay("2026-12-24 05:43:58.739 sysadminctl[650:4319] screenLock delay is immediate\n") == 0);
	assert(lock_delay("sysadminctl[1:2] screenLock delay is 300 seconds\n") == 300);
	assert(lock_delay("sysadminctl[1:2] screenLock is off\n") == -1);
	assert(lock_delay("sysadminctl[1:2] screenLock delay is unknown\n") == -1);
	assert(lock_delay("") == -1);
	return 0;
}
