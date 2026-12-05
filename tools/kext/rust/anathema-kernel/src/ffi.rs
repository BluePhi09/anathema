//! tools/kext/include/anathema_kernel_services.h, by hand.
use core::ffi::{c_int, c_void};

#[repr(C)]
pub struct aks_device {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct aks_dma {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct aks_irq {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct aks_timer {
    _opaque: [u8; 0],
}
#[repr(C)]
pub struct aks_eth {
    _opaque: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct aks_bus_reset {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
    pub others: u8,
    pub bridge_control: u16,
    pub bridge_link_control: u16,
    pub id_after: u32,
    pub waited_ms: u32,
    pub saved: i32,
    pub restored: i32,
}

pub type Callback = unsafe extern "C" fn(*mut c_void);
pub type Filter = unsafe extern "C" fn(*mut c_void) -> c_int;

extern "C" {
    pub fn aks_log(text: *const u8, len: usize);
    pub fn aks_panic(text: *const u8, len: usize) -> !;
    pub fn aks_alloc(size: usize, align: usize) -> *mut u8;
    pub fn aks_free(p: *mut u8, size: usize, align: usize);
    pub fn aks_uptime_ns() -> u64;
    pub fn aks_sleep_ms(ms: u32);
    pub fn aks_delay_us(us: u32);
    pub fn aks_random(buffer: *mut u8, len: usize);
    pub fn aks_boot_arg(name: *const core::ffi::c_char, buffer: *mut u8, len: usize) -> c_int;
    pub fn aks_mutex_new() -> *mut c_void;
    pub fn aks_mutex_free(m: *mut c_void);
    pub fn aks_mutex_lock(m: *mut c_void);
    pub fn aks_mutex_unlock(m: *mut c_void);
    pub fn aks_spin_new() -> *mut c_void;
    pub fn aks_spin_free(s: *mut c_void);
    pub fn aks_spin_lock(s: *mut c_void) -> u64;
    pub fn aks_spin_unlock(s: *mut c_void, state: u64);
    pub fn aks_pci_read(d: *mut aks_device, offset: u16, width: u8) -> u32;
    pub fn aks_pci_write(d: *mut aks_device, offset: u16, width: u8, value: u32);
    pub fn aks_pci_enable(d: *mut aks_device, memory: c_int, bus_master: c_int);
    pub fn aks_pci_location(d: *mut aks_device, bus: *mut u8, device: *mut u8, function: *mut u8);
    pub fn aks_pci_bus_reset(d: *mut aks_device, report: *mut aks_bus_reset) -> c_int;
    pub fn aks_bar_map(d: *mut aks_device, reg: u8, virt: *mut *mut u8, len: *mut u64) -> c_int;
    pub fn aks_dma_alloc(
        d: *mut aks_device,
        size: usize,
        align: usize,
        max_address: u64,
    ) -> *mut aks_dma;
    pub fn aks_dma_virt(b: *mut aks_dma) -> *mut u8;
    pub fn aks_dma_bus(b: *mut aks_dma) -> u64;
    pub fn aks_dma_free(b: *mut aks_dma);
    pub fn aks_irq_register(
        d: *mut aks_device,
        prefer_msi: c_int,
        filter: Option<Filter>,
        handler: Callback,
        ctx: *mut c_void,
    ) -> *mut aks_irq;
    pub fn aks_irq_is_msi(i: *mut aks_irq) -> c_int;
    pub fn aks_irq_enable(i: *mut aks_irq);
    pub fn aks_irq_disable(i: *mut aks_irq);
    pub fn aks_irq_free(i: *mut aks_irq);
    pub fn aks_timer_new(d: *mut aks_device, fire: Callback, ctx: *mut c_void) -> *mut aks_timer;
    pub fn aks_timer_arm_ms(t: *mut aks_timer, ms: u32);
    pub fn aks_timer_cancel(t: *mut aks_timer);
    pub fn aks_timer_free(t: *mut aks_timer);
    pub fn aks_eth_rx(e: *mut aks_eth, frame: *const u8, len: usize);
    pub fn aks_eth_link(e: *mut aks_eth, up: c_int, mbit: u32);
}
