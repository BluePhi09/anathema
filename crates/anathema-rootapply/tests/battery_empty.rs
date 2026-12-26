//! Runs guest/anathema-battery-empty.sh on a clock that only its `sleep` moves, with fakes for everything it calls.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

const SCRIPT: &str = include_str!("../../../tools/m27/r273/pipeline/guest/anathema-battery-empty.sh");

/// $T is the test's folder. `notice` has one "from to" line per time the driver's notice is up. The script never ends
/// by itself, so its `sleep` ends it.
const FAKES: [(&str, &str); 9] = [
    ("ioreg", r#"now=$(cat $T/clock); while read a b; do [ $now -ge $a ] && [ $now -lt $b ] && echo "+-o AnathemaBatteryEmpty"; done < $T/notice; true"#),
    ("sleep", r#"if [ $1 = 2 ] && [ ! -s $T/waited ]; then n=0; while [ ! -s $T/caffeinate.pid ] && [ $n -lt 1000 ]; do /bin/sleep 0.01; n=$((n + 1)); done; echo > $T/waited; fi
if [ -s $T/caffeinate.pid ] && kill -0 $(cat $T/caffeinate.pid) 2>/dev/null; then echo "$1 held"; else echo "$1 free"; fi >> $T/awake
[ $1 = 2 ] || { : > $T/caffeinate.pid; : > $T/waited; }
now=$(($(cat $T/clock) + $1)); echo $now > $T/clock; [ $now -lt 340 ] || kill $PPID"#),
    ("caffeinate", r#"echo "$*" >> $T/caffeinate.args; echo $$ > $T/caffeinate.pid; exec /bin/sleep 20 >/dev/null 2>&1"#),
    ("shutdown", r#"echo "$(cat $T/clock) $*" >> $T/down"#),
    ("launchctl", r#"echo "$*" >> $T/dialog"#),
    ("stat", "echo 501"),
    ("logger", r#"echo "$*" >> $T/log"#),
    ("sudo", "true"),
    ("osascript", "true"),
];

struct Run {
    /// the clock at each `shutdown -h now`
    shutdowns: Vec<u32>,
    dialogs: usize,
    caffeinate: String,
    awake: String,
}

fn run(script: &str, notice: &[(u32, u32)]) -> Run {
    static N: AtomicU32 = AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!("anx-battery-{}-{}", std::process::id(), N.fetch_add(1, Relaxed)));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let t = dir.as_path();
    for (name, body) in FAKES {
        let p = t.join(name);
        fs::write(&p, format!("#!/bin/sh\nPATH=/usr/bin:/bin\n{body}\n")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(t.join("clock"), "0\n").unwrap();
    fs::write(t.join("notice"), notice.iter().map(|(a, b)| format!("{a} {b}\n")).collect::<String>()).unwrap();
    // the installed script keeps its fixed PATH: nothing a root job could be handed. The copy gets the fakes'.
    let path = "export PATH=/usr/bin:/bin:/usr/sbin:/sbin\n";
    assert_eq!(script.matches(path).count(), 1);
    let copy = t.join("script");
    fs::write(&copy, script.replace(path, "export PATH=\"$T\"\n")).unwrap();
    Command::new("/bin/bash").arg(&copy).env("T", t).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();
    let read = |f: &str| fs::read_to_string(t.join(f)).unwrap_or_default();
    assert!(read("clock").trim().parse::<u32>().unwrap() >= 340, "the script ended by itself");
    let out = Run {
        shutdowns: read("down")
            .lines()
            .map(|l| {
                let (at, args) = l.split_once(' ').unwrap();
                assert_eq!(args, "-h now");
                at.parse().unwrap()
            })
            .collect(),
        dialogs: read("dialog").lines().count(),
        caffeinate: read("caffeinate.args"),
        awake: read("awake"),
    };
    let _ = fs::remove_dir_all(&dir);
    out
}

/// Every case; what went wrong in the first one that fails.
fn check(script: &str) -> Result<(), String> {
    const ON: u32 = 100_000;
    // (case, when the notice is up, the earliest time of each shutdown, warnings)
    let cases: [(&str, &[(u32, u32)], &[u32], usize); 5] = [
        ("empty for the whole minute", &[(0, ON)], &[55], 1),
        ("gone after 10 s", &[(0, 10)], &[], 1),
        // the last look inside the minute is at 58 s
        ("gone at the last check", &[(0, 59)], &[], 1),
        ("never empty", &[], &[], 0),
        ("comes back", &[(0, 10), (100, ON)], &[155], 2),
    ];
    for (name, notice, earliest, warnings) in cases {
        let r = run(script, notice);
        let in_time = r.shutdowns.len() == earliest.len() && r.shutdowns.iter().zip(earliest).all(|(at, e)| (*e..=e + 30).contains(at));
        if !in_time {
            return Err(format!("{name}: shutdown at {:?}, wanted {earliest:?}", r.shutdowns));
        }
        if r.dialogs != warnings {
            return Err(format!("{name}: {} warnings, wanted {warnings}", r.dialogs));
        }
        if r.caffeinate != "-i -t 90\n".repeat(warnings) {
            return Err(format!("{name}: caffeinate {:?}", r.caffeinate));
        }
        // idle sleep is held off during the minute (its 2 s steps) and at no other time
        if let Some(l) = r.awake.lines().find(|l| if l.starts_with("2 ") { *l != "2 held" } else { l.ends_with(" held") }) {
            return Err(format!("{name}: awake assertion {l:?}"));
        }
    }
    Ok(())
}

#[test]
fn shuts_down_only_after_a_whole_empty_minute() {
    check(SCRIPT).unwrap();
}

/// The cases above notice the mistakes that matter.
#[test]
fn a_broken_script_is_noticed() {
    let broken = [
        ("empty inverted", "[ -n \"$(ioreg", "[ -z \"$(ioreg"),
        ("no last check", "        if empty; then\n            say \"shutting down\"", "        if true; then\n            say \"shutting down\""),
        ("shorter wait", "-lt 30 ]", "-lt 20 ]"),
        ("two shutdowns", "shutdown -h now\n", "shutdown -h now\n            shutdown -h now\n"),
        ("sleep not held off", "caffeinate -i -t 90 &", "true &"),
        ("assertion kept", "        kill $awake 2>/dev/null\n        wait $awake 2>/dev/null\n", ""),
    ];
    for (name, from, to) in broken {
        assert_eq!(SCRIPT.matches(from).count(), 1, "{name}");
        let script = SCRIPT.replace(from, to);
        assert!(check(&script).is_err(), "{name}: not noticed");
    }
}
