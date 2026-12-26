//! While an update moves the system's files at a start, nobody may log in: the PC restarts a moment later, and what somebody
//! had begun in that moment would be lost. The login window's process stands still for that time, which stops an automatic
//! login too. Nothing about it is written down: the next start knows nothing of it, whatever happened in this one.

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use std::time::Duration;

/// A process of its own lets the login window go after this many seconds, also when this one has crashed or hangs.
pub const AT_MOST: u32 = 90;

/// What it takes from macOS.
pub trait Mac: Send + Sync + 'static {
    /// a person is logged in at the screen
    fn person(&self) -> bool;
    fn login_windows(&self) -> Vec<i32>;
    /// starts the process that lets `pid` go after [`AT_MOST`]
    fn guard(&self, pid: i32) -> bool;
    fn stop(&self, pid: i32) -> bool;
    fn go(&self, pid: i32);
}

/// The login window stands still as long as this lives.
pub struct Hold {
    end: Arc<AtomicBool>,
    watch: Option<std::thread::JoinHandle<()>>,
}

impl Hold {
    /// None when somebody is logged in already. A login window that has not started yet is stopped as soon as it does.
    pub fn new(mac: Arc<dyn Mac>) -> Option<Hold> {
        let mut held = Vec::new();
        if !take(&*mac, &mut held) {
            return None;
        }
        let end = Arc::new(AtomicBool::new(false));
        let over = end.clone();
        let watch = std::thread::spawn(move || {
            let mut left = AT_MOST * 20;
            while !over.load(SeqCst) && left > 0 {
                std::thread::sleep(Duration::from_millis(50));
                left -= 1;
                if !take(&*mac, &mut held) {
                    break;
                }
            }
            while !over.load(SeqCst) && left > 0 {
                std::thread::sleep(Duration::from_millis(50));
                left -= 1;
            }
            held.iter().for_each(|p| mac.go(*p));
        });
        Some(Hold { end, watch: Some(watch) })
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.end.store(true, SeqCst);
        if let Some(w) = self.watch.take() {
            let _ = w.join();
        }
    }
}

/// False, and nothing held any more: somebody was faster.
fn take(mac: &dyn Mac, held: &mut Vec<i32>) -> bool {
    for pid in mac.login_windows() {
        // without its time limit it is not stopped at all
        if !held.contains(&pid) && !mac.person() && mac.guard(pid) && mac.stop(pid) {
            held.push(pid);
        }
    }
    // looked at when it stands still: from here on nobody can come in
    if mac.person() {
        held.drain(..).for_each(|p| mac.go(p));
        return false;
    }
    true
}

/// Who is logged in at the screen: macOS gives them the console.
#[cfg(unix)]
pub fn person() -> Option<u32> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/dev/console").ok().map(|m| m.uid()).filter(|u| *u >= crate::home::FIRST_UID)
}

#[cfg(target_os = "macos")]
pub struct ThisMac;

#[cfg(target_os = "macos")]
impl Mac for ThisMac {
    fn person(&self) -> bool {
        person().is_some()
    }
    fn login_windows(&self) -> Vec<i32> {
        let mut pids = vec![0i32; 4096];
        // SAFETY: the size of the buffer in bytes; the answer is a number of processes
        let n = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), (pids.len() * 4) as i32) };
        pids.truncate(n.max(0) as usize);
        pids.retain(|p| {
            let mut path = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
            // SAFETY: as above
            let n = unsafe { libc::proc_pidpath(*p, path.as_mut_ptr().cast(), path.len() as u32) };
            n > 0 && path[..n as usize] == *b"/System/Library/CoreServices/loginwindow.app/Contents/MacOS/loginwindow"
        });
        pids
    }
    fn guard(&self, pid: i32) -> bool {
        use std::os::unix::process::CommandExt;
        let mut c = std::process::Command::new("/bin/sh");
        c.args(["-c", &format!("sleep {AT_MOST}; kill -CONT {pid}")]);
        c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        // launchd ends the helper's whole group with the helper
        c.process_group(0).spawn().is_ok()
    }
    fn stop(&self, pid: i32) -> bool {
        // SAFETY: no memory involved
        unsafe { libc::kill(pid, libc::SIGSTOP) == 0 }
    }
    fn go(&self, pid: i32) {
        // SAFETY: no memory involved
        unsafe { libc::kill(pid, libc::SIGCONT) };
    }
}

/// Asks as the Apple menu does: apps can offer to save, and the person can say no.
#[cfg(unix)]
pub fn ask_to_restart(uid: u32) {
    let u = uid.to_string();
    let mut c = std::process::Command::new("/bin/launchctl");
    c.args(["asuser", &u, "/usr/bin/sudo", "-n", "-H", "-u", &format!("#{u}"), "/usr/bin/osascript", "-e", "tell application \"loginwindow\" to «event aevtrrst»"]).current_dir("/");
    let _ = crate::trial::output_within(&mut c, Duration::from_secs(60));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake {
        person: AtomicBool,
        there: Mutex<Vec<i32>>,
        guards: Mutex<Vec<i32>>,
        stopped: Mutex<Vec<i32>>,
        no_guard: bool,
        /// logs in at the very moment the window is stopped
        quick: bool,
    }
    impl Mac for Fake {
        fn person(&self) -> bool {
            self.person.load(SeqCst)
        }
        fn login_windows(&self) -> Vec<i32> {
            self.there.lock().unwrap().clone()
        }
        fn guard(&self, pid: i32) -> bool {
            self.guards.lock().unwrap().push(pid);
            !self.no_guard
        }
        fn stop(&self, pid: i32) -> bool {
            assert!(self.guards.lock().unwrap().contains(&pid), "stopped without a time limit");
            self.person.fetch_or(self.quick, SeqCst);
            self.stopped.lock().unwrap().push(pid);
            true
        }
        fn go(&self, pid: i32) {
            self.stopped.lock().unwrap().retain(|p| *p != pid);
        }
    }
    fn mac(there: &[i32]) -> Fake {
        Fake { there: Mutex::new(there.to_vec()), ..Fake::default() }
    }
    fn stopped(m: &Fake) -> Vec<i32> {
        m.stopped.lock().unwrap().clone()
    }

    #[test]
    fn the_login_window_stands_still_and_goes_on_at_the_end() {
        let m = Arc::new(mac(&[7]));
        let h = Hold::new(m.clone()).unwrap();
        assert_eq!(stopped(&m), [7]);
        // one that starts later, too
        m.there.lock().unwrap().push(8);
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(stopped(&m), [7, 8]);
        drop(h);
        assert!(stopped(&m).is_empty());
    }

    #[test]
    fn whoever_is_logged_in_is_left_alone() {
        let m = Arc::new(mac(&[7]));
        m.person.store(true, SeqCst);
        assert!(Hold::new(m.clone()).is_none());
        assert!(m.guards.lock().unwrap().is_empty() && stopped(&m).is_empty());
        let m = Arc::new(Fake { quick: true, ..mac(&[7]) });
        assert!(Hold::new(m.clone()).is_none());
        assert!(stopped(&m).is_empty(), "the login window stays frozen under a person");
    }

    #[test]
    fn without_a_time_limit_nothing_is_stopped() {
        let m = Arc::new(Fake { no_guard: true, ..mac(&[7]) });
        let _h = Hold::new(m.clone());
        assert!(stopped(&m).is_empty());
    }
}
