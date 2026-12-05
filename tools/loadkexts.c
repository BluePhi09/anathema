typedef unsigned long u64;

#define LOAD_KEXT 0xffffff80009850f0ul
#define KPRINTF 0xffffff8000299590ul
#define MAC_POLICY_REGISTER 0xffffff8000ab9a00ul
#define SBXBASE 0xaabbccddeeff1122ul
#define SYSCTL_REGISTER_OID 0xffffff800080fb10ul
#define SYSCTL_HANDLE_STRING 0xffffff8000810370ul
#define SYSCTL_SECURITY_MAC_CHILDREN 0xffffff8001184f78ul
#define COPYIN 0xffffff80003f32c0ul
#define COPYOUT 0xffffff80003f3470ul
#define PROC_PID 0xffffff80007f1d00ul
#define IO_SERVICE_GET_PLATFORM 0xffffff80009f1a10ul
#define PE_PUBLISH_UUID_SERIAL 0xffffff8000a35620ul

typedef int (*load_t)(const char *, int, int, unsigned short, unsigned short, void *);
typedef int (*reg_t)(void *, void *, void *);

static const char k1[] __attribute__((section(".text"))) = "com.apple.filesystems.tmpfs";
static const char k2[] __attribute__((section(".text"))) = "com.apple.AppleFSCompression.AppleFSCompressionTypeZlib";
static const char k3[] __attribute__((section(".text"))) = "com.apple.AppleFSCompression.AppleFSCompressionTypeDataless";
/* fskitd refuses to start without the LiveFS kext, and diskarbitrationd then blocks waiting for it */
static const char k4[] __attribute__((section(".text"))) = "com.apple.filesystems.lifs";
static const char fmt[] __attribute__((section(".text"))) = "anx loadkext %s: %d\n";
static const char fmt2[] __attribute__((section(".text"))) = "anx sbx: %d\n";
static const char fmt3[] __attribute__((section(".text"))) = "anx uuid: %p\n";
static const char nm[] __attribute__((section(".text"))) = "Sandbox";
/* the policy names libquarantine and the entitlement checks look for */
static const char qn[] __attribute__((section(".text"))) = "Quarantine";
/* security.mac.sandbox.sentinel: libsandbox reads it to build extension tokens (cfprefsd exits 254 without it) */
/* libxpc asks __mac_syscall("AMFI", 0x66, ...) whether a peer matches its launch constraint; Dock aborts without it */
static const char an[] __attribute__((section(".text"))) = "AMFI";
static const char sn[] __attribute__((section(".text"))) = "sandbox";
static const char sen[] __attribute__((section(".text"))) = "sentinel";
static const char fmt_n[] __attribute__((section(".text"))) = "N";
static const char fmt_a[] __attribute__((section(".text"))) = "A";
static const char sentinel[] __attribute__((section(".text"))) = "anathema-sandbox-sentinel-0001";
/* shortcut: one fixed extension token for every sandbox_extension_issue call (secinitd, containermanagerd) */
static const char tok[] __attribute__((section(".text"))) =
	"00000000;00;0;0;0;0;anathema;01;0;0;0;/";
static const char tmp[] __attribute__((section(".text"))) = "/tmp";

static int sbx_syscall(void *p, int call, void *arg)
{
	u64 a[8];
	u64 uarg = (u64)arg;
	unsigned char *volatile base = (unsigned char *)SBXBASE;
	/* base + 0x1a00: [0..255] ring of pids that entered a sandbox (calls 0/1), [256] next slot.
	 * shortcut: pids are never removed on exit, so a reused pid counts as sandboxed and more than
	 * 256 sandboxed processes push the oldest out; a real policy would track the proc label */
	int *seen = (int *)(base + 0x1a00);
	if (call == 0 || call == 1) {
		int pid = ((int (*)(void *))PROC_PID)(p);
		for (int i = 0; i < 256; i++)
			if (seen[i] == pid)
				return 0;
		seen[__atomic_fetch_add((unsigned int *)&seen[256], 1u, __ATOMIC_RELAXED) & 255] = pid;
		return 0;
	}
	if (call == 2 || call == 4) {
		/* call 2: +0 result ptr, +8 pid, +0x10 operation (NULL asks "is pid sandboxed")
		 * call 4: +0 pid, +8 pidversion, +0x10 buffer, +0x18 bufsize, +0x20 by-audit-token (ignored) */
		if (((int (*)(u64, void *, u64))COPYIN)(uarg, a, call == 2 ? 0x18 : 0x28))
			return 14;
		int pid = (int)a[call == 2], hit = 0;
		for (int i = 0; i < 256; i++)
			if (pid > 0 && seen[i] == pid)
				hit = 1;
		if (call == 4)
			/* shortcut: one shared "/tmp" container for every sandboxed pid (PlugInKit checks strlen >= 2) */
			return !hit ? 22 : a[3] < 5 ? 63 : ((int (*)(const void *, u64, u64))COPYOUT)(tmp, a[2], 5) ? 14 : 0;
		if (!a[2] && a[0])
			return ((int (*)(const void *, u64, u64))COPYOUT)(&hit, a[0], 4) ? 14 : 0;
		return 0;
	}
	if (call == 0x66) {
		/* AMFI launch-constraint match: error_code 0 (AICMR_MATCH) into the result at args + 0x30 */
		int z = 0;
		if (((int (*)(u64, void *, u64))COPYIN)(uarg, a, 0x40))
			return 14;
		return a[6] && ((int (*)(const void *, u64, u64))COPYOUT)(&z, a[6], 4) ? 14 : 0;
	}
	if (call >= 0x5f && call <= 0x68)
		return 103; /* ENOPOLICY, as without the AMFI stand-in */
	if (call == 5) {
		/* sandbox_extension_issue_*: the token goes to the caller's buffer at args + 0x20.
		 * shortcut: the caller's buffer size is not checked (which argument holds it is not known);
		 * the token is 40 bytes with its NUL */
		if (((int (*)(u64, void *, u64))COPYIN)(uarg, a, 0x38))
			return 14;
		if (a[4] && ((int (*)(const void *, u64, u64))COPYOUT)(tok, a[4], sizeof tok))
			return 14;
		return 0;
	}
	return 0;
}

