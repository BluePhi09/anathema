//! `--check-rt DIR`: are these runtime objects new enough for this m27aot? A translated program binds whatever the
//! runtime lacks at load time, so a runtime older than m27aot passes every build step and then stops the PC at
//! launchd ("symbol not found '_aot_call_vafmt'"). tools/m27/online/package.sh asks this before it makes an image.
//!
//! `--check-rt-release DIR`: may these objects go into a release? Where they were built says nothing about that, so it
//! looks at the objects: every file there, the C++ part too; what each defines and wants from the system exactly as in
//! rt-contract.txt; no function that steps over a guard page; the frames exceptions pass have the shape rt/aot_eh.c
//! describes to the unwinder; no path of the build machine. A Mac build with Apple's SDK passes it too.
//! After a change to rt/ that adds or drops a symbol: `m27aot --rt-contract DIR > src/rt-contract.txt`, and read the diff.

use crate::link::Obj;
use std::collections::HashSet;
use std::path::Path;

// NAMES: every aot_* name in this crate's sources (build.rs)
include!(concat!(env!("OUT_DIR"), "/aot_names.rs"));

/// The names that are not the runtime's: what the generated code of each program defines itself, and C types. A name
/// missing here makes the check refuse every runtime, which the tests and CI notice; it never lets one through.
const GENERATED: &[&str] = &[
    "aot_code_hi",
    "aot_code_lo",
    "aot_v8_hi",
    "aot_v8_lo",
    "aot_eh_sect",
    "aot_fent",
    "aot_ftab",
    "aot_icsig_cc",
    "aot_icsig_names",
    "aot_name",
    "aot_nftab",
    "aot_nicsig",
    "aot_nnoroom",
    "aot_noroom",
    "aot_nvariadic_sel",
    "aot_regarg_call",
    "aot_stubs",
    "aot_stubs_hi",
    "aot_stubs_lo",
    "aot_swdoors",
    "aot_tlv_sect",
    "aot_va",
    "aot_variadic_sel",
    "aot_xstr",
];

/// What translated code may take from the runtime, with either backend.
fn needed() -> impl Iterator<Item = &'static str> {
    NAMES.iter().copied().filter(|n| !GENERATED.contains(n))
}

fn missing(defined: &HashSet<String>) -> Vec<String> {
    needed().map(|n| format!("_{n}")).filter(|n| !defined.contains(n)).collect()
}

pub fn check(dir: &Path) -> Result<(), String> {
    let mut defined = HashSet::new();
    for f in crate::RT_FILES {
        let o = dir.join(format!("{f}.o"));
        // the C++ part defines none of these names, and --build-rt leaves it out without libc++'s headers
        if f == "aot_cxx.cpp" && !o.exists() {
            continue;
        }
        let data = std::fs::read(&o).map_err(|e| format!("{}: {e}", o.display()))?;
        defined.extend(Obj::parse(data).map_err(|e| format!("{}: {e}", o.display()))?.defined().map(str::to_string));
    }
    let miss = missing(&defined);
    if miss.is_empty() {
        println!("runtime objects in {}: all {} symbols this m27aot can use are there", dir.display(), needed().count());
        return Ok(());
    }
    Err(format!(
        "the runtime objects in {} do not define {}, which programs translated by this m27aot can call (one that does would not start). Build the runtime from the same commit as m27aot (tools/m27/rt-manifest.sh)",
        dir.display(),
        miss.join(", ")
    ))
}

const CONTRACT: &str = include_str!("rt-contract.txt");

/// Inline parts of libc++ itself, which each object that uses them carries: tagged with libc++'s version (nqn220106) or
/// its hash table. They follow the headers (LLVM's or an SDK's), and no program looks for them in the runtime.
fn internal(kind: char, name: &str) -> bool {
    let tagged = name.match_indices("nqn").any(|(a, _)| name[a + 3..].bytes().take(6).filter(u8::is_ascii_digit).count() == 6);
    kind == 'W' && (tagged || name.contains("NSt3__112__hash_table"))
}

/// One line for each symbol: file, nm's letter, name
fn symbols(file: &str, o: &Obj) -> Vec<String> {
    // the call Apple's clang probes a large frame with; LLVM's does it in place (unprobed() sees that one of them did)
    let mut v: Vec<_> = o.externals().filter(|&(k, n)| n != "____chkstk_darwin" && !internal(k, n)).map(|(k, n)| format!("{file} {k} {n}")).collect();
    v.sort();
    v
}

/// Functions that make room for more than a page at once without touching it: `sub rsp, imm32`, `lea rsp, [rsp - imm32]`.
/// Below a thread's stack lies one guard page; such a frame writes past it into other memory instead of stopping there.
fn unprobed(code: &[u8]) -> Vec<(usize, u32)> {
    let imm = |b: &[u8]| i32::from_le_bytes(b.try_into().unwrap()) as i64;
    let at = |i: usize| {
        let n = match &code[i..] {
            [0x48, 0x81, 0xec, r @ ..] if r.len() >= 4 => imm(&r[..4]),
            [0x48, 0x8d, 0xa4, 0x24, r @ ..] if r.len() >= 4 => -imm(&r[..4]),
            _ => 0,
        };
        // a real frame is no larger than a few MB; other bytes that look like the instruction are
        (n > 0x1000 && n < 0x100_0000).then_some((i, n as u32))
    };
    (0..code.len()).filter_map(at).collect()
}

