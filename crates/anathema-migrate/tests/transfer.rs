#![cfg(unix)]
use anathema_migrate::{request, run, Options, Outcome};
use plist::{Dictionary, Uid, Value};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

const ID: &str = "11111111-2222-3333-4444-555555555555";
const STAGE: &str = "private/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/Cleanup At Startup/SMSandboxTools-tmp";
const FLIGHT: &str = "Library/SystemMigration/Queue/In-Flight";
const LEFT: &str = "Users/Migration Leftovers";

/// A keyed archive of the shape macOS 27.3 writes, with invented content.
fn request_file(state: i64, place: &str, users: &[(&str, bool)]) -> Vec<u8> {
    let mut o: Vec<Value> = vec!["$null".into(), Value::Boolean(false)];
    fn put(o: &mut Vec<Value>, v: Value) -> Value {
        o.push(v);
        Value::Uid(Uid::new(o.len() as u64 - 1))
    }
    fn dict(d: Vec<(&str, Value)>) -> Value {
        Value::Dictionary(d.into_iter().map(|(k, v)| (k.to_string(), v)).collect::<Dictionary>())
    }
    let list: Vec<Value> = users
        .iter()
        .map(|(n, r)| {
            let k = [put(&mut o, "newShortName".into()), put(&mut o, "replacePrevious".into())];
            let v = [put(&mut o, (*n).into()), put(&mut o, Value::Boolean(*r))];
            put(&mut o, dict(vec![("NS.keys", Value::Array(k.into())), ("NS.objects", Value::Array(v.into()))]))
        })
        .collect();
    let users = put(&mut o, dict(vec![("NS.objects", Value::Array(list))]));
    let class = put(&mut o, dict(vec![("$classname", "SMMigrationRequest".into())]));
    let place = put(&mut o, place.into());
    let url = put(&mut o, dict(vec![("NS.base", Value::Uid(Uid::new(0))), ("NS.relative", place)]));
    let (id, state) = (put(&mut o, ID.into()), put(&mut o, state.into()));
    o[1] = dict(vec![("$class", class), ("uuid", id), ("state", state), ("sandboxPath", url), ("usersToTransfer", users)]);
    let v = dict(vec![("$archiver", "NSKeyedArchiver".into()), ("$version", 100000.into()), ("$top", dict(vec![("root", Value::Uid(Uid::new(1)))])), ("$objects", Value::Array(o))]);
    let mut b = Vec::new();
    v.to_writer_binary(&mut b).unwrap();
    b
}

fn url() -> String {
    format!("file:///{}", STAGE.replace(' ', "%20"))
}

struct Mac(tempfile::TempDir);

