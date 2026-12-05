# USB Networking under Anathema

USB Ethernet adapters, iPhone USB tethering, and CDC-NCM Android tethering on
Apple's x86_64 macOS 27 kernel (`26B131`) with macOS 26.7.3 (`25G342`) userspace.

## 1. Apple x86_64 drivers in macOS 26/27

All built-in USB Ethernet support on x86_64 uses classic kernel extensions
(present with `x86_64` slices in both KDKs `25G342` and `26B131`):

| Bundle ID | Kext | Role | Personalities |
| --- | --- | --- | --- |
| `com.apple.driver.usb.cdc` | `AppleUSBCDC.kext` | `AppleUSBCDCCompositeDevice`: scans multi-config USB devices, skips RNDIS (`bInterfaceClass=2, bInterfaceProtocol=0xff`), selects CDC-ECM/NCM config | 4 |
| `com.apple.driver.usb.cdc.ecm` | `AppleUSBECM.kext` | Standard USB CDC-ECM (`02/06/*` + `0a/00`) | 3 |
| `com.apple.driver.usb.cdc.ncm` | `AppleUSBNCM.kext` | Standard USB CDC-NCM (`02/0d/*`) | 3 (`25G342`) / 5 (`26B131`) |
| `com.apple.driver.usb.cdc.eem` | `AppleUSBEEM.kext` | Standard USB CDC-EEM (`02/0c/07`) | 1 |
| `com.apple.driver.usb.networking` | `AppleUSBNetworking.kext` | Shared base class (pulled in as dependency) | 0 |
| `com.apple.driver.usb.ethernet.asix` | `AppleUSBEthernet.kext` | Apple USB Ethernet (`05ac:1402`) and ASIX AX88772, AX88772A, AX88178 (`0b95:7720/772a/1780` + OEMs) | 18 |
| `com.apple.driver.usb.realtek8153patcher` | `AppleUSBRealtek8153Patcher.kext` | Uploads firmware patch during `probe()` for Realtek RTL8152/8153/8155/8156 (`0bda:8050/8053/8056/8152/8153/8155/8156` + 25 OEM VIDs), then returns `NULL` so CDC-ECM/NCM binds | 26 |
| `com.apple.macos.driver.AppleUSBEthernetHost` | `AppleUSBEthernetHost.kext` | iPhone/iPad USB tethering (`05ac:1290..12af`, interface `ff/fd/01`) | 2 |
| `com.apple.driver.usb.AppleUSBHostiOSDevice` | `IOUSBHostFamily/.../AppleUSBHostiOSDevice.kext` | Negotiates iOS preferred USB configuration (`kAppleUSBVendorRequestPreferredConfig`) | 2 |

Not usable on x86_64 host:
- `AppleUSBDeviceNCM.kext` and `AppleUSBDeviceMux.kext` are `arm64`-only (USB gadget/device mode on Apple Silicon).
- There are no Apple KEXTs or DriverKit `.dext` bundles for ASIX AX88179 (non-A), Realtek proprietary mode, or Microsoft RNDIS.

## 2. DriverKit (`.dext`) status under Anathema

**DriverKit does not currently work under Anathema.** All 22 platform `.dext`
bundles exist in `/System/Library/DriverExtensions/` (universal `x86_64` +
`arm64e`, including `com.apple.DriverKit.AppleUserECM.dext` and
`com.apple.DriverKit-AppleEthernetE1000.dext`), and both `kernelmanagerd` and
`sysextd` start and validate `.dext` signatures. However, two concrete kernel
checks block DriverKit end-to-end:

1. **`kernelmanagerd` activation fails with `-603947004` (`kOSKextReturnNotPrivileged`)**:
   - Observed in guest logs:
     ```
     kernelmanagerd: (kernel): Access Failure - client not entitled to manage non-primary KCs
     kernelmanagerd: daemon activation failed, collections are NOT loaded: Kernel request failed: (libkern/kext) not privileged (-603947004)
     ```
   - Root cause in XNU `26B131` (`OSKext::handleRequest`, `0xffffff8000986e19`–`0xffffff8000986e8e`):
     XNU queries `amfi->0x1c8(proc, "com.apple.private.security.only-bootkc-management")` — a
     *restrictive* entitlement. Because `anathema-xboot`'s AMFI stand-in leaves slot
     `0x1c8` as `xor eax, eax; ret` (returning `0` = entitlement present), XNU treats
     `kernelmanagerd` as restricted to primary BootKC only and rejects `LoadCodelessKext`,
     `loadfilesetkc`, `Get Kernel Requests`, and `DaemonReady`. No `.dext` personalities
     are ever registered in `IOCatalogue` and `IOUserServer` never launches a dext.
