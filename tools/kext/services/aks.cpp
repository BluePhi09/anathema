// The C ABI of include/anathema_kernel_services.h over IOKit.
#include <IOKit/IOLib.h>
#include <IOKit/IOLocks.h>
#include <IOKit/IOBufferMemoryDescriptor.h>
#include <IOKit/IODMACommand.h>
#include <IOKit/IOMapper.h>
#include <IOKit/IOFilterInterruptEventSource.h>
#include <IOKit/IOTimerEventSource.h>
#include <kern/debug.h>
#include "aks.h"

struct aks_dma {
	IOBufferMemoryDescriptor *memory;
	IODMACommand *command;
	uint64_t bus;
};

struct aks_irq {
	IOInterruptEventSource *source;
	IOWorkLoop *workLoop;
	int (*filter)(void *);
	void (*handler)(void *);
	void *ctx;
	bool msi;
};

struct aks_timer {
	IOTimerEventSource *source;
	IOWorkLoop *workLoop;
	void (*fire)(void *);
	void *ctx;
};

extern "C" {

void aks_log(const char *text, size_t len)
{
	IOLog("%.*s\n", (int)len, text);
}

void aks_panic(const char *text, size_t len)
{
	panic("rust kext: %.*s", (int)len, text);
}

// kalloc aligns to 16 bytes; anything stricter goes to the aligned allocator
void *aks_alloc(size_t size, size_t align)
{
	return align <= 16 ? IOMalloc(size) : IOMallocAligned(size, align);
}

void aks_free(void *p, size_t size, size_t align)
{
	if (align <= 16)
		IOFree(p, size);
	else
		IOFreeAligned(p, size);
}

uint64_t aks_uptime_ns(void)
{
	uint64_t ns;
	absolutetime_to_nanoseconds(mach_absolute_time(), &ns);
	return ns;
}

void aks_sleep_ms(uint32_t ms) { IOSleep(ms); }
void aks_delay_us(uint32_t us) { IODelay(us); }

void *aks_mutex_new(void) { return IOLockAlloc(); }
void aks_mutex_free(void *m) { IOLockFree((IOLock *)m); }
void aks_mutex_lock(void *m) { IOLockLock((IOLock *)m); }
void aks_mutex_unlock(void *m) { IOLockUnlock((IOLock *)m); }
void *aks_spin_new(void) { return IOSimpleLockAlloc(); }
void aks_spin_free(void *s) { IOSimpleLockFree((IOSimpleLock *)s); }
uint64_t aks_spin_lock(void *s) { return IOSimpleLockLockDisableInterrupt((IOSimpleLock *)s); }
void aks_spin_unlock(void *s, uint64_t state) { IOSimpleLockUnlockEnableInterrupt((IOSimpleLock *)s, (IOInterruptState)state); }

uint32_t aks_pci_read(aks_device *d, uint16_t offset, uint8_t width)
{
	switch (width) {
	case 1: return d->pci->extendedConfigRead8(offset);
	case 2: return d->pci->extendedConfigRead16(offset);
	default: return d->pci->extendedConfigRead32(offset);
	}
}

void aks_pci_write(aks_device *d, uint16_t offset, uint8_t width, uint32_t value)
{
	switch (width) {
	case 1: d->pci->extendedConfigWrite8(offset, (UInt8)value); break;
	case 2: d->pci->extendedConfigWrite16(offset, (UInt16)value); break;
	default: d->pci->extendedConfigWrite32(offset, value); break;
	}
}

void aks_pci_enable(aks_device *d, int memory, int bus_master)
{
	d->pci->setMemoryEnable(memory);
	d->pci->setBusLeadEnable(bus_master);
}

void aks_pci_location(aks_device *d, uint8_t *bus, uint8_t *device, uint8_t *function)
{
	*bus = d->pci->getBusNumber();
	*device = d->pci->getDeviceNumber();
	*function = d->pci->getFunctionNumber();
}

int aks_bar_map(aks_device *d, uint8_t reg, void **virt, uint64_t *len)
{
	IOMemoryMap *map = d->pci->mapDeviceMemoryWithRegister(reg, kIOMapInhibitCache);
	if (!map)
		return -1;
	d->maps->setObject(map);
	map->release();
	*virt = (void *)map->getVirtualAddress();
	*len = map->getLength();
	return 0;
}

aks_dma *aks_dma_alloc(aks_device *d, size_t size, size_t align, uint64_t max_address)
{
	if (align < PAGE_SIZE)
		align = PAGE_SIZE;
	// a single page with a limit below 4 GiB is only asked for with KMA_LOMEM, which does not hold the limit
	// (seen: 0x1f4224000 for a 28-bit one); more than page alignment takes the contiguous allocator, which does
	if (size <= PAGE_SIZE && align == PAGE_SIZE && max_address < 0xffffffffULL)
		align = 2 * PAGE_SIZE;
	UInt8 bits = 0;
	while (bits < 64 && (max_address >> bits))
		bits++;
	aks_dma *b = (aks_dma *)IOMallocZero(sizeof(*b));
	IOMapper *mapper = IOMapper::copyMapperForDevice(d->pci);
	// the mask's high bits bound the physical address, its low zero bits are the alignment
	b->memory = IOBufferMemoryDescriptor::inTaskWithPhysicalMask(kernel_task,
	    kIODirectionInOut | kIOMemoryPhysicallyContiguous, size, max_address & ~(uint64_t)(align - 1));
	if (b->memory)
		b->command = IODMACommand::withSpecification(kIODMACommandOutputHost64, bits, 0, IODMACommand::kMapped,
		    0, (UInt32)align, mapper);
	OSSafeReleaseNULL(mapper);
	UInt64 offset = 0;
	IODMACommand::Segment64 segment;
	UInt32 count = 1;
	IOReturn set = b->command ? b->command->setMemoryDescriptor(b->memory) : kIOReturnNoMemory;
	IOReturn gen = set == kIOReturnSuccess ? b->command->gen64IOVMSegments(&offset, &segment, &count) : set;
	if (gen != kIOReturnSuccess || count != 1 || segment.fLength < size) {
		IOLog("aks_dma_alloc: %lu bytes below %#llx failed: physical %#llx, command %d, prepare %#x, segments %#x (%u, %#llx bytes)\n",
		    size, max_address, b->memory ? b->memory->getPhysicalSegment(0, NULL, kIOMemoryMapperNone) : 0,
		    b->command != NULL, set, gen, count, gen == kIOReturnSuccess ? segment.fLength : 0);
		aks_dma_free(b);
		return NULL;
	}
	b->bus = segment.fIOVMAddr;
	bzero(b->memory->getBytesNoCopy(), size);
	return b;
}

void *aks_dma_virt(aks_dma *b) { return b->memory->getBytesNoCopy(); }
uint64_t aks_dma_bus(aks_dma *b) { return b->bus; }

void aks_dma_free(aks_dma *b)
{
	if (b->command) {
		b->command->clearMemoryDescriptor();
		b->command->release();
	}
	OSSafeReleaseNULL(b->memory);
	IOFree(b, sizeof(*b));
}

static bool irq_filter(OSObject *, IOFilterInterruptEventSource *sender)
{
	aks_irq *i = (aks_irq *)sender->getRefcon();
	return i->filter(i->ctx) != 0;
}

static void irq_action(OSObject *, IOInterruptEventSource *sender, int)
{
	aks_irq *i = (aks_irq *)sender->getRefcon();
	i->handler(i->ctx);
}

aks_irq *aks_irq_register(aks_device *d, int prefer_msi, int (*filter)(void *), void (*handler)(void *), void *ctx)
{
	int pin = -1, msi = -1, type;
	for (int n = 0; d->pci->getInterruptType(n, &type) == kIOReturnSuccess; n++) {
		if (type & kIOInterruptTypePCIMessaged) {
			if (msi < 0)
				msi = n;
		} else if (pin < 0) {
			pin = n;
		}
	}
	int index = (prefer_msi && msi >= 0) || pin < 0 ? msi : pin;
	if (index < 0)
		return NULL;
	aks_irq *i = (aks_irq *)IOMallocZero(sizeof(*i));
	i->filter = filter;
	i->handler = handler;
	i->ctx = ctx;
	i->msi = index == msi;
	i->workLoop = d->workLoop;
	i->source = filter
	    ? IOFilterInterruptEventSource::filterInterruptEventSource(d->pci, irq_action, irq_filter, d->pci, index)
	    : IOInterruptEventSource::interruptEventSource(d->pci, irq_action, d->pci, index);
	if (!i->source) {
		IOFree(i, sizeof(*i));
		return NULL;
	}
	i->source->setRefcon(i);
	i->source->disable();
	if (i->workLoop->addEventSource(i->source) != kIOReturnSuccess) {
		i->source->release();
		IOFree(i, sizeof(*i));
		return NULL;
	}
	return i;
}

int aks_irq_is_msi(aks_irq *i) { return i->msi; }
void aks_irq_enable(aks_irq *i) { i->source->enable(); }
void aks_irq_disable(aks_irq *i) { i->source->disable(); }

void aks_irq_free(aks_irq *i)
{
	i->source->disable();
	i->workLoop->removeEventSource(i->source);
	i->source->release();
	IOFree(i, sizeof(*i));
}

static void timer_action(OSObject *, IOTimerEventSource *sender)
{
	aks_timer *t = (aks_timer *)sender->getRefcon();
	t->fire(t->ctx);
}

aks_timer *aks_timer_new(aks_device *d, void (*fire)(void *), void *ctx)
{
	aks_timer *t = (aks_timer *)IOMallocZero(sizeof(*t));
	t->fire = fire;
	t->ctx = ctx;
	t->workLoop = d->workLoop;
	t->source = IOTimerEventSource::timerEventSource(d->pci, timer_action);
	if (!t->source || t->workLoop->addEventSource(t->source) != kIOReturnSuccess) {
		OSSafeReleaseNULL(t->source);
		IOFree(t, sizeof(*t));
		return NULL;
	}
	t->source->setRefcon(t);
	return t;
}

void aks_timer_arm_ms(aks_timer *t, uint32_t ms) { t->source->setTimeoutMS(ms); }
void aks_timer_cancel(aks_timer *t) { t->source->cancelTimeout(); }

void aks_timer_free(aks_timer *t)
{
	t->source->cancelTimeout();
	t->workLoop->removeEventSource(t->source);
	t->source->release();
	IOFree(t, sizeof(*t));
}

}
