# ACPI tables for the boot volume

`anathema-xboot` adds every `\anathema\acpi\*.aml` on the boot volume to the firmware's ACPI tables before the
kernel starts (name order, at most 16, each at most 64 KiB, checked for length, signature and checksum; the
boot log says which it took and which it left out and why). The firmware's own tables are not changed.

| Table | For | What it does |
| --- | --- | --- |
| `SSDT-EC` | every machine with an embedded controller not named `EC` (laptops: `EC0`, `H_EC`, `ECDV` ...) | A device `\_SB.EC`, present only for Darwin, with no resources. `AppleUSBHostResourcesTypeCBPC` and `AppleBusPowerController` wait for a device of that name without a timeout once any `PNP0C09` device exists; with it they find it, miss the methods they want on it and step aside. |
| `lenovo-83jn/SSDT-ECAV` | Lenovo 83JN only | Sets the firmware's `EC0.ECAV` under Darwin, so its battery and adapter methods return live values instead of placeholders. See the comment in the source. |
| `qemu/SSDT-FAKEEC0`, `qemu/SSDT-FAKEBAT` | QEMU's `-acpitable`, tests only | An embedded controller named `EC0`; a battery and adapter laid out like the 83JN's, with fixed values. Not for a boot volume. |

Build with ACPICA's compiler: `iasl -p SSDT-EC SSDT-EC.dsl`. The `.aml` next to a source is that source
compiled with iasl 20251212; `qemu/` has sources only (`iasl -D AC -p SSDT-FAKEBAT-AC SSDT-FAKEBAT.dsl` builds
the variant on external power).

Three personalities wait for an Apple SMC once ACPI has an embedded controller (`AppleUSBHostResourcesTypeC`,
`AppleUSBHostResourcesTypeCBPC`, `AppleBusPowerController`). A collection can keep them only when the boot
volume has `SSDT-EC.aml` **and** the collection has an SMC service: the first of the three waits for an
`AppleSMC` service instead. Without both, USB never starts and the root device wait times out.

## Verified

QEMU q35 with `-acpitable file=SSDT-FAKEEC0.aml`, a collection with the three personalities and `AnathemaSMC`,
no `isa-applesmc`:

- without `SSDT-EC.aml`: `Still waiting for root device`; the registry shows the xHCI's PCI device and
  `IOResources` busy and `AppleUSBHostResourcesTypeCBPC` attached to `IOResources`.
- with it: `acpi: table SSDT from \anathema\acpi\SSDT-EC.aml, 91 bytes, oem ANTHMA EC`, the kernel lists
  `ACPI: SSDT ... ANTHMA EC`, the registry has `EC0` and `EC`, `AppleUSBHostResources` starts, keyboard and
  mouse enumerate, `AppleBusPowerController` is loaded and has no instance.

Lenovo 83JN (AMD Krackan), both tables on the boot volume: the boot log lists
`acpi: table SSDT from \anathema\acpi\SSDT-EC.aml, 91 bytes, oem ANTHMA EC` and
`... SSDT-ECAV.aml, 154 bytes, oem ANTHMA ECAV`, and the machine reached the desktop. That collection left the
three personalities out, so the hardware run shows that the tables load and do no harm, not that `SSDT-EC`
frees the three personalities there.
