// SPDX-License-Identifier: MIT
// shaderjob.mm: "metalshaders", root's job. Has the pipelines that macOS's own programs use compiled for the card in this PC,
// once per card, driver and build of the layer, so that no program has to do it while somebody waits, and no program needs a cache of
// its own that a user could write. What it writes: shared_format.h. Who reads it: shared.mm.
// It takes nothing from anybody. The list (pipelines.txt, beside this program, root's like everything there) names libraries of macOS
// by path and hash, functions, constants and states; the shaders come from those libraries. No environment, no messages, nothing out
// of a user's folder. launchd starts it at every boot; most times there is nothing to do.
// Stages: the list is in the order of what a pipeline saves. The first time, kFirst seconds of processor time are spent on it at once,
// at ordinary priority: at a first login half a dozen programs would compile the same pipelines each for itself. Counted by the clock
// a slow or busy PC got two of them done and everybody compiled again (2026-12-24). The rest only while nobody uses the PC and it isn't on battery, at the lowest
// priority, stopped within a second when somebody comes back. The file is handed out after each part, programs look at it again.
// Two processes: this one keeps the time, the file and the count and never loads a driver; a helper (the same program, "--compile")
// compiles, one pipeline at a time, and tells what came out through a pipe. A helper that crashes, hangs or needs more memory than
// this PC can spare costs one line of the list, nothing else. What comes from outside (a helper killed because others took the memory,
// a PC too busy or a table of open files too full to start one) costs nothing for good: the line is tried again, at a later start too.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include "drivers.h"
#include "shared.h"
#include "shared_format.h"
#include <CommonCrypto/CommonDigest.h>
#include <IOKit/IOKitLib.h>
#include <IOKit/ps/IOPowerSources.h>
#include <IOKit/pwr_mgt/IOPMLib.h>
#include <algorithm>
#include <functional>
#include <atomic>
#include <fcntl.h>
#include <mach/mach.h>
#include <mach/mach_time.h>
#include <map>
#include <os/log.h>
#include <libproc.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <spawn.h>
#include <sstream>
#include <string>
#include <sys/file.h>
#include <sys/resource.h>
#include <sys/sysctl.h>
#include <sys/wait.h>
#include <vector>

#define LIST "/Library/Anathema/Metal-" ANA_METAL_MARK "/pipelines.txt"
static const size_t kMaxList = 16u << 20, kMaxLine = 16384, kMaxLibrary = 256u << 20;
static const uint64_t kMaxPipeline = 300, kMaxWait = 1200; // seconds for one, of processor time and by the clock; none takes twenty
static const int kFull = 9; // the helper's exit code when macOS has no more open files or memory to give
static const uint32_t kMaxAgain = 3; // starts that may leave lines, lost to something outside, to a later one
#ifdef ANA_SHARED_TEST
static const uint64_t kFirst = 5, kFirstAtMost = 60, kIdle = 3; // seconds: the first stage, processor time and by the clock; without a key or the mouse before the rest goes on
#else
static const uint64_t kFirst = 30, kFirstAtMost = 240, kIdle = 60;
#endif
#define SELF "/Library/Anathema/Metal-" ANA_METAL_MARK "/metalshaders"
static uint64_t now() { return clock_gettime_nsec_np(CLOCK_UPTIME_RAW); }

@protocol AnaPrivate
- (void)anaCollect:(void (^)(const uint8_t *key, uint64_t what, const void *data, size_t size, uint64_t ns))f;
- (NSData *)anaDriver;
- (NSString *)anaDriverPath;
- (void)anaMakeVariant:(const int *)v;
- (void)anaMakeSize:(MTLSize)tg tgmem:(const uint32_t *)lengths;
@end

static bool verbose;
static void say(const char *f, ...) __attribute__((format(printf, 1, 2)));
static void say(const char *f, ...)
{
	static os_log_t log = os_log_create("net.summyt.anathema", "metalshaders");
	char b[1024];
	va_list a;
	va_start(a, f);
	vsnprintf(b, sizeof b, f, a);
	va_end(a);
	os_log(log, "%{public}s", b);
	if (verbose) printf("%s\n", b), fflush(stdout);
}

static std::string hexOf(const uint8_t *p, size_t n)
{
	std::string s;
	char h[3];
	for (size_t i = 0; i < n; i++) snprintf(h, sizeof h, "%02x", p[i]), s += h;
	return s;
}
static void sha(const void *p, size_t n, uint8_t out[32]) { CC_SHA256(p, (CC_LONG)n, out); }

// a file that only root can have written, read once: what is checked is what is used. false: errno may say why
static bool readRoots(const char *path, size_t most, std::vector<char> &out)
{
	errno = 0;
	if (!anaOnlyRootWrites(path)) return false;
	int fd = open(path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC);
	struct stat st;
	bool ok = fd >= 0 && !fstat(fd, &st) && S_ISREG(st.st_mode) && st.st_uid == 0 && !(st.st_mode & (S_IWGRP | S_IWOTH)) && st.st_size >= 0 && (uint64_t)st.st_size <= most;
	if (ok) out.resize((size_t)st.st_size);
	for (size_t at = 0; ok && at < out.size();) {
		ssize_t n = read(fd, out.data() + at, std::min<size_t>(out.size() - at, 1u << 30));
		if (n <= 0) ok = false;
		else at += (size_t)n;
	}
	const int e = errno;
	if (fd >= 0) close(fd);
	errno = e;
	return ok;
}

