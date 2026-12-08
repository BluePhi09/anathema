typedef unsigned long u64;

#define LOAD_KEXT 0xffffff800098d110ul
#define KPRINTF 0xffffff8000299770ul
#define MAC_POLICY_REGISTER 0xffffff8000ac26e0ul
#define SBXBASE 0xaabbccddeeff1122ul
#define SYSCTL_REGISTER_OID 0xffffff8000816d40ul
#define SYSCTL_HANDLE_STRING 0xffffff80008175a0ul
#define SYSCTL_SECURITY_MAC_CHILDREN 0xffffff80011885c8ul

/* 27.3 (26C5056a) kernel functions the Quarantine responsibility answers use; a host test defines its own */
#ifndef COPYIN
#define COPYIN 0xffffff80003f57d0ul
#define COPYOUT 0xffffff80003f5980ul
#define COPYOUTSTR 0xffffff8000960680ul
#define PROC_FIND 0xffffff80007f8460ul
#define PROC_RELE 0xffffff80007f8720ul
#define PROC_PIDVERSION 0xffffff80007f8eb0ul
#define PROC_UNIQUEID 0xffffff80007f8050ul
#define PROC_TASK 0xffffff80007fb050ul
#define TASK_GET_AUDIT_TOKEN 0xffffff80002c8820ul
#define PROC_PIDPATHINFO_INTERNAL 0xffffff800089b810ul
#define CSPROC_GET_TEAMID 0xffffff80007bf870ul
#define CS_IDENTITY_GET 0xffffff80007c0350ul
#define CSPROC_GET_BLOB 0xffffff80007bf580ul
#define CSPROC_GET_PLATFORM_BINARY 0xffffff80007bf9e0ul
#define PROC_CSFLAGS 0xffffff80007fa240ul
#define PROC_PLATFORM 0xffffff80007fa3f0ul
#define PROC_SDK 0xffffff80007fa510ul
#endif

typedef int (*load_t)(const char *, int, int, unsigned short, unsigned short, void *);
typedef int (*reg_t)(void *, void *, void *);
typedef void *(*pfn_t)(void *);
typedef int (*ifn_t)(void *);
#define copyin(u, k, n) ((int (*)(u64, void *, u64))COPYIN)(u, k, n)
#define copyout(k, u, n) ((int (*)(const void *, u64, u64))COPYOUT)(k, u, n)

static const char k1[] __attribute__((section(".text"))) = "com.apple.filesystems.tmpfs";
static const char k2[] __attribute__((section(".text"))) = "com.apple.AppleFSCompression.AppleFSCompressionTypeZlib";
static const char k3[] __attribute__((section(".text"))) = "com.apple.AppleFSCompression.AppleFSCompressionTypeDataless";
/* fskitd refuses to start without the LiveFS kext, and diskarbitrationd then blocks waiting for it */
static const char k4[] __attribute__((section(".text"))) = "com.apple.filesystems.lifs";
static const char fmt[] __attribute__((section(".text"))) = "anx loadkext %s: %d\n";
static const char fmt2[] __attribute__((section(".text"))) = "anx sandbox stand-in registered: %d\n";
static const char nm[] __attribute__((section(".text"))) = "Sandbox";
static const char fn[] __attribute__((section(".text"))) = "Sandbox stand-in";
/* the policy names libquarantine and the entitlement checks look for */
static const char qn[] __attribute__((section(".text"))) = "Quarantine";
static const char qfn[] __attribute__((section(".text"))) = "Quarantine stand-in";
/* security.mac.sandbox.sentinel: libsandbox reads it to build extension tokens (cfprefsd exits 254 without it) */
static const char sn[] __attribute__((section(".text"))) = "sandbox";
static const char sen[] __attribute__((section(".text"))) = "sentinel";
static const char fmt_n[] __attribute__((section(".text"))) = "N";
static const char fmt_a[] __attribute__((section(".text"))) = "A";
static const char sentinel[] __attribute__((section(".text"))) = "anathema-sandbox-sentinel-0001";

__attribute__((noinline)) static int put(u64 uaddr, u64 v, u64 n)
{
	return uaddr ? copyout(&v, uaddr, n) : 0;
}

/* a[i] points at a u64 buffer size, a[i + 1] at the buffer; the size comes back as bytes written (0: none) */
static int str(const u64 *a, int i, const char *s)
{
	u64 cap = 0, done = 0;
	if (!a[i] || !a[i + 1] || copyin(a[i], &cap, 8) || !cap)
		return 0;
	int e = s ? ((int (*)(const char *, u64, u64, u64 *))COPYOUTSTR)(s, a[i + 1], cap, &done) : 0;
	return e ? e : put(a[i], done, 8);
}

