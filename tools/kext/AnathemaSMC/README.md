# AnathemaSMC

A virtual SMC for PCs without Apple's System Management Controller. It registers a service of class `AppleSMC`
and answers a handful of status keys from a fixed table, so the kexts and daemons that wait for an SMC find one.

## What it is

`AnathemaSMC` subclasses `AppleSMC` (from `com.apple.driver.AppleSMC`, which stays in the collection) only as far
as the metaclass chain goes, because every client looks the SMC up with `serviceMatching("AppleSMC")`. The
stand-in in `tools/kext/include/AppleSMCFamily.h` declares `AppleSMC` without its overrides, so the vtable holds
`AppleSMCFamily`'s methods and never reaches `AppleSMC`'s hardware code (`tools/kext/vtcheck.py` against
`__ZTV14AppleSMCFamily` shows only the slots listed below as changed). With `-fapple-kext` a qualified call
`Base::method()` goes through `Base`'s vtable, so the code calls `AppleSMCFamily::start` and never `AppleSMC::start`.

It implements the seven slots `AppleSMCFamily` leaves pure (read, write, key by index, key info, notification
register/unregister, the user-client command action) plus `probe`, `start` and `stop`. `start` gives the family
its work loop and command gate (`AppleSMCFamily::smcHandleYPCEvent` uses the gate without a null check) and
publishes `smc-version`, `smc-count` and `Generation` through Apple's own functions. `AppleSMCFamily::stop`
already releases the gate; our `stop` releases only the work loop.

User space reaches it through Apple's `AppleSMCClient` (`IOUserClientClass`), with Apple's entitlement checks.

## Keys

| Key | Type | Size | Value |
| --- | --- | ---: | --- |
| `#KEY` | `ui32` | 4 | 17 (big-endian) |
| `$Num` | `ui8 ` | 1 | 1 |
| `AC-N` | `ui8 ` | 1 | 0, always: no USB-C power ports, `AppleUSBHostResourcesTypeC::probe` steps aside |
| `AC-W`, `ACIN` | `si8 `, `flag` | 1 | 1 on external power (the default without a battery) |
| `B0AC` | `si16` | 2 | battery current in mA, negative while discharging |
| `B0AV` | `ui16` | 2 | battery voltage in mV |
| `B0CT` | `ui16` | 2 | cycle count |
| `B0FC`, `B0RM` | `ui16` | 2 | full and remaining capacity in mAh |
| `BATP` | `flag` | 1 | 1 while running from the battery |
| `BBIN`, `BNum` | `flag`, `ui8 ` | 1 | 1 with a battery installed |
| `BRSC` | `ui16` | 2 | charge in percent |
| `MSLD` | `ui8 ` | 1 | 0: lid open |
| `REV ` | `rev ` | 6 | 2.0f1 |
| `RGEN` | `ui8 ` | 1 | 2 |

All read-only. Any other key is `kSMCKeyNotFound` (0x84), a read with the wrong size `kSMCKeySizeMismatch` (0x87),
a write to a listed key `kSMCKeyNotWritable` (0x86). Nothing loaded alongside it writes keys (the writers are
`AppleSMC::start`, `AppleSMCLMU`, `AppleSmartBatteryManager` and the platform plugins).

The power keys (`AC-W` to `BRSC` without `AC-N`) are written by `AnathemaBattery` at each poll. Their names,
types and units follow what hackintosh SMC emulators publish, from memory; they were not compared with a Mac,
and nothing in our collection reads them. They are not what makes macOS show the battery (see below).

## Battery

`AnathemaBattery` (same kext, personality on `PNP0C0A`) is an `IOPMPowerSource`, the kernel class powerd takes
batteries from. Every 30 s it evaluates the ACPI battery's `_STA`, `_BIX` (or `_BIF`) and `_BST` and the first
`ACPI0003` adapter's `_PSR` through ACPICA, converts mWh to mAh, and publishes charge, state, voltage, current,
cycle count, time and the battery's strings. Design, sources and limits: `docs/smc-battery.md`.

## Not covered

- **`OSK0`/`OSK1` and `Dont Steal Mac OS X.kext`.** Those keys are deliberately not served and no key material is
  in this repo. `Dont Steal Mac OS X.kext` panics when either read fails, so a collection with `AnathemaSMC`
  must leave `com.apple.Dont_Steal_Mac_OS_X` out. Binaries that need it then do not run.
- Thermal, fan and sensor keys (`X86PlatformPlugin`, `AppleSMCLMU`, `AppleSMCRTC`) and Apple's own
  `AppleSmartBatteryManager`: none of those kexts are roots, so they are not linked or matched.