// ---- the list ----
// L N SHA256 PATH                                      library N
// v COLOURS(8) DEPTH STENCIL TOPOLOGY FILL CLIP | V F ...   a pipeline for drawing (recorder.mm; a function is N:NAME or N:NAME[constants])
// c X Y Z [LENGTH...] | FUNCTION                       one for computing
struct Line {
	std::string recipe;
	std::vector<std::vector<int64_t>> forms; // of one recipe, next to each other in the list
	bool compute;
};
struct List {
	std::map<std::string, std::pair<std::string, std::string>> libraries; // N -> hash, path
	std::vector<Line> lines;
	uint8_t hash[32];
};

static bool readList(List &l)
{
	std::vector<char> text;
	if (!readRoots(LIST, kMaxList, text)) return false;
	sha(text.data(), text.size(), l.hash);
	size_t forms = 0;
	for (size_t at = 0; at < text.size();) {
		size_t end = at;
		while (end < text.size() && text[end] != '\n') end++;
		std::string s(text.data() + at, end - at);
		at = end + 1;
		if (s.empty() || s[0] == '#' || s.size() > kMaxLine) continue;
		std::istringstream in(s.substr(1));
		if (s[0] == 'L') {
			std::string n, h, p;
			if (in >> n >> h && std::getline(in >> std::ws, p) && h.size() == 64) l.libraries[n] = {h, p};
			continue;
		}
		const size_t bar = s.find(" | ");
		if ((s[0] != 'v' && s[0] != 'c') || bar == std::string::npos || forms >= kAnaSharedMaxEntries) continue;
		std::istringstream num(s.substr(1, bar - 1));
		std::vector<int64_t> f;
		for (int64_t x; num >> x;) f.push_back(x);
		const bool compute = s[0] == 'c';
		if (compute ? f.size() < 3 || f.size() > 3 + 31 : f.size() != 13) continue;
		std::string r = s.substr(bar + 3);
		if (l.lines.empty() || l.lines.back().recipe != r || l.lines.back().compute != compute) l.lines.push_back({r, {}, compute});
		l.lines.back().forms.push_back(f);
		forms++;
	}
	return !l.lines.empty();
}

static size_t constantSize(NSUInteger type) // as in recorder.mm
{
	const struct { NSUInteger first; size_t size; } kinds[] = { { MTLDataTypeFloat, 4 }, { MTLDataTypeHalf, 2 }, { MTLDataTypeInt, 4 }, { MTLDataTypeUInt, 4 }, { MTLDataTypeShort, 2 },
		{ MTLDataTypeUShort, 2 }, { MTLDataTypeChar, 1 }, { MTLDataTypeUChar, 1 }, { MTLDataTypeBool, 1 } };
	for (const auto &k : kinds)
		if (type >= k.first && type < k.first + 4) return k.size * (type - k.first == 2 ? 4 : type - k.first + 1);
	return 0;
}

struct Maker {
	id<MTLDevice> dev;
	const List &list;
	std::map<std::string, id<MTLLibrary>> libs;
	std::map<std::string, id<MTLFunction>> made;
	bool later = false; // the line in work failed for want of something (a full table of open files, the card's memory): not its fault

	id<MTLLibrary> library(const std::string &n)
	{
		auto have = libs.find(n);
		if (have != libs.end()) return have->second;
		id<MTLLibrary> l = nil;
		auto it = list.libraries.find(n);
		if (it != list.libraries.end()) {
			const std::string &hash = it->second.first, &path = it->second.second;
			std::vector<char> data;
			uint8_t h[32];
			// a framework's Resources is a link into Versions: what counts is where it leads, and what is in it
			char real[PATH_MAX];
			errno = 0;
			bool full = false;
#ifdef ANA_SHARED_TEST
			full = !access("/private/var/tmp/ana-no-library", F_OK), errno = full ? ENFILE : 0;
#endif
			if (full || !realpath(path.c_str(), real) || (strncmp(real, "/System/", 8) && strncmp(real, "/usr/", 5)) || !readRoots(real, kMaxLibrary, data)) {
				// any user can fill the table of open files: then no line has a chance, and none is to blame
				if (errno == ENFILE || errno == EMFILE || errno == ENOMEM) _exit(kFull);
				say("%s: could not be read, or is not root's", path.c_str());
				later = true;
				return nil;
			} else if (sha(data.data(), data.size(), h), hexOf(h, 32) != hash)
				say("%s: another version than the list's, left out", path.c_str());
			else {
				NSError *e = nil;
				dispatch_data_t d = dispatch_data_create(data.data(), data.size(), nullptr, DISPATCH_DATA_DESTRUCTOR_DEFAULT); // copies
				l = [dev newLibraryWithData:d error:&e];
				if (!l) say("%s: %s", path.c_str(), e.localizedDescription.UTF8String ?: "no library");
			}
		}
		return libs[n] = l;
	}

