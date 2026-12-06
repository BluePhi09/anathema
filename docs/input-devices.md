# Built-in keyboard and touchpad (PS/2 and I2C-HID)

Laptops usually wire the keyboard to the embedded controller's PS/2 port and the touchpad to an I2C bus. macOS
has drivers for neither. The open-source kexts from the Hackintosh world cover both and are built with Apple's
toolchain, so `anathema-kc` links their release binaries as they are. No Lilu is needed.

| Kext (release) | License | Does |
|---|---|---|
| VoodooPS2Controller 2.3.7 (acidanthera) | APSL 2.0 | i8042 controller (`PNP0303`/`PNP030B`/`PNP0320`), PS/2 keyboard, mouse and PS/2 touchpads; carries VoodooInput 1.1.6 |
| VoodooI2C 2.9.1 | GPL-3.0 | DesignWare I2C controllers incl. AMD (`AMDI0010`), VoodooGPIO incl. AMD (`AMDI0030`), carries VoodooInput 1.1.6 |
| VoodooI2CHID (same zip) | GPL-3.0 | HID over I2C (`PNP0C50`): precision touchpads, touchscreens, sensor hubs |

The repo holds none of them. `tools/kext/thirdparty/fetch-input.sh OUT [RELEASE|DEBUG]` downloads the pinned
zips, checks their sha256, copies the three bundles to `OUT/ext-VARIANT` and writes the matching `anathema-kc`
arguments to `OUT/kc-args-VARIANT`. Both zips carry VoodooInput with the same bundle id and version; the linker
takes the first one it finds.

## Linking: `--patch-vtables`

The kexts are built against older IOHIDFamily headers. The slot counts still match (vtcheck: `IOHIDDevice` 328,
`IOHIDEventService` 320, `IOHIKeyboard` 296, `IOService` 266), but the newer family now uses slots that were
reserved pads in those headers and overrides methods the headers inherited from `IOService`. `vtcheck.py` shows it
for every `IOHIDDevice` subclass (VoodooI2CHIDDevice, VoodooInputSimulatorDevice/ActuatorDevice):

```
slot 128: MISMATCH inherits __ZN9IOService13willTerminateEPS_j, parent has __ZN11IOHIDDevice13willTerminateEP9IOServicej
slot 299: MISMATCH inherits __ZN11IOHIDDevice22_RESERVEDIOHIDDevice12Ev, parent has __ZN11IOHIDDevice15createInterfaceEj
slot 301: MISMATCH inherits __ZN11IOHIDDevice22_RESERVEDIOHIDDevice14Ev, parent has __ZN11IOHIDDevice10conformsToEjj
```

and for the `IOHIDEventService` subclasses (slots 302-316, `newUserClient` at 238). Linked by name, the 21 pads
end up unresolved on the loader's do-nothing stub and the other slots skip IOHIDFamily's override, so the
touchpad's `IOHIDDevice` would never create its `IOHIDInterface`.

macOS never sees this because kxld patches vtables when it links a kext: a slot relocated against a symbol the
kext does not define (an inherited method or a pad, not `__cxa_pure_virtual`) takes the parent class's final
entry, the parent being found through `<Class>::superClass`. `anathema-kc --patch-vtables BUNDLE_ID` does the same
for the listed kexts, parents first (parent kexts link first, and inside one kext a vtable waits for its parent).
Kexts not listed link exactly as before; the desktop collection is byte-identical with and without the change.
Link report with the flag:

```
vtable __ZTV18VoodooI2CHIDDevice in com.alexandred.VoodooI2CHID: 11 inherited slots now hold __ZTV11IOHIDDevice's entries
vtable __ZTV40VoodooI2CPrecisionTouchpadHIDEventDriver in com.alexandred.VoodooI2CHID: 17 inherited slots now hold __ZTV33VoodooI2CMultitouchHIDEventDriver's entries
vtable __ZTV16ApplePS2Keyboard in as.acidanthera.voodoo.driver.PS2Keyboard: 1 inherited slots now hold __ZTV12IOHIKeyboard's entries
UNRESOLVED symbols (1):
   __ZN24AppleMobileFileIntegrity22AMFIEntitlementGetBoolEP4procPKcPb ['com.apple.iokit.IOUSBHostFamily']
```