2. **`IOUserServer::checkEntitlements` fails with AMFI stand-in**:
   - `IOUserServer` fetches dext entitlements via `IOUserClient::copyClientEntitlements()`
     -> `_cs_entitlements_dictionary_copy()` (`0xffffff80007b9180`), which checks
     `CS_SIGNED` (`0x20000000`) and calls `amfi->0x08(cs_blob->0xd0)`. Neither is
     populated/implemented by the stand-in, so `IOUserServer` sees `NULL` entitlements
     and rejects dexts matching devices with `IOServiceDEXTEntitlements` (such as
     `com.apple.developer.driverkit.transport.usb`).
3. **Kernel family dependency**:
   - Networking `.dext`s (`AppleUserECM.dext`, `AppleEthernetE1000.dext`, etc.)
     require `com.apple.iokit.IOSkywalkFamily` (`IOUserNetworkEthernet`), which is not
     in the default `xkc.bin` (tested: links cleanly with 0 new unresolved symbols when
     added, growing the collection by ~320 KiB).

Because all built-in USB Ethernet drivers are classic KEXTs (`AppleUSBECM`,
`AppleUSBNCM`, `AppleUSBEthernet`, `AppleUSBRealtek8153Patcher`,
`AppleUSBEthernetHost`), USB networking works without DriverKit. Only third-party
DriverKit drivers (e.g. ASIX's AX88179 `.dext`) or Apple's PCIe/Wi-Fi `.dext`s
remain blocked until AMFI slots `0x1c8` and `0x08` are implemented in `anathema-xboot`.

## 3. Kernel collection build

The missing roots are listed in [tools/kc-roots-net.txt](../tools/kc-roots-net.txt)
and linked by [tools/mkkc-net.sh](../tools/mkkc-net.sh):

```bash
KC=/path/to/anathema-kc \
KDK25=/path/to/25G342 \
KDK26=/path/to/26B131 \
DROP_NVME=1 \
tools/mkkc-net.sh xkc-net.bin \
  --ext /path/to/AnathemaSMC/build com.anathema.kext.smc
```

Linker report (base desktop roots without `Dont_Steal_Mac_OS_X` and `IONVMeFamily` +
8 USB network roots + `AnathemaSMC`):

```text
kexts selected: 89 (with code: 70)
block 0x9f8000 bytes, plist 450148 bytes, relocs: {'ext64': 111861, 'branch': 62291, 'rebase': 30679}
corecrypto start 0xffffff8002182a0b kmod 0xffffff80021b8070
UNRESOLVED symbols (1):
   __ZN24AppleMobileFileIntegrity22AMFIEntitlementGetBoolEP4procPKcPb ['com.apple.iokit.IOUSBHostFamily']
```

Without `AnathemaSMC` (88 kexts, 69 with code, `0x9f4000` bytes), zero additional
unresolved symbols appear beyond the existing codeless-AMFI `IOUSBHostFamily` symbol.

Note: `AppleUSBCDCCompositeDevice` and `AppleUSBECMControl` set `IOMatchDefer = true`.
Matching works in Anathema because `anathema-xboot` patches `IOService::initialize` to
keep `gIOServiceMatchDeferred` `NULL`.

## 4. QEMU verification (`usb-net` CDC-ECM)

Tested in QEMU 11.1.3 alongside `virtio-net-pci` (`en0`, `10.0.2.0/24`) using a
dedicated SLIRP subnet for `usb-net` on `xhci.0`:

```bash
-netdev user,id=un0,net=10.0.3.0/24,dhcpstart=10.0.3.15
-device usb-net,netdev=un0,bus=xhci.0
```

Observed results:
- **Serial log**:
  - `AppleUSB20XHCIPort@02700000: ... enumerated 0x0525/a4a2/0000 (RNDIS/QEMU USB Network Device / 1) at 12 Mbps`
  - `RNDIS/QEMU USB Network Device@02700000: IOUSBHostDevice::setConfigurationGated: AppleUSBCDCCompositeDevice selected configuration 1`
  - `AppleUSBECMControl::allocateResources: returning 1, INT EP 0x81`
  - `ifnet_attach: All kernel threads created for interface en1 have been scheduled at least once. Proceeding.`
- **`ioreg -r -n "RNDIS/QEMU USB Network Device"`**:
  `IOUSBHostDevice` -> `AppleUSBCDCCompositeDevice` -> `AppleUSBECMControl` (`@0`) + `AppleUSBECMData` (`@1`) -> `en1` (`IOEthernetInterface`).
- **`networksetup -listallhardwareports`**:
  lists `Hardware Port: RNDIS/QEMU USB Network Device`, `Device: en1`, `Ethernet Address: 52:54:00:12:34:57`.
- **Service creation & DHCP**:
  On first boot, `configd`/`InterfaceNamer` named `en1` and wrote `NetworkInterfaces.plist`,
  but `en1` stayed down until `networksetup -detectnewhardware` created the network service
  (in a full desktop session, System Settings -> Network does the same). Immediately after
  `-detectnewhardware`, `IPConfiguration` obtained DHCP lease `10.0.3.15/24`, router
  `10.0.3.2`, DNS `10.0.3.3` (`ipconfig getpacket en1` verified DHCP ACK).
- **Data path over `en1`**:
  - `ping -c 3 -b en1 10.0.3.2`: 3/3 received, 0.0% packet loss.
  - `ping -c 2 -b en1 10.0.3.3`: 2/2 received, 0.0% packet loss.
  - `dig @10.0.3.3 -b 10.0.3.15 captive.apple.com A +short`: resolved `17.253.254.9`.
  - `curl --interface en1 -H "Host: captive.apple.com" http://17.253.144.10/hotspot-detect.html`:
    returned `<HTML><HEAD><TITLE>Success</TITLE></HEAD><BODY>Success</BODY></HTML>`.

## 5. Expected USB Ethernet adapter compatibility

| Adapter / Chipset | Driver path in `xkc-net.bin` | Expected status |
| --- | --- | --- |
| Realtek RTL8152 / RTL8153 / RTL8155 / RTL8156 (+ Lenovo/Dell/Asus/Belkin/TP-Link/Satechi OEMs) | `AppleUSBRealtek8153Patcher` -> `AppleUSBCDC` (selects Config 2) -> `AppleUSBECM` / `AppleUSBNCM` | **Likely works** |
| ASIX AX88179**A** (newer dual-mode revision) | `AppleUSBCDC` (selects CDC-NCM/ECM config) -> `AppleUSBNCM` / `AppleUSBECM` | **Attaches on hardware** (section 9) |
| ASIX AX88772 / AX88772A / AX88178, Apple USB Ethernet (`05ac:1402`) | `AppleUSBEthernet` | **Likely works** |
| Generic USB-C/USB-A CDC-ECM, CDC-NCM, CDC-EEM adapters | `AppleUSBCDC` + `AppleUSBECM` / `AppleUSBNCM` / `AppleUSBEEM` | **Likely works** (ECM verified in QEMU) |
| ASIX AX88179 (older non-A revision, vendor-specific `0xff` only) | Needs 3rd-party ASIX DriverKit `.dext` | **Will NOT work** (DriverKit blocked) |
| Realtek RTL8156 variants without CDC-NCM/ECM config (rare) | Vendor-specific only | **Will NOT work** |

## 6. iPhone USB tethering

Not testable in QEMU (no emulated iPhone USB device); prepared for hardware testing:

- **Kernel (`xkc-net.bin`)**:
  - `com.apple.driver.usb.AppleUSBHostiOSDevice` — matches `0x05ac:0x129x/12ax/12bx`,
    sends `kAppleUSBVendorRequestPreferredConfig` to activate the configuration containing
    usbmux + USB Ethernet.
  - `com.apple.macos.driver.AppleUSBEthernetHost` — matches `0x05ac:0x129x/12ax`
    interface `ff/fd/01`, instantiates `AppleUSBEthernetHostAQM` -> `enX` (`iPhone USB`).
- **Userspace (verified present and running in macOS 26.7.3 guest)**:
  - `usbmuxd` (`/System/Library/PrivateFrameworks/MobileDevice.framework/Versions/A/Resources/usbmuxd`)
    is running via `/Library/Apple/System/Library/LaunchDaemons/com.apple.usbmuxd.plist`
    and listening on `/var/run/usbmuxd`.
  - `/var/db/lockdown` exists (`drwx-----x _usbmuxd:_usbmuxd`).
  - `MobileDevice.framework` and `AMPDevices.framework` (`AMPDeviceDiscoveryAgent`,
    `AMPDevicesAgent`) are present.
- **Caveat**:
  - `/Library/Apple/System/Library/Extensions/AppleMobileDevice.kext` (a codeless
    `AppleUSBHostMergeProperties` bundle merging `SupportsIPhoneOS = true`) cannot be
    dynamically loaded by `kernelmanagerd` due to the `-603947004` AMFI stand-in bug.
    Neither `usbmuxd`, `AMPDevicesAgent`, `AppleUSBHostiOSDevice`, nor
    `AppleUSBEthernetHost` references `SupportsIPhoneOS` in their binaries, so tethering
    is expected to work without it; verify during hardware testing whether trust pairing
    succeeds cleanly.

## 7. Android USB tethering (RNDIS vs CDC-NCM)

- **RNDIS (older/default Android)**: **Not supported.** macOS 26/27 includes no RNDIS
  kext or dext. Supporting RNDIS would require compiling and linking a third-party
  `x86_64` kext (e.g. a HoRNDIS port via `tools/kext/build.sh` + `anathema-kc --ext`).
- **CDC-NCM (modern Android 11/12/14+ devices with NCM support)**: **Supported in
  `xkc-net.bin`.** Devices that expose CDC-NCM directly (`02/0d/00`) or dual-config
  RNDIS + CDC-NCM are handled by `AppleUSBCDCCompositeDevice` (which explicitly skips
  RNDIS `02/02/ff`) and `AppleUSBNCM`. Availability depends on the phone's kernel/ROM
  supporting USB NCM tethering (e.g. Pixel/AOSP/GrapheneOS/LineageOS or `ncm` USB
  function).

## 8. Hardware run preparation

### Files needed for the stick build

- Add the 8 roots from [tools/kc-roots-net.txt](../tools/kc-roots-net.txt) to the stick's
  `xkc.bin` build (or build via [tools/mkkc-net.sh](../tools/mkkc-net.sh) with `DROP_NVME=1`
  and `--ext <AnathemaSMC/build> com.anathema.kext.smc`).
- No extra files on the ESP are required beyond the rebuilt `xkc.bin`.
- Optional debug boot-args in `\anathema\xargs.txt` if a USB adapter enumerates without
  bringing up an interface: `ecm-ctrl-debug=0xff ecm-data-debug=0xff ncm-ctrl-debug=0xff ncm-data-debug=0xff`.

### Expected log lines on hardware

- USB enumeration (already working on Lenovo 83JN `XHC3`/`XHC4`):
  - `AppleUSBHostPort::enumerateDeviceComplete_block_invoke: enumerated 0x<VID>/<PID>/...`
- Realtek RTL8152/8153/8155/8156:
  - `AppleUSBRealtek8153Patcher starting probe ...`
  - `AppleUSBRealtek8153Patcher finished submitting code with result: 0x0.`
  - `HardwareID: 0x..., ChipID: 0x... success`
- CDC multi-config & ECM/NCM attach:
  - `IOUSBHostDevice::setConfigurationGated: AppleUSBCDCCompositeDevice selected configuration <N>`
  - `AppleUSBECMControl::allocateResources: returning 1, INT EP 0x...` (for ECM)
  - `AppleUSBNCMData::start: start waiting for BSD name` (for NCM)
- iPhone tethering:
  - `AppleUSBHostiOSDevice::getPreferredConfiguration: preferred config <N>`
  - `AppleUSBEthernetHost::start` / `tryEnablingNCMEncapsulation`
- BSD interface attach:
  - `ifnet_attach: All kernel threads created for interface en0 have been scheduled at least once.`

### Checklist for the hardware run

1. Plug in USB-Ethernet adapter (note VID/PID from `ioreg -p IOUSB -w0 -l`).
2. Check `ifconfig -a`, `networksetup -listallhardwareports`, `ioreg -rc IOEthernetInterface`.
3. If `enX` exists but has no IP, run `networksetup -detectnewhardware` (or check System Settings -> Network) and check `ipconfig getpacket enX` + `ping` + `curl`.
4. Plug in unlocked iPhone with Personal Hotspot enabled; confirm "Trust This Computer" prompt appears, `AppleUSBHostiOSDevice` + `AppleUSBEthernetHost` attach, `enX` receives `172.20.10.x`, and `ping 172.20.10.1` succeeds.
5. If an Android phone with NCM tethering is available, check whether `AppleUSBCDCCompositeDevice` + `AppleUSBNCM` attach when USB tethering is enabled.

## 9. Hardware result (Lenovo 83JN, AMD Krackan)

An ASIX AX88179A adapter (`0b95:1790`) on a collection with these roots:

```text
PRT6@00600000: AppleUSBHostPort::enumerateDeviceComplete_block_invoke: enumerated 0x0b95/1790/0200 (AX88179A / 3) at 5 Gbps
AX88179A@00600000: IOUSBHostDevice::setConfigurationGated: AppleUSBCDCCompositeDevice selected configuration 2
AppleUSBNCMControl::allocateResources: returning 1, INT EP 0x81
AppleUSBNCMData::start: result 1
en1: attached
AppleUSBNCMData::setupDataTransfers: result: 1, IN EP 0x82, OUT EP 0x3
```

`en1` had a link but no IPv4 address: as in QEMU, no network service exists until
`networksetup -detectnewhardware` runs. DHCP and the data path over the adapter were not verified on hardware.
iPhone and Android tethering and Realtek adapters were not tested on hardware.
