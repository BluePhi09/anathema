// gate_test.c: build.sh --test. A line that draws one request at a time, as the agent's does, with late requests and others asking for it.
#define GATE_QUIET 30
#define GATE_STUCK 400
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include "gate.h"

static long long now_ms(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000LL + t.tv_nsec / 1000000; }
// the agent's queue draws first come, first drawn; a plain mutex lets a running thread overtake the waiting ones for ever
static pthread_mutex_t line = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t moved = PTHREAD_COND_INITIALIZER;
static unsigned line_last, line_now;
static void line_enter(void) {
	pthread_mutex_lock(&line);
	for (unsigned n = line_last++; n != line_now;) pthread_cond_wait(&moved, &line);
	pthread_mutex_unlock(&line);
}
static void line_leave(void) {
	pthread_mutex_lock(&line);
	line_now++;
	pthread_cond_broadcast(&moved);
	pthread_mutex_unlock(&line);
}
static int stop, late_done, others_done, late_between, watching, behind;
static void ask(int late) {
	int b = gate_join(late);
	line_enter();
	behind += b;
	usleep(2000);
	if (late) late_done++, late_between += watching; else others_done++;
	gate_done();
	line_leave();
}
static void *late_asker(void *p) { for (int i = 0; i < 4; i++) ask(1); return p; }
static void *endless(void *p) { while (!__atomic_load_n(&stop, __ATOMIC_SEQ_CST)) ask(0); return p; }
#define CHECK(x) do { if (!(x)) { printf("FAILED: %s (line %d)\n", #x, __LINE__); exit(1); } } while (0)
int main(void) {
	setvbuf(stdout, 0, _IOLBF, 0);                           // what was said stays readable when the test is ended from outside
	pthread_t t[29];
	for (int i = 0; i < 25; i++) pthread_create(&t[i], 0, late_asker, 0);
	usleep(20000);                                           // 25 late ones wait, one is in the line
	watching = 1;
	for (int i = 0; i < 20; i++) ask(0), usleep(5000);       // one after the other, as the Dock asks: the line is empty for a moment each time
	watching = 0;
	printf("late ones drawn between 20 others: %d\n", late_between);
	CHECK(late_between <= 5);                                // 20 and more without the quiet time; a few when this computer is busy
	for (int i = 0; i < 25; i++) pthread_join(t[i], 0);
	CHECK(behind >= 1);
	CHECK(late_done == 100 && others_done == 20 && !gate_line); // every one had its answer
	for (int i = 25; i < 29; i++) pthread_create(&t[i], 0, endless, 0);
	for (int i = 0; i < 3; i++) pthread_create(&t[i], 0, late_asker, 0);
	for (int i = 0; i < 3; i++) pthread_join(t[i], 0);       // hangs here if they starve; build.sh gives 20 s
	CHECK(late_done == 112);
	__atomic_store_n(&stop, 1, __ATOMIC_SEQ_CST);
	for (int i = 25; i < 29; i++) pthread_join(t[i], 0);
	behind = 0;
	usleep(50000);
	ask(1), ask(1);
	CHECK(!behind);                                          // nobody else there: a late one has nobody to let go first
	gate_join(0);                                            // a request that never comes to be drawn
	ask(1);
	CHECK(late_done == 115 && !gate_line);
	long long t0 = now_ms();
	for (int i = 0; i < 10; i++) ask(0);
	CHECK(now_ms() - t0 < 200);                              // nobody late: nothing waits
	puts("gate: ok");
	return 0;
}