	id<MTLFunction> function(const std::string &s)
	{
		auto have = made.find(s);
		if (have != made.end()) return have->second;
		id<MTLFunction> f = nil;
		const size_t colon = s.find(':'), b = s.find('[');
		id<MTLLibrary> l = colon == std::string::npos ? nil : library(s.substr(0, colon));
		if (l && b == std::string::npos) f = [l newFunctionWithName:@(s.c_str() + colon + 1)];
		else if (l && s.back() == ']') {
			NSString *base = @(s.substr(colon + 1, b - colon - 1).c_str());
			id<MTLFunction> plain = [l newFunctionWithName:base];
			MTLFunctionConstantValues *v = [MTLFunctionConstantValues new];
			std::istringstream in(s.substr(b + 1, s.size() - b - 2));
			bool ok = plain != nil;
			for (std::string one; ok && std::getline(in, one, ',');) {
				uint8_t bytes[16] = {};
				if (one == "*") { // all the others are zero; comes first
					for (MTLFunctionConstant *c in plain.functionConstantsDictionary.allValues) [v setConstantValue:bytes type:c.type withName:c.name];
					continue;
				}
				// from the end: RenderBox's constants have colons in their names (RB::Shader::Constant::_shader_state)
				const size_t c2 = one.rfind(':'), c1 = c2 == std::string::npos || !c2 ? std::string::npos : one.rfind(':', c2 - 1);
				if (c1 == std::string::npos) { ok = false; break; }
				const std::string hex = one.substr(c2 + 1);
				const NSUInteger type = strtoul(one.c_str() + c1 + 1, nullptr, 10);
				ok = constantSize(type) && hex.size() == 2 * constantSize(type);
				for (size_t i = 0; ok && i < hex.size() / 2; i++) bytes[i] = (uint8_t)strtoul(hex.substr(2 * i, 2).c_str(), nullptr, 16);
				if (ok) [v setConstantValue:bytes type:(MTLDataType)type withName:@(one.substr(0, c1).c_str())];
			}
			if (ok) f = [l newFunctionWithName:base constantValues:v error:nil];
		}
		return later ? nil : made[s] = f;
	}

	MTLRenderPipelineDescriptor *descriptor(const std::string &recipe)
	{
		std::istringstream in(recipe);
		std::string v, f, kind;
		NSUInteger samples, topology, raster, a2c, a2o, depth, stencil;
		if (!(in >> v >> f >> samples >> topology >> raster >> a2c >> a2o >> depth >> stencil)) return nil;
		MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
		d.vertexFunction = function(v);
		if (f != "-") d.fragmentFunction = function(f);
		if (!d.vertexFunction || (f != "-" && !d.fragmentFunction)) return nil;
		d.rasterSampleCount = samples;
		d.inputPrimitiveTopology = (MTLPrimitiveTopologyClass)topology;
		d.rasterizationEnabled = raster != 0;
		d.alphaToCoverageEnabled = a2c != 0;
		d.alphaToOneEnabled = a2o != 0;
		d.depthAttachmentPixelFormat = (MTLPixelFormat)depth;
		d.stencilAttachmentPixelFormat = (MTLPixelFormat)stencil;
		MTLVertexDescriptor *vd = nil;
		while (in >> kind) {
			NSUInteger i, x[9] = {};
			const int n = kind == "c" ? 9 : kind == "a" || kind == "l" ? 3 : -1;
			if (n < 0 || !(in >> i) || i >= (kind == "c" ? 8u : 31u)) return nil;
			for (int k = 0; k < n; k++)
				if (!(in >> x[k])) return nil;
			if (kind == "c") {
				MTLRenderPipelineColorAttachmentDescriptor *c = d.colorAttachments[i];
				c.pixelFormat = (MTLPixelFormat)x[0];
				c.blendingEnabled = x[1] != 0;
				c.rgbBlendOperation = (MTLBlendOperation)x[2];
				c.alphaBlendOperation = (MTLBlendOperation)x[3];
				c.sourceRGBBlendFactor = (MTLBlendFactor)x[4];
				c.destinationRGBBlendFactor = (MTLBlendFactor)x[5];
				c.sourceAlphaBlendFactor = (MTLBlendFactor)x[6];
				c.destinationAlphaBlendFactor = (MTLBlendFactor)x[7];
				c.writeMask = (MTLColorWriteMask)x[8];
				continue;
			}
			if (!vd) vd = [MTLVertexDescriptor vertexDescriptor];
			if (kind == "a") {
				vd.attributes[i].format = (MTLVertexFormat)x[0];
				vd.attributes[i].offset = x[1];
				vd.attributes[i].bufferIndex = x[2];
			} else {
				vd.layouts[i].stride = x[0];
				vd.layouts[i].stepFunction = (MTLVertexStepFunction)x[1];
				vd.layouts[i].stepRate = x[2];
			}
		}
		d.vertexDescriptor = vd;
		return d;
	}

	bool make(const Line &l)
	{
		if (l.compute) {
			id<MTLFunction> f = function(l.recipe);
			id p = f ? [dev newComputePipelineStateWithFunction:f error:nil] : nil;
			for (auto &x : l.forms) {
				uint32_t lengths[31] = {};
				for (size_t k = 3; k < x.size(); k++) lengths[k - 3] = (uint32_t)x[k];
				[p anaMakeSize:MTLSizeMake((NSUInteger)x[0], (NSUInteger)x[1], (NSUInteger)x[2]) tgmem:lengths];
			}
			later |= f && !p;
			return p != nil;
		}
		MTLRenderPipelineDescriptor *d = descriptor(l.recipe);
		id p = d ? [dev newRenderPipelineStateWithDescriptor:d error:nil] : nil;
		for (auto &x : l.forms) {
			int v[13];
			for (int k = 0; k < 13; k++) v[k] = (int)x[(size_t)k];
			[p anaMakeVariant:v];
		}
		later |= d && !p;
		return p != nil;
	}
};

