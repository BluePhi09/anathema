// SPDX-License-Identifier: MIT
// shared.mm: the reader of the shared file of compiled pipelines (shared_format.h) and the key it is looked up by.
// Protected programs keep no cache a user could write; this file is what they have instead. One entry at a time is read into
// memory, its hash checked, and given to the driver in a cache that lives as long as the call. The driver compares its own hash of
// the same inputs once more, so a wrong key of ours is a miss, never a wrong shader. Anything odd: as if there were no file.
#include "shared.h"
#include "drivers.h"
#include "shared_format.h"
#import <Foundation/Foundation.h>
#include <CommonCrypto/CommonDigest.h>
#include <algorithm>
#include <atomic>
#include <fcntl.h>
#include <mach-o/loader.h>
#include <map>
#include <memory>
#include <mutex>

AnaHash anaHash(const void *p, size_t n)
{
	AnaHash h;
	CC_SHA256(p, (CC_LONG)n, h.data());
	return h;
}

uint64_t anaRough(uint64_t h, const void *p, size_t n)
{
	auto *b = (const uint8_t *)p;
	h ^= n * 0x9e3779b97f4a7c15ull;
	for (uint64_t v; n; b += std::min<size_t>(n, 8), n -= std::min<size_t>(n, 8)) {
		v = 0;
		memcpy(&v, b, std::min<size_t>(n, 8));
		h = (h ^ v) * 0xff51afd7ed558ccdull;
		h ^= h >> 32;
	}
	return h;
}

void anaNameless(std::vector<uint32_t> &spv)
{
	std::vector<uint32_t> out;
	out.reserve(spv.size());
	if (spv.size() < 5) return;
	out.assign(spv.begin(), spv.begin() + 5);
	for (size_t i = 5; i < spv.size();) {
		const uint32_t n = spv[i] >> 16, op = spv[i] & 0xffff;
		if (!n || n > spv.size() - i) return; // not SPIR-V: as it is
		if (op == 15) { // OpEntryPoint model function name interface...
			size_t name = 3;
			while (name < n && (spv[i + name] >> 24)) name++; // a string ends in the word whose last byte is zero
			if (name >= n) return;
			out.push_back((uint32_t)(n - name + 4) << 16 | op);
			out.insert(out.end(), {spv[i + 1], spv[i + 2], 0x6e69616d /* main */, 0});
			out.insert(out.end(), spv.begin() + (ptrdiff_t)(i + name + 1), spv.begin() + (ptrdiff_t)(i + n));
		} else if (op != 5 && op != 6) // OpName, OpMemberName
			out.insert(out.end(), spv.begin() + (ptrdiff_t)i, spv.begin() + (ptrdiff_t)(i + n));
		i += n;
	}
	spv.swap(out);
}

namespace {

// every field by itself, lists with their length: no padding, no pointers
struct Keyer {
	CC_SHA256_CTX c;
	bool known = true; // false: something in the create info this doesn't know, no key
	Keyer() { CC_SHA256_Init(&c); }
	void raw(const void *p, size_t n) { CC_SHA256_Update(&c, p, (CC_LONG)n); }
	void n(uint64_t v) { raw(&v, sizeof v); }
	void f(float v) { raw(&v, sizeof v); }
	void bytes(const void *p, size_t len) { n(len), raw(p, len); }
	void none(const void *next) { known &= next == nullptr; }

	void stage(const VkPipelineShaderStageCreateInfo &s, const AnaHash &module)
	{
		n(s.flags), n(s.stage), raw(module.data(), module.size()), bytes(s.pName, strlen(s.pName));
		uint32_t lanes = 0;
		for (auto *x = (const VkBaseInStructure *)s.pNext; x; x = x->pNext)
			if (x->sType == VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_REQUIRED_SUBGROUP_SIZE_CREATE_INFO)
				lanes = ((const VkPipelineShaderStageRequiredSubgroupSizeCreateInfo *)x)->requiredSubgroupSize;
			else
				known = false;
		n(lanes);
		const VkSpecializationInfo *i = s.pSpecializationInfo;
		n(i ? i->mapEntryCount : 0);
		for (uint32_t k = 0; i && k < i->mapEntryCount; k++) n(i->pMapEntries[k].constantID), n(i->pMapEntries[k].offset), n(i->pMapEntries[k].size);
		bytes(i ? i->pData : nullptr, i ? i->dataSize : 0);
	}

