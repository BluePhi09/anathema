//! The kernel's page of shared data (commpage) stays writable while its address is made public.
//!
//! `commpage_populate` allocates the page, asks for `vm_protect(READ | WRITE)`, stores the page's address in `commPagePtr32`
//! or `commPagePtr64` and only then writes to it (osfmk/i386/commpage/commpage.c). `vm_map_protect` takes WRITE out of the
//! page table all the same and leaves it to the next write fault to put it back (osfmk/vm/vm_map.c). But as soon as the
//! address is stored, `thread_quantum_expire` writes the time to the page from the timer interrupt, where a page fault
//! can't be put right: "Kernel trap, type = 14=page fault" at `_thread_quantum_expire+0xe5` (32-bit page) or `+0x106`
//! (64-bit page), CR2 = page + 0x80 (`_COMM_PAGE_APPROX_TIME`). It takes a thread's time slice that ends between the store
//! and the first write: an emulated processor, a VM on an overloaded host.
//!
//! The hook: `pmap_protect_options` called with READ by the function commpage_populate called gets READ | WRITE, which is what
//! commpage_populate asked for. The page still loses EXECUTE there; pmap_protect_options never adds a permission. (Writing
//! to the page there instead would fault while the kernel map is locked.) Once `commPagePtr64` is set, two instructions.

use crate::report::{checkpoint_site, moved_prologue, prologue_len};
use alloc::vec::Vec;

/// What `build` needs: the function hooked, the pointer stored last, then two functions and the ones behind them.
/// vm_map_protect has no symbol; it lies between the second pair.
pub const SYMBOLS: [&str; 6] = [
    "_pmap_protect_options",
    "_commPagePtr64",
    "_commpage_populate",
    "_commpage_update_active_cpus",
    "_vm_map_enter_mem_object_control",
    "_vm_map_remap",
];

/// The code for `at_pa` and the jump to it for `pmap_protect_options`, whose first 16 bytes are `first`. `pa`: where
/// SYMBOLS are. None if the first instructions can't be moved or the ranges make no sense.
/// All addresses are physical; only differences between them go into the code.
pub fn build(at_pa: u64, first: &[u8], pa: [u64; 6]) -> Option<(Vec<u8>, Vec<u8>)> {
    let [hooked, ptr64, populate, populate_end, protect, protect_end] = pa;
    let n = prologue_len(first)?;
    let len = |from: u64, to: u64| u32::try_from(to.checked_sub(from)?).ok().filter(|l| (1..0x1_0000).contains(l));
    let ranges = [(protect, len(protect, protect_end)?, [0x48, 0x03, 0x04, 0x24].as_slice()), // add rax, [rsp]
        (populate, len(populate, populate_end)?, &[0x48, 0x03, 0x45, 0x08])]; // add rax, [rbp + 8]: the caller's caller
    let mut c: Vec<u8> = Vec::new();
    let mut out: Vec<usize> = Vec::new(); // the short jumps to the moved instructions
    let rel = |next: usize, to: u64| ((to as i64 - (at_pa + next as u64) as i64) as i32).to_le_bytes();
    c.extend([0x48, 0x83, 0x3d]); // cmp qword [rip + commPagePtr64], 0
    c.extend(rel(8, ptr64));
    c.push(0);
    c.extend([0x75, 0]); // jne
    out.push(c.len());
    c.extend([0x83, 0xf9, 0x01, 0x75, 0]); // cmp ecx, READ; jne
    out.push(c.len());
    // the frame pointer is looked at only when the caller is known to be the kernel's own C code
    for (from, len, add) in ranges {
        c.extend([0x48, 0x8d, 0x05]); // lea rax, [rip + from]
        c.extend(rel(c.len() + 4, from));
        c.extend([0x48, 0xf7, 0xd8]); // neg rax
        c.extend(add);
        c.extend([0x48, 0x3d]); // cmp rax, len
        c.extend(len.to_le_bytes());
        c.extend([0x73, 0]); // jae
        out.push(c.len());
    }
    c.extend([0x83, 0xc9, 0x02]); // or ecx, WRITE
    let moved = c.len();
    for next in out {
        c[next - 1] = (moved - next) as u8;
    }
    c.extend(moved_prologue(at_pa + moved as u64, hooked, &first[..n]));
    Some((c, checkpoint_site(hooked, n, at_pa)))
}
