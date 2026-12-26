//! Folders by descriptor. Everything here goes one name at a time and never follows a link: the staged tree comes from
//! somebody's backup disk and this runs as root.

use std::ffi::{CStr, CString};
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

pub struct Dir(OwnedFd);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stat {
    pub dev: u64,
    pub ino: u64,
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
    pub size: u64,
    pub flags: u32,
}

impl Stat {
    fn kind(&self) -> u32 {
        self.mode & libc::S_IFMT as u32
    }
    pub fn is_dir(&self) -> bool {
        self.kind() == libc::S_IFDIR as u32
    }
    pub fn is_file(&self) -> bool {
        self.kind() == libc::S_IFREG as u32
    }
    pub fn is_device(&self) -> bool {
        [libc::S_IFBLK as u32, libc::S_IFCHR as u32].contains(&self.kind())
    }
    pub fn is_link(&self) -> bool {
        self.kind() == libc::S_IFLNK as u32
    }
    /// The same thing on the disk.
    pub fn is(&self, o: &Stat) -> bool {
        (self.dev, self.ino, self.kind()) == (o.dev, o.ino, o.kind())
    }
}

fn check(r: libc::c_int) -> io::Result<libc::c_int> {
    if r < 0 { Err(io::Error::last_os_error()) } else { Ok(r) }
}

pub fn c(name: &str) -> CString {
    CString::new(name).expect("a name without a zero byte")
}

fn stat_of(s: &libc::stat) -> Stat {
    #[cfg(target_os = "macos")]
    let flags = s.st_flags;
    #[cfg(not(target_os = "macos"))]
    let flags = 0;
    Stat { dev: s.st_dev as u64, ino: s.st_ino as u64, mode: s.st_mode as u32, uid: s.st_uid, gid: s.st_gid, size: s.st_size as u64, flags }
}

/// Flags that forbid a rename or a change of mode.
#[cfg(target_os = "macos")]
const LOCKED: u32 = libc::UF_IMMUTABLE | libc::UF_APPEND | libc::SF_IMMUTABLE | libc::SF_APPEND;
#[cfg(not(target_os = "macos"))]
const LOCKED: u32 = 0;

impl Dir {
    pub fn root(path: &std::path::Path) -> io::Result<Dir> {
        use std::os::unix::ffi::OsStrExt;
        let p = CString::new(path.as_os_str().as_bytes())?;
        // SAFETY: a path that ends in zero; the new descriptor is ours
        unsafe { Ok(Dir(OwnedFd::from_raw_fd(check(libc::open(p.as_ptr(), libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC))?))) }
    }

    fn open_raw(&self, name: &CStr, flags: libc::c_int) -> io::Result<OwnedFd> {
        // SAFETY: as above
        unsafe { Ok(OwnedFd::from_raw_fd(check(libc::openat(self.0.as_raw_fd(), name.as_ptr(), flags | libc::O_NOFOLLOW | libc::O_CLOEXEC))?)) }
    }

    pub fn dir(&self, name: &CStr) -> io::Result<Dir> {
        self.open_raw(name, libc::O_RDONLY | libc::O_DIRECTORY).map(Dir)
    }

    /// The folder only if it is still the one that was looked at.
    pub fn dir_is(&self, name: &CStr, seen: &Stat) -> io::Result<Dir> {
        let d = self.dir(name)?;
        if d.own()?.is(seen) { Ok(d) } else { Err(io::Error::other("changed while it was looked at")) }
    }

    pub fn walk(&self, path: &str) -> io::Result<Dir> {
        let mut d = self.dir(c".")?;
        for n in path.split('/').filter(|n| !n.is_empty()) {
            d = d.dir(&c(n))?;
        }
        Ok(d)
    }

    pub fn file(&self, name: &CStr) -> io::Result<std::fs::File> {
        self.open_raw(name, libc::O_RDONLY | libc::O_NONBLOCK).map(Into::into)
    }