- `AppleUSBHostResourcesTypeCBPC` and `AppleBusPowerController` wait for an ACPI device named `EC`, not for the
  SMC. On machines whose embedded controller is `EC0` they hang unless the boot volume has
  `tools/acpi/SSDT-EC.aml`; with it, and this SMC, their personalities need not be dropped.

## Guard against a real SMC

The personality matches `IOResources` once AppleACPIPlatform publishes the `ACPI` resource. At that point the ACPI
namespace is loaded but the device nubs do not exist yet (in QEMU the `SMC` nub's registry id is higher than
ours), so `probe` asks ACPICA directly: `AcpiGetDevices("APP0001")`, exported by AppleACPIPlatform, matches `_HID`
and `_CID` and skips devices whose `_STA` says absent. `APP0001` is what Apple's `AppleSMC` personality matches;
if such a device exists, `AnathemaSMC` declines and Apple's driver runs. An earlier version searched the
registry for the nub and lost that race: both drivers started.

## Building and the collection

```sh
XNU=/path/to/xnu tools/kext/AnathemaSMC/build.sh
```

Link it as described in `docs/kext-toolchain.md`: `--ext tools/kext/AnathemaSMC/build` first, the root
`com.anathema.kext.smc` last, and the roots from `tools/kc-roots.txt` without `com.apple.Dont_Steal_Mac_OS_X`
(`tools/kc-roots.txt` itself is unchanged; setup's default collection does not include our kexts).
`com.apple.driver.AppleSMC` must stay a root.

## Verified

QEMU (q35, EPYC-Rome, 4 vCPUs), the QEMU desktop's collection without `com.apple.Dont_Steal_Mac_OS_X` plus this
kext, `serial=3`:

- without `-device isa-applesmc`: `AnathemaSMC: started, 6 keys, OSK0/OSK1 not served`; `ioreg -rc AppleSMC`
  shows `AppleSMC <class AnathemaSMC>` with `smc-version = "2.0f1"`, `smc-count = 1`, `Generation = 2`;
  PerfPowerServices and systemstats each open an `AppleSMCClient`, libSMC's read of `RPlt` gets "not found"
  (with Apple's collection alone: "Connection to AppleSMC failed"), and `powermetrics` prints `SMC version: 2.0f1`.
- with `-device isa-applesmc`: `AnathemaSMC: an APP0001 device is present, leaving it to AppleSMC`; the only
  `AppleSMC` is Apple's (`IOMode = PMIO`), no panic.

Lenovo 83JN (AMD Krackan, no Apple SMC), bare metal, same kind of collection: the kernel log has
`AnathemaSMC: started, 6 keys, OSK0/OSK1 not served`, AppleACPIPlatform's `Matched against SMC (started)` and the
registry `AppleSMC <class AnathemaSMC>`; the desktop came up. The root volume's three binaries that need
`Dont Steal Mac OS X.kext` had been prepared for a boot without it beforehand.

The same collection with the three USB-C and bus power personalities kept, `SSDT-EC.aml` and
`lenovo-83jn/SSDT-ECAV.aml` from the boot volume and QEMU's `-acpitable file=SSDT-FAKEBAT.aml` (see `tools/acpi`):

- `AnathemaSMC: started, 17 keys`, then `AnathemaBattery: BAT0: installed 1, external power 0, 66% (2805 of
  4220 mAh, design 4545), 15800 mV, -800 mA, state 0x1, 210 min, unit mWh, info _BIX, status _BST`, which is the
  table's 43210 of 65000 mWh at 15.4 V design voltage.
- powerd logs `Battery capacity change posted. Capacity:66 Source:Batt`; `IOPSCopyPowerSourcesInfo` gives one
  source `InternalBattery-0`, `Current Capacity 66`, `Power Source State "Battery Power"`. With the table's
  variant on external power: `AC Power`, `Is Charging 1`.
- without `SSDT-ECAV.aml` the same battery reads `installed 0`: the methods return the firmware's placeholders.

Lenovo 83JN with both tables on the boot volume and the three personalities left out: the menu bar showed the
battery. The kernel log of that run does not hold the `AnathemaBattery:` lines (the log ring had wrapped), and it
repeats `ACPI Error: Method parse/execution failed [\_SB.ALIB]` and `[\_SB.ADP0._PSR]`, `AE_AML_NO_RETURN_VALUE`,
on each poll: the firmware's `_PSR` calls `ALIB`, which returns nothing under this kernel's ACPICA. Not looked
into further.

Not tested: `stop`/unload, user-client commands 11/14-16, notification registration, reading the power keys back
through a user client, `pmset` itself (our root volumes replace it with a stub), the three personalities kept on
real hardware.
