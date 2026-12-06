// Brightness for the built-in eDP panel of an AMD APU (Radeon 860M, 1002:1114) that macOS shows only through the
// firmware's framebuffer: no display driver, so no AppleBacklightDisplay and nothing behind the brightness keys.
//
// Keys: the firmware turns Fn+F5/F6 into embedded controller queries (_Q11/_Q12 on the Lenovo 83JN), and those
// end in Notify(\_SB.PCI0.GPPA.VGA.LCD, 0x87/0x86), which AppleACPIPlatform passes to the LCD nub's clients as
// kIOACPIMessageDeviceNotification. That needs Apple's AppleACPIEC in the collection, or no query ever runs.
// The panel: the LCD's _BCM only hands the level to the AMD display driver (ATIF, AFN7), so nothing happens
// without one. An OLED panel has no PWM and takes its brightness in nits over the DisplayPort AUX channel, which
// this driver drives the way Linux's amdgpu does (dc/dce/dce_aux.c, dc/link/protocols/link_edp_panel_control.c),
// with the register offsets of DCN 3.5 (asic_reg/dcn/dcn_3_5_0_offset.h).
//
// machdep.anathema_backlight reads and sets the level in nits (kexts get no hw node; net.anathema is Wi-Fi's).
#include <IOKit/IOService.h>
#include <IOKit/IOLib.h>
#include <IOKit/IOLocks.h>
#include <IOKit/IOMemoryDescriptor.h>
#include <pexpert/pexpert.h>
#include <sys/systm.h>
#include <sys/errno.h>
#include <sys/sysctl.h>

class AnathemaBacklight : public IOService {
	OSDeclareDefaultStructors(AnathemaBacklight)
public:
	bool start(IOService *provider) override;
	void stop(IOService *provider) override;
	int set(UInt32 nits);
	UInt32 level() const { return nits; }

private:
	UInt32 rd(UInt32 reg) const;
	void wr(UInt32 reg, UInt32 value);
	bool wait(UInt32 reg, UInt32 mask, UInt32 value);
	int transaction(bool write, UInt32 address, UInt8 *buffer, UInt32 length);
	bool dpcd(bool write, UInt32 address, void *buffer, UInt32 length);
	bool viewportMatches();
	bool findPanel();
	UInt32 readLevel();
	void step(bool up);
	static IOReturn notification(void *target, void *, UInt32 type, IOService *, void *argument, vm_size_t size);

	IOMemoryMap *mmio;
	volatile UInt32 *regs;
	IOLock *lock;
	IONotifier *notifier;
	UInt32 aux; // the AUX engine's first register
	bool vesa, oled;
	UInt32 nits;
};

OSDefineMetaClassAndStructors(AnathemaBacklight, IOService)

// DCN register segment 2 (DCN_BASE__INST0_SEG2 on these APUs) and the offsets in it
enum : UInt32 {
	kSeg2 = 0x34c0,
	kHubpViewport = 0x05ea, // HUBP0_DCSURF_PRI_VIEWPORT_DIMENSION, 0xdc per pipe
	kAux0 = 0x1f50,         // DP_AUX0_AUX_CONTROL, 0x1c per AUX engine
	kAuxCount = 5,
	// within an AUX engine
	kControl = 0, kSwControl = 1, kArbControl = 2, kInterruptControl = 3, kSwStatus = 4, kSwData = 6,
	// fields
	kAuxEnable = 1u << 0,
	kArbStatusShift = 2, kArbSoftware = 1, kArbDmcu = 2,
	kArbSwRequest = 1u << 16, kArbSwDone = 1u << 17,
	kSwDoneAck = 1u << 1,
	kSwGo = 1u << 0, kSwStartDelay = 0xf0, kSwWriteBytes = 0x1f0000,
	kStatusDone = 1u << 0, kStatusTimeout = 0xf0, kStatusHpdGone = 1u << 9,
	kStatusInvalid = (1u << 14) | (1u << 20) | (1u << 22) | (1u << 23),
	kDataRead = 1u << 0, kDataByte = 0xff00, kDataIndex = 0x1f0000, kDataNoIncrement = 1u << 31,
	// AUX timeout 400 us * 6, as amdgpu polls it
	kPollUS = 10, kPollTries = 240,
};

// DPCD
enum : UInt32 {
	kEdpRevision = 0x700, kEdpGeneralCap2 = 0x703, kEdpLuminanceCapable = 1 << 4,
	kEdpModeSet = 0x721, kEdpLuminanceEnable = 1 << 7, kEdpTargetLuminance = 0x734,
	kSinkCaps = 0x317, kSinkSdrAux = 1 << 0, kSinkOled = 1 << 4,
	kSourceLevel = 0x320, kSourcePeak = 0x326, kSourceControl = 0x32e,
};

