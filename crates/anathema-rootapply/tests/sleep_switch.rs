//! The decision table of guest/anathema-sleep-switch.sh, run with fakes for everything it calls.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

const SCRIPT: &str = include_str!("../../../tools/m27/r273/pipeline/guest/anathema-sleep-switch.sh");

/// $T is the test's folder: `registry` is what ioreg prints, `setting` is SleepDisabled, `calls` every change made to it.
const FAKES: [(&str, &str); 7] = [
    ("ioreg", "cat $T/registry"),
    ("pmset", r#"if [ "$1" = -g ]; then [ -e $T/dead ] && exit 1; echo "System-wide power settings:"; [ $(cat $T/setting) = 0 ] && [ -e $T/unlisted ] || printf ' SleepDisabled\t\t%s\n' $(cat $T/setting)
else [ -e $T/refuse ] && exit 1; echo "$*" >> $T/calls; echo "$3" > $T/setting; fi"#),
    ("sw_vers", "cat $T/build"),
    ("sleep", ":"),
    ("logger", ":"),
    ("grep", "exec /usr/bin/grep \"$@\""),
    ("awk", "exec /usr/bin/awk \"$@\""),
];

const CANNOT: &str = "+-o AnathemaFB  <class AnathemaFB, id 0x1>\n    \"AnathemaSystemSleep\" = No\n";
const CAN: &str = "+-o AnathemaFB  <class AnathemaFB, id 0x1>\n    \"AnathemaSystemSleep\" = Yes\n";
const FIRMWARE: &str = "+-o AppleDisplay  <class IONDRVFramebuffer, id 0x2>\n";
const SUBCLASS: &str = "+-o X  <class IONDRVFramebufferOfSomeDriver, id 0x3>\n";

/// (case, registry, setting before, mark before, build, setting after, mark after)
type Case = (&'static str, &'static str, u8, Option<&'static str>, &'static str, u8, Option<&'static str>);

fn cases() -> Vec<Case> {
    let two: &'static str = Box::leak(format!("{CAN}{CANNOT}").into_boxed_str());
    vec![
        ("refusing, untouched", CANNOT, 0, None, "B1", 1, Some("set B1")),
        ("firmware display", FIRMWARE, 0, None, "B1", 1, Some("set B1")),
        ("one of two refuses", two, 0, None, "B1", 1, Some("set B1")),
        ("can sleep, untouched", CAN, 0, None, "B1", 0, None),
        ("a subclass is a driver", SUBCLASS, 0, None, "B1", 0, None),
        ("user set it before", CANNOT, 1, None, "B1", 1, None),
        ("user set it, can sleep", CAN, 1, None, "B1", 1, None),
        ("ours, next start", CANNOT, 1, Some("set B1"), "B1", 1, Some("set B1")),
        ("ours, after a macOS update", CANNOT, 1, Some("set B1"), "B2", 1, Some("set B2")),
        ("user switched ours off", CANNOT, 0, Some("set B1"), "B1", 0, Some("user")),
        ("an update lost ours", CANNOT, 0, Some("set B1"), "B2", 1, Some("set B2")),
        ("theirs, stays off", CANNOT, 0, Some("user"), "B1", 0, Some("user")),
        ("theirs, stays off after an update", CANNOT, 0, Some("user"), "B2", 0, Some("user")),
        ("theirs, on again by them", CANNOT, 1, Some("user"), "B1", 1, Some("user")),
        ("ours, display changed", CAN, 1, Some("set B1"), "B1", 0, None),
        ("gone and display changed", CAN, 0, Some("set B1"), "B1", 0, None),
        ("theirs, display changed", CAN, 1, Some("user"), "B1", 1, None),
        ("cut off before pmset", CANNOT, 0, Some("setting"), "B1", 1, Some("set B1")),
        ("cut off after pmset", CANNOT, 1, Some("setting"), "B1", 1, Some("set B1")),
        ("cut off, then display changed", CAN, 1, Some("setting"), "B1", 0, None),
        ("no display", "", 0, None, "B1", 0, None),
        ("no display, ours stays", "", 1, Some("set B1"), "B1", 1, Some("set B1")),
    ]
}

fn run(script: &str, c: &Case, flags: &[&str]) -> (u8, Option<String>, usize) {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("anx-sleep-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let t = dir.as_path();
    for (name, body) in FAKES {
        let p = t.join(name);
        fs::write(&p, format!("#!/bin/sh\nPATH=/usr/bin:/bin\n{body}\n")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(t.join("registry"), c.1).unwrap();
    fs::write(t.join("setting"), format!("{}\n", c.2)).unwrap();
    if let Some(m) = c.3 {
        fs::write(t.join("mark"), format!("{m}\n")).unwrap();
    }
    fs::write(t.join("build"), format!("{}\n", c.4)).unwrap();
    for f in flags {
        fs::write(t.join(f), "").unwrap();
    }
    // the installed script keeps its fixed PATH and mark: the copy gets the test's
    let (path, mark) = ("export PATH=/usr/bin:/bin:/usr/sbin:/sbin\n", "MARK=/Library/Anathema/anathema-sleep-switch.mark\n");
    assert_eq!((script.matches(path).count(), script.matches(mark).count()), (1, 1));
    let copy = t.join("script");
    fs::write(&copy, script.replace(path, "export PATH=\"$T:/bin\"\n").replace(mark, "MARK=$T/mark\n")).unwrap();
    Command::new("/bin/bash").arg(&copy).env("T", t).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();
    let read = |f: &str| fs::read_to_string(t.join(f)).ok();
    let out = (
        read("setting").unwrap().trim().parse().unwrap(),
        read("mark").map(|m| m.trim().to_string()),
        read("calls").unwrap_or_default().lines().count(),
    );
    let _ = fs::remove_dir_all(&dir);
    out
}

#[test]
fn the_decision_table() {
    for c in cases() {
        // macOS may list SleepDisabled only while it is on
        for flags in [&[][..], &["unlisted"]] {
            let (setting, mark, calls) = run(SCRIPT, &c, flags);
            assert_eq!((setting, mark.as_deref()), (c.5, c.6), "{} {flags:?}", c.0);
            assert_eq!(calls, usize::from(c.2 != c.5), "{}: changed only when it has to be", c.0);
        }
    }
}

#[test]
fn a_pmset_that_fails_changes_nothing_and_claims_nothing() {
    let c = cases()[0];
    assert_eq!(run(SCRIPT, &c, &["refuse"]), (0, None, 0));
    assert_eq!(run(SCRIPT, &c, &["dead"]), (0, None, 0));
}
