//! The job that keeps audiomxd from spinning at the login window, for systems installed before it (battery.rs does the
//! same for the empty battery's).

use crate::battery::put;
use anathema_rootapply::{LOGIN_AUDIO_PL, LOGIN_AUDIO_PLIST};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::{fs, io};

pub const LABEL: &str = "net.summyt.anathema.login-audio";
pub const PLIST: &str = "System/Library/LaunchDaemons/net.summyt.anathema.login-audio.plist";
const SCRIPT: &str = "Library/Anathema/anathema-login-audio";

/// True when the plist was written, so launchd may not know the job yet.
pub fn write_job(root: &Path) -> io::Result<bool> {
    let dir = root.join("Library/Anathema");
    fs::create_dir_all(&dir)?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))?;
    put(&root.join(SCRIPT), LOGIN_AUDIO_PL, 0o755)?;
    put(&root.join(PLIST), LOGIN_AUDIO_PLIST, 0o644)
}

/// Asks launchd for the job now, and never boots out one it has: SIP refuses that, and launchd then drops the job for good
/// when it ends. An older one that runs goes on until the next start.
pub fn load(mut launchctl: impl FnMut(&[&str]) -> bool) -> bool {
    launchctl(&["bootstrap", "system", &format!("/{PLIST}")])
}