    /// A small file of the given owner, whole.
    pub fn read_small(&self, name: &CStr, max: u64, owner: u32) -> io::Result<Vec<u8>> {
        use std::io::Read;
        let f = self.file(name)?;
        let s = fstat(f.as_raw_fd())?;
        if !s.is_file() || s.uid != owner || s.size > max {
            return Err(io::Error::other("not the kind of file expected here"));
        }
        let mut b = Vec::new();
        f.take(max).read_to_end(&mut b)?;
        Ok(b)
    }

    pub fn own(&self) -> io::Result<Stat> {
        fstat(self.0.as_raw_fd())
    }

    pub fn stat(&self, name: &CStr) -> io::Result<Option<Stat>> {
        // SAFETY: room for one record
        unsafe {
            let mut s: libc::stat = std::mem::zeroed();
            match check(libc::fstatat(self.0.as_raw_fd(), name.as_ptr(), &mut s, libc::AT_SYMLINK_NOFOLLOW)) {
                Ok(_) => Ok(Some(stat_of(&s))),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e),
            }
        }
    }

    pub fn list(&self) -> io::Result<Vec<CString>> {
        use std::os::fd::IntoRawFd;
        let fd = self.open_raw(c".", libc::O_RDONLY | libc::O_DIRECTORY)?.into_raw_fd();
        let mut all = Vec::new();
        // SAFETY: fdopendir takes the descriptor over, closedir ends both; each name is copied before the next call
        unsafe {
            let d = libc::fdopendir(fd);
            if d.is_null() {
                let e = io::Error::last_os_error();
                libc::close(fd);
                return Err(e);
            }
            loop {
                errno_zero();
                let e = libc::readdir(d);
                if e.is_null() {
                    let err = io::Error::last_os_error();
                    libc::closedir(d);
                    if err.raw_os_error().unwrap_or(0) != 0 {
                        return Err(err);
                    }
                    break;
                }
                let n = CStr::from_ptr((*e).d_name.as_ptr());
                if n != c"." && n != c".." {
                    all.push(n.to_owned());
                }
            }
        }
        all.sort();
        Ok(all)
    }

    /// Never over something that is there, never a copy. Owner, rights, ACLs, attributes and hard links are the
    /// file's own and stay with it.
    pub fn rename(&self, from: &CStr, to: &Dir, name: &CStr) -> io::Result<()> {
        let r = self.rename_raw(from, to, name);
        let Err(e) = &r else { return r };
        if e.raw_os_error() != Some(libc::EPERM) {
            return r;
        }
        // a locked file: unlocked for the move only
        let Some(s) = self.stat(from)?.filter(|s| s.flags & LOCKED != 0) else { return r };
        self.set_flags(from, s.flags & !LOCKED)?;
        let r = self.rename_raw(from, to, name);
        let _ = if r.is_ok() { to.set_flags(name, s.flags) } else { self.set_flags(from, s.flags) };
        r
    }

    #[cfg(target_os = "macos")]
    fn rename_raw(&self, from: &CStr, to: &Dir, name: &CStr) -> io::Result<()> {
        // SAFETY: two open folders, two names
        check(unsafe { libc::renameatx_np(self.0.as_raw_fd(), from.as_ptr(), to.0.as_raw_fd(), name.as_ptr(), libc::RENAME_EXCL) }).map(drop)
    }
    #[cfg(not(target_os = "macos"))]
    fn rename_raw(&self, from: &CStr, to: &Dir, name: &CStr) -> io::Result<()> {
        // SAFETY: two open folders, two names
        check(unsafe { libc::renameat2(self.0.as_raw_fd(), from.as_ptr(), to.0.as_raw_fd(), name.as_ptr(), libc::RENAME_NOREPLACE) }).map(drop)
    }

    #[cfg(target_os = "macos")]
    fn set_flags(&self, name: &CStr, flags: u32) -> io::Result<()> {
        let f = self.file(name)?;
        // SAFETY: an open file
        check(unsafe { libc::fchflags(f.as_raw_fd(), flags) }).map(drop)
    }
    #[cfg(not(target_os = "macos"))]
    fn set_flags(&self, _: &CStr, _: u32) -> io::Result<()> {
        Ok(())
    }

    /// Takes setuid and setgid away from the file that was looked at.
    pub fn no_setid(&self, name: &CStr, seen: &Stat) -> io::Result<()> {
        let locked = seen.flags & LOCKED != 0;
        if locked {
            self.set_flags(name, seen.flags & !LOCKED)?;
        }
        let f = self.file(name)?;
        if !fstat(f.as_raw_fd())?.is(seen) {
            return Err(io::Error::other("changed while it was looked at"));
        }
        // SAFETY: an open file
        check(unsafe { libc::fchmod(f.as_raw_fd(), (seen.mode & 0o1777) as libc::mode_t) })?;
        if locked {
            self.set_flags(name, seen.flags)?;
        }
        Ok(())
    }

    /// A new folder with this owner and these rights, or the one there if it is a real folder of that owner (or of
    /// root, when a power cut came between making it and giving it away) into which nobody else can write.
    pub fn make(&self, name: &CStr, mode: u32, uid: u32, gid: u32) -> io::Result<Dir> {
        // SAFETY: an open folder, a name that ends in zero
        let made = check(unsafe { libc::mkdirat(self.0.as_raw_fd(), name.as_ptr(), 0o700) });
        match made {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
            _ => {}
        }
        let d = self.dir(name)?;
        let s = d.own()?;
        // SAFETY: asks for our own id
        let me = unsafe { libc::geteuid() };
        if s.mode & 0o022 != 0 || (s.uid != uid && s.uid != me) {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        if (s.uid, s.gid) != (uid, gid) && me == 0 {
            // SAFETY: an open folder
            check(unsafe { libc::fchown(d.0.as_raw_fd(), uid, gid) })?;
        }
        if s.mode & 0o7777 != mode {
            d.mode(mode)?;
        }
        Ok(d)
    }

    /// A whole new file in the place of whatever has this name.
    pub fn write(&self, name: &CStr, bytes: &[u8], mode: u32) -> io::Result<()> {
        use std::io::Write;
        let tmp = c(&format!(".{}.new", name.to_string_lossy()));
        let _ = self.unlink(&tmp);
        // SAFETY: an open folder, names that end in zero; the new descriptor is ours
        unsafe {
            let fd = check(libc::openat(self.0.as_raw_fd(), tmp.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC, mode as libc::c_uint))?;
            let mut f = std::fs::File::from(OwnedFd::from_raw_fd(fd));
            let r = check(libc::fchmod(fd, mode as libc::mode_t)).and_then(|_| f.write_all(bytes)).and_then(|_| f.sync_all());
            let r = r.and_then(|_| check(libc::renameat(self.0.as_raw_fd(), tmp.as_ptr(), self.0.as_raw_fd(), name.as_ptr())).map(drop));
            if r.is_err() {
                let _ = self.unlink(&tmp);
            }
            r
        }
    }

    pub fn append(&self, name: &CStr) -> io::Result<std::fs::File> {
        // SAFETY: as above
        unsafe {
            let fd = check(libc::openat(self.0.as_raw_fd(), name.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600 as libc::c_uint))?;
            Ok(OwnedFd::from_raw_fd(fd).into())
        }
    }

    pub fn mode(&self, mode: u32) -> io::Result<()> {
        // SAFETY: an open folder
        check(unsafe { libc::fchmod(self.0.as_raw_fd(), mode as libc::mode_t) }).map(drop)
    }

    /// Root and administrators.
    pub fn admins(&self) -> io::Result<()> {
        // SAFETY: an open folder; the largest id leaves the owner as it is
        check(unsafe { libc::fchown(self.0.as_raw_fd(), u32::MAX, 80) })?;
        self.mode(0o750)
    }

    pub fn unlink(&self, name: &CStr) -> io::Result<()> {
        // SAFETY: an open folder, a name
        check(unsafe { libc::unlinkat(self.0.as_raw_fd(), name.as_ptr(), 0) }).map(drop)
    }

    /// Only an empty one goes.
    pub fn rmdir(&self, name: &CStr) -> io::Result<()> {
        // SAFETY: as above
        check(unsafe { libc::unlinkat(self.0.as_raw_fd(), name.as_ptr(), libc::AT_REMOVEDIR) }).map(drop)
    }

    pub fn link(&self, name: &CStr) -> io::Result<Vec<u8>> {
        let mut b = vec![0u8; 4096];
        // SAFETY: the buffer and its size
        let n = unsafe { libc::readlinkat(self.0.as_raw_fd(), name.as_ptr(), b.as_mut_ptr().cast(), b.len()) };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        b.truncate(n as usize);
        Ok(b)
    }

    /// On the disk, not only in its memory (sync_all is F_FULLFSYNC on macOS).
    pub fn sync(&self) {
        if let Ok(fd) = self.0.try_clone() {
            let _ = std::fs::File::from(fd).sync_all();
        }
    }
}

