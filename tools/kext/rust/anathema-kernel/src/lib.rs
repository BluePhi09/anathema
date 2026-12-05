//! Kernel services for kext drivers written in Rust, over the C ABI in
//! `tools/kext/include/anathema_kernel_services.h`. Brings the panic handler (the kernel's `panic`), the global
//! allocator (`IOMalloc`) and `klog!` (`IOLog`); a driver crate implements [`EthernetDriver`] and names its type
//! in [`ethernet_driver!`].
#![no_std]
#![allow(non_camel_case_types)]

extern crate alloc;

pub mod ffi;

use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::fmt::{self, Write};
use core::ops::{Deref, DerefMut};

/// A line for IOLog and panic, cut at its capacity: neither may allocate.
pub struct Line {
    bytes: [u8; 256],
    len: usize,
}

impl Line {
    pub const fn new() -> Self {
        Self {
            bytes: [0; 256],
            len: 0,
        }
    }
    pub fn log(&self) {
        unsafe { ffi::aks_log(self.bytes.as_ptr(), self.len) }
    }
}

impl Default for Line {
    fn default() -> Self {
        Self::new()
    }
}

impl Write for Line {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let n = s.len().min(self.bytes.len() - self.len);
        self.bytes[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

/// One IOLog line. Not from an interrupt filter.
#[macro_export]
macro_rules! klog {
    ($($arg:tt)*) => {{
        let mut line = $crate::Line::new();
        let _ = core::fmt::Write::write_fmt(&mut line, format_args!($($arg)*));
        line.log();
    }};
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let mut line = Line::new();
    let _ = write!(line, "{info}");
    unsafe { ffi::aks_panic(line.bytes.as_ptr(), line.len) }
}

struct KernelHeap;

// IOMalloc may block: no allocation in an interrupt filter or under a SpinLock.
unsafe impl GlobalAlloc for KernelHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ffi::aks_alloc(layout.size(), layout.align())
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        ffi::aks_free(p, layout.size(), layout.align())
    }
}

#[global_allocator]
static HEAP: KernelHeap = KernelHeap;

pub fn uptime_ns() -> u64 {
    unsafe { ffi::aks_uptime_ns() }
}
/// Blocks the thread.
pub fn sleep_ms(ms: u32) {
    unsafe { ffi::aks_sleep_ms(ms) }
}
/// Spins; safe anywhere.
pub fn delay_us(us: u32) {
    unsafe { ffi::aks_delay_us(us) }
}

/// Fills `buffer` from the kernel's cryptographic generator.
pub fn random(buffer: &mut [u8]) {
    unsafe { ffi::aks_random(buffer.as_mut_ptr(), buffer.len()) }
}

/// The boot argument `name=value` as text, cut to `buffer`'s length less one; None when absent.
pub fn boot_arg<'a>(name: &core::ffi::CStr, buffer: &'a mut [u8]) -> Option<&'a [u8]> {
    let len = unsafe { ffi::aks_boot_arg(name.as_ptr(), buffer.as_mut_ptr(), buffer.len()) };
    usize::try_from(len).ok().map(|len| &buffer[..len])
}

/// The PCI function the kext was matched to. Valid from `EthernetDriver::start` until `stop` returns.
#[derive(Clone, Copy)]
pub struct Device(*mut ffi::aks_device);

