# Zenbook S16 (UM5606WA): Bluetooth, USB-C, sound, webcam

Status 2026-12-19. Everything below is host code and host tests. **Nothing has run on the laptop.** Each kext is off
unless its boot-arg is set. IDs come from the 26C62 native boot logs (`26C62-step40-evidence`) and the saved ACPI tables.

| Part | Identity (from the logs / ACPI) | State |
|---|---|---|
| Bluetooth | USB 13d3:3608 "Wireless_Device", root port 00100000, USB 2, enumerates and gets configuration 1 | `AnathemaBT`: firmware download and BT-on over USB control transfers. `anbt=1` reads ids only, `anbt=2` downloads and enables |
| USB-C | `\_SB.UBTC` (_HID USBC000, _CID PNP0CA0), connectors CR01 and CR02, UCSI mailbox 0x30 bytes, EC-backed _DSM | `AnathemaUCSI`: port status, PD contract, partner type, alt-mode flag. `anucsi=1`. Read-only, no role swaps |
| Speakers | four CS35L56 amps (ACPI CSC3556 under I2CB, addresses 0x30-0x33, reset GPIO 9, irq GPIO 11), subsystem 1043:1df3 | tuning parser + amp bring-up in `AnathemaI2CHID/cs35l56/`, wired into AnathemaI2CHID behind boot-arg `anamp` (never run on the amps) |
| Microphone | digital mics on the AMD ACP (1022:15e2, 196:0:5), ACPI `acp-audio-*` properties on ACP_/HDA0 | not started: needs an ACP PDM driver, a larger job than the rest |
| Webcam | USB 3277:0059 "ASUS FHD webcam" (Shinetech) at 81100000, plus ASUS IR camera, Camera HID and Camera DFU interfaces | nothing to build yet, see below |

## Bluetooth
- `AnathemaBT/btmtk_wmt.h`: the firmware container (header 32, descriptor 64, 64-byte section map entries), WMT frames over
  HCI opcode 0xfc6f, event states, the Linux btmtk call order (per-section header with up to 20 PROGRESS polls, 250-byte
  chunks flagged start/continue/end, 120 ms settle, reset option register 0x74011890, FUNC_CTRL on) and the USB request
  forms (class request 0x20/0 out, vendor 0xC0/1 value 0x30 in for the event, 0x63 register reads).
- Tests run the loader against a model of the chip and against the **real** `BT_RAM_CODE_MT7925_1_1_hdr.bin` from
  linux-firmware (sha256 0216cdfa...b6f9, 448559 bytes, 5 sections, 1793 data packets), byte for byte.
- Firmware is not committed. `fw_blob.py` refuses any file whose SHA-256 is not pinned. Build with
  `M27_MT7925_BT_FW=/path/to/BT_RAM_CODE_MT7925_1_1_hdr.bin ./build.sh`. Licence: linux-firmware (redistributable, check `THIRD_PARTY.md` before shipping).
- Open: Apple's own USB Bluetooth transport must take the interface afterwards. The chip's HCI endpoint layout is unverified,
  and the stick sets `bluetoothd` off today (`m27_apply.rs`), so a test needs that undone. On macOS 26+ third-party controllers may be refused by the system's Bluetooth stack no matter what this loader does.
- Do not use `anbt=2` while `anmtprobe=1` is on: both match 13d3:3608.

