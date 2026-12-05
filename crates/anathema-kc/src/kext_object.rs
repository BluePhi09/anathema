//! Turns relocatable x86_64 objects (`clang -c`) into an `MH_KEXT_BUNDLE` with the relocation records Apple's
//! `ld -kext` writes: 64-bit pointers and calls into other kexts or the kernel as external relocations,
//! pointers into the kext itself as local relocations. That is all `link` (and kcbuild.py) read, so a kext built
//! on Linux goes through the collection linker like one of Apple's.
//!
//! What the objects may contain: `UNSIGNED` 64-bit pointers, `BRANCH` calls, `SIGNED*` references to the kext's
//! own symbols, `GOT`/`GOT_LOAD` to anything (a `__DATA,__got` slot is made per target), and `SUBTRACTOR` +
//! `UNSIGNED` pairs between two of the kext's own addresses (Rust's relative lookup tables). Unwind and debug
//! sections and embedded LLVM bitcode are dropped.

use anyhow::{anyhow, bail, Context, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const MH_MAGIC_64: u32 = 0xfeed_facf;
const MH_OBJECT: u32 = 0x1;
const MH_KEXT_BUNDLE: u32 = 0xb;
const CPU_X86_64: u32 = 0x0100_0007;
const LC_SEGMENT_64: u32 = 0x19;
const LC_SYMTAB: u32 = 0x2;
const LC_DYSYMTAB: u32 = 0xb;
const SEG_ALIGN: u64 = 0x1000;

const N_EXT: u8 = 0x01;
const N_PEXT: u8 = 0x10;
const N_TYPE: u8 = 0x0e;
const N_SECT: u8 = 0x0e;
const N_UNDF: u8 = 0x00;
const N_STAB: u8 = 0xe0;

const SECTION_TYPE: u32 = 0xff;
const S_ZEROFILL: u32 = 0x1;
const S_GB_ZEROFILL: u32 = 0xc;
const S_ATTR_DEBUG: u32 = 0x0200_0000;

const UNSIGNED: u32 = 0;
const SIGNED: u32 = 1;
const BRANCH: u32 = 2;
const GOT_LOAD: u32 = 3;
const GOT: u32 = 4;
const SUBTRACTOR: u32 = 5;
const SIGNED_1: u32 = 6;
const SIGNED_2: u32 = 7;
const SIGNED_4: u32 = 8;

fn rd32(d: &[u8], o: usize) -> Result<u32> {
    Ok(u32::from_le_bytes(d.get(o..o + 4).ok_or_else(|| anyhow!("object read past the end at {o:#x}"))?.try_into().unwrap()))
}
fn rd64(d: &[u8], o: usize) -> Result<u64> {
    Ok(u64::from_le_bytes(d.get(o..o + 8).ok_or_else(|| anyhow!("object read past the end at {o:#x}"))?.try_into().unwrap()))
}
fn name16(d: &[u8], o: usize) -> Result<String> {
    let b = d.get(o..o + 16).ok_or_else(|| anyhow!("object name past the end at {o:#x}"))?;
    let end = b.iter().position(|&c| c == 0).unwrap_or(16);
    Ok(String::from_utf8_lossy(&b[..end]).into_owned())
}

struct Sect {
    seg: String,
    name: String,
    addr: u64,
    size: u64,
    align: u32,
    flags: u32,
    offset: u32,
    reloff: u32,
    nreloc: u32,
}

impl Sect {
    fn zerofill(&self) -> bool {
        matches!(self.flags & SECTION_TYPE, S_ZEROFILL | S_GB_ZEROFILL)
    }
    fn dropped(&self) -> bool {
        // .llvmbc/.llvmcmd: the bitcode rustc embeds in compiler_builtins, which nothing reads at run time
        self.seg == "__LD" || self.seg == "__DWARF" || self.seg.starts_with(".llvm") || self.name == "__eh_frame" || self.flags & S_ATTR_DEBUG != 0
    }
}

struct Sym {
    name: String,
    n_type: u8,
    n_sect: u8,
    value: u64,
}

struct Obj {
    data: Vec<u8>,
    sects: Vec<Sect>,
    syms: Vec<Sym>,
}

fn parse(data: Vec<u8>) -> Result<Obj> {
    if rd32(&data, 0)? != MH_MAGIC_64 || rd32(&data, 4)? != CPU_X86_64 || rd32(&data, 12)? != MH_OBJECT {
        bail!("not an x86_64 MH_OBJECT");
    }
    let (mut sects, mut syms) = (Vec::new(), Vec::new());
    let mut off = 32usize;
    for _ in 0..rd32(&data, 16)? {
        let (cmd, size) = (rd32(&data, off)?, rd32(&data, off + 4)? as usize);
        if size < 8 {
            bail!("load command at {off:#x} has size {size}");
        }
        if cmd == LC_SEGMENT_64 {
            let mut so = off + 72;
            for _ in 0..rd32(&data, off + 64)? {
                sects.push(Sect {
                    name: name16(&data, so)?,
                    seg: name16(&data, so + 16)?,
                    addr: rd64(&data, so + 32)?,
                    size: rd64(&data, so + 40)?,
                    offset: rd32(&data, so + 48)?,
                    align: rd32(&data, so + 52)?,
                    reloff: rd32(&data, so + 56)?,
                    nreloc: rd32(&data, so + 60)?,
                    flags: rd32(&data, so + 64)?,
                });
                so += 80;
            }
        } else if cmd == LC_SYMTAB {
            let (symoff, nsyms, stroff) = (rd32(&data, off + 8)? as usize, rd32(&data, off + 12)?, rd32(&data, off + 16)? as usize);
            for i in 0..nsyms as usize {
                let at = symoff + 16 * i;
                let strx = rd32(&data, at)? as usize;
                let tail = data.get(stroff + strx..).ok_or_else(|| anyhow!("symbol {i} name past the end"))?;
                let len = tail.iter().position(|&c| c == 0).ok_or_else(|| anyhow!("symbol {i} name has no NUL"))?;
                syms.push(Sym {
                    name: String::from_utf8_lossy(&tail[..len]).into_owned(),
                    n_type: data[at + 4],
                    n_sect: data[at + 5],
                    value: rd64(&data, at + 8)?,
                });
            }
        }
        off += size;
    }
    Ok(Obj { data, sects, syms })
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Target {
    /// An address in the kext image (relative to its Mach-O header).
    Addr(u64),
    /// A symbol another kext or the kernel defines.
    Import(String),
}

struct OutSect {
    seg: String,
    name: String,
    align: u32,
    flags: u32,
    size: u64,
    addr: u64,
}

struct Reloc {
    addr: u64,
    sym: Option<String>,
    ty: u32,
}

/// One `MH_KEXT_BUNDLE` from the objects, in order.
pub fn mkkext(objects: Vec<Vec<u8>>) -> Result<Vec<u8>> {
    let objs: Vec<Obj> = objects.into_iter().enumerate().map(|(i, d)| parse(d).with_context(|| format!("object {i}"))).collect::<Result<_>>()?;

    // output sections: __TEXT first, then segments in the order they appear; zerofill last in its segment
    let mut segs: Vec<String> = vec!["__TEXT".into()];
    for s in objs.iter().flat_map(|o| &o.sects).filter(|s| !s.dropped()) {
        if !segs.contains(&s.seg) {
            segs.push(s.seg.clone());
        }
    }
    let got_needed = objs.iter().any(|o| relocs_of(o).any(|r| r.is_ok_and(|r| matches!(r.ty, GOT | GOT_LOAD))));
    if got_needed && !segs.iter().any(|s| s == "__DATA") {
        segs.push("__DATA".into());
    }
    let mut outs: Vec<OutSect> = Vec::new();
    let mut place: HashMap<(usize, usize), (usize, u64)> = HashMap::new();
    for zero in [false, true] {
        for seg in &segs {
            for (oi, o) in objs.iter().enumerate() {
                for (si, s) in o.sects.iter().enumerate().filter(|(_, s)| !s.dropped() && s.seg == *seg && s.zerofill() == zero) {
                    let k = match outs.iter().position(|x| x.seg == s.seg && x.name == s.name) {
                        Some(k) => k,
                        None => {
                            outs.push(OutSect { seg: s.seg.clone(), name: s.name.clone(), align: 0, flags: s.flags, size: 0, addr: 0 });
                            outs.len() - 1
                        }
                    };
                    let x = &mut outs[k];
                    x.align = x.align.max(s.align);
                    let at = align_up(x.size, 1 << s.align);
                    x.size = at + s.size;
                    place.insert((oi, si), (k, at));
                }
            }
        }
    }

    // GOT slots, one per distinct target
    let resolve_sym = |defs: &BTreeMap<String, (usize, usize, u64)>, oi: usize, idx: u32| -> Result<SymRef> {
        let o = &objs[oi];
        let s = o.syms.get(idx as usize).ok_or_else(|| anyhow!("relocation names symbol {idx}, which does not exist"))?;
        match s.n_type & N_TYPE {
            N_SECT => Ok(SymRef::Local(oi, s.n_sect as usize - 1, s.value)),
            N_UNDF if s.value != 0 => bail!("{} is a common symbol; build with -fno-common", s.name),
            N_UNDF => Ok(match defs.get(&s.name) {
                Some(&(doi, dsi, v)) => SymRef::Local(doi, dsi, v),
                None => SymRef::Import(s.name.clone()),
            }),
            _ => bail!("{}: unsupported symbol type {:#x}", s.name, s.n_type),
        }
    };
    let mut defs: BTreeMap<String, (usize, usize, u64)> = BTreeMap::new();
    for (oi, o) in objs.iter().enumerate() {
        for s in o.syms.iter().filter(|s| s.n_type & N_STAB == 0 && s.n_type & N_TYPE == N_SECT && s.n_type & N_EXT != 0) {
            if defs.insert(s.name.clone(), (oi, s.n_sect as usize - 1, s.value)).is_some() {
                bail!("{} is defined twice", s.name);
            }
        }
    }
    let mut got_keys: BTreeSet<SymRef> = BTreeSet::new();
    for (oi, o) in objs.iter().enumerate() {
        for r in relocs_of(o) {
            let r = r?;
            if matches!(r.ty, GOT | GOT_LOAD) {
                got_keys.insert(resolve_sym(&defs, oi, r.sym)?);
            }
        }
    }
    let got_keys: Vec<SymRef> = got_keys.into_iter().collect();
    let got = (!got_keys.is_empty()).then(|| {
        // zerofill sections come after all others, so this puts the GOT after __DATA's file-backed sections
        let at = outs.iter().position(|x| x.seg == "__DATA" && matches!(x.flags & SECTION_TYPE, S_ZEROFILL | S_GB_ZEROFILL)).unwrap_or(outs.len());
        outs.insert(at, OutSect { seg: "__DATA".into(), name: "__got".into(), align: 3, flags: 0, size: 8 * got_keys.len() as u64, addr: 0 });
        for v in place.values_mut() {
            if v.0 >= at {
                v.0 += 1;
            }
        }
        at
    });

    // layout: header, then each segment page aligned with its sections at their alignment
    let seg_list: Vec<&String> = segs.iter().filter(|s| outs.iter().any(|x| &x.seg == *s) || *s == "__TEXT").collect();
    let header = 32 + seg_list.iter().map(|s| 72 + 80 * outs.iter().filter(|x| &x.seg == *s).count() as u64).sum::<u64>() + 72 + 24 + 80;
    let mut cur = header;
    let mut seg_ranges: Vec<(String, u64, u64, u64)> = Vec::new(); // name, vm, file end, vm end
    for s in &seg_list {
        let start = if seg_ranges.is_empty() { 0 } else { align_up(cur, SEG_ALIGN) };
        cur = start.max(cur);
        let mut file_end = if seg_ranges.is_empty() { header } else { start };
        for x in outs.iter_mut().filter(|x| &x.seg == *s) {
            x.addr = align_up(cur, 1 << x.align);
            cur = x.addr + x.size;
            if !matches!(x.flags & SECTION_TYPE, S_ZEROFILL | S_GB_ZEROFILL) {
                file_end = cur;
            }
        }
        seg_ranges.push((s.to_string(), start, align_up(file_end, SEG_ALIGN), align_up(cur.max(start + 1), SEG_ALIGN)));
        cur = align_up(cur.max(start + 1), SEG_ALIGN);
    }
    let image_end = seg_ranges.last().map(|r| r.3).unwrap_or(0);
    // section ordinals (n_sect) count in header order
    let ordinal: Vec<usize> = {
        let outs = &outs;
        let order: Vec<usize> = seg_list.iter().flat_map(|s| (0..outs.len()).filter(move |&k| &outs[k].seg == *s)).collect();
        (0..outs.len()).map(|k| order.iter().position(|&o| o == k).unwrap() + 1).collect()
    };
    let mut img = vec![0u8; image_end as usize];
    for (oi, o) in objs.iter().enumerate() {
        for (si, s) in o.sects.iter().enumerate() {
            if let (Some(&(k, at)), false) = (place.get(&(oi, si)), s.zerofill()) {
                let src = o.data.get(s.offset as usize..(s.offset as u64 + s.size) as usize).ok_or_else(|| anyhow!("{}: section outside the object", s.name))?;
                let dst = (outs[k].addr + at) as usize;
                img[dst..dst + src.len()].copy_from_slice(src);
            }
        }
    }
    let new_addr = |oi: usize, si: usize, obj_addr: u64| -> Result<u64> {
        let s = &objs[oi].sects.get(si).ok_or_else(|| anyhow!("section {} does not exist", si + 1))?;
        let &(k, at) = place.get(&(oi, si)).ok_or_else(|| anyhow!("reference into dropped section {},{}", s.seg, s.name))?;
        Ok(outs[k].addr + at + obj_addr.wrapping_sub(s.addr))
    };
    let target_of = |r: &SymRef| -> Result<Target> {
        Ok(match r {
            SymRef::Local(oi, si, v) => Target::Addr(new_addr(*oi, *si, *v)?),
            SymRef::Import(n) => Target::Import(n.clone()),
        })
    };

    let mut out_relocs: Vec<Reloc> = Vec::new();
    if let Some(gi) = got {
        for (i, k) in got_keys.iter().enumerate() {
            let p = outs[gi].addr + 8 * i as u64;
            match target_of(k)? {
                Target::Addr(a) => {
                    put(&mut img, p, &a.to_le_bytes())?;
                    out_relocs.push(Reloc { addr: p, sym: None, ty: UNSIGNED });
                }
                Target::Import(n) => out_relocs.push(Reloc { addr: p, sym: Some(n), ty: UNSIGNED }),
            }
        }
    }
    for (oi, o) in objs.iter().enumerate() {
        for (si, s) in o.sects.iter().enumerate() {
            if s.dropped() {
                continue;
            }
            // a SUBTRACTOR's site and its part, waiting for the UNSIGNED that follows it
            let mut minus: Option<(u64, i64)> = None;
            for r in relocs_in(o, s) {
                let r = r?;
                let p_obj = s.addr + r.addr as u64;
                let p = new_addr(oi, si, p_obj)?;
                let what = || format!("{},{}+{:#x} type {}", s.seg, s.name, r.addr, r.ty);
                let target = || -> Result<Target> {
                    if r.ext {
                        target_of(&resolve_sym(&defs, oi, r.sym)?)
                    } else {
                        bail!("needs a symbol")
                    }
                };
                // what one side of a difference adds once the kext is laid out: an extern symbol's address (the
                // object stores only the addend), or a section's move (the object stores the old address)
                let part = || -> Result<i64> {
                    if r.ext {
                        match target()? {
                            Target::Addr(a) => Ok(a as i64),
                            Target::Import(n) => bail!("{}: a difference with {n}, which is outside the kext", what()),
                        }
                    } else {
                        let si = r.sym as usize - 1;
                        let old = objs[oi].sects.get(si).ok_or_else(|| anyhow!("{}: no section {}", what(), r.sym))?.addr;
                        Ok(new_addr(oi, si, old)? as i64 - old as i64)
                    }
                };
                match r.ty {
                    SUBTRACTOR => {
                        if minus.is_some() || r.pcrel {
                            bail!("{}: SUBTRACTOR not followed by UNSIGNED", what());
                        }
                        minus = Some((p, part()?));
                    }
                    UNSIGNED if minus.is_some() => {
                        let (at, sub) = minus.take().unwrap();
                        if at != p || r.pcrel {
                            bail!("{}: SUBTRACTOR not followed by UNSIGNED at the same place", what());
                        }
                        let delta = part()? - sub;
                        match r.len {
                            3 => {
                                let v = (rd64(&img, p as usize)? as i64).wrapping_add(delta);
                                put(&mut img, p, &v.to_le_bytes())?
                            }
                            2 => {
                                let v = rd32(&img, p as usize)? as i32 as i64 + delta;
                                let v = i32::try_from(v).map_err(|_| anyhow!("{}: difference out of range", what()))?;
                                put(&mut img, p, &v.to_le_bytes())?
                            }
                            _ => bail!("{}: a difference must be 32 or 64 bits", what()),
                        }
                    }
                    UNSIGNED => {
                        if r.len != 3 || r.pcrel {
                            bail!("{}: only 64-bit absolute pointers are supported", what());
                        }
                        let stored = rd64(&img, p as usize)?;
                        let t = if r.ext { target()? } else { Target::Addr(new_addr(oi, r.sym as usize - 1, stored)?) };
                        match t {
                            Target::Addr(a) => {
                                let v = if r.ext { a.wrapping_add(stored) } else { a };
                                put(&mut img, p, &v.to_le_bytes())?;
                                out_relocs.push(Reloc { addr: p, sym: None, ty: UNSIGNED });
                            }
                            Target::Import(n) => out_relocs.push(Reloc { addr: p, sym: Some(n), ty: UNSIGNED }),
                        }
                    }
                    SIGNED | SIGNED_1 | SIGNED_2 | SIGNED_4 | BRANCH | GOT | GOT_LOAD => {
                        if r.len != 2 || !r.pcrel {
                            bail!("{}: expected a 32-bit pc-relative field", what());
                        }
                        let bias = match r.ty {
                            SIGNED_1 => 1,
                            SIGNED_2 => 2,
                            SIGNED_4 => 4,
                            _ => 0,
                        };
                        let stored = rd32(&img, p as usize)? as i32 as i64;
                        let pc = (p + 4 + bias) as i64;
                        let dest = if matches!(r.ty, GOT | GOT_LOAD) {
                            let key = resolve_sym(&defs, oi, r.sym)?;
                            let i = got_keys.iter().position(|k| *k == key).unwrap();
                            (outs[got.unwrap()].addr + 8 * i as u64) as i64 + stored
                        } else if r.ext {
                            match target()? {
                                Target::Addr(a) => a as i64 + stored,
                                Target::Import(n) if r.ty == BRANCH => {
                                    out_relocs.push(Reloc { addr: p, sym: Some(n), ty: BRANCH });
                                    continue;
                                }
                                Target::Import(n) => bail!("{}: {n} is in another kext or the kernel; only calls and GOT loads may reach it (is it declared extern without -mkernel?)", what()),
                            }
                        } else {
                            let t_obj = (p_obj + 4 + bias).wrapping_add(stored as u64);
                            new_addr(oi, r.sym as usize - 1, t_obj)? as i64
                        };
                        let v = i32::try_from(dest - pc).map_err(|_| anyhow!("{}: displacement out of range", what()))?;
                        put(&mut img, p, &v.to_le_bytes())?;
                    }
                    _ => bail!("{}: unsupported relocation type", what()),
                }
            }
            if minus.is_some() {
                bail!("{},{}: SUBTRACTOR at the end of the relocations", s.seg, s.name);
            }
        }
    }

    // symbols: external definitions (sorted), then imports (sorted)
    let mut extdefs: Vec<(String, u8, u64)> = Vec::new();
    for (name, &(oi, si, v)) in &defs {
        let s = objs[oi].syms.iter().find(|s| &s.name == name && s.n_type & N_TYPE == N_SECT).unwrap();
        if s.n_type & N_PEXT != 0 {
            continue;
        }
        let k = place[&(oi, si)].0;
        extdefs.push((name.clone(), ordinal[k] as u8, new_addr(oi, si, v)?));
    }
    let imports: Vec<String> = out_relocs.iter().filter_map(|r| r.sym.clone()).collect::<BTreeSet<_>>().into_iter().collect();
    let (mut ext, mut loc) = (Vec::new(), Vec::new());
    for r in &out_relocs {
        let (len, pcrel) = if r.ty == BRANCH { (2u32, 1u32) } else { (3, 0) };
        let (buf, sym, is_ext) = match &r.sym {
            Some(n) => (&mut ext, (extdefs.len() + imports.binary_search(n).unwrap()) as u32, 1u32),
            None => (&mut loc, 0, 0),
        };
        // local relocations name no section: link only reads the address
        buf.extend_from_slice(&(r.addr as u32).to_le_bytes());
        buf.extend_from_slice(&(sym | pcrel << 24 | len << 25 | is_ext << 27 | r.ty << 28).to_le_bytes());
    }
    let mut strtab = vec![b' ', 0];
    let mut nlist = Vec::new();
    for (name, t, sect, v) in extdefs.iter().map(|(n, s, v)| (n, N_SECT | N_EXT, *s, *v)).chain(imports.iter().map(|n| (n, N_UNDF | N_EXT, 0u8, 0u64))) {
        nlist.extend_from_slice(&(strtab.len() as u32).to_le_bytes());
        nlist.extend_from_slice(&[t, sect, 0, 0]);
        nlist.extend_from_slice(&v.to_le_bytes());
        strtab.extend_from_slice(name.as_bytes());
        strtab.push(0);
    }
    while strtab.len() % 8 != 0 {
        strtab.push(0);
    }
    let le_off = image_end;
    let locreloff = le_off;
    let extreloff = locreloff + loc.len() as u64;
    let symoff = extreloff + ext.len() as u64;
    let stroff = symoff + nlist.len() as u64;
    let le_size = stroff + strtab.len() as u64 - le_off;

    let mut cmds = Vec::new();
    let mut ncmds = 0u32;
    for (name, vm, file_end, vm_end) in &seg_ranges {
        let sects: Vec<&OutSect> = outs.iter().filter(|x| &x.seg == name).collect();
        let prot = if name == "__TEXT" { 5 } else { 3 };
        seg_cmd(&mut cmds, name, *vm, vm_end - vm, *vm, file_end - vm, prot, &sects);
        ncmds += 1;
    }
    seg_cmd(&mut cmds, "__LINKEDIT", le_off, align_up(le_size, SEG_ALIGN), le_off, le_size, 1, &[]);
    for v in [LC_SYMTAB, 24, symoff as u32, (extdefs.len() + imports.len()) as u32, stroff as u32, strtab.len() as u32] {
        cmds.extend_from_slice(&v.to_le_bytes());
    }
    let (nd, ni) = (extdefs.len() as u32, imports.len() as u32);
    let dy = [LC_DYSYMTAB, 80, 0, 0, 0, nd, nd, ni, 0, 0, 0, 0, 0, 0, 0, 0, extreloff as u32, (ext.len() / 8) as u32, locreloff as u32, (loc.len() / 8) as u32];
    for v in dy {
        cmds.extend_from_slice(&v.to_le_bytes());
    }
    ncmds += 3;
    let mut hdr = Vec::new();
    for v in [MH_MAGIC_64, CPU_X86_64, 3, MH_KEXT_BUNDLE, ncmds, cmds.len() as u32, 0, 0] {
        hdr.extend_from_slice(&v.to_le_bytes());
    }
    hdr.extend_from_slice(&cmds);
    assert_eq!(hdr.len() as u64, header, "header size");
    img[..hdr.len()].copy_from_slice(&hdr);
    img.resize(le_off as usize, 0);
    img.extend_from_slice(&loc);
    img.extend_from_slice(&ext);
    img.extend_from_slice(&nlist);
    img.extend_from_slice(&strtab);
    Ok(img)
}

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum SymRef {
    /// object, section index, address in that object
    Local(usize, usize, u64),
    Import(String),
}

struct RawReloc {
    addr: u32,
    sym: u32,
    pcrel: bool,
    len: u32,
    ext: bool,
    ty: u32,
}

fn relocs_in<'a>(o: &'a Obj, s: &'a Sect) -> impl Iterator<Item = Result<RawReloc>> + 'a {
    (0..s.nreloc as usize).map(move |i| {
        let at = s.reloff as usize + 8 * i;
        let a = rd32(&o.data, at)?;
        let w = rd32(&o.data, at + 4)?;
        if a & 0x8000_0000 != 0 {
            bail!("{}: scattered relocation", s.name);
        }
        Ok(RawReloc { addr: a, sym: w & 0xff_ffff, pcrel: w >> 24 & 1 != 0, len: w >> 25 & 3, ext: w >> 27 & 1 != 0, ty: w >> 28 })
    })
}

fn relocs_of(o: &Obj) -> impl Iterator<Item = Result<RawReloc>> + '_ {
    o.sects.iter().filter(|s| !s.dropped()).flat_map(move |s| relocs_in(o, s))
}

fn align_up(v: u64, a: u64) -> u64 {
    (v + a - 1) & !(a - 1)
}

fn put(img: &mut [u8], at: u64, b: &[u8]) -> Result<()> {
    img.get_mut(at as usize..at as usize + b.len()).ok_or_else(|| anyhow!("write at {at:#x} outside the image"))?.copy_from_slice(b);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn seg_cmd(c: &mut Vec<u8>, name: &str, vm: u64, vs: u64, fo: u64, fs: u64, prot: u32, sects: &[&OutSect]) {
    let mut n = [0u8; 16];
    n[..name.len()].copy_from_slice(name.as_bytes());
    c.extend_from_slice(&LC_SEGMENT_64.to_le_bytes());
    c.extend_from_slice(&(72 + 80 * sects.len() as u32).to_le_bytes());
    c.extend_from_slice(&n);
    for v in [vm, vs, fo, fs] {
        c.extend_from_slice(&v.to_le_bytes());
    }
    for v in [prot, prot, sects.len() as u32, 0] {
        c.extend_from_slice(&v.to_le_bytes());
    }
    for s in sects {
        let mut sn = [0u8; 16];
        sn[..s.name.len().min(16)].copy_from_slice(&s.name.as_bytes()[..s.name.len().min(16)]);
        c.extend_from_slice(&sn);
        c.extend_from_slice(&n);
        c.extend_from_slice(&s.addr.to_le_bytes());
        c.extend_from_slice(&s.size.to_le_bytes());
        let zero = matches!(s.flags & SECTION_TYPE, S_ZEROFILL | S_GB_ZEROFILL);
        for v in [if zero { 0 } else { s.addr as u32 }, s.align, 0, 0, s.flags, 0, 0, 0] {
            c.extend_from_slice(&v.to_le_bytes());
        }
    }
}
