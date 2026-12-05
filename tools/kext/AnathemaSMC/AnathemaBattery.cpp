// The battery and AC adapter of a PC laptop as an IOPMPowerSource, which is where powerd (pmset -g batt, the menu
// bar) takes them from: polls the ACPI control method battery (_BIX or _BIF, _BST) and the adapter (_PSR), and
// hands the same numbers to AnathemaSMC for the power keys.
#include <IOKit/IOLib.h>
#include <IOKit/IOTimerEventSource.h>
#include <IOKit/IOWorkLoop.h>
#include <IOKit/pwr_mgt/IOPM.h>
#include <IOKit/pwr_mgt/IOPMPowerSource.h>
#include "AnathemaPower.h"
#include "acpica.h"

class AnathemaBattery : public IOPMPowerSource {
	OSDeclareDefaultStructors(AnathemaBattery)
public:
	bool init(OSDictionary *personality) override;
	bool start(IOService *provider) override;
	void stop(IOService *provider) override;

private:
	const AcpiObject *evaluate(void *handle, const char *method, UInt32 type, UInt32 count = 0);
	void set(const char *key, OSObject *value);
	void set(const char *key, UInt64 value);
	void poll();
	static void timeout(OSObject *owner, IOTimerEventSource *timer);

	void *battery, *adapter;
	IOWorkLoop *workLoop;
	IOTimerEventSource *timer;
	AnathemaPower last;
	bool logged;
	UInt8 result[1024];
};

OSDefineMetaClassAndStructors(AnathemaBattery, IOPMPowerSource)

enum { kPollMS = 30000 };

// IOKit makes a matched driver with init(personality), which goes past IOPMPowerSource::init() and the property
// keys it creates; every setter would then use a null key
bool AnathemaBattery::init(OSDictionary *personality)
{
	if (!IOPMPowerSource::init())
		return false;
	if (personality)
		getPropertyTable()->merge(personality);
	return true;
}

struct Lookup {
	const char *name;
	void *handle;
};

// keeps the first device, or the first whose ACPI name (padded with _ to four characters) is the one asked for
static UInt32 lookup(void *handle, UInt32, void *context, void **)
{
	Lookup *l = static_cast<Lookup *>(context);
	char name[8] = {};
	AcpiBuffer buffer = {sizeof(name), name};
	if (l->handle || (l->name && AcpiGetName(handle, 1, &buffer) != 0))
		return 0;
	for (int i = 3; i > 0 && name[i] == '_'; i--)
		name[i] = 0;
	if (!l->name || !strcmp(name, l->name))
		l->handle = handle;
	return 0;
}

static void *findDevice(const char *hid, const char *name)
{
	char id[9];
	strlcpy(id, hid, sizeof(id));
	Lookup l = {name, nullptr};
	AcpiGetDevices(id, lookup, &l, nullptr);
	return l.handle;
}

// the method's result, which lives in this->result until the next call: an object of this type, for a package
// its elements and at least count of them
const AcpiObject *AnathemaBattery::evaluate(void *handle, const char *method, UInt32 type, UInt32 count)
{
	char path[8];
	strlcpy(path, method, sizeof(path));
	AcpiBuffer buffer = {sizeof(result), result};
	if (!handle || AcpiEvaluateObject(handle, path, nullptr, &buffer) != 0)
		return nullptr;
	const AcpiObject *o = reinterpret_cast<const AcpiObject *>(result);
	if (buffer.length < sizeof(*o) || o->type != type)
		return nullptr;
	if (type != kAcpiPackage)
		return o;
	return o->count >= count ? o->elements : nullptr;
}

// ACPI says 0xFFFFFFFF for a value it does not know
static UInt32 number(const AcpiObject &o)
{
	return o.type == kAcpiInteger && o.integer < 0xffffffff ? UInt32(o.integer) : 0;
}

static OSSymbol *text(const AcpiObject &o)
{
	char s[32] = {};
	if ((o.type == kAcpiString || o.type == kAcpiBuffer) && o.string)
		strlcpy(s, o.string, o.count + 1 < sizeof(s) ? o.count + 1 : sizeof(s));
	return const_cast<OSSymbol *>(OSSymbol::withCString(s));
}

void AnathemaBattery::set(const char *key, OSObject *value)
{
	const OSSymbol *k = OSSymbol::withCString(key);
	setPSProperty(k, value);
	OSSafeReleaseNULL(k);
}

void AnathemaBattery::set(const char *key, UInt64 value)
{
	OSNumber *n = OSNumber::withNumber(value, 32);
	set(key, n);
	OSSafeReleaseNULL(n);
}

