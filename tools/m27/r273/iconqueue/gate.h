// When a request for a new container may join the agent's line. Plain C, so that gate_test.c can try it on any system.
#ifdef __APPLE__                              // no SDK here: the type and starting value of Apple's public pthread headers
typedef struct { long sig; char opaque[56]; } pthread_mutex_t;
#define PTHREAD_MUTEX_INITIALIZER {0x32AAABA7, {0}}
extern int pthread_mutex_lock(pthread_mutex_t *), pthread_mutex_unlock(pthread_mutex_t *), usleep(unsigned);
#else
#include <pthread.h>
#include <unistd.h>
#endif
static long long now_ms(void);

#ifndef GATE_QUIET
#define GATE_QUIET 250                        // ms: who asks for one picture after the other is not done yet when the line is empty for a moment
#define GATE_STUCK 60000                      // ms: a request that never came to be drawn must not keep the others out
#endif
enum { GATE_PASS = 32 };                      // after so many drawings of others a late one has its turn, so that none waits for ever

static pthread_mutex_t gate_lock = PTHREAD_MUTEX_INITIALIZER;
static int gate_line, gate_others;            // requests in the agent's line; whether others came since the last late one joined
static unsigned gate_drawn, gate_since;       // drawings done; how many it were when the last late one joined
static unsigned gate_ticket, gate_next;       // late ones join first come, first served
static long long gate_last;                   // when the last drawing was done

// A request is about to join the line. A late one waits here until nobody else is in it. The answer: did it let others go first?
static int gate_join(int late) {
	int behind = 0;
	long long t0 = now_ms();
	pthread_mutex_lock(&gate_lock);
	if (late) {
		unsigned ticket = gate_ticket++, from = gate_drawn;
		for (;;) {
			long long now = now_ms();
			if (gate_line && now - t0 > GATE_STUCK && now - gate_last > GATE_STUCK) gate_line = 0;
			if (ticket == gate_next) {
				if (gate_drawn - from >= GATE_PASS && gate_drawn - gate_since >= GATE_PASS) break;
				if (!gate_line && (!gate_others || now - gate_last >= GATE_QUIET)) break;
				behind |= gate_others;
			}
			pthread_mutex_unlock(&gate_lock);
			usleep(5000);
			pthread_mutex_lock(&gate_lock);
		}
		gate_next++;
		gate_others = 0;
		gate_since = gate_drawn;
	} else gate_others = 1;
	gate_line++;
	pthread_mutex_unlock(&gate_lock);
	return behind;
}

static void gate_done(void) {
	pthread_mutex_lock(&gate_lock);
	if (gate_line) gate_line--;
	gate_drawn++;
	gate_last = now_ms();
	pthread_mutex_unlock(&gate_lock);
}
