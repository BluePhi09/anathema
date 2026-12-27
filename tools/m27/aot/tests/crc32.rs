//! The arm crc32 instructions as the runtime does them (aot_crc32 in rt/aot_rt.c), and the same test with mistakes put in,
//! which it has to find. Needs clang and an x86_64 host.
#![cfg(target_arch = "x86_64")]
use std::path::Path;
use std::process::{Command, Output};

/// Builds and runs tests/crc32/main.c with `from` in the function replaced by `to`.
fn run(tag: &str, change: Option<(&str, &str)>) -> Option<Output> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cc = std::env::var("M27AOT_CC").unwrap_or_else(|_| "clang".into());
    if Command::new(&cc).arg("--version").output().is_err() {
        eprintln!("no {cc}: skipped");
        return None;
    }
    let dir = std::env::temp_dir().join(format!("m27aot-crc32-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let rt = std::fs::read_to_string(root.join("rt/aot_rt.c")).unwrap();
    let (start, end) = (rt.find("#define CRC_CLMUL").unwrap(), rt.find("u64 aot_pacga(").unwrap());
    let mut src = rt[start..end].to_string();
    if let Some((from, to)) = change {
        assert_eq!(src.matches(from).count(), 1, "{from}");
        src = src.replace(from, to);
    }
    std::fs::write(dir.join("crc.c"), src).unwrap();
    let o = Command::new(&cc)
        .args(["-O2", "-w", "-I"])
        .arg(&dir)
        .arg("-I")
        .arg(root.join("rt"))
        .arg(root.join("tests/crc32/main.c"))
        .arg("-o")
        .arg(dir.join("t"))
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = Command::new(dir.join("t")).output().unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    Some(o)
}

#[test]
fn the_instructions_are_right() {
    let Some(o) = run("right", None) else { return };
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    println!("{out}");
    assert!(o.status.success() && out.contains("1600000 cases, 0 wrong"), "{out}{}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn the_test_finds_mistakes() {
    for (tag, from, to) in [
        ("inverse", "0xb4e5b025f7011641ull", "0xb4e5b025f7011643ull"),
        ("rest", "(u32)((u64)crc >> k / 2 >> k / 2)", "0"), // the start value's bytes that a short word leaves over
        ("poly", "0x82F63B78u", "0x82F63B79u"),
    ] {
        let Some(o) = run(tag, Some((from, to))) else { return };
        assert_eq!(o.status.code(), Some(1), "{tag}: not found");
    }
}
