//! anathema-bootfix sets WebKit's switch for drawing into bitmaps where there is no Metal, takes it away again where
//! there is, does the same with the Dock's minimise settings, and leaves a value alone that isn't its own. Runs the script against stand-ins for the macOS tools.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;

const BOOTFIX: &str = include_str!("../../../tools/m27/r273/pipeline/guest/anathema-bootfix.sh");

struct Mac(PathBuf);

impl Mac {
    fn new(name: &str) -> Mac {
        let dir = std::env::temp_dir().join(format!("anx-webkit-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("bin")).unwrap();
        let d = dir.display();
        for (tool, body) in [
            ("ioreg", format!("cat {d}/ioreg 2>/dev/null")),
            ("sysctl", format!("cat {d}/bootargs 2>/dev/null")),
            ("pgrep", format!("[ -e {d}/windowserver ]")),
            // only our keys; what loginwindow's preferences hold is asked first and isn't there
            (
                "defaults",
                format!(
                    "case $3 in WebKitDebugAcceleratedDrawingEnabled) f={d}/key ;; mineffect|minimize-to-application) f={d}/$3 ;; \
                     *) exit 1 ;; esac\ncase $1 in read) cat $f 2>/dev/null ;; write) case \"$4 $5\" in '-bool false') echo 0 > $f ;; \
                     '-bool true') echo 1 > $f ;; *) echo $5 > $f ;; esac ;; delete) rm $f ;; esac"
                ),
            ),
            ("chmod", "exit 0".into()),
        ] {
            let p = dir.join("bin").join(tool);
            fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        }
        // the parts for once per boot are done
        fs::write(dir.join("anathema-bootfix.done"), "").unwrap();
        let sh = BOOTFIX
            .replace("PATH=/usr/bin:/bin:/usr/sbin:/sbin", &format!("PATH={d}/bin:/usr/bin:/bin"))
            .replace("> /dev/console", "> /dev/null")
            .replace("/var/run/", &format!("{d}/"))
            .replace("/var/db/", &format!("{d}/"));
        fs::write(dir.join("bootfix"), sh).unwrap();
        let m = Mac(dir);
        m.set("windowserver", Some(""));
        m
    }

    fn set(&self, file: &str, text: Option<&str>) {
        match text {
            Some(t) => fs::write(self.0.join(file), t).unwrap(),
            None => fs::remove_file(self.0.join(file)).unwrap(),
        }
    }

    fn metal(&self, on: bool) {
        self.accelerators(if on { &[("AnathemaGA", false)] } else { &[] });
    }

    /// what ioreg prints for the accelerators that name the Metal layer; true: only for the programs on its list
    fn accelerators(&self, list: &[(&str, bool)]) {
        let one = |(class, apps): &(&str, bool)| {
            let apps = if *apps { "      \"AnathemaMetalApps\" = Yes\n" } else { "" };
            format!(
                "+-o {class}  <class {class}, id 0x100000321, registered, matched, active, busy 0 (0 ms), retain 7>\n    {{\n{apps}      \
                 \"MetalPluginName\" = \"AnathemaMetal-0123456789abcdef\"\n    }}\n    \n"
            )
        };
        self.set("ioreg", Some(&list.iter().map(one).collect::<String>()));
    }

    fn get(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.0.join(file)).ok().map(|s| s.trim().to_string())
    }

    /// the Dock's two keys
    fn dock(&self) -> (Option<String>, Option<String>) {
        (self.get("mineffect"), self.get("minimize-to-application"))
    }

    /// one run of the job; WebKit's key after it
    fn run(&self) -> Option<String> {
        assert!(Command::new("/bin/sh").arg(self.0.join("bootfix")).status().unwrap().success());
        self.get("key")
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn follows_the_card() {
    let m = Mac::new("card");
    let zero = Some("0".to_string());
    m.metal(false);
    assert_eq!(m.run(), zero);
    assert_eq!(m.run(), zero);
    // a card with a driver goes in
    m.metal(true);
    assert_eq!(m.run(), None);
    assert_eq!(m.run(), None);
    // the driver gives up, or the next start is a plain one: the card is there, Metal isn't
    m.metal(false);
    assert_eq!(m.run(), zero);
    // Metal for listed programs only: none for WebKit
    m.metal(true);
    m.set("bootargs", Some("-v anametal=1 dk=0x8001"));
    assert_eq!(m.run(), zero);
    m.set("bootargs", Some("-v anametal=12"));
    assert_eq!(m.run(), None);
}

/// A PC without a graphics driver of ours: the layer is named there too, but only for the programs on its list. WebKit
/// isn't one, and without the switch web pages lose text (Safari on the installed 0.2.0, 2026-12-27).
#[test]
fn metal_for_listed_programs_only_is_none_for_webkit() {
    let m = Mac::new("listed");
    let zero = Some("0".to_string());
    m.accelerators(&[("AnathemaMetalApps", true)]);
    assert_eq!(m.run(), zero);
    assert_eq!(m.run(), zero);
    // the display's own accelerator names it for them
    m.accelerators(&[("AnathemaGA", true)]);
    assert_eq!(m.run(), zero);
    // a card with Metal beside it, in either order
    for both in [[("AnathemaGA", false), ("AnathemaGA", true)], [("AnathemaGA", true), ("AnathemaGA", false)]] {
        m.accelerators(&both);
        assert_eq!(m.run(), None);
        assert_eq!(m.dock(), (None, None));
        m.accelerators(&[("AnathemaGA", true)]);
        assert_eq!(m.run(), zero);
        assert_eq!(m.dock(), ours());
    }
}

#[test]
fn waits_for_windowserver() {
    let m = Mac::new("early");
    m.metal(false);
    m.set("windowserver", None);
    assert_eq!(m.run(), None);
    m.set("windowserver", Some(""));
    assert_eq!(m.run().as_deref(), Some("0"));
    m.metal(true);
    m.set("windowserver", None);
    assert_eq!(m.run().as_deref(), Some("0"));
}

#[test]
fn leaves_somebody_elses_value_alone() {
    for theirs in ["0", "1"] {
        let m = Mac::new(&format!("own{theirs}"));
        m.set("key", Some(theirs));
        for metal in [false, true, false, true] {
            m.metal(metal);
            assert_eq!(m.run().as_deref(), Some(theirs), "Metal {metal}");
        }
    }
    // ours, then changed by somebody: theirs from then on
    let m = Mac::new("changed");
    m.metal(false);
    m.run();
    m.set("key", Some("1"));
    for metal in [false, true, false, true] {
        m.metal(metal);
        assert_eq!(m.run().as_deref(), Some("1"), "Metal {metal}");
    }
}

fn ours() -> (Option<String>, Option<String>) {
    (Some("scale".into()), Some("1".into()))
}

#[test]
fn the_dock_follows_the_card() {
    let m = Mac::new("dock");
    for _ in 0..2 {
        m.metal(false);
        m.run();
        assert_eq!(m.dock(), ours());
        m.metal(true);
        m.run();
        assert_eq!(m.dock(), (None, None));
    }
}

#[test]
fn the_dock_keeps_somebody_elses_values() {
    let m = Mac::new("dockown");
    m.set("mineffect", Some("genie"));
    for metal in [false, true, false] {
        m.metal(metal);
        m.run();
        assert_eq!(m.get("mineffect").as_deref(), Some("genie"), "Metal {metal}");
    }
    assert_eq!(m.get("minimize-to-application").as_deref(), Some("1"));
    // ours, then changed by somebody: theirs from then on
    m.set("minimize-to-application", Some("0"));
    for metal in [true, false] {
        m.metal(metal);
        m.run();
        assert_eq!(m.get("minimize-to-application").as_deref(), Some("0"), "Metal {metal}");
    }
}

#[test]
fn at_the_start_it_waits_for_windowserver() {
    let m = Mac::new("boot");
    m.metal(false);
    m.set("windowserver", None);
    fs::remove_file(m.0.join("anathema-bootfix.done")).unwrap();
    // only up to the end of the part under test: what follows touches the machine
    let sh = fs::read_to_string(m.0.join("bootfix")).unwrap();
    let cut = sh.find("# the rest once per boot").unwrap();
    // part 1 asks the real loginwindow preferences through our stub, which knows none
    fs::write(m.0.join("bootfix"), &sh[..cut]).unwrap();
    let mut job = Command::new("/bin/sh").arg(m.0.join("bootfix")).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(2));
    assert_eq!(m.dock(), (None, None));
    m.set("windowserver", Some(""));
    assert!(job.wait().unwrap().success());
    assert_eq!(m.dock(), ours());
}

#[test]
fn metal_for_programs_only_is_no_card_for_the_dock() {
    let m = Mac::new("apps");
    m.set("ioreg", Some("      \"MetalPluginName\" = \"AnathemaMetal\"\n      \"AnathemaMetalApps\" = Yes\n"));
    m.run();
    assert_eq!(m.dock(), ours());
    m.metal(true);
    m.run();
    assert_eq!(m.dock(), (None, None));
}

/// Also where 0.1.3 had set the switch: the layer for programs came with 0.2.0 and is no reason to take it away.
#[test]
fn metal_for_programs_only_is_no_card_for_web_pages() {
    let m = Mac::new("appsweb");
    let zero = Some("0".to_string());
    let apps = Some("      \"MetalPluginName\" = \"AnathemaMetal\"\n      \"AnathemaMetalApps\" = Yes\n");
    m.set("ioreg", apps);
    assert_eq!(m.run(), zero);
    m.metal(false);
    assert_eq!(m.run(), zero);
    m.set("ioreg", apps);
    assert_eq!(m.run(), zero);
    m.metal(true);
    assert_eq!(m.run(), None);
}
