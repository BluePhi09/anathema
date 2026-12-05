# Battery and AC adapter on a PC laptop

How macOS gets to show a PC laptop's battery, what `tools/kext/AnathemaSMC` does for it, and what is left.
Statements marked *(from memory)* were not checked against a source in this work.

## Who shows the battery

- **powerd** owns the answer. `pmset -g batt`, the menu bar and System Settings ask it
  (`IOPSCopyPowerSourcesInfo`). It takes batteries from kernel services of class `IOPMPowerSource` and reads
  their properties (`CurrentCapacity`, `MaxCapacity`, `IsCharging`, `ExternalConnected`, `BatteryInstalled`,
  `TimeRemaining`, `Amperage`, `Voltage` ...). Its binary also names `AppleSmartBattery`,
  `AppleSmartBatteryManager`, `AppleRawCurrentCapacity`, `AppleRawMaxCapacity`, `AppleRawExternalConnected`,
  `NominalChargeCapacity` and `AdapterDetails`.
- On a Mac the `IOPMPowerSource` is `AppleSmartBattery`, made by `AppleSmartBatteryManager.kext`. In the macOS 27
  KDK that kext (161.0.0) has a single x86_64 personality, on provider `AppleSMC`: it reads the battery through
  some fifty SMC keys (`B0AV`, `B0RM`, `BNCB`, `BDBI`, `CHII`, `zSPp` ...), writes some, registers for
  `power-state-notify` and links `AppleAuthCP`. Older releases reached the battery over SMBus instead
  *(from memory)*.
- `IOPMPowerSource` itself is in the kernel (`com.apple.kpi.iokit`), with setters for the common properties and
  `updateStatus()`, which tells clients.

## What hackintosh drivers do *(from memory)*

- ACPIBatteryManager: its own `IOPMPowerSource` subclass fed from `_BIF`/`_BIX`/`_BST`/`_PSR`, polled and on
  ACPI notifications. No SMC involved.
- VirtualSMC's SMCBatteryManager: reads the same ACPI methods, publishes SMC keys (`B0AC`, `B0AV`, `BNum`,
  `BATP`, `AC-W`, `ACIN` ...) and stands in for the smart battery so that Apple's `AppleSmartBatteryManager`
  builds the `IOPMPowerSource`. It needs Lilu and follows Apple's kext release by release.

## What AnathemaSMC does

The first way, inside the SMC kext, because Apple's manager would need its fifty keys answered believably
and none of that is needed for powerd.

- `AnathemaBattery : IOPMPowerSource`, personality on `IOACPIPlatformDevice` with `IONameMatch PNP0C0A`. IOKit
  makes matched drivers with `init(OSDictionary *)`, which bypasses `IOPMPowerSource::init()`; the class
  overrides it to call both.
- ACPI through ACPICA's C functions that AppleACPIPlatform exports (`AcpiGetDevices`, `AcpiGetName`,
  `AcpiEvaluateObject`), with our own declaration of `ACPI_OBJECT` (`acpica.h`), not through
  `IOACPIPlatformDevice::evaluateObject`: IOACPIFamily's headers are not in xnu, and the SMC half of the kext
  already uses ACPICA this way. The battery handle is the `PNP0C0A` device with the provider's name, the
  adapter the first `ACPI0003` device.
- Every 30 s on its own work loop (firmware methods sleep): `_STA` bit 4, `_BIX` or else `_BIF`, `_BST`,
  `_PSR`. mWh and mW become mAh and mA (capacities by the design voltage, the rate by the present voltage).
  Without an adapter that answers, external power is "no battery, or battery not discharging".
- Published as macOS 11 and later do: `CurrentCapacity` in percent with `MaxCapacity` 100, mAh in
  `AppleRawCurrentCapacity`/`AppleRawMaxCapacity`, plus `DesignCapacity`, `NominalChargeCapacity`, `Voltage`,
  `Amperage`, `CycleCount`, `TimeRemaining`, `AvgTimeToEmpty`/`AvgTimeToFull`, `FullyCharged`, `IsCharging`,
  `ExternalConnected`, `ExternalChargeCapable`, `BatteryInstalled`, `AtCriticalLevel`, model, serial and maker.
- The same numbers go to the SMC's power keys (`AnathemaSMC`'s README lists them).
- One kernel log line when installed, external power, percent or the direction of the current changes:
  `AnathemaBattery: BAT0: installed 1, external power 0, 66% (2805 of 4220 mAh, design 4545), ...`.

## The embedded controller

Battery methods read the embedded controller. Where the fields are in an `EmbeddedControl` operation region,
they need an EC driver (`AppleACPIEC`, a plug-in of AppleACPIPlatform that is not in our collection) and this
kext shows nothing useful. On the Lenovo 83JN they are in a `SystemMemory` region, which ACPICA reads by
itself; only the firmware's "EC is ready" flag is missing, and `tools/acpi/lenovo-83jn/SSDT-ECAV` sets it.
Adding `AppleACPIEC` would be the general answer and would also deliver the controller's events (battery and
adapter changes, lid, hot keys). It cannot be tried in QEMU, which has no ACPI embedded controller.

## Limits

- Polling only: a change shows up to 30 s late. No ACPI notify handler.
- powerd's own remaining-time estimate stayed "calculating" (`Time to Empty -1`) over two minutes on battery
  in QEMU, with `TimeRemaining` and `AvgTimeToEmpty` published. Not looked into further.
- One battery. A second `PNP0C0A` device gets its own driver instance, but both write the same SMC keys.
- No battery health, temperature, adapter wattage, charge limit, low-battery handling beyond `AtCriticalLevel`.
- The power keys follow hackintosh convention from memory and were not read back.
- Our root volumes replace `/usr/bin/pmset` with a stub (`tools/patchroot2.sh`), so `pmset -g batt` prints
  nothing there whatever the kernel does. The check used a small program that makes the same `IOPS*` calls.

## Verified

QEMU only, with `tools/acpi/qemu/SSDT-FAKEBAT` (the 83JN's paths, units and `ECAV` dependence, fixed values):
discharging and charging variants, with and without `SSDT-ECAV`. Output in `tools/kext/AnathemaSMC/README.md`.
`tools/kext/vtcheck.py` reports the class's vtable matching `__ZTV15IOPMPowerSource` in the 26B131 kernel
(267 slots).

## To check on real hardware

- The boot log's `acpi:` lines name both tables; the kernel log lists `ACPI: SSDT ... ANTHMA EC` and `ECAV`.
- `AnathemaBattery: BAT0: battery found, adapter found`, then a line with plausible numbers. `0 of 0 mAh` with
  `10800 mV` and `state 0x1` are the firmware's placeholders: `ECAV` did not take.
- ACPI errors naming `BAT0`, `ADP0`, `EC0` or `ALIB` after that line (the 83JN's `_PSR` calls `ALIB` when the
  adapter state changes; its `_BST` takes about 70 ms).
- Unplugging and plugging the adapter: a new line within 30 s.
- USB with the three personalities kept: keyboard, the stick, no `Still waiting for root device`.