fn fstat(fd: libc::c_int) -> io::Result<Stat> {
    // SAFETY: room for one record
    unsafe {
        let mut s: libc::stat = std::mem::zeroed();
        check(libc::fstat(fd, &mut s))?;
        Ok(stat_of(&s))
    }
}

unsafe fn errno_zero() {
    #[cfg(target_os = "macos")]
    unsafe {
        *libc::__error() = 0
    };
    #[cfg(not(target_os = "macos"))]
    unsafe {
        *libc::__errno_location() = 0
    };
}

/// Extended attributes of an open file by name, without those macOS adds by itself.
fn attributes(f: &std::fs::File) -> io::Result<Vec<(Vec<u8>, Vec<u8>)>> {
    let fd = f.as_raw_fd();
    let mut names = vec![0u8; 65536];
    // SAFETY: buffers with their sizes, names that end in zero
    unsafe {
        #[cfg(target_os = "macos")]
        let n = libc::flistxattr(fd, names.as_mut_ptr().cast(), names.len(), 0);
        #[cfg(not(target_os = "macos"))]
        let n = libc::flistxattr(fd, names.as_mut_ptr().cast(), names.len());
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut all = Vec::new();
        for name in names[..n as usize].split_inclusive(|b| *b == 0) {
            if [&b"com.apple.provenance\0"[..], b"com.apple.lastuseddate#PS\0", b"security.selinux\0"].contains(&name) {
                continue;
            }
            let mut v = vec![0u8; 1 << 20];
            #[cfg(target_os = "macos")]
            let n = libc::fgetxattr(fd, name.as_ptr().cast(), v.as_mut_ptr().cast(), v.len(), 0, 0);
            #[cfg(not(target_os = "macos"))]
            let n = libc::fgetxattr(fd, name.as_ptr().cast(), v.as_mut_ptr().cast(), v.len());
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            v.truncate(n as usize);
            all.push((name.to_vec(), v));
        }
        all.sort();
        Ok(all)
    }
}

/// Whether nothing is lost when the staged one of these two goes: same bytes, and no attribute the other lacks.
pub fn same(a: &Dir, b: &Dir, name: &CStr) -> io::Result<bool> {
    use std::io::Read;
    let (Some(x), Some(y)) = (a.stat(name)?, b.stat(name)?) else { return Ok(false) };
    if x.is_link() && y.is_link() {
        return Ok(a.link(name)? == b.link(name)?);
    }
    if !x.is_file() || !y.is_file() || x.size != y.size || x.size > 256 << 20 {
        return Ok(false);
    }
    let (mut f, mut g) = (a.file(name)?, b.file(name)?);
    let has = attributes(&g)?;
    if attributes(&f)?.iter().any(|t| !has.contains(t)) {
        return Ok(false);
    }
    let (mut p, mut q) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    loop {
        let n = f.read(&mut p)?;
        if n == 0 {
            return Ok(g.read(&mut q)? == 0);
        }
        if g.read_exact(&mut q[..n]).is_err() || p[..n] != q[..n] {
            return Ok(false);
        }
    }
}
