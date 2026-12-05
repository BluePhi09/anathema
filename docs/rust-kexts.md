# Kext drivers in Rust

A kext's driver logic can be a `no_std` Rust crate. The kext stays a normal IOKit kext: a small C++ part holds the
IOKit classes and exposes the kernel as a C ABI (`tools/kext/include/anathema_kernel_services.h`), the Rust crate
is compiled to objects and linked in by `anathema-mkkext` like any other object. This is the base for running an
existing Rust PCI driver (the goal is a MediaTek MT7925 Wi-Fi driver) as a kext.

```
IOPCIDevice ── AnathemaRustEthernet (C++, IOEthernetController) ── IOEthernetInterface ── enN
                    │ rk_start / rk_tx / ...        ▲ aks_eth_rx / aks_eth_link
                    ▼                               │
               driver crate (Rust) ── anathema-kernel ── aks_* (C++ over IOKit: PCI, BAR, DMA, IRQ, timer, locks)
```

| Path | What |
| --- | --- |
| `tools/kext/include/anathema_kernel_services.h` | the C ABI, both directions |
| `tools/kext/services/aks.cpp` | `aks_*` over IOKit |
| `tools/kext/services/AnathemaRustEthernet.cpp` | the `IOEthernetController` the Rust driver sits behind |
| `tools/kext/rust/x86_64-anathema-kext.json` | the Rust target |
| `tools/kext/rust/anathema-kernel` | Rust side: panic handler, allocator, `klog!`, safe wrappers, `EthernetDriver` |
| `tools/kext/rust/anathema-rust-edu`, `tools/kext/AnathemaRustEdu` | proof of concept on QEMU's `edu` device |
| `tools/kext/thirdparty/fetch-iokit-headers.sh` | IOPCIFamily and IONetworkingFamily headers (not in the repo) |

## Building

```sh
tools/kext/thirdparty/fetch-iokit-headers.sh OUT          # prints OUT/include
XNU=/path/to/xnu IOKIT_HEADERS=OUT/include tools/kext/AnathemaRustEdu/build.sh
```

The script builds the crate, unpacks the static library into its objects and passes them to `tools/kext/build.sh`
through `KEXT_OBJS`; the shared C++ sources come in through `KEXT_SRCS`. With `lto = true` the library holds two
objects, the driver with `core` and `alloc` merged in, and `compiler_builtins`. `anathema-mkkext` took both
unchanged.

Needs: the pinned toolchain (1.99.1) with the `rust-src` component (`tools/kext/rust/rust-toolchain.toml` asks for
it), `llvm-ar`, clang. The standard library is rebuilt for the target (`-Z build-std=core,alloc,compiler_builtins`)
and the target is a JSON file (`-Z json-target-spec`). Both are unstable cargo features; the build script sets
`RUSTC_BOOTSTRAP=1` so the pinned stable compiler accepts them, which keeps one toolchain for the whole repo. A
nightly toolchain works without that variable.

Link the kext into the collection with `--patch-vtables com.anathema.kext.rustedu` (see below) and its bundle id
as a root. IONetworkingFamily and IOPCIFamily come in through `OSBundleLibraries`.

## The target and what kernel code may not do

`x86_64-anathema-kext.json` is `x86_64-apple-darwin` cut down to what a kext needs:

- Mach-O objects, `os: none`, no dynamic linking, no thread-local storage, `panic = abort` (no unwinder).
- `code-model: kernel` and `disable-redzone`, what clang's `-mkernel` sets for the C++ part. An interrupt uses the
  interrupted stack, so a red zone would be overwritten.
- No MMX, SSE or AVX, floating point in software (`+soft-float`, `rustc-abi: softfloat`), the same choice as
  Rust's `x86_64-unknown-none`. The driver's code also runs in the interrupt filter, and we treat vector registers
  as not ours there; what xnu saves for interrupted kernel code was not looked up, this is the conservative side.
  The built kext has no instruction that names an `xmm` or `ymm` register (checked with `llvm-objdump`). The prebuilt
  `rust-std` for `x86_64-apple-darwin` uses SSE, which is why `core` is rebuilt.
