use crate::fd::{c, same, Dir, Stat};
use crate::{jobs, request};
use std::collections::HashSet;
use std::ffi::CStr;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const QUEUE: &str = "Library/SystemMigration/Queue";
const REQUEST: &CStr = c"In-Flight";
/// Opens Setup Assistant at the next start, which then waits for ever for a transfer that is over.
const RESUME: &CStr = c".AppleSetupResume";
const DB: &str = "private/var/db";
const JOB: &str = "anathema-migration-";
const SEEN: &str = "anathema-migration-seen.";
/// 16 MB the installation puts there. A full APFS refuses renames too (seen on genuine 27.3); deleting this file works
/// and makes room at once (seen in a VM with 27.3's apfs.kext). Without it there would be no way out of a full disk.
const RESERVE: &CStr = c"anathema-migration.reserve";
const LOG: &CStr = c"anathema-migration.log";
const TRIES: u32 = 3;
const DEEPEST: usize = 200;

/// Never put in place: ours, what macOS loads into its kernel or trusts, who may do what, and keys of the old Mac.
const NEVER: [&str; 20] = [
    "Library/Anathema",
    "Library/Application Support/com.apple.TCC",
    "Library/Apple",
    "Library/DirectoryServices",
    "Library/DriverExtensions",
    "Library/Extensions",
    "Library/Filesystems",
    "Library/KernelCollections",
    "Library/Keychains",
    "Library/Managed Preferences",
    "Library/OpenDirectory",
    "Library/Sandbox",
    "Library/Security",
    "Library/StagedDriverExtensions",
    "Library/StagedExtensions",
    "Library/StagedFrameworks",
    "Library/SystemExtensions",
    "Library/SystemMigration",
    "Library/Updates",
    "Users/Migration Leftovers",
];

const UNITS: [&str; 18] = [
    "app", "appex", "bundle", "component", "driver", "framework", "kext", "mdimporter", "pkg", "plugin", "prefpane", "qlgenerator", "saver", "service", "systemextension", "vst", "vst3", "xpc",
];

pub struct Options {
    /// "/" but in tests
    pub root: PathBuf,
    /// looking through files for set-user-ID bits ends after this long and goes on at the next start
    pub limit: Duration,
    /// tests: the power goes before the change of this number
    pub cut: Option<usize>,
    /// tests: called before each change, with its number
    pub before: Option<Box<dyn FnMut(usize)>>,
    /// tests: a disk without a free byte, on which only deleting works
    pub full: bool,
}

