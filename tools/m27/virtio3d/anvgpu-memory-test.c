// anvgpu-memory-test: which memory AnathemaFB's virtio-gpu 3D client takes for ANVGPU_BLOB_FROM_MEMORY, how much of it, and what
// is left of it afterwards, in a macOS guest on virtio-vga-gl with blob=on (venus=on for the last kind). As root: the limits of
// the user at the screen are tried in a child with that user's id. Test VMs only: with a driver that takes a file's pages, "a file
// that is given to the device" leaves a process that cannot be ended until the test ends. SPDX-License-Identifier: MIT
//   build: clang -target x86_64-apple-macos13 -isysroot SDK -fuse-ld=lld -I../kext/AnathemaFB anvgpu-memory-test.c \
//          -framework IOKit -framework IOSurface -framework CoreFoundation -o anvgpu-memory-test
//   anvgpu-memory-test [kinds|file|free|limits|killed|same|hold SECONDS|stall SECONDS]     (all but the last three without an argument;
//   "same" panics a kernel whose driver does not count how often a page is wired)
#include "AnathemaVirtGPU.h"
#include <CoreFoundation/CoreFoundation.h>
#include <IOSurface/IOSurface.h>
#include <fcntl.h>
#include <mach/mach.h>
#include <mach/mach_vm.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/sysctl.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>

static int fails;
#define CHECK(c, ...) do { int ok_ = !!(c); printf("%s ", ok_ ? "ok  " : "FAIL"); printf(__VA_ARGS__); printf("\n"); fflush(stdout); if (!ok_) fails++; } while (0)
#define MB (1ull << 20)

static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec / 1e9; }
static io_connect_t client(void) { io_connect_t c = 0; kern_return_t kr = anvgpu_open(&c); if (kr) { printf("FAIL no client: 0x%x\n", kr); exit(1); } return c; }
static uint8_t *anon(uint64_t n, int how) { uint8_t *p = mmap(NULL, n, PROT_READ | PROT_WRITE, MAP_ANON | how, -1, 0); if (p == MAP_FAILED) { perror("mmap"); exit(1); } memset(p, 1, n); return p; }
static uint32_t handle;
static kern_return_t give(io_connect_t c, const void *p, uint64_t n)
{
	struct anvgpu_create_blob_out o = {0};
	kern_return_t kr = anvgpu_create_blob_from_memory(c, (uint64_t)(uintptr_t)p, n, &o);
	handle = kr ? 0 : o.handle;
	return kr;
}
static uint64_t pagesMB(int wired)
{
	vm_statistics64_data_t s;
	mach_msg_type_number_t n = HOST_VM_INFO64_COUNT;
	host_statistics64(mach_host_self(), HOST_VM_INFO64, (host_info64_t)&s, &n);
	return (uint64_t)(wired ? s.wire_count : s.free_count) * vm_kernel_page_size >> 20;
}
static uint8_t *file(const char *path, uint64_t n, int how)
{
	int f = open(path, O_RDWR | O_CREAT | O_TRUNC, 0644);
	uint8_t *b = calloc(1, n);
	if (f < 0 || write(f, b, n) != (ssize_t)n) { perror(path); exit(1); }
	free(b);
	uint8_t *p = mmap(NULL, n, PROT_READ | PROT_WRITE, how, f, 0);
	close(f);
	if (p == MAP_FAILED) { perror("mmap"); exit(1); }
	return p;
}
static IOSurfaceRef surface(void)
{
	int w = 512, bpe = 4;
	CFMutableDictionaryRef d = CFDictionaryCreateMutable(NULL, 0, &kCFTypeDictionaryKeyCallBacks, &kCFTypeDictionaryValueCallBacks);
	CFNumberRef nw = CFNumberCreate(NULL, kCFNumberIntType, &w), nb = CFNumberCreate(NULL, kCFNumberIntType, &bpe);
	CFDictionarySetValue(d, kIOSurfaceWidth, nw);
	CFDictionarySetValue(d, kIOSurfaceHeight, nw);
	CFDictionarySetValue(d, kIOSurfaceBytesPerElement, nb);
	return IOSurfaceCreate(d);
}

