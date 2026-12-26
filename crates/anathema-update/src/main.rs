//! anathema-update-helper: runs as root under launchd (QueueDirectories on the request spool).
//! The only inputs are --root and --esp for tests, and --self-check; the signing key is always the embedded one.

use anathema_update::blockdev::{Aligned, Dev};
use anathema_update::esp::EspOpener;
use anathema_update::updater::{Outcome, Updater};
use std::path::PathBuf;

struct FileEsp(PathBuf);

impl EspOpener for FileEsp {
    fn settle(&self) -> Result<(), String> {
        std::fs::File::open(&self.0).and_then(|f| f.sync_all()).map_err(|e| e.to_string())
    }
    fn open(&self) -> Result<Box<dyn Dev>, String> {
        let f = std::fs::OpenOptions::new().read(true).write(true).open(&self.0).map_err(|e| e.to_string())?;
        Ok(Box::new(Aligned::new(f, None).map_err(|e| e.to_string())?))
    }
}

#[cfg(target_os = "macos")]
fn discovered() -> Box<dyn EspOpener> {
    match anathema_update::mac::chosen_boot_uuid() {
        Ok(u) => Box::new(anathema_update::esp::Discovering::new(anathema_update::mac::MacDisks, u)),
        Err(e) => Box::new(NoEsp(e)),
    }
}

#[cfg(not(target_os = "macos"))]
fn discovered() -> Box<dyn EspOpener> {
    Box::new(NoEsp("Finding the boot partition only works on the Mac itself.".into()))
}

struct NoEsp(String);

impl EspOpener for NoEsp {
    fn open(&self) -> Result<Box<dyn Dev>, String> {
        Err(self.0.clone())
    }
}

fn main() {
    let mut root = PathBuf::from("/");
    let mut esp: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            // the updater runs this on a new copy before trusting it: exit before touching anything
            "--self-check" => std::process::exit(0),
            "--root" => root = args.next().map(PathBuf::from).unwrap_or_else(|| usage()),
            "--esp" => esp = Some(args.next().map(PathBuf::from).unwrap_or_else(|| usage())),
            _ => usage(),
        }
    }
    // the driver manager writes to the same partition: one of the two at a time, for as long as this runs
    // root's own file: anybody who can open it can hold it
    #[cfg(unix)]
    let _held = (root == std::path::Path::new("/")).then(|| {
        use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
        let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open("/Library/Anathema/boot-partition.lock").ok()?;
        // SAFETY: an open descriptor
        unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX) };
        Some(f)
    });
    // our jobs out of Login Items (helpers.rs): first, so that the steps below find them in their place
    #[cfg(unix)]
    if let Err(e) = anathema_update::helpers::move_jobs(&root) {
        eprintln!("moving Anathema's jobs to /System/Library/LaunchDaemons: {e}");
    }
    // root's own programs out of /usr/local (helpers.rs)
    #[cfg(unix)]
    {
        use anathema_update::helpers::{move_root_helpers, old_path_loaded};
        let old_loaded = root == std::path::Path::new("/")
            && old_path_loaded(|label| {
                let o = std::process::Command::new("/bin/launchctl").args(["print", &format!("system/{label}")]).output()?;
                Ok(String::from_utf8_lossy(&o.stdout).into_owned())
            });
        if let Err(e) = move_root_helpers(&root, old_loaded) {
            eprintln!("moving root's programs out of /usr/local: {e}");
        }
    }
    // the job for an empty laptop battery, on systems installed before it (battery.rs). Before the queue: a system
    // update in it may bring the driver.
    #[cfg(unix)]
    match anathema_update::battery::write_job(&root) {
        // a test root has no launchd
        Ok(true) if root == std::path::Path::new("/") => {
            let run = |args: &[&str]| std::process::Command::new("/bin/launchctl").args(args).status();
            let _ = run(&["bootout", &format!("system/{}", anathema_update::battery::LABEL)]);
            if !run(&["bootstrap", "system", &format!("/{}", anathema_update::battery::PLIST)]).is_ok_and(|s| s.success()) {
                eprintln!("{}: not loaded, the next start loads it", anathema_update::battery::LABEL);
            }
        }
        Ok(_) => {}
        Err(e) => eprintln!("writing the empty battery's job: {e}"),
    }
    // the job that keeps the login window quiet, on systems installed before it (login_audio.rs)
    #[cfg(unix)]
    match anathema_update::login_audio::write_job(&root) {
        Ok(true) if root == std::path::Path::new("/") => {
            // never a bootout first: SIP refuses it, and launchd then drops the job for good when it ends. An older one
            // that runs goes on until the next start.
            let _ = std::process::Command::new("/bin/launchctl").args(["bootstrap", "system", &format!("/{}", anathema_update::login_audio::PLIST)]).status();
        }
        Ok(_) => {}
        Err(e) => eprintln!("writing the login window's sound job: {e}"),
    }
    // the login job that gives Settings the wallpaper's name and preview (wallpaper.rs): each account's next login runs it
    #[cfg(unix)]
    if let Err(e) = anathema_update::wallpaper::write_job(&root) {
        eprintln!("writing the wallpaper's login job: {e}");
    }
    // a test root has no accounts of its own
    #[cfg(unix)]
    if root == std::path::Path::new("/") {
        use anathema_update::{home, state::Paths};
        home::repair_all(&Paths::new(&root), home::FIRST_UID, &home::home_of);
        // after the repair, which makes a missing Public folder
        anathema_update::share::add_on_start(&Paths::new(&root), home::FIRST_UID);
    }
    let opener: Box<dyn EspOpener> = match esp {
        Some(p) => Box::new(FileEsp(p)),
        None => discovered(),
    };
    anathema_update::oldlog::clear_once(&anathema_update::state::Paths::new(&root), &*opener);
    let u = Updater::new(root, anathema_update::embedded_key(), &*opener);
    let outcomes = u.process_queue();
    if outcomes.contains(&Outcome::Failed) {
        std::process::exit(1);
    }
}

fn usage() -> ! {
    eprintln!("usage: anathema-update-helper [--root DIR] [--esp IMAGE] [--self-check]");
    std::process::exit(2);
}
