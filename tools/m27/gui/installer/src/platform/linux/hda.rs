//! Which sound chip (codec) sits behind an HD Audio controller. The installer's Linux has no sound driver, so the one
//! question "vendor id?" goes to each codec through the controller's immediate command registers (HD Audio
//! specification 1.0a, 3.4): no driver, no DMA, no interrupt. The controller is left as it was found.

use crate::report::Pci;
use std::fs::{File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::time::{Duration, Instant};

/// All controllers together: a silent one must not hold up the installer.
const BUDGET: Duration = Duration::from_millis(500);
const ONE_STEP: Duration = Duration::from_millis(20);

// every register is read at its own width: a wider read does not take in the neighbour everywhere (QEMU)
const VMAJ: usize = 0x03;
const GCTL: usize = 0x08;
const STATESTS: usize = 0x0e;
const IC: usize = 0x60;
const IR: usize = 0x64;
const ICS: usize = 0x68;
const CRST: u32 = 1;
const ICB: u16 = 1;
const IRV: u16 = 2;
/// the registers used end here
const NEEDED: usize = 0x70;

trait Regs {
    fn r8(&self, at: usize) -> u8;
    fn r16(&self, at: usize) -> u16;
    fn r32(&self, at: usize) -> u32;
    fn w16(&self, at: usize, v: u16);
    fn w32(&self, at: usize, v: u32);
}

fn until(end: Instant, what: impl Fn() -> bool) -> bool {
    let end = end.min(Instant::now() + ONE_STEP);
    loop {
        if what() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_micros(100));
    }
}

/// Get Parameter (vendor id) of the root node of the codec at `address`.
fn vendor_id(r: &dyn Regs, address: u32, end: Instant) -> Option<u32> {
    if !until(end, || r.r16(ICS) & ICB == 0) {
        return None;
    }
    r.w16(ICS, IRV); // an old answer is not ours
    r.w32(IC, address << 28 | 0x000f_0000);
    r.w16(ICS, ICB);
    let answered = until(end, || r.r16(ICS) & (ICB | IRV) == IRV);
    let id = r.r32(IR);
    r.w16(ICS, IRV);
    (answered && id != 0 && id != u32::MAX).then_some(id)
}

/// (address, vendor id) of every codec that answers, or why the controller could not be asked.
fn ask(r: &dyn Regs, end: Instant) -> Result<Vec<(u32, u32)>, &'static str> {
    // major version 1; a controller that is off or gone reads all ones
    if r.r8(VMAJ) != 1 {
        return Err("the controller does not answer");
    }
    let found = r.r32(GCTL);
    let was_in_reset = found & CRST == 0;
    let present = || r.r16(STATESTS) & 0x7fff;
    if was_in_reset {
        r.w32(GCTL, found | CRST);
        if !until(end, || r.r32(GCTL) & CRST != 0) {
            r.w32(GCTL, found);
            return Err("the controller does not leave reset");
        }
        // codecs report within 521 us of the end of reset
        std::thread::sleep(Duration::from_millis(1));
        until(end, || present() != 0);
    }
    let mut who = present();
    // a running controller whose presence bits were cleared: ask the first addresses
    if who == 0 && !was_in_reset {
        who = 0x000f;
    }
    let codecs = (0..15).filter(|a| who & (1 << a) != 0).filter_map(|a| vendor_id(r, a, end).map(|id| (a, id))).collect();
    if was_in_reset {
        r.w32(GCTL, found);
    }
    Ok(codecs)
}

fn lines(slot: &str, answer: Result<Vec<(u32, u32)>, String>) -> Vec<String> {
    match answer {
        Ok(c) if c.is_empty() => vec![format!("{slot}: no codec answered")],
        Ok(c) => c.into_iter().map(|(a, id)| format!("{slot} codec {a}: Vendor Id: {id:#010x}")).collect(),
        Err(why) => vec![format!("{slot}: not read, {why}")],
    }
}

