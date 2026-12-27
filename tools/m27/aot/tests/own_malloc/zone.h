/* What malloc does as lifted code: it runs on the same cpu_t, leaves the registers a call may change as it likes, takes the
 * count of stack words for its own first native call, and leaves at once if an exception is on its way. */
extern void (*own_zone)(void *);
static int zone_calls, zone_threw;
static void zone(void *p) {
    cpu_t *c = aot_cpu();
    zone_calls++;
    if (CEXC(c)) zone_threw++;
    c->x[0] = (u64)p, c->xwords = 0;
    for (int i = 1; i <= 17; i++) c->x[i] = 0xdead0000 + i;
    memset(c->v, 0xee, 8 * sizeof c->v[0]);
    memset(c->v + 16, 0xee, 16 * sizeof c->v[0]);
}
static int failed;
static void check(const char *what, int ok) { printf("%s %s\n", ok ? "ok  " : "FAIL", what); failed |= !ok; }
/* on for one bridge call; it must have allocated or freed, else the check says nothing */
#define ZONED(call) (zone_calls = zone_threw = 0, own_zone = zone, call, own_zone = NULL)
#define KEPT (zone_calls && !zone_threw)
