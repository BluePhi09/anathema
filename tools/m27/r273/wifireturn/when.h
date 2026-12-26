// When airportd is started anew: the rules alone, without macOS, so that test.sh runs them on any PC. Times in seconds of a clock
// that stands still while the PC sleeps.
//
// A return is an interface that arrives after one has left. The first arrival is none, and neither is waking up: the interface stays.
// Returns are put together: at least GAP between two restarts, and the later the interface has to stay first, the more often it came
// back lately. So a card that comes and goes for ever gets a few restarts and then none until it stays.
enum { GAP = 60, CALM = 600 };
static const int stay[] = { 2, 2, 60, 120, 600 };
enum { STAYS = sizeof stay / sizeof *stay };

struct when {
	int here;	// interfaces of ours that are there
	int left;	// one has left since the last arrival
	int due;	// one has returned, and airportd is still the old one
	int often;	// restarts lately
	int restarted;	// there was a restart, at:
	double last, since;	// since: the last arrival
};

static void arrived(struct when *w, double now) {
	w->here++;
	w->due |= w->left;
	w->left = 0;
	w->since = now;
}

static void leaves(struct when *w, double now) {
	if (w->here) w->here--;
	w->left = 1;
	if (now - w->since >= CALM) w->often = 0;
}

// Seconds until the restart, 0 = now, -1 = none is due.
static double wait_for(const struct when *w, double now) {
	if (!w->due || !w->here) return -1;
	double at = w->since + stay[w->often];
	if (w->restarted && at < w->last + GAP) at = w->last + GAP;
	return at > now ? at - now : 0;
}

static void restarts(struct when *w, double now) {
	w->due = 0;
	w->restarted = 1;
	w->last = now;
	if (w->often < STAYS - 1) w->often++;
}