	// the one pipeline layout there is, from what vk.mm makes it of
	void layout(const AnaVk *vk)
	{
		n(vk->maxSampled), n(vk->maxStorage), n(vk->maxSamplers), n(vk->maxTexel), n(vk->setLayout != VK_NULL_HANDLE), n(vk->fetchLayout != VK_NULL_HANDLE), n(16);
		n(vk->features.robustBufferAccess), n(vk->robustImage), n(vk->nullDescriptor);
	}

	void stencil(const VkStencilOpState &s) { n(s.failOp), n(s.passOp), n(s.depthFailOp), n(s.compareOp), n(s.compareMask), n(s.writeMask), n(s.reference); }

	void graphics(const VkGraphicsPipelineCreateInfo &g, const AnaHash *modules)
	{
		n(g.flags), n(g.subpass), n(g.stageCount);
		for (uint32_t k = 0; k < g.stageCount; k++) stage(g.pStages[k], modules[k]);
		known &= !g.pTessellationState && !g.renderPass && g.pVertexInputState && g.pInputAssemblyState && g.pViewportState && g.pRasterizationState && g.pMultisampleState &&
		         g.pDepthStencilState && g.pColorBlendState && g.pDynamicState;
		if (!known) return;
		const auto &v = *g.pVertexInputState;
		n(v.flags), n(v.vertexBindingDescriptionCount);
		for (uint32_t k = 0; k < v.vertexBindingDescriptionCount; k++)
			n(v.pVertexBindingDescriptions[k].binding), n(v.pVertexBindingDescriptions[k].stride), n(v.pVertexBindingDescriptions[k].inputRate);
		n(v.vertexAttributeDescriptionCount);
		for (uint32_t k = 0; k < v.vertexAttributeDescriptionCount; k++) {
			const auto &a = v.pVertexAttributeDescriptions[k];
			n(a.location), n(a.binding), n(a.format), n(a.offset);
		}
		for (auto *x = (const VkBaseInStructure *)v.pNext; x; x = x->pNext) {
			known &= x->sType == VK_STRUCTURE_TYPE_PIPELINE_VERTEX_INPUT_DIVISOR_STATE_CREATE_INFO_KHR;
			if (!known) return;
			auto *d = (const VkPipelineVertexInputDivisorStateCreateInfoKHR *)x;
			n(d->vertexBindingDivisorCount);
			for (uint32_t k = 0; k < d->vertexBindingDivisorCount; k++) n(d->pVertexBindingDivisors[k].binding), n(d->pVertexBindingDivisors[k].divisor);
		}
		n(~0ull);
		const auto &ia = *g.pInputAssemblyState;
		none(ia.pNext), n(ia.flags), n(ia.topology), n(ia.primitiveRestartEnable);
		const auto &vp = *g.pViewportState;
		none(vp.pNext), n(vp.flags), n(vp.viewportCount), n(vp.scissorCount), known &= !vp.pViewports && !vp.pScissors;
		const auto &r = *g.pRasterizationState;
		none(r.pNext), n(r.flags), n(r.depthClampEnable), n(r.rasterizerDiscardEnable), n(r.polygonMode), n(r.cullMode), n(r.frontFace), n(r.depthBiasEnable);
		f(r.depthBiasConstantFactor), f(r.depthBiasClamp), f(r.depthBiasSlopeFactor), f(r.lineWidth);
		const auto &m = *g.pMultisampleState;
		none(m.pNext), n(m.flags), n(m.rasterizationSamples), n(m.sampleShadingEnable), f(m.minSampleShading), n(m.alphaToCoverageEnable), n(m.alphaToOneEnable);
		known &= !m.pSampleMask;
		const auto &d = *g.pDepthStencilState;
		none(d.pNext), n(d.flags), n(d.depthTestEnable), n(d.depthWriteEnable), n(d.depthCompareOp), n(d.depthBoundsTestEnable), n(d.stencilTestEnable);
		stencil(d.front), stencil(d.back), f(d.minDepthBounds), f(d.maxDepthBounds);
		const auto &b = *g.pColorBlendState;
		none(b.pNext), n(b.flags), n(b.logicOpEnable), n(b.logicOp), n(b.attachmentCount);
		for (uint32_t k = 0; k < b.attachmentCount; k++) {
			const auto &a = b.pAttachments[k];
			n(a.blendEnable), n(a.srcColorBlendFactor), n(a.dstColorBlendFactor), n(a.colorBlendOp), n(a.srcAlphaBlendFactor), n(a.dstAlphaBlendFactor);
			n(a.alphaBlendOp), n(a.colorWriteMask);
		}
		for (float x : b.blendConstants) f(x);
		const auto &y = *g.pDynamicState;
		none(y.pNext), n(y.flags), n(y.dynamicStateCount);
		for (uint32_t k = 0; k < y.dynamicStateCount; k++) n(y.pDynamicStates[k]);
		for (auto *x = (const VkBaseInStructure *)g.pNext; x; x = x->pNext) {
			known &= x->sType == VK_STRUCTURE_TYPE_PIPELINE_RENDERING_CREATE_INFO;
			if (!known) return;
			auto *p = (const VkPipelineRenderingCreateInfo *)x;
			n(p->viewMask), n(p->colorAttachmentCount), n(p->depthAttachmentFormat), n(p->stencilAttachmentFormat);
			for (uint32_t k = 0; k < p->colorAttachmentCount; k++) n(p->pColorAttachmentFormats[k]);
		}
	}

