//! anathema-bootfix keeps macOS's own setting that FileVault can't be turned on, for the PC the drive is in at this
//! start: FileVault's switch would go on and encrypt nothing. Runs the script against stand-ins for the macOS tools.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

const BOOTFIX: &str = include_str!("../../../tools/m27/r273/pipeline/guest/anathema-bootfix.sh");

struct Mac(PathBuf);

impl Mac {
    fn new(name: &str) -> Mac {
        let dir = std::env::temp_dir().join(format!("anx-fvswitch-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bin")).unwrap();
        let d = dir.display();
        for (tool, body) in [
            ("ioreg", format!("cat {d}/ioreg 2>/dev/null")),
            // the record's attributes, one file each, named as macOS prints them
            (
                "dscl",
                format!(
                    "echo \"$*\" >> {d}/calls; [ ! -e {d}/refuse ] || exit 1; r={d}/record\n\
                     case $2 in -read) [ -d $r ] || exit 56; grep -H . $r/* ;;\n\
                     -create) mkdir -p $r; echo \"$5\" > $r/$4 ;; -mcxset) echo \"$4 $5 $6 $7 $8\" > $r/MCXSettings ;; esac"
                ),
            ),
            ("defaults", "exit 1".into()),
            ("pgrep", "exit 1".into()),
            ("pmset", "exit 0".into()),
            ("launchctl", "exit 0".into()),
            ("diskutil", "exit 0".into()),
            ("mkdir", "case \"$*\" in *Cryptexes*) exit 1 ;; esac; exec /bin/mkdir \"$@\"".into()),
        ] {
            let p = dir.join("bin").join(tool);
            fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        }
        let sh = BOOTFIX
            .replace("PATH=/usr/bin:/bin:/usr/sbin:/sbin", &format!("PATH={d}/bin:/usr/bin:/bin"))
            .replace("> /dev/console", &format!(">> {d}/log"))
            .replace("/Library/Anathema/anathema-datavol", ":")
            .replace("/var/run/", &format!("{d}/"))
            .replace("/var/db/", &format!("{d}/"));
        fs::write(dir.join("bootfix"), sh).unwrap();
        Mac(dir)
    }

    fn pc(&self, uuid: &str) {
        fs::write(self.0.join("ioreg"), format!("      \"IOPlatformUUID\" = \"{uuid}\"\n      \"model\" = <\"Mac\">\n")).unwrap();
    }

    fn get(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap_or_default().trim().to_string()
    }

    /// a start of macOS and a later run of the job; how many calls changed the directory
    fn start(&self) -> usize {
        let _ = fs::remove_file(self.0.join("anathema-bootfix.done"));
        fs::write(self.0.join("calls"), "").unwrap();
        for _ in 0..2 {
            assert!(Command::new("/bin/sh").arg(self.0.join("bootfix")).status().unwrap().success());
        }
        self.get("calls").lines().filter(|l| !l.contains(" -read ")).count()
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_switch_is_off_from_the_first_start() {
    let m = Mac::new("first");
    m.pc("AAAA-1");
    assert_eq!(m.start(), 3);
    assert_eq!(m.get("record/HardwareUUID"), "AAAA-1");
    assert_eq!(m.get("record/MCXSettings"), "com.apple.MCX dontAllowFDEEnable always -bool true");
    assert_eq!(m.start(), 0, "nothing to do at the next start");
}

#[test]
fn follows_the_drive_to_another_pc() {
    let m = Mac::new("moved");
    m.pc("AAAA-1");
    m.start();
    m.pc("BBBB-2");
    assert!(m.start() > 0);
    assert_eq!(m.get("record/HardwareUUID"), "BBBB-2");
    // a record that lost the setting gets it back
    fs::remove_file(m.0.join("record/MCXSettings")).unwrap();
    assert!(m.start() > 0);
    assert!(m.get("record/MCXSettings").contains("dontAllowFDEEnable"));
}

#[test]
fn says_when_it_could_not() {
    let m = Mac::new("refused");
    m.pc("AAAA-1");
    fs::write(m.0.join("refuse"), "").unwrap();
    m.start();
    assert!(m.get("log").contains("could not turn FileVault's switch off"));
    // without a hardware UUID no record could be found again
    fs::write(m.0.join("ioreg"), "").unwrap();
    fs::remove_file(m.0.join("refuse")).unwrap();
    assert_eq!(m.start(), 0);
}