- `memcpy`, `memset`, `memcmp` and `bzero` resolve to the kernel's; `compiler_builtins` is built without its own.

Rules for driver code:

- The heap is `IOMalloc` and may block: no `Box`, `Vec` or `format!` in an interrupt filter or under a `SpinLock`.
- `klog!` is `IOLog`, cut at 256 bytes: not from an interrupt filter.
- A Rust panic ends in the kernel's `panic` with the message and location. There is no recovery.
- Kernel stacks are small. Keep large buffers on the heap.
- `anathema-kernel` defines the panic handler and the global allocator, so a kext links exactly one driver crate.

## Kernel services

All of it is in `anathema_kernel_services.h`; `anathema-kernel` wraps each group in a type.

| Service | C ABI | Rust | Over |
| --- | --- | --- | --- |
| log, panic | `aks_log`, `aks_panic` | `klog!`, panic handler | `IOLog`, `panic` |
| heap | `aks_alloc`, `aks_free` (size, align) | `#[global_allocator]` | `IOMalloc`, above 16-byte alignment `IOMallocAligned` |
| time | `aks_uptime_ns`, `aks_sleep_ms`, `aks_delay_us` | `uptime_ns`, `sleep_ms`, `delay_us` | `mach_absolute_time`, `IOSleep`, `IODelay` |
| mutex | `aks_mutex_*` | `Mutex<T>` | `IOLock` |
| spin lock | `aks_spin_*` | `SpinLock<T>` | `IOSimpleLock`, interrupts disabled while held |
| PCI config | `aks_pci_read`, `aks_pci_write` (offset to 4095, 1/2/4 bytes), `aks_pci_enable`, `aks_pci_location` | `Device::config_read`, `config_write`, `enable`, `location` | `IOPCIDevice::extendedConfigRead*`, `setMemoryEnable`, `setBusLeadEnable` |
| BAR | `aks_bar_map` | `Device::map_bar` → `Mmio` (volatile, bounds-checked `read32`/`write32`/`read64`/`write64`) | `mapDeviceMemoryWithRegister`, uncached |
| DMA | `aks_dma_alloc(size, align, max_address)`, `aks_dma_virt`, `aks_dma_bus`, `aks_dma_free` | `Device::dma_alloc` → `Dma` (`bus_address`, `as_ptr`, `bytes`) | `IOBufferMemoryDescriptor::inTaskWithPhysicalMask` + `IODMACommand` |
| interrupt | `aks_irq_register(prefer_msi, filter, handler, ctx)`, `aks_irq_enable`, `aks_irq_disable`, `aks_irq_is_msi`, `aks_irq_free` | `Device::irq` → `Irq` | `IOFilterInterruptEventSource` on the work loop |
| timer | `aks_timer_new`, `aks_timer_arm_ms`, `aks_timer_cancel`, `aks_timer_free` | `Device::timer` → `Timer` | `IOTimerEventSource` on the work loop |
| network | `aks_eth_rx`, `aks_eth_link` | `Ethernet::receive`, `link` | `IONetworkInterface::inputPacket`, `setLinkStatus` |
| random | `aks_random` | `random` | `read_random` |
| boot arguments | `aks_boot_arg` | `boot_arg` | `PE_parse_boot_arg_str` |
| bus reset | `aks_pci_bus_reset` | `Device::bus_reset` | Secondary Bus Reset through the parent bridge's Bridge Control, with `saveDeviceState`/`restoreDeviceState` around it |