/// rt/aot_eh.c tells the unwinder that every function in this section keeps its caller's frame at rbp.
fn eh_frames(o: &Obj) -> Result<usize, String> {
    let f = o.functions("__aot_cxx_eh");
    match f.iter().find(|(_, c)| !c.starts_with(&[0x55, 0x48, 0x89, 0xe5])) {
        Some((n, _)) => Err(format!("{n} has no rbp frame: an exception that passes it ends the program")),
        None => Ok(f.len()),
    }
}

fn release_faults(file: &str, data: &[u8]) -> Result<Vec<String>, String> {
    let o = Obj::parse(data.to_vec())?;
    let mut bad = vec![];
    let have = symbols(file, &o);
    let want: Vec<&str> = CONTRACT.lines().filter(|l| l.split(' ').next() == Some(file)).collect();
    if want.is_empty() {
        bad.push("rt-contract.txt says nothing about it".into());
    }
    bad.extend(want.iter().filter(|l| !have.iter().any(|h| h == *l)).map(|l| format!("lacks {}", &l[file.len() + 1..])));
    bad.extend(have.iter().filter(|h| !want.contains(&h.as_str())).map(|h| format!("has {}, which rt-contract.txt does not", &h[file.len() + 1..])));
    for c in o.code() {
        bad.extend(unprobed(c).iter().map(|(at, n)| format!("a frame of {n} bytes is not probed (at {at:#x})")));
    }
    match eh_frames(&o) {
        Ok(0) if file == "aot_cxx.cpp" => bad.push("no function in __aot_cxx_eh".into()),
        Ok(_) => {}
        Err(e) => bad.push(e),
    }
    for p in ["/home/", "/Users/", "/root/", "/private/"] {
        if data.windows(p.len()).any(|w| w == p.as_bytes()) {
            bad.push(format!("contains a path of the build machine ({p}...)"));
        }
    }
    Ok(bad)
}

pub fn check_release(dir: &Path) -> Result<(), String> {
    check(dir)?;
    let mut bad = vec![];
    for f in crate::RT_FILES {
        let p = dir.join(format!("{f}.o"));
        let data = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
        bad.extend(release_faults(f, &data).map_err(|e| format!("{}: {e}", p.display()))?.into_iter().map(|b| format!("{f}.o: {b}")));
    }
    let stamp = std::fs::read_to_string(dir.join("rt.stamp")).unwrap_or_default();
    if stamp.trim() != SOURCES {
        bad.push(format!("rt.stamp: built from other sources ({:?}) than this m27aot's ({SOURCES})", stamp.trim()));
    }
    if bad.is_empty() {
        println!("runtime objects in {}: fit for a release ({} symbols as agreed, large frames probed, unwind frames right)", dir.display(), CONTRACT.lines().count());
        return Ok(());
    }
    let more = bad.len().saturating_sub(12);
    bad.truncate(12);
    Err(format!("the runtime objects in {} must not go into a release:\n  {}{}", dir.display(), bad.join("\n  "), if more > 0 { format!("\n  and {more} more") } else { String::new() }))
}