// never dark: 5 nits is still readable on the OLED; 500 is its SDR maximum (EDID: DisplayID luminance block)
enum : UInt32 { kMinNits = 5, kMaxNits = 500, kTransitionMS = 50 };

static AnathemaBacklight *gBacklight;

UInt32 AnathemaBacklight::rd(UInt32 reg) const
{
	return regs[kSeg2 + reg];
}

void AnathemaBacklight::wr(UInt32 reg, UInt32 value)
{
	regs[kSeg2 + reg] = value;
}

bool AnathemaBacklight::wait(UInt32 reg, UInt32 mask, UInt32 value)
{
	for (int i = 0; i < kPollTries; i++, IODelay(kPollUS))
		if ((rd(reg) & mask) == value)
			return true;
	return false;
}

// One native AUX request on engine `aux`, register for register as dce_aux.c (acquire_engine,
// submit_channel_request, get_channel_status, read_channel_reply, release_engine), except that an engine the
// firmware left off stays off. Returns the reply (0 ACK, 1 NACK, 2 DEFER) or -1.
int AnathemaBacklight::transaction(bool write, UInt32 address, UInt8 *buffer, UInt32 length)
{
	UInt32 a = aux, v;
	if (!(rd(a + kControl) & kAuxEnable) || ((rd(a + kArbControl) >> kArbStatusShift) & 3) == kArbDmcu)
		return -1;
	wr(a + kArbControl, rd(a + kArbControl) | kArbSwRequest);
	int reply = -1;
	if (((rd(a + kArbControl) >> kArbStatusShift) & 3) == kArbSoftware) {
		wr(a + kInterruptControl, rd(a + kInterruptControl) | kSwDoneAck);
		wait(a + kSwStatus, kStatusDone, 0);
		UInt32 bytes = (length ? 4 : 3) + (write ? length : 0);
		wr(a + kSwControl, (rd(a + kSwControl) & ~(kSwStartDelay | kSwWriteBytes)) | bytes << 16);
		v = (rd(a + kSwData) & ~(kDataIndex | kDataRead | kDataNoIncrement | kDataByte)) | kDataNoIncrement |
		    ((write ? 0x80 : 0x90) | (address >> 16 & 0xf)) << 8;
		wr(a + kSwData, v);
		v = (v & ~(kDataNoIncrement | kDataByte)) | (address >> 8 & 0xff) << 8;
		wr(a + kSwData, v);
		v = (v & ~kDataByte) | (address & 0xff) << 8;
		wr(a + kSwData, v);
		if (length) {
			v = (v & ~kDataByte) | (length - 1) << 8;
			wr(a + kSwData, v);
		}
		for (UInt32 i = 0; write && i < length; i++) {
			v = (v & ~kDataByte) | UInt32(buffer[i]) << 8;
			wr(a + kSwData, v);
		}
		wr(a + kSwControl, rd(a + kSwControl) | kSwGo);

		wait(a + kSwStatus, kStatusDone, kStatusDone);
		UInt32 status = rd(a + kSwStatus), count = status >> 24 & 0x1f;
		if ((status & kStatusDone) && !(status & (kStatusHpdGone | kStatusTimeout | kStatusInvalid)) && count) {
			v = rd(a + kSwData) & ~kDataIndex;
			wr(a + kSwData, v);
			v |= kDataNoIncrement;
			wr(a + kSwData, v);
			v |= kDataRead;
			wr(a + kSwData, v);
			reply = (rd(a + kSwData) >> 8 & 0xff) >> 4;
			if (reply == 0 && !write) {
				if (count - 1 != length)
					reply = -1;
				for (UInt32 i = 0; reply == 0 && i < length; i++)
					buffer[i] = rd(a + kSwData) >> 8 & 0xff;
			}
		}
	}
	wr(a + kArbControl, (rd(a + kArbControl) & ~kArbSwRequest) | kArbSwDone);
	return reply;
}

bool AnathemaBacklight::dpcd(bool write, UInt32 address, void *buffer, UInt32 length)
{
	// a sink that is busy says DEFER; amdgpu tries up to 6 times
	for (int i = 0; i < 7; i++, IOSleep(1)) {
		int reply = transaction(write, address, static_cast<UInt8 *>(buffer), length);
		if (reply == 0)
			return true;
		if (reply == 1)
			return false;
	}
	return false;
}

