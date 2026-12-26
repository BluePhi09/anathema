// SPDX-License-Identifier: MIT
// buffer.mm: MTLBuffer on a Vulkan buffer with a device address (spec 04 §4.3).
#import "runtime.h"
#import "texture.h"
#include <atomic>
#include <mach/mach.h>
#include <mach/mach_vm.h>
#include <mutex>
#include "calltimes.h"

bool gRecycle = [] {
	NSDictionary *pl = [NSDictionary dictionaryWithContentsOfFile:@"/Library/Preferences/net.summyt.anathema.metal.plist"];
	bool on = !([pl[@"Recycle"] isKindOfClass:[NSNumber class]] && ![pl[@"Recycle"] boolValue]);
	if (!on) anaLog("recycling off (plist Recycle): buffers over client memory and their linear textures are made new every time");
	return on;
}();

// may the program write to these pages? 1 all, 0 none, -1 some or not mapped. ever: may it ever (the highest protection they can get)?
static int anaPagesAllow(const void *p, size_t len, bool ever)
{
	mach_vm_address_t at = (mach_vm_address_t)p, end = at + len;
	int yes = 0, no = 0;
	while (at < end) {
		mach_vm_size_t size = 0;
		vm_region_basic_info_data_64_t info;
		mach_msg_type_number_t n = VM_REGION_BASIC_INFO_COUNT_64;
		mach_port_t obj = MACH_PORT_NULL;
		mach_vm_address_t start = at;
		if (mach_vm_region(mach_task_self(), &start, &size, VM_REGION_BASIC_INFO_64, (vm_region_info_t)&info, &n, &obj) != KERN_SUCCESS || start > at)
			return -1;
		((ever ? info.max_protection : info.protection) & VM_PROT_WRITE ? yes : no)++;
		at = start + size;
	}
	return yes && no ? -1 : yes ? 1 : 0;
}

std::shared_ptr<AnaPages> AnaPages::hold(void *p, size_t len)
{
	if (!p || !len) return nullptr;
	const uint64_t base = (uint64_t)p & ~(uint64_t)PAGE_MASK, size = (((uint64_t)p + len + PAGE_MASK) & ~(uint64_t)PAGE_MASK) - base;
	mach_vm_address_t at = 0;
	vm_prot_t cur = 0, max = 0; // as the program has them: pages it may only read stay so
	const kern_return_t kr = mach_vm_remap(mach_task_self(), &at, size, 0, VM_FLAGS_ANYWHERE, mach_task_self(), base, FALSE, &cur, &max, VM_INHERIT_NONE);
	if (kr != KERN_SUCCESS || !(cur & VM_PROT_READ)) {
		if (kr == KERN_SUCCESS) mach_vm_deallocate(mach_task_self(), at, size);
		static std::atomic<bool> said;
		if (!said.exchange(true)) anaLog("buffer over client memory: its %llu bytes can't be mapped a second time (%d, protection %d)", size, kr, cur);
		return nullptr;
	}
	auto r = std::make_shared<AnaPages>();
	r->at = (void *)(at + ((uint64_t)p - base));
	r->_theirs = p;
	r->_base = at;
	r->_size = size;
	return r;
}

AnaPages::~AnaPages()
{
	if (!_base) return;
	static std::atomic<bool> said;
	if (!said && anaPagesAllow(_theirs, 1, false) == -1 && !said.exchange(true))
		anaLog("the program unmapped memory (%llu bytes at %p) that a buffer or a command buffer still held; it was kept", _size, _theirs);
	mach_vm_deallocate(mach_task_self(), _base, _size);
}

@implementation AnaBuffer {
	AnaMemRef _mem;
	NSUInteger _length;
	MTLResourceOptions _options;
	MTLPurgeableState _purgeable;
	void *_program; // the program's memory, at its own address: contents
	void *_client;  // the same where it is copied, at ours if it could be mapped again
	void (^_dealloc)(void *, NSUInteger);
	std::atomic<bool> _needsZero;
	std::mutex _copyLock;
	std::vector<uint8_t> _agreed; // what the program's pages and ours last had in common, once the GPU may write
	bool _fixed;                  // the program can never write there: its pages were copied when the buffer was made
	bool _saidReadOnly;
}