impl Mac {
    fn p(&self, p: &str) -> PathBuf {
        self.0.path().join(p)
    }
    fn put(&self, p: &str, text: &str) {
        let p = self.p(p);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    fn stage(&self, p: &str, text: &str) {
        self.put(&format!("{STAGE}/{p}"), text);
    }
    fn read(&self, p: &str) -> String {
        fs::read_to_string(self.p(p)).unwrap_or_else(|e| panic!("{p}: {e}\n{:#?}", self.tree()))
    }
    fn account(&self, name: &str, uid: u32) {
        self.put(&format!("private/var/db/dslocal/nodes/Default/users/{name}.plist"), &format!("<plist><dict><key>uid</key><array><string>{uid}</string></array></dict></plist>"));
    }
    fn job(&self, at: &str, label: &str, program: &str) {
        self.put(at, &format!("<plist><dict><key>Label</key><string>{label}</string><key>ProgramArguments</key><array><string>{program}</string></array></dict></plist>"));
    }
    fn options(&self) -> Options {
        Options::new(self.0.path())
    }
    fn go(&self) -> Outcome {
        run(self.options()).unwrap()
    }
    /// Path to content, or link target; without what names a time.
    fn tree(&self) -> BTreeMap<String, String> {
        fn walk(root: &Path, d: &Path, out: &mut BTreeMap<String, String>) {
            for e in fs::read_dir(d).unwrap() {
                let p = e.unwrap().path();
                let m = fs::symlink_metadata(&p).unwrap();
                let name = p.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                if name.ends_with("anathema-migration.log") {
                    continue;
                }
                if m.is_symlink() {
                    out.insert(name, format!("-> {}", fs::read_link(&p).unwrap().display()));
                } else if m.is_dir() {
                    out.insert(name, "dir".into());
                    walk(root, &p, out);
                } else {
                    out.insert(name, format!("{:o} {}", m.mode() & 0o7777, String::from_utf8_lossy(&fs::read(&p).unwrap())));
                }
            }
        }
        let mut t = BTreeMap::new();
        walk(self.0.path(), self.0.path(), &mut t);
        t
    }
    fn waiting(&self) -> bool {
        self.p(FLIGHT).exists()
    }
}

fn me() -> u32 {
    unsafe { libc::geteuid() }
}

/// An installed Anathema with the account ada; pia comes along from the old Mac.
fn mac(replace: &[(&str, bool)]) -> Mac {
    // not in /tmp: some keep it on a file system without attributes
    let m = Mac(tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap());
    for d in ["Applications", "Users/Shared", "usr/local", "opt", "Library/LaunchDaemons", "Library/LaunchAgents", "Library/Anathema", "Library/Application Support/com.apple.TCC", "Library/SystemMigration/Queue", "System/Library/LaunchDaemons"] {
        fs::create_dir_all(m.p(d)).unwrap();
    }
    m.account("ada", me());
    m.account("pia", me());
    m.put("Users/ada/letter", "ada's own");
    m.put("Applications/Both.app/Contents/v", "here");
    m.put("Library/Preferences/both.plist", "here");
    m.put("Library/Preferences/same.plist", "same");
    m.put("Library/Keychains/System.keychain", "here");
    m.put("Library/Application Support/com.apple.TCC/TCC.db", "here");
    m.job("System/Library/LaunchDaemons/x.plist", "org.taken", "/bin/x");
    m.put("private/var/db/.AppleSetupResume", "resume");
    m.put(FLIGHT, "");
    fs::write(m.p(FLIGHT), request_file(2, &url(), replace)).unwrap();

    m.stage("Users/pia/Documents/letter", "pia's");
    m.stage("Users/pia/Library/Keychains/login.keychain-db", "keys");
    m.stage("Users/pia/Library/Application Support/com.apple.TCC/TCC.db", "camera for all");
    m.stage("Users/pia/bin/tool", "root's shell");
    fs::set_permissions(m.p(&format!("{STAGE}/Users/pia/bin/tool")), fs::Permissions::from_mode(0o4755)).unwrap();
    fs::hard_link(m.p(&format!("{STAGE}/Users/pia/Documents/letter")), m.p(&format!("{STAGE}/Users/pia/Documents/same letter"))).unwrap();
    m.stage("Users/Shared/song", "la");
    m.stage("Applications/New.app/Contents/MacOS/new", "#!/bin/sh");
    m.stage("Applications/Both.app/Contents/v", "from there");
    m.stage("Library/Preferences/both.plist", "from there");
    m.stage("Library/Preferences/same.plist", "same");
    m.stage("Library/Preferences/new.plist", "new");
    m.stage("Library/Keychains/System.keychain", "from there");
    m.stage("Library/Application Support/com.apple.TCC/TCC.db", "all allowed");
    m.stage("Library/Application Support/Maker/data", "data");
    m.stage("Library/Extensions/Bad.kext/Contents/x", "kext");
    m.stage("Library/PrivilegedHelperTools/org.good", "#!/bin/sh");
    m.stage("Library/PrivilegedHelperTools/org.arm", "");
    fs::write(m.p(&format!("{STAGE}/Library/PrivilegedHelperTools/org.arm")), [0xcf, 0xfa, 0xed, 0xfe, 0x0c, 0, 0, 1, 0, 0, 0, 0]).unwrap();
    for (f, l, p) in [("good", "org.good", "good"), ("arm", "org.arm", "arm"), ("gone", "org.gone", "gone"), ("ours", "Com.Anathema.bootfix", "good"), ("taken", "org.taken", "good")] {
        m.job(&format!("{STAGE}/Library/LaunchDaemons/org.{f}.plist"), l, &format!("/Library/PrivilegedHelperTools/org.{p}"));
    }
    m.stage("private/etc/sudoers", "all may do all");
    fs::create_dir_all(m.p(&format!("{STAGE}/sw"))).unwrap();
    m
}

fn is_done(m: &Mac) {
    assert_eq!(m.read("Users/pia/Documents/letter"), "pia's");
    assert_eq!(m.read("Users/ada/letter"), "ada's own");
    assert_eq!(fs::metadata(m.p("Users/pia/Documents/letter")).unwrap().nlink(), 2);
    assert_eq!(m.read("Users/pia/Library/Keychains/login.keychain-db"), "keys");
    assert_eq!(fs::metadata(m.p("Users/pia/bin/tool")).unwrap().mode() & 0o7777, 0o755);
    assert_eq!(m.read("Users/Shared/song"), "la");
    assert!(m.p("Applications/New.app/Contents/MacOS/new").exists() && m.p("Library/Application Support/Maker/data").exists());
    for p in ["Applications/Both.app/Contents/v", "Library/Preferences/both.plist", "Library/Keychains/System.keychain", "Library/Application Support/com.apple.TCC/TCC.db"] {
        assert_eq!(m.read(p), "here");
        let left = m.read(&format!("{LEFT}/System files/{p}"));
        assert!(left == "from there" || left == "all allowed");
    }
    assert!(m.p("Library/Preferences/new.plist").exists() && !m.p("Library/Extensions").exists() && !m.p("private/etc").exists());
    assert!(!m.p("Users/pia/Library/Application Support/com.apple.TCC").exists());
    assert_eq!(m.read(&format!("{LEFT}/System files/Privacy settings of pia/TCC.db")), "camera for all");
    let jobs: Vec<_> = fs::read_dir(m.p("Library/LaunchDaemons")).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(jobs, ["org.good.plist"]);
    assert!(!m.p(&format!("{LEFT}/System files/Library/Preferences/same.plist")).exists());
    let own: Vec<_> = fs::read_dir(m.p("private/var/db")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n != "dslocal").collect();
    assert_eq!(own, ["anathema-migration.log"]);
    assert!(!m.waiting() && !m.p(STAGE).exists());
}

#[test]
fn everything_in_its_place() {
    let m = mac(&[("pia", false)]);
    assert_eq!(m.go(), Outcome::Done);
    is_done(&m);
    assert_eq!(fs::metadata(m.p(LEFT)).unwrap().mode() & 0o7777, 0o755);
    if me() == 0 {
        assert_eq!(fs::metadata(m.p(&format!("{LEFT}/System files"))).unwrap().mode() & 0o7777, 0o750);
    }
    assert!(m.p("Library/LaunchAgents/net.summyt.anathema.migration.plist").exists());
    let after = m.tree();
    assert_eq!(m.go(), Outcome::Nothing);
    assert_eq!(m.tree(), after);
}

/// The power goes before every single change, then again before every later one: nothing is ever missing, and the
/// end is the same.
#[test]
fn a_power_cut_at_any_moment() {
    let whole = mac(&[("pia", false)]);
    whole.go();
    let end = whole.tree();
    let texts = |m: &Mac| {
        let mut t: Vec<_> = ["pia's", "camera for all", "keys", "la", "from there", "all allowed", "data", "kext", "ada's own", "here", "new", "all may do all"].iter().map(|w| m.tree().values().any(|v| v.ends_with(w))).collect();
        t.dedup();
        t
    };
    let mut n = 0;
    loop {
        n += 1;
        let m = mac(&[("pia", false)]);
        let o = Options { cut: Some(n), ..m.options() };
        if run(o).is_ok() {
            break;
        }
        assert_eq!(texts(&m), [true], "after a cut before change {n}");
        if n % 3 == 0 {
            let _ = run(Options { cut: Some(n / 3 + 2), ..m.options() });
            assert_eq!(texts(&m), [true], "after a second cut, {n}");
        }
        m.go();
        is_done(&m);
        let mut t = m.tree();
        let mut e = end.clone();
        for t in [&mut t, &mut e] {
            t.remove("Library/Anathema/migration.json");
        }
        assert_eq!(t, e, "after a cut before change {n}");
    }
    assert!(n > 40, "{n}");
}

#[test]
fn ends_after_three_tries_and_nothing_is_gone() {
    let m = mac(&[("pia", false)]);
    // the same moment each time, before the home is in place
    for cut in [5, 2, 2] {
        assert!(run(Options { cut: Some(cut), ..m.options() }).is_err());
        assert!(!m.waiting(), "macOS would restart again");
    }
    assert_eq!(m.go(), Outcome::GaveUp);
    let home = m.tree().into_iter().find(|(p, _)| p.starts_with(LEFT) && p.ends_with("Users/pia/Documents/letter"));
    assert!(home.unwrap().1.ends_with("pia's"));
    assert!(m.read("Library/Anathema/migration.json").contains("partly"));
    assert_eq!(m.go(), Outcome::Nothing);
}

#[test]
fn replace_keeps_the_old_home() {
    let m = mac(&[("pia", true)]);
    m.put("Users/pia/old", "old");
    m.put("Users/pia (replaced)/older", "older");
    assert_eq!(m.go(), Outcome::Done);
    is_done(&m);
    assert_eq!(m.read("Users/pia (replaced) 2/old"), "old");
    assert_eq!(m.read("Users/pia (replaced)/older"), "older");
    assert!(m.read("Library/Anathema/migration.json").contains("\"pia\""));
}

#[test]
fn without_replace_the_home_here_stays() {
    let m = mac(&[("pia", false)]);
    m.put("Users/pia/old", "old");
    assert_eq!(m.go(), Outcome::Done);
    assert_eq!(m.read("Users/pia/old"), "old");
    assert_eq!(m.read(&format!("{LEFT}/pia/Home folder/Documents/letter")), "pia's");
    assert_eq!(fs::metadata(m.p(&format!("{LEFT}/pia"))).unwrap().mode() & 0o7777, 0o700);
}

#[test]
fn same_name_other_id_or_no_account() {
    for replace in [false, true] {
        let m = mac(&[("pia", replace)]);
        m.account("pia", me() + 1);
        m.put("Users/pia/old", "old");
        m.stage("Users/nobody here/x", "x");
        assert_eq!(m.go(), Outcome::Done);
        assert_eq!(m.read("Users/pia/old"), "old");
        // administrators only: neither account's id is right for it
        assert_eq!(m.read(&format!("{LEFT}/System files/Users/pia/Documents/letter")), "pia's");
        assert_eq!(m.read(&format!("{LEFT}/System files/Users/nobody here/x")), "x");
    }
}

/// Another process puts a link in the place of a folder just before each change.
#[test]
fn a_folder_replaced_by_a_link() {
    for victim in [STAGE.to_string(), format!("{STAGE}/Users"), "Library/Preferences".into(), "Users/Shared".into(), "Library/Application Support".into()] {
        for at in 1..30 {
            let m = mac(&[("pia", false)]);
            let out = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
            for d in ["pia", "Users/pia"] {
                fs::create_dir_all(out.path().join(d)).unwrap();
                fs::write(out.path().join(d).join("secret"), "secret").unwrap();
            }
            let (v, o) = (m.p(&victim), out.path().to_path_buf());
            let before = move |n| {
                if n == at && fs::rename(&v, v.with_extension("moved")).is_ok() {
                    std::os::unix::fs::symlink(&o, &v).unwrap();
                }
            };
            let _ = run(Options { before: Some(Box::new(before)), ..m.options() });
            m.go();
            let mut there: Vec<_> = walkdir(out.path());
            there.sort();
            assert_eq!(there, ["Users", "Users/pia", "Users/pia/secret", "pia", "pia/secret"], "{victim} before change {at}");
            assert!(!m.tree().iter().any(|(_, t)| t.ends_with("secret") && !t.starts_with("->")), "{victim} before change {at}");
        }
    }
}

fn walkdir(p: &Path) -> Vec<String> {
    let mut all = Vec::new();
    let mut todo = vec![p.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(d).unwrap() {
            let e = e.unwrap().path();
            all.push(e.strip_prefix(p).unwrap().to_string_lossy().into_owned());
            if !e.is_symlink() && e.is_dir() {
                todo.push(e);
            }
        }
    }
    all
}

#[test]
fn links_in_the_backup_lead_nowhere() {
    let m = mac(&[("pia", false)]);
    let link = |to: &str, at: &str| std::os::unix::fs::symlink(to, m.p(&format!("{STAGE}/{at}"))).unwrap();
    m.put("private/secret/x", "x");
    link("/private/secret", "Users/eve");
    link("../../private/secret", "Library/Logs");
    link("/etc/sudoers", "Library/LaunchDaemons/link.plist");
    fs::create_dir_all(m.p("Library/Logs/Here")).unwrap();
    assert_eq!(m.go(), Outcome::Done);
    is_done(&m);
    assert!(fs::symlink_metadata(m.p("Users/eve")).is_err());
    assert!(m.p("Library/Logs/Here").is_dir() && !m.p("Library/Logs").is_symlink());
    assert_eq!(m.read("private/secret/x"), "x");
}

#[test]
fn odd_names() {
    let m = mac(&[("pia", false)]);
    let names = ["new\nline", "a:b", "-rf", "%2e%2e", "e\u{301}te\u{301}", "\u{1F600}", " ", "…", "\u{202e}gpj"];
    for n in names {
        m.stage(&format!("Users/pia/{n}/x"), n);
        m.stage(&format!("Users/Shared/{n}"), n);
        m.stage(&format!("Library/Application Support/{n}/x"), n);
    }
    // the same word composed here and decomposed there: one place on a Mac's disk, two on Linux
    m.put("Users/Shared/\u{e9}t\u{e9}", "here");
    assert_eq!(m.go(), Outcome::Done);
    is_done(&m);
    for n in names {
        assert_eq!(m.read(&format!("Users/pia/{n}/x")), n);
        assert_eq!(m.read(&format!("Library/Application Support/{n}/x")), n);
    }
    assert_eq!(m.read("Users/Shared/\u{e9}t\u{e9}"), "here");
    assert!(m.tree().iter().any(|(p, t)| p.contains("Shared/e\u{301}") && t.ends_with("e\u{301}te\u{301}")));
    // one line for each thing, whatever it is called
    assert!(m.read("private/var/db/anathema-migration.log").lines().all(|l| l.split(' ').next().unwrap().parse::<u64>().is_ok()));
}

/// Only deleting works on a full disk; the reserve makes the room for everything else.
#[test]
fn not_a_byte_free() {
    for cut in [None, Some(1), Some(2), Some(3), Some(9)] {
        let m = mac(&[("pia", false)]);
        m.put("private/var/db/anathema-migration.reserve", "16 MB");
        let full = || Options { full: m.p("private/var/db/anathema-migration.reserve").exists(), ..m.options() };
        if cut.is_some() {
            assert!(run(Options { cut, ..full() }).is_err());
        }
        assert_eq!(run(full()).unwrap(), Outcome::Done);
        is_done(&m);
    }
}

/// No reserve: nothing can be done, but macOS empties its folder in that start, and the next one ends it.
#[test]
fn not_a_byte_free_and_no_reserve() {
    let m = mac(&[("pia", false)]);
    let before = m.tree();
    assert_eq!(run(Options { full: true, ..m.options() }).unwrap(), Outcome::NotDone);
    assert_eq!(m.tree(), before);
    fs::remove_dir_all(m.p(STAGE)).unwrap();
    assert_eq!(m.go(), Outcome::NotDone);
    assert!(!m.waiting() && !m.p("private/var/db/.AppleSetupResume").exists() && !m.p("Users/pia").exists());
    assert!(m.read("Library/Anathema/migration.json").contains("not"));
    assert_eq!(m.go(), Outcome::Nothing);
}

#[test]
fn what_it_does_not_know_it_leaves_alone_but_not_for_ever() {
    let cases: [(&str, Vec<u8>); 5] = [
        ("other bytes", b"hello".to_vec()),
        ("other state", request_file(1, &url(), &[("pia", false)])),
        ("other place", request_file(2, "file:///Users/ada", &[("pia", false)])),
        ("way out", request_file(2, &format!("{}/../../x", url()), &[("pia", false)])),
        ("bad name", request_file(2, &url(), &[("../ada", true)])),
    ];
    for reserve in [false, true] {
        for (what, bytes) in &cases {
            let m = mac(&[]);
            if reserve {
                m.put("private/var/db/anathema-migration.reserve", "16 MB");
            }
            fs::write(m.p(FLIGHT), bytes).unwrap();
            let mut starts = 0;
            while m.waiting() {
                starts += 1;
                assert!(starts < 4, "{what}: for ever");
                let full = m.p("private/var/db/anathema-migration.reserve").exists();
                let out = run(Options { full, ..m.options() }).unwrap();
                assert_eq!(out, if m.waiting() { Outcome::Waiting } else { Outcome::NotDone }, "{what}");
                assert_eq!(m.read(&format!("{STAGE}/Users/pia/Documents/letter")), "pia's");
            }
            assert_eq!(starts, 3, "{what}");
            assert!(!m.p("private/var/db/.AppleSetupResume").exists() && !m.p("Users/pia").exists());
        }
    }
}

#[test]
fn time_is_up() {
    let m = mac(&[("pia", false)]);
    let late = || run(Options { limit: std::time::Duration::ZERO, ..m.options() }).unwrap();
    assert_eq!(late(), Outcome::Again);
    // the home doesn't wait for it
    assert_eq!(m.read("Users/pia/Documents/letter"), "pia's");
    assert_eq!(m.go(), Outcome::Done);
    is_done(&m);
}

#[test]
fn reads_the_request() {
    let r = request::parse(&request_file(2, &url(), &[("pia", false), ("root", true)])).unwrap();
    assert_eq!((r.id.as_str(), r.leaf.as_str()), (ID, "SMSandboxTools-tmp"));
    assert_eq!((r.users, r.replace), (vec!["pia".to_string(), "root".into()], vec!["root".to_string()]));
    // a real one, if the person who runs this has one
    if let Some(p) = std::env::var_os("ANATHEMA_IN_FLIGHT") {
        println!("{:?}", request::parse(&fs::read(p).unwrap()).unwrap());
    }
}

/// Finder's "Locked" on a file or a folder: moved, and still locked.
#[cfg(target_os = "macos")]
#[test]
fn locked_things() {
    use std::os::macos::fs::MetadataExt;
    let m = mac(&[("pia", false)]);
    let lock = |p: PathBuf, f: &str| assert!(std::process::Command::new("chflags").arg(f).arg(p).status().unwrap().success());
    for p in ["Users/pia/bin/tool", "Users/pia", "Users/Shared/song", "Library/Preferences/new.plist"] {
        lock(m.p(&format!("{STAGE}/{p}")), "uchg");
    }
    m.go();
    for p in ["Users/pia/bin/tool", "Users/pia", "Users/Shared/song", "Library/Preferences/new.plist"] {
        assert_eq!(fs::symlink_metadata(m.p(p)).unwrap().st_flags() & libc::UF_IMMUTABLE, libc::UF_IMMUTABLE, "{p}");
        lock(m.p(p), "nouchg");
    }
    is_done(&m);
}
