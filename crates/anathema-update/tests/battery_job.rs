//! What the helper itself does at each start, seen from outside: the battery job on a system that got the new helper
//! with an app update, and the copies of copied drivers.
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

#[test]
fn the_helper_removes_copies_of_copied_drivers_at_every_start() {
    let t = tempfile::tempdir().unwrap();
    let first = t.path().join("Library/StagedExtensions");
    let nested = first.join("Library/StagedExtensions");
    let kext = "Library/Apple/System/Library/Extensions/A.kext/Contents/Info.plist";
    for start in 0..2 {
        for d in [&first, &nested] {
            fs::create_dir_all(d.join(kext).parent().unwrap()).unwrap();
            fs::write(d.join(kext), "x").unwrap();
        }
        Command::new(env!("CARGO_BIN_EXE_anathema-update-helper")).arg("--root").arg(t.path()).output().unwrap();
        assert!(!nested.exists() && first.join(kext).is_file(), "start {start}");
    }
}