- (instancetype)initWithDevice:(AnaDevice *)d length:(NSUInteger)len options:(MTLResourceOptions)opt bytes:(const void *)bytes
                         noCopy:(void *)noCopy deallocator:(void (^)(void *, NSUInteger))dealloc
{
	if (!(self = [super initWithDevice:d]))
		return nil;
	_length = len;
	// unknown option bits are kept and ignored (R4.3.2); Default tracking resolves to Tracked (R4.3.3)
	_options = opt;
	if (((opt & MTLResourceHazardTrackingModeMask) >> MTLResourceHazardTrackingModeShift) == MTLHazardTrackingModeDefault)
		_options |= MTLResourceHazardTrackingModeTracked;
	MTLStorageMode sm = (MTLStorageMode)((opt & MTLResourceStorageModeMask) >> MTLResourceStorageModeShift);
	if (sm == MTLStorageModeMemoryless) {
		anaLog("newBuffer with memoryless storage");
		return nil;
	}
	// Shared and Managed (deprecated: same as Shared, spec 01 §1.0) are host-visible; Private is device-local
	bool host = sm != MTLStorageModePrivate || noCopy;
	AnaAlloc a;
	std::string why;
	_program = noCopy;
	std::shared_ptr<AnaPages> pages = noCopy ? AnaPages::hold(noCopy, len) : nullptr;
	if (pages && d.vk->importHost(pages->at, len, a)) {
		_mem = std::make_shared<AnaMem>(a);
		_mem->pages = pages;
		if (dealloc) _mem->gone = ^{ dealloc(noCopy, len); };
		return self;
	}
	_fixed = noCopy && anaPagesAllow(noCopy, len, true) == 0;
	const bool vram = _fixed && !d.hasUnifiedMemory && len > (1 << 20); // the GPU's own memory is faster for it
	const bool rec = noCopy && gRecycle && !vram;
	if (vram ? !d.vk->alloc(len, false, a) && !d.vk->alloc(len, true, a, &why) : rec ? !d.vk->takeRecycled(len, a) : !d.vk->alloc(len, host, a, &why)) {
		anaLog("newBuffer(%lu): %s", (unsigned long)len, rec ? "out of memory" : why.c_str());
		return nil;
	}
	_mem = std::make_shared<AnaMem>(a);
	_mem->recycled = rec;
	if (noCopy) {
		// no host-memory import on Venus and NVK (R4.3.10): the client's pages are copied in at each commit that uses
		// the buffer, and what the GPU wrote back when the command buffer completes
		_client = pages ? pages->at : noCopy;
		_mem->pages = pages;
		_dealloc = dealloc;
		ANA_STEP("noCopy buffer: first copy in");
		if (a.map)
			memcpy(a.map, noCopy, len);
		else if (![self fill:d.vk from:(const uint8_t *)noCopy])
			return nil;
	} else if (host) {
		if (bytes)
			memcpy(a.map, bytes, len);
		else
			memset(a.map, 0, len); // new buffers read as zero (R4.3.6)
	} else {
		AnaVk *vk = d.vk;
		// zeroed by the first command buffer that uses it (R4.3.6; a fill and a wait here cost a host round trip per
		// buffer on Venus); with initial bytes the copy below covers it all
		_needsZero = !bytes;
		if (bytes) { // Private with initial bytes: no CPU pointer, so through a staging buffer
			if (![self fill:vk from:(const uint8_t *)bytes])
				return nil;
		}
	}
	return self;
}

- (void)dealloc
{
	if (_dealloc) {
		_mem->pages.reset();
		_dealloc(_program, _length);
	}
}

// memory the CPU doesn't see, through a staging buffer of at most 32 MiB
- (BOOL)fill:(AnaVk *)vk from:(const uint8_t *)p
{
	const uint64_t step = 32ull << 20;
	AnaAlloc st;
	if (!vk->alloc(std::min<uint64_t>(_length, step), true, st))
		return NO;
	for (uint64_t at = 0; at < _length; at += step) {
		const uint64_t n = std::min<uint64_t>(_length - at, step);
		memcpy(st.map, p + at, n);
		vk->immediate([&](VkCommandBuffer cb) {
			VkBufferCopy c{0, at, n};
			vk->vkCmdCopyBuffer(cb, st.buf, _mem->a.buf, 1, &c);
		});
	}
	vk->free(st);
	return YES;
}

// Program and GPU may use different parts of one buffer at the same time, and a second command buffer is often committed while the
// first still computes in it. So neither direction copies everything: `_agreed` is what both sides last had in common, and only bytes
// that differ from it are news. Without a GPU that writes there is no need for it.
static void anaTakeNews(uint8_t *to, const uint8_t *from, uint8_t *agreed, size_t n)
{
	for (size_t i = 0; i < n; i += 64) {
		const size_t m = std::min<size_t>(64, n - i);
		if (!memcmp(from + i, agreed + i, m)) continue;
		for (size_t k = i; k < i + m; k++)
			if (from[k] != agreed[k]) to[k] = agreed[k] = from[k];
	}
}
- (void)copyIn:(BOOL)gpuWrites
{
	if (_fixed) return;
	std::lock_guard<std::mutex> g(_copyLock);
	uint8_t *ours = (uint8_t *)_mem->a.map;
	const uint8_t *theirs = (const uint8_t *)_client;
	if (!_agreed.empty())
		return anaTakeNews(ours, theirs, _agreed.data(), _length);
	if (!gpuWrites) {
		memcpy(ours, theirs, _length);
		return;
	}
	_agreed.assign(theirs, theirs + _length);
	memcpy(ours, _agreed.data(), _length);
}
- (void)copyOut
{
	std::lock_guard<std::mutex> g(_copyLock);
	if (_agreed.empty()) return;
	if (anaPagesAllow(_client, _length, false) != 1) { // a file mapped for reading, bound where the shader could write but doesn't
		if (!_saidReadOnly) anaLog("buffer over read-only memory: nothing is written back");
		_saidReadOnly = true;
		return;
	}
	uint8_t part[16384];
	for (size_t i = 0; i < _length; i += sizeof part) {
		const size_t n = std::min(sizeof part, (size_t)_length - i);
		AnaVk::readMapped(part, (const uint8_t *)_mem->a.map + i, n);
		anaTakeNews((uint8_t *)_client + i, part, _agreed.data() + i, n);
	}
}