/// `--rt-contract DIR`: rt-contract.txt as these objects would have it
pub fn print_contract(dir: &Path) -> Result<(), String> {
    for f in crate::RT_FILES {
        let p = dir.join(format!("{f}.o"));
        let o = std::fs::read(&p).map_err(|e| e.to_string()).and_then(Obj::parse).map_err(|e| format!("{}: {e}", p.display()))?;
        println!("{}", symbols(f, &o).join("\n"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each fault the check is there for, put into good objects (those of the test build, whichever clang made them).
    #[test]
    fn a_runtime_with_a_fault_is_refused() {
        let d = std::env::temp_dir().join(format!("m27aot-fit-{}", std::process::id()));
        if crate::find_cc().is_err() {
            return;
        }
        crate::build_rt(d.to_str().unwrap(), "-O2", 4, true).unwrap();
        let read = |f: &str| std::fs::read(d.join(format!("{f}.o"))).unwrap();
        let (abi, eh) = (read("aot_abi.c"), read("aot_eh.c"));
        let whole = check_release(&d);
        std::fs::remove_dir_all(&d).unwrap();
        if std::env::var_os("M27AOT_LIBCXX_INC").is_none() {
            assert!(whole.unwrap_err().contains("aot_cxx.cpp.o"), "without the C++ part");
        }
        // what a program can call must be in the contract whichever clang builds here; imports may differ (memset or bzero)
        let mine = |f: &str, o: &[u8]| release_faults(f, o).unwrap().into_iter().filter(|b| !b.contains(" U ")).collect::<Vec<_>>();
        assert!(mine("aot_abi.c", &abi).is_empty(), "{:?}: after a change to rt/ see the top of this file", mine("aot_abi.c", &abi));
        assert!(mine("aot_eh.c", &eh).is_empty());
        assert!(mine("aot_abi.c", &eh).iter().any(|b| b == "lacks T _aot_call_vafmt"));
        assert!(mine("aot_new.c", &eh)[0].contains("says nothing"));
        let with = |bytes: &[u8]| {
            let (mut o, at) = (abi.clone(), code_offset(&abi));
            o[at..at + bytes.len()].copy_from_slice(bytes);
            mine("aot_abi.c", &o)
        };
        assert!(with(&[0x48, 0x81, 0xec, 0x78, 0x10, 0, 0]).iter().any(|b| b.contains("4216 bytes is not probed")));
        assert!(with(b"/home/x/rt").iter().any(|b| b.contains("path")));
    }

    /// Where the first instructions lie in the file
    fn code_offset(o: &[u8]) -> usize {
        let parsed = Obj::parse(o.to_vec()).unwrap();
        let c = parsed.code().find(|c| c.len() > 64).unwrap().to_vec();
        o.windows(64).position(|w| w == &c[..64]).unwrap()
    }

    #[test]
    fn sources_is_the_stamp_of_rt() {
        assert_eq!(SOURCES, crate::rt_stamp(&Path::new(env!("CARGO_MANIFEST_DIR")).join("rt")));
    }

    #[test]
    fn the_insides_of_libcxx_are_no_part_of_the_contract() {
        assert!(internal('W', "__ZNSt3__13fooB9nqn2201061x"));
        assert!(!internal('T', "__ZNSt3__13fooB9nqn2201061x") && !internal('W', "_nqn12") && !internal('W', "__ZNSt3__13foo"));
        assert!(!CONTRACT.contains("nqn"));
    }

    #[test]
    fn a_large_frame_must_be_probed() {
        let sub = |n: u32| [&[0x90, 0x48, 0x81, 0xec][..], &n.to_le_bytes(), &[0xc3]].concat();
        assert_eq!(unprobed(&sub(0x1008)), [(1, 0x1008)]);
        assert!(unprobed(&sub(0x1000)).is_empty(), "a page: one step of a probing loop");
        let lea = |n: i32| [&[0x48, 0x8d, 0xa4, 0x24][..], &n.to_le_bytes()].concat();
        assert_eq!(unprobed(&lea(-0x2000)), [(0, 0x2000)]);
        assert!(unprobed(&lea(0x2000)).is_empty(), "gives the room back");
        assert!(unprobed(&[0x48, 0x81, 0xec, 0, 0x20]).is_empty(), "cut off");
    }

    #[test]
    fn both_backends_and_the_assembly_are_listed() {
        let n: Vec<_> = needed().collect();
        // the C glue and Cranelift, only Cranelift, only the entry stubs' assembly, the glue's relocations, an alias
        for f in ["aot_call_vafmt", "aot_x_h2f", "aot_enter", "aot_enter_typed", "aot_nexttowardf"] {
            assert!(n.contains(&f), "{f} not in {n:?}");
        }
        assert!(!n.contains(&"aot_abi"), "a file name");
    }

    /// The runtime's sources define every name on the list and none of those left out of it.
    #[test]
    fn the_list_is_what_the_runtime_defines() {
        let rt = Path::new(env!("CARGO_MANIFEST_DIR")).join("rt");
        let text: Vec<String> = crate::RT_FILES.iter().map(|f| std::fs::read_to_string(rt.join(f)).unwrap()).collect();
        let defines = |name: &str| {
            text.iter().flat_map(|t| t.lines()).any(|l| {
                if l.starts_with(&format!("_{name}:")) {
                    return true;
                }
                let Some((before, after)) = l.split_once(name) else { return false };
                let word = before.ends_with([' ', '*']) && !before.starts_with([' ', '\t', '/', '#', '*']) && !before.starts_with("extern");
                word && ((after.starts_with('(') && !l.trim_end().ends_with(';')) || after.starts_with(" ="))
            })
        };
        let lacking: Vec<_> = needed().filter(|n| !defines(n)).collect();
        assert!(lacking.is_empty(), "not defined in rt/ (add what generated code defines itself to GENERATED): {lacking:?}");
        let wrong: Vec<_> = GENERATED.iter().filter(|n| defines(n)).collect();
        assert!(wrong.is_empty(), "defined in rt/, so not GENERATED: {wrong:?}");
    }

    #[test]
    fn an_older_runtime_is_named_and_a_newer_one_passes() {
        let mut d: HashSet<String> = needed().map(|n| format!("_{n}")).collect();
        d.insert("_aot_from_the_future".into());
        assert!(missing(&d).is_empty());
        d.remove("_aot_call_vafmt");
        assert_eq!(missing(&d), ["_aot_call_vafmt"]);
    }
}