static void kind(io_connect_t c, const char *what, const void *p, uint64_t n, int taken)
{
	kern_return_t kr = give(c, p, n);
	CHECK(taken ? !kr : kr == kIOReturnNotPermitted || kr == kIOReturnBadArgument, "kinds: %s is %s (0x%x)", what, taken ? "taken" : "refused", kr);
	if (!kr) CHECK(!anvgpu_resource_destroy(c, handle), "kinds:   and given back");
}
static void kinds(void)
{
	io_connect_t c = client();
	uint8_t *a = anon(65536, MAP_PRIVATE);
	kind(c, "a program's own memory", a, 65536, 1);
	kind(c, "untouched memory", mmap(NULL, 65536, PROT_READ | PROT_WRITE, MAP_ANON | MAP_PRIVATE, -1, 0), 65536, 1);
	kind(c, "memory shared with children", anon(65536, MAP_SHARED), 65536, 1);
	void *h = NULL;
	posix_memalign(&h, 4096, 4 * MB);
	memset(h, 1, 4 * MB);
	kind(c, "malloc's memory", h, 4 * MB, 1);
	shm_unlink("/anvgpu-mt");
	int f = shm_open("/anvgpu-mt", O_RDWR | O_CREAT, 0600);
	ftruncate(f, 65536);
	kind(c, "POSIX shared memory", mmap(NULL, 65536, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0), 65536, 1);
	shm_unlink("/anvgpu-mt");
	mach_vm_address_t v = 0;
	mach_vm_allocate(mach_task_self(), &v, 65536, VM_FLAGS_ANYWHERE | VM_FLAGS_PURGABLE);
	memset((void *)v, 1, 65536);
	kind(c, "purgeable memory", (void *)v, 65536, 1);
	IOSurfaceRef s = surface();
	if (s) kind(c, "an IOSurface's pages", IOSurfaceGetBaseAddress(s), IOSurfaceGetAllocSize(s) & ~4095ull, 1);
	else CHECK(0, "kinds: IOSurfaceCreate");
	// copy on write: what the parent gives the device is its own page, not the child's
	uint32_t *w = (uint32_t *)a;
	int go[2];
	pipe(go);
	pid_t kid = fork();
	if (!kid) { char x; close(go[1]); read(go[0], &x, 1); _exit(w[0] == 0x01010101 ? 0 : 1); }
	kern_return_t kr = give(c, a, 65536);
	w[0] = 0x22222222;
	close(go[1]);
	int st = 0;
	waitpid(kid, &st, 0);
	CHECK(!kr && st == 0 && w[0] == 0x22222222, "kinds: memory given to the device after a fork stays apart from the child's (0x%x, %d)", kr, st);
	if (!kr) anvgpu_resource_destroy(c, handle);

	kind(c, "a file, mapped shared", file("/tmp/anvgpu-mt.1", 65536, MAP_SHARED), 65536, 0);
	uint8_t *p = file("/tmp/anvgpu-mt.2", 65536, MAP_PRIVATE);
	kind(c, "a file, mapped private", p, 65536, 0);
	uint8_t *half = anon(131072, MAP_PRIVATE);
	int fd = open("/tmp/anvgpu-mt.1", O_RDWR);
	mmap(half + 65536, 65536, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_FIXED, fd, 0);
	close(fd);
	kind(c, "own memory with a file behind it", half, 131072, 0);
	unlink("/tmp/anvgpu-mt.1");
	unlink("/tmp/anvgpu-mt.2");
	uint8_t *ro = anon(65536, MAP_PRIVATE);
	mprotect(ro, 65536, PROT_READ);
	kind(c, "read-only memory", ro, 65536, 0);
	munmap(ro, 65536);
	kind(c, "an address with nothing there", ro, 65536, 0);

	// what a driver shows by its physical address: this driver's own host-visible region
	struct anvgpu_ctx_param cp[2] = {{ANVGPU_CTX_CAPSET_ID, ANVGPU_CAPSET_VENUS}, {ANVGPU_CTX_NUM_RINGS, 1}};
	struct anvgpu_create_blob hb = {ANVGPU_BLOB_MEM_HOST3D, ANVGPU_BLOB_FLAG_MAPPABLE, 65536, 0, 0, 0, 0};
	struct anvgpu_create_blob_out ho = {0};
	void *m = anvgpu_context_init(c, cp, 2) || anvgpu_create_blob(c, &hb, &ho) ? NULL : anvgpu_map(c, ho.handle, NULL);
	if (m) kind(c, "a mapped host blob (the device's own addresses)", m, 65536, 0);
	else printf("--   kinds: no Venus here, the device's own addresses not tried\n");
	IOServiceClose(c);
}