	bool key(AnaHash &out)
	{
		CC_SHA256_Final(out.data(), &c);
		return known;
	}
};

bool keyOf(const AnaVk *vk, const VkGraphicsPipelineCreateInfo *g, const VkComputePipelineCreateInfo *c, const AnaHash *modules, AnaHash &out)
{
	Keyer k;
	k.n(1); // of this function
	k.n(g ? 1 : 2);
	k.layout(vk);
	if (g)
		k.graphics(*g, modules);
	else
		k.none(c->pNext), k.n(c->flags), k.stage(c->stage, modules[0]);
	return k.key(out);
}

uint64_t whatOf(const AnaVk *vk, const VkGraphicsPipelineCreateInfo *g, const VkComputePipelineCreateInfo *c, const uint64_t *airs)
{
	AnaHash m[8] = {}, k;
	for (uint32_t i = 0; i < (g ? std::min<uint32_t>(g->stageCount, 8) : 1); i++) memcpy(m[i].data(), &airs[i], sizeof airs[i]);
	uint64_t w = 0;
	if ((g && g->stageCount > 8) || !keyOf(vk, g, c, m, k)) return 0;
	memcpy(&w, k.data(), sizeof w);
	return w ? w : 1;
}

// one file, open; it stays readable for whoever holds it when root's job has put a newer one in its place
struct Opened {
	int fd = -1;
	uint64_t size = 0, inode = 0;
	bool complete = false;
	std::vector<AnaSharedEntry> index;
	~Opened() { if (fd >= 0) close(fd); }
};

class SharedFile {
public:
	std::vector<char> find(AnaVk *vk, const AnaHash &key)
	{
		std::vector<char> data;
		std::shared_ptr<Opened> f;
		{
			std::lock_guard<std::mutex> g(lock);
			// not there or not whole yet: root's job may be at work after an installation. Looked for again now and then
			const uint64_t now = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
			if ((!file || !file->complete) && now >= next) {
				next = now + 30000000000ull;
				open(vk);
			}
			f = file;
		}
		if (!f) return data;
		const auto &index = f->index;
		auto it = std::lower_bound(index.begin(), index.end(), key, [](const AnaSharedEntry &a, const AnaHash &k) { return memcmp(a.key, k.data(), sizeof a.key) < 0; });
		if (it == index.end() || memcmp(it->key, key.data(), sizeof it->key)) return data;
		const AnaSharedEntry &e = *it;
		if (!e.size || e.size > kAnaSharedMaxEntry || e.offset > f->size || e.size > f->size - e.offset) return data;
		data.resize(e.size);
		if (pread(f->fd, data.data(), data.size(), (off_t)e.offset) != (ssize_t)data.size() || memcmp(anaHash(data.data(), data.size()).data(), e.sha, sizeof e.sha)) {
			anaLog("compiled pipelines: a damaged entry in the shared file, compiled here instead");
			data.clear();
		}
		return data;
	}

