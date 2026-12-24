// MediaTek MT7925 Bluetooth (the USB half of the Wi-Fi card): loads the chip's firmware, as Linux's btusb/btmtk does, and then
// lets go of the interface. From there on it is an ordinary USB HCI controller, which bluetoothd drives itself through IOUSBHost
// (its "bm3_usb" code), as it does a Bluetooth dongle in a Mac. For that bluetoothd (26C62, x86_64) wants two things:
//  - a USB controller by the name Apple's own have; without it (or a Mac's board id) it waits for a PCIe one;
//  - a dongle it knows, by the ids in the I/O Registry: vendor 0a12 (CSR) or 0a5c (Broadcom) is a plain HCI dongle to it. The product
//    name must stay the device's own, or it counts as the Mac's internal controller, which is spoken to in Broadcom's language.
// (And the NVRAM variable bluetoothInternalControllerInfo, which AnathemaACPIPlatform puts there.)
// Both are given here once the firmware runs. The device's own descriptor stays as it is.
// Opt in with a boot-arg: anbt=1 only reads the chip's ids, anbt=2 does the above. anbtid=0xVVVVPPPP names another id, 0 none.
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
#include <IOKit/acpi/IOACPIPlatformDevice.h>
#include <pexpert/pexpert.h>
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

// The USB port the module's Bluetooth half sits on, where the firmware's ACPI tables have a reset line for it (_PRR names the power
// resource, AMD laptops call it BTPR). One pulse per start: the chip keeps its power over a restart of the PC, and one that the last
// system left half loaded answers neither USB nor us (seen on a 0489:e111: gone from the bus until this).
class AnathemaBTPort : public IOService {
    OSDeclareDefaultStructors(AnathemaBTPort)
public:
    IOService *probe(IOService *provider, SInt32 *score) override {
        unsigned mode = 0;
        PE_parse_boot_argn("anbt", &mode, sizeof mode);
        auto *port = OSDynamicCast(IOACPIPlatformDevice, provider);
        if (mode != 2 || !port || port->validateObject("_PRR") != kIOReturnSuccess || port->validateObject("BTPR._RST") != kIOReturnSuccess)
            return nullptr;
        return IOService::probe(provider, score);
    }
    bool start(IOService *provider) override {
        IOLog("AnathemaBT: reset line of %s: 0x%x\n", provider->getName(),
              static_cast<IOACPIPlatformDevice *>(provider)->evaluateObject("BTPR._RST"));
        return false;
    }
};
OSDefineMetaClassAndStructors(AnathemaBTPort, IOService)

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
void introduce(IOUSBHostDevice *dev) {
    dev->setProperty("AnathemaBT", true);
    unsigned ids = 0x0a120001;
    PE_parse_boot_argn("anbtid", &ids, sizeof ids);
    if (!ids) return;
    dev->setProperty("idVendor", ids >> 16, 16);
    dev->setProperty("idProduct", ids & 0xffff, 16);
    dev->setName("Bluetooth USB Host Controller");
    IOLog("AnathemaBT: shown to bluetoothd as the dongle %04x:%04x\n", ids >> 16, ids & 0xffff);
}
} // namespace

IOService *AnathemaBT::probe(IOService *provider, SInt32 *score) {
    unsigned mode = 0;
    PE_parse_boot_argn("anbt", &mode, sizeof mode);
    auto *intf = OSDynamicCast(IOUSBHostInterface, provider);
    if (intf && intf->getDevice() && intf->getDevice()->getProperty("AnathemaBT"))
        mode = 0;       // matched again, but its firmware runs: a second load would take the chip away from bluetoothd
    return mode == 1 || mode == 2 ? IOService::probe(provider, score) : nullptr;
}

bool AnathemaBT::start(IOService *provider) {
    auto *intf = OSDynamicCast(IOUSBHostInterface, provider);
    IOUSBHostDevice *dev = intf ? intf->getDevice() : nullptr;
    if (!dev || !IOService::start(provider)) return false;
    if (!intf->open(this)) { IOLog("AnathemaBT: interface busy\n"); return false; }
    Bus bus{intf};
    btmtk::UsbWmt<Bus> w(bus);
    btmtk::ChipId id;
    unsigned failed = 0, mode = 0;
    PE_parse_boot_argn("anbt", &mode, sizeof mode);
    if (mode == 1) {
        if (btmtk::readChipId(w, id))
            IOLog("AnathemaBT: chip %08x dev %04x fw version %08x flavor %d\n", id.chip, id.dev, id.fwVersion, id.flavor);
        else IOLog("AnathemaBT: chip id read failed\n");
        intf->close(this);
        return false;
    }
    uint64_t t0 = mach_absolute_time(), ns;
    btmtk::SetupStep st = btmtk::SetupStep::ChipId;
    for (unsigned i = 0; i < 2 && st != btmtk::SetupStep::Ok && st != btmtk::SetupStep::Firmware && st != btmtk::SetupStep::WrongChip; ++i) {
        bool reset = i && btmtk::resetSubsystem(w);     // as Linux: only when the first try failed
        st = btmtk::setup(w, anbt_fw, anbt_fw_size, id, failed);
        IOLog("AnathemaBT: attempt %u%s: %s\n", i + 1, reset ? " after a reset" : "", stepName(st));
    }
    absolutetime_to_nanoseconds(mach_absolute_time() - t0, &ns);
    IOLog("AnathemaBT: chip %04x, firmware before %08x, set-up: %s (section %u) in %llu ms\n", id.dev, id.fwVersion, stepName(st),
          failed, ns / 1000000);
    intf->close(this);
    if (st == btmtk::SetupStep::Ok)
        introduce(dev);
    return false; // the interface is bluetoothd's
}
