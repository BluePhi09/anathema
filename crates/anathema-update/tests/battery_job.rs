//! An installed system that got the new helper with an app update has the battery job after the helper's next start.
#![cfg(unix)]

use std::fs;
use std::process::Command;

#[test]
fn the_helper_brings_the_battery_job() {
    let t = tempfile::tempdir().unwrap();
    // the exit status is the queue's: off a Mac there is no boot partition to look at
    Command::new(env!("CARGO_BIN_EXE_anathema-update-helper")).arg("--root").arg(t.path()).output().unwrap();
    let plist = fs::read_to_string(t.path().join("System/Library/LaunchDaemons/net.summyt.anathema.battery-empty.plist")).unwrap();
    assert!(plist.contains("<string>/Library/Anathema/anathema-battery-empty</string>"));
    assert!(t.path().join("Library/Anathema/anathema-battery-empty").is_file());
    // and the login window's sound job
    let plist = fs::read_to_string(t.path().join("System/Library/LaunchDaemons/net.summyt.anathema.login-audio.plist")).unwrap();
    assert!(plist.contains("<string>/Library/Anathema/anathema-login-audio</string>"));
    assert!(t.path().join("Library/Anathema/anathema-login-audio").is_file());
}
