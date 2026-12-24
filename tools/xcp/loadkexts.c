typedef unsigned long u64;

#ifndef LOAD_KEXT /* tools/xcp/loadkexts_test.c brings its own */
#define LOAD_KEXT 0xffffff800098cfe0ul
#define KPRINTF 0xffffff8000299620ul
#define IOSLEEP 0xffffff80009dac60ul
/* the loader's page behind the one this code is in (main.rs, install_kc): its AMFI interface table */
#define AMFI_PAGE (((u64)fmt & ~0xffful) + 0x1000)
#endif

typedef int (*load_t)(const char *, int, int, unsigned short, unsigned short, void *);

/* aligned(1): clang pads each string array to 16 bytes otherwise, which the 0x700 bytes cannot spare */
/* ids back to back, an empty one ends the list. the disk image driver (last) matches nothing by themselves here, and hdiutil or open cannot attach a .dmg without them. fskitd refuses to start without the LiveFS kext (lifs), and diskarbitrationd then blocks waiting for it */
static const char kextids[] __attribute__((section(".text"), aligned(1))) =
	"com.apple.filesystems.tmpfs\0"
	"com.apple.AppleFSCompression.AppleFSCompressionTypeZlib\0"
	"com.apple.AppleFSCompression.AppleFSCompressionTypeDataless\0"
	"com.apple.filesystems.lifs\0"
	"com.apple.driver.AppleDiskImages2\0";
static const char fmt[] __attribute__((section(".text"), aligned(1))) = "anx loadkext %s: %d\n";
/* noinline: four inlined copies do not fit */
__attribute__((noinline)) static void one(const char *id)
{
	int r = ((load_t)LOAD_KEXT)(id, 0, 0, 0, 2, 0);
	((int (*)(const char *, ...))KPRINTF)(fmt, id, r);
}

/* The Sandbox and Quarantine stand-ins that were here are gone: AnathemaSandbox (tools/m27/kext/AnathemaSandbox)
 * registers "Sandbox" and its sysctls at boot, and Apple's own Quarantine.kext runs on it. */

/* AnathemaAMFI's policy checks signatures and guards framebuffers, and its thread can be held up until now
 * (mac_policy_register waits for every running hook): launchd waits here until the kext has said that it is in
 * (AnathemaAMFI/launchd_wait.c). The loader's note at the end of its AMFI page names an int, how many ms are left: 0 when the
 * collection has no kext that says so, or with anx_qtn_wait=0. A loader without the note (0.1.2 and older) has zeros
 * there: no wait. The kext stores a 0; the subtraction is one locked instruction, so it can't undo that */
#define NOTE_OFF 0xff0
#define NOTE_MAGIC 0x424d4e5451584e41ul /* "ANXQTNMB" */
static void wait_for_policy(void)
{
	u64 *note = (u64 *)(AMFI_PAGE + NOTE_OFF);
	if (note[0] != NOTE_MAGIC)
		return;
	int *left = (int *)note[1];
	while (__sync_sub_and_fetch(left, 10) >= 0)
		((void (*)(unsigned))IOSLEEP)(10);
}

void anx_loadkexts(void)
{
	wait_for_policy();
	for (const char *p = kextids; *p; p++) {
		one(p);
		while (*p)
			p++;
	}
}

__asm__(
	".section .anxcave,\"ax\"\n"
	".globl anx_cave3\n"
	"anx_cave3:\n"
	"push %rdi\n push %rsi\n push %rdx\n push %rcx\n push %r8\n push %r9\n"
	"sub $8,%rsp\n"
	"call anx_loadkexts\n"
	"add $8,%rsp\n"
	"pop %r9\n pop %r8\n pop %rcx\n pop %rdx\n pop %rsi\n pop %rdi\n"
	"push %rbp\n mov %rsp,%rbp\n push %r15\n"
	"jmp *1f(%rip)\n"
	"1: .quad 0xffffff80007e7bc6\n"
	".text\n");
