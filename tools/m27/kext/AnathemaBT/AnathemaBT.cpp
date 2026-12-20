// MT7925 Bluetooth (USB 13d3:3608) controller setup for the Zenbook S16. Opt in with a boot-arg. NOT RUN ON THE CHIP.
//   anbt=1  read-only: chip id, device id, firmware version and flavor over vendor control reads. Nothing written.
//   anbt=2  and download the pinned RAM code (BT_RAM_CODE_MT7925_1_1_hdr.bin, built into the kext), write the
//           endpoint reset option and turn Bluetooth on with WMT FUNC_CTRL. Then the interface is let go so the
//           system's HCI transport can take it.
// Every line starts "AnathemaBT: ". The kext never keeps a service: start() always returns false.
// Protocol: btmtk_wmt.h (host-tested with test_btmtk.cpp and test_btmtk_usb.cpp).
#include <IOKit/IOLib.h>
#include <kern/clock.h>
/* RootDomain.h (pulled in by IOUSBHostDevice.h) uses these without declaring them in this SDK; as in AnathemaAXEN */
typedef uint64_t IOPMDriverAssertionID;
typedef uint64_t IOPMDriverAssertionType;
typedef uint32_t IOPMDriverAssertionLevel;
#include <IOKit/usb/IOUSBHostDevice.h>
#include <IOKit/usb/IOUSBHostInterface.h>
#include <pexpert/pexpert.h>
#include <IOKit/IODeviceTreeSupport.h>
#include "btmtk_wmt.h"

extern "C" const unsigned char anbt_fw[];
extern "C" const unsigned int anbt_fw_size;

class AnathemaBT : public IOService {
    OSDeclareDefaultStructors(AnathemaBT)
public:
    IOService *probe(IOService *, SInt32 *) override;
    bool start(IOService *) override;
};
OSDefineMetaClassAndStructors(AnathemaBT, IOService)

namespace {
constexpr uint32_t kCtrlTimeoutMs = 1000;
struct Bus {
    IOUSBHostInterface *intf;
    unsigned errors = 0;
    bool ctrl(uint8_t type, uint8_t req, uint16_t value, uint16_t index, uint8_t *buf, uint16_t len, uint16_t &actual) {
        StandardUSB::DeviceRequest r;
        r.bmRequestType = type; r.bRequest = req; r.wValue = value; r.wIndex = index; r.wLength = len;
        uint32_t done = 0;
        IOReturn ret = intf->deviceRequest(r, buf, done, kCtrlTimeoutMs);
        actual = uint16_t(done);
        if (ret != kIOReturnSuccess && errors++ < 10)
            IOLog("AnathemaBT: control %02x/%02x value %04x index %04x failed 0x%x\n", type, req, value, index, ret);
        return ret == kIOReturnSuccess;
    }
    void sleepMs(unsigned ms) { IOSleep(ms); }
};
const char *stepName(btmtk::SetupStep s) {
    switch (s) {
    case btmtk::SetupStep::Ok: return "ok";
    case btmtk::SetupStep::ChipId: return "chip id read failed";
    case btmtk::SetupStep::WrongChip: return "not an MT7925";
    case btmtk::SetupStep::Firmware: return "built-in firmware rejected";
    case btmtk::SetupStep::Download: return "download failed";
    case btmtk::SetupStep::Enable: return "FUNC_CTRL on failed";
    }
    return "?";
}
} // namespace

IOService *AnathemaBT::probe(IOService *provider, SInt32 *score) {
    unsigned mode = 0;
    if (!PE_parse_boot_argn("anbt", &mode, sizeof mode) || (mode != 1 && mode != 2)) return nullptr;
    auto *intf = OSDynamicCast(IOUSBHostInterface, provider);
    auto *dev = intf ? intf->getDevice() : nullptr;
    auto *d = dev ? dev->getDeviceDescriptor() : nullptr;
    if (!d || d->idVendor != 0x13d3 || d->idProduct != 0x3608) return nullptr;
    return IOService::probe(provider, score);
}

