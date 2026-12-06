# AnathemaBacklight

Brightness keys and a brightness sysctl for the built-in panel of the Lenovo 83JN (Radeon 860M, `1002:1114`),
which macOS shows only through the firmware's framebuffer (`IONDRVFramebuffer`): no AMD display driver, so no
`AppleBacklightDisplay`.

## How the 83JN does it

- Keys: Fn+F5/F6 are embedded controller queries `_Q11`/`_Q12`, which end in
  `Notify(\_SB.PCI0.GPPA.VGA.LCD, 0x87)` (darker) and `0x86` (brighter). No PS/2 scancode. AppleACPIPlatform
  passes a notify to the node's clients as `kIOACPIMessageDeviceNotification` (`0xe0028010`, the value at the
  argument, 4 bytes). The queries only run with an EC driver: Apple's `com.apple.driver.AppleACPIEC` has to be
  in the collection.
- Panel: `LCD._BCM` only hands the level to the AMD driver (`AFN7`: ATIF request bit and `Notify(VGA)`), so it
  does nothing without one. The panel (`LEN160WQ+`, EDID minimum luminance 0.0005 cd/m²) is an OLED: no PWM,
  brightness in nits over the DisplayPort AUX channel.

## What the driver does

Matches the GPU's `IOPCIDevice` beside `IONDRVFramebuffer`, maps the 512 KiB register BAR and:

1. checks the DCN 3.5 register layout before writing anything: one display pipe's viewport
   (`HUBPn_DCSURF_PRI_VIEWPORT_DIMENSION`) must be the size of the boot framebuffer;
2. finds the AUX engine with an eDP sink (DPCD `0x700`), only among those the firmware left enabled;
3. picks the control amdgpu would: VESA luminance (`0x721`/`0x734`) when DPCD `0x703` bit 4 says so, else AMD's
   (`0x320` millinits, `0x32e` control) for OLED or AUX-capable panels; a PWM panel is left alone;
4. reads the level the firmware set (`0x734`, or `0x320` / `0x326`);
5. on `0x86`/`0x87` steps by a quarter, between 5 and 500 nits (500 is the panel's SDR maximum).

AUX transactions follow Linux's `dc/dce/dce_aux.c` register for register, with the hardware arbitration
(`AUX_ARB_CONTROL`), so a running DMCUB keeps the channel.

`machdep.anathema_backlight` reads the level in nits and, written by root, sets it (clamped to 5..500).
Kexts get no `hw` sysctl node, and `net.anathema` belongs to the Wi-Fi driver.

## Build and the collection

```sh
XNU=/path/to/xnu tools/kext/AnathemaBacklight/build.sh
```

Link it as described in `docs/kext-toolchain.md`: `--ext tools/kext/AnathemaBacklight/build` first, the root
`com.anathema.kext.backlight` last. For the keys add `com.apple.driver.AppleACPIEC` as a root as well; it is a plug-in
of `AppleACPIPlatform` in the 25G342 KDK (not in 26B131) and pulls in `com.apple.iokit.IOSMBusFamily`. Without it
the sysctl still works, the keys do nothing. `tools/kc-roots.txt` is unchanged; setup's default collection does not
include this kext or `AppleACPIEC`.

## Verified

Lenovo 83JN (Radeon 860M, OLED `LEN160WQ+`), bare metal from a USB stick, 2026-12-06, collection with this kext and
`AppleACPIEC` (plus the other local kexts of that boot):

- Fn+F5/F6 log `AnathemaBacklight: N nits` per press and the panel follows (75 down to 5, the minimum holds).
- `sysctl -w machdep.anathema_backlight=150` makes the panel visibly brighter.
- `AppleACPIEC` runs without hangs next to it.

The register segment base `0x34c0` (`DCN_BASE__INST0_SEG2`) is an assumption taken from Linux's Yellow Carp
offsets; for newer APUs Linux reads the base from the IP discovery table at run time, which this driver does not.
On the 83JN it is right (the viewport check passed, the AUX writes take effect). On other DCN 3.5 APUs the viewport
check should refuse a wrong base before anything is written, but that is untested.

Not tested: other laptops, PWM panels (left alone by design), the VESA luminance path (`0x721`/`0x734`; the 83JN
takes AMD's), `stop`/unload, suspend and resume.