// ---- the file ----
struct Entry {
	AnaSharedEntry e;
	std::vector<char> data;
};

static bool writeAll(int fd, const void *p, size_t n)
{
	for (size_t at = 0; at < n;) {
		ssize_t w = write(fd, (const char *)p + at, n - at);
		if (w <= 0) return false;
		at += (size_t)w;
	}
	return true;
}

static bool writeFile(int dir, const std::string &name, AnaSharedHeader h, std::map<std::string, Entry> &entries)
{
	std::vector<AnaSharedEntry> index;
	uint64_t at = sizeof h + entries.size() * sizeof(AnaSharedEntry);
	for (auto &i : entries) i.second.e.offset = at, at += i.second.e.size, index.push_back(i.second.e); // a map is in the order of its keys
	h.count = (uint32_t)index.size();
	anaIndexSha(h, index.data(), h.indexSha);
	const std::string tmp = name + ".new";
	unlinkat(dir, tmp.c_str(), 0); // of a try that was cut off; nobody but root can have put one here, and only one of us runs
	int fd = openat(dir, tmp.c_str(), O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0644);
	bool ok = fd >= 0 && writeAll(fd, &h, sizeof h) && writeAll(fd, index.data(), index.size() * sizeof index[0]);
	for (auto &i : entries) ok = ok && writeAll(fd, i.second.data.data(), i.second.data.size());
	// The disk is made to write it down only when it is whole. The parts are for programs that look now, while somebody logs in and the
	// disk has enough to do; what a power cut leaves of one fails its hashes, for the reader and for judge(), and is made again.
	if (h.complete) ok = ok && !fcntl(fd, F_FULLFSYNC);
	if (fd >= 0) close(fd);
	ok = ok && !renameat(dir, tmp.c_str(), dir, name.c_str());
	if (!ok) say("the file could not be written: %s", strerror(errno)), unlinkat(dir, tmp.c_str(), 0);
	return ok;
}

// 2: nothing to do; 1: only the driver file's dates are others, its bytes are the same (entries is filled); 0: to be made
static int judge(const std::string &path, const AnaSharedHeader &want, std::map<std::string, Entry> &entries, uint32_t &next, AnaSharedHeader &got)
{
	std::vector<char> b;
	struct stat st;
	if (lstat(path.c_str(), &st) || !readRoots(path.c_str(), kAnaSharedMaxFile, b) || b.size() < sizeof(AnaSharedHeader)) return 0;
	AnaSharedHeader h;
	memcpy(&h, b.data(), sizeof h);
	if (memcmp(h.magic, want.magic, sizeof h.magic) || memcmp(h.mark, want.mark, sizeof h.mark) || h.vendor != want.vendor || h.device != want.device ||
	    memcmp(h.cacheUuid, want.cacheUuid, sizeof h.cacheUuid) || memcmp(h.driverSha, want.driverSha, 32) || memcmp(h.listSha, want.listSha, 32) || memcmp(h.macos, want.macos, sizeof h.macos) ||
	    memcmp(h.driver.uuid, want.driver.uuid, 16) || h.count > kAnaSharedMaxEntries || sizeof h + (uint64_t)h.count * sizeof(AnaSharedEntry) > b.size())
		return 0;
	uint8_t s[32];
	std::vector<AnaSharedEntry> index(h.count);
	memcpy(index.data(), b.data() + sizeof h, h.count * sizeof index[0]);
	anaIndexSha(h, index.data(), s);
	if (memcmp(s, h.indexSha, 32)) return 0;
	for (uint32_t k = 0; k < h.count; k++) {
		Entry e;
		e.e = index[k];
		if (e.e.offset > b.size() || e.e.size > b.size() - e.e.offset) return 0;
		e.data.assign(b.data() + e.e.offset, b.data() + e.e.offset + e.e.size);
		sha(e.data.data(), e.data.size(), s);
		if (memcmp(s, e.e.sha, 32)) return 0;
		entries[std::string((const char *)e.e.key, 32)] = std::move(e);
	}
	next = h.next, got.again = h.again, got.rest = h.rest;
	return memcmp(&h.driver, &want.driver, sizeof h.driver) ? 1 : 2;
}

// Tries are counted before the work and forgotten after it: a driver that hangs or a program that crashes here does so twice, not at
// every start. An installation makes the folder new, and the count with it.
static int triesBefore(int dir, const std::string &name, const std::string &what, bool done)
{
	char b[160] = "";
	int fd = openat(dir, name.c_str(), O_RDONLY | O_NOFOLLOW | O_CLOEXEC), n = 0;
	if (fd >= 0) {
		ssize_t r = read(fd, b, sizeof b - 1);
		b[r > 0 ? r : 0] = 0;
		close(fd);
	}
	if (!strncmp(b, what.c_str(), what.size())) n = atoi(b + what.size());
	unlinkat(dir, name.c_str(), 0);
	if (done) return n;
	std::string now = what + " " + std::to_string(n + 1) + "\n";
	fd = openat(dir, name.c_str(), O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0644);
	const bool ok = fd >= 0 && writeAll(fd, now.data(), now.size()) && !fcntl(fd, F_FULLFSYNC);
	if (fd >= 0) close(fd);
	return ok ? n : 99;
}