bool AnathemaBT::start(IOService *provider) {
    unsigned mode = 0;
    PE_parse_boot_argn("anbt", &mode, sizeof mode);
    auto *intf = OSDynamicCast(IOUSBHostInterface, provider);
    if (!intf || !IOService::start(provider)) return false;
    if (!intf->open(this)) { IOLog("AnathemaBT: interface busy\n"); return false; }
    Bus bus{intf};
    btmtk::UsbWmt<Bus> w(bus);
    uint64_t t0 = mach_absolute_time();
    if (mode == 1) {
        btmtk::ChipId id;
        if (btmtk::readChipId(w, id))
            IOLog("AnathemaBT: chip %08x dev %04x fw version %08x flavor %d\n", id.chip, id.dev, id.fwVersion, id.flavor);
        else IOLog("AnathemaBT: chip id read failed\n");
    } else {
        char name[96];
        btmtk::ChipId id; unsigned failed = 0;
        IOLog("AnathemaBT: built-in firmware %u bytes\n", anbt_fw_size);
        auto st = btmtk::setup(w, anbt_fw, anbt_fw_size, id, failed);
        if (btmtk::fwName(name, sizeof name, id.dev, id.fwVersion) > 0)
            IOLog("AnathemaBT: chip wants %s\n", name);
        uint64_t ns; absolutetime_to_nanoseconds(mach_absolute_time() - t0, &ns);
        IOLog("AnathemaBT: dev %04x setup: %s (section %u, last exchange %u polls, stale %u) in %llu ms\n",
              id.dev, stepName(st), failed, w.polls, w.stale, ns / 1000000);
    }
    intf->close(this);
    // anbtboard=1 (with anbt=2): give the device tree root a board-id. bluetoothd (FindTransportType) reads it to pick the transport:
    // 14 Intel-Mac board ids make it use its own USB path (bm3_usb), 27 more the UART one, and with none, or any other, it takes the
    // PCIe one (AppleSunriseBluetooth, which does not exist here). It reads it once, when it starts. Mac-F60DEB81FF30ACF6 is the first
    // of the USB ids in its table. Only set when the tree has none.
    unsigned board = 0;
    if (mode == 2 && PE_parse_boot_argn("anbtboard", &board, sizeof board) && board == 1) {
        IORegistryEntry *root = IORegistryEntry::fromPath("/", gIODTPlane);
        if (!root) IOLog("AnathemaBT: no device tree root, board-id not set\n");
        else {
            if (root->getProperty("board-id")) IOLog("AnathemaBT: the tree already has a board-id\n");
            else {
                static const char id[] = "Mac-F60DEB81FF30ACF6";
                OSData *d = OSData::withBytes(id, sizeof id);
                if (d) { root->setProperty("board-id", d); d->release(); IOLog("AnathemaBT: board-id set to %s\n", id); }
            }
            root->release();
        }
    }
    // anbtspoof=1 (with anbt=2): bluetoothd's own USB path (bm3_usb, Found_USB_Dongle) only takes a device whose idVendor/idProduct
    // are in its table, 13d3:3608 is not, and it stays silent after "Booting chipset". This changes the two properties in the I/O
    // Registry entry of the device (not the chip's descriptor, so the user-space USB client still talks to the real device) to an id
    // that is on its list: 1 = 0e8d:7922 (MediaTek MT7922), or anbtspoof=0xVVVVPPPP for another one on the list.
    unsigned spoof = 0;
    if (mode == 2 && PE_parse_boot_argn("anbtspoof", &spoof, sizeof spoof) && spoof) {
        unsigned vid = spoof == 1 ? 0x0e8d : (spoof >> 16) & 0xffff, pid = spoof == 1 ? 0x7922 : spoof & 0xffff;
        IOUSBHostDevice *hd = intf->getDevice();
        if (!hd) IOLog("AnathemaBT: no USB device node, id not changed\n");
        else {
            OSNumber *v = OSNumber::withNumber(vid, 16), *pr = OSNumber::withNumber(pid, 16);
            if (v && pr) {
                hd->setProperty("idVendor", v); hd->setProperty("idProduct", pr);
                // BlueTool (what bluetoothd's chipset boot asks through the com.apple.BlueTool service) looks for the device by its
                // registry name, "Bluetooth USB Host Controller" (its strings: "waiting Bluetooth USB Host Controller or Broadcom
                // Bluetooth Download Device service"), and this one is called Wireless_Device
                hd->setName("Bluetooth USB Host Controller");
                hd->setProperty("USB Product Name", "Bluetooth USB Host Controller");
                IOLog("AnathemaBT: registry id of the device changed to %04x:%04x for bluetoothd\n", vid, pid);
            }
            if (v) v->release();
            if (pr) pr->release();
        }
    }
    return false; // let the system's Bluetooth transport match the interface
}
