// An IOEthernetController whose driver is Rust: it owns the PCI device, the work loop and the interface, and
// passes start/stop, enable/disable and frames to the rk_* functions of the driver crate linked into the kext.
// Transmit goes through a gated output queue, so rk_enable, rk_disable, rk_tx, interrupt handlers and timers
// all run on the one work loop and never at the same time.
#include <IOKit/network/IOEthernetController.h>
#include <IOKit/network/IOEthernetInterface.h>
#include <IOKit/network/IOGatedOutputQueue.h>
#include <IOKit/IOLib.h>
#include <net/kpi_interface.h>
#include "aks.h"

class AnathemaRustEthernet : public IOEthernetController {
	OSDeclareDefaultStructors(AnathemaRustEthernet)
	aks_device device;
	void *driver;
	IOEthernetInterface *interface;
	OSDictionary *media;
	IONetworkStats *stats;
	uint32_t received;
	uint64_t counted; // input packets this driver added to the ifnet's count
public:
	bool start(IOService *provider) override;
	void stop(IOService *provider) override;
	bool createWorkLoop() override;
	IOWorkLoop *getWorkLoop() const override;
	IOOutputQueue *createOutputQueue() override;
	bool configureInterface(IONetworkInterface *netif) override;
	IOReturn getHardwareAddress(IOEthernetAddress *address) override;
	IOReturn setMulticastMode(bool active) override;
	IOReturn setMulticastList(IOEthernetAddress *addresses, UInt32 count) override;
	IOReturn setPromiscuousMode(bool active) override;
	IOReturn enable(IONetworkInterface *netif) override;
	IOReturn disable(IONetworkInterface *netif) override;
	UInt32 outputPacket(mbuf_t packet, void *param) override;
	void receive(const uint8_t *frame, size_t len);
	void link(bool up, uint32_t mbit);
};

OSDefineMetaClassAndStructors(AnathemaRustEthernet, IOEthernetController)

bool AnathemaRustEthernet::createWorkLoop()
{
	device.workLoop = IOWorkLoop::workLoop();
	return device.workLoop != NULL;
}

IOWorkLoop *AnathemaRustEthernet::getWorkLoop() const
{
	return device.workLoop;
}

IOOutputQueue *AnathemaRustEthernet::createOutputQueue()
{
	return IOGatedOutputQueue::withTarget(this, getWorkLoop());
}

// the counters netstat shows live in the interface; the family leaves counting to the driver
bool AnathemaRustEthernet::configureInterface(IONetworkInterface *netif)
{
	if (!IOEthernetController::configureInterface(netif))
		return false;
	IONetworkData *data = netif->getParameter(kIONetworkStatsKey);
	stats = data ? (IONetworkStats *)data->getBuffer() : NULL;
	return stats != NULL;
}

bool AnathemaRustEthernet::start(IOService *provider)
{
	device.pci = OSDynamicCast(IOPCIDevice, provider);
	if (!device.pci || !IOEthernetController::start(provider))
		return false;
	device.maps = OSArray::withCapacity(2);
	if (!device.pci->open(this))
		return false;
	// one medium, or the interface has nothing to select and reports no link
	media = OSDictionary::withCapacity(1);
	IONetworkMedium *medium = IONetworkMedium::medium(kIOMediumEthernetAuto, 0);
	IONetworkMedium::addMedium(media, medium);
	publishMediumDictionary(media);
	setSelectedMedium(medium);
	medium->release();

	driver = rk_start(&device, (aks_eth *)this);
	if (!driver) {
		IOLog("AnathemaRustEthernet: the driver refused %s\n", provider->getName());
		device.pci->close(this);
		return false;
	}
	if (!attachInterface((IONetworkInterface **)&interface, true)) {
		IOLog("AnathemaRustEthernet: no interface\n");
		rk_stop(driver);
		driver = NULL;
		device.pci->close(this);
		return false;
	}
	registerService();
	return true;
}