(14 vtables patched; the AMFI line is there without these kexts too.) Without the flag the report lists the 21
`_RESERVEDIOHIDDevice12..17` / `_RESERVEDIOHIDEventService14..28` symbols as unresolved.

## Building a collection with them

```sh
tools/kext/thirdparty/fetch-input.sh /tmp/input DEBUG     # DEBUG logs every step; RELEASE for daily use
anathema-kc --kernel .../26B131/System/Library/Kernels/kernel \
  --ext /tmp/input/ext-DEBUG --ext .../25G342/System/Library/Extensions --ext .../26B131/System/Library/Extensions \
  ...the usual options and roots... $(cat /tmp/input/kc-args-DEBUG)
```

The kext folder goes first (`--prefer-last` takes from the last `--ext`, which must stay the 27 KDK).

### The touchpad needs Apple's trackpad personality

VoodooInput publishes a simulated Magic Trackpad 2 (vendor 0x05ac, product 641). The class that drives it,
`AppleMultitouchTrackpadHIDEventDriver`, is in `AppleTopCaseHIDEventDriver` (a desktop root), but the personality
that binds it to product 641 (`Mac SPI MT - TopCase - 641`) sits in the codeless `AppleTopCaseDriverV2`, whose
Info.plist is 1.4 MB and does not fit a collection. Without it VoodooI2C reads the touchpad and the pointer does
not move. `tools/kext/thirdparty/mk-trackpad-personality.py KDK_EXTENSIONS OUT_EXT_DIR` writes a codeless kext
with only the two personalities for product 641, taken from the KDK at build time (nothing of it is in the repo).
Add it and Apple's multitouch driver as roots:

```sh
tools/kext/thirdparty/mk-trackpad-personality.py .../25G342/System/Library/Extensions /tmp/input/ext-RELEASE
anathema-kc ... com.anathema.kext.trackpad-personality com.apple.driver.AppleMultitouchDriver
```

With these and a virtual SMC the plist of the collection is about 720 KB, more than the 512 KiB reserve.

## Tested in QEMU

q35, EPYC-Rome, 4 vCPUs, the desktop image, `isa-applesmc`, no USB keyboard or mouse: only QEMU's i8042 with its
`PNP0303` keyboard and `PNP0F13` mouse. Collection = desktop collection without the DSMOS kext plus the kexts
above with `--patch-vtables` (plus `com.apple.Dont_Steal_Mac_OS_X` as a root, without which loginwindow waits
for DSMOS and no desktop comes up, independent of these kexts). RELEASE and DEBUG both booted to the desktop.

- ioreg: `ApplePS2Controller > ApplePS2KeyboardDevice > ApplePS2Keyboard > IOHIDKeyboardEventDevice >
  IOHIDInterface > IOHIDEventDriver > IOHIDEventServiceUserClient`, same for `ApplePS2Mouse`;
  `hidutil list` shows both with Transport `PS2`.
- QMP `send-key`: `HIDIdleTime` of `IOHIDSystem` went from 140 s to 1 s; `meta_l+spc` opened Spotlight and
  typed text appeared in its field. QMP `input-send-event` (relative) moved the pointer.
- VoodooI2CServices starts on IOResources; VoodooI2C, VoodooGPIO and VoodooI2CHID find no `AMDI0010`/`AMDI0030`/
  `PNP0C50` in QEMU and stay idle, no panic, no log noise.
- On first boot the Keyboard Setup Assistant opens (VoodooPS2 reports vendor 0x05ac, product 0xffff, unknown
  keyboard type); Quit closes it. Known VoodooPS2 behaviour.