// whoever deletes a file must not wait for the device. A private mapping that is written in full is the program's own memory
// (taken, if the kernel sees no file behind it any more): the file must not notice
static void fileGone(int how)
{
	io_connect_t c = client();
	const char *path = "/tmp/anvgpu-mt.gone";
	uint8_t *m = file(path, 65536, how), was = 1;
	if (how == MAP_PRIVATE) memset(m, 2, 65536);
	kern_return_t kr = give(c, m, 65536);
	int f = open(path, O_RDONLY);
	if (read(f, &was, 1) != 1 || was) CHECK(0, "file: it was changed");
	close(f);
	munmap(m, 65536);
	double t = now();
	pid_t p = fork();
	if (!p) { unlink(path); _exit(0); }
	int st, done = 0;
	while (!(done = waitpid(p, &st, WNOHANG) == p) && now() - t < 5) usleep(1000);
	CHECK(done, "file: another program deletes a file that is mapped %s and given to the device (0x%x) in %.1f ms",
	      how == MAP_PRIVATE ? "private, written," : "shared", kr, (now() - t) * 1e3);
	if (!done) {
		kill(p, SIGKILL);
		sleep(1);
		printf("     kill -9 %s\n", waitpid(p, &st, WNOHANG) == p ? "ends it" : "does not end it");
	}
	IOServiceClose(c);                   // lets a waiting child go
	if (!done) waitpid(p, &st, 0);
}

// memory the device holds must not keep the kernel from freeing other memory
static void freed(void)
{
	io_connect_t c = client();
	uint8_t *a = anon(MB, MAP_PRIVATE);
	kern_return_t kr = give(c, a, MB), k2 = 0;
	munmap(a, MB);
	sleep(1);
	uint64_t f0 = pagesMB(0);
	for (int i = 0; i < 16 && !k2; i++) {
		uint8_t *b = anon(64 * MB, MAP_PRIVATE);
		uint32_t h;
		k2 = give(c, b, 64 * MB);
		h = handle;
		munmap(b, 64 * MB);
		if (h) anvgpu_resource_destroy(c, h);
	}
	sleep(3);
	uint64_t f1 = pagesMB(0);
	IOServiceClose(c);
	sleep(3);
	CHECK(!kr && !k2 && f1 + 256 > f0, "free: %llu MiB free, %llu after 1024 MiB given, unmapped and given back while 1 MiB is held "
	      "(0x%x 0x%x), %llu after that one", f0, f1, kr, k2, pagesMB(0));
}

// gives the same 64 MiB again and again over as many connections as it takes; how much was taken
static uint64_t fill(void)
{
	uint8_t *m = anon(64 * MB, MAP_PRIVATE);
	uint64_t sum = 0;
	for (int i = 0; i < 8; i++) {        // connections; left open on purpose
		io_connect_t c = client();
		uint64_t before = sum;
		while (!give(c, m, 64 * MB)) sum += 64 * MB;
		if (sum == before) break;
	}
	return sum;
}
static pid_t filler(uid_t uid, uint64_t *got)
{
	int p[2];
	pipe(p);
	pid_t k = fork();
	if (!k) { if (uid && setuid(uid)) _exit(1); uint64_t n = fill(); write(p[1], &n, 8); pause(); _exit(0); }
	close(p[1]);
	*got = 0;
	read(p[0], got, 8);
	close(p[0]);
	return k;
}
static void end(pid_t p) { kill(p, SIGKILL); waitpid(p, NULL, 0); }
static void limits(void)
{
	uint64_t mem = 0;
	size_t l = sizeof mem;
	sysctlbyname("hw.memsize", &mem, &l, NULL, 0);
	const uint64_t total = mem / 4, program = total / 2 < 1024 * MB ? total / 2 : 1024 * MB, step = 64 * MB;
	struct stat con;
	stat("/dev/console", &con);          // the user at the screen
	uint64_t a, b, r, w0 = pagesMB(1);
	pid_t pa = filler(con.st_uid, &a), pb = filler(con.st_uid, &b);
	CHECK(a && a <= program && a + step > program, "limits: a program gets %llu MiB of %llu over several connections", a >> 20, program >> 20);
	CHECK(b && a + b <= total / 4 * 3, "limits: a second one of user %u %llu MiB, together at most %llu", con.st_uid, b >> 20, total / 4 * 3 >> 20);
	pid_t pr = filler(0, &r);
	CHECK(r >= step, "limits: %llu MiB are left for others", r >> 20);
	uint64_t w1 = pagesMB(1);
	end(pa); end(pb); end(pr);
	sleep(2);
	uint64_t w2 = pagesMB(1);
	// (the test gives the same 64 MiB each time, so three times that is wired)
	CHECK(w2 < w1 && w2 < w0 + 40, "limits: wired %llu MiB before, %llu with them, %llu after kill -9", w0, w1, w2);
	pa = filler(con.st_uid, &a);
	end(pa);
	CHECK(a && a + step > program, "limits: after kill -9 a new program gets %llu MiB again", a >> 20);
}