	// is there an entry for the same functions and state, under another key?
	bool listed(uint64_t what)
	{
		std::shared_ptr<Opened> f;
		{
			std::lock_guard<std::mutex> g(lock);
			f = file;
		}
		if (f && what)
			for (const AnaSharedEntry &e : f->index)
				if (e.what == what) return true;
		return false;
	}

private:
	std::mutex lock;
	uint64_t next = 0;
	std::shared_ptr<Opened> file;

	void open(AnaVk *vk)
	{
		const VkPhysicalDeviceProperties &p = vk->props;
		char path[PATH_MAX], hex[33];
		for (int i = 0; i < 16; i++) snprintf(hex + 2 * i, 3, "%02x", p.pipelineCacheUUID[i]);
		snprintf(path, sizeof path, ANA_SHARED_DIR "/%04x-%04x-%s.anapc", p.vendorID, p.deviceID, hex);
		struct stat st;
		if (stat(path, &st) || (file && file->inode == st.st_ino)) return;
		const char *why = "may be written by others than root";
		int fd = anaOnlyRootWrites(path) ? ::open(path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC) : -1;
		auto f = std::make_shared<Opened>();
		if (fd >= 0) {
			f->fd = fd;
			why = check(vk, *f);
			if (!why) file = f;
		}
		if (why) anaLog("compiled pipelines: %s not used: %s", path, why);
		else anaLog("compiled pipelines: %zu in %s%s", f->index.size(), path, f->complete ? "" : ", more to come");
	}

