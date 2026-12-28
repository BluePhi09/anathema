//! The window after login, for a person who was logged in before this start was looked at.

pub const LABEL: &str = "net.summyt.anathema.drivers";

/// launchd reads /Library/LaunchAgents once, at the login. With automatic login that is over before the service knows
/// that a driver was set aside or left out, and the next start has no news any more: nobody would ever be told. So the
/// job is started here for whoever is logged in. `person` is the owner of the console, 0 at the login window: the file
/// is there already then, and the login takes it. True if the window is on its way or will come with the login.
pub fn tell_who_is_here(agent: &str, mut person: impl FnMut() -> u32, mut launchctl: impl FnMut(&[&str]) -> bool, mut pause: impl FnMut()) -> bool {
    for _ in 0..30 {
        let uid = person();
        if uid == 0 {
            return true;
        }
        // a login that has just begun has no domain yet, or takes the file itself. One label runs once.
        if launchctl(&["print", &format!("gui/{uid}/{LABEL}")]) || launchctl(&["bootstrap", &format!("gui/{uid}"), agent]) {
            return true;
        }
        pause();
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(uid: u32, answers: &[bool]) -> (bool, Vec<String>) {
        let (mut said, mut left) = (Vec::new(), answers.iter().copied());
        let ok = tell_who_is_here("/a.plist", || uid, |a| { said.push(a.join(" ")); left.next().unwrap_or(false) }, || ());
        (ok, said)
    }

    #[test]
    fn a_person_logged_in_before_the_service_is_told() {
        let (print, start) = ("print gui/501/net.summyt.anathema.drivers", "bootstrap gui/501 /a.plist");
        assert_eq!(asked(501, &[false, true]), (true, vec![print.into(), start.into()]));
        // the login took the file: not a second window
        assert_eq!(asked(501, &[true]), (true, vec![print.into()]));
        // the login has only begun
        assert_eq!(asked(501, &[false, false, true]), (true, vec![print.into(), start.into(), print.into()]));
        // nobody there yet: the login will take the file
        assert_eq!(asked(0, &[]), (true, vec![]));
        assert!(!asked(501, &[]).0);
    }
}
