//! Divisions of the kernel whose divisor can be 0 while it runs.
//!
//! Apple ships this kernel for arm64 machines first, where a division by zero answers 0 and goes on. On x86 the same
//! line of C is a divide error, and a divide error in the kernel is a panic. Each entry replaces the `div` by a call to
//! a few bytes in the padding behind __TEXT that look at the divisor first.

use crate::macho::KBASE;

pub struct GuardedDiv {
    /// physical address of the `div`
    pub site: u64,
    /// the `div`; replaced by a call and `nop`s, so 5 bytes or more
    pub expect: &'static [u8],
    pub cave: u64,
    pub code: &'static [u8],
    pub why: &'static str,
}

/// `_tcp_prr_update` + 0xb2: proportional rate reduction (RFC 6937, section 3) sends
/// `CEIL(prr_delivered * ssthresh / RecoverFS) - prr_out` in answer to an acknowledgement as long as more than ssthresh
/// is in flight. RecoverFS is `snd_nxt - snd_una` when the recovery starts. After a retransmission timeout snd_nxt is
/// back at the segment sent again, and an acknowledgement of just that much makes it 0 with data still in flight.
///
/// With RecoverFS 0 the first term becomes prr_out: nothing more is sent on this acknowledgement. The arm64 kernel gets
/// the same window from its 0 (1 byte, rounded down to whole segments) while prr_out is 0, but a negative count, and with it
/// a window of up to 4 GB, once it isn't. The connection can't stand still: what is in flight only shrinks, and at
/// ssthresh or below the function takes its other branch, which doesn't divide by RecoverFS.
pub const GUARDED_DIVS: &[GuardedDiv] = &[GuardedDiv {
    site: 0x6c_7702,
    expect: &[0xf7, 0xb3, 0x70, 0x05, 0x00, 0x00], // div dword [rbx + 0x570]; edx is 0 here
    cave: 0xc4_d140,
    code: &[
        0x83, 0xbb, 0x70, 0x05, 0x00, 0x00, 0x00, // cmp dword [rbx + 0x570], 0
        0x74, 0x07, // je to the mov
        0xf7, 0xb3, 0x70, 0x05, 0x00, 0x00, // div dword [rbx + 0x570]
        0xc3, // ret
        0x8b, 0x83, 0x6c, 0x05, 0x00, 0x00, // mov eax, [rbx + 0x56c]: prr_out, remainder 0
        0xc3, // ret
    ],
    why: "tcp loss recovery: a division by the bytes in flight, which can be 0, no longer stops the kernel",
}];

impl GuardedDiv {
    /// What stands at the site instead: call the cave, then `nop`s up to the next instruction.
    fn call(&self, at: usize) -> u8 {
        let r = (self.cave.wrapping_sub(self.site + 5) as u32).to_le_bytes();
        match at {
            0 => 0xe8,
            1..=4 => r[at - 1],
            _ => 0x90,
        }
    }

    pub fn site_va(&self) -> u64 {
        KBASE + self.site
    }

    /// Writes both, if the site and the cave hold what they should. No allocation: runs after exit_boot_services.
    pub fn install(&self, site_mem: &mut [u8], cave_mem: &mut [u8]) -> bool {
        if site_mem != self.expect || site_mem.len() < 5 || cave_mem.len() != self.code.len() || cave_mem.iter().any(|&b| b != 0) {
            return false;
        }
        cave_mem.copy_from_slice(self.code);
        for (i, b) in site_mem.iter_mut().enumerate() {
            *b = self.call(i);
        }
        true
    }
}