/* mpo_vnode_check_signature (ops + 0x980): without AMFI no MAC policy marks a signed binary
 * CS_VALID | CS_SIGNED | CS_PLATFORM_BINARY, so csb_platform_binary and p_csflags stay 0. */
static int sbx_vnode_check_signature(
	void *vp, void *vlabel, int cpu_type, void *cs_blob,
	unsigned int *cs_flags, unsigned int *signer_type,
	int flags, unsigned int platform,
	char **fatal_failure_desc, unsigned long *fatal_failure_desc_len)
{
	(void)vp;
	(void)vlabel;
	(void)cpu_type;
	(void)cs_blob;
	(void)signer_type;
	(void)flags;
	(void)platform;
	(void)fatal_failure_desc;
	(void)fatal_failure_desc_len;
	if (cs_flags)
		*cs_flags |= 0x24000001u;
	return 0;
}

static void register_sandbox(void)
{
	/* volatile: keeps the compiler from folding SBXBASE + offset into new constants the loader cannot relocate */
	unsigned char *volatile base = (unsigned char *)SBXBASE;
	unsigned char *conf = base;
	unsigned char *ops = conf + 0x60;
	*(const char **)(conf + 0x0) = nm;
	*(const char **)(conf + 0x8) = nm;
	*(void **)(conf + 0x20) = ops;
	*(void **)(ops + 0x3a8) = (void *)sbx_syscall;
	*(void **)(ops + 0x980) = (void *)sbx_vnode_check_signature;
	int r = ((reg_t)MAC_POLICY_REGISTER)(conf, conf + 0x50, 0);
	((int (*)(const char *, ...))KPRINTF)(fmt2, r);
	/* the Quarantine stand-in shares the sandbox ops table */
	unsigned char *q = conf + 0x1800;
	*(const char **)(q + 0x0) = qn;
	*(const char **)(q + 0x8) = qn;
	*(void **)(q + 0x20) = ops;
	((reg_t)MAC_POLICY_REGISTER)(q, q + 0x50, 0);
	/* the AMFI stand-in shares it too (its call numbers 0x5f-0x68 do not collide with the sandbox's) */
	unsigned char *am = conf + 0x1900;
	*(const char **)(am + 0x0) = an;
	*(const char **)(am + 0x8) = an;
	*(void **)(am + 0x20) = ops;
	((reg_t)MAC_POLICY_REGISTER)(am, am + 0x50, 0);
	/* sysctl node security.mac.sandbox and the string leaf sentinel (struct sysctl_oid, 0x50 bytes each) */
	unsigned char *node = conf + 0x1000, *leaf = conf + 0x1060, *kids = conf + 0x10c0;
	char *val = (char *)(conf + 0x10d0);
	for (int i = 0; i < 30; i++)
		val[i] = sentinel[i];
	val[30] = 0;
	*(void **)(kids) = 0;
	*(void **)(node + 0x00) = (void *)SYSCTL_SECURITY_MAC_CHILDREN;
	*(u64 *)(node + 0x10) = 0x80c00001ffffffffull;
	*(void **)(node + 0x18) = kids;
	*(const char **)(node + 0x28) = sn;
	*(const char **)(node + 0x38) = fmt_n;
	*(const char **)(node + 0x40) = sn;
	*(u64 *)(node + 0x48) = 1;
	*(void **)(leaf + 0x00) = kids;
	*(u64 *)(leaf + 0x10) = 0x80c00003ffffffffull;
	*(void **)(leaf + 0x18) = val;
	*(int *)(leaf + 0x20) = 0x1f;
	*(const char **)(leaf + 0x28) = sen;
	*(void **)(leaf + 0x30) = (void *)SYSCTL_HANDLE_STRING;
	*(const char **)(leaf + 0x38) = fmt_a;
	*(const char **)(leaf + 0x40) = sen;
	*(u64 *)(leaf + 0x48) = 1;
	((void (*)(void *))SYSCTL_REGISTER_OID)(node);
	((void (*)(void *))SYSCTL_REGISTER_OID)(leaf);
}

/* x86 XNU publishes IOPlatformUUID and IOPlatformSerialNumber only from registerNVRAMController(), which never
 * runs without an NVRAM driver; xboot's PLATFORM_UUID_PATCHES lets this call get past the done flag */
static void publish_platform_uuid(void)
{
	void *plat = ((void *(*)(void))IO_SERVICE_GET_PLATFORM)();
	((int (*)(const char *, ...))KPRINTF)(fmt3, plat);
	if (plat)
		((void (*)(void *))PE_PUBLISH_UUID_SERIAL)(plat);
}

static void one(const char *id)
{
	int r = ((load_t)LOAD_KEXT)(id, 0, 0, 0, 2, 0);
	((int (*)(const char *, ...))KPRINTF)(fmt, id, r);
}

void anx_loadkexts(void)
{
	register_sandbox();
	one(k1);
	one(k2);
	one(k3);
	one(k4);
	publish_platform_uuid();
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
	"1: .quad 0xffffff80007e0bc6\n"
	".text\n");
