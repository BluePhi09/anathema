//! The loader's measurement of the TSC speed, on a simulated PC whose waits last too long and which stands still at bad moments.
use anathema_xboot::clock::{largest_group, measure, pm_timer_port, stated, By, Speed, Stated, Timers};

const PM_HZ: u128 = 3_579_545;

/// Time goes on by what is done with it, in ns.
struct Pc {
    now: u64,
    tsc_hz: u64,
    /// The PM timer counts time minus this: a VM's stands still with the VM, the TSC does not.
    pm_lost: u64,
    pm_bits: u32,
    pm_hz: u128,
    pm: Pm,
    /// The nth wait lasts so many per cent longer.
    over: fn(usize) -> u64,
    waits: usize,
    /// So long a pause after the nth read of the PM timer, before the TSC is read again.
    pause: fn(usize) -> u64,
    reads: usize,
    /// The VM stands still for .1 ns at the end of the nth wait, the PM timer with it.
    stopped: fn(usize) -> u64,
}

enum Pm {
    Runs,
    Absent,
    Dead(u32),
}

const TSC: u64 = 3_600_000_000;

fn pc() -> Pc {
    Pc {
        now: 1_000_000_007, tsc_hz: TSC, pm_lost: 0, pm_bits: 24, pm_hz: PM_HZ, pm: Pm::Runs, over: |_| 0, waits: 0,
        pause: |_| 0, reads: 0, stopped: |_| 0,
    }
}

impl Timers for Pc {
    fn tsc(&mut self) -> u64 {
        self.now += 10;
        (self.now as u128 * self.tsc_hz as u128 / 1_000_000_000) as u64
    }
    fn pm(&mut self) -> Option<u32> {
        self.now += 700;
        let v = ((self.now - self.pm_lost) as u128 * self.pm_hz / 1_000_000_000) as u64 & ((1 << self.pm_bits) - 1);
        self.now += 700 + (self.pause)(self.reads);
        self.reads += 1;
        match self.pm {
            Pm::Runs => Some(v as u32),
            Pm::Absent => None,
            Pm::Dead(v) => Some(v),
        }
    }
    fn stall(&mut self, us: u64) {
        self.now += us * 1000 * (100 + (self.over)(self.waits)) / 100;
        let s = (self.stopped)(self.waits);
        self.now += s;
        self.pm_lost += s;
        self.waits += 1;
    }
}

#[track_caller]
fn right(s: Speed, tsc_hz: u64) {
    let off = s.ticks.abs_diff(tsc_hz / 10) as f64 / (tsc_hz / 10) as f64;
    assert!(off < 50e-6, "{s:?}: off by {off:.6}");
}

#[test]
fn waits_that_last_too_long_do_not_matter() {
    for bits in [24, 32] {
        for over in [|_| 0, |_| 12, |_| 17, |_| 50, |n| [0, 12, 17, 50, 400][n % 5]] as [fn(usize) -> u64; 5] {
            let mut p = Pc { over, pm_bits: bits, ..pc() };
            let s = measure(&mut p, None);
            right(s, TSC);
            assert_eq!((s.by, s.agreed, s.windows), (By::PmTimer, 5, 5));
        }
    }
}

#[test]
fn takes_no_longer_than_before_on_a_healthy_pc() {
    let mut p = pc();
    measure(&mut p, None);
    assert!(p.now - pc().now < 101_000_000);
}

#[test]
fn every_start_of_a_24_bit_timer() {
    for ms in (0..5000).step_by(7) {
        right(measure(&mut Pc { now: ms * 1_000_000 + 1, ..pc() }, None), TSC);
    }
}

#[test]
fn a_firmware_pause_between_the_two_reads() {
    // System management mode takes 3 ms, right after the timer was read: once, in every third read, in most looks whole
    right(measure(&mut Pc { pause: |n| if n == 5 { 3_000_000 } else { 0 }, ..pc() }, None), TSC);
    right(measure(&mut Pc { pause: |n| if n % 3 == 0 { 3_000_000 } else { 0 }, ..pc() }, None), TSC);
    right(measure(&mut Pc { pause: |n| if (5..10).contains(&n) { 3_000_000 + n as u64 * 100_000 } else { 0 }, ..pc() }, None), TSC);
    // longer than a 24 bit timer takes round
    right(measure(&mut Pc { over: |n| if n == 2 { 25_000 } else { 0 }, ..pc() }, None), TSC);
}

