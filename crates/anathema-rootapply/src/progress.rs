//! Apple's Installer Progress service on a Mac that is updated in place. Up to 0.1.3 the installer switched its job off
//! (renamed it to OFF), since then it only keeps it from starting at boot: Migration Assistant needs the service. The file is
//! Apple's, so no update carries it: each Mac makes it from the one it has.

use crate::pl;
use anyhow::{Context, Result};
#[cfg(unix)]
pub use on_a_mac::{find, Found};

pub const JOB: &str = "/System/Library/LaunchDaemons/com.apple.InstallerProgress.plist";
pub const OFF: &str = "/System/Library/LaunchDaemons/com.apple.InstallerProgress.plist.off";
/// calls what finishes a transfer. With the service and without this script Migration Assistant restarts the Mac for ever
pub const SCRIPT: &str = "/usr/libexec/init_featureflags";
/// An update brings all three or none.
pub const TOGETHER: [&str; 3] = [JOB, OFF, SCRIPT];

/// None: nothing to change.
pub fn on_demand(job: &[u8]) -> Result<Option<Vec<u8>>> {
    let (mut v, bin) = pl::load(job)?;
    let changed = pl::remove_key(pl::dict_mut(&mut v).context("the job is not a dict")?, "RunAtLoad");
    Ok(if changed { Some(pl::dump(&v, bin)?) } else { None })
}

/// The installer, which also runs on Windows, needs none of this.
#[cfg(unix)]
mod on_a_mac {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::io::{self, Read};
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    use std::path::Path;

    const MOST: u64 = 1 << 16;

    #[derive(Debug, PartialEq, Eq)]
    pub enum Found {
        /// the job as switched off, to be made from these bytes
        Off(Vec<u8>),
        /// the finished job, these bytes
        Done(Vec<u8>),
    }

    pub(super) fn hash(b: &[u8]) -> String {
        Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
    }

    /// A plain file of root's own (in the tests: of whoever runs them), read through no link; None: there is none.
    fn read(p: &Path) -> Result<Option<Vec<u8>>, String> {
        // also not waiting for the other end of a pipe
        let f = match fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(p) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            f => f.map_err(|e| e.to_string())?,
        };
        let m = f.metadata().map_err(|e| e.to_string())?;
        // SAFETY: no arguments
        if !m.is_file() || m.uid() != unsafe { libc::geteuid() } || m.nlink() != 1 || m.mode() & 0o022 != 0 || m.len() > MOST {
            return Err("not a plain file of root's own".into());
        }
        let mut b = Vec::new();
        f.take(MOST + 1).read_to_end(&mut b).map_err(|e| e.to_string())?;
        Ok(Some(b))
    }

    /// What there is on the system at `root`. `off`: the hashes the switched off job may have, `new`: the finished one's, both from
    /// the update's signed list. Err: something else, and why; the update then leaves [`TOGETHER`] alone.
    pub fn find(root: &Path, off: &[String], new: &str) -> Result<Found, String> {
        let at = |p: &str| root.join(&p[1..]);
        let folder = at(JOB).parent().unwrap().to_path_buf();
        let real = fs::canonicalize(root).map_err(|e| e.to_string())?.join(folder.strip_prefix(root).unwrap());
        if fs::canonicalize(&folder).ok() != Some(real) {
            return Err("its folder is not where it should be".into());
        }
        let (job, old) = (read(&at(JOB)).map_err(|e| format!("{JOB}: {e}"))?, read(&at(OFF)).map_err(|e| format!("{OFF}: {e}"))?);
        if old.as_ref().is_some_and(|b| !off.contains(&hash(b))) {
            return Err(format!("{OFF}: not the file of a released version"));
        }
        match (job, old) {
            (Some(b), _) if hash(&b) == new => Ok(Found::Done(b)),
            (Some(_), _) => Err(format!("{JOB}: there already")),
            (None, Some(b)) => Ok(Found::Off(b)),
            (None, None) => Err(format!("{OFF}: not on this Mac")),
        }
    }

    impl Found {
        pub fn finished(self) -> Result<Vec<u8>> {
            match self {
                Found::Done(b) => Ok(b),
                Found::Off(b) => on_demand(&b)?.context("the switched off job starts nothing at boot"),
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::on_a_mac::hash;
    use super::*;
    use std::fs;
    use std::os::unix::fs::{symlink, PermissionsExt};

    const APPLES: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>Label</key><string>ip</string><key>RunAtLoad</key><true/></dict></plist>\n";

    #[test]
    fn only_the_released_file_is_used() {
        let d = std::env::temp_dir().join(format!("rootapply-t-progress-{}", std::process::id()));
        let (job, off, away) = (d.join(&JOB[1..]), d.join(&OFF[1..]), d.join("away"));
        fs::create_dir_all(job.parent().unwrap()).unwrap();
        let made = on_demand(APPLES.as_bytes()).unwrap().unwrap();
        assert!(!String::from_utf8_lossy(&made).contains("RunAtLoad") && on_demand(&made).unwrap().is_none());
        let (known, new) = ([hash(b"another version's"), hash(APPLES.as_bytes())], hash(&made));
        let find = || find(&d, &known, &new);

        assert!(find().unwrap_err().ends_with(".off: not on this Mac"));
        fs::write(&off, APPLES).unwrap();
        assert!(find().unwrap().finished().unwrap() == made);
        // the update is there already
        fs::write(&job, &made).unwrap();
        assert!(find().unwrap() == Found::Done(made.clone()));
        fs::rename(&off, &away).unwrap();
        assert!(find().unwrap().finished().unwrap() == made);
        // somebody else's in either place
        fs::write(&job, "x").unwrap();
        assert!(find().unwrap_err().ends_with("there already"));
        fs::remove_file(&job).unwrap();
        fs::write(&off, format!("{APPLES} ")).unwrap();
        assert!(find().unwrap_err().ends_with("not the file of a released version"));
        fs::remove_file(&off).unwrap();
        // the right bytes behind a link, under a second name, for others to write, in another folder
        symlink(&away, &off).unwrap();
        assert!(find().is_err());
        fs::remove_file(&off).unwrap();
        fs::hard_link(&away, &off).unwrap();
        assert!(find().unwrap_err().ends_with("not a plain file of root's own"));
        fs::remove_file(&off).unwrap();
        fs::write(&off, APPLES).unwrap();
        fs::set_permissions(&off, fs::Permissions::from_mode(0o666)).unwrap();
        assert!(find().is_err());
        fs::set_permissions(&off, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(find().is_ok());
        let (folder, moved) = (job.parent().unwrap(), d.join("System/Library/moved"));
        fs::rename(folder, &moved).unwrap();
        symlink(&moved, folder).unwrap();
        assert!(find().unwrap_err().contains("folder"));
        fs::remove_dir_all(&d).unwrap();
    }
}