	const char *check(AnaVk *vk, Opened &f)
	{
		const int fd = f.fd;
		struct stat st, lib;
		if (fstat(fd, &st) || !S_ISREG(st.st_mode) || st.st_uid != 0 || (st.st_mode & (S_IWGRP | S_IWOTH)) || st.st_nlink != 1) return "not a file of root's alone";
		// a volume somebody mounted here can say anything about owners
		if (stat("/Library", &lib) || lib.st_dev != st.st_dev) return "on another volume";
		if (st.st_size < (off_t)sizeof(AnaSharedHeader) || (uint64_t)st.st_size > kAnaSharedMaxFile) return "size";
		f.size = (uint64_t)st.st_size, f.inode = st.st_ino;
		AnaSharedHeader h;
		if (pread(fd, &h, sizeof h, 0) != (ssize_t)sizeof h || memcmp(h.magic, kAnaSharedMagic, sizeof h.magic) || memcmp(h.mark, ANA_METAL_MARK, sizeof ANA_METAL_MARK)) return "of another build of the layer";
		if (h.vendor != vk->props.vendorID || h.device != vk->props.deviceID || memcmp(h.cacheUuid, vk->props.pipelineCacheUUID, sizeof h.cacheUuid)) return "for another card";
		if (vk->driverId.size == 0 || memcmp(h.driver.uuid, vk->driverId.uuid, sizeof h.driver.uuid) || h.driver.size != vk->driverId.size || h.driver.inode != vk->driverId.inode ||
		    h.driver.mtime != vk->driverId.mtime || h.driver.mtimeNs != vk->driverId.mtimeNs || h.driver.ctime != vk->driverId.ctime || h.driver.ctimeNs != vk->driverId.ctimeNs)
			return "made with another driver file";
		if (h.count > kAnaSharedMaxEntries || sizeof h + (uint64_t)h.count * sizeof(AnaSharedEntry) > f.size) return "cut off";
		f.complete = h.complete != 0;
		f.index.resize(h.count);
		const size_t n = f.index.size() * sizeof f.index[0];
		if (pread(fd, f.index.data(), n, sizeof h) != (ssize_t)n || memcmp(anaHash(f.index.data(), n).data(), h.indexSha, sizeof h.indexSha)) return "damaged";
		return nullptr;
	}
};

SharedFile &sharedFile()
{
	static SharedFile *f = new SharedFile;
	return *f;
}
AnaCollect collect;
std::atomic<uint32_t> hits{0}, misses{0}, strays{0};

VkResult create(AnaVk *vk, const VkGraphicsPipelineCreateInfo *g, const VkComputePipelineCreateInfo *c, VkPipelineCache cache, VkPipeline *out)
{
	return g ? vk->vkCreateGraphicsPipelines(vk->dev, cache, 1, g, nullptr, out) : vk->vkCreateComputePipelines(vk->dev, cache, 1, c, nullptr, out);
}

VkPipelineCache cacheOf(AnaVk *vk, const std::vector<char> &data)
{
	VkPipelineCacheCreateInfo ci{VK_STRUCTURE_TYPE_PIPELINE_CACHE_CREATE_INFO};
	ci.initialDataSize = data.size();
	ci.pInitialData = data.empty() ? nullptr : data.data();
	VkPipelineCache p = VK_NULL_HANDLE;
	return vk->vkCreatePipelineCache(vk->dev, &ci, nullptr, &p) == VK_SUCCESS ? p : VK_NULL_HANDLE;
}

} // namespace

bool anaDriverId(const char *path, const void *inImage, AnaDriverId &id) // vk.mm, after the driver was chosen
{
	memset(&id, 0, sizeof id);
	Dl_info in;
	struct stat st;
	if (!dladdr(inImage, &in) || stat(path, &st)) return false;
	auto *h = (const mach_header_64 *)in.dli_fbase;
	auto *lc = (const load_command *)(h + 1);
	for (uint32_t k = 0; k < h->ncmds; k++, lc = (const load_command *)((const char *)lc + lc->cmdsize))
		if (lc->cmd == LC_UUID) {
			memcpy(id.uuid, ((const uuid_command *)lc)->uuid, sizeof id.uuid);
			id.size = (uint64_t)st.st_size, id.inode = st.st_ino, id.mtime = st.st_mtimespec.tv_sec, id.mtimeNs = st.st_mtimespec.tv_nsec;
			id.ctime = st.st_ctimespec.tv_sec, id.ctimeNs = st.st_ctimespec.tv_nsec;
			return true;
		}
	return false;
}

void anaCollectPipelines(AnaCollect f) { collect = std::move(f); }