- (AnaMemRef)mem { return _mem; }
- (void *)clientBytes { return _client; }
- (NSUInteger)length { return _length; }
- (void *)contents { return _program ? _program : _mem->a.map; }
- (BOOL)takeNeedsZero { return _needsZero.exchange(false); }
// uses the encoders do not see (argument buffers, textures over the buffer): zeroed now
- (void)zeroNow
{
	if (![self takeNeedsZero]) return;
	AnaVk *vk = self.anaDevice.vk;
	VkBuffer vb = _mem->a.buf;
	vk->immediate([&](VkCommandBuffer cb) { vk->vkCmdFillBuffer(cb, vb, 0, VK_WHOLE_SIZE, 0); });
}
- (uint64_t)gpuAddress
{
	if (_needsZero) [self zeroNow];
	return _mem->a.addr;
}
- (MTLResourceOptions)resourceOptions { return _options; }
- (MTLStorageMode)storageMode { return (MTLStorageMode)((_options & MTLResourceStorageModeMask) >> MTLResourceStorageModeShift); }
- (MTLCPUCacheMode)cpuCacheMode { return (MTLCPUCacheMode)(_options & MTLResourceCPUCacheModeMask); }
- (MTLHazardTrackingMode)hazardTrackingMode
{
	return (MTLHazardTrackingMode)((_options & MTLResourceHazardTrackingModeMask) >> MTLResourceHazardTrackingModeShift);
}
- (NSUInteger)allocatedSize { return (_length + 15) & ~(NSUInteger)15; }
- (id<MTLHeap>)heap { return anaHeapOf(self); }
- (NSUInteger)heapOffset { return anaHeapOffset(self); }
- (BOOL)isAliasable { return anaIsAliasable(self); }
- (void)makeAliasable { anaMakeAliasable(self); }
- (MTLPurgeableState)setPurgeableState:(MTLPurgeableState)state
{
	MTLPurgeableState old = _purgeable ? _purgeable : MTLPurgeableStateNonVolatile;
	if (state != MTLPurgeableStateKeepCurrent)
		_purgeable = state == MTLPurgeableStateEmpty ? MTLPurgeableStateVolatile : state; // never purged (R4.3.13)
	return old;
}
- (void)didModifyRange:(NSRange)range {} // unified memory: CPU writes are already visible (R4.3.11)
- (void)addDebugMarker:(NSString *)marker range:(NSRange)range {}
- (void)removeAllDebugMarkers {}
- (id<MTLTexture>)newTextureWithDescriptor:(MTLTextureDescriptor *)d offset:(NSUInteger)o bytesPerRow:(NSUInteger)b
{
	[self zeroNow];
	if (d.textureType == MTLTextureTypeTextureBuffer)
		return [[AnaBufferTexture alloc] initWithDevice:self.anaDevice buffer:self offset:o bytesPerRow:b descriptor:d];
	const AnaFormat *f = anaFormat(d.pixelFormat);
	if (d.textureType != MTLTextureType2D || !f || f->depth || f->stencil || d.mipmapLevelCount != 1 || !b || b % f->bytes ||
	    o + b * (d.height - 1) + d.width * f->bytes > self.length) {
		anaLog("linear texture over a buffer: unsupported layout (type %lu format %lu bpr %lu)", (unsigned long)d.textureType,
		       (unsigned long)d.pixelFormat, (unsigned long)b);
		return nil;
	}
	AnaTexture *t = [[AnaTexture alloc] initLinearWithDevice:self.anaDevice descriptor:d];
	[t setLinearBuffer:self offset:o bytesPerRow:b];
	return t;
}
- (id<MTLTexture>)newLinearTextureWithDescriptor:(MTLTextureDescriptor *)d offset:(NSUInteger)o bytesPerRow:(NSUInteger)b
                                   bytesPerImage:(NSUInteger)bpi
{
	return [self newTextureWithDescriptor:d offset:o bytesPerRow:b];
}
- (id<MTLBuffer>)newRemoteBufferViewForDevice:(id<MTLDevice>)d { return nil; }
- (id<MTLBuffer>)remoteStorageBuffer { return nil; }
@end
