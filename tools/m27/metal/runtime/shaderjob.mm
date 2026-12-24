// SPDX-License-Identifier: MIT
// shaderjob.mm: "metalshaders", root's job. Has the pipelines that macOS's own programs use compiled for the card in this PC,
// once per card, driver and build of the layer, so that no program has to do it while somebody waits, and no program needs a cache of
// its own that a user could write. What it writes: shared_format.h. Who reads it: shared.mm.
// It takes nothing from anybody. The list (pipelines.txt, beside this program, root's like everything there) names libraries of macOS
// by path and hash, functions, constants and states; the shaders come from those libraries. No arguments but -v, no
// environment, no messages, nothing out of a user's folder. launchd starts it at every boot; most times there is nothing to do.
// It runs in the background, writes the file when it is whole, and gives up after two tries that did not end well.
#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#include "drivers.h"
#include "shared.h"
#include "shared_format.h"
#include <CommonCrypto/CommonDigest.h>
#include <algorithm>
#include <atomic>
#include <fcntl.h>
#include <map>
#include <os/log.h>
#include <pthread.h>
#include <sstream>
#include <string>
#include <sys/file.h>
#include <sys/resource.h>
#include <sys/sysctl.h>
#include <vector>

#define LIST "/Library/Anathema/Metal-" ANA_METAL_MARK "/pipelines.txt"
static const size_t kMaxList = 16u << 20, kMaxLine = 16384, kMaxLibrary = 256u << 20;
static const uint64_t kMaxPipeline = 300; // seconds for one, in the background on a busy PC; none takes ten when it is quiet

@protocol AnaPrivate
- (void)anaCollect:(void (^)(const uint8_t *key, const void *data, size_t size, uint64_t ns))f;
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

// a file that only root can have written, read once: what is checked is what is used
static bool readRoots(const char *path, size_t most, std::vector<char> &out)
{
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
	if (fd >= 0) close(fd);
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
	int skippedLibraries = 0;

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
			if (!realpath(path.c_str(), real) || (strncmp(real, "/System/", 8) && strncmp(real, "/usr/", 5)) || !readRoots(real, kMaxLibrary, data))
				say("%s: not there, or not root's", path.c_str());
			else if (sha(data.data(), data.size(), h), hexOf(h, 32) != hash)
				say("%s: another version than the list's, left out", path.c_str());
			else {
				NSError *e = nil;
				dispatch_data_t d = dispatch_data_create(data.data(), data.size(), nullptr, DISPATCH_DATA_DESTRUCTOR_DEFAULT); // copies
				l = [dev newLibraryWithData:d error:&e];
				if (!l) say("%s: %s", path.c_str(), e.localizedDescription.UTF8String ?: "no library");
			}
			skippedLibraries += !l;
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
		return made[s] = f;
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
			return p != nil;
		}
		MTLRenderPipelineDescriptor *d = descriptor(l.recipe);
		id p = d ? [dev newRenderPipelineStateWithDescriptor:d error:nil] : nil;
		for (auto &x : l.forms) {
			int v[13];
			for (int k = 0; k < 13; k++) v[k] = (int)x[(size_t)k];
			[p anaMakeVariant:v];
		}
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
	sha(index.data(), index.size() * sizeof index[0], h.indexSha);
	const std::string tmp = name + ".new";
	unlinkat(dir, tmp.c_str(), 0); // of a try that was cut off; nobody but root can have put one here, and only one of us runs
	int fd = openat(dir, tmp.c_str(), O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0644);
	bool ok = fd >= 0 && writeAll(fd, &h, sizeof h) && writeAll(fd, index.data(), index.size() * sizeof index[0]);
	for (auto &i : entries) ok = ok && writeAll(fd, i.second.data.data(), i.second.data.size());
	ok = ok && !fcntl(fd, F_FULLFSYNC);
	if (fd >= 0) close(fd);
	ok = ok && !renameat(dir, tmp.c_str(), dir, name.c_str());
	if (!ok) say("the file could not be written: %s", strerror(errno)), unlinkat(dir, tmp.c_str(), 0);
	return ok;
}

