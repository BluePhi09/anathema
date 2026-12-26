// libIconQueue.dylib: when requests for icons join iconservicesagent's line.
//
// Every picture an app, the Dock or a window asks for stands in one line in iconservicesagent, first come, first drawn.
// secinitd asks for 28 pictures for each new container of a sandboxed app, for some 25 containers at once at the first
// login, only to give the folder an icon, and nothing waits for them. Without a graphics driver a picture takes half a
// second here, so the Dock and the first windows stood behind them for minutes.
//
// iconservicesagent alone loads this library under libSystem's place (../pipeline changes the path, nothing else): all of
// it is the re-exported libSystem but for the two functions below. secinitd's request waits on its own connection's thread
// until nobody else is in the line, then joins it.
// symbols.c, started from here too, draws the small symbol icons without OpenGL. The line itself, the drawing and the store stay as Apple made them.
#include "gate.h"

typedef __INT64_TYPE__ i64;
extern int strcmp(const char *, const char *), proc_pidpath(int, void *, unsigned), open(const char *, int, ...), atoi(const char *);
extern void *dlopen(const char *, int), *dlsym(void *, const char *), syslog(int, const char *, ...);
extern char *strchr(const char *, int);
extern long read(int, void *, unsigned long);
extern unsigned long long clock_gettime_nsec_np(int);
#define DEFAULT ((void *)-2)
#define EXPORT __attribute__((visibility("default")))
static long long now_ms(void) { return (long long)(clock_gettime_nsec_np(4) / 1000000); }

static int option(char k, int normal) {
#ifdef TEST                                       // /usr/share/aot-icons: S0 = as Apple made it, G0 = symbol icons too, L1 = a line for every request and drawing
	static char b[32];
	static int have;
	if (!have) {
		int f = open("/usr/share/aot-icons", 0);
		if (f >= 0) (void)!read(f, b, sizeof b - 1);
		have = 1;
	}
	const char *p = strchr(b, k);
	if (p) return atoi(p + 1);
#endif
	(void)k;
	return normal;
}
#ifdef TEST
#define LAB(...) do { if (option('L', 0)) syslog(5, "aot-icons: " __VA_ARGS__); } while (0)
#else
#define LAB(...) (void)0
#endif

// secinitd by the file its process runs, which the kernel says; the process is the one at the other end of the connection
static int asker_is_secinitd(int *pid) {
	void *(*send)(void *, void *) = dlsym(DEFAULT, "objc_msgSend"), *(*sel)(const char *) = dlsym(DEFAULT, "sel_registerName"), *(*cls)(const char *) = dlsym(DEFAULT, "objc_getClass");
	void *conn = send(cls("NSXPCConnection"), sel("currentConnection"));
	char path[4096] = "";
	*pid = conn ? (int)(i64)send(conn, sel("processIdentifier")) : 0;
	return *pid > 0 && proc_pidpath(*pid, path, sizeof path) > 0 && !strcmp(path, "/usr/libexec/secinitd");
}

// The agent opens this transaction for each request, on the thread of the asker's connection, before the request joins the line.
EXPORT void *os_transaction_create(const char *name) {
	if (name && !strcmp(name, "icon generation")) {
		static int seen, waited;
		int pid, late = asker_is_secinitd(&pid);
		if (!late || !option('S', 1)) LAB("request of %d %s waited 0 ms", pid, late ? "secinitd" : "other");
		if (option('S', 1)) {
			i64 t = now_ms();
			int behind = gate_join(late);
			if (late) {
				int n = __atomic_add_fetch(&seen, 1, __ATOMIC_SEQ_CST), w = __atomic_add_fetch(&waited, behind, __ATOMIC_SEQ_CST);
				LAB("request of %d secinitd waited %ld ms behind %d", pid, (long)(now_ms() - t), behind);
				(void)t;
				if (n % 28 == 1) syslog(5, "libIconQueue: %d icons for new containers so far, %d of them let others go first", n, w);
			}
		}
	}
	return ((void *(*)(const char *))dlsym(dlopen("/usr/lib/system/libxpc.dylib", 1), "os_transaction_create"))(name);
}

// The agent's only dispatch_sync draws one request.
extern void symbols_start(void);                   // symbols.c
EXPORT void dispatch_sync(void *q, void *block) {
	if (option('G', 1)) symbols_start();
	i64 t = now_ms();
	((void (*)(void *, void *))dlsym(dlopen("/usr/lib/system/libdispatch.dylib", 1), "dispatch_sync"))(q, block);
	gate_done();
	LAB("drew in %ld ms", (long)(now_ms() - t));
	(void)t;
}
