//! anathema-mkkext's output goes through `link` like an Apple kext: hand-made objects (no clang needed) with each
//! relocation kind, linked into a collection, checked at the final addresses.
mod support;

use anathema_kc::kext_object::mkkext;
use anathema_kc::macho::Macho;
use anathema_kc::{link, Config};
use std::fs;
use support::*;

const BASE: u64 = 0xffff_ff80_0200_0000;
const KFN: u64 = 0xffff_ff80_0010_0000;
const KDATA: u64 = 0xffff_ff80_0020_0000;

struct Sec {
    seg: &'static str,
    name: &'static str,
    data: Vec<u8>,
    flags: u32,
    /// (offset, symbolnum, extern, type, length, pcrel)
    relocs: Vec<(u32, u32, bool, u32, u32, bool)>,
}

/// An x86_64 MH_OBJECT with the sections laid out back to back from address 0 and the given symbols
/// (name, n_type, n_sect, value).
fn object(sects: &[Sec], syms: &[(&str, u8, u8, u64)]) -> Vec<u8> {
    let hdr = 32 + 72 + 80 * sects.len() + 24;
    let mut addrs = Vec::new();
    let mut a = 0u64;
    for s in sects {
        addrs.push(a);
        a += s.data.len() as u64;
    }
    let data_off = hdr as u64;
    let mut reloff = data_off + a;
    let mut cmds = Vec::new();
    let p32 = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
    let p64 = |b: &mut Vec<u8>, v: u64| b.extend_from_slice(&v.to_le_bytes());
    let n16 = |b: &mut Vec<u8>, s: &str| {
        let mut n = [0u8; 16];
        n[..s.len()].copy_from_slice(s.as_bytes());
        b.extend_from_slice(&n);
    };
    p32(&mut cmds, 0x19);
    p32(&mut cmds, 72 + 80 * sects.len() as u32);
    n16(&mut cmds, "");
    p64(&mut cmds, 0);
    p64(&mut cmds, a);
    p64(&mut cmds, data_off);
    p64(&mut cmds, a);
    for v in [7, 7, sects.len() as u32, 0] {
        p32(&mut cmds, v);
    }
    let mut relocs = Vec::new();
    for (s, addr) in sects.iter().zip(&addrs) {
        n16(&mut cmds, s.name);
        n16(&mut cmds, s.seg);
        p64(&mut cmds, *addr);
        p64(&mut cmds, s.data.len() as u64);
        for v in [(data_off + addr) as u32, 3, if s.relocs.is_empty() { 0 } else { reloff as u32 }, s.relocs.len() as u32, s.flags, 0, 0, 0] {
            p32(&mut cmds, v);
        }
        for &(off, sym, ext, ty, len, pcrel) in &s.relocs {
            p32(&mut relocs, off);
            p32(&mut relocs, sym | (pcrel as u32) << 24 | len << 25 | (ext as u32) << 27 | ty << 28);
        }
        reloff += 8 * s.relocs.len() as u64;
    }
    let symoff = reloff;
    let mut strtab = vec![0u8];
    let mut nlist = Vec::new();
    for (n, t, sect, v) in syms {
        p32(&mut nlist, strtab.len() as u32);
        nlist.extend_from_slice(&[*t, *sect, 0, 0]);
        p64(&mut nlist, *v);
        strtab.extend_from_slice(n.as_bytes());
        strtab.push(0);
    }
    for v in [2, 24, symoff as u32, syms.len() as u32, (symoff + nlist.len() as u64) as u32, strtab.len() as u32] {
        p32(&mut cmds, v);
    }
    let mut out = Vec::new();
    for v in [0xfeed_facf, CPU_X86_64, 3, 1, 2, cmds.len() as u32, 0, 0] {
        p32(&mut out, v);
    }
    out.extend_from_slice(&cmds);
    assert_eq!(out.len(), hdr);
    for s in sects {
        out.extend_from_slice(&s.data);
    }
    out.extend_from_slice(&relocs);
    out.extend_from_slice(&nlist);
    out.extend_from_slice(&strtab);
    out
}

