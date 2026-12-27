//! The job that switches sleep off where the display cannot come back from it (guest/anathema-sleep-switch.sh). Like the
//! battery job it is otherwise written only at installation, so the helper brings it to systems installed before it.

use crate::battery::put;
use crate::state::write_atomic;
use anathema_rootapply::{SLEEP_PLIST, SLEEP_SH};
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

pub const LABEL: &str = "net.summyt.anathema.sleep-switch";
pub const PLIST: &str = "System/Library/LaunchDaemons/net.summyt.anathema.sleep-switch.plist";
const SCRIPT: &str = "Library/Anathema/anathema-sleep-switch";
/// whose the setting is, in the script's words
const MARK: &str = "Library/Anathema/anathema-sleep-switch.mark";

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

/// An undone update takes the job with it, and nobody else would switch sleep on again: the setting goes back when the mark
/// says it is ours, and stays when it is the person's. `pmset` runs the command and gives its output if it succeeded.
/// Cut short, it can be run again. True: sleep was switched on.
pub fn take_back(root: &Path, before_write: &dyn Fn(), pmset: &dyn Fn(&[&str]) -> Option<String>) -> Result<bool, String> {
    let at = root.join(MARK);
    let text = match fs::read_to_string(&at) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
        t => t.map_err(|e| e.to_string())?,
    };
    let whose = text.split_whitespace().next();
    if !matches!(whose, Some("set" | "setting")) {
        return Ok(false);
    }
    let out = pmset(&["-g"]).ok_or("pmset does not answer")?;
    // it may list the setting only while it is on
    let on = out.lines().any(|l| l.split_whitespace().collect::<Vec<_>>() == ["SleepDisabled", "1"]);
    if !on && whose == Some("set") {
        return Ok(false); // switched off by hand since: the mark tells the job so
    }
    if on {
        // as the script does: a cut from here on must not look like the person's hand
        before_write();
        write_atomic(&at, b"setting\n", 0o644).map_err(|e| e.to_string())?;
        before_write();
        pmset(&["-a", "disablesleep", "0"]).ok_or("pmset failed")?;
    }
    before_write();
    fs::remove_file(&at).map_err(|e| e.to_string())?;
    Ok(on)
}