/// HD Audio by class; Intel controllers with a DSP call themselves "multimedia audio" and have the same registers.
fn is_hda(d: &Pci) -> bool {
    d.class >> 8 == 0x0403 || (d.vendor == 0x8086 && d.class >> 8 == 0x0401)
}

/// The controller's registers, mapped from sysfs.
struct Mapped(*mut u8);

impl Mapped {
    fn open(dir: &Path) -> Result<Mapped, String> {
        let f: File = OpenOptions::new().read(true).write(true).open(dir.join("resource0")).map_err(|e| e.to_string())?;
        // an I/O port resource (AC'97) cannot be mapped and ends here too
        if f.metadata().map_err(|e| e.to_string())?.len() < NEEDED as u64 {
            return Err("it has no HD Audio registers".into());
        }
        let p = unsafe { libc::mmap(std::ptr::null_mut(), 4096, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, f.as_raw_fd(), 0) };
        if p == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(Mapped(p.cast()))
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.0.cast(), 4096) };
    }
}

impl Regs for Mapped {
    fn r8(&self, at: usize) -> u8 {
        unsafe { self.0.add(at).read_volatile() }
    }
    fn r16(&self, at: usize) -> u16 {
        unsafe { self.0.add(at).cast::<u16>().read_volatile() }
    }
    fn r32(&self, at: usize) -> u32 {
        unsafe { self.0.add(at).cast::<u32>().read_volatile() }
    }
    fn w16(&self, at: usize, v: u16) {
        unsafe { self.0.add(at).cast::<u16>().write_volatile(v) }
    }
    fn w32(&self, at: usize, v: u32) {
        unsafe { self.0.add(at).cast::<u32>().write_volatile(v) }
    }
}

/// One controller: memory decoding is switched on for the question if it is off, and off again.
fn one(dir: &Path, end: Instant) -> Result<Vec<(u32, u32)>, String> {
    let config = OpenOptions::new().read(true).write(true).open(dir.join("config")).map_err(|e| e.to_string())?;
    let mut command = [0u8; 2];
    config.read_exact_at(&mut command, 4).map_err(|e| e.to_string())?;
    let off = command[0] & 2 == 0;
    if off {
        config.write_all_at(&[command[0] | 2, command[1]], 4).map_err(|e| e.to_string())?;
    }
    let answer = Mapped::open(dir).and_then(|r| ask(&r, end).map_err(String::from));
    if off {
        config.write_all_at(&command, 4).map_err(|e| e.to_string())?;
    }
    answer
}