## USB-C
- `AnathemaUCSI/ucsi.h`: UCSI 1.x command loop over the ACPI mailbox (`_DSM` function 1 writes control and message-out,
  function 2 reads CCI and message-in), capability and connector parsing, PD contract (RDO position picked from the partner's PDO, volts and amps),
  `_CRS` parser for the mailbox address. Model test covers a 65 W charger on port 1 and a DP monitor on port 2, error and not-supported answers, busy and silent EC.
- The EC raises completion from a `_Qxx` method nothing runs yet, so the kext polls every 2 s. That also means no hotplug event
  is seen until the next poll.
- The ports' USB data side is the xHCI controllers already enumerating (1022:151e / 151f / 151a / 151b). USB4 routers (151c, 151d, class 0c0340) have no driver. DisplayPort over USB-C needs the GPU (880M) and is blocked on the GPU thread.

## Sound
- Linux treats UM5606 as ALC285 + four CS35L56 (quirk `ALC285_FIXUP_CS35L56_I2C_4`). Amps need tuning from
  `cirrus/cs35l56-b0-dsp1-misc-10431df3-amp{1..4}.bin` (no .wmfw; they tune the ROM firmware). Fetched and checked: each is 8.2 KB, 37 blocks, 24 algorithms, all consistent with the walker.
- `cs35l56_tuning.h` walks the "WMDR" file with every length checked, and plans the register writes; `cs35l56_amp.h` is the bring-up
  order (reset, id and revision B0 check, restricted-mode check, wait for boot, prevent hibernate, tuning, optional reinit, AUDIO_PLAY).
- **Wired (host code, compiled for macOS, never run on hardware):** AnathemaI2CHID, on the ACPI child `SPKR` (`_HID` CSC3556), takes every I2C address from its `_CRS` and
  runs the amp bring-up over the same DesignWare master. Boot-arg levels: `anamp=1` tuning only (a bare-ROM amp is only reported), `anamp=2` also loads the firmware patch, muted, `anamp=3` also sets up the ASP, sends AUDIO_PLAY and unmutes at -40 dB.
  Tuning files go in at build time: `M27_AMP_FW_DIR=<dir of the four cs35l56-b0-dsp1-misc-10431df3-ampN.bin>` (SHA-256 pinned in `amp_fw.py`); without it anamp does nothing.
- **Guards:** DEVID 0x35A56 and REVID B0 and not-restricted before any write; no reset when the chip answers; the tuning file must name UM5606 and the amp's role; the ROM
  algorithm list is read from the chip and a dry-run plan runs before the first write; absolute-register blocks and anything outside the DSP memory windows are refused; muted and -40 dB before loading;
  volume capped at -30 dB; protection status read after play, any trip pauses the amp.
- **First boot result (touch stick):** all four amps answered (dev 35a56, rev b0, fw 00030404, 37 ROM algorithms) but the tuning plan failed ("does not fit the chip"), so nothing was written. The 24 algorithms in the tuning file are not all in the ROM list; the plan was strict. It now skips blocks of unlisted algorithms (what Linux cs_dsp does), logs how many and which, and refuses only if nothing at all fits. The log also prints the ROM algorithm ids (amp1) and the plan result code.
- **Second boot result (all-in-one stick):** 28 tuning writes went in, then AUDIO_REINIT never completed (mailbox not cleared in 5 ms). PROTECTION_STATUS reads 00000001 = FIRMWARE_MISSING: the amps run the bare ROM, the BIOS did not patch them. Linux (cs35l56_hda_fw_load) then requires the generic patch `cirrus/cs35l56-b0-dsp1-misc-10431df3.wmfw` (-> cs35l56/CS35L56_Rev3.11.16.wmfw) plus the .bin, shuts the firmware down, loads both, system-resets, waits for boot, re-applies the cached writes, clears FIRMWARE_MISSING, then REINIT. The .bin's algorithms (9f22f, 1a00d6 ...) are not in the ROM list. So anamp now stops with "bare ROM firmware" and writes nothing. Real fix = wmfw patch loader (not written). Also fixed: ASP enable shifts were wrong (Linux: RX1 16, RX2 17, TX1 0).
- **Patch loader (host code, not run on the amps):** `anamp=2` follows Linux for a bare-ROM amp: mute at -40 dB, SHUTDOWN mailbox and wait for PM_CUR_STATE 1, write the
  `CS35L56_Rev3.11.16.wmfw` regions (27 DSP memory writes, 15.7 KB, SHA-256 pinned in `amp_fw.py`; needs the file in `M27_AMP_FW_DIR`), read the patched algorithm list, write the tuning, HALO_STATE=0 and SYSTEM_RESET, wait for HALO_STATE >= 2,
  PREVENT_HIBERNATE, mute and volume again, clear FIRMWARE_MISSING, AUDIO_REINIT. `anamp=3` then plays. Levels: 1 tuning only (bare ROM only reported), 2 patch + tuning muted, 3 play.
  If anything fails after the shutdown the amp is left shut down (silent) and is not reset into a half-written patch; the next boot then reports "firmware not booted" until the amp is reset.
  Linux 6.x detects the Cirrus amps by ACPI (CSC3556) whatever the codec; the quirk for 1043:1df3 is `ALC294_FIXUP_BASS_SPEAKER_15`, so the codec is an ALC294 family part (resolves the ALC285/ALC294 question) with the bass speaker pin 0x15 connected to DACs 0x02/0x03.
  The reset GPIO is not used: SYSTEM_RESET does the reset over the mailbox, and a chip that answers is never hard-reset.
- **Not done:** the reset GPIO (9) is not driven (a silent chip is reported, not reset), the ALC codec's I2S routing to the amps (so `anamp=2` may be silent), the ASP enable bit
  positions are from memory and unconfirmed, the ROM algorithm bases are tested only against made-up tables, and the AMD ACP microphone (1022:15e2) is not started.
  Remaining risk: nothing here has run on the amps and the tuning is Windows-derived; wrong tuning can damage speakers. Use `anamp=1` first and read the `AnathemaAmp:` log before `anamp=2`.
- Existing `AnathemaHDA` work (`agent/zenbook-hda-routing`) assumes an ALC294 codec. Linux's quirk for this subsystem id says ALC285. Neither is confirmed from this machine's logs: a codec dump (`AnathemaHDA:` log lines) settles it.

## Webcam
Boot logs show Apple's `AppleUSBHostCompositeDevice` selecting configuration 1 on the webcam, and the IR camera, HID and DFU nodes publishing. No UVC class driver lines appear in these logs,
so whether macOS's own camera stack binds is untested. Next step is a hardware look (`ioreg` for `AppleUSBVideoSupport`/UVC, then Photo Booth); no kext is needed unless that fails. Camera privacy shutter is an EC/HID matter, not covered.

## Tests
```
cd tools/m27/kext
g++ -std=gnu++17 -fsanitize=address,undefined AnathemaBT/test_btmtk.cpp -o /tmp/t1 && /tmp/t1
g++ -std=gnu++17 -fsanitize=address,undefined AnathemaBT/test_btmtk_usb.cpp -o /tmp/t2 && /tmp/t2 [BT_RAM_CODE_MT7925_1_1_hdr.bin]
g++ -std=gnu++17 -fsanitize=address,undefined AnathemaUCSI/test_ucsi.cpp -o /tmp/t3 && /tmp/t3
g++ -std=gnu++17 -fsanitize=address,undefined AnathemaI2CHID/cs35l56/test_cs35l56_tuning.cpp -o /tmp/t4 && /tmp/t4 [amp1.bin ...]
g++ -std=gnu++17 -fsanitize=address,undefined AnathemaI2CHID/cs35l56/test_cs35l56_amp.cpp -o /tmp/t5 && /tmp/t5 [amp1.bin]
```
The kext `.cpp` files (`AnathemaBT.cpp`, `AnathemaUCSI.cpp`) need the macOS SDK and were **not compiled** here (Linux container).

## What the all-drivers stick log shows (26C62, 8 cores, first boot, no BT/UCSI/HDA kexts in that stick)
- Bluetooth: USB 13d3:3608 enumerates at 22.38 s, USB 2, 480 Mbps, configuration 1 (Apple composite device). So the USB side of the MT7925 module is powered while the PCIe Wi-Fi function is not.
- Wi-Fi: the registry shows 14c3:7925, subsystem 1a3b:6370, class 0280. `AnathemaWiFi` then reports vendor ffff 240 ms later, which reads as the function dropping off the bus (D3 or link down), not a different card. Inference, not proven; the BT function is on a separate USB link and did enumerate, but both sit on one module, so a firmware power cut to the module (ACPI WLAN `_PS3`) would take BT with it. Test `anbt=1` on a boot where the Wi-Fi probe reads ffff.
- Webcam: ASUS FHD webcam (3277:0059), ASUS IR camera, Camera HID and Camera DFU all publish; the HID part binds `IOHIDEventDriver`. No UVC line either way, so the camera app test is still the check.
- Sound: three HDA-class functions on bus 196: 1002:1640 (HDMI audio, 196:0:1), 1022:15e3 (HD audio, 196:0:6) and 1022:15e2 (ACP, class 0480, 196:0:5), all with command register 0 (not enabled) and no driver bound. `AnathemaHDA` was not in that stick. `AnathemaI2CHID` found `SPKR` on I2CB at 0x30 and logged "no HID descriptor register": it reads only the first I2C address of the node, and the other three (0x31-0x33) plus 0x3A are not looked at. That confirms I2CB enumerates and its ACPI resources evaluate.
- Build: `AnathemaBT` and `AnathemaUCSI` build with `portable/build.sh` (clang 22, SDK 27.3 headers, `anathema-kextld`), 480600 and 35032 bytes. Both stay inert without `anbt=` / `anucsi=`. Stick recipe options for them live in the laptop stick recipe, which is not part of this change.

## Why Settings shows no Bluetooth device (checked in the 26C5056a KDK and image, 2026-12-19)
- The stick turns `com.apple.bluetoothd` off (m27_apply.rs, "no Bluetooth controller in QEMU"). With it off Settings can never list a controller, whatever AnathemaBT does. New opt-in: `M27_BLUETOOTHD=1` (or `m27-apply --bluetoothd`) keeps it loaded. Not compile-checked here (no crates offline); on a machine with no controller bluetoothd has hung the session, so only use it together with `M27_BT=1` and `anbt=2`.
- There is no USB HCI transport kext: IOBluetoothFamily has only IOBluetoothHCIController (matches IOResources) and HID. The image's Bluetooth dexts are AppleSunriseBluetooth (matches MediaTek PCIe 14c3:792a/792b/793b and needs AppleSunrise.kext) and the serial dext, neither fits USB 13d3:3608.
- bluetoothd itself has a user-space USB path ("bm3_usb": Found_USB_Dongle, FoundBluetoothInterfaces, "Third Party USB Bluetooth dongle failed initialization", "Not in supported list", it waits 15 s for a USB controller, and the USB device needs the com.apple.bluetooth.control entitlement, which bluetoothd has). It picks the transport in `FindTransportType` from the IORegistry `board-id` (USB / PCIe / UART; with no board-id it defaults to PCIe). Open: which board-ids select USB, whether 13d3:3608 is on its supported list, and whether the stick's board-id selects USB. Needs the board-id from a boot (ioreg) and a disassembly of bluetoothd.

## Speakers: what was added after the first amp boots (host code, builds, never run on the amps)
- `AnathemaHDA`: the built-in output is named "Speakers" (selector "internal speaker") when the codec's non-headphone outputs are the speaker pins. Pin 0x15 (bass speaker) takes only DACs 0x02/0x03 on 1043:1df3 (Linux alc294_fixup_bass_speaker_15), in `azalia_widget.c`.
- Mute follows the output: `AnathemaHDA` publishes `AnathemaSpeakerMute` on the resource service (headphones in, muted, or volume 0); with `anamp=3` the I2CHID instance that owns the amps stays loaded and mutes/unmutes them within 250 ms (log `AnathemaAmp: speakers muted/unmuted`). Amp volume itself stays at the -40 dB start value, capped at -30 dB; the DAC volume is the slider. After a system sleep the amps are not set up again.
