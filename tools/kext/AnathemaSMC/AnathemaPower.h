// What AnathemaBattery reads from ACPI and AnathemaSMC answers the power keys from.
#pragma once
#include <libkern/OSTypes.h>

struct AnathemaPower {
	bool installed, external;
	UInt16 percent, remaining, fullCapacity, millivolts, cycles; // capacities in mAh
	SInt16 milliamps;                                           // negative while discharging
};

void anathemaSMCSetPower(const AnathemaPower &power);
