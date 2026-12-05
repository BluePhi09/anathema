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
| `#KEY` | `ui32` | 4 | 6 (big-endian) |
| `$Num` | `ui8 ` | 1 | 1 |
| `AC-N` | `ui8 ` | 1 | 0: no USB-C power ports, `AppleUSBHostResourcesTypeC::probe` steps aside |
| `MSLD` | `ui8 ` | 1 | 0: lid open |
| `REV ` | `rev ` | 6 | 2.0f1 |
| `RGEN` | `ui8 ` | 1 | 2 |

All read-only. Any other key is `kSMCKeyNotFound` (0x84), a read with the wrong size `kSMCKeySizeMismatch` (0x87),
a write to a listed key `kSMCKeyNotWritable` (0x86). Nothing loaded alongside it writes keys (the writers are
`AppleSMC::start`, `AppleSMCLMU`, `AppleSmartBatteryManager` and the platform plugins).

## Not covered

- **`OSK0`/`OSK1` and `Dont Steal Mac OS X.kext`.** Those keys are deliberately not served and no key material is
  in this repo. `Dont Steal Mac OS X.kext` panics when either read fails, so a collection with `AnathemaSMC`
  must leave `com.apple.Dont_Steal_Mac_OS_X` out. Binaries that need it then do not run.
- Battery, thermal, fan and sensor keys (`AppleSmartBatteryManager`, `X86PlatformPlugin`, `AppleSMCLMU`,
  `AppleSMCRTC`): none of those kexts are roots, so they are not linked or matched.
- `AppleUSBHostResourcesTypeCBPC` and `AppleBusPowerController` wait for an ACPI device named `EC`, not for the
  SMC; on machines whose embedded controller is `EC0` they still hang, so their personalities stay dropped.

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

Not tested: `stop`/unload, user-client commands 11/14-16, notification registration.