VkResult anaMakePipeline(AnaVk *vk, const VkGraphicsPipelineCreateInfo *g, const VkComputePipelineCreateInfo *c, const AnaHash *modules, const uint64_t *airs, VkPipeline *out, const char *name)
{
	// lavapipe makes its code at the first draw and gives none of it out: nothing to look for
#ifndef ANA_SHARED_TEST
	if (vk->props.deviceType == VK_PHYSICAL_DEVICE_TYPE_CPU) return vk->compile([&] { return create(vk, g, c, vk->pipelineCache, out); }, name);
#endif
	AnaHash key;
	const bool keyed = keyOf(vk, g, c, modules, key);
	if (collect) {
		// CoreAnimation makes five pipelines of its largest shader that differ in blending and formats only: what the first of a pair of
		// modules left is given to the others, the driver takes from it what fits. Not chained, so an entry is at most twice its size
		static std::map<std::vector<uint8_t>, std::vector<char>> &firsts = *new std::map<std::vector<uint8_t>, std::vector<char>>;
		static std::mutex m;
		std::vector<uint8_t> mods;
		for (uint32_t k = 0; k < (g ? g->stageCount : 1); k++) mods.insert(mods.end(), modules[k].begin(), modules[k].end());
		std::vector<char> seed;
		{
			std::lock_guard<std::mutex> l(m);
			auto it = firsts.find(mods);
			if (it != firsts.end()) seed = it->second;
		}
		VkPipelineCache own = cacheOf(vk, seed);
		const uint64_t t0 = clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
		VkResult r = vk->compile([&] { return create(vk, g, c, own, out); }, name);
		const uint64_t ns = clock_gettime_nsec_np(CLOCK_UPTIME_RAW) - t0;
		size_t n = 0;
		std::vector<char> data;
		if (r == VK_SUCCESS && keyed && own && vk->vkGetPipelineCacheData(vk->dev, own, &n, nullptr) == VK_SUCCESS && n) {
			data.resize(n);
			if (vk->vkGetPipelineCacheData(vk->dev, own, &n, data.data()) == VK_SUCCESS) {
				data.resize(n), collect(key, whatOf(vk, g, c, airs), data, ns);
				std::lock_guard<std::mutex> l(m);
				firsts.emplace(mods, data);
			}
		}
		if (own) vk->vkDestroyPipelineCache(vk->dev, own, nullptr);
		return r;
	}
	bool found = false;
	if (keyed) {
#ifdef ANA_SHARED_TEST
		if (getenv("ANATHEMA_TEST_STRAY")) key[0] ^= 1; // as if the translator had given another code than root's job got
#endif
		std::vector<char> data = sharedFile().find(vk, key);
		found = !data.empty();
		VkPipelineCache one = data.empty() ? VK_NULL_HANDLE : cacheOf(vk, data);
		if (one) {
			std::vector<char>().swap(data);
			VkResult r;
			if (vk->cacheControl) { // no compiler thread needed: the driver refuses instead of compiling
				VkGraphicsPipelineCreateInfo gg;
				VkComputePipelineCreateInfo cc;
				if (g) gg = *g, gg.flags |= VK_PIPELINE_CREATE_FAIL_ON_PIPELINE_COMPILE_REQUIRED_BIT;
				else cc = *c, cc.flags |= VK_PIPELINE_CREATE_FAIL_ON_PIPELINE_COMPILE_REQUIRED_BIT;
				r = create(vk, g ? &gg : nullptr, g ? nullptr : &cc, one, out);
			} else
				r = vk->compile([&] { return create(vk, g, c, one, out); }, name);
			vk->vkDestroyPipelineCache(vk->dev, one, nullptr);
			if (r == VK_SUCCESS) {
				const uint32_t h = ++hits;
				if (h == 1 || h == 32 || h == 256) anaLog("compiled pipelines: %u taken from the shared file, %u compiled here, %u of these although listed", h, misses.load(), strays.load());
				return r;
			}
			*out = VK_NULL_HANDLE;
			static std::atomic<int> said{0};
			if (said++ < 4) anaLog("compiled pipelines: the driver did not take %s from the shared file (%d)", name, r);
		}
	}
	misses++;
	if (keyed && !found && sharedFile().listed(whatOf(vk, g, c, airs))) {
		const uint32_t n = ++strays;
		if (n <= 4 || n == 32 || n == 256) anaLog("compiled pipelines: %s is in the shared file under another key, compiled here (%u such so far)", name, n);
	}
	return vk->compile([&] { return create(vk, g, c, vk->pipelineCache, out); }, name);
}
