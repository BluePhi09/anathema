//! Tests that need a file `cargo test` doesn't have (Apple's kernel, a kext collection, a built loader). Without it they
//! can't run, and must not look as if they had: each says "SKIPPED: needs ..." past the harness, which hides the output of
//! tests that pass, and the test program ends with their number. With `ANATHEMA_NEED_ALL=1` a missing file is a failure.

use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};

static SKIPPED: AtomicUsize = AtomicUsize::new(0);

extern "C" {
    fn atexit(f: extern "C" fn()) -> i32;
}

extern "C" fn count() {
    let n = SKIPPED.load(Ordering::SeqCst);
    let _ = writeln!(std::io::stderr(), "\n{n} SKIPPED in this test program, they checked nothing (ANATHEMA_NEED_ALL=1 makes them fail)");
}

/// The path in the variable `var`, or a skipped test: then the caller returns. A relative one is taken from the workspace root.
pub fn needs(var: &str, what: &str) -> Option<String> {
    if let Some(v) = std::env::var(var).ok().filter(|v| !v.is_empty()) {
        let absolute = std::path::Path::new(&v).is_absolute();
        return Some(if absolute { v } else { format!("{}/../../{v}", env!("CARGO_MANIFEST_DIR")) });
    }
    let thread = std::thread::current();
    let said = format!("SKIPPED: needs {what} in {var} ({})", thread.name().unwrap_or("?"));
    assert!(std::env::var_os("ANATHEMA_NEED_ALL").is_none(), "{said}");
    if SKIPPED.fetch_add(1, Ordering::SeqCst) == 0 {
        unsafe { atexit(count) };
    }
    let _ = writeln!(std::io::stderr(), "{said}");
    None
}
