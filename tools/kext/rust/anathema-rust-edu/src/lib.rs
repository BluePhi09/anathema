//! Proof of concept: QEMU's `edu` device (1234:11e8) driven from Rust in a kext. `start` walks through every
//! kernel service once and logs what it saw with the prefix `AnathemaRustEdu:`; the Ethernet side has no data
//! path, it counts transmitted frames and answers ARP requests itself.
#![no_std]

extern crate alloc;

use alloc::{boxed::Box, format, vec::Vec};
use anathema_kernel::{
    ethernet_driver, klog, sleep_ms, uptime_ns, Device, Dma, Ethernet, EthernetDriver, Irq, Mmio,
    Mutex, SpinLock, Timer,
};
use core::ffi::{c_int, c_void};
use core::sync::atomic::{AtomicU32, Ordering};

// qemu/docs/specs/edu.rst
const ID: usize = 0x00;
const LIVENESS: usize = 0x04;
const IRQ_STATUS: usize = 0x24;
const IRQ_RAISE: usize = 0x60;
const IRQ_ACK: usize = 0x64;
const DMA_SOURCE: usize = 0x80;
const DMA_DESTINATION: usize = 0x88;
const DMA_COUNT: usize = 0x90;
const DMA_COMMAND: usize = 0x98;
const DMA_RUN: u64 = 1;
const DMA_TO_RAM: u64 = 2;
const DMA_IRQ: u64 = 4;
/// Where the device's own 4 KiB buffer sits in its address space.
const DEVICE_BUFFER: u64 = 0x40000;
/// edu's default `dma_mask`: it reaches 28 bits of address.
const DMA_LIMIT: u64 = (1 << 28) - 1;
/// The station that answers ARP.
const PEER: [u8; 6] = [0x52, 0x54, 0x00, 0xed, 0x00, 0x02];

/// What the interrupt path shares with the rest; boxed so its address outlives `start`.
struct Shared {
    mmio: Mmio,
    interrupts: AtomicU32,
    causes: SpinLock<u32>,
    timer_fired: AtomicU32,
}

unsafe extern "C" fn filter(ctx: *mut c_void) -> c_int {
    let shared = &*ctx.cast::<Shared>();
    (shared.mmio.read32(IRQ_STATUS) != 0) as c_int
}

unsafe extern "C" fn handler(ctx: *mut c_void) {
    let shared = &*ctx.cast::<Shared>();
    let status = shared.mmio.read32(IRQ_STATUS);
    shared.mmio.write32(IRQ_ACK, status);
    *shared.causes.lock() |= status;
    shared.interrupts.fetch_add(1, Ordering::Release);
}

unsafe extern "C" fn timer_fired(ctx: *mut c_void) {
    (*ctx.cast::<Shared>())
        .timer_fired
        .fetch_add(1, Ordering::Release);
}

fn wait_ms(limit: u32, mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..limit {
        if done() {
            return true;
        }
        sleep_ms(1);
    }
    done()
}

pub struct Edu {
    shared: Box<Shared>,
    ethernet: Ethernet,
    transmitted: Mutex<u64>,
    // dropped before `shared`, which their callbacks point into
    _irq: Irq,
    _timer: Timer,
    _dma: Dma,
}

