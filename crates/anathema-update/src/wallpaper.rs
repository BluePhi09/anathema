//! The wallpaper's login job comes to an installed system with an app update, as the empty battery's job does
//! (battery.rs): the helper writes it from its own copy. launchd reads an agent at each login, so nothing is loaded here,
//! and the job itself leaves alone an account whose wallpaper is the person's choice.

use crate::battery::put;
use anathema_rootapply::{LOGIN_HEIC, LOGIN_JPEG, LOGIN_PICTURE, WALLPAPER_JS, WALLPAPER_PLIST};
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

/// The login window's picture (LOGIN_PICTURE says why) on a system installed before the installer did it. Only Apple's own
/// link is changed: a picture somebody put there stays. True when it was changed.
pub fn login_picture(root: &Path) -> io::Result<bool> {
    let at = |p: &str| root.join(p.trim_start_matches('/'));
    let link = at(LOGIN_PICTURE);
    if !fs::read_link(&link).is_ok_and(|t| t == Path::new(LOGIN_HEIC)) || !at(LOGIN_JPEG).is_file() {
        return Ok(false);
    }
    // made beside it and moved over it: the login window never finds nothing there
    let new = link.with_extension("heic.new");
    if new.symlink_metadata().is_ok() {
        fs::remove_file(&new)?;
    }
    std::os::unix::fs::symlink(LOGIN_JPEG, &new)?;
    fs::rename(&new, &link)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_login_window_gets_the_jpeg_in_place_of_apples_link_only() {
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().unwrap();
        let at = |p: &str| t.path().join(&p[1..]);
        for f in [LOGIN_PICTURE, LOGIN_JPEG] {
            fs::create_dir_all(at(f).parent().unwrap()).unwrap();
        }
        let link = at(LOGIN_PICTURE);
        symlink(LOGIN_HEIC, &link).unwrap();
        // without the JPEG the link stays: a grey login window is better than a link to nothing
        assert!(!login_picture(t.path()).unwrap());
        assert_eq!(fs::read_link(&link).unwrap(), Path::new(LOGIN_HEIC));
        fs::write(at(LOGIN_JPEG), "jpeg").unwrap();
        // left over from a start that was cut off
        symlink("/nowhere", link.with_extension("heic.new")).unwrap();
        assert!(login_picture(t.path()).unwrap());
        assert_eq!(fs::read_link(&link).unwrap(), Path::new(LOGIN_JPEG));
        assert!(link.with_extension("heic.new").symlink_metadata().is_err());
        assert!(!login_picture(t.path()).unwrap());
        // somebody's own picture
        fs::remove_file(&link).unwrap();
        fs::write(&link, "own").unwrap();
        assert!(!login_picture(t.path()).unwrap());
        assert_eq!(fs::read(&link).unwrap(), b"own");
    }

    #[test]
    fn the_job_names_the_script_it_writes() {
        let t = tempfile::tempdir().unwrap();
        write_job(t.path()).unwrap();
        assert!(t.path().join(SCRIPT).is_file());
        assert!(fs::read_to_string(t.path().join(PLIST)).unwrap().contains(&format!("/{SCRIPT}")));
    }
}