// Proof that this is DCN 3.5 with the register segment assumed above, before any write: one display pipe scans
// out a surface the size of the firmware's framebuffer.
bool AnathemaBacklight::viewportMatches()
{
	for (UInt32 pipe = 0; pipe < 4; pipe++) {
		UInt32 v = rd(kHubpViewport + pipe * 0xdc);
		IOLog("AnathemaBacklight: pipe %u viewport %ux%u\n", pipe, v & 0x3fff, v >> 16 & 0x3fff);
		if ((v & 0x3fff) == PE_state.video.v_width && (v >> 16 & 0x3fff) == PE_state.video.v_height)
			return true;
	}
	IOLog("AnathemaBacklight: no pipe shows the %lux%lu framebuffer, not a DCN 3.5 as expected: hands off\n",
	      PE_state.video.v_width, PE_state.video.v_height);
	return false;
}

// the eDP sink: the AUX engine whose sink has an eDP revision
bool AnathemaBacklight::findPanel()
{
	for (UInt32 i = 0; i < kAuxCount; i++) {
		aux = kAux0 + i * 0x1c;
		UInt8 rev = 0, caps = 0, cap2 = 0;
		if (!(rd(aux + kControl) & kAuxEnable) || !dpcd(false, kEdpRevision, &rev, 1) || !rev)
			continue;
		dpcd(false, kSinkCaps, &caps, 1);
		dpcd(false, kEdpGeneralCap2, &cap2, 1);
		// as amdgpu: brightness over AUX for OLED panels, then VESA's luminance registers if the panel has them
		vesa = cap2 & kEdpLuminanceCapable;
		oled = caps & kSinkOled;
		IOLog("AnathemaBacklight: eDP rev %#x on AUX %u, sink caps %#x, general cap 2 %#x\n", rev, i, caps, cap2);
		if (oled || (caps & kSinkSdrAux) || vesa)
			return true;
		IOLog("AnathemaBacklight: the panel takes its brightness over PWM, which this driver does not do\n");
		return false;
	}
	IOLog("AnathemaBacklight: no eDP sink on any enabled AUX engine\n");
	return false;
}

// millinits as the firmware left them, in nits; 0 if the panel does not say
UInt32 AnathemaBacklight::readLevel()
{
	UInt32 m = 0;
	if (vesa) {
		dpcd(false, kEdpTargetLuminance, &m, 3);
		return m / 1000;
	}
	// the firmware writes its level to 0x320; 0x326 is what the panel runs at now: peak, then average
	if (dpcd(false, kSourceLevel, &m, 4) && m)
		return m / 1000;
	UInt32 now[2] = {};
	if (dpcd(false, kSourcePeak, now, 8) && now[1] && now[1] <= now[0])
		return now[1] / 1000;
	return 0;
}

int AnathemaBacklight::set(UInt32 n)
{
	n = n < kMinNits ? kMinNits : n > kMaxNits ? kMaxNits : n;
	UInt32 m = n * 1000;
	UInt8 b = 0;
	bool ok;
	IOLockLock(lock);
	if (vesa) {
		// link_edp_panel_control.c, BACKLIGHT_CONTROL_VESA_AUX: AMD's control off, VESA's on, the target
		if (dpcd(false, kSourceControl, &b, 1) && b) {
			b = 0;
			dpcd(true, kSourceControl, &b, 1);
		}
		ok = dpcd(false, kEdpModeSet, &b, 1);
		b |= kEdpLuminanceEnable;
		ok = ok && dpcd(true, kEdpModeSet, &b, 1) && dpcd(true, kEdpTargetLuminance, &m, 3);
	} else {
		// BACKLIGHT_CONTROL_AMD_AUX: VESA's control off, millinits and transition time, AUX control on for OLED
		if (dpcd(false, kEdpModeSet, &b, 1) && (b & kEdpLuminanceEnable)) {
			b &= ~kEdpLuminanceEnable;
			dpcd(true, kEdpModeSet, &b, 1);
		}
		UInt8 level[6] = {UInt8(m), UInt8(m >> 8), UInt8(m >> 16), UInt8(m >> 24), kTransitionMS, 0};
		b = oled;
		ok = dpcd(true, kSourceLevel, level, sizeof(level)) && dpcd(true, kSourceControl, &b, 1);
	}
	if (ok)
		nits = n;
	IOLockUnlock(lock);
	IOLog("AnathemaBacklight: %u nits%s\n", n, ok ? "" : ": the panel did not take it");
	return ok ? 0 : EIO;
}