impl EthernetDriver for Edu {
    fn start(device: Device, ethernet: Ethernet) -> Option<Self> {
        let (bus, dev, function) = device.location();
        klog!(
            "AnathemaRustEdu: start at {bus:02x}:{dev:02x}.{function}, id {:04x}:{:04x}, class {:06x}, command {:04x}",
            device.config_read(0, 2),
            device.config_read(2, 2),
            device.config_read(8, 4) >> 8,
            device.config_read(4, 2)
        );
        device.enable(true, true);
        klog!(
            "AnathemaRustEdu: command {:04x} after memory and bus-master enable",
            device.config_read(4, 2)
        );

        let Some(mmio) = device.map_bar(0) else {
            klog!("AnathemaRustEdu: bar0 did not map");
            return None;
        };
        mmio.write32(LIVENESS, 0x1234_5678);
        klog!(
            "AnathemaRustEdu: bar0 mapped, {} bytes; id register {:08x}, liveness of 12345678 reads {:08x}",
            mmio.len(),
            mmio.read32(ID),
            mmio.read32(LIVENESS)
        );

        // the heap: Box, Vec and format! all come from IOMalloc
        let squares: Vec<u32> = (1..=8).map(|n| n * n).collect();
        klog!(
            "AnathemaRustEdu: heap: {}",
            format!("{squares:?} at {:p}", squares.as_ptr())
        );

        let shared = Box::new(Shared {
            mmio,
            interrupts: AtomicU32::new(0),
            causes: SpinLock::new(0),
            timer_fired: AtomicU32::new(0),
        });
        let ctx = (&*shared as *const Shared).cast_mut().cast::<c_void>();

        let Some(mut dma) = device.dma_alloc(4096, 4096, DMA_LIMIT) else {
            klog!("AnathemaRustEdu: no dma buffer");
            return None;
        };
        klog!(
            "AnathemaRustEdu: dma buffer {} bytes, cpu {:p}, bus {:#x}",
            dma.len(),
            dma.as_ptr(),
            dma.bus_address()
        );

        let Some(irq) = (unsafe { device.irq(true, Some(filter), handler, ctx) }) else {
            klog!("AnathemaRustEdu: no interrupt");
            return None;
        };
        irq.enable();
        mmio.write32(IRQ_RAISE, 0x10);
        let raised = wait_ms(200, || shared.interrupts.load(Ordering::Acquire) > 0);
        klog!(
            "AnathemaRustEdu: {} interrupt: raised cause 0x10, {} handled, causes seen {:#x}{}",
            if irq.is_msi() { "msi" } else { "pin" },
            shared.interrupts.load(Ordering::Acquire),
            *shared.causes.lock(),
            if raised {
                ""
            } else {
                " (NOT delivered within 200 ms)"
            }
        );

        // RAM -> device buffer -> RAM, the second transfer raises the DMA interrupt (cause 0x100)
        for (i, byte) in dma.bytes_mut()[..64].iter_mut().enumerate() {
            *byte = 0xa0 ^ i as u8;
        }
        let transfer = |source: u64, destination: u64, command: u64| {
            mmio.write64(DMA_SOURCE, source);
            mmio.write64(DMA_DESTINATION, destination);
            mmio.write64(DMA_COUNT, 64);
            mmio.write64(DMA_COMMAND, command | DMA_RUN);
            wait_ms(1000, || mmio.read64(DMA_COMMAND) & DMA_RUN == 0)
        };
        let before = shared.interrupts.load(Ordering::Acquire);
        let out = transfer(dma.bus_address(), DEVICE_BUFFER, 0);
        let back = transfer(
            DEVICE_BUFFER,
            dma.bus_address() + 2048,
            DMA_TO_RAM | DMA_IRQ,
        );
        let notified = wait_ms(200, || shared.interrupts.load(Ordering::Acquire) > before);
        let same = dma.bytes()[..64] == dma.bytes()[2048..2112];
        klog!(
            "AnathemaRustEdu: dma round trip: out {out}, back {back}, 64 bytes {}, completion interrupt {notified}, causes seen {:#x}",
            if same { "identical" } else { "DIFFER" },
            *shared.causes.lock()
        );

        let Some(timer) = (unsafe { device.timer(timer_fired, ctx) }) else {
            klog!("AnathemaRustEdu: no timer");
            return None;
        };
        let armed = uptime_ns();
        timer.arm_ms(20);
        let fired = wait_ms(500, || shared.timer_fired.load(Ordering::Acquire) > 0);
        klog!(
            "AnathemaRustEdu: timer armed for 20 ms fired: {fired}, after {} us",
            (uptime_ns() - armed) / 1000
        );

        ethernet.link(true, 1000);
        Some(Self {
            shared,
            ethernet,
            transmitted: Mutex::new(0),
            _irq: irq,
            _timer: timer,
            _dma: dma,
        })
    }

    fn mac(&self) -> [u8; 6] {
        [0x52, 0x54, 0x00, 0xed, 0x00, 0x01]
    }

    fn enable(&mut self) -> bool {
        klog!(
            "AnathemaRustEdu: interface enabled, {} interrupts so far",
            self.shared.interrupts.load(Ordering::Acquire)
        );
        true
    }

    fn disable(&mut self) {
        klog!(
            "AnathemaRustEdu: interface disabled after {} frames",
            *self.transmitted.lock()
        );
    }

    fn transmit(&mut self, frame: &[u8]) -> bool {
        let mut count = self.transmitted.lock();
        *count += 1;
        // the only data path: every ARP request is answered from a made-up station, so the receive path shows
        // (the stack then sends its IP packets to that address)
        if frame.len() >= 42 && frame[12..14] == [0x08, 0x06] && frame[20..22] == [0, 1] {
            let mut reply = [0u8; 60];
            reply[..6].copy_from_slice(&frame[6..12]);
            reply[6..12].copy_from_slice(&PEER);
            reply[12..20].copy_from_slice(&frame[12..20]);
            reply[20..22].copy_from_slice(&[0, 2]);
            reply[22..28].copy_from_slice(&PEER);
            reply[28..32].copy_from_slice(&frame[38..42]);
            reply[32..42].copy_from_slice(&frame[22..32]);
            self.ethernet.receive(&reply);
        }
        if *count <= 4 && frame.len() >= 14 {
            klog!(
                "AnathemaRustEdu: tx frame {} of {} bytes, ethertype {:02x}{:02x}",
                *count,
                frame.len(),
                frame[12],
                frame[13]
            );
        }
        true
    }
}

ethernet_driver!(Edu);
