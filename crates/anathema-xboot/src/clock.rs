//! How fast the processor's time stamp counter runs. The loader has to know: macOS takes all of its time from that
//! counter and never checks the number it was given.
//!
//! The firmware's Stall only promises to wait at least so long. On a busy host, or when the firmware stops the processor
//! for work of its own, 100 ms became 112 or 117, and macOS's clock ran slow by as much. So the elapsed time is read
//! from the ACPI PM timer (3.579545 MHz on every PC), however long the wait was. Both counters go on through a pause,
//! so a pause does no harm unless it falls between reading the one and the other. Several short windows are measured and most of
//! them have to agree; one that was disturbed stands alone.

use alloc::vec::Vec;

const PM_100MS: u64 = 357_955; // of 3.579545 MHz
const ROUND: usize = 5;
const MOST: usize = 5 * ROUND;

/// What is measured with; the host tests put a simulated PC here.
pub trait Timers {
    fn tsc(&mut self) -> u64;
    /// The PM timer, None without one.
    fn pm(&mut self) -> Option<u32>;
    /// The firmware's wait.
    fn stall(&mut self, us: u64);
}

/// The TSC speed the processor states (cpuid leaf 0x15 or 0x16), in ticks per 100 ms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stated {
    pub ticks: u64,
    /// From the crystal and its ratio. Leaf 0x16 is the speed on the box, rounded to 100 MHz.
    pub exact: bool,
}