// about a quarter per key press, so 16 presses go from minimum to maximum and each looks like the same step
void AnathemaBacklight::step(bool up)
{
	UInt32 n = nits ? nits : 100;
	if (up)
		n = n * 4 / 3 > n ? n * 4 / 3 : n + 1;
	else
		n = n * 3 / 4;
	if (up && nits >= kMaxNits)
		return; // a level above the maximum, from the firmware, is not taken down by "brighter"
	set(n);
}

IOReturn AnathemaBacklight::notification(void *target, void *, UInt32 type, IOService *, void *argument,
                                         vm_size_t size)
{
	// kIOACPIMessageDeviceNotification, iokit_family_msg(sub_iokit_acpi, 0x10), with the notify value
	if (type != 0xe0028010 || !argument || size < 4)
		return kIOReturnSuccess;
	UInt32 code = *static_cast<UInt32 *>(argument);
	if (code == 0x86 || code == 0x87)
		static_cast<AnathemaBacklight *>(target)->step(code == 0x86);
	return kIOReturnSuccess;
}

static int backlightSysctl(struct sysctl_oid *, void *, int, struct sysctl_req *req)
{
	AnathemaBacklight *b = gBacklight;
	if (!b)
		return ENODEV;
	int value = int(b->level());
	int error = sysctl_handle_int(nullptr, &value, 0, req);
	if (error || !req->newptr)
		return error;
	return value > 0 ? b->set(UInt32(value)) : EINVAL;
}

SYSCTL_DECL(_machdep);
SYSCTL_PROC(_machdep, OID_AUTO, anathema_backlight, CTLTYPE_INT | CTLFLAG_RW | CTLFLAG_LOCKED, nullptr, 0,
            backlightSysctl, "I", "panel brightness in nits (5 to 500)");

bool AnathemaBacklight::start(IOService *provider)
{
	if (!IOService::start(provider))
		return false;
	// the register BAR is the 512 KiB one (BAR 5; BAR 0 is the framebuffer, 2 the doorbells, 4 I/O ports)
	for (UInt32 i = 0; !mmio && i < provider->getDeviceMemoryCount(); i++) {
		IODeviceMemory *m = provider->getDeviceMemoryWithIndex(i);
		if (m && m->getLength() == 0x80000)
			mmio = provider->mapDeviceMemoryWithIndex(i, kIOMapInhibitCache);
	}
	lock = IOLockAlloc();
	if (!mmio || !lock) {
		IOLog("AnathemaBacklight: no register BAR\n");
		stop(provider);
		return false;
	}
	regs = reinterpret_cast<volatile UInt32 *>(mmio->getVirtualAddress());
	if (!viewportMatches() || !findPanel()) {
		stop(provider);
		return false;
	}
	nits = readLevel();
	IOLog("AnathemaBacklight: %s control, now %u nits\n", vesa ? "VESA luminance" : oled ? "AMD AUX (OLED)" : "AMD AUX",
	      nits);

	// the keys: Notify(LCD, 0x86/0x87) on the panel's ACPI node below this GPU's
	IORegistryEntry *acpi = OSDynamicCast(IORegistryEntry, provider->getProperty("acpi-device"));
	const IORegistryPlane *plane = IORegistryEntry::getPlane("IOACPIPlane");
	OSIterator *children = acpi && plane ? acpi->getChildIterator(plane) : nullptr;
	while (OSObject *o = children ? children->getNextObject() : nullptr) {
		IOService *lcd = OSDynamicCast(IOService, o);
		if (lcd && !strcmp(lcd->getName(plane), "LCD")) {
			notifier = lcd->registerInterest(gIOGeneralInterest, notification, this);
			break;
		}
	}
	OSSafeReleaseNULL(children);
	IOLog("AnathemaBacklight: brightness keys %s\n", notifier ? "on the LCD node" : "not found, only the sysctl");

	gBacklight = this;
	sysctl_register_oid(&sysctl__machdep_anathema_backlight);
	registerService();
	return true;
}

void AnathemaBacklight::stop(IOService *provider)
{
	if (gBacklight == this) {
		sysctl_unregister_oid(&sysctl__machdep_anathema_backlight);
		gBacklight = nullptr;
	}
	if (notifier)
		notifier->remove();
	notifier = nullptr;
	OSSafeReleaseNULL(mmio);
	if (lock)
		IOLockFree(lock);
	lock = nullptr;
	IOService::stop(provider);
}