fn rd32(b: &[u8], o: usize) -> i32 {
    i32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn rd64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

#[test]
fn every_relocation_kind_lands_at_its_final_address() {
    // __text (16 bytes at 0): call _kernel_fn @1; lea _own_data(%rip) @8 (SIGNED to a symbol); mov _kernel_data@GOTPCREL @12
    // __data (32 bytes at 16): ptr _kernel_data @0 (+0x10 addend), ptr _own_fn @8, ptr section-relative to __text+4 @16,
    // kmod_info stand-in @24 (named _kmod_info so link finds it)
    let mut text = vec![0u8; 16];
    text[0] = 0xe8;
    let mut data = vec![0u8; 32 + 200];
    data[..8].copy_from_slice(&0x10u64.to_le_bytes());
    data[16..24].copy_from_slice(&4u64.to_le_bytes());
    let syms = [
        ("_own_fn", 0x0f, 1, 0),
        ("_own_data", 0x0f, 2, 16 + 8),
        ("_kmod_info", 0x0f, 2, 16 + 24),
        ("_kernel_fn", 0x01, 0, 0),
        ("_kernel_data", 0x01, 0, 0),
    ];
    let obj = object(
        &[
            Sec { seg: "__TEXT", name: "__text", data: text, flags: 0x8000_0400, relocs: vec![(1, 3, true, 2, 2, true), (8, 1, true, 1, 2, true), (12, 4, true, 3, 2, true)] },
            Sec { seg: "__DATA", name: "__data", data, flags: 0, relocs: vec![(0, 4, true, 0, 3, false), (8, 0, true, 0, 3, false), (16, 1, false, 0, 3, false)] },
        ],
        &syms,
    );
    let kext = mkkext(vec![obj]).unwrap();
    let m = Macho::parse(kext.clone()).unwrap();
    assert_eq!(u32::from_le_bytes(kext[12..16].try_into().unwrap()), 0xb, "MH_KEXT_BUNDLE");
    let text_at = m.sects.iter().find(|s| s.name == "__text").unwrap().addr;
    let data_at = m.sects.iter().find(|s| s.name == "__data").unwrap().addr;
    let got_at = m.sects.iter().find(|s| s.name == "__got").unwrap().addr;
    assert!(m.exports().unwrap().iter().any(|(n, v)| n == "_own_data" && *v == data_at + 8));

    let dir = tempdir();
    let k = build_kext(&KextSpec { exports: vec![("_kernel_fn", KFN), ("_kernel_data", KDATA)], ..Default::default() });
    fs::write(dir.join("kernel"), k).unwrap();
    let kd = dir.join("ext/Hello.kext/Contents");
    fs::create_dir_all(kd.join("MacOS")).unwrap();
    fs::write(kd.join("MacOS/Hello"), &kext).unwrap();
    fs::write(
        kd.join("Info.plist"),
        "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>CFBundleIdentifier</key><string>com.test.hello</string><key>CFBundleExecutable</key><string>Hello</string></dict></plist>",
    )
    .unwrap();
    let out = link(&Config { kernel: dir.join("kernel"), ext: vec![dir.join("ext")], base: BASE, roots: vec!["com.test.hello".into()], ..Default::default() }).unwrap();
    assert!(!out.report.to_string().contains("UNRESOLVED"), "{}", out.report);
    let img = &out.xkc[64..];
    let at = |o: u64| o as usize;
    // call: target - (site + 4)
    assert_eq!(rd32(img, at(text_at + 1)) as i64, KFN as i64 - (BASE + text_at + 5) as i64);
    // lea own data: pc-relative inside the kext, unchanged by the load address
    assert_eq!(rd32(img, at(text_at + 8)) as i64, (data_at + 8) as i64 - (text_at + 12) as i64);
    // GOT load: points at the slot, the slot holds the kernel's address
    assert_eq!(rd32(img, at(text_at + 12)) as i64, got_at as i64 - (text_at + 16) as i64);
    assert_eq!(rd64(img, at(got_at)), KDATA);
    assert_eq!(rd64(img, at(data_at)), KDATA + 0x10);
    assert_eq!(rd64(img, at(data_at + 8)), BASE + text_at);
    assert_eq!(rd64(img, at(data_at + 16)), BASE + text_at + 4);
}

#[test]
fn a_pc_relative_reference_to_another_kexts_data_is_refused() {
    let syms = [("_kernel_data", 0x01, 0, 0)];
    let obj = object(&[Sec { seg: "__TEXT", name: "__text", data: vec![0; 8], flags: 0, relocs: vec![(3, 0, true, 1, 2, true)] }], &syms);
    let e = mkkext(vec![obj]).unwrap_err().to_string();
    assert!(e.contains("_kernel_data"), "{e}");
}

#[test]
fn objects_resolve_each_others_symbols_and_unwind_tables_are_dropped() {
    let a = object(
        &[
            Sec { seg: "__TEXT", name: "__text", data: vec![0xe8, 0, 0, 0, 0], flags: 0, relocs: vec![(1, 0, true, 2, 2, true)] },
            Sec { seg: "__LD", name: "__compact_unwind", data: vec![0; 8], flags: 0, relocs: vec![(0, 0, true, 0, 3, false)] },
            Sec { seg: ".llvmbc", name: "e", data: vec![0x42; 8], flags: 0, relocs: vec![] },
        ],
        &[("_b_fn", 0x01, 0, 0)],
    );
    let b = object(&[Sec { seg: "__TEXT", name: "__text", data: vec![0xc3], flags: 0, relocs: vec![] }], &[("_b_fn", 0x0f, 1, 0)]);
    let kext = mkkext(vec![a, b]).unwrap();
    let m = Macho::parse(kext.clone()).unwrap();
    assert!(m.sects.iter().all(|s| s.seg != "__LD" && s.seg != ".llvmbc"));
    let text = m.sects.iter().find(|s| s.name == "__text").unwrap().addr;
    let b_fn = m.exports().unwrap().into_iter().find(|(n, _)| n == "_b_fn").unwrap().1;
    assert_eq!(rd32(&kext, text as usize + 1) as i64, b_fn as i64 - (text + 5) as i64);
    assert_eq!(m.dysymtab.unwrap()[15], 0, "no external relocations left");
}

#[test]
fn a_difference_of_two_own_addresses_is_position_independent() {
    // __text (8 bytes at 0) holds _target at 4; __const (16 bytes at 8, another segment, so the distance changes)
    // is a table of offsets from _table, as Rust's relative lookup tables are: .long _target - _table (extern
    // pair), the same against a section-relative SUBTRACTOR (the object stores minus the table's old address),
    // then a 64-bit pair with addend 2
    let mut table = vec![0u8; 16];
    table[4..8].copy_from_slice(&(-8i32).to_le_bytes());
    table[8..16].copy_from_slice(&2u64.to_le_bytes());
    let syms = [("_target", 0x0e, 1, 4), ("_table", 0x0e, 2, 8)];
    let pair = |at: u32, sub: (u32, bool)| [(at, sub.0, sub.1, 5, 2, false), (at, 0, true, 0, 2, false)];
    let mut relocs: Vec<_> = pair(0, (1, true)).into_iter().chain(pair(4, (2, false))).collect();
    relocs.extend([(8, 1, true, 5, 3, false), (8, 0, true, 0, 3, false)]);
    let obj = object(
        &[
            Sec { seg: "__TEXT", name: "__text", data: vec![0x90; 8], flags: 0, relocs: vec![] },
            Sec { seg: "__DATA", name: "__const", data: table, flags: 0, relocs },
        ],
        &syms,
    );
    let kext = mkkext(vec![obj]).unwrap();
    let m = Macho::parse(kext.clone()).unwrap();
    let text = m.sects.iter().find(|s| s.name == "__text").unwrap().addr;
    let table = m.sects.iter().find(|s| s.name == "__const").unwrap().addr;
    let want = (text + 4) as i64 - table as i64;
    assert_ne!(want, 4 - 8, "the layout moves the sections apart");
    assert_eq!(rd32(&kext, table as usize) as i64, want);
    assert_eq!(rd32(&kext, table as usize + 4) as i64, want);
    assert_eq!(rd64(&kext, table as usize + 8) as i64, want + 2);
    assert_eq!(m.dysymtab.unwrap()[17], 0, "no local relocations for differences");
}

#[test]
fn a_subtractor_without_its_unsigned_is_refused() {
    let obj = object(
        &[Sec { seg: "__TEXT", name: "__const", data: vec![0; 4], flags: 0, relocs: vec![(0, 0, true, 5, 2, false)] }],
        &[("_table", 0x0e, 1, 0)],
    );
    assert!(mkkext(vec![obj]).unwrap_err().to_string().contains("SUBTRACTOR"));
}

fn tempdir() -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("anathema-mkkext-{}-{:?}", std::process::id(), std::thread::current().id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}