// killed while it holds memory: all of it comes back
static void killed(void)
{
	uint64_t w0 = pagesMB(1), w1;
	int p[2];
	pipe(p);
	pid_t k = fork();
	if (!k) {
		io_connect_t c = client();
		uint32_t n = 0;
		for (; n < 6; n++) if (give(c, anon(64 * MB, MAP_PRIVATE), 64 * MB)) break;
		write(p[1], &n, 4);
		pause();
	}
	uint32_t n = 0;
	read(p[0], &n, 4);
	w1 = pagesMB(1);
	double t = now();
	end(k);
	t = now() - t;
	sleep(2);
	CHECK(n && w1 > w0 + n * 48 && pagesMB(1) < w0 + 40, "killed: wired %llu MiB, %llu with %u blobs of 64, %llu after kill -9 (gone in %.0f ms)", w0, w1, n, pagesMB(1), t * 1e3);
}

// gives and takes back memory for SECONDS, while the script lets the host stand still for some of them: what the device did not
// answer for is wired until it answers again, and then no longer
static void stall(int seconds)
{
	uint64_t w0 = pagesMB(1);
	io_connect_t c = client();
	int n = 0, lost = 0;
	uint8_t *q = anon(64 * MB, MAP_PRIVATE);
	uint32_t old = give(c, q, 64 * MB) ? 0 : handle;       // given back while the host does not answer
	munmap(q, 64 * MB);
	double t = now(), worst = 0;
	while (now() - t < seconds) {
		uint8_t *p = anon(64 * MB, MAP_PRIVATE);
		double s = now();
		kern_return_t kr = give(c, p, 64 * MB);
		uint32_t h = handle;
		munmap(p, 64 * MB);
		if (h) anvgpu_resource_destroy(c, h);
		s = now() - s;
		if (s > worst) worst = s;
		if (kr && old) { anvgpu_resource_destroy(c, old); old = 0; }
		if (kr) { lost++; printf("     %.1f s: 0x%x after %.0f ms, wired %llu MiB\n", now() - t, kr, s * 1e3, pagesMB(1)); }
		n++;
		usleep(200000);
	}
	IOServiceClose(c);
	c = client();                        // the next client asks for what the device had not answered for
	kern_return_t kr = give(c, anon(65536, MAP_PRIVATE), 65536);
	IOServiceClose(c);
	sleep(2);
	CHECK(worst > 1.9, "stall: the host stood still (%d rounds, %d without a blob, the slowest %.0f ms)", n, lost, worst * 1e3);
	CHECK(!kr && pagesMB(1) < w0 + 40, "stall: a new client is served (0x%x); wired %llu MiB before, %llu now", kr, w0, pagesMB(1));
}

