//! The battery driver comes to an installed system with a system update, which touches the ESP alone; the job that
//! shuts the PC down when the driver says the battery is empty is otherwise written only at installation. An app update
//! replaces this helper, so the helper writes the job, from its own copy, whenever it is missing or different.

use crate::state::write_atomic;
use anathema_rootapply::{BATTERY_PLIST, BATTERY_SH};
use std::fs;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

pub const LABEL: &str = "net.summyt.anathema.battery-empty";
pub const PLIST: &str = "System/Library/LaunchDaemons/net.summyt.anathema.battery-empty.plist";
const SCRIPT: &str = "Library/Anathema/anathema-battery-empty";

/// Writes `text` at `to` unless a plain file with that content and mode is there. True if it wrote.
pub(crate) fn put(to: &Path, text: &str, mode: u32) -> io::Result<bool> {
    // a Windows checkout may hold CRLF line ends, and /bin/sh would not run that
    put_bytes(to, text.replace("\r\n", "\n").as_bytes(), mode)
}

pub(crate) fn put_bytes(to: &Path, data: &[u8], mode: u32) -> io::Result<bool> {
    let same = fs::symlink_metadata(to).is_ok_and(|m| m.is_file() && m.mode() & 0o7777 == mode)
        && fs::read(to).is_ok_and(|d| d == data);
    if !same {
        write_atomic(to, data, mode)?;
    }
    Ok(!same)
}

/// True when launchd has to load the job (again): its plist was written. The script alone is read at its next start.
pub fn write_job(root: &Path) -> io::Result<bool> {
    let dir = root.join("Library/Anathema");
    fs::create_dir_all(&dir)?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))?;
    // the script first, so that the job never names a file that is not there
    put(&root.join(SCRIPT), BATTERY_SH, 0o755)?;
    put(&root.join(PLIST), BATTERY_PLIST, 0o644)
}

/// Asks launchd for the job now; a job it already has keeps its old plist until the next start. Never `bootout` first:
/// SIP refuses it for jobs in /System/Library/LaunchDaemons, and launchd then does not start that job again once it
/// ended. `launchctl` runs the command and says whether it succeeded.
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

    #[test]
    fn writes_only_what_is_missing_or_different() {
        let t = tempfile::tempdir().unwrap();
        let (r, mode) = (t.path(), |p: &Path| fs::metadata(p).unwrap().mode() & 0o7777);
        let (sh, plist) = (r.join(SCRIPT), r.join(PLIST));
        assert!(write_job(r).unwrap());
        assert_eq!((mode(&sh), mode(&plist), mode(&r.join("Library/Anathema"))), (0o755, 0o644, 0o755));
        let inode = |p: &Path| fs::metadata(p).unwrap().ino();
        let before = (inode(&sh), inode(&plist));
        assert!(!write_job(r).unwrap());
        assert_eq!((inode(&sh), inode(&plist)), before);
        // an older script: replaced, and launchd has nothing to read again
        fs::write(&sh, "old").unwrap();
        assert!(!write_job(r).unwrap());
        assert!(fs::read_to_string(&sh).unwrap().starts_with("#!/bin/bash\n"));
        fs::set_permissions(&sh, fs::Permissions::from_mode(0o777)).unwrap();
        fs::write(&plist, "old").unwrap();
        assert!(write_job(r).unwrap());
        assert_eq!(mode(&sh), 0o755);
        assert!(fs::read_to_string(&plist).unwrap().contains(LABEL));
    }
}