#[test]
fn a_vm_that_is_stopped_now_and_then() {
    // 12 ms of every 100, as radeon-faults did it; then in two of five windows; then in most of the first ten
    right(measure(&mut Pc { stopped: |n| if n % 5 == 1 { 12_000_000 } else { 0 }, ..pc() }, None), TSC);
    let s = measure(&mut Pc { stopped: |n| if n % 5 < 2 { 9_000_000 + n as u64 * 100_000 } else { 0 }, ..pc() }, None);
    right(s, TSC);
    assert_eq!((s.agreed, s.windows), (3, 5));
    let s = measure(&mut Pc { stopped: |n| if n < 8 { 5_000_000 + n as u64 * 100_000 } else { 0 }, ..pc() }, None);
    right(s, TSC);
    assert!(s.windows > 10);
}

#[test]
fn no_pm_timer_or_a_dead_one() {
    for pm in [|| Pm::Absent, || Pm::Dead(0), || Pm::Dead(u32::MAX), || Pm::Dead(1234)] {
        // the shortest waits count
        let s = measure(&mut Pc { pm: pm(), over: |n| [17, 0, 12, 0, 0][n % 5], ..pc() }, None);
        right(s, TSC);
        assert_eq!(s.by, By::Stall);
        // the processor knows its own speed: 24 MHz x 300 / 2
        let own = stated(false, (2, 300, 24_000_000), 3600);
        assert_eq!(own, Some(Stated { ticks: TSC / 10, exact: true }));
        let s = measure(&mut Pc { pm: pm(), over: |_| 17, ..pc() }, own);
        right(s, TSC);
        assert_eq!(s.by, By::Cpuid);
        // the rounded speed on the box only where the wait is far from it
        let box_ = stated(false, (0, 0, 0), 3600);
        assert_eq!(measure(&mut Pc { pm: pm(), over: |_| 17, ..pc() }, box_).by, By::Cpuid);
        let s = measure(&mut Pc { pm: pm(), tsc_hz: 3_609_000_000, ..pc() }, box_);
        assert_eq!(s.by, By::Stall);
        right(s, 3_609_000_000);
    }
}

#[test]
fn the_measurement_wins_over_what_the_processor_states() {
    // base clock raised by 5 %: looked at longer, then believed
    let s = measure(&mut Pc { tsc_hz: 3_780_000_000, ..pc() }, stated(false, (2, 300, 24_000_000), 3600));
    right(s, 3_780_000_000);
    assert_eq!((s.by, s.windows), (By::PmTimer, 25));
    // no two windows agree: then the processor's own number
    let s = measure(&mut Pc { stopped: |n| (n as u64 + 1) * 400_000, ..pc() }, stated(false, (2, 300, 24_000_000), 3600));
    assert_eq!((s.by, s.ticks), (By::Cpuid, TSC / 10));
}

#[test]
fn what_the_processor_states() {
    assert_eq!(stated(true, (2, 300, 24_000_000), 3600), None); // a VM gets the host's numbers
    assert_eq!(stated(false, (0, 0, 0), 0), None); // AMD Zen, Haswell
    assert_eq!(stated(false, (2, 300, 0), 3600), Some(Stated { ticks: 360_000_000, exact: false })); // Skylake states no crystal
    assert_eq!(stated(false, (1, 1, 1000), 0), None);
}

#[test]
fn slow_and_fast_processors() {
    // Zen 5 Krackan 1996.251 MHz, a 1.1 GHz Celeron, 5.7 GHz
    for hz in [1_996_251_000, 1_094_400_000, 5_700_000_000] {
        right(measure(&mut Pc { tsc_hz: hz, over: |_| 17, ..pc() }, None), hz);
    }
}

#[test]
fn groups() {
    assert_eq!(largest_group(&[]), None);
    assert_eq!(largest_group(&[1000, 2000]), Some((1000, 1)));
    assert_eq!(largest_group(&[5000, 2001, 4000, 2000, 5001]), Some((2000, 2)));
    assert_eq!(largest_group(&[5000, 2001, 5004, 2000, 5001]), Some((5000, 3)));
}

#[test]
fn port_of_the_pm_timer() {
    let mut fadt = vec![0u8; 244];
    assert_eq!(pm_timer_port(&fadt), None);
    assert_eq!(pm_timer_port(&fadt[..70]), None);
    fadt[212..214].copy_from_slice(&0x1808u16.to_le_bytes());
    assert_eq!(pm_timer_port(&fadt), None); // in memory, not I/O space
    fadt[208] = 1;
    assert_eq!(pm_timer_port(&fadt), Some(0x1808));
    assert_eq!(pm_timer_port(&fadt[..116]), None);
    fadt[76..78].copy_from_slice(&0x608u16.to_le_bytes());
    assert_eq!(pm_timer_port(&fadt), Some(0x608));
    assert_eq!(pm_timer_port(&fadt[..116]), Some(0x608));
}