impl Options {
    pub fn new(root: impl Into<PathBuf>) -> Options {
        Options { root: root.into(), limit: Duration::from_secs(600), cut: None, before: None, full: false }
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Outcome {
    Nothing,
    /// not understood, left alone for now
    Waiting,
    /// a part is still to be done at the next start
    Again,
    Done,
    /// tried [`TRIES`] times: the rest is in the leftovers
    GaveUp,
    /// nothing was put in place
    NotDone,
}

/// The power went (tests only).
#[derive(Debug)]
pub struct Cut;
type R<T = ()> = Result<T, Cut>;

struct Mover {
    o: Options,
    root: Dir,
    db: Dir,
    log: Option<std::fs::File>,
    start: Instant,
    said: Instant,
    changes: usize,
    /// staged things that are never put in place, and the folders above them, which can't move as a whole
    never: HashSet<u64>,
    above: HashSet<u64>,
    failed: usize,
    left: usize,
    placed: usize,
    looked: usize,
    /// the time for looking through files is up
    late: bool,
    replaced: Vec<String>,
}

pub fn run(o: Options) -> io::Result<Outcome> {
    let root = Dir::root(&o.root)?;
    let db = root.walk(DB)?;
    let log = if o.full { None } else { db.append(LOG).ok() };
    let now = Instant::now();
    let mut m = Mover { o, root, db, log, start: now, said: now, changes: 0, never: HashSet::new(), above: HashSet::new(), failed: 0, left: 0, placed: 0, looked: 0, late: false, replaced: Vec::new() };
    m.all().unwrap_or(Err(io::Error::other("the power went")))
}

fn text(n: &CStr) -> String {
    n.to_string_lossy().into_owned()
}

/// Root's id but in tests.
fn me() -> u32 {
    // SAFETY: only asks
    unsafe { libc::geteuid() }
}

fn full() -> io::Error {
    io::Error::from_raw_os_error(libc::ENOSPC)
}

/// `NAME`, else `NAME 2` and so on, until `f` says something else than "there is one".
fn numbered<T>(name: &str, mut f: impl FnMut(&CStr) -> R<io::Result<T>>) -> R<io::Result<T>> {
    let mut r = f(&c(name))?;
    for i in 2..100 {
        match &r {
            Err(e) if [Some(libc::EEXIST), Some(libc::ENOTEMPTY)].contains(&e.raw_os_error()) || e.kind() == io::ErrorKind::AlreadyExists => r = f(&c(&format!("{name} {i}")))?,
            _ => break,
        }
    }
    Ok(r)
}

impl Mover {
    /// For the person who looks for a file later: names, so only root may read it.
    fn note(&mut self, s: &str) {
        if let Some(f) = &mut self.log {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let _ = writeln!(f, "{t} {}", s.escape_debug());
        }
    }

    /// Also on the start screen's log: no names there.
    fn say(&mut self, s: &str) {
        self.said = Instant::now();
        println!("anathema: transfer: {s} ({} s)", self.start.elapsed().as_secs());
        self.note(s);
    }

    /// Every change on the disk comes through here first.
    fn change(&mut self) -> R {
        self.changes += 1;
        if let Some(f) = &mut self.o.before {
            f(self.changes);
        }
        if self.said.elapsed() > Duration::from_secs(10) {
            self.say(&format!("still at it: {} put in place, {} looked at", self.placed, self.looked));
        }
        if self.o.cut == Some(self.changes) { Err(Cut) } else { Ok(()) }
    }

    fn mv(&mut self, from: &Dir, name: &CStr, to: &Dir, new: &CStr) -> R<io::Result<()>> {
        self.roomy(|| from.rename(name, to, new))
    }

    fn make(&mut self, d: &Dir, name: &CStr, mode: u32, uid: u32, gid: u32) -> R<io::Result<Dir>> {
        self.roomy(|| d.make(name, mode, uid, gid))
    }

    fn write(&mut self, d: &Dir, name: &CStr, b: &[u8], mode: u32) -> R<io::Result<()>> {
        self.roomy(|| d.write(name, b, mode))
    }

    /// A change that needs room on the disk; the reserve goes if there is none.
    fn roomy<T>(&mut self, f: impl Fn() -> io::Result<T>) -> R<io::Result<T>> {
        self.change()?;
        let r = if self.o.full { Err(full()) } else { f() };
        if !matches!(&r, Err(e) if e.raw_os_error() == Some(libc::ENOSPC)) || self.db.unlink(RESERVE).is_err() {
            return Ok(r);
        }
        self.o.full = false;
        self.db.sync();
        self.log = self.log.take().or_else(|| self.db.append(LOG).ok());
        self.say("the disk is full, the reserve is used");
        self.change()?;
        Ok(f())
    }

    fn fail(&mut self, what: &str, e: &io::Error) {
        self.failed += 1;
        self.note(&format!("NOT MOVED {what}: {e}"));
    }

    fn all(&mut self) -> R<io::Result<Outcome>> {
        let mut out = match self.claim()? {
            Ok(o) => o,
            Err(e) => {
                self.say(&format!("can't be taken over: {e}"));
                self.refuse()?
            }
        };
        for n in self.db.list().unwrap_or_default() {
            let n = text(&n);
            let Some((id, n)) = n.strip_prefix(JOB).and_then(|n| n.split_once(".try")) else { continue };
            let (n, taken) = n.strip_suffix('s').map_or((n, false), |n| (n, true));
            if let Ok(n) = n.parse() {
                out = self.job(id, n, taken)?;
            }
        }
        self.db.sync();
        Ok(Ok(out))
    }

    /// Takes the request out of macOS's hands: it restarts for ever while that waits. This comes before the staging
    /// folder: if it can't be done (a full disk), nothing has changed, macOS empties the folder, and that ends it too.
    fn claim(&mut self) -> R<io::Result<Outcome>> {
        let Ok(queue) = self.root.walk(QUEUE) else { return Ok(Ok(Outcome::Nothing)) };
        match queue.stat(REQUEST) {
            Ok(None) => {
                for i in 1..=TRIES {
                    let _ = self.db.rmdir(&c(&format!("{SEEN}{i}")));
                }
                return Ok(Ok(Outcome::Nothing));
            }
            Err(e) => return Ok(Err(e)),
            Ok(Some(_)) => {}
        }
        let looked = queue.read_small(REQUEST, 16 << 20, me()).and_then(|b| request::parse(&b).map_err(io::Error::other)).and_then(|r| self.staged(&r).map(|_| r));
        let (req, db) = match looked.and_then(|r| Ok((r, self.db.dir(c".")?))) {
            Ok(r) => r,
            Err(e) => return Ok(Err(e)),
        };
        if let Err(e) = self.mv(&queue, REQUEST, &db, &c(&format!("{JOB}{}.try0", req.id)))? {
            return Ok(Err(e));
        }
        db.sync();
        Ok(Ok(Outcome::Again))
    }

    /// The staging folder where Migration Assistant left it, if it is there and what it should be.
    fn staged(&self, req: &request::Request) -> io::Result<Option<(Dir, Stat)>> {
        let Ok(from) = self.root.walk(request::CLEANUP) else { return Ok(None) };
        let Some(s) = from.stat(&c(&req.leaf))? else { return Ok(None) };
        if !s.is_dir() || s.uid != me() {
            return Err(io::Error::other("the staging folder isn't a folder of root"));
        }
        // a rename never copies, but half of it done and half refused is no good either
        for p in [DB, "Users", "Applications", "Library"] {
            if self.root.walk(p)?.own()?.dev != s.dev {
                return Err(io::Error::other("the staging folder and its target aren't one volume"));
            }
        }
        Ok(Some((from, s)))
    }

    /// Out of the folder that macOS empties in every normal start.
    fn take(&mut self, db: &Dir, req: &request::Request, stage: &CStr) -> R<io::Result<bool>> {
        let (from, s) = match self.staged(req) {
            Ok(Some(f)) => f,
            Ok(None) => return Ok(Ok(false)),
            Err(e) => return Ok(Err(e)),
        };
        let leaf = c(&req.leaf);
        if let Err(e) = self.mv(&from, &leaf, db, stage)? {
            return Ok(Err(e));
        }
        // what was looked at must be what was moved; from here on only root can reach it
        if db.stat(stage).ok().flatten().is_none_or(|t| !t.is(&s)) {
            let _ = self.mv(db, stage, &from, &leaf)?;
            return Ok(Err(io::Error::other("the staging folder changed while it was looked at")));
        }
        db.sync();
        Ok(Ok(true))
    }

    /// Not understood, so not touched: maybe macOS itself still does something with it. But not for ever.
    fn refuse(&mut self) -> R<Outcome> {
        let last = (1..=TRIES).rev().find(|i| matches!(self.db.stat(&c(&format!("{SEEN}{i}"))), Ok(Some(_)))).unwrap_or(0);
        if last + 1 < TRIES {
            let next = c(&format!("{SEEN}{}", last + 1));
            let Ok(db) = self.db.dir(c".") else { return Ok(Outcome::Waiting) };
            let r = match last {
                0 => self.make(&db, &next, 0o700, me(), 0)?.map(drop),
                n => self.mv(&db, &c(&format!("{SEEN}{n}")), &db, &next)?,
            };
            if r.is_ok() {
                return Ok(Outcome::Waiting);
            }
        }
        self.set_aside()?;
        Ok(Outcome::NotDone)
    }

    /// The marks that make macOS wait or restart go away, kept under another name.
    fn set_aside(&mut self) -> R {
        self.tell(Outcome::NotDone, "", false)?;
        let Ok(db) = self.db.dir(c".") else { return Ok(()) };
        let _ = numbered("anathema-migration-resume.old", |n| self.mv(&db, RESUME, &db, n))?;
        if let Ok(q) = self.root.walk(QUEUE) {
            if let Err(e) = numbered("anathema-migration-request.old", |n| self.mv(&q, REQUEST, &db, n))? {
                self.say(&format!("the request could not be set aside: {e}"));
            }
        }
        for i in 1..=TRIES {
            let _ = self.db.rmdir(&c(&format!("{SEEN}{i}")));
        }
        Ok(())
    }

    /// `taken`: the staging folder was already ours at an earlier try, so without one the work is done.
    fn job(&mut self, id: &str, n: u32, mut taken: bool) -> R<Outcome> {
        let Ok(db) = self.db.dir(c".") else { return Ok(Outcome::Again) };
        let name = |n: u32, taken: bool| c(&format!("{JOB}{id}.try{n}{}", if taken { "s" } else { "" }));
        let mut mark = name(n + 1, taken);
        // counted before the work, so a start that dies in it counts too
        if let Err(e) = self.mv(&db, &name(n, taken), &db, &mark)? {
            // then nothing else can be moved either
            self.say(&format!("the try can't be counted: {e}"));
            return Ok(Outcome::Again);
        }
        db.sync();
        let stage = c(&format!("{JOB}{id}.stage"));
        let given_up = n >= TRIES;
        if given_up {
            self.say(&format!("{TRIES} tries didn't come to an end, the rest goes to the leftovers"));
        } else {
            self.say(&format!("try {} of {TRIES}, looking through files ends after {} s", n + 1, self.o.limit.as_secs()));
        }
        // or Setup Assistant waits for ever for a transfer that is over
        let resume = c(&format!("{JOB}{id}.resume"));
        if let Ok(Some(_)) = db.stat(RESUME) {
            let _ = self.mv(&db, RESUME, &db, &resume)?;
        }
        let req = db.read_small(&mark, 16 << 20, me()).ok().and_then(|b| request::parse(&b).ok());
        if !taken {
            let there = match (db.stat(&stage), &req) {
                (Ok(Some(_)), _) => Ok(true),
                (_, Some(r)) => self.take(&db, r, &stage)?,
                _ => Ok(false),
            };
            match there {
                Ok(true) => {
                    if self.mv(&db, &mark, &db, &name(n + 1, true))?.is_ok() {
                        mark = name(n + 1, true);
                    }
                    taken = true;
                }
                Ok(false) => self.say("nothing is left of what was copied"),
                Err(e) => self.say(&format!("what was copied can't be taken over: {e}")),
            }
        }
        if !taken {
            self.tell(Outcome::NotDone, id, false)?;
            self.over(&db, &mark, &resume)?;
            return Ok(Outcome::NotDone);
        }
        if let (false, Some(req), Ok(s)) = (given_up, &req, db.dir(&stage)) {
            let _ = s.mode(0o700);
            self.place_all(&s, req)?;
        }
        if (self.failed > 0 || self.late) && n + 1 < TRIES {
            self.say(&format!("{} not moved, once more at the next start", self.failed));
            return Ok(Outcome::Again);
        }
        let out = if given_up || self.failed > 0 { Outcome::GaveUp } else { Outcome::Done };
        let mut rest = String::new();
        if let Ok(s) = db.dir(&stage) {
            if !given_up {
                let root = self.root.dir(c".").ok();
                self.prune(&s, root.as_ref(), true, 0)?;
            }
            drop(s);
            self.change()?;
            if db.rmdir(&stage).is_err() {
                rest = self.leave(&db, &stage, id)?;
            }
        }
        let some = !rest.is_empty() || self.root.walk("Users/Migration Leftovers").is_ok();
        self.say(&format!("{}: {} put in place, {} left out, {} not moved", if out == Outcome::Done { "done" } else { "ended" }, self.placed, self.left, self.failed));
        // the only list of what went where: with the job over, no later try writes it again
        if let Some(f) = &self.log {
            let _ = f.sync_all();
        }
        db.sync();
        self.tell(out, id, some)?;
        self.over(&db, &mark, &resume)?;
        Ok(out)
    }

    fn over(&mut self, db: &Dir, mark: &CStr, resume: &CStr) -> R {
        for n in [resume, mark] {
            self.change()?;
            let _ = db.unlink(n);
        }
        Ok(())
    }

    fn place_all(&mut self, stage: &Dir, req: &request::Request) -> R {
        for p in NEVER.iter().chain(&jobs::FOLDERS) {
            // asked by its plain name: the disk itself knows which spellings mean the same
            let (mut d, mut path) = (stage.dir(c"."), Vec::new());
            for n in p.split('/') {
                let Ok(at) = &d else { break };
                let Ok(Some(s)) = at.stat(&c(n)) else { break };
                path.push(s.ino);
                d = at.dir(&c(n));
            }
            if path.len() == p.split('/').count() {
                self.never.extend(path.pop());
                self.above.extend(path);
            }
        }
        let Ok(root) = self.root.dir(c".") else { return Ok(()) };
        if let (Ok(s), Ok(l)) = (stage.dir(c"Users"), root.dir(c"Users")) {
            for n in s.list().unwrap_or_default() {
                match s.stat(&n) {
                    Ok(Some(t)) if t.is_dir() && !same_place(&s, &n, c"Shared") && !self.never.contains(&t.ino) => self.home(stage, &s, &l, &n, &t, req)?,
                    _ => self.place(&s, &l, &n, "Users", 0)?,
                }
            }
        }
        for p in ["Applications", "Library", "opt"] {
            self.place(stage, &root, &c(p), "", 0)?;
        }
        if let (Ok(s), Ok(l)) = (stage.dir(c"usr"), root.dir(c"usr")) {
            self.place(&s, &l, c"local", "usr", 0)?;
        }
        let known = jobs::in_use(&self.root);
        for f in jobs::FOLDERS {
            if let (Ok(s), Ok(l)) = (stage.walk(f), root.walk(f)) {
                self.start_jobs(&s, &l, f, &known)?;
            }
        }
        // after the homes are in place, not before: this can take minutes, and nothing else runs yet
        for u in &req.users {
            let Ok(users) = root.dir(c"Users") else { break };
            let ours = self.account(u);
            if let Ok(Some(t)) = users.stat(&c(u)) {
                if t.is_dir() && ours == Some(t.uid) {
                    self.clean(&users, &c(u), &t, 0)?;
                }
            }
        }
        Ok(())
    }

    /// The user ID of an account here.
    fn account(&self, name: &str) -> Option<u32> {
        let b = self.root.walk("private/var/db/dslocal/nodes/Default/users").ok()?.read_small(&c(&format!("{name}.plist")), 16 << 20, me()).ok()?;
        jobs::read(&b)?.get("uid")?.as_array()?.first()?.as_string()?.parse().ok()
    }

    fn home(&mut self, stage: &Dir, from: &Dir, users: &Dir, n: &CStr, seen: &Stat, req: &request::Request) -> R {
        let name = text(n);
        // to nobody's account, or to somebody else's: for administrators only
        if self.account(&name) != Some(seen.uid) {
            self.left += 1;
            self.note(&format!("LEFT OUT Users/{name}: no account here with that name and the id {}", seen.uid));
            return Ok(());
        }
        // which app may use the camera and so on is asked anew here
        let mut d = from.dir_is(n, seen);
        for p in [c"Library", c"Application Support", c"com.apple.TCC"] {
            let Ok(at) = &d else { break };
            match at.stat(p) {
                Ok(Some(s)) if s.is_link() || p == c"com.apple.TCC" => {
                    if let Err(e) = numbered(&format!("Privacy settings of {name}"), |t| self.mv(at, p, stage, t))? {
                        self.fail(&format!("privacy settings of {name}"), &e);
                        return Ok(());
                    }
                    break;
                }
                Ok(Some(_)) => d = at.dir(p),
                _ => break,
            }
        }
        if let Ok(Some(_)) = users.stat(n) {
            self.change()?;
            if users.rmdir(n).is_err() {
                if !req.replace.contains(&name) {
                    self.left += 1;
                    self.note(&format!("LEFT OUT Users/{name}: there is one"));
                    let put = match self.leftovers(users)? {
                        Ok(l) => match numbered(&name, |t| self.make(&l, t, 0o700, seen.uid, seen.gid))? {
                            Ok(own) => numbered("Home folder", |t| self.mv(from, n, &own, t))?,
                            Err(e) => Err(e),
                        },
                        Err(e) => Err(e),
                    };
                    if let Err(e) = put {
                        self.fail(&format!("Users/{name}"), &e);
                    }
                    return Ok(());
                }
                if let Err(e) = numbered(&format!("{name} (replaced)"), |t| self.mv(users, n, users, t))? {
                    self.fail(&format!("the old Users/{name}"), &e);
                    return Ok(());
                }
                self.replaced.push(name.clone());
            }
        }
        match self.mv(from, n, users, n)? {
            Ok(()) => {
                self.placed += 1;
                self.note(&format!("Users/{name}"));
            }
            Err(e) => self.fail(&format!("Users/{name}"), &e),
        }
        Ok(())
    }

    fn leftovers(&mut self, users: &Dir) -> R<io::Result<Dir>> {
        numbered("Migration Leftovers", |n| self.make(users, n, 0o755, me(), 0))
    }

    /// The staging folder itself becomes the leftovers: what is still in it was not put in place.
    fn leave(&mut self, db: &Dir, stage: &CStr, id: &str) -> R<String> {
        if let Ok(users) = self.root.dir(c"Users") {
            if let Ok(l) = self.leftovers(&users)? {
                if numbered("System files", |n| self.mv(db, stage, &l, n))?.is_ok() {
                    // root and administrators; was root's alone until here
                    for n in l.list().unwrap_or_default() {
                        if let Ok(d) = l.dir(&n).and_then(|d| Ok((d.own()?, d))).and_then(|(s, d)| if s.mode & 0o7777 == 0o700 && text(&n).starts_with("System files") { Ok(d) } else { Err(full()) }) {
                            let _ = d.admins();
                        }
                    }
                    return Ok("/Users/Migration Leftovers".into());
                }
            }
        }
        let _ = self.mv(db, stage, db, &c(&format!("{JOB}{id}.kept")))?;
        Ok(format!("/{DB}/{JOB}{id}.kept"))
    }

    fn place(&mut self, from: &Dir, to: &Dir, n: &CStr, at: &str, depth: usize) -> R {
        let path = format!("{at}/{}", text(n));
        let (s, l) = match (from.stat(n), to.stat(n)) {
            // a link in the place of a home folder would lead whoever makes that account later somewhere else
            (Ok(Some(s)), _) if s.is_link() && at == "Users" => {
                self.left += 1;
                return Ok(self.note(&format!("LEFT OUT {path}: a link")));
            }
            (Ok(Some(s)), Ok(l)) => (s, l),
            (Ok(None), _) => return Ok(()),
            (Err(e), _) | (_, Err(e)) => return Ok(self.fail(&path, &e)),
        };
        if self.never.contains(&s.ino) {
            return Ok(());
        }
        let Some(l) = l else {
            if self.above.contains(&s.ino) || !(s.is_dir() || s.is_file() || s.is_link()) {
                self.left += 1;
                self.note(&format!("LEFT OUT {path}"));
                return Ok(());
            }
            let before = self.failed;
            self.clean(from, n, &s, 0)?;
            if self.failed > before || self.late {
                return Ok(());
            }
            match self.mv(from, n, to, n)? {
                Ok(()) => {
                    self.placed += 1;
                    self.note(&path);
                }
                Err(e) => self.fail(&path, &e),
            }
            return Ok(());
        };
        let unit = Path::new(&path).extension().is_some_and(|x| UNITS.iter().any(|u| x.eq_ignore_ascii_case(u)));
        if s.is_dir() && l.is_dir() && s.uid == l.uid && !unit && depth < DEEPEST {
            let (a, b) = match (from.dir_is(n, &s), to.dir_is(n, &l)) {
                (Ok(a), Ok(b)) => (a, b),
                (Err(e), _) | (_, Err(e)) => return Ok(self.fail(&path, &e)),
            };
            for n in a.list().unwrap_or_default() {
                self.place(&a, &b, &n, &path, depth + 1)?;
            }
            self.change()?;
            let _ = from.rmdir(n);
            return Ok(());
        }
        if same(from, to, n).unwrap_or(false) {
            self.change()?;
            let _ = from.unlink(n);
            return Ok(());
        }
        self.left += 1;
        self.note(&format!("LEFT OUT {path}: there is one"));
        Ok(())
    }

    fn start_jobs(&mut self, from: &Dir, to: &Dir, at: &str, known: &[String]) -> R {
        for n in from.list().unwrap_or_default() {
            let path = format!("{at}/{}", text(&n));
            // launchd itself refuses files others can write
            let open = from.stat(&n).ok().flatten().is_none_or(|s| s.mode & 0o022 != 0);
            let why = match from.read_small(&n, 1 << 20, me()).ok().filter(|_| !open).and_then(|b| jobs::read(&b)) {
                None => Some("not a start job of root".to_string()),
                Some(d) => jobs::refused(&d, &self.o.root, known),
            };
            match why {
                None => self.place(from, to, &n, at, 0)?,
                Some(why) => {
                    self.left += 1;
                    self.note(&format!("LEFT OUT {path}: {why}"));
                }
            }
        }
        Ok(())
    }

    /// No program from a backup runs with root's rights because of a bit on its file, and no device file comes along.
    fn clean(&mut self, at: &Dir, n: &CStr, s: &Stat, depth: usize) -> R {
        self.looked += 1;
        if self.said.elapsed() > Duration::from_secs(10) {
            self.say(&format!("looking through files: {} so far", self.looked));
        }
        if self.start.elapsed() > self.o.limit {
            if !self.late {
                self.late = true;
                self.say(&format!("the time for looking through files is up after {}", self.looked));
            }
            return Ok(());
        }
        if s.is_file() && s.mode & 0o6000 != 0 {
            self.change()?;
            match at.no_setid(n, s) {
                Ok(()) => self.note(&format!("SETUID TAKEN AWAY {}", text(n))),
                Err(e) => self.fail(&text(n), &e),
            }
        } else if s.is_device() {
            self.change()?;
            match at.unlink(n) {
                Ok(()) => self.note(&format!("DEVICE FILE REMOVED {}", text(n))),
                Err(e) => self.fail(&text(n), &e),
            }
        } else if s.is_dir() {
            if depth >= DEEPEST {
                self.note(&format!("NOT LOOKED INTO, too deep: {}", text(n)));
                return Ok(());
            }
            let Ok(d) = at.dir_is(n, s) else { return Ok(()) };
            for n in d.list().unwrap_or_default() {
                if let Ok(Some(t)) = d.stat(&n) {
                    if t.dev == s.dev {
                        self.clean(&d, &n, &t, depth + 1)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Takes away what is no loss: empty folders, files that are here byte for byte, links whose place is taken.
    fn prune(&mut self, d: &Dir, live: Option<&Dir>, top: bool, depth: usize) -> R {
        for n in d.list().unwrap_or_default() {
            let Ok(Some(s)) = d.stat(&n) else { continue };
            let here = live.and_then(|l| l.stat(&n).ok().flatten());
            if s.is_dir() && depth < DEEPEST {
                if let Ok(sub) = d.dir_is(&n, &s) {
                    if !(top && same_place(d, &n, c"Users")) {
                        self.prune(&sub, live.and_then(|l| l.dir(&n).ok()).as_ref(), false, depth + 1)?;
                    }
                }
                self.change()?;
                let _ = d.rmdir(&n);
            } else if (s.is_link() && here.is_some()) || (top && s.is_file() && s.size == 0) || live.is_some_and(|l| same(d, l, &n).unwrap_or(false)) {
                self.change()?;
                let _ = d.unlink(&n);
            }
        }
        Ok(())
    }

    /// For the window after the next login (`words`).
    fn tell(&mut self, out: Outcome, id: &str, leftovers: bool) -> R {
        let kept = self.db.stat(&c(&format!("{JOB}{id}.kept"))).ok().flatten().is_some();
        let v = serde_json::json!({
            "id": if id.is_empty() { format!("{:x}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())) } else { id.to_string() },
            "result": match out { Outcome::Done => "done", Outcome::GaveUp => "partly", _ => "not" },
            "leftovers": leftovers && !kept,
            "kept": kept.then(|| format!("/{DB}/{JOB}{id}.kept")),
            "replaced": self.replaced,
        });
        let r = match self.root.walk("Library/Anathema") {
            Ok(d) => self.write(&d, c"migration.json", v.to_string().as_bytes(), 0o644)?,
            Err(e) => Err(e),
        };
        if let Err(e) = r {
            self.say(&format!("the message can't be written: {e}"));
        } else if crate::words::window(&v).is_some() {
            if let Ok(d) = self.root.walk("Library/LaunchAgents") {
                let _ = self.write(&d, c"net.summyt.anathema.migration.plist", crate::words::AGENT.as_bytes(), 0o644)?;
            }
        }
        Ok(())
    }
}

/// Whether two names in a folder are one to the disk (large and small letters, composed and decomposed).
fn same_place(d: &Dir, a: &CStr, b: &CStr) -> bool {
    matches!((d.stat(a), d.stat(b)), (Ok(Some(x)), Ok(Some(y))) if x.is(&y))
}