// ---- the helper: "--compile" ----
// Tells on kOut, one record after the other: D the header (card, driver, list) and how many recipes there are; B a recipe begins;
// P a pipeline (key, time, what, data); E the recipe is done (0: can't be made, 1: made, 2: not now). Reads the first recipe's number on 0, once.
static const int kOut = 3;
struct Record {
	uint32_t kind, size; // size: of what follows
};

static void tell(uint32_t kind, const void *a, size_t na, const void *b = nullptr, size_t nb = 0)
{
	const Record r{kind, (uint32_t)(na + nb)};
	if (!writeAll(kOut, &r, sizeof r) || !writeAll(kOut, a, na) || !writeAll(kOut, b, nb)) _exit(5); // nobody listens any more
}

static uint64_t footprint()
{
	task_vm_info_data_t v;
	mach_msg_type_number_t n = TASK_VM_INFO_COUNT;
	return task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&v, &n) ? 0 : std::max<uint64_t>(v.phys_footprint, v.resident_size);
}

// An eighth of the memory: 512 MB on a PC with 4 GB, at most 2 GB. Looked at ten times a second, one shader's compile grows slower
static uint64_t mostMemory()
{
	uint64_t ram = 0;
	size_t n = sizeof ram;
	sysctlbyname("hw.memsize", &ram, &n, nullptr, 0);
	return std::min<uint64_t>(std::max<uint64_t>(ram / 8, 512u << 20), 2ull << 30);
}

static int helper(bool background)
{
	signal(SIGPIPE, SIG_IGN);
	if (background) setpriority(PRIO_PROCESS, 0, 20), setpriority(PRIO_DARWIN_PROCESS, 0, PRIO_DARWIN_BG);
	setprogname(ANA_SHADERJOB);
	static List list;
	if (!readList(list)) return 6;
	id<MTLDevice> dev = nil;
	for (int i = 0; i < 60 && !(dev = MTLCreateSystemDefaultDevice()); i++) sleep(5); // the card's driver may need a moment after the start
	if (![dev respondsToSelector:@selector(anaCollect:)]) return 7;
#ifndef ANA_SHARED_TEST
	if ([dev.name containsString:@"llvmpipe"]) return 7;
#endif
	id ours = dev;
	if ([ours anaDriver].length != 24 + sizeof(AnaDriverId)) return 8;
	AnaSharedHeader h;
	memset(&h, 0, sizeof h);
	memcpy(h.magic, kAnaSharedMagic, sizeof h.magic);
	memcpy(h.mark, ANA_METAL_MARK, sizeof ANA_METAL_MARK);
	const char *drv = (const char *)[ours anaDriver].bytes;
	memcpy(&h.vendor, drv, 4), memcpy(&h.device, drv + 4, 4), memcpy(h.cacheUuid, drv + 8, 16), memcpy(&h.driver, drv + 24, sizeof h.driver);
	size_t n = sizeof h.macos - 1;
	sysctlbyname("kern.osversion", h.macos, &n, nullptr, 0);
	memcpy(h.listSha, list.hash, 32);
	{
		std::vector<char> d;
		if (!readRoots([ours anaDriverPath].UTF8String, 1u << 30, d)) return 8;
		sha(d.data(), d.size(), h.driverSha);
	}
	const uint32_t total = (uint32_t)list.lines.size();
	uint32_t at = 0;
	tell('D', &h, sizeof h, &total, sizeof total);
	if (read(0, &at, sizeof at) != sizeof at) return 0; // nothing to do

	static uint64_t most = mostMemory();
	pthread_t w;
	pthread_create(&w, nullptr, [](void *) -> void * {
		for (;; usleep(100000))
			if (footprint() > most) _exit(4);
	}, nullptr);
	[ours anaCollect:^(const uint8_t *key, uint64_t what, const void *data, size_t size, uint64_t ns) {
		char head[48];
		memcpy(head, key, 32), memcpy(head + 32, &ns, 8), memcpy(head + 40, &what, 8);
		static std::mutex m;
		std::lock_guard<std::mutex> g(m);
		if (size <= kAnaSharedMaxEntry) tell('P', head, sizeof head, data, size);
	}];
	Maker maker{dev, list};
	for (; at < total; at++) {
		@autoreleasepool {
			tell('B', &at, sizeof at);
#ifdef ANA_SHARED_TEST
			if (!at && !access("/private/var/tmp/ana-kill-line", F_OK)) raise(SIGKILL); // as the memory killer would
#endif
			maker.later = false;
			const uint32_t ok = maker.make(list.lines[at]) ? 1 : maker.later ? 2 : 0;
			if (ok != 1) say("line left out%s: %s", ok ? " for now" : "", list.lines[at].recipe.substr(0, 300).c_str());
			tell('E', &ok, sizeof ok);
		}
		if (footprint() > most / 2) return 0; // a new one goes on, with empty hands
	}
	return 0;
}

// ---- the parent ----
static volatile sig_atomic_t ending;
static std::function<void()> forget = [] {}; // takes the counted try back

struct Helper {
	pid_t pid = 0;
	int in = -1, out = -1;
	std::vector<char> buf;

