//! The wallpaper's login job comes to an installed system with an app update, as the empty battery's job does
//! (battery.rs): the helper writes it from its own copy. launchd reads an agent at each login, so nothing is loaded here,
//! and the job itself leaves alone an account whose wallpaper is the person's choice.

use crate::battery::put;
use anathema_rootapply::{WALLPAPER_JS, WALLPAPER_PLIST};
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

pub const PLIST: &str = "System/Library/LaunchAgents/net.summyt.anathema.wallpaper.plist";
const SCRIPT: &str = "Library/Anathema/anathema-wallpaper.js";

pub fn write_job(root: &Path) -> io::Result<()> {
    let dir = root.join("Library/Anathema");
    fs::create_dir_all(&dir)?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))?;
    // the script first, so that the job never names a file that is not there
    put(&root.join(SCRIPT), WALLPAPER_JS, 0o644)?;
    fs::create_dir_all(root.join("System/Library/LaunchAgents"))?;
    put(&root.join(PLIST), WALLPAPER_PLIST, 0o644)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_job_names_the_script_it_writes() {
        let t = tempfile::tempdir().unwrap();
        write_job(t.path()).unwrap();
        assert!(t.path().join(SCRIPT).is_file());
        assert!(fs::read_to_string(t.path().join(PLIST)).unwrap().contains(&format!("/{SCRIPT}")));
    }
}
