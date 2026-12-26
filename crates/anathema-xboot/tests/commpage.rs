//! The hook that keeps the kernel's shared page writable while its address becomes public (src/commpage.rs), run here on
//! stand-ins for the kernel's functions. The kernel itself: a VM held still for 40 ms right after the address is stored.
#![cfg(all(target_arch = "x86_64", target_os = "linux"))]
use anathema_xboot::commpage::build;

extern "C" {
    fn mmap(a: *mut u8, len: usize, prot: i32, flags: i32, fd: i32, off: i64) -> *mut u8;
}

/// push rbp; mov rbp, rsp; push rbx; push rax; pop rax; pop rbx; pop rbp; mov eax, ecx; ret: returns the protection asked for
const PMAP: [u8; 16] = [0x55, 0x48, 0x89, 0xe5, 0x53, 0x50, 0x58, 0x5b, 0x5d, 0x89, 0xc8, 0xc3, 0, 0, 0, 0];
const PMAP_AT: usize = 0x300;
const PTR64: usize = 0xf00;
const POPULATE: usize = 0x400;
const PROTECT: usize = 0x500;
const OTHER: usize = 0x600; // neither
const HOOK: usize = 0x800;

type Caller = extern "sysv64" fn(u64, u64, u64, u64) -> u32;

/// What pmap_protect_options gets for `prot` when `outer` calls `inner` and that calls it.
fn got(hooked: bool, outer: usize, inner: usize, ptr64: u64, prot: u64) -> u32 {
    let m = unsafe { mmap(core::ptr::null_mut(), 4096, 7, 0x22, -1, 0) };
    assert_ne!(m as isize, -1);
    let put = |at: usize, b: &[u8]| unsafe { core::ptr::copy_nonoverlapping(b.as_ptr(), m.add(at), b.len()) };
    // push rbp; mov rbp, rsp; call to; pop rbp; ret
    let calls = |at: usize, to: usize| {
        let mut c = vec![0x55, 0x48, 0x89, 0xe5, 0xe8];
        c.extend(((to as i64 - (at as i64 + 9)) as i32).to_le_bytes());
        c.extend([0x5d, 0xc3]);
        put(at, &c);
    };
    put(PMAP_AT, &PMAP);
    put(PTR64, &ptr64.to_le_bytes());
    calls(outer + 0x10, inner + 0x40);
    calls(inner + 0x40, PMAP_AT);
    if hooked {
        let (code, site) = build(HOOK as u64, &PMAP, PLACES).unwrap();
        put(HOOK, &code);
        put(PMAP_AT, &site);
    }
    let f = unsafe { core::mem::transmute::<*mut u8, Caller>(m.add(outer + 0x10)) };
    f(1, 2, 3, prot)
}

const PLACES: [u64; 6] =
    [PMAP_AT as u64, PTR64 as u64, POPULATE as u64, POPULATE as u64 + 0x100, PROTECT as u64, PROTECT as u64 + 0x100];
const READ: u64 = 1;
const RW: u64 = 3;
const RX: u64 = 5;

#[test]
fn only_the_shared_page_stays_writable_and_only_until_its_address_is_known() {
    assert_eq!(got(false, POPULATE, PROTECT, 0, READ), 1);
    assert_eq!(got(true, POPULATE, PROTECT, 0, READ), 3);
    // everything else as asked: the pointer set, another caller, another caller's caller, other protections
    assert_eq!(got(true, POPULATE, PROTECT, 0xffff_ff80_0000_0000, READ), 1);
    assert_eq!(got(true, POPULATE, OTHER, 0, READ), 1);
    assert_eq!(got(true, OTHER, PROTECT, 0, READ), 1);
    for prot in [0, RW, RX] {
        assert_eq!(got(true, POPULATE, PROTECT, 0, prot) as u64, prot);
    }
}

#[test]
fn unknown_first_instructions_or_a_strange_range_mean_no_hook() {
    assert!(build(HOOK as u64, &[0x0f, 0x0b, 0, 0, 0, 0, 0, 0], PLACES).is_none());
    for (i, v) in [(3, 0x300), (3, POPULATE as u64), (5, 0x2_0000)] {
        let mut p = PLACES;
        p[i] = v;
        assert!(build(HOOK as u64, &PMAP, p).is_none());
    }
}