	bool start(bool background)
	{
		int a[2], b[2];
		if (pipe(a)) return false;
		if (pipe(b)) return close(a[0]), close(a[1]), false;
		posix_spawn_file_actions_t f;
		posix_spawnattr_t t;
		posix_spawn_file_actions_init(&f), posix_spawnattr_init(&t);
		// first out of the way of 0 to 3, then into place
		int r = fcntl(a[0], F_DUPFD_CLOEXEC, 10), w = fcntl(b[1], F_DUPFD_CLOEXEC, 10);
		close(a[0]), close(b[1]);
		posix_spawn_file_actions_adddup2(&f, r, 0);
		posix_spawn_file_actions_addopen(&f, 1, "/dev/null", O_WRONLY, 0);
		if (verbose) posix_spawn_file_actions_adddup2(&f, 2, 2);
		else posix_spawn_file_actions_addopen(&f, 2, "/dev/null", O_WRONLY, 0);
		posix_spawn_file_actions_adddup2(&f, w, kOut);
		posix_spawnattr_setflags(&t, POSIX_SPAWN_CLOEXEC_DEFAULT | POSIX_SPAWN_SETSIGDEF | POSIX_SPAWN_SETSIGMASK);
		sigset_t all, none;
		sigfillset(&all), sigemptyset(&none);
		posix_spawnattr_setsigdefault(&t, &all), posix_spawnattr_setsigmask(&t, &none);
		char self[] = SELF, what[] = "--compile", how[] = "background", *args[] = {self, what, background ? how : nullptr, nullptr}, *env[] = {nullptr};
		const int e = r < 0 || w < 0 ? EMFILE : posix_spawn(&pid, self, &f, &t, args, env);
		posix_spawn_file_actions_destroy(&f), posix_spawnattr_destroy(&t);
		close(r), close(w);
		in = a[1], out = b[0];
		fcntl(in, F_SETFD, FD_CLOEXEC), fcntl(out, F_SETFD, FD_CLOEXEC);
		buf.clear();
		if (!e) return true;
		say("the helper did not start: %s", strerror(e));
		pid = 0;
		stop(false);
		return false;
	}

	// 1: a record; 0: none within a second; -1: the helper is gone
	int next(uint32_t &kind, std::vector<char> &data)
	{
		Record r;
		for (;;) {
			if (buf.size() >= sizeof r) {
				memcpy(&r, buf.data(), sizeof r);
				if (r.size > kAnaSharedMaxEntry + 64) return -1;
				if (buf.size() >= sizeof r + r.size) {
					kind = r.kind;
					data.assign(buf.begin() + sizeof r, buf.begin() + (ptrdiff_t)(sizeof r + r.size));
					buf.erase(buf.begin(), buf.begin() + (ptrdiff_t)(sizeof r + r.size));
					return 1;
				}
			}
			struct pollfd p{out, POLLIN, 0};
			const int n = poll(&p, 1, 1000);
			if (n <= 0) return 0;
			char b[65536];
			const ssize_t got = read(out, b, sizeof b);
			if (got <= 0) return -1;
			buf.insert(buf.end(), b, b + got);
		}
	}

	// Its exit code, or 128 + the signal. A killed one can take a minute to go when the disk or the card is busy: if macOS ends
	// meanwhile, launchd kills this process too, and that is no bad try
	int stop(bool now)
	{
		int st = 0;
		if (in >= 0) close(in);
		if (now && pid) kill(pid, SIGKILL);
		if (out >= 0) close(out);
		uint64_t since = 0;
		bool slow = false, limit = true;
#ifdef ANA_SHARED_TEST // a helper that doesn't go away; with "-old" as it was before there was a limit
		slow = !access("/private/var/tmp/ana-slow-end", F_OK), limit = access("/private/var/tmp/ana-slow-end-old", F_OK) != 0;
#endif
		for (int r; pid && !(r = slow ? 0 : waitpid(pid, &st, WNOHANG)); usleep(20000)) {
			if (!ending || !limit) continue;
			if (!since) since = ::now(), forget(), kill(pid, SIGKILL);
			else if (::now() - since > 5000000000ull) { st = SIGKILL; break; }
		}
		pid = 0, in = out = -1;
		return WIFSIGNALED(st) ? 128 + WTERMSIG(st) : WEXITSTATUS(st);
	}
};

// what a process has used of the processor so far, in ns
static uint64_t usedBy(pid_t pid)
{
	static mach_timebase_info_data_t t;
	if (!t.denom) mach_timebase_info(&t);
	struct rusage_info_v0 r;
	if (!pid || proc_pid_rusage(pid, RUSAGE_INFO_V0, (rusage_info_t *)&r)) return 0;
	return (r.ri_user_time + r.ri_system_time) * t.numer / t.denom;
}

// Nobody at the keyboard or the mouse for a while, no film running, no battery in use, memory left. null: go on
static const char *busy()
{
	CFTypeRef info = IOPSCopyPowerSourcesInfo();
	CFStringRef from = info ? IOPSGetProvidingPowerSourceType(info) : nullptr;
	const bool mains = !from || CFEqual(from, CFSTR("AC Power"));
	if (info) CFRelease(info);
	if (!mains) return "on battery";
	uint64_t idle = ~0ull;
	io_service_t hid = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("IOHIDSystem"));
	if (hid) {
		CFTypeRef v = IORegistryEntryCreateCFProperty(hid, CFSTR("HIDIdleTime"), nullptr, 0);
		if (v && CFGetTypeID(v) == CFNumberGetTypeID()) CFNumberGetValue((CFNumberRef)v, kCFNumberSInt64Type, &idle);
		if (v) CFRelease(v);
		IOObjectRelease(hid);
	}
	if (idle < kIdle * 1000000000ull) return "in use";
	CFDictionaryRef held = nullptr;
	int film = 0;
	if (!IOPMCopyAssertionsStatus(&held) && held) {
		auto v = (CFNumberRef)CFDictionaryGetValue(held, kIOPMAssertPreventUserIdleDisplaySleep);
		if (v) CFNumberGetValue(v, kCFNumberIntType, &film);
		CFRelease(held);
	}
	if (film) return "a program keeps the display on";
	int level = 100;
	size_t n = sizeof level;
	if (!sysctlbyname("kern.memorystatus_level", &level, &n, nullptr, 0) && level < 15) return "little memory left";
	return nullptr;
}