/// Report lines for every HD Audio controller that no driver holds (one that has a driver is that driver's to talk to).
pub fn codecs(pci: &[Pci]) -> Vec<String> {
    let end = Instant::now() + BUDGET;
    pci.iter().filter(|d| is_hda(d) && d.driver.is_empty()).flat_map(|d| lines(&d.slot, one(&Path::new("/sys/bus/pci/devices").join(&d.slot), end))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// A controller with the codecs of `present`; address 0 to 14, `None` never answers.
    struct Fake {
        version: u8,
        gctl: Cell<u32>,
        statests: Cell<u32>,
        codecs: [Option<u32>; 15],
        ics: Cell<u16>,
        ic: Cell<u32>,
        ir: Cell<u32>,
        writes: RefCell<Vec<usize>>,
    }

    fn fake(running: bool, codecs: &[(usize, u32)]) -> Fake {
        let mut c = [None; 15];
        for &(a, id) in codecs {
            c[a] = Some(id);
        }
        let bits = codecs.iter().fold(0, |m, &(a, _)| m | 1 << a);
        Fake { version: 1, gctl: Cell::new(running as u32), statests: Cell::new(if running { bits } else { 0 }), codecs: c, ics: Cell::new(0), ic: Cell::new(0), ir: Cell::new(0), writes: RefCell::new(vec![]) }
    }

    impl Regs for Fake {
        fn r8(&self, at: usize) -> u8 {
            assert_eq!(at, VMAJ);
            self.version
        }
        fn r16(&self, at: usize) -> u16 {
            match at {
                STATESTS => self.statests.get() as u16,
                ICS => self.ics.get(),
                _ => panic!("read {at:#x}"),
            }
        }
        fn r32(&self, at: usize) -> u32 {
            match at {
                GCTL => self.gctl.get(),
                IR => self.ir.get(),
                _ => panic!("read {at:#x}"),
            }
        }
        fn w16(&self, at: usize, v: u16) {
            assert_eq!(at, ICS);
            self.writes.borrow_mut().push(at);
            if v & IRV != 0 {
                self.ics.set(self.ics.get() & !IRV);
            }
            if v & ICB != 0 {
                let address = (self.ic.get() >> 28) as usize;
                assert_eq!(self.ic.get() & 0x0fff_ffff, 0x000f_0000, "only the vendor id is asked for");
                match self.codecs[address] {
                    Some(id) if self.gctl.get() & CRST != 0 => {
                        self.ir.set(id);
                        self.ics.set(IRV);
                    }
                    // nobody answers: the controller stays busy
                    _ => self.ics.set(ICB),
                }
            }
        }
        fn w32(&self, at: usize, v: u32) {
            self.writes.borrow_mut().push(at);
            match at {
                IC => self.ic.set(v),
                GCTL => {
                    self.gctl.set(v);
                    let bits = (0..15).filter(|&a| self.codecs[a].is_some()).fold(0, |m, a| m | 1 << a);
                    self.statests.set(if v & CRST != 0 { bits } else { 0 });
                }
                _ => panic!("write {at:#x}"),
            }
        }
    }

    fn end() -> Instant {
        Instant::now() + BUDGET
    }

    #[test]
    fn reads_the_codecs_and_leaves_the_controller_as_found() {
        for running in [true, false] {
            let f = fake(running, &[(0, 0x10ec_1220), (2, 0x8086_280b)]);
            assert_eq!(ask(&f, end()), Ok(vec![(0, 0x10ec_1220), (2, 0x8086_280b)]));
            assert_eq!(f.gctl.get(), running as u32);
            assert_eq!(f.ics.get(), 0);
            assert_eq!(f.writes.borrow().contains(&GCTL), !running);
        }
    }

    #[test]
    fn nothing_there_takes_well_under_a_second() {
        for running in [true, false] {
            let t = Instant::now();
            assert_eq!(ask(&fake(running, &[]), end()), Ok(vec![]));
            assert!(t.elapsed() < Duration::from_millis(600), "{:?}", t.elapsed());
        }
        let mut dead = fake(true, &[]);
        dead.version = 0xff;
        assert!(ask(&dead, end()).is_err());
        assert!(dead.writes.borrow().is_empty());
    }

    /// By hand on a real PC, as root, after unbinding its sound driver: `-- --ignored --nocapture this_pc`.
    #[test]
    #[ignore]
    fn this_pc() {
        let t = Instant::now();
        let answer = codecs(&crate::report::collect(Path::new("/"), "").pci);
        println!("{answer:#?} in {:?}", t.elapsed());
    }

    #[test]
    fn says_what_it_found() {
        assert_eq!(lines("0000:00:1f.3", Ok(vec![(0, 0x10ec_0257)])), ["0000:00:1f.3 codec 0: Vendor Id: 0x10ec0257"]);
        assert_eq!(lines("x", Ok(vec![])), ["x: no codec answered"]);
        assert!(is_hda(&Pci { class: 0x040300, ..Default::default() }));
        assert!(is_hda(&Pci { vendor: 0x8086, class: 0x040100, ..Default::default() }));
        assert!(!is_hda(&Pci { vendor: 0x1022, class: 0x048000, ..Default::default() }));
    }
}