DMA buffers are zeroed, wired and physically contiguous, at least page-aligned, and at or below `max_address`. The
bus address comes from an `IODMACommand` built with the device's mapper, so it is an IOVA where an IOMMU maps the
device and the physical address elsewhere. The command is also the check: with a limit of n bits it refuses a
buffer the device cannot reach, and `aks_dma_alloc` then fails with a log line instead of returning a wrong
address.

One thing found on the way: for a single page with a limit below 4 GiB, `IOBufferMemoryDescriptor` only asks the VM
for low memory and the limit does not hold. A 28-bit request returned physical `0x1f4224000`. Asking for more than
page alignment takes the contiguous allocator, which holds it, so `aks_dma_alloc` does that for such requests.

Interrupts: `filter` runs at interrupt level and answers whether the device raised the interrupt (it may read
registers and take a `SpinLock`, nothing else); `handler` then runs on the work loop. For a pin interrupt IOKit
keeps the line masked between the two. `prefer_msi` takes the function's MSI when it has one.

Not there yet: a blocking wait with a deadline that an interrupt can wake (`IOLockSleepDeadline`), a thread of the
driver's own, MSI-X with more than one vector, power management hooks.

## Network side

`AnathemaRustEthernet` is an `IOEthernetController`, the way itlwm shows a Wi-Fi card to macOS without Apple's
private IO80211Family: the stack sees a wired interface that sends and receives Ethernet frames, and scanning,
joining and keys stay inside the driver. The class is not specific to a device. A kext names it as `IOClass` in a
personality with its own `IOPCIMatch` and links one Rust driver crate that implements:

```rust
pub trait EthernetDriver: Sized {
    fn start(device: Device, ethernet: Ethernet) -> Option<Self>; // None refuses the device
    fn mac(&self) -> [u8; 6];
    fn enable(&mut self) -> bool;
    fn disable(&mut self);
    fn transmit(&mut self, frame: &[u8]) -> bool;
}
ethernet_driver!(MyDriver); // exports rk_start, rk_stop, rk_mac, rk_enable, rk_disable, rk_tx
```

- Transmit goes through an `IOGatedOutputQueue`. `enable`, `disable`, `transmit`, interrupt handlers and timers
  therefore all run on the controller's one work loop and never at the same time, which fits a driver written
  around `&mut self`. `start` and `mac` run earlier on the matching thread.
- A transmitted frame is copied out of its mbuf chain into a 1600-byte buffer and is valid during the call. A
  received frame is copied into a new mbuf. Larger frames are dropped.
- The link is reported with `Ethernet::link(up, mbit)`; one medium (`kIOMediumEthernetAuto`) is published.
- Received frames are counted into the ifnet (`ifnet_stat_increment_in`): the 26B131 kernel's compat netif path does
  not, so `netstat -I` showed `Ipkts 0`. The controller only adds while the count is its own.
- Multicast and promiscuous requests are accepted and ignored.

What a Wi-Fi driver needs on top and the skeleton does not have: a way for the user to pick a network and give a
passphrase (itlwm uses a user client and its HeliPort app; a first version can read them from the boot arguments with `aks_boot_arg`), and
802.11 ↔ Ethernet frame conversion (in the driver).

## Firmware files

A kext in the boot collection cannot ask for a file the usual way: `OSKextRequestResource` goes through the kext
daemon, which does not serve us. Options, in the order to try them:

1. Compile the image into the driver with `include_bytes!`. It lands in the kext's `__TEXT` and needs nothing at
   run time. The image is not committed; the build script takes its path. The collection grows by the image's size.
2. Read it from the root volume with the BSD vnode KPI (`vnode_open`, `vn_rdwr`). Works without a daemon, but only
   once the root is mounted, so the driver must start its hardware late.
3. Have the loader read it from the ESP and pass it in the device tree. Needs loader work and is only worth it for
   drivers that are needed before the root is there.

Only option 1 has been tried, in a driver outside this repo.

## Stela's driver traits