/// `leaf15` is EAX, EBX, ECX, `leaf16` EAX, both 0 where the processor has no such leaf. None under a hypervisor, which
/// may pass the host's numbers on and run the counter at another speed.
pub fn stated(hypervisor: bool, leaf15: (u32, u32, u32), leaf16: u32) -> Option<Stated> {
    let (den, num, crystal) = leaf15;
    let s = if den != 0 && num != 0 && crystal != 0 {
        Stated { ticks: crystal as u64 * num as u64 / den as u64 / 10, exact: true }
    } else {
        Stated { ticks: (leaf16 & 0xffff) as u64 * 100_000, exact: false }
    };
    (!hypervisor && plausible(s.ticks)).then_some(s)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum By {
    PmTimer,
    Cpuid,
    /// The firmware's wait alone.
    Stall,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speed {
    /// TSC ticks in 100 ms.
    pub ticks: u64,
    pub by: By,
    /// How many windows agreed, and how many were measured.
    pub agreed: usize,
    pub windows: usize,
    /// Ticks in 100 ms if the firmware's shortest wait had been as long as it was asked to be.
    pub stall: u64,
}

fn plausible(ticks_100ms: u64) -> bool {
    (50_000_000..=1_000_000_000).contains(&ticks_100ms) // 0.5 to 10 GHz
}

fn near(a: u64, b: u64, part: u64) -> bool {
    a.abs_diff(b) <= b / part
}

/// The largest group of values within 0.1 % of its lowest, as (lowest, how many). Of two equally large ones the lower:
/// a PM timer that stood still for a while with its VM makes a speed too high, nothing makes it too low.
pub fn largest_group(values: &[u64]) -> Option<(u64, usize)> {
    let mut v = values.to_vec();
    v.sort_unstable();
    let size = |i: usize| v[i..].iter().take_while(|x| near(**x, v[i], 1000)).count();
    (0..v.len()).map(|i| (v[i], size(i))).rev().max_by_key(|g| g.1)
}

/// The PM timer's port in the FADT: the old field, or the extended one where only that is filled (I/O space).
pub fn pm_timer_port(fadt: &[u8]) -> Option<u16> {
    let old = u32::from_le_bytes(fadt.get(76..80)?.try_into().ok()?) as u64;
    let extended = || {
        let gas = fadt.get(208..220).filter(|g| g[0] == 1)?;
        Some(u64::from_le_bytes(gas[4..].try_into().ok()?))
    };
    let port = if old != 0 { old } else { extended()? };
    u16::try_from(port).ok().filter(|&p| p != 0)
}

/// Both counters at one moment: the quickest of five tries, as something may stop the processor between the two.
fn look(t: &mut impl Timers) -> (u64, Option<u32>) {
    let mut best = (u64::MAX, 0, None);
    for _ in 0..5 {
        let a = t.tsc();
        let pm = t.pm();
        let took = t.tsc().wrapping_sub(a);
        if took < best.0 {
            best = (took, a.wrapping_add(took / 2), pm);
        }
    }
    (best.1, best.2)
}

/// Measures the speed: 100 ms where all goes well, half a second where the windows do not agree. Without a PM timer that
/// runs: 300 ms, at most 2.5 s.
pub fn measure(t: &mut impl Timers, stated: Option<Stated>) -> Speed {
    let far = |ticks: u64| stated.is_some_and(|s| !near(ticks, s.ticks, 50));
    let mut spans: Vec<(u64, u64)> = Vec::new(); // tsc and pm ticks of each window
    let mut stalls: Vec<u64> = Vec::new();
    let mut last = look(t);
    let mut windows = 0;
    while last.1.is_some() && windows < MOST {
        t.stall(20_000);
        let now = look(t);
        windows += 1;
        let tsc = now.0.wrapping_sub(last.0);
        // some have 24 bits, so only those count: they wrap after 4.7 s
        let pm = now.1.zip(last.1).map_or(0, |(b, a)| b.wrapping_sub(a) & 0xff_ffff) as u64;
        last = now;
        stalls.push(tsc.saturating_mul(5));
        if pm == 0 && spans.is_empty() {
            break; // there is none behind the port, or the firmware stopped it
        }
        let ticks = tsc.saturating_mul(PM_100MS) / pm.max(1);
        if pm >= PM_100MS / 20 && plausible(ticks) {
            spans.push((tsc, pm));
        }
        if windows % ROUND != 0 {
            continue;
        }
        let rates: Vec<u64> = spans.iter().map(|s| s.0 * PM_100MS / s.1).collect();
        let Some((low, agreed)) = largest_group(&rates) else { continue };
        // a speed the processor does not state (an overclocked base clock) has to hold to the end
        if agreed * 2 > windows && (!far(low) || windows == MOST) {
            let of = |f: fn(&(u64, u64)) -> u64| -> u64 {
                spans.iter().zip(&rates).filter(|(_, r)| **r >= low && near(**r, low, 1000)).map(|(s, _)| f(s)).sum()
            };
            let ticks = (of(|s| s.0) as u128 * PM_100MS as u128 / of(|s| s.1) as u128) as u64;
            return Speed { ticks, by: By::PmTimer, agreed, windows, stall: lowest(&stalls) };
        }
    }
    if let Some((low, agreed)) = largest_group(&spans.iter().map(|s| s.0 * PM_100MS / s.1).collect::<Vec<_>>()) {
        let stall = lowest(&stalls);
        return match stated {
            Some(s) if far(low) || s.exact => Speed { ticks: s.ticks, by: By::Cpuid, agreed, windows, stall },
            _ => Speed { ticks: low, by: By::PmTimer, agreed, windows, stall },
        };
    }
    // no PM timer: a wait is never too short, so the shortest is the best, once three are about as short
    stalls.clear();
    let mut close = 0;
    while stalls.len() < MOST && close < 3 {
        let a = t.tsc();
        t.stall(100_000);
        stalls.push(t.tsc().wrapping_sub(a));
        close = stalls.iter().filter(|s| near(**s, lowest(&stalls), 1000)).count();
    }
    let stall = lowest(&stalls);
    match stated {
        Some(s) if s.exact || far(stall) => Speed { ticks: s.ticks, by: By::Cpuid, agreed: close, windows: stalls.len(), stall },
        _ => Speed { ticks: stall, by: By::Stall, agreed: close, windows: stalls.len(), stall },
    }
}

fn lowest(v: &[u64]) -> u64 {
    v.iter().copied().min().unwrap_or(0)
}