// 2: nothing to do; 1: only the driver file's dates are others, its bytes are the same (entries is filled); 0: to be made
static int judge(const std::string &path, const AnaSharedHeader &want, std::map<std::string, Entry> &entries, bool &complete)
{
	std::vector<char> b;
	struct stat st;
	if (lstat(path.c_str(), &st) || !readRoots(path.c_str(), kAnaSharedMaxFile, b) || b.size() < sizeof(AnaSharedHeader)) return 0;
	AnaSharedHeader h;
	memcpy(&h, b.data(), sizeof h);
	if (memcmp(h.magic, want.magic, sizeof h.magic) || memcmp(h.mark, want.mark, sizeof h.mark) || h.vendor != want.vendor || h.device != want.device ||
	    memcmp(h.cacheUuid, want.cacheUuid, sizeof h.cacheUuid) || memcmp(h.driverSha, want.driverSha, 32) || memcmp(h.listSha, want.listSha, 32) || memcmp(h.macos, want.macos, sizeof h.macos) ||
	    memcmp(h.driver.uuid, want.driver.uuid, 16) || !h.count || h.count > kAnaSharedMaxEntries || sizeof h + (uint64_t)h.count * sizeof(AnaSharedEntry) > b.size())
		return 0;
	uint8_t s[32];
	sha(b.data() + sizeof h, h.count * sizeof(AnaSharedEntry), s);
	if (memcmp(s, h.indexSha, 32)) return 0;
	for (uint32_t k = 0; k < h.count; k++) {
		Entry e;
		memcpy(&e.e, b.data() + sizeof h + k * sizeof e.e, sizeof e.e);
		if (e.e.offset > b.size() || e.e.size > b.size() - e.e.offset) return 0;
		e.data.assign(b.data() + e.e.offset, b.data() + e.e.offset + e.e.size);
		sha(e.data.data(), e.data.size(), s);
		if (memcmp(s, e.e.sha, 32)) return 0;
		entries[std::string((const char *)e.e.key, 32)] = std::move(e);
	}
	complete = h.complete != 0;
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

int main(int argc, char **argv)
{
	@autoreleasepool {
		if (geteuid() != 0 || getuid() != 0) return 1;
		verbose = argc > 1 && !strcmp(argv[1], "-v");
		static char *none[] = { nullptr };
		*_NSGetEnviron() = none;
		setprogname(ANA_SHADERJOB);
		umask(022);
		setpriority(PRIO_DARWIN_PROCESS, 0, PRIO_DARWIN_BG);
		const uint64_t t0 = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
		List list;
		if (!readList(list)) {
			say("no list: %s", anaRefused[0] ? anaRefused : LIST);
			return 0;
		}
		if (!anaOnlyRootWrites(ANA_SHARED_DIR)) {
			say("%s", anaRefused);
			return 0;
		}
		id<MTLDevice> dev = nil;
		for (int i = 0; i < 60 && !(dev = MTLCreateSystemDefaultDevice()); i++) sleep(5); // the card's driver may need a moment after the start
		if (![dev respondsToSelector:@selector(anaCollect:)]) {
			say("no device of ours: nothing to do");
			return 0;
		}
#ifndef ANA_SHARED_TEST
		if ([dev.name containsString:@"llvmpipe"]) {
			say("no graphics card: nothing to do, the processor's driver compiles at the first draw");
			return 0;
		}
#endif
		id ours = dev;
		if ([ours anaDriver].length != 24 + sizeof(AnaDriverId)) return 1;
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
			if (!readRoots([ours anaDriverPath].UTF8String, 1u << 30, d)) return 1;
			sha(d.data(), d.size(), h.driverSha);
		}
		char name[80];
		snprintf(name, sizeof name, "%04x-%04x-%s.anapc", h.vendor, h.device, hexOf(h.cacheUuid, 16).c_str());
		const std::string tries = std::string(name) + ".tries";
		int dir = open(ANA_SHARED_DIR, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
		if (dir < 0 || flock(dir, LOCK_EX | LOCK_NB)) return 0; // another one is at work
		std::map<std::string, Entry> entries;
		bool complete = false;
		const int have = judge(std::string(ANA_SHARED_DIR "/") + name, h, entries, complete);
		if (have && complete) {
			h.complete = 1;
			say(have == 2 ? "%zu pipelines are there already" : "%zu pipelines are there, the driver's file has new dates", entries.size());
			return have == 2 || writeFile(dir, name, h, entries) ? 0 : 1;
		}
		entries.clear();
		const std::string what = hexOf(h.driverSha, 16) + hexOf(h.listSha, 16) + h.macos;
		if (triesBefore(dir, tries, what, false) >= 2) {
			say("two tries did not end well: left alone until the next installation");
			return 0;
		}

		std::atomic<uint64_t> since{0}, *sinceP = &since; // the pipeline in work began then
		pthread_t w;
		pthread_create(&w, nullptr, [](void *p) -> void * {
			for (;;) {
				sleep(5);
				const uint64_t b = ((std::atomic<uint64_t> *)p)->load();
				if (b && clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - b > kMaxPipeline * 1000000000ull) {
					say("a pipeline took more than %llu s: given up", kMaxPipeline);
					_exit(3);
				}
			}
		}, sinceP);
		std::map<std::string, Entry> *into = &entries;
		std::string now, *line = &now; // which line of the list is in work, for -v
		std::atomic<uint64_t> bytes{0}, *bytesP = &bytes;
		[ours anaCollect:^(const uint8_t *key, const void *data, size_t size, uint64_t ns) {
			static std::mutex m;
			std::lock_guard<std::mutex> g(m);
			std::string k((const char *)key, 32);
			if (size > kAnaSharedMaxEntry || into->size() >= kAnaSharedMaxEntries || into->count(k)) return;
			Entry e;
			memset(&e.e, 0, sizeof e.e);
			memcpy(e.e.key, key, 32);
			e.e.size = (uint32_t)size;
			e.data.assign((const char *)data, (const char *)data + size);
			sha(data, size, e.e.sha);
			*bytesP += size;
			if (verbose) printf("made %s %.1f ms %zu bytes\n", line->c_str(), ns / 1e6, size);
			(*into)[k] = std::move(e);
		}];
		Maker maker{dev, list};
		size_t at = 0, bad = 0;
		for (const Line &l : list.lines) {
			@autoreleasepool {
				since = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
				now = std::to_string(at);
				if (!maker.make(l) && bad++ < 20) say("line left out: %s", l.recipe.substr(0, 300).c_str());
				since = 0;
			}
			if (++at % 100 == 0) say("%zu of %zu recipes, %zu pipelines, %llu bytes", at, list.lines.size(), entries.size(), bytes.load());
		}
		h.complete = 1;
		const bool ok = !entries.empty() && writeFile(dir, name, h, entries);
		if (ok) triesBefore(dir, tries, what, true);
		struct rusage u;
		getrusage(RUSAGE_SELF, &u);
		say("%zu pipelines, %llu bytes, %zu recipes left out, %.0f s, %.0f s of processor time, at most %ld MB%s", entries.size(), bytes.load(), bad,
		    (clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - t0) / 1e9, u.ru_utime.tv_sec + u.ru_stime.tv_sec + (u.ru_utime.tv_usec + u.ru_stime.tv_usec) / 1e6, u.ru_maxrss >> 20,
		    ok ? "" : ", but NOT handed out");
		return ok ? 0 : 1;
	}
}
