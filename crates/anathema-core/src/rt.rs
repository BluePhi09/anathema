//! The runtime objects every recompiled binary embeds (m27aot's rt/*.o) must be a pinned set that passed m27aot's
//! release check.
//!
//! Until 2026-12-26 only a set marked `built macos-sdk` was taken: a system with the first SDK-free runtime had stopped
//! before login (boot 8, 2026-12-12). What differed were large frames without stack probes and other libc imports. The
//! word is gone; `m27aot --check-rt-release` now looks for those faults in the objects themselves, here, on every
//! build, so it does not matter which system they were built on (tools/m27/aot/src/rtsyms.rs).
//!
//! rt.manifest, written by tools/m27/rt-manifest.sh:
//!   format 2
//!   commit <40 hex digits of the anathema commit the objects were built from>
//!   sha256 <hex> <file name>        (one line each for the .o files and rt.stamp)

use crate::{ev, fail};
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::path::Path;

pub const FILES: [&str; 10] = ["aot_rt.c.o", "aot_abi.c.o", "aot_eh.c.o", "aot_x86.s.o", "aot_cxx.cpp.o", "aot_swlayout.c.o", "aot_swhook.c.o", "aot_addm.c.o", "aot_spatial.s.o", "rt.stamp"];

/// Checks a clang for m27aot: version 17 or newer, and its own headers (stdint.h, stddef.h) where the generated code
/// looks for them (`-print-resource-dir`/include). Returns the version.
pub fn check_clang(clang: &Path) -> Result<String> {
    use anyhow::Context;
    let run = |arg: &str| -> Result<String> {
        let o = std::process::Command::new(clang).arg(arg).output().with_context(|| format!("running {}", clang.display()))?;
        anyhow::ensure!(o.status.success(), "{} {arg} failed", clang.display());
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let version = run("-dumpversion")?;
    let major: u32 = version.split('.').next().and_then(|m| m.parse().ok()).with_context(|| format!("{}: unreadable version {version:?}", clang.display()))?;
    anyhow::ensure!(major >= 17, "{} is clang {version}; m27aot needs 17 or newer", clang.display());
    let inc = std::path::PathBuf::from(run("-print-resource-dir")?).join("include");
    for h in ["stdint.h", "stddef.h"] {
        anyhow::ensure!(inc.join(h).is_file(), "{} has no {h} in {}", clang.display(), inc.display());
    }
    Ok(version)
}

/// Checks `dir` (the assets' rt folder) and has `m27aot`, the one that will link it, look at the objects. `dev` only
/// downgrades a failure to a warning (for building the runtime yourself on a development machine); the shipped
/// installer never passes it.
pub fn verify(dir: &Path, m27aot: &Path, dev: bool) -> Result<()> {
    match check(dir).and_then(|c| fit(m27aot, dir).map(|()| c)) {
        Ok(commit) => {
            ev::log(format!("runtime objects: commit {commit}, checked"));
            Ok(())
        }
        Err(why) if dev => {
            ev::warn(format!("the runtime objects are not fit for a release ({why}); continuing because of --allow-dev-rt. Do not ship a system built this way"));
            Ok(())
        }
        Err(why) => fail(
            "rt",
            format!("the runtime objects in {} cannot be used: {why}", dir.display()),
            "the installer must ship the rt folder made by tools/m27/rt-manifest.sh from the same sources as its m27aot",
        ),
    }
}

/// m27aot's own look at the objects. An m27aot that does not know the question refuses it, which is a no too.
fn fit(m27aot: &Path, dir: &Path) -> std::result::Result<(), String> {
    let o = std::process::Command::new(m27aot).arg("--check-rt-release").arg(dir).output().map_err(|e| format!("{}: {e}", m27aot.display()))?;
    let said = String::from_utf8_lossy(&o.stderr);
    // the success line too: a program that ignores the option and ends with 0 has checked nothing
    if o.status.success() && String::from_utf8_lossy(&o.stdout).contains("fit for a release") { Ok(()) } else { Err(format!("m27aot --check-rt-release: {}", said.trim())) }
}

/// The short hash of the commit the runtime objects in `dir` were built from, for the image's install.json: the same
/// on every host that builds from the same assets.
pub(crate) fn commit(dir: &Path) -> String {
    check(dir).map(|c| c[..8].to_string()).unwrap_or_else(|_| "unknown".into())
}

/// The pinned commit when `dir` holds a verified set, otherwise what is wrong with it.
fn check(dir: &Path) -> std::result::Result<String, String> {
    let manifest = std::fs::read_to_string(dir.join("rt.manifest")).map_err(|_| "rt.manifest is missing".to_string())?;
    let (mut format, mut commit) = (None, None);
    let mut sums = std::collections::HashMap::new();
    for line in manifest.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts.as_slice() {
            ["format", v] => format = Some(*v),
            ["commit", v] => commit = Some(*v),
            ["sha256", h, f] => {
                sums.insert(f.to_string(), h.to_string());
            }
            _ => return Err(format!("unreadable manifest line {line:?}")),
        }
    }
    // format 1 named the system it was built on instead of being checked
    if format != Some("2") {
        return Err("rt.manifest is not format 2 (make the folder again with tools/m27/rt-manifest.sh)".into());
    }
    let commit = commit.filter(|c| c.len() == 40 && c.bytes().all(|b| b.is_ascii_hexdigit())).ok_or("commit is not a 40 digit hash")?;
    for f in FILES {
        let want = sums.get(f).ok_or_else(|| format!("{f} has no checksum in rt.manifest"))?;
        let bytes = std::fs::read(dir.join(f)).map_err(|_| format!("{f} is missing"))?;
        let got: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        if &got != want {
            return Err(format!("{f} does not match its checksum"));
        }
    }
    Ok(commit.to_string())
}