/*
 * Quarantine 0xb4 (pid responsible for pid) and 0xb6 (responsible audit token and identity), argument layout from
 * libquarantine __qtn_syscall_responsibility_get2/get3 and the 27.3 Quarantine kext. Nothing tracks responsibility
 * without that kext, so each process is responsible for itself. Answering 0 without filling the buffers left tccd
 * with an uninitialized token ("Failed to create attribution chain"), so every TCC check failed.
 * 0xb6: a[0] pid, a[1] pidversion, a[2] audit token out, a[3]/a[4] path, a[6]/a[7] team id, a[8]/a[9] signing id,
 * a[11] platform binary, a[12]/a[13] entitlements xml, a[17] platform, a[18] sdk, a[19] csflags; 0xb4 uses a[0..4]
 * (a[1] pid out, a[2] unique id out, a[3]/a[4] path). Fields left out (uuid, fs ids) stay as the caller zeroed them.
 * shortcut: no same-uid or PRIV_GLOBAL_PROC_INFO check like the real kext, add one if untrusted callers matter.
 */
static int resp(int call, u64 uarg)
{
	u64 a[25];
	char path[1024];
	int r, e = copyin(uarg, a, call == 0xb4 ? 0x28 : 0xc8);
	if (e)
		return e;
	void *p = ((pfn_t)PROC_FIND)((void *)a[0]);
	if (!p)
		return 3;
	void *t = ((pfn_t)PROC_TASK)(p);
	if (call == 0xb4) {
		e = put(a[1], a[0], 8) ?: put(a[2], ((u64 (*)(void *))PROC_UNIQUEID)(p), 8);
	} else if (!t || (int)a[1] != ((ifn_t)PROC_PIDVERSION)(p)) {
		e = 3;
	} else {
		unsigned tok[8];
		((void (*)(void *, unsigned *))TASK_GET_AUDIT_TOKEN)(t, tok);
		u64 fl = 0;
		((int (*)(void *, u64 *))PROC_CSFLAGS)(p, &fl);
		e = (a[2] ? copyout(tok, a[2], 32) : 0) ?: str(a, 6, ((pfn_t)CSPROC_GET_TEAMID)(p)) ?:
			str(a, 8, ((pfn_t)CS_IDENTITY_GET)(p)) ?: put(a[11], ((ifn_t)CSPROC_GET_PLATFORM_BINARY)(p) != 0, 8) ?:
			put(a[17], ((ifn_t)PROC_PLATFORM)(p), 4) ?: put(a[18], ((ifn_t)PROC_SDK)(p), 4) ?: put(a[19], fl, 8);
		/* the entitlement xml unverified, like the amfi stand-in: cs_blob+0xc0 is a blob with an 8 byte header */
		unsigned char *b = ((pfn_t)CSPROC_GET_BLOB)(p);
		b = b ? *(unsigned char **)(b + 0xc0) : 0;
		u64 n = b ? __builtin_bswap32(*(unsigned *)(b + 4)) : 0, cap = 0;
		n = n > 8 ? n - 8 : 0;
		/* ERANGE with the needed size makes libquarantine retry with a larger buffer */
		if (!e && a[12] && a[13])
			e = copyin(a[12], &cap, 8) ?: put(a[12], n, 8) ?: (n > cap ? 34 : n ? copyout(b + 8, a[13], n) : 0);
	}
	if (!e)
		e = str(a, 3, ((int (*)(void *, u64, char *, unsigned, int *))PROC_PIDPATHINFO_INTERNAL)(p, 0, path, sizeof path, &r) ? 0 : path);
	((void (*)(void *))PROC_RELE)(p);
	return e;
}

static int sbx_syscall(void *p, int call, u64 arg)
{
	(void)p;
	if (call == 0xb4 || call == 0xb6)
		return resp(call, arg);
	return call == 4 ? 22 : 0;
}

static void register_sandbox(void)
{
	/* volatile: keeps the compiler from folding SBXBASE + offset into new constants the loader cannot relocate */
	unsigned char *volatile base = (unsigned char *)SBXBASE;
	unsigned char *conf = base;
	unsigned char *ops = conf + 0x60;
	*(const char **)(conf + 0x0) = nm;
	*(const char **)(conf + 0x8) = fn;
	*(void **)(conf + 0x20) = ops;
	*(void **)(ops + 0x3a8) = (void *)sbx_syscall;
	int r = ((reg_t)MAC_POLICY_REGISTER)(conf, conf + 0x50, 0);
	((int (*)(const char *, ...))KPRINTF)(fmt2, r);
	/* the Quarantine stand-in shares the sandbox ops table; conf + 0xc00..0x1800 stays free, the loader puts this blob there */
	unsigned char *q = conf + 0x1800;
	*(const char **)(q + 0x0) = qn;
	*(const char **)(q + 0x8) = qfn;
	*(void **)(q + 0x20) = ops;
	((reg_t)MAC_POLICY_REGISTER)(q, q + 0x50, 0);
	/* sysctl node security.mac.sandbox and the string leaf sentinel (struct sysctl_oid, 0x50 bytes each) */
	unsigned char *node = conf + 0xb00, *leaf = conf + 0xb60, *kids = conf + 0xbc0;
	char *val = (char *)(conf + 0xbd0);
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
	"1: .quad 0xffffff80007e7cf6\n"
	".text\n");