void AnathemaBattery::poll()
{
	// _STA bit 4: a battery is in the bay
	const AcpiObject *o = evaluate(battery, "_STA", kAcpiInteger);
	bool installed = !o || (o->integer & 0x10);

	// _BIX is _BIF with a revision in front and more behind: power unit, design capacity, full capacity,
	// technology, design voltage, ... cycle count at 8, and the strings at 16 instead of 9
	UInt32 unit = 1, design = 0, full = 0, designMV = 0, cycles = 0;
	const AcpiObject *info = evaluate(battery, "_BIX", kAcpiPackage, 20);
	unsigned strings = 16;
	if (info) {
		cycles = number(info[8]);
		info++;
	} else {
		info = evaluate(battery, "_BIF", kAcpiPackage, 13);
		strings = 9;
	}
	if (info) {
		unit = number(info[0]);
		design = number(info[1]);
		full = number(info[2]);
		designMV = number(info[4]);
		const AcpiObject *s = info - (strings == 16) + strings;
		OSSymbol *model = text(s[0]), *serial = text(s[1]), *maker = text(s[3]);
		setModel(model);
		setSerial(serial);
		setManufacturer(maker);
		set(kIOPMDeviceNameKey, model);
		OSSafeReleaseNULL(model);
		OSSafeReleaseNULL(serial);
		OSSafeReleaseNULL(maker);
	}

	// _BST: state (1 discharging, 2 charging, 4 critical), present rate, remaining capacity, present voltage
	UInt32 state = 0, rate = 0, remaining = 0, mv = 0;
	const AcpiObject *status = evaluate(battery, "_BST", kAcpiPackage, 4);
	if (status) {
		state = number(status[0]);
		rate = number(status[1]);
		remaining = number(status[2]);
		mv = number(status[3]);
	}
	if (!mv)
		mv = designMV;
	if (unit == 0) {
		// mWh and mW: macOS counts in mAh and mA. Capacities by the design voltage, so that the percentage
		// does not move with the present voltage.
		UInt32 by = designMV ? designMV : mv;
		if (by) {
			design = UInt64(design) * 1000 / by;
			full = UInt64(full) * 1000 / by;
			remaining = UInt64(remaining) * 1000 / by;
		}
		if (mv)
			rate = UInt64(rate) * 1000 / mv;
	}
	if (remaining > full)
		remaining = full;

	bool discharging = state & 1, charging = (state & 2) && !discharging;
	installed = installed && status && full;
	// without an adapter that answers: a machine that runs with no battery, or with one not discharging, is on mains
	o = evaluate(adapter, "_PSR", kAcpiInteger);
	bool external = o ? o->integer != 0 : !installed || !discharging;
	UInt32 percent = full ? remaining * 100 / full : 0;
	// minutes; -1 is "still working it out", which is also what an unknown rate amounts to
	int minutes = !rate ? -1 : discharging ? remaining * 60 / rate : charging ? (full - remaining) * 60 / rate : 0;
	bool charged = installed && external && !charging && !discharging;
	if (charged || !installed)
		minutes = 0;

	setBatteryInstalled(installed);
	setExternalConnected(external);
	setExternalChargeCapable(external);
	setIsCharging(charging);
	setAtCriticalLevel(state & 4);
	// as AppleSmartBattery since macOS 11: a percentage here, mAh in the AppleRaw keys
	setCurrentCapacity(percent);
	setMaxCapacity(installed ? 100 : 0);
	setVoltage(mv);
	setAmperage(discharging ? -int(rate) : int(rate));
	setTimeRemaining(minutes);
	setCycleCount(cycles);
	set("AppleRawCurrentCapacity", remaining);
	set("AppleRawMaxCapacity", full);
	set("NominalChargeCapacity", full);
	set(kIOPMPSDesignCapacityKey, design);
	set("AvgTimeToEmpty", discharging && minutes > 0 ? minutes : 0xffff);
	set("AvgTimeToFull", charging && minutes > 0 ? minutes : 0xffff);
	set(kIOPMFullyChargedKey, charged ? kOSBooleanTrue : kOSBooleanFalse);
	set("AppleRawExternalConnected", external ? kOSBooleanTrue : kOSBooleanFalse);
	updateStatus();

	AnathemaPower p = {installed,         external,   UInt16(percent), UInt16(remaining),
	                   UInt16(full),      UInt16(mv), UInt16(cycles),  SInt16(discharging ? -int(rate) : int(rate))};
	anathemaSMCSetPower(p);
	// one line per change of what a person would notice, not per poll
	if (!logged || p.installed != last.installed || p.external != last.external || p.percent != last.percent ||
	    (p.milliamps > 0) != (last.milliamps > 0)) {
		IOLog("AnathemaBattery: %s: installed %d, external power %d, %u%% (%u of %u mAh, design %u), %u mV, %d mA, "
		      "state %#x, %d min, unit %s, info %s, status %s\n",
		      getProvider()->getName(), installed, external, percent, remaining, full, design, mv, p.milliamps, state,
		      minutes, unit ? "mAh" : "mWh", !info ? "none" : strings == 16 ? "_BIX" : "_BIF", status ? "_BST" : "none");
	}
	last = p;
	logged = true;
}

void AnathemaBattery::timeout(OSObject *owner, IOTimerEventSource *timer)
{
	static_cast<AnathemaBattery *>(owner)->poll();
	timer->setTimeoutMS(kPollMS);
}

bool AnathemaBattery::start(IOService *provider)
{
	if (!IOPMPowerSource::start(provider))
		return false;
	battery = findDevice("PNP0C0A", provider->getName());
	adapter = findDevice("ACPI0003", nullptr);
	IOLog("AnathemaBattery: %s: battery %s, adapter %s\n", provider->getName(),
	      battery ? "found" : "not among the PNP0C0A devices ACPI lists (its _STA says absent)",
	      adapter ? "found" : "none, external power is taken from the battery state");
	if (!battery)
		return false;
	// the firmware's methods sleep (tens of ms on some laptops), so they get their own thread
	workLoop = IOWorkLoop::workLoop();
	timer = workLoop ? IOTimerEventSource::timerEventSource(this, timeout) : nullptr;
	if (!timer || workLoop->addEventSource(timer) != kIOReturnSuccess) {
		IOLog("AnathemaBattery: no work loop or timer\n");
		stop(provider);
		return false;
	}
	poll();
	timer->setTimeoutMS(kPollMS);
	// powerd finds power sources by a matching notification
	registerService();
	return true;
}

void AnathemaBattery::stop(IOService *provider)
{
	if (timer) {
		timer->cancelTimeout();
		workLoop->removeEventSource(timer);
	}
	OSSafeReleaseNULL(timer);
	OSSafeReleaseNULL(workLoop);
	IOPMPowerSource::stop(provider);
}