The MT7925 driver is written against `stela-driver-base` and `stela-driver-net`. This is the adapter as planned from the
trait signatures. A kext built that way outside this repo ran on a Lenovo 83JN (see "Verified"); it is not part
of this change because it needs a Stela checkout and is GPL.

| Stela | Here |
| --- | --- |
| `bus::pci::ConfigSpace` (`read8/16/32`, `write8/16/32`); capability walks are Stela's own code on top | `Device::config_read` / `config_write` |
| `pci::Function::bars`, `power_up`, resets | BARs are sized and assigned by IOPCIFamily; `Device::enable`, `map_bar` |
| `bus::mmio::Mmio::new(base, bytes)`, MediaTek's `MmioBar::from_owned_window(base, bytes, owner)` | pointer and length from `aks_bar_map`; `owner` is an `Arc` that keeps the driver state |
| `bus::dma::DmaAllocator::allocate(bytes, align)` → `DmaBuffer` (`bus_address`, `as_ptr`, `len`) | `Device::dma_alloc(bytes, align, max_address)` → `Dma`, same three accessors |
| `dma::memory::PageSource::allocate` + `dma::mapping::DmaDomain::map(pages, direction, address_limit)` (what the MT7925 attach takes) | one call does both here: the buffer descriptor is the page source, the `IODMACommand` the domain mapping, `address_limit` is `max_address`. Whether the two-step form needs `aks_dma_alloc` split in two is open |
| `bus::irq`: `Handler::handle`, `IrqRegistration::mask` / `unmask` / `retire`, `Inputs.vector` | `Device::irq` with the handler as work-loop action, `Irq::disable` / `enable` / drop. Vector routing and EOI (`Platform`, `ChipEoi`, `ParentMask`) are the kernel's and have no counterpart |
| `Clock` (`on_counter`, `ticks_per_microsecond`, `delay`, `wait`, `Deadline`) | `on_counter(uptime_ns)` with 1000 ticks per microsecond; `on_wait` → `sleep_ms`; short delays `delay_us` |
| `platform::wait::DeadlineWait::park` | missing, see "not there yet"; polling with `sleep_ms` until then |
| `platform::work::Queue` (deferred callbacks) | `Timer` for work on the work loop; a thread of its own is missing |
| `entropy::Entropy::fill` | missing (`read_random`) |
| `stela_driver_core::firmware::Provider::load` | a table of images built in with `include_bytes!` |
| `stela_driver_net::Link` (`mac`, `carrier`, `transmit`, `receive`, service) | `EthernetDriver::mac` / `transmit`; the interrupt handler drains `receive` into `Ethernet::receive`; `carrier` → `Ethernet::link` |

## Vtable layout

The C++ part calls virtual methods of classes whose headers are older or newer than the binaries. Checked with
`vtcheck.py` and throwaway subclasses against the 26B131 kernel and kexts, headers xnu-12377, IOPCIFamily-726.100.6
and IONetworkingFamily-188:

- `IODMACommand`, `IOFilterInterruptEventSource`, `IOTimerEventSource`, `IOWorkLoop`, `IOGatedOutputQueue`,
  `IONetworkMedium`: layout matches.
- `IOBufferMemoryDescriptor` (95 slots), `IOPCIDevice` (314), `IOEthernetInterface` (340): same slot count; the
  differences are overrides in the parent and slots the headers still call reserved. No slot moved.
- `IOEthernetController` (394): our subclass inherits four slots the header calls reserved and the family now
  uses (`outputStart`, `setInputPacketPollingEnable`, `pollInputPackets`, `networkInterfaceNotification`).
  `--patch-vtables` fills them with the family's entries; link the kext with it.

## Verified

QEMU 11.1.3 (q35, EPYC-Rome, 4 vCPUs, 6 GiB, KVM) with `-device edu` and no `isa-applesmc`; the desktop
collection without the DSMOS kext plus `com.anathema.kext.rustedu`, `--patch-vtables` for it, `serial=3`. Serial
log:

