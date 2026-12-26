//! The job that switches sleep off where the display cannot come back from it (guest/anathema-sleep-switch.sh). Like the
//! battery job it is otherwise written only at installation, so the helper brings it to systems installed before it.

use crate::battery::put;
use anathema_rootapply::{SLEEP_PLIST, SLEEP_SH};
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

pub const LABEL: &str = "net.summyt.anathema.sleep-switch";
pub const PLIST: &str = "System/Library/LaunchDaemons/net.summyt.anathema.sleep-switch.plist";
const SCRIPT: &str = "Library/Anathema/anathema-sleep-switch";

/// True when launchd has to load the job: its plist was written.
pub fn write_job(root: &Path) -> io::Result<bool> {
    let dir = root.join("Library/Anathema");
    fs::create_dir_all(&dir)?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))?;
    put(&root.join(SCRIPT), SLEEP_SH, 0o755)?;
    put(&root.join(PLIST), SLEEP_PLIST, 0o644)
}

/// Loading runs it once, now. Never `bootout` first, see battery::load.
pub fn load(mut launchctl: impl FnMut(&[&str]) -> bool) -> bool {
    launchctl(&["bootstrap", "system", &format!("/{PLIST}")])
}
