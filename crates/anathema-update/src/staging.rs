//! kernelmanagerd copies drivers from folders it does not count as protected to /Library/StagedExtensions, under their
//! full path. On our installations that folder itself isn't protected either, so each time it looks through all drivers
//! it copies its own copies once more, one level deeper, until the paths reach the system's limit (37 levels).
//! The asking stopped with autofs in the kernel collection; this removes the levels an installed system already has.
//! Only the copies of copies go. The first level is what macOS works with and stays.

use crate::state::{log_line, Paths};
use std::ffi::CStr;
use std::fs;
use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

const STAGED: [&str; 2] = ["Library", "StagedExtensions"];

/// Anything in there that kernelmanagerd would not have made: another owner, another drive, a device or a socket.
/// By open folders and names, not by paths: the deepest copies have paths longer than the system takes (1024).
fn foreign(dir: OwnedFd, uid: u32, dev: libc::dev_t) -> io::Result<Option<String>> {
    // SAFETY: the stream takes the descriptor over, and closedir below ends both
    let stream = unsafe { libc::fdopendir(dir.as_raw_fd()) };
    if stream.is_null() {
        return Err(io::Error::last_os_error());
    }
    let fd = dir.into_raw_fd();
    let mut found = Ok(None);
    loop {
        // SAFETY: an open stream; the entry is copied before the next call
        let entry = unsafe { libc::readdir(stream) };
        if entry.is_null() {
            break;
        }
        // SAFETY: readdir ends the name with a zero byte
        let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }.to_owned();
        if matches!(name.to_bytes(), b"." | b"..") {
            continue;
        }
        found = one(fd, &name, uid, dev);
        if !matches!(found, Ok(None)) {
            break;
        }
    }
    // SAFETY: opened above, closed once
    unsafe { libc::closedir(stream) };
    found
}

fn one(fd: i32, name: &CStr, uid: u32, dev: libc::dev_t) -> io::Result<Option<String>> {
    // SAFETY: zero is a valid stat, and the call fills it
    let mut m: libc::stat = unsafe { std::mem::zeroed() };
    // SAFETY: an open folder, a name with its zero byte
    if unsafe { libc::fstatat(fd, name.as_ptr(), &mut m, libc::AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let kind = m.st_mode & libc::S_IFMT;
    if m.st_uid != uid || m.st_dev != dev || !matches!(kind, libc::S_IFDIR | libc::S_IFREG | libc::S_IFLNK) {
        return Ok(Some(name.to_string_lossy().into_owned()));
    }
    if kind != libc::S_IFDIR {
        return Ok(None);
    }
    // SAFETY: as above; the new descriptor has one owner
    let sub = unsafe { libc::openat(fd, name.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC) };
    if sub < 0 {
        return Err(io::Error::last_os_error());
    }
    foreign(unsafe { OwnedFd::from_raw_fd(sub) }, uid, dev)
}

/// Removes /Library/StagedExtensions/Library/StagedExtensions below `root`. True if there was one.
fn clear(root: &Path) -> io::Result<bool> {
    let top = root.symlink_metadata()?;
    let mut dir = root.to_path_buf();
    for part in STAGED.iter().chain(&STAGED) {
        dir.push(part);
        let m = match dir.symlink_metadata() {
            Ok(m) => m,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        };
        // never through a link, and never on a drive mounted there
        if !m.is_dir() || m.uid() != top.uid() || m.dev() != top.dev() {
            return Err(io::Error::other(format!("{} is not the folder it should be, left alone", dir.display())));
        }
    }
    if let Some(what) = foreign(fs::File::open(&dir)?.into(), top.uid(), top.dev() as libc::dev_t)? {
        return Err(io::Error::other(format!("{what} is no copy of a driver, left alone")));
    }
    fs::remove_dir_all(&dir)?;
    Ok(true)
}

/// At every start: nothing to do costs a few looks at folders. What goes wrong is tried again at the next one.
pub fn clear_nested(paths: &Paths, root: &Path) {
    match clear(root) {
        Ok(false) => {}
        Ok(true) => log_line(paths, "removed copies of copied drivers in /Library/StagedExtensions"),
        Err(e) => log_line(paths, &format!("copies of copied drivers were not removed: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    const KEXT: &str = "Library/Apple/System/Library/Extensions/A.kext/Contents/Info.plist";

    fn file(p: &Path) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "x").unwrap();
    }

    fn levels(root: &Path, n: usize) {
        let mut d = root.to_path_buf();
        file(&d.join(KEXT));
        for _ in 0..n {
            d.push("Library/StagedExtensions");
            file(&d.join(KEXT));
        }
    }

    #[test]
    fn only_copies_of_copies_go() {
        let t = tempfile::tempdir().unwrap();
        levels(t.path(), 30);
        assert!(clear(t.path()).unwrap());
        let staged = t.path().join("Library/StagedExtensions");
        assert!(t.path().join(KEXT).is_file() && staged.join(KEXT).is_file());
        assert!(!staged.join("Library/StagedExtensions").exists());
        assert!(!clear(t.path()).unwrap());
    }

    /// The state the loop ends in: paths no call takes any more (1024 bytes on macOS, 4096 on Linux). Two halves, as no
    /// test could write there by path either.
    #[test]
    fn paths_over_the_limit_go_too() {
        let half = if cfg!(target_os = "macos") { 21 } else { 90 };
        let (t, u) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        levels(t.path(), half);
        levels(u.path(), half);
        let mut deep = t.path().to_path_buf();
        deep.extend(std::iter::repeat_n("Library/StagedExtensions", half));
        fs::rename(u.path().join("Library/StagedExtensions"), deep.join("Library/StagedExtensions")).unwrap();
        assert!(clear(t.path()).unwrap());
        assert!(!t.path().join("Library/StagedExtensions/Library/StagedExtensions").exists());
    }

    #[test]
    fn one_level_or_none_stays() {
        for n in [0, 1] {
            let t = tempfile::tempdir().unwrap();
            levels(t.path(), n);
            assert!(!clear(t.path()).unwrap());
            assert_eq!(t.path().join("Library/StagedExtensions").join(KEXT).is_file(), n == 1);
        }
    }

    #[test]
    fn links_and_strange_things_are_left_alone() {
        let t = tempfile::tempdir().unwrap();
        let away = tempfile::tempdir().unwrap();
        file(&away.path().join("mine"));
        levels(t.path(), 1);
        let nested = t.path().join("Library/StagedExtensions/Library/StagedExtensions");
        symlink(away.path(), &nested).unwrap();
        assert!(clear(t.path()).is_err());
        assert!(away.path().join("mine").is_file());

        fs::remove_file(&nested).unwrap();
        file(&nested.join(KEXT));
        let pipe = std::ffi::CString::new(nested.join("p").to_str().unwrap()).unwrap();
        // SAFETY: a path with its zero byte
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        assert!(clear(t.path()).is_err());
        assert!(nested.join(KEXT).is_file());
    }

    #[test]
    fn a_link_inside_goes_without_what_it_points_to() {
        let t = tempfile::tempdir().unwrap();
        let away = tempfile::tempdir().unwrap();
        file(&away.path().join("mine"));
        levels(t.path(), 2);
        symlink(away.path(), t.path().join("Library/StagedExtensions/Library/StagedExtensions/l")).unwrap();
        assert!(clear(t.path()).unwrap());
        assert!(away.path().join("mine").is_file());
    }
}