#[cfg(test)]
mod tests {

    #[test]
    fn clang_checks() {
        // the host's clang, when there is one (CI and the Linux build machine have it)
        if let Ok(o) = std::process::Command::new("clang").arg("-dumpversion").output() {
            if o.status.success() {
                assert!(super::check_clang(std::path::Path::new("clang")).is_ok());
            }
        }
        assert!(super::check_clang(std::path::Path::new("/nonexistent/clang")).is_err());
    }
    use super::*;

    fn set(dir: &Path, tamper: bool) {
        let mut m = format!("format 2\n# compiler: x\ncommit {}\n", "a".repeat(40));
        for f in FILES {
            let body = format!("contents of {f}");
            std::fs::write(dir.join(f), if tamper && f == "aot_rt.c.o" { "changed".to_string() } else { body.clone() }).unwrap();
            let h: String = Sha256::digest(body.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
            m.push_str(&format!("sha256 {h} {f}\n"));
        }
        std::fs::write(dir.join("rt.manifest"), m).unwrap();
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("anathema-rt-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// An object m27aot links that is in neither list ships without a checksum, or not at all.
    #[test]
    fn every_object_m27aot_links_is_pinned() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let main = std::fs::read_to_string(root.join("tools/m27/aot/src/main.rs")).unwrap();
        let list = main.lines().find(|l| l.starts_with("const RT_FILES")).unwrap().split_once("= [").unwrap().1;
        let mut want: Vec<String> = list.split('"').skip(1).step_by(2).map(|f| format!("{f}.o")).collect();
        want.push("rt.stamp".into());
        want.sort();
        let sorted = |i: &mut dyn Iterator<Item = &str>| {
            let mut v: Vec<String> = i.map(String::from).collect();
            v.sort();
            v
        };
        assert_eq!(sorted(&mut FILES.into_iter()), want);
        let sh = std::fs::read_to_string(root.join("tools/m27/rt-manifest.sh")).unwrap();
        let files = sh.lines().find_map(|l| l.strip_prefix("files=(")).unwrap().trim_end_matches(')');
        assert_eq!(sorted(&mut files.split_whitespace()), want);
    }

    /// Stands in for m27aot: says `out` and ends with `code`.
    #[cfg(unix)]
    fn tool(dir: &Path, out: &str, code: u32) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join("tool");
        std::fs::write(&p, format!("#!/bin/sh\n[ \"$1\" = --check-rt-release ] && [ -f \"$2/aot_rt.c.o\" ] || exit 9\necho '{out}'\necho 'why not' >&2\nexit {code}\n")).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[cfg(unix)]
    #[test]
    fn a_pinned_set_passes_only_when_m27aot_says_so() {
        let d = tmp("ok");
        set(&d, false);
        assert_eq!(check(&d).unwrap(), "a".repeat(40));
        verify(&d, &tool(&d, "runtime objects: fit for a release", 0), false).unwrap();
        for (out, code) in [("fit for a release", 1), ("", 0)] {
            let t = tool(&d, out, code);
            let err = verify(&d, &t, false).unwrap_err();
            let f = err.downcast_ref::<crate::Fail>().unwrap();
            assert_eq!(f.code, "rt");
            assert!(err.to_string().contains("why not"), "{err}");
            verify(&d, &t, true).unwrap();
        }
        assert!(verify(&d, Path::new("/nonexistent/m27aot"), false).is_err());
    }

    #[test]
    fn old_changed_or_unpinned_sets_fail() {
        let d = tmp("old");
        set(&d, false);
        let m = std::fs::read_to_string(d.join("rt.manifest")).unwrap().replace("format 2", "format 1\nbuilt macos-sdk");
        std::fs::write(d.join("rt.manifest"), m).unwrap();
        assert!(check(&d).is_err(), "the word alone is no proof any more");

        let d = tmp("tamper");
        set(&d, true);
        assert!(check(&d).unwrap_err().contains("aot_rt.c.o"));

        let d = tmp("nomanifest");
        set(&d, false);
        std::fs::remove_file(d.join("rt.manifest")).unwrap();
        assert!(check(&d).unwrap_err().contains("missing"));
    }
}
