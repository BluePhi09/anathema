# AnathemaBT: Bluetooth of the MediaTek MT7925

Experimental, USB 13d3:3608 and 0489:e111. Build: `M27_LAPTOP=1 M27_BT=1` with the firmware (`M27_MT7925_BT_FW=` or
`M27_ZENBOOK_FW=1`) in step 70. Boot-arg `anbt=2`; `anbt=1` only reads the chip.

1. `AnathemaBTPort` pulses the reset line that the laptop's ACPI tables name for the USB port (`_PRR`, `BTPR._RST`), if they do.
2. `AnathemaBT` loads the firmware over control transfers, as Linux's btmtk does, and lets go of the interface.
3. It shows the device to bluetoothd as a USB dongle it knows (name and ids in the registry only; `anbtid=0xVVVVPPPP` shows another
   id, `0` none). bluetoothd looks for one only if the NVRAM has `bluetoothInternalControllerInfo`; `AnathemaACPIPlatform` puts it
   there. macOS's own USB code drives the chip from there on.

The installed system keeps bluetoothd off and a stub answers in its place (`r273/btstub`). `boot/anathema-bluetooth on`, run as
root in macOS, switches Bluetooth on from the next start, `off` takes it back. It starts bluetoothd only once the firmware runs,
because bluetoothd chooses how it reaches its controller once, when it starts; without the chip the stub answers as before.

Limits, seen on a Lenovo 83JN (0489:e111, macOS 27.3 26C62):

- Bluetooth LE devices that know the data length extension (4.2 and later) connect but never become ready with Apple's bluetoothd
  as it is. For a dongle it lets only the first five LE events through (`LE Set Event Mask` 0x1f) and then waits for the sixth,
  "data length change". With the mask 0x085f in its place they pair and work. Bluetooth Classic is not affected.
- System Settings > Bluetooth needs a translation with #552: before it, the page crashed as soon as it listed a device.
- After macOS had used the chip, Linux on the same PC had to reset it and load its firmware again (seen once, ready after 14 s).
- Not tried: sound, sleep. 13d3:3608 has not run with this version.