impl Device {
    /// `width` bytes (1, 2 or 4) of configuration space at `offset` (up to 4095).
    pub fn config_read(&self, offset: u16, width: u8) -> u32 {
        unsafe { ffi::aks_pci_read(self.0, offset, width) }
    }
    pub fn config_write(&self, offset: u16, width: u8, value: u32) {
        unsafe { ffi::aks_pci_write(self.0, offset, width, value) }
    }
    pub fn enable(&self, memory: bool, bus_master: bool) {
        unsafe { ffi::aks_pci_enable(self.0, memory as i32, bus_master as i32) }
    }
    /// Bus, device, function.
    pub fn location(&self) -> (u8, u8, u8) {
        let (mut b, mut d, mut f) = (0, 0, 0);
        unsafe { ffi::aks_pci_location(self.0, &mut b, &mut d, &mut f) };
        (b, d, f)
    }
    /// Secondary Bus Reset through the bridge above, with the function's configuration saved and restored;
    /// see `aks_pci_bus_reset` for the codes. The report is filled in on failure too.
    pub fn bus_reset(&self) -> (i32, ffi::aks_bus_reset) {
        let mut report = ffi::aks_bus_reset::default();
        let status = unsafe { ffi::aks_pci_bus_reset(self.0, &mut report) };
        (status, report)
    }
    /// Maps memory BAR `index` (0..=5), uncached. The mapping lasts until the driver stops.
    pub fn map_bar(&self, index: u8) -> Option<Mmio> {
        let (mut base, mut len) = (core::ptr::null_mut(), 0u64);
        let status = unsafe { ffi::aks_bar_map(self.0, 0x10 + 4 * index, &mut base, &mut len) };
        (status == 0 && !base.is_null()).then_some(Mmio {
            base,
            len: len as usize,
        })
    }
    /// Zeroed, wired, physically contiguous memory the device can reach: at or below `max_address`
    /// (2^n - 1), aligned to `align` (at least a page).
    pub fn dma_alloc(&self, bytes: usize, align: usize, max_address: u64) -> Option<Dma> {
        let raw = unsafe { ffi::aks_dma_alloc(self.0, bytes, align, max_address) };
        (!raw.is_null()).then(|| Dma { raw, bytes })
    }
    /// MSI when `prefer_msi` and the function has one, else its pin. `filter` runs at interrupt level and
    /// says whether the device raised it; `handler` then runs on the work loop. Starts disabled.
    ///
    /// # Safety
    /// `ctx` must stay valid, and usable from the filter's interrupt context, until the `Irq` is dropped.
    pub unsafe fn irq(
        &self,
        prefer_msi: bool,
        filter: Option<ffi::Filter>,
        handler: ffi::Callback,
        ctx: *mut c_void,
    ) -> Option<Irq> {
        let raw = ffi::aks_irq_register(self.0, prefer_msi as i32, filter, handler, ctx);
        (!raw.is_null()).then(|| Irq(raw))
    }
    /// A one-shot timer whose `fire` runs on the work loop.
    ///
    /// # Safety
    /// `ctx` must stay valid until the `Timer` is dropped.
    pub unsafe fn timer(&self, fire: ffi::Callback, ctx: *mut c_void) -> Option<Timer> {
        let raw = ffi::aks_timer_new(self.0, fire, ctx);
        (!raw.is_null()).then(|| Timer(raw))
    }
}

/// A mapped memory BAR. Accesses are volatile and bounds-checked.
#[derive(Clone, Copy)]
pub struct Mmio {
    base: *mut u8,
    len: usize,
}

// the mapping is plain device memory; what concurrent access means is the device's business
unsafe impl Send for Mmio {}
unsafe impl Sync for Mmio {}

impl Mmio {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// The mapping's start, for drivers that bring their own register access.
    pub fn as_ptr(&self) -> *mut u8 {
        self.base
    }
    fn at(&self, offset: usize, width: usize) -> *mut u8 {
        assert!(
            offset % width == 0 && offset + width <= self.len,
            "mmio access outside the bar"
        );
        unsafe { self.base.add(offset) }
    }
    pub fn read32(&self, offset: usize) -> u32 {
        unsafe { self.at(offset, 4).cast::<u32>().read_volatile() }
    }
    pub fn write32(&self, offset: usize, value: u32) {
        unsafe { self.at(offset, 4).cast::<u32>().write_volatile(value) }
    }
    pub fn read64(&self, offset: usize) -> u64 {
        unsafe { self.at(offset, 8).cast::<u64>().read_volatile() }
    }
    pub fn write64(&self, offset: usize, value: u64) {
        unsafe { self.at(offset, 8).cast::<u64>().write_volatile(value) }
    }
}

