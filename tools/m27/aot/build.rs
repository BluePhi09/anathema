//! Lists every `aot_*` name this crate's sources mention, for `m27aot --check-rt` (src/rtsyms.rs). Both backends name
//! the runtime's functions in many places (C text, assembly text, Cranelift calls, relocations), so the list is read
//! from the sources themselves: a new call is in it without anyone having to remember.

use std::collections::BTreeSet;
use std::path::Path;

fn scan(dir: &Path, names: &mut BTreeSet<String>) {
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    files.sort();
    for p in files {
        if p.is_dir() {
            scan(&p, names);
            continue;
        }
        // rtsyms.rs names symbols without emitting them
        if p.extension().is_none_or(|e| e != "rs") || p.ends_with("rtsyms.rs") {
            continue;
        }
        for line in std::fs::read_to_string(&p).unwrap().lines().filter(|l| !l.trim_start().starts_with("//")) {
            // "\n_aot_x" in a string is the name _aot_x after a line break
            let line = line.replace("\\n", "  ").replace("\\t", "  ");
            let mut rest = line.as_str();
            while let Some(at) = rest.find(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                let word = &rest[at..];
                let end = word.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(word.len());
                let (word, after) = word.split_at(end);
                rest = after;
                // the runtime's source files are not symbols
                let file = [".c", ".cpp", ".s", ".h"].iter().any(|x| after.strip_prefix(x).is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_alphanumeric())));
                let name = word.strip_prefix('_').unwrap_or(word);
                if name.len() > 4 && name.starts_with("aot_") && !file {
                    names.insert(name.to_string());
                }
            }
        }
    }
}

/// main.rs's rt_stamp() over its two lists of files, for `--check-rt-release`: is this runtime the one of these sources?
fn rt_stamp() -> u64 {
    println!("cargo:rerun-if-changed=rt");
    let main = std::fs::read_to_string("src/main.rs").unwrap();
    let mut h: u64 = 0xcbf29ce484222325;
    for list in ["const RT_HEADERS", "const RT_FILES"] {
        let line = main.lines().find(|l| l.starts_with(list)).unwrap().split_once("= [").unwrap().1;
        for f in line.split('"').skip(1).step_by(2) {
            for b in std::fs::read(Path::new("rt").join(f)).unwrap() {
                h = (h ^ b as u64).wrapping_mul(0x100000001b3);
            }
        }
    }
    h
}

fn main() {
    println!("cargo:rerun-if-changed=src");
    // The folder m27aot looks for rt/ in when nothing else names one: this checkout. --remap-path-prefix does not reach
    // env!, so a program that is handed out would carry its builder's folder; its build names a neutral one instead.
    println!("cargo:rerun-if-env-changed=M27AOT_SOURCE_DIR");
    let source = std::env::var("M27AOT_SOURCE_DIR").unwrap_or_else(|_| std::env::var("CARGO_MANIFEST_DIR").unwrap());
    println!("cargo:rustc-env=M27AOT_SOURCE_DIR={source}");
    let mut names = BTreeSet::new();
    scan(Path::new("src"), &mut names);
    let out = Path::new(&std::env::var_os("OUT_DIR").unwrap()).join("aot_names.rs");
    let names = format!("const NAMES: &[&str] = &{names:?};\n").replace('{', "[").replace('}', "]");
    std::fs::write(out, format!("{names}/// rt_stamp() of the runtime sources this program was built with\nconst SOURCES: &str = \"{:016x}\";\n", rt_stamp())).unwrap();
}