int main(int argc, char **argv)
{
	@autoreleasepool {
		if (geteuid() != 0 || getuid() != 0) return 1;
		static char *none[] = { nullptr };
		*_NSGetEnviron() = none;
		umask(022);
		if (argc > 1 && !strcmp(argv[1], "--compile")) return helper(argc > 2);
		verbose = argc > 1 && !strcmp(argv[1], "-v");
		signal(SIGPIPE, SIG_IGN);
		signal(SIGTERM, [](int) { ending = 1; });
		if (!anaOnlyRootWrites(SELF) || !anaOnlyRootWrites(ANA_SHARED_DIR)) {
			say("%s", anaRefused);
			return 0;
		}
		int dir = open(ANA_SHARED_DIR, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
		// One at a time. The lock is a file only root can open: anybody may open the folder, and lock what he has open
		int lock = dir < 0 ? -1 : openat(dir, "lock", O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC, 0600);
		if (lock < 0 || fchmod(lock, 0600) || flock(lock, LOCK_EX | LOCK_NB)) return say("another one is at work, or the folder can't be written: %s", strerror(errno)), 0;

		Helper helper;
		uint32_t kind = 0, total = 0, next = 0;
		std::vector<char> d;
		AnaSharedHeader h;
		// the helper waits up to five minutes for the card's driver, and answers with the header
		auto begin = [&](bool background, AnaSharedHeader &got) {
			if (!helper.start(background)) return false;
			const uint64_t t = now();
			int r;
			while (!(r = helper.next(kind, d)) && !ending && now() - t < 400000000000ull) {}
			if (r == 1 && kind == 'D' && d.size() == sizeof got + 4) return memcpy(&got, d.data(), sizeof got), memcpy(&total, d.data() + sizeof got, 4), true;
			const int code = helper.stop(r >= 0);
			say(code == 7 ? "no graphics card with a driver of ours: nothing to do" : code == 6 ? "no list" : "the helper ended before it began (%d)", code);
			return false;
		};
		if (!begin(false, h)) return 0;
		char name[80];
		snprintf(name, sizeof name, "%04x-%04x-%s.anapc", h.vendor, h.device, hexOf(h.cacheUuid, 16).c_str());
		const std::string tries = std::string(name) + ".tries";
		std::map<std::string, Entry> entries;
		const int have = judge(std::string(ANA_SHARED_DIR "/") + name, h, entries, next, h);
		if (!have) entries.clear(), next = 0, h.again = h.rest = 0;
		h.next = next, h.complete = next >= total;
		if (have == 1 && !writeFile(dir, name, h, entries)) return helper.stop(true), 1;
		if (h.complete) {
			helper.stop(true);
			say("%zu pipelines are there already%s", entries.size(), have == 1 ? ", the driver's file has new dates" : "");
			return 0;
		}
		const std::string what = hexOf(h.driverSha, 16) + hexOf(h.listSha, 16) + h.macos;
		// The first stage is for once, even if this PC was too slow for one pipeline. If macOS ended in the middle of it, it goes on
		bool first = !h.rest, fresh = !have, saved = true;
		if (!first) helper.stop(true); // the rest is for one that runs in the background
		uint64_t began = now(), written = began, worked = 0;
		uint32_t skipped = 0;
		uint64_t spent = 0; // processor time of the first stage's helpers that are gone
		int unborn = 0, killed = 0, killedHere = 0; // helpers: that did not begin, one after the other; that somebody else ended, in all and at this line
		uint32_t lost = UINT32_MAX; // the first line that was lost that way: a later start goes on from there
		const uint64_t t0 = began;
		auto save = [&] {
			h.next = std::min(next, lost), h.complete = next >= total, h.rest = !first || next >= total;
			written = now(), saved = writeFile(dir, name, h, entries);
			return saved;
		};
		// Counted while a helper works, taken back when it stops: what is left in the count are crashes of the whole PC and kills
		if (const int n = triesBefore(dir, tries, what, false); n >= 2) {
			helper.stop(true);
			say(n == 99 ? "the tries can't be counted now: left to the next start" : "two tries did not end well: left alone until the next installation");
			return 0;
		}
		forget = [&] { triesBefore(dir, tries, what, true); };
		auto lose = [&] {
			if (lost == UINT32_MAX && h.again >= kMaxAgain) return; // it was tried often enough
			if (lost == UINT32_MAX) h.again++;
			lost = std::min(lost, next), saved = false;
		};
		const char *why = nullptr; // it waits
		while (next < total && !ending) {
			if (!first) {
				const char *b = busy();
				if (b) {
					if (helper.pid) helper.stop(true);
					if (!why) say("%u of %u recipes, %zu pipelines; waiting: %s", next, total, entries.size(), b), forget();
					why = b;
					for (int i = 0; i < (kIdle > 10 ? 10 : 2) && !ending; i++) sleep(1);
					continue;
				}
				if (why && triesBefore(dir, tries, what, false) >= 2) return 0;
				why = nullptr;
			}
			AnaSharedHeader again;
			if (!helper.pid) {
				if (!begin(!first, again)) {
					if (++unborn < 3 && !ending) { sleep(2); continue; }
					break;
				}
				// another driver or card than a moment ago: the next start sees to it
				if (memcmp(&again, &h, offsetof(AnaSharedHeader, count))) break;
			}
			if (!writeAll(helper.in, &next, sizeof next)) {
				helper.stop(true);
				if (++unborn < 3) continue;
				break;
			}
			const uint64_t from = now();
			uint64_t since = 0, usedThen = 0; // a recipe is in work
			std::vector<Entry> part;
			const char *stopped = nullptr;
			bool skip = false;
			for (;;) {
				const int r = helper.next(kind, d);
				if (r < 0) break;
				if (r == 1 && kind == 'B') since = now(), usedThen = usedBy(helper.pid), part.clear();
				else if (r == 1 && kind == 'P' && d.size() > 48) {
					Entry e;
					uint64_t ns;
					memset(&e.e, 0, sizeof e.e);
					memcpy(e.e.key, d.data(), 32), memcpy(&ns, d.data() + 32, 8), memcpy(&e.e.what, d.data() + 40, 8);
					e.data.assign(d.begin() + 48, d.end());
					e.e.size = (uint32_t)e.data.size();
					sha(e.data.data(), e.data.size(), e.e.sha);
					if (verbose) printf("made %u %.1f ms %u bytes\n", next, ns / 1e6, e.e.size);
					part.push_back(std::move(e));
				} else if (r == 1 && kind == 'E' && d.size() == 4) {
					uint32_t ok;
					memcpy(&ok, d.data(), 4);
					skipped += ok != 1;
					if (ok == 2) lose();
					for (Entry &e : part)
						if (entries.size() < kAnaSharedMaxEntries) entries.emplace(std::string((const char *)e.e.key, 32), std::move(e));
					part.clear();
					since = 0, unborn = 0, killedHere = 0, next++, saved = false;
					// soon in the first stage, somebody may be logging in; later a minute's work at a time
					if (now() - written > (first ? 5 : 60) * 1000000000ull) save();
				}
				if (ending) stopped = "macOS ends";
				else if (first && (spent + usedBy(helper.pid) > kFirst * 1000000000ull || now() - began > kFirstAtMost * 1000000000ull)) stopped = "the first stage's time is over";
				else if (!first && (stopped = busy())) {}
				else if (since && usedBy(helper.pid) > usedThen + kMaxPipeline * 1000000000ull) stopped = "one pipeline took too long", skip = true;
				else if (since && now() - since > kMaxWait * 1000000000ull) stopped = "one pipeline got no time", skip = true, lose();
				if (stopped) break;
			}
			const int code = helper.stop(stopped != nullptr);
			struct rusage gone;
			if (!getrusage(RUSAGE_CHILDREN, &gone)) spent = (gone.ru_utime.tv_sec + gone.ru_stime.tv_sec) * 1000000000ull + (gone.ru_utime.tv_usec + gone.ru_stime.tv_usec) * 1000ull;
			worked += now() - from;
			if (!stopped && code == kFull) {
				say("macOS has no more open files or memory to give: left to the next start");
				break;
			}
			if (!stopped && code == 128 + SIGKILL) { // not its own doing
				say("recipe %u: the helper was killed from outside", next);
				if (++killed >= 10) { lose(); break; }
				if (++killedHere >= 3) skip = true, killedHere = 0, lose();
				else sleep(1);
			} else if (!stopped && code) { // died by itself: this recipe is left to the programs
				say(code == 4 ? "recipe %u needs more memory than this PC can spare: left out" : "recipe %u: the helper died (%d): left out", next, code);
				skip = since != 0;
				if (!skip && ++unborn >= 3) break;
			}
			if (skip) next++, skipped++, saved = false;
			if (first && ((stopped && !ending) || next >= total)) {
				first = false;
				say("first stage: %u of %u recipes, %zu pipelines, %.1f s", next, total, entries.size(), (now() - t0) / 1e9);
			}
			if (first && entries.empty()) continue; // killed from outside before there was anything: without a file the next start is a first one again
			if ((!saved || fresh) && !save()) break;
			fresh = false;
		}
		if (helper.pid) helper.stop(true);
		if (!saved && !(first && entries.empty())) save();
		forget();
		struct rusage u;
		getrusage(RUSAGE_CHILDREN, &u);
		uint64_t bytes = 0;
		for (auto &e : entries) bytes += e.second.data.size();
		say("%s: %u of %u recipes, %zu pipelines, %llu bytes, %u left out, %.0f s of work, %.0f s of processor time, at most %ld MB", next >= total ? "done" : "not done", next, total,
		    entries.size(), bytes, skipped, worked / 1e9, u.ru_utime.tv_sec + u.ru_stime.tv_sec + (u.ru_utime.tv_usec + u.ru_stime.tv_usec) / 1e6, u.ru_maxrss >> 20);
		return 0;
	}
}