The touchpad path cannot be tested in QEMU.

## Lenovo 83JN (AMD Krackan) specifics

From its DSDT and Linux on the same machine:

- Keyboard: `\_SB.PCI0.LPC0.EC0.KBC0`, `_HID` `IDEA0102`/`IDEA0103`, `_CID` `PNP0303`, ports 0x60/0x64, IRQ 1.
  No PS/2 mouse node. Linux: `AT Translated Set 2 keyboard` on `isa0060/serio0`. Its EC answers a controller
  command byte write with an ACK in front of the byte (seen in another OS's driver); VoodooPS2 DEBUG prints
  the command byte it read (`ApplePS2Controller: initial commandByte = ..`), 0xfa there means it read the ACK.
- Touchpad: `\_SB.I2CA.TPD0`, `_HID` `CIRQ1080` (Cirque, HID 0488:1054) chosen by `TPTY`, `_CID` `PNP0C50`,
  I2C address 0x2c at 400 kHz on `I2CA` (`AMDI0010`, MMIO 0xfedc2000), HID descriptor register 0x20 (`_DSM`),
  interrupt `GpioInt(Level, ActiveLow)` pin 8 on `\_SB.GPIO` (`AMDI0030`). `I2CA._STA` needs `TSOS >= 0x70`
  (`_OSI("Windows 2015")`); the last bare-metal boot's IOKit tree has the `I2CA`, `TPD0` and `GPIO` nubs.
- `I2CC.SHUB` (`ITE8350`, `PNP0C50`) is a sensor hub; VoodooI2CHID will attach to it too.

## Lenovo 83JN, bare metal

Collection: the desktop roots, the kexts above with `--patch-vtables`, a virtual SMC, linked with a 1 MiB plist
reserve.

- Keyboard: works. The Keyboard Setup Assistant ran once and stored the type (ISO).
- Touchpad, DEBUG kexts, without the trackpad personality: VoodooI2C logs `Sending report with touch active ..,
  finger count 1` for every touch, the pointer does not move.
- Touchpad, RELEASE kexts, with the trackpad personality and `AppleMultitouchDriver`: pointer and clicks worked
  in one boot. In the next boot the touchpad and the sensor hub both logged `Timeout waiting for device to
  complete host initiated reset` and no GPIO interrupt arrived. VoodooI2C's `-vi2c-force-polling` boot argument
  is the usual way around that; not tested here.
- The DEBUG kexts log every report and fill the kernel's log ring within seconds; use RELEASE outside of
  bring-up.

## Touchpad sometimes without VoodooInput: AnathemaVoodooInputKick

`VoodooI2CMultitouchEngine::start()` calls `registerService()` before `VoodooI2CNativeEngine::start()` sets
`VoodooInputSupported`. The matching pass runs asynchronously; when it looks at the engine first, VoodooInput's
`IOPropertyMatch` personality does not match and nothing matches the engine again, so there is no
`AppleMultitouchDevice` and the touchpad stays dead (seen on the Lenovo 83JN on 06.12.2026, other boots fine).
`kmutil load` does not help: the personality is already in the catalogue.

`tools/kext/AnathemaVoodooInputKick` (bundle `com.anathema.kext.voodooinput-kick`) class-matches
`VoodooI2CNativeEngine` in its own match category, waits up to 2 s for `VoodooInputSupported` and calls
`registerService()` on it once more. If VoodooInput already attached, the second pass changes nothing. Link it with
`--ext tools/kext/AnathemaVoodooInputKick/build com.anathema.kext.voodooinput-kick`. A one-line fix in VoodooI2C
(`registerService()` at the end of `VoodooI2CNativeEngine::start`) would make it unnecessary.

With it linked in, the touchpad worked in the next boot (06.12.2026); whether that boot needed the second pass is
not known, its `rematch ... after N ms` line had left the kernel's log ring before it was read.
