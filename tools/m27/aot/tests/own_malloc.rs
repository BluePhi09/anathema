//! The runtime's own allocations in a program that brings its own malloc, which is lifted code and runs on the same cpu_t:
//! the real rt/aot_abi.c and rt/aot_rt.c (tests/own_malloc). Needs clang and an x86_64 Linux host; elsewhere there is
//! nothing to run.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]
use std::path::Path;
use std::process::Command;

fn run(main: &str, more: &[&str]) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let cc = std::env::var("M27AOT_CC").unwrap_or_else(|_| "clang".into());
    if Command::new(&cc).arg("--version").output().is_err() {
        eprintln!("no {cc}: skipped");
        return;
    }
    let bin = std::env::temp_dir().join(format!("m27aot-own-malloc-{main}-{}", std::process::id()));
    let o = Command::new(&cc)
        .args(["--target=x86_64-linux-gnu", "-D_GNU_SOURCE", "-O2", "-w", "-Wno-error=incompatible-pointer-types", "-Wno-int-conversion"])
        .args(more)
        .args(["-no-pie", "-Wl,--unresolved-symbols=ignore-all", "-I"])
        .arg(root.join("tests/linux_rt"))
        .arg("-I")
        .arg(root.join("rt"))
        .args([root.join("tests/own_malloc").join(main), root.join("tests/own_malloc/zone.c"), root.join("rt/aot_x86.s")])
        .args(["-lm", "-pthread", "-o"])
        .arg(&bin)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let o = Command::new(&bin).output().unwrap();
    let _ = std::fs::remove_file(&bin);
    assert!(o.status.success(), "{}\n{}{}", o.status, String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}

#[test]
fn bridges_keep_the_registers() {
    run("abi.c", &["-rdynamic"]) /* it plays the libraries that the runtime asks dlsym for */
}

#[test]
fn lists_and_setjmp_keep_them_too() {
    run("rt.c", &[]);
}
