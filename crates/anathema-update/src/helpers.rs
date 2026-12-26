//! Installations up to 0.1.3 have the programs launchd runs as root in /usr/local/sbin, which Homebrew hands to the
//! user: whoever runs as that user could replace one and be root at the next start. They move to /Library/Anathema,
//! which only root can write. What is written there is this helper's own copy, never the file that was lying in
//! /usr/local. Only an app update brings a new helper to an installed system; system updates touch the ESP alone.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

const OLD: &str = "/usr/local/sbin/anathema-";
const NEW: &str = "/Library/Anathema/anathema-";

macro_rules! guest {
    ($f:literal) => {
        include_bytes!(concat!("../../../tools/m27/r273/pipeline/guest/", $f))
    };
}
const HELPERS: [(&str, &[u8]); 4] = [
    ("bootfix", guest!("anathema-bootfix.sh")),
    ("datavol", guest!("anathema-datavol.sh")),
    ("btstub", guest!("anathema-btstub")),
    ("sustub", guest!("anathema-sustub")),
];
/// Every file that names one of them by path, and the launchd job that file defines.
const NAMING: [(&str, Option<&str>); 5] = [
    ("usr/libexec/init_featureflags", None),
    ("Library/LaunchDaemons/com.anathema.bootfix.plist", Some("com.anathema.bootfix")),
    ("System/Library/LaunchDaemons/com.anathema.bootfix.plist", Some("com.anathema.bootfix")),
    ("System/Library/LaunchDaemons/com.anathema.btstub.plist", Some("com.anathema.btstub")),
    ("System/Library/LaunchDaemons/com.anathema.sustub.plist", Some("com.anathema.sustub")),
];

/// The jobs that installations up to 0.1.3 have in /Library/LaunchDaemons, where Settings lists each as a login item
/// of an "Unknown Developer" that the person can switch off: the update helper's own job among them.
const JOBS: [&str; 8] = [
    "com.anathema.bootfix",
    "com.anathema.bootlog",
    "com.anathema.necp",
    "com.anathema.netdetect",
    "net.summyt.anathema.battery-empty",
    "net.summyt.anathema.driver",
    "net.summyt.anathema.metalshaders",
    "net.summyt.anathema.updater",
];

fn job_file(root: &Path, dir: &str, label: &str) -> std::path::PathBuf {
    root.join(format!("{dir}LaunchDaemons/{label}.plist"))
}

/// Moves them to /System/Library/LaunchDaemons. launchd reads a job's file only when it loads it, so nothing that runs
/// changes. The new file is on the disk before the old one goes: a power cut leaves one of them or both, and of two
/// with one label launchd loads one. When both are there the one in /System stays: it is whole (renamed into place)
/// and whoever writes jobs now writes there.
pub fn move_jobs(root: &Path) -> io::Result<()> {
    for label in JOBS {
        let (old, new) = (job_file(root, "Library/", label), job_file(root, "System/Library/", label));
        if !old.symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        if !new.symlink_metadata().is_ok_and(|m| m.is_file()) {
            let dir = root.join("System/Library/LaunchDaemons");
            fs::create_dir_all(&dir)?;
            put(&new, &fs::read(&old)?, 0o644)?;
            fs::File::open(&dir)?.sync_all()?;
        }
        fs::remove_file(old)?;
    }
    Ok(())
}

/// Before a system update is taken back: the earlier version has its jobs in /Library, and the files an update added
/// go with it, the ones in /System among them. Copies stay there so that the update helper is never without a job.
pub fn jobs_back(root: &Path) -> io::Result<()> {
    for label in JOBS {
        let (old, new) = (job_file(root, "Library/", label), job_file(root, "System/Library/", label));
        if new.symlink_metadata().is_ok_and(|m| m.is_file()) {
            let dir = root.join("Library/LaunchDaemons");
            fs::create_dir_all(&dir)?;
            put(&old, &fs::read(&new)?, 0o644)?;
            fs::File::open(&dir)?.sync_all()?;
        }
    }
    Ok(())
}

/// A new file beside `to`, then a rename: a start never finds half a file or none.
fn put(to: &Path, data: &[u8], mode: u32) -> io::Result<()> {
    let tmp = to.with_extension("anathema-new");
    fs::write(&tmp, data)?;
    fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
    fs::File::open(&tmp)?.sync_all()?;
    fs::rename(&tmp, to)
}

/// Whether launchd still has a job loaded that runs a program from the old place. `print` is `launchctl print` of one
/// job, empty for a job that isn't loaded; when it can't be asked, the answer is yes.
pub fn old_path_loaded(print: impl Fn(&str) -> io::Result<String>) -> bool {
    NAMING.iter().filter_map(|(_, label)| *label).any(|label| print(label).map_or(true, |t| t.contains(OLD)))
}