/// A DMA buffer; freed on drop, which the device must no longer be using.
pub struct Dma {
    raw: *mut ffi::aks_dma,
    bytes: usize,
}

unsafe impl Send for Dma {}

impl Dma {
    /// The address to program into the device, never a CPU pointer.
    pub fn bus_address(&self) -> u64 {
        unsafe { ffi::aks_dma_bus(self.raw) }
    }
    pub fn as_ptr(&self) -> *mut u8 {
        unsafe { ffi::aks_dma_virt(self.raw) }
    }
    pub fn len(&self) -> usize {
        self.bytes
    }
    pub fn is_empty(&self) -> bool {
        self.bytes == 0
    }
    pub fn bytes(&self) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.as_ptr(), self.bytes) }
    }
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.as_ptr(), self.bytes) }
    }
}

impl Drop for Dma {
    fn drop(&mut self) {
        unsafe { ffi::aks_dma_free(self.raw) }
    }
}

pub struct Irq(*mut ffi::aks_irq);

unsafe impl Send for Irq {}

impl Irq {
    pub fn is_msi(&self) -> bool {
        unsafe { ffi::aks_irq_is_msi(self.0) != 0 }
    }
    pub fn enable(&self) {
        unsafe { ffi::aks_irq_enable(self.0) }
    }
    pub fn disable(&self) {
        unsafe { ffi::aks_irq_disable(self.0) }
    }
}

impl Drop for Irq {
    fn drop(&mut self) {
        unsafe { ffi::aks_irq_free(self.0) }
    }
}

pub struct Timer(*mut ffi::aks_timer);

unsafe impl Send for Timer {}

impl Timer {
    pub fn arm_ms(&self, ms: u32) {
        unsafe { ffi::aks_timer_arm_ms(self.0, ms) }
    }
    pub fn cancel(&self) {
        unsafe { ffi::aks_timer_cancel(self.0) }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        unsafe { ffi::aks_timer_free(self.0) }
    }
}

macro_rules! lock {
    ($(#[$doc:meta])* $name:ident, $guard:ident, $new:ident, $free:ident, $state:ty,
     $lock:expr, $unlock:expr) => {
        $(#[$doc])*
        pub struct $name<T> {
            raw: *mut c_void,
            value: UnsafeCell<T>,
        }
        unsafe impl<T: Send> Send for $name<T> {}
        unsafe impl<T: Send> Sync for $name<T> {}
        pub struct $guard<'a, T> {
            lock: &'a $name<T>,
            state: $state,
        }
        impl<T> $name<T> {
            pub fn new(value: T) -> Self {
                Self { raw: unsafe { ffi::$new() }, value: UnsafeCell::new(value) }
            }
            pub fn lock(&self) -> $guard<'_, T> {
                let lock: unsafe fn(*mut c_void) -> $state = $lock;
                $guard { lock: self, state: unsafe { lock(self.raw) } }
            }
        }
        impl<T> Drop for $name<T> {
            fn drop(&mut self) {
                unsafe { ffi::$free(self.raw) }
            }
        }
        impl<T> Deref for $guard<'_, T> {
            type Target = T;
            fn deref(&self) -> &T {
                unsafe { &*self.lock.value.get() }
            }
        }
        impl<T> DerefMut for $guard<'_, T> {
            fn deref_mut(&mut self) -> &mut T {
                unsafe { &mut *self.lock.value.get() }
            }
        }
        impl<T> Drop for $guard<'_, T> {
            fn drop(&mut self) {
                let unlock: unsafe fn(*mut c_void, $state) = $unlock;
                unsafe { unlock(self.lock.raw, self.state) }
            }
        }
    };
}