void AnathemaRustEthernet::stop(IOService *provider)
{
	if (interface) {
		detachInterface(interface, true);
		OSSafeReleaseNULL(interface);
	}
	if (driver)
		rk_stop(driver);
	driver = NULL;
	OSSafeReleaseNULL(device.maps);
	OSSafeReleaseNULL(media);
	device.pci->close(this);
	IOEthernetController::stop(provider);
	OSSafeReleaseNULL(device.workLoop);
}

IOReturn AnathemaRustEthernet::getHardwareAddress(IOEthernetAddress *address)
{
	rk_mac(driver, address->bytes);
	return kIOReturnSuccess;
}

// the stack asks for these when it brings the interface up; a driver that filters in hardware needs hooks here
IOReturn AnathemaRustEthernet::setMulticastMode(bool) { return kIOReturnSuccess; }
IOReturn AnathemaRustEthernet::setMulticastList(IOEthernetAddress *, UInt32) { return kIOReturnSuccess; }
IOReturn AnathemaRustEthernet::setPromiscuousMode(bool) { return kIOReturnSuccess; }

IOReturn AnathemaRustEthernet::enable(IONetworkInterface *)
{
	if (rk_enable(driver) != 0)
		return kIOReturnIOError;
	getOutputQueue()->setCapacity(256);
	getOutputQueue()->start();
	return kIOReturnSuccess;
}

IOReturn AnathemaRustEthernet::disable(IONetworkInterface *)
{
	getOutputQueue()->stop();
	getOutputQueue()->flush();
	rk_disable(driver);
	return kIOReturnSuccess;
}

UInt32 AnathemaRustEthernet::outputPacket(mbuf_t packet, void *)
{
	// shortcut: one copy per frame onto the stack, jumbo frames are dropped; hand the mbuf chain to Rust when
	// the copy shows up in a profile
	uint8_t frame[1600];
	size_t len = mbuf_pkthdr_len(packet);
	if (len <= sizeof(frame) && mbuf_copydata(packet, 0, len, frame) == 0 && rk_tx(driver, frame, len) == 0)
		stats->outputPackets++;
	else
		stats->outputErrors++;
	freePacket(packet);
	return kIOReturnOutputSuccess;
}

void AnathemaRustEthernet::receive(const uint8_t *frame, size_t len)
{
	if (!interface)
		return;
	mbuf_t packet = allocatePacket((UInt32)len);
	if (!packet)
		return;
	if (mbuf_copyback(packet, 0, len, frame, MBUF_DONTWAIT) != 0) {
		freePacket(packet);
		return;
	}
	stats->inputPackets++;
	ifnet_t ifp = interface->getIfnet();
	struct ifnet_stats_param before = {}, after = {};
	ifnet_stat(ifp, &before);
	UInt32 handed = interface->inputPacket(packet, (UInt32)len);
	// netstat's Ipkts is the ifnet's packets_in. The 26B131 kernel's compat netif path never adds to it (QEMU:
	// 0 after 17 frames the stack took), unlike xnu-12377's source, so count here while nobody else does
	if (before.packets_in == counted) {
		ifnet_stat_increment_in(ifp, 1, (u_int32_t)len, 0);
		counted++;
	}
	if (++received <= 3) {
		ifnet_stat(ifp, &after);
		IOLog("AnathemaRustEthernet: rx frame %u, %lu bytes: inputPacket %u, ifnet packets_in %llu -> %llu\n",
		    received, len, handed, before.packets_in, after.packets_in);
	}
}

void AnathemaRustEthernet::link(bool up, uint32_t mbit)
{
	setLinkStatus(kIONetworkLinkValid | (up ? kIONetworkLinkActive : 0), getSelectedMedium(), (UInt64)mbit * 1000000);
}

extern "C" void aks_eth_rx(aks_eth *e, const uint8_t *frame, size_t len)
{
	((AnathemaRustEthernet *)e)->receive(frame, len);
}

extern "C" void aks_eth_link(aks_eth *e, int up, uint32_t mbit)
{
	((AnathemaRustEthernet *)e)->link(up != 0, mbit);
}