// holds 128 MiB of unmapped memory for the script's SECONDS (a sleep of the machine), then gives it back
static void hold(int seconds)
{
	uint64_t w0 = pagesMB(1);
	io_connect_t c = client();
	uint32_t h[2];
	for (int i = 0; i < 2; i++) { uint8_t *p = anon(64 * MB, MAP_PRIVATE); kern_return_t kr = give(c, p, 64 * MB); h[i] = handle; munmap(p, 64 * MB); CHECK(!kr, "hold: 64 MiB given (0x%x)", kr); }
	printf("HOLDING wired %llu -> %llu MiB\n", w0, pagesMB(1));
	fflush(stdout);
	double t = now();
	while (now() - t < seconds) sleep(1);
	kern_return_t k0 = anvgpu_resource_destroy(c, h[0]);
	t = now();
	IOServiceClose(c);
	printf("GIVEN BACK (0x%x, close took %.0f ms), wired %llu MiB\n", k0, (now() - t) * 1e3, pagesMB(1));
	fflush(stdout);
	sleep(5);
	c = client();                        // the next client asks for what the device had not answered for
	kern_return_t kr = give(c, anon(65536, MAP_PRIVATE), 65536);
	IOServiceClose(c);
	sleep(1);
	CHECK(!kr && pagesMB(1) < w0 + 40, "hold: a new client is served (0x%x); wired %llu MiB before, %llu now", kr, w0, pagesMB(1));
}

// xnu counts the wirings of a page in 16 bits and panics when they run over: a page may not be given to the device again and
// again, neither at many addresses of one blob nor in many blobs
static void same(void)
{
	io_connect_t c = client();
	const uint64_t n = 64 * MB, page = 4096;
	mach_vm_address_t from = (uintptr_t)anon(page, MAP_PRIVATE), at = (uintptr_t)anon(n, MAP_PRIVATE);
	kern_return_t kr = 0;
	for (uint64_t o = 0; o < n && !kr; o += page) {
		mach_vm_address_t a = at + o;
		vm_prot_t cur, max;
		kr = mach_vm_remap(mach_task_self(), &a, page, 0, VM_FLAGS_FIXED | VM_FLAGS_OVERWRITE, mach_task_self(), from, FALSE, &cur, &max, VM_INHERIT_NONE);
	}
	*(volatile uint32_t *)(uintptr_t)from = 0x5a5a5a5a;
	CHECK(!kr && *(volatile uint32_t *)(uintptr_t)(at + n - page) == 0x5a5a5a5a, "same: one page at 16384 addresses (0x%x)", kr);
	uint32_t times = 0;
	for (int i = 0; i < 5; i++) {
		kr = give(c, (void *)(uintptr_t)at, n);
		if (!kr) times += n / page;
		printf("     blob %d of it: 0x%x, wired %u times\n", i, kr, times);
		fflush(stdout);
	}
	CHECK(!times, "same: a blob with one page many times is refused (0x%x)", kr);
	uint32_t blobs = 0;
	uint8_t *p = anon(page, MAP_PRIVATE);
	const double t0 = now();
	while (blobs < 70000 && !(kr = give(c, p, page))) blobs++;
	CHECK(blobs >= 1024 && blobs < 65535, "same: one page is taken for %u blobs, then 0x%x (%.1f s)", blobs, kr, now() - t0);
	io_connect_t other = client();
	kr = give(other, anon(page, MAP_PRIVATE), page);
	CHECK(kr, "same: a second connection of the program gets no more (0x%x)", kr);
	IOServiceClose(other);
	IOServiceClose(c);
	c = client();
	CHECK(!(kr = give(c, p, page)), "same: taken again once the others are gone (0x%x)", kr);
	IOServiceClose(c);
}

int main(int argc, char **argv)
{
	const char *w = argc > 1 ? argv[1] : "all";
#define IS(n) (!strcmp(w, n) || !strcmp(w, "all"))
	if (IS("kinds")) kinds();
	if (IS("killed")) killed();
	if (IS("limits")) limits();
	if (IS("free")) freed();
	if (IS("file")) { fileGone(MAP_PRIVATE); fileGone(MAP_SHARED); }
	if (!strcmp(w, "same")) same();
	if (!strcmp(w, "stall")) stall(argc > 2 ? atoi(argv[2]) : 20);
	if (!strcmp(w, "hold")) hold(argc > 2 ? atoi(argv[2]) : 30);
	printf("anvgpu-memory-test %s: %s (%d failed)\n", w, fails ? "FAIL" : "PASS", fails);
	return fails != 0;
}