lock!(
    /// An IOLock. Thread and work-loop context only.
    Mutex, MutexGuard, aks_mutex_new, aks_mutex_free, (),
    |m| unsafe { ffi::aks_mutex_lock(m) }, |m, ()| unsafe { ffi::aks_mutex_unlock(m) }
);
lock!(
    /// An IOSimpleLock taken with interrupts disabled: for state shared with an interrupt filter. Nothing
    /// that blocks, allocates or logs while it is held.
    SpinLock, SpinGuard, aks_spin_new, aks_spin_free, u64,
    |s| unsafe { ffi::aks_spin_lock(s) }, |s, state| unsafe { ffi::aks_spin_unlock(s, state) }
);

/// The network side of the kext: frames for the stack and the link state. Work-loop or thread context.
#[derive(Clone, Copy)]
pub struct Ethernet(*mut ffi::aks_eth);

impl Ethernet {
    /// One received Ethernet frame without FCS; it is copied.
    pub fn receive(&self, frame: &[u8]) {
        unsafe { ffi::aks_eth_rx(self.0, frame.as_ptr(), frame.len()) }
    }
    pub fn link(&self, up: bool, mbit: u32) {
        unsafe { ffi::aks_eth_link(self.0, up as i32, mbit) }
    }
}

/// A driver behind `AnathemaRustEthernet`. `start` and `mac` run on the matching thread before the
/// interface exists; `enable`, `disable`, `transmit`, interrupt handlers and timers run on the one work loop.
pub trait EthernetDriver: Sized {
    /// `None` refuses the device.
    fn start(device: Device, ethernet: Ethernet) -> Option<Self>;
    fn mac(&self) -> [u8; 6];
    fn enable(&mut self) -> bool;
    fn disable(&mut self);
    /// One Ethernet frame; `false` counts as dropped.
    fn transmit(&mut self, frame: &[u8]) -> bool;
}

#[doc(hidden)]
pub mod export {
    pub use alloc::boxed::Box;
    pub unsafe fn handles(
        d: *mut super::ffi::aks_device,
        e: *mut super::ffi::aks_eth,
    ) -> (super::Device, super::Ethernet) {
        (super::Device(d), super::Ethernet(e))
    }
}

/// Exports the `rk_*` functions `AnathemaRustEthernet` calls, for one driver type per kext.
#[macro_export]
macro_rules! ethernet_driver {
    ($driver:ty) => {
        #[no_mangle]
        unsafe extern "C" fn rk_start(
            d: *mut $crate::ffi::aks_device,
            e: *mut $crate::ffi::aks_eth,
        ) -> *mut core::ffi::c_void {
            let (device, ethernet) = $crate::export::handles(d, e);
            match <$driver as $crate::EthernetDriver>::start(device, ethernet) {
                Some(driver) => {
                    $crate::export::Box::into_raw($crate::export::Box::new(driver)).cast()
                }
                None => core::ptr::null_mut(),
            }
        }
        #[no_mangle]
        unsafe extern "C" fn rk_stop(driver: *mut core::ffi::c_void) {
            drop($crate::export::Box::from_raw(driver.cast::<$driver>()));
        }
        #[no_mangle]
        unsafe extern "C" fn rk_mac(driver: *mut core::ffi::c_void, mac: *mut [u8; 6]) {
            *mac = $crate::EthernetDriver::mac(&*driver.cast::<$driver>());
        }
        #[no_mangle]
        unsafe extern "C" fn rk_enable(driver: *mut core::ffi::c_void) -> core::ffi::c_int {
            !$crate::EthernetDriver::enable(&mut *driver.cast::<$driver>()) as core::ffi::c_int
        }
        #[no_mangle]
        unsafe extern "C" fn rk_disable(driver: *mut core::ffi::c_void) {
            $crate::EthernetDriver::disable(&mut *driver.cast::<$driver>());
        }
        #[no_mangle]
        unsafe extern "C" fn rk_tx(
            driver: *mut core::ffi::c_void,
            frame: *const u8,
            len: usize,
        ) -> core::ffi::c_int {
            let frame = core::slice::from_raw_parts(frame, len);
            !$crate::EthernetDriver::transmit(&mut *driver.cast::<$driver>(), frame)
                as core::ffi::c_int
        }
    };
}
