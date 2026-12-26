//! The job that starts airportd anew when a Wi-Fi card has come back (tools/m27/r273/wifireturn) comes to an installed
//! system with an app update, as the empty battery's job does (battery.rs): the helper writes it from its own copy.

use crate::battery::{put, put_bytes};
use anathema_rootapply::{WIFI_RETURN, WIFI_RETURN_PLIST};
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

pub const LABEL: &str = "net.summyt.anathema.wifi-return";
pub const PLIST: &str = "System/Library/LaunchDaemons/net.summyt.anathema.wifi-return.plist";
const PROGRAM: &str = "Library/Anathema/anathema-wifi-return";

/// True when launchd has to load the job. macOS lets nobody unload a job that lies in /System/Library/LaunchDaemons,
/// so a newer program or job file is used from the next start on.
pub fn write_job(root: &Path) -> io::Result<bool> {
    let dir = root.join("Library/Anathema");
    fs::create_dir_all(&dir)?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))?;
    // the program first, so that the job never names a file that is not there
    put_bytes(&root.join(PROGRAM), WIFI_RETURN, 0o755)?;
    put(&root.join(PLIST), WIFI_RETURN_PLIST, 0o644)
}

/// Asks launchd for the job now, and never boots out one it has: see [`crate::battery::load`].
pub fn load(mut launchctl: impl FnMut(&[&str]) -> bool) -> bool {
    launchctl(&["bootstrap", "system", &format!("/{PLIST}")])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loading_only_bootstraps() {
        let mut calls = Vec::new();
        assert!(!load(|args| {
            calls.push(args.join(" "));
            false
        }));
        assert_eq!(calls, [format!("bootstrap system /{PLIST}")]);
    }
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn writes_only_what_is_missing_or_different() {
        let t = tempfile::tempdir().unwrap();
        let (r, mode) = (t.path(), |p: &Path| fs::metadata(p).unwrap().mode() & 0o7777);
        let (program, plist) = (r.join(PROGRAM), r.join(PLIST));
        assert!(write_job(r).unwrap());
        assert_eq!((mode(&program), mode(&plist), mode(&r.join("Library/Anathema"))), (0o755, 0o644, 0o755));
        let text = fs::read_to_string(&plist).unwrap();
        assert!(text.contains(&format!("<string>/{PROGRAM}</string>")) && text.contains(&format!("<string>{LABEL}</string>")));
        assert!(!write_job(r).unwrap());
        // a newer program alone is no reason to load the job, which would fail
        fs::write(&program, "old").unwrap();
        assert!(!write_job(r).unwrap());
        assert_eq!(fs::read(&program).unwrap(), WIFI_RETURN);
        fs::write(&plist, "old").unwrap();
        assert!(write_job(r).unwrap());
        assert!(!write_job(r).unwrap());
    }
}