/// launchd reads the changed jobs at the next start, and until then starts them from the old place again (bootfix every
/// five minutes, the stubs when they are next asked for). So the old files stay while `old_loaded` and go at a later run.
/// Nothing is removed unless everything before it worked, so a failure leaves the system as it was able to start.
pub fn move_root_helpers(root: &Path, old_loaded: bool) -> io::Result<()> {
    // the installer stick's job, left on installed systems: it runs a script from /usr/local/m27 at every start
    if root.join("usr/local/m27/installer-mode").symlink_metadata().is_err() {
        let job = root.join("Library/LaunchDaemons/m27.installer.plist");
        if job.symlink_metadata().is_ok() {
            fs::remove_file(job)?;
            for f in ["m27-installer-agent.sh", "install-to-disk.sh"] {
                let _ = fs::remove_file(root.join("usr/local/m27").join(f));
            }
            let _ = fs::remove_dir(root.join("usr/local/m27"));
        }
    }

    let old = |n: &str| root.join(format!("{}{n}", &OLD[1..]));
    if !HELPERS.iter().any(|(n, _)| old(n).symlink_metadata().is_ok()) {
        return Ok(());
    }
    let dir = root.join("Library/Anathema");
    fs::create_dir_all(&dir)?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))?;
    for (n, data) in HELPERS {
        put(&root.join(format!("{}{n}", &NEW[1..])), data, 0o755)?;
    }
    for (f, _) in NAMING {
        let p = root.join(f);
        let text = match fs::read_to_string(&p) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
        };
        if !text.contains(OLD) {
            continue;
        }
        let mode = fs::metadata(&p)?.permissions().mode() & 0o7777;
        put(&p, text.replace(OLD, NEW).as_bytes(), mode)?;
    }
    if old_loaded {
        return Ok(());
    }
    for (n, _) in HELPERS {
        match fs::remove_file(old(n)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_in(root: &Path, rel: &str, data: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, data).unwrap();
    }

    #[test]
    fn moves_the_jobs_where_settings_does_not_list_them() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        let (old, new) = (|l: &str| job_file(r, "Library/", l), |l: &str| job_file(r, "System/Library/", l));
        for l in JOBS {
            put_in(r, &format!("Library/LaunchDaemons/{l}.plist"), l);
        }
        put_in(r, "Library/LaunchDaemons/org.example.theirs.plist", "theirs");
        // a power cut between the two writes, or a system update that brought the new file and could not take the old
        put_in(r, "System/Library/LaunchDaemons/com.anathema.necp.plist", "newer");
        for _ in 0..2 {
            move_jobs(r).unwrap();
            for l in JOBS {
                assert!(!old(l).exists(), "{l}");
                assert_eq!(fs::read_to_string(new(l)).unwrap(), if l == "com.anathema.necp" { "newer" } else { l });
                assert_eq!(fs::metadata(new(l)).unwrap().permissions().mode() & 0o777, 0o644);
            }
        }
        assert!(old("org.example.theirs").exists() && !new("org.example.theirs").exists());
        // taking a system update back: a copy in the old place, whether or not the new one goes
        jobs_back(r).unwrap();
        for l in JOBS {
            assert!(old(l).exists() && new(l).exists(), "{l}");
        }
        move_jobs(r).unwrap();
        assert!(JOBS.iter().all(|l| !old(l).exists() && new(l).exists()));
    }

    #[test]
    fn moves_an_installation_out_of_usr_local() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        for (n, _) in HELPERS {
            put_in(r, &format!("usr/local/sbin/anathema-{n}"), "somebody else's");
        }
        for (f, _) in NAMING {
            put_in(r, f, "<string>/usr/local/sbin/anathema-datavol</string>");
        }
        put_in(r, "Library/LaunchDaemons/m27.installer.plist", "job");
        put_in(r, "usr/local/m27/m27-installer-agent.sh", "agent");
        // the start that moves them: launchd loaded the old paths before this helper ran
        let loaded = |l: &str| Ok(format!("program = /usr/local/sbin/anathema-{l}"));
        assert!(old_path_loaded(loaded));
        move_root_helpers(r, old_path_loaded(loaded)).unwrap();
        for (n, _) in HELPERS {
            assert!(r.join(format!("usr/local/sbin/anathema-{n}")).exists(), "{n}: a loaded job can still start it");
        }
        // the next start: jobs from the new place, one not loaded
        let next = |l: &str| Ok(if l.ends_with("sustub") { String::new() } else { "program = /Library/Anathema/x".into() });
        assert!(!old_path_loaded(next));
        assert!(old_path_loaded(|_| Err(io::Error::other("no launchctl"))));
        move_root_helpers(r, old_path_loaded(next)).unwrap();
        for (n, data) in HELPERS {
            assert_eq!(fs::read(r.join(format!("Library/Anathema/anathema-{n}"))).unwrap(), data);
            assert!(!r.join(format!("usr/local/sbin/anathema-{n}")).exists());
        }
        for (f, _) in NAMING {
            assert_eq!(fs::read_to_string(r.join(f)).unwrap(), "<string>/Library/Anathema/anathema-datavol</string>");
        }
        assert!(!r.join("usr/local/m27").exists() && !r.join("Library/LaunchDaemons/m27.installer.plist").exists());
        move_root_helpers(r, false).unwrap();
    }
}