```
AnathemaRustEdu: kmod start, com.anathema.kext.rustedu 1.0.0
AnathemaRustEdu: start at 00:03.0, id 1234:11e8, class 00ff00, command 0007
AnathemaRustEdu: command 0007 after memory and bus-master enable
AnathemaRustEdu: bar0 mapped, 1048576 bytes; id register 010000ed, liveness of 12345678 reads edcba987
AnathemaRustEdu: heap: [1, 4, 9, 16, 25, 36, 49, 64] at 0xffffff918d73dd60
AnathemaRustEdu: dma buffer 4096 bytes, cpu 0xffffffc987faa000, bus 0x3538000
AnathemaRustEdu: msi interrupt: raised cause 0x10, 1 handled, causes seen 0x10
AnathemaRustEdu: dma round trip: out true, back true, 64 bytes identical, completion interrupt true, causes seen 0x110
AnathemaRustEdu: timer armed for 20 ms fired: true, after 21802 us
```

In the guest `ifconfig -l` lists `lo0 gif0 stf0 en0 en2`, and after
`ifconfig en2 inet 10.9.9.1 netmask 255.255.255.0 up; ping -c 2 -t 3 10.9.9.2`:

```
AnathemaRustEdu: interface enabled, 2 interrupts so far
AnathemaRustEdu: tx frame 1 of 42 bytes, ethertype 0806
AnathemaRustEdu: tx frame 2 of 42 bytes, ethertype 0806
AnathemaRustEdu: tx frame 3 of 98 bytes, ethertype 0800
AnathemaRustEdu: tx frame 4 of 98 bytes, ethertype 0800
AnathemaRustEdu: interface disabled after 4 frames

? (10.9.9.2) at 52:54:0:ed:0:2 on en2 ifscope [ethernet]
en2: flags=8863<UP,BROADCAST,SMART,RUNNING,SIMPLEX,MULTICAST> mtu 1500
	ether 52:54:00:ed:00:01
	inet 10.9.9.1 netmask 0xffffff00 broadcast 10.9.9.255
	media: autoselect
	status: active
```

The driver answers ARP requests itself. The ARP entry shows that a frame handed in from Rust reached the stack,
and the ICMP frames that the stack then sent to that address came back out through `transmit`. No panic in the
boot.

That covers: Rust code in the kernel, the panic handler's and allocator's link, `Box`/`Vec`/`format!`, PCI
configuration read and write, BAR mapping and MMIO, a DMA buffer under a 28-bit limit with a transfer in both
directions, an MSI through filter and work-loop handler, a work-loop timer, a spin lock taken in the handler, the
mutex, and an Ethernet interface with transmit and receive.

Not tested or open:

- `netstat -I en2` showed the output packets but 0 input packets; fixed since, see "Network side". The PoC now has a
  peer that answers DHCP, ARP and ping from a work-loop timer; with it the guest gets 10.9.9.1 by DHCP, ping works
  and `Ipkts` counts 6 for 6 frames.
- The pin interrupt path (the device had an MSI), `aks_irq_disable`, timer cancel, `stop` and every `*_free`
  (nothing unloads a boot collection kext), a Rust panic reaching `panic`, an IOMMU (QEMU had none, so the bus
  address was the physical one).
- The edu proof of concept has only run in QEMU. The services (`aks.cpp`, `AnathemaRustEthernet.cpp`) and the
  `anathema-kernel` crate have also run on a Lenovo 83JN (AMD Krackan) under an out-of-tree MT7925 Wi-Fi kext:
  PCI configuration, bus reset through the bridge, BAR mapping, DMA buffers, the work-loop timer and the Ethernet
  interface carried a WPA2 join and a DHCP exchange there. Kernel stacks are 16 KiB by default; that driver
  needed `kernel_stack_pages=16`.
- The last booted build and the committed one differ by `cargo fmt` only; the formatted one was built, not booted.
