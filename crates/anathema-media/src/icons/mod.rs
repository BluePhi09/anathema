//! Finished icon pictures in a new macOS volume.
//!
//! macOS draws every icon once and keeps the pictures in a store shared by all accounts, with an index for each account.
//! After an installation both are empty, and without a graphics card a drawing takes seconds of processor time. The first
//! login asks for some 800 at once: 700 of them are for `secinitd`, which makes the data folders of 25 programs and gives
//! each its icon in 28 sizes and looks, and the Dock waits in the same queue. So the volume gets a store and an index with
//! the answers, made on this PC from this PC's own copy of macOS, and with those for the apps a first login shows.
//!
//! Whatever else a program asks for, macOS draws as before. A program that changes later has another date, so its old
//! picture is never found again. Nothing here may stop an installation: an icon that can't be made is left to macOS.

mod catalog;
pub mod half;
mod icns;
mod index;
#[cfg(feature = "packed")]
pub mod packed;
mod svg;

use crate::apfs_tree_write::{Data, Ent, Ino, Kind, Tree};
use crate::plist::Value;
use anathema_icondraw::Size;
use anyhow::{ensure, Context, Result};
use catalog::Picture;
use index::{Entry, Id, Question};
use std::collections::HashMap;

/// The number macOS gives the volume it runs from in `file:///.file/id=` addresses, by which Finder names apps.
const VOLUME: u64 = 6_571_367;
/// Where apps lie that a first login shows.
const FOLDERS: [&str; 4] = ["/System/Applications", "/System/Applications/Utilities", "/System/Cryptexes/App/System/Applications", "/Applications"];
const SINGLE: [&str; 1] = ["/System/Library/CoreServices/Finder.app"];
const STORE: &str = "/Library/Caches/com.apple.iconservices.store";
const SF_NOUNLINK: u32 = 0x10_0000;
/// The icon service's own account and the group admin.
const SERVICE: (u32, u32) = (240, 80);

/// The programs `secinitd` makes data folders for at every first login, by the icon they have.
const CONTAINERS: [(Source<'static>, &[&str]); 15] = [
    (
        // these have no icon of their own, and macOS shows its general one for extensions
        Source::File("/System/Library/CoreServices/CoreTypes.bundle/Contents/Resources/KEXT.icns"),
        &[
            "/System/Library/ExtensionKit/Extensions/AccessibilitySettingsSearchExtension.appex",
            "/System/Library/ExtensionKit/Extensions/PlatformSSOToken.appex",
            "/System/Library/ExtensionKit/Extensions/com.apple.fskit.msdos.appex",
            "/System/Library/Frameworks/CryptoTokenKit.framework/PlugIns/pivtoken.appex",
            "/System/Library/PrivateFrameworks/ScreenTimeSettingsFoundation.framework/Versions/A/PlugIns/ScreenTimeSettingsDeviceActivityMonitorExtension.appex",
            "/System/iOSSupport/System/Library/ExtensionKit/Extensions/SiriAUSP.appex",
        ],
    ),
    // an extension has the icon of the app it lies in
    (Source::App("/System/Applications/Weather.app"), &["/System/Applications/Weather.app"]),
    (Source::App("/System/Applications/Calendar.app"), &["/System/Applications/Calendar.app/Contents/Extensions/CalendarIntentsExtension.appex"]),
    (Source::App("/System/Applications/FindMy.app"), &["/System/Applications/FindMy.app/Contents/PlugIns/FindMyWidgetItems.appex"]),
    (Source::App("/System/Applications/Home.app"), &["/System/Applications/Home.app/Contents/PlugIns/HomeEnergyWidgetsExtension.appex"]),
    (
        Source::App("/System/Applications/Journal.app"),
        &[
            "/System/Applications/Journal.app/Contents/PlugIns/JournalWidgets.appex",
            "/System/Applications/Journal.app/Contents/PlugIns/JournalWidgetsSecure.appex",
        ],
    ),
    (Source::App("/System/Applications/Mail.app"), &["/System/Applications/Mail.app/Contents/PlugIns/MailCacheDelete.appex"]),
    (
        Source::App("/System/Applications/News.app"),
        &[
            "/System/Applications/News.app/Contents/PlugIns/NewsTag.appex",
            "/System/Applications/News.app/Contents/PlugIns/NewsToday2.appex",
            "/System/Applications/News.app/Contents/PlugIns/NewsTodayIntents.appex",
        ],
    ),
    (Source::App("/System/Applications/Notes.app"), &["/System/Applications/Notes.app/Contents/PlugIns/com.apple.Notes.IntentsExtension.appex"]),
    (Source::App("/System/Applications/Podcasts.app"), &["/System/Applications/Podcasts.app/Contents/PlugIns/PodcastsWidget.appex"]),
    (
        Source::App("/System/Applications/Reminders.app"),
        &[
            "/System/Applications/Reminders.app/Contents/PlugIns/RemindersIntentsExtension.appex",
            "/System/Applications/Reminders.app/Contents/PlugIns/RemindersWidgetExtension.appex",
        ],
    ),
    (Source::App("/System/Applications/Stocks.app"), &["/System/Applications/Stocks.app/Contents/PlugIns/StocksWidget.appex"]),
    (Source::App("/System/Applications/VoiceMemos.app"), &["/System/Applications/VoiceMemos.app/Contents/PlugIns/RecordWidgetExtension.appex"]),
    (Source::App("/System/Applications/Shortcuts.app"), &["/System/Applications/Shortcuts.app/Contents/PlugIns/ShortcutsWidgetExtension.appex"]),
    (
        Source::App("/System/Library/CoreServices/Screen Time.app"),
        &[
            "/System/Library/CoreServices/Screen Time.app/Contents/PlugIns/ScreenTimeWidgetExtension.appex",
            "/System/Library/CoreServices/Screen Time.app/Contents/PlugIns/ScreenTimeWidgetIntentsExtension.appex",
        ],
    ),
];

/// Where an icon comes from.
#[derive(Clone, Copy, PartialEq)]
enum Source<'a> {
    /// a finished icon file
    File(&'a str),
    /// the layers in an app's own catalogue, which are drawn here; Screen Time has only finished pictures there
    App(&'a str),
}

pub struct Account<'a> {
    pub uuid: &'a str,
    pub uid: u32,
    pub gid: u32,
}

/// The names in a folder of the tree.
type Children = HashMap<usize, HashMap<String, usize>>;

fn children(t: &Tree) -> Children {
    let mut c = Children::new();
    for e in &t.ents {
        c.entry(e.parent).or_default().insert(e.name.clone(), e.ino);
    }
    c
}

fn find(c: &Children, path: &str) -> Option<usize> {
    path.split('/').filter(|p| !p.is_empty()).try_fold(0, |at, name| c.get(&at)?.get(name).copied())
}

fn read(ino: &Ino) -> Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    ensure!(ino.compressed.is_none() && ino.size < 1 << 30, "not a file to be read here");
    Ok(match &ino.data {
        Data::None => vec![],
        Data::Bytes(b) => b.clone(),
        Data::Path(p) => std::fs::read(p).with_context(|| p.display().to_string())?,
        Data::Slice(p, off) => {
            let mut f = std::fs::File::open(p).with_context(|| p.display().to_string())?;
            f.seek(SeekFrom::Start(*off))?;
            let mut b = vec![];
            f.take(ino.size).read_to_end(&mut b)?;
            b
        }
        Data::Patched(p) => {
            let mut b = vec![];
            p.reader()?.read_to_end(&mut b)?;
            b
        }
    })
}

/// The folder below /private/var/folders macOS gives an account: its UUID and number in base 32, as Apple's published
/// `dirhelper` writes them.
pub fn user_folder(uuid: &str, uid: u32) -> Result<String> {
    let hex: String = uuid.chars().filter(|c| *c != '-').collect();
    ensure!(hex.len() == 32, "{uuid} is not a UUID");
    let id = u128::from_str_radix(&hex, 16).with_context(|| uuid.to_string())?;
    let bits = |i: u32| -> u8 {
        // 160 bits, five at a time from the top; the lowest 32 are the account's number
        let shift = 155 - 5 * i;
        let v = match shift {
            32.. => id >> (shift - 32),
            _ => (id << (32 - shift)) | (uid as u128 >> shift),
        };
        (v & 31) as u8
    };
    let s: String = (0..32).map(|i| b"0123456789_bcdfghjklmnpqrstvwxyz"[bits(i) as usize] as char).collect();
    Ok(format!("/private/var/folders/{}/{}", &s[..2], &s[2..]))
}

/// A smaller picture (Lanczos, three lobes), one direction after the other.
fn scaled(p: &Picture, side: usize) -> Vec<[f32; 4]> {
    let ratio = p.side as f64 / side as f64;
    let sinc = |x: f64| if x == 0.0 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
    let weights: Vec<(usize, Vec<f32>)> = (0..side)
        .map(|i| {
            let centre = (i as f64 + 0.5) * ratio;
            let from = (centre - 3.0 * ratio).round().max(0.0) as usize;
            let to = ((centre + 3.0 * ratio).round() as usize).min(p.side);
            let w: Vec<f64> =
                (from..to).map(|j| (j as f64 + 0.5 - centre) / ratio).map(|x| if x.abs() < 3.0 { sinc(x) * sinc(x / 3.0) } else { 0.0 }).collect();
            let sum: f64 = w.iter().sum();
            (from, w.iter().map(|v| (v / sum) as f32).collect())
        })
        .collect();
    let line = |get: &dyn Fn(usize) -> [f32; 4], (from, w): &(usize, Vec<f32>)| {
        let mut s = [0f32; 4];
        for (j, w) in w.iter().enumerate() {
            let v = get(from + j);
            (0..4).for_each(|c| s[c] += v[c] * w);
        }
        s
    };
    let across: Vec<[f32; 4]> = (0..p.side).flat_map(|y| weights.iter().map(move |w| (y, w))).map(|(y, w)| line(&|x| p.px[y * p.side + x], w)).collect();
    let mut out = Vec::with_capacity(side * side);
    for w in &weights {
        for x in 0..side {
            // the filter swings over at hard edges: no pixel may be brighter than its own opacity allows
            let [r, g, b, a] = line(&|y| across[y * side + x], w);
            let a = a.clamp(0.0, 1.0);
            out.push([r.clamp(0.0, a), g.clamp(0.0, a), b.clamp(0.0, a), a]);
        }
    }
    out
}

/// A picture file as the icon service writes one with 8 bits a colour: 48 bytes of what it is, then the pixels.
fn picture_file(q: &Question, px: &[u8]) -> Vec<u8> {
    let whole = [9, px.len() as u32, 0, q.scale.into()].map(u32::to_le_bytes);
    // size, the smallest size it serves, size again
    let sizes = [q.size, q.size, q.from, q.from, q.size, q.size].map(|v| f32::from(v).to_le_bytes());
    // the kind of pixels, and the brightest value there may be
    [whole.as_flattened(), sizes.as_flattened(), &0x0020_0000u32.to_le_bytes(), &1f32.to_le_bytes(), px].concat()
}

/// What an app's own files say about its icon: its name and the catalogue it is in.
fn own_icon(t: &Tree, c: &Children, app: usize) -> Result<Option<(String, Vec<u8>)>> {
    let inside = c.get(&app).and_then(|x| c.get(x.get("Contents")?));
    let Some(info) = inside.and_then(|x| x.get("Info.plist")) else { return Ok(None) };
    let info = crate::plist_io::parse_any(&read(&t.inodes[*info])?)?.0;
    let Some(name) = info.get("CFBundleIconName").and_then(Value::as_str) else { return Ok(None) };
    let Some(car) = inside.and_then(|x| c.get(x.get("Resources")?)).and_then(|r| r.get("Assets.car")) else { return Ok(None) };
    Ok(Some((name.to_string(), read(&t.inodes[*car])?)))
}

/// An icon to be made, and for whom.
struct Job<'a> {
    source: Source<'a>,
    /// the programs whose data folder gets it
    programs: &'a [&'a str],
    /// the app that shows it, if a first login does
    app: Option<(&'a str, usize)>,
}

type Files = Vec<(Question, Vec<u8>)>;

/// The picture file for each question about an icon. Light and dark are the same picture in the usual style.
fn answers(t: &Tree, c: &Children, job: &Job, language: &str) -> Result<Files> {
    let missing = |path: &str| format!("{path} is missing");
    let mut asked = if job.programs.is_empty() { vec![] } else { Question::all() };
    if job.app.is_some() {
        asked.extend(Question::shown().into_iter().filter(|q| !asked.contains(q)).collect::<Vec<_>>());
    }
    match job.source {
        Source::File(path) => {
            let file = read(&t.inodes[find(c, path).with_context(|| missing(path))?])?;
            let one = |q: Question| {
                let p = icns::picture(&file, q.pixels(), q.scale)?;
                let px = if p.side == q.pixels() { p.px } else { scaled(&p, q.pixels()) };
                Ok((q, picture_file(&q, &px.iter().flatten().map(|v| (v * 255.0).round() as u8).collect::<Vec<_>>())))
            };
            asked.into_iter().map(one).collect()
        }
        Source::App(path) => {
            let (name, car) = own_icon(t, c, find(c, path).with_context(|| missing(path))?)?.context("the app names no icon")?;
            // all sizes in one call where they come from one drawing
            let size = |q: &Question| Size { points: q.size.into(), scale: q.scale.into(), margin: q.margin };
            let mut wanted: Vec<Size> = vec![];
            for q in &asked {
                if !wanted.contains(&size(q)) {
                    wanted.push(size(q));
                }
            }
            let drawn = if let Some(icon) = catalog::layered(&car, &name, language)? {
                anathema_icondraw::draw(&icon, &wanted)?
            } else if let Some(sized) = catalog::sized(&car, &name)? {
                wanted.iter().map(|w| Ok(anathema_icondraw::draw(&sized.icon(*w)?, &[*w])?.remove(0))).collect::<Result<_>>()?
            } else {
                let p = catalog::icon(&car, &name)?.context("the catalogue has neither layers nor a finished picture")?;
                ensure!(p.px.iter().all(|v| v[3] > 0.99), "its finished picture has a shape of its own");
                anathema_icondraw::draw(&anathema_icondraw::Icon::finished(anathema_icondraw::Picture { width: p.side, px: p.px }), &wanted)?
            };
            let one = |q: Question| {
                let px = wanted.iter().position(|x| *x == size(&q)).and_then(|i| drawn.get(i)).context("a size wasn't drawn")?;
                ensure!(px.len() == q.pixels() * q.pixels() * 4, "a picture of another size");
                Ok((q, picture_file(&q, px)))
            };
            asked.into_iter().map(one).collect()
        }
    }
}

/// How many icons are drawn at once with this much memory free (None: not known), 0 for none at all. Reading and drawing
/// one may take up to about 750 MB before a limit stops it, and the finished pictures 200 MB more. Four at once would
/// save 0.4 s.
pub fn at_once(free: Option<u64>) -> usize {
    match free.map(|b| b >> 20) {
        Some(..1536) => 0,
        Some(..4096) => 1,
        _ => 2,
    }
}

/// `answers` for every job, several at once.
fn all_answers(t: &Tree, c: &Children, jobs: &[Job], language: &str, at_once: usize) -> Vec<Result<Files>> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let made = std::sync::Mutex::new(jobs.iter().map(|_| Err(anyhow::anyhow!("not made"))).collect::<Vec<_>>());
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(at_once);
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let n = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(job) = jobs.get(n) else { break };
                // a slip in reading or drawing one icon must not take the installation with it
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| answers(t, c, job, language)));
                let r = r.unwrap_or_else(|_| Err(anyhow::anyhow!("making the pictures broke off")));
                if let Ok(mut m) = made.lock() {
                    m[n] = r;
                }
            });
        }
    });
    made.into_inner().unwrap_or_else(|e| e.into_inner())
}

struct Adder<'a> {
    t: &'a mut Tree,
    c: Children,
    time: u64,
}

impl Adder<'_> {
    /// A new inode at the end, so that every other keeps its number.
    fn add(&mut self, parent: usize, name: &str, kind: Kind, (uid, gid): (u32, u32), perm: u16) -> usize {
        let mut ino = Ino::new(kind);
        (ino.uid, ino.gid, ino.perm) = (uid, gid, perm);
        (ino.mtime, ino.ctime, ino.btime, ino.atime) = (self.time, self.time, self.time, self.time);
        let n = self.t.inodes.len();
        self.t.inodes.push(ino);
        self.t.ents.push(Ent { parent, name: name.into(), ino: n });
        self.c.entry(parent).or_default().insert(name.into(), n);
        n
    }
    /// The folder; one that is there stays as it is.
    fn folder(&mut self, path: &str, owner: (u32, u32), perm: u16) -> Result<usize> {
        let (up, name) = path.rsplit_once('/').context("no path")?;
        let parent = find(&self.c, up).with_context(|| format!("{up} is missing"))?;
        Ok(match self.c.get(&parent).and_then(|x| x.get(name)) {
            Some(&n) => n,
            None => self.add(parent, name, Kind::Dir, owner, perm),
        })
    }
    fn file(&mut self, parent: usize, name: &str, content: Vec<u8>, owner: (u32, u32), perm: u16) {
        let n = self.add(parent, name, Kind::File, owner, perm);
        self.t.inodes[n].size = content.len() as u64;
        self.t.inodes[n].data = Data::Bytes(content);
    }
}

/// Said in the installation's log; without it such icons are left to macOS.
pub const PACKED: &str = if cfg!(feature = "packed") { "with the reader for packed pictures" } else { "for the drawings and plain pictures only" };

/// What was made for a kind of asker.
#[derive(Debug, Default, PartialEq)]
pub struct Made {
    /// programs or apps that have their icon from here
    pub icons: usize,
    /// answers in the index
    pub entries: usize,
    pub pictures: usize,
    pub bytes: usize,
    /// icons macOS has to draw, each with the reason
    pub left: Vec<String>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    /// the programs that get a data folder
    pub containers: Made,
    /// The apps in the Dock, the Apps window and the Applications folder. A picture the programs have too counts there.
    pub apps: Made,
}

/// Puts the store and the account's index into a tree that is complete otherwise. `build` and `language` ("en") must be
/// the system's own: the icon service empties an index made for others.
///
/// All of it or nothing. An account's folder with a part missing is worse than none (macOS takes it for complete, and
/// the login gets no Dock), and programs crash on an index that says it is larger than its file. So what was made is
/// read back at the end, and anything unexpected takes all of it out again. `free` is the memory there is, if known.
pub fn add(t: &mut Tree, account: &Account, build: &str, language: &str, time: u64, free: Option<u64>) -> Result<Report> {
    let at_once = at_once(free);
    ensure!(at_once > 0, "only {} MB of memory are free", free.unwrap_or(0) >> 20);
    all_or_none(t, |t| {
        let first = t.inodes.len();
        let r = make(t, account, build, language, time, at_once)?;
        let left = || r.containers.left.iter().chain(&r.apps.left).map(String::as_str).collect::<Vec<_>>().join("; ");
        ensure!(r.containers.pictures + r.apps.pictures > 0, "not one icon could be made: {}", left());
        complete(t, first, account)?;
        Ok(r)
    })
}

/// Runs `work`, which only adds to the tree. An error or a panic in it takes out what it added: a system without these
/// pictures works, so they must never end an installation.
fn all_or_none<R>(t: &mut Tree, work: impl FnOnce(&mut Tree) -> Result<R>) -> Result<R> {
    let before = (t.inodes.len(), t.ents.len());
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(t)));
    let r = r.unwrap_or_else(|_| Err(anyhow::anyhow!("preparing the icons broke off")));
    if r.is_err() {
        // everything new is at the end, and nothing that was there has been changed
        t.inodes.truncate(before.0);
        t.ents.truncate(before.1);
    }
    r
}

/// The four folders macOS makes in an account's own, always together.
const PARTS: [(&str, u16); 4] = [("0", 0o755), ("C", 0o700), ("T", 0o700), ("X", 0o755)];

/// What `make` put into the tree from inode `first` on is all there and fits together.
fn complete(t: &Tree, first: usize, account: &Account) -> Result<()> {
    let mut c = Children::new();
    for e in &t.ents {
        let twice = c.entry(e.parent).or_default().insert(e.name.clone(), e.ino);
        ensure!(e.ino < first || twice.is_none(), "{} is there twice", e.name);
    }
    let mine = (account.uid, account.gid);
    let get = |path: &str, owner: (u32, u32), perm: u16, dir: bool| -> Result<&Ino> {
        let i = find(&c, path).and_then(|n| t.inodes.get(n)).with_context(|| format!("{path} is missing"))?;
        ensure!((i.uid, i.gid) == owner && i.perm == perm && matches!(i.kind, Kind::Dir) == dir, "{path} has another owner, mode or kind");
        Ok(i)
    };
    let private = user_folder(account.uuid, account.uid)?;
    let parts = PARTS.map(|(n, perm)| (format!("{private}/{n}"), perm));
    for (path, perm) in [(private.clone(), 0o755)].into_iter().chain(parts) {
        ensure!(get(&path, mine, perm, true)?.flags == SF_NOUNLINK, "{path} isn't protected");
    }
    let own = format!("{private}/C/com.apple.iconservices");
    get(&own, mine, 0o711, true)?;
    get(STORE, SERVICE, 0o711, true)?;
    for (path, owner) in [(format!("{own}/__cache_info__"), mine), (format!("{STORE}/store-info.plist"), SERVICE)] {
        crate::plist_io::parse_any(&read(get(&path, owner, 0o644, false)?)?).with_context(|| path)?;
    }
    for picture in index::pictures(&read(get(&format!("{own}/store.index"), mine, 0o600, false)?)?)? {
        let path = format!("{STORE}/{}.isdata", index::text(&picture));
        let file = read(get(&path, SERVICE, 0o644, false)?)?;
        let pixels = file.get(4..8).map_or(0, |v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize);
        ensure!(pixels > 0 && file.len() == 48 + pixels && index::uuid(&file) == picture, "{path} isn't the picture it is called");
    }
    Ok(())
}

fn make(t: &mut Tree, account: &Account, build: &str, language: &str, time: u64, at_once: usize) -> Result<Report> {
    let c = children(t);
    let private = user_folder(account.uuid, account.uid)?;
    ensure!(find(&c, STORE).is_none() && find(&c, &private).is_none(), "the volume has icon pictures already");
    let mut apps: Vec<(String, usize)> = SINGLE.iter().filter_map(|p| Some((p.to_string(), find(&c, p)?))).collect();
    for f in FOLDERS {
        let Some(inside) = find(&c, f).and_then(|n| c.get(&n)) else { continue };
        apps.extend(inside.iter().filter(|(n, i)| n.ends_with(".app") && matches!(t.inodes[**i].kind, Kind::Dir)).map(|(n, i)| (format!("{f}/{n}"), *i)));
    }
    apps.sort();

    let programs = |app: &str| CONTAINERS.iter().any(|(s, _)| *s == Source::App(app));
    let mut jobs: Vec<Job> = CONTAINERS.iter().map(|(source, programs)| Job { source: *source, programs, app: None }).collect();
    for job in &mut jobs {
        job.app = apps.iter().find(|(p, _)| job.source == Source::App(p)).map(|(p, n)| (p.as_str(), *n));
    }
    jobs.extend(apps.iter().filter(|(p, _)| !programs(p)).map(|(p, n)| Job { source: Source::App(p), programs: &[], app: Some((p, *n)) }));

    let mut report = Report::default();
    let (mut pictures, mut entries, mut asked) = (std::collections::BTreeMap::new(), vec![], std::collections::HashSet::new());
    for (job, made) in jobs.iter().zip(all_answers(t, &c, &jobs, language, at_once)) {
        let mut put = |to: &mut Made, names: &[Id], question: &Question, file: &[u8]| {
            let picture = index::uuid(file);
            for name in names {
                // Weather is asked for as an app and for its data folder
                if asked.insert((*name, question.bytes())) {
                    entries.push(Entry { name: *name, question: *question, picture });
                    to.entries += 1;
                }
            }
            if pictures.insert(picture, file.to_vec()).is_none() {
                to.pictures += 1;
                to.bytes += file.len();
            }
        };
        let r = &mut report.containers;
        let there: Vec<(Id, &str)> =
            job.programs.iter().filter_map(|p| Some((index::by_url(&format!("{}/", index::file_url(p)?), t.inodes[find(&c, p)?].mtime), *p))).collect();
        r.left.extend(job.programs.iter().filter(|p| there.iter().all(|(_, x)| x != *p)).map(|p| format!("{p}: missing")));
        // the Dock asks with a slash at the end, the Apps window without, Finder by the folder's number
        let shown = job.app.and_then(|(path, n)| {
            let (url, number, date) = (index::file_url(path)?, crate::apfs_tree_write::inode_number(n), t.inodes[n].mtime);
            Some([format!("{url}/"), url, format!("file:///.file/id={VOLUME}.{number}/")].map(|u| index::by_url(&u, date)))
        });
        match &made {
            Ok(files) => {
                let names: Vec<Id> = there.iter().map(|(name, _)| *name).collect();
                r.icons += there.len();
                if !there.is_empty() {
                    files.iter().filter(|(q, _)| q.margin).for_each(|(q, file)| put(r, &names, q, file));
                }
            }
            Err(e) => r.left.extend(there.iter().map(|(_, p)| format!("{p}: {e:#}"))),
        }
        let r = &mut report.apps;
        match (&made, job.app, shown) {
            (_, None, _) => {}
            (Ok(files), Some(_), Some(names)) => {
                r.icons += 1;
                for q in Question::shown() {
                    let Some((_, file)) = files.iter().find(|(x, _)| *x == q) else { continue };
                    // only Screen Time's agent wants the one without a margin, and it asks like the Dock
                    put(r, if q.margin { &names } else { &names[..1] }, &q, file);
                }
            }
            (Ok(_), Some((path, _)), None) => r.left.push(format!("{path}: a character in its name")),
            (Err(e), Some((path, _)), _) => r.left.push(format!("{path}: {e:#}")),
        }
    }
    if pictures.is_empty() {
        return Ok(report);
    }
    // the jobs name apps by the tree's folders, which change now
    drop(jobs);

    let mut a = Adder { t, c, time };
    let mine = (account.uid, account.gid);
    let store = a.folder(STORE, SERVICE, 0o711)?;
    let of = |v: &[(&str, Value)]| Value::Dict(v.iter().map(|(k, v)| (k.to_string(), v.clone())).collect());
    let info = of(&[("language", Value::Str(language.into())), ("version", Value::Int(4))]);
    a.file(store, "store-info.plist", crate::plist_io::to_xml(&info).into_bytes(), SERVICE, 0o644);
    for (id, file) in pictures {
        a.file(store, &format!("{}.isdata", index::text(&id)), file, SERVICE, 0o644);
    }
    // a login without T doesn't get as far as the menu bar
    let shared = private.rsplit_once('/').context("no folder")?.0.to_string();
    let parts = PARTS.map(|(n, perm)| (format!("{private}/{n}"), mine, perm));
    for (path, owner, perm) in [(shared, (0, 0), 0o755), (private.clone(), mine, 0o755)].into_iter().chain(parts) {
        let known = a.t.inodes.len();
        let n = a.folder(&path, owner, perm)?;
        if n >= known {
            a.t.inodes[n].flags = SF_NOUNLINK;
        }
    }
    let own = a.folder(&format!("{private}/C/com.apple.iconservices"), mine, 0o711)?;
    a.file(own, "store.index", index::write(&entries), mine, 0o600);
    let info = of(&[("ProductBuildVersion", Value::Str(build.into())), ("language", Value::Str(language.into()))]);
    a.file(own, "__cache_info__", crate::plist_io::to_binary(&info)?, mine, 0o644);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    const DATE: u64 = 1_796_594_400_000_000_000;

    /// Folders macOS 27.3 made: root's, and an account's on an installed disk.
    #[test]
    fn folders_as_macos_names_them() {
        assert_eq!(user_folder("FFFFEEEE-DDDD-CCCC-BBBB-AAAA00000000", 0).unwrap(), "/private/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000");
        assert_eq!(user_folder("7B638241-CB8F-4313-8368-BB5326CD1C2E", 501).unwrap(), "/private/var/folders/gd/jr4hfbjx1j70v8qd9kdl8w5r0000gn");
        assert!(user_folder("7B638241", 501).is_err() && user_folder("7B638241-CB8F-4313-8368-BB5326CD1C2Z", 501).is_err());
    }

    #[test]
    fn scaling_keeps_what_is_even() {
        let p = Picture { side: 512, px: (0..512 * 512).map(|i| if i % 512 < 256 { [0.25, 0.5, 0.75, 1.0] } else { [0.0; 4] }).collect() };
        let s = scaled(&p, 128);
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3);
        assert!(s.len() == 128 * 128 && near(s[128 * 64 + 20], [0.25, 0.5, 0.75, 1.0]) && near(s[128 * 64 + 100], [0.0; 4]));
        assert!(s.iter().all(|p| p[..3].iter().all(|v| *v >= 0.0 && *v <= p[3]) && p[3] <= 1.0));
    }

    /// The first `drawn` of the programs' apps have an icon, a finished picture, and so has `Plain.app`, which has no data folder;
    /// `Odd.app` has one that is too small.
    fn tree(drawn: usize) -> Tree {
        let mut t = Tree { inodes: vec![Ino::new(Kind::Dir)], ents: vec![] };
        t.inodes[0].mtime = DATE;
        let mut a = Adder { t: &mut t, c: Children::new(), time: DATE };
        let make = |a: &mut Adder, path: &str| {
            let mut p = String::new();
            for n in path.split('/').filter(|n| !n.is_empty()) {
                p = format!("{p}/{n}");
                a.folder(&p, (0, 0), 0o755).unwrap();
            }
            find(&a.c, path).unwrap()
        };
        make(&mut a, "/Library/Caches");
        make(&mut a, "/private/var/folders");
        let r = make(&mut a, "/System/Library/CoreServices/CoreTypes.bundle/Contents/Resources");
        a.file(r, "KEXT.icns", icns::made(&[16, 32, 64, 128, 256, 512, 1024], |side, x, _| [side as u8, x as u8, 9, 255]), (0, 0), 0o644);
        for program in CONTAINERS.iter().flat_map(|(_, p)| p.iter()) {
            make(&mut a, program);
        }
        let apps = CONTAINERS.iter().filter_map(|(s, _)| if let Source::App(p) = s { Some((*p, 512)) } else { None });
        for (n, (app, side)) in apps.take(drawn).chain([("/Applications/Plain.app", 512), ("/System/Applications/Odd.app", 128)]).enumerate() {
            let r = make(&mut a, &format!("{app}/Contents/Resources"));
            a.file(r, "Assets.car", catalog::made("AppIcon", side, 0, |_, _| [n as u8 * 10, 0, 9, 255]), (0, 0), 0o644);
            let c = find(&a.c, &format!("{app}/Contents")).unwrap();
            let info = Value::Dict(vec![("CFBundleIconName".into(), Value::Str("AppIcon".into()))]);
            a.file(c, "Info.plist", crate::plist_io::to_xml(&info).into_bytes(), (0, 0), 0o644);
        }
        t
    }

    const ME: Account = Account { uuid: "7B638241-CB8F-4313-8368-BB5326CD1C2E", uid: 501, gid: 20 };

    /// All three ways to ask for an app lead to a picture that is in the store under the name of its content, for screens
    /// of both scales, and the one without a margin is found with a slash; nothing else about an app is answered.
    #[test]
    fn a_volume_gets_store_and_index() {
        let mut t = tree(6);
        let before = t.inodes.len();
        let r = add(&mut t, &ME, "26C62", "en", DATE, None).unwrap();
        // Weather, Calendar, FindMy, Home, Journal, Mail and Plain; the two others of their questions Weather's data folder has
        assert_eq!((r.apps.icons, r.apps.entries, r.apps.pictures), (7, 7 * 7 - 2, 7 + 2));
        assert!(
            r.apps.left.iter().any(|l| l.starts_with("/System/Applications/Odd.app: "))
                && r.apps.left.iter().any(|l| l.contains("News.app: the app names no icon")),
            "{r:?}"
        );
        let c = children(&t);
        let get = |p: &str| &t.inodes[find(&c, p).unwrap_or_else(|| panic!("{p} is missing"))];
        let own = "/private/var/folders/gd/jr4hfbjx1j70v8qd9kdl8w5r0000gn/C/com.apple.iconservices";
        let x = get(&format!("{own}/store.index"));
        assert_eq!((x.uid, x.gid, x.perm, x.size), (501, 20, 0o600, 720896));
        assert_eq!((get(own).perm, get(STORE).perm, get(STORE).uid, get(STORE).gid), (0o711, 0o711, 240, 80));
        for (n, perm) in [("0", 0o755), ("C", 0o700), ("T", 0o700), ("X", 0o755)] {
            let d = get(&format!("/private/var/folders/gd/jr4hfbjx1j70v8qd9kdl8w5r0000gn/{n}"));
            assert_eq!((d.perm, d.uid, d.gid, d.flags), (perm, 501, 20, SF_NOUNLINK), "{n}");
        }
        let b = read(x).unwrap();
        for path in ["/System/Applications/Mail.app", "/System/Applications/Weather.app", "/Applications/Plain.app"] {
            let app = find(&c, path).unwrap();
            assert!(app < before);
            let forms = [format!("file://{path}/"), format!("file://{path}"), format!("file:///.file/id=6571367.{}/", app + 15)];
            for (form, u) in forms.iter().enumerate() {
                let get =
                    |q: &Question| index::find(&b, &index::by_url(u, DATE), q).map(|p| (p, read(get(&format!("{STORE}/{}.isdata", index::text(&p)))).unwrap()));
                for q in Question::shown() {
                    let Some((p, f)) = get(&q) else { panic!("{u}: {q:?}") };
                    assert_eq!((f.len(), index::uuid(&f)), (48 + q.pixels() * q.pixels() * 4, p), "{u}");
                    // the square fills the picture only without a margin
                    let edge = f[48 + 4 * (q.pixels() * q.pixels() / 2) + 3];
                    assert_eq!(edge > 200, !q.margin, "{u}: {q:?} {edge}");
                    if form > 0 && q.margin && q.scale == 2 {
                        break;
                    }
                }
                let list = Question::shown()[2];
                assert_eq!(get(&list).is_some(), form == 0, "{u}");
                // in the dark look macOS draws itself, but for the program with a data folder
                let mut dark = Question::shown()[0];
                dark.dark = true;
                assert_eq!(get(&dark).is_some(), form == 0 && path.contains("Weather"), "{u}");
            }
        }
        assert!(add(&mut t, &ME, "26C62", "en", DATE, None).is_err(), "twice");
    }

    /// Screen Time's pictures are made for an iPad: the one drawn for small sizes in those, a larger one in the others.
    #[test]
    fn an_ipads_icon_gets_a_picture_for_each_size() {
        let mut t = tree(CONTAINERS.len());
        let mut c = Children::new();
        for e in &t.ents {
            c.entry(e.parent).or_default().insert(e.name.clone(), e.ino);
        }
        let app = "/System/Library/CoreServices/Screen Time.app";
        let car = catalog::made_small(2, |_| ());
        let n = find(&c, &format!("{app}/Contents/Resources/Assets.car")).unwrap();
        (t.inodes[n].size, t.inodes[n].data) = (car.len() as u64, Data::Bytes(car));
        let job = Job { source: Source::App(app), programs: &[app], app: None };
        for (q, file) in answers(&t, &c, &job, "en").unwrap() {
            let side = q.pixels();
            let at = 48 + 4 * (side * (side * 5 / 8) + side / 2);
            let (small, [r, g, b]) = (q.size < 20 && q.scale == 1, [file[at], file[at + 1], file[at + 2]]);
            assert!(r < 60 && if small { g > 200 && b < 60 } else { b > 200 && g < 60 }, "{} at {}: {r} {g} {b}", q.size, q.scale);
        }
    }

    /// Each of the 28 pictures secinitd wants for each program is there, in the size asked for, and nothing else is.
    #[test]
    fn data_folders_get_their_icons() {
        let mut t = tree(99);
        let r = add(&mut t, &ME, "26C62", "en", DATE, None).unwrap();
        let programs: Vec<&str> = CONTAINERS.iter().flat_map(|(_, p)| p.iter().copied()).collect();
        let made = &r.containers;
        assert_eq!((made.icons, made.entries, made.pictures), (programs.len(), 28 * programs.len(), 14 * CONTAINERS.len()));
        assert_eq!((programs.len(), made.left.len()), (25, 0));
        let c = children(&t);
        let get = |p: &str| read(&t.inodes[find(&c, p).unwrap_or_else(|| panic!("{p} is missing"))]).unwrap();
        let b = get("/private/var/folders/gd/jr4hfbjx1j70v8qd9kdl8w5r0000gn/C/com.apple.iconservices/store.index");
        assert_eq!(b[8..12], (made.entries as u32 + r.apps.entries as u32).to_le_bytes());
        for p in &programs {
            for q in Question::all() {
                let id = index::find(&b, &index::by_url(&format!("{}/", index::file_url(p).unwrap()), DATE), &q).unwrap_or_else(|| panic!("{p}: {q:?}"));
                let f = get(&format!("{STORE}/{}.isdata", index::text(&id)));
                let n = q.pixels();
                assert_eq!(f.len(), 48 + n * n * 4);
                // as macOS writes the head of a picture with 8 bits
                let words: Vec<u32> = f[..48].chunks(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect();
                let (size, from) = (f32::from(q.size).to_bits(), f32::from(q.from).to_bits());
                assert_eq!(words, [9, (n * n * 4) as u32, 0, q.scale as u32, size, size, from, from, size, size, 0x20_0000, 1f32.to_bits()]);
                let at = |i: usize| <[u8; 4]>::try_from(&f[48 + 4 * i..][..4]).unwrap();
                let general = CONTAINERS[0].1.contains(p);
                let middle = at(n * n / 2 + n / 2);
                let red = if general { 2 } else { 0 };
                assert!(middle[red].abs_diff(9) < 4 && middle[3] == 255 && (at(0)[3] == 255) == general, "{p}: {q:?} {middle:?} {:?}", at(0));
            }
        }
        // a program or an icon that isn't there is left to macOS, the others stay
        let mut t = tree(1);
        t.ents.retain(|e| e.name != "SiriAUSP.appex");
        let r = add(&mut t, &ME, "26C62", "en", DATE, None).unwrap().containers;
        assert_eq!((r.icons, r.left.len()), (6, 19));
        assert!(r.left.iter().any(|l| l.ends_with("SiriAUSP.appex: missing")) && r.left.iter().any(|l| l.contains("Mail") && l.contains("names no icon")));
        // not one icon: that is a failure to be seen in the log, and the volume is as it was
        let mut t = tree(1);
        t.ents.retain(|e| !["KEXT.icns", "Assets.car"].contains(&e.name.as_str()));
        let n = (t.inodes.len(), t.ents.len());
        let e = add(&mut t, &ME, "26C62", "en", DATE, None).unwrap_err().to_string();
        assert!(e.contains("not one icon") && e.contains("KEXT.icns is missing"), "{e}");
        assert_eq!((t.inodes.len(), t.ents.len()), n);
    }

    /// An icon with something in it that isn't drawn like macOS does is left to macOS, for the app and its data folders alike,
    /// and the log names it and why.
    #[test]
    fn what_cant_be_drawn_is_left_to_macos() {
        let add_with = |look: u16| {
            let mut t = tree(99);
            let car = catalog::made_layers(look);
            let up = |t: &Tree, i: usize| t.ents.iter().find(|e| e.ino == i).map(|e| (e.parent, e.name.clone())).unwrap();
            let news = |t: &Tree, i: usize| up(t, up(t, up(t, i).0).0).1 == "News.app";
            let i = t.ents.iter().find(|e| e.name == "Assets.car" && news(&t, e.parent)).unwrap().ino;
            (t.inodes[i].size, t.inodes[i].data) = (car.len() as u64, Data::Bytes(car));
            add(&mut t, &ME, "26C62", "en", DATE, None).unwrap()
        };
        let odd = |r: &Report| r.apps.left.iter().filter(|l| !l.contains("Odd.app")).cloned().collect::<Vec<_>>();
        let r = add_with(8);
        assert_eq!((r.containers.left.len(), odd(&r).len()), (0, 0));
        // look 0 is one for light and dark alike
        let r = add_with(0);
        let expected = |p: &str| format!("{p}: not drawn like macOS does yet: no single light look");
        let programs = CONTAINERS.iter().find(|(s, _)| *s == Source::App("/System/Applications/News.app")).unwrap().1;
        assert_eq!(r.containers.left, programs.iter().map(|p| expected(p)).collect::<Vec<_>>());
        assert_eq!(odd(&r), [expected("/System/Applications/News.app")]);
    }

    /// An account's folder with a part missing leaves the login without a Dock: whatever goes wrong halfway, the volume is
    /// as it was.
    #[test]
    fn a_panic_takes_out_what_was_added() {
        let mut t = Tree::default();
        t.inodes.push(Ino::new(Kind::Dir));
        let r: Result<()> = all_or_none(&mut t, |t| {
            t.inodes.push(Ino::new(Kind::File));
            t.ents.push(Ent { parent: 0, name: "half".into(), ino: 1 });
            panic!("a slip outside the drawing")
        });
        assert!(r.is_err());
        assert_eq!((t.inodes.len(), t.ents.len()), (1, 0));
    }

    #[test]
    fn little_memory_draws_fewer_icons() {
        assert_eq!([None, Some(0), Some(1 << 30), Some(2500 << 20), Some(6 << 30)].map(at_once), [2, 0, 0, 1, 2]);
    }

    #[test]
    fn all_or_nothing() {
        let names = |t: &Tree| t.ents.iter().map(|e| (e.parent, e.name.clone(), e.ino)).collect::<Vec<_>>();
        // no /private/var/folders: the store is in the tree already when that shows
        let mut t = tree(1);
        let gone = t.ents.iter().position(|e| e.name == "folders").unwrap();
        t.ents.remove(gone);
        let (n, before) = (t.inodes.len(), names(&t));
        assert!(add(&mut t, &ME, "26C62", "en", DATE, None).unwrap_err().to_string().contains("folders is missing"));
        assert_eq!((t.inodes.len(), names(&t)), (n, before));

        // one thing off in what was made, each seen by the check at the end
        let n = tree(1).inodes.len();
        let made = || {
            let mut t = tree(1);
            make(&mut t, &ME, "26C62", "en", DATE, 2).unwrap();
            t
        };
        complete(&made(), n, &ME).unwrap();
        for name in ["0", "C", "T", "X", "com.apple.iconservices", "store.index", "__cache_info__", "com.apple.iconservices.store", "store-info.plist"] {
            let mut t = made();
            let e = t.ents.iter().position(|e| e.name == name && e.ino >= n).unwrap();
            let i = t.ents[e].ino;
            t.inodes[i].perm ^= 0o100;
            assert!(complete(&t, n, &ME).is_err(), "mode of {name}");
            t.inodes[i].perm ^= 0o100;
            t.inodes[i].uid += 1;
            assert!(complete(&t, n, &ME).is_err(), "owner of {name}");
            t.inodes[i].uid -= 1;
            complete(&t, n, &ME).unwrap();
            t.ents.remove(e);
            assert!(complete(&t, n, &ME).is_err(), "without {name}");
        }
        for name in ["0", "C", "T", "X"] {
            let mut t = made();
            let i = t.ents.iter().find(|e| e.name == name && e.ino >= n).unwrap().ino;
            t.inodes[i].flags = 0;
            assert!(complete(&t, n, &ME).is_err(), "{name} unprotected");
        }
        let mut t = made();
        let e = t.ents.iter().position(|e| e.name.ends_with(".isdata")).unwrap();
        t.ents.remove(e);
        assert!(complete(&t, n, &ME).unwrap_err().to_string().contains(".isdata is missing"));
    }

    /// Apple's own programs from a folder that has them under their paths (ICON_ROOT); what is made goes to ICON_OUT, with a
    /// list of it (`made`), to be looked at or put onto an installed disk.
    #[test]
    #[ignore = "needs an installed macOS 27.3's files"]
    fn real_apps() {
        let (root, out) = (std::env::var("ICON_ROOT").unwrap(), std::path::PathBuf::from(std::env::var("ICON_OUT").unwrap()));
        let mut t = crate::apfs_tree::load_pinned(root.as_ref(), &Default::default(), Some(DATE)).unwrap().0;
        let mut a = Adder { c: children(&t), t: &mut t, time: DATE };
        for p in ["/Library", "/Library/Caches", "/private", "/private/var", "/private/var/folders"] {
            a.folder(p, (0, 0), 0o755).unwrap();
        }
        // the numbers the folders have on that disk ("390024 /System/Applications/Mail.app"): Finder's names are made of them
        for line in std::env::var("ICON_INODES").map(|f| std::fs::read_to_string(f).unwrap()).unwrap_or_default().lines() {
            let (number, path) = line.split_once(' ').unwrap();
            let c = children(&t);
            let (old, new) = (find(&c, path).unwrap(), number.parse::<usize>().unwrap() + 1 - crate::apfs_tree_write::inode_number(1) as usize);
            while t.inodes.len() <= new {
                t.inodes.push(Ino::new(Kind::File));
            }
            t.inodes.swap(old, new);
            for e in &mut t.ents {
                let moved = |i: usize| if i == old { new } else { i };
                (e.parent, e.ino) = (moved(e.parent), moved(e.ino));
            }
        }
        let (n, t0) = (t.inodes.len(), std::time::Instant::now());
        let language = std::env::var("ICON_LANGUAGE").unwrap_or("en".into());
        let r = add(&mut t, &ME, "26C62", &language, DATE, None).unwrap();
        // the limits are for broken files: none of Apple's may come near them
        let limits = ["more in an icon than it may have", "more work than an icon may be"];
        assert!(!r.containers.left.iter().chain(&r.apps.left).any(|l| limits.iter().any(|w| l.contains(w))), "{r:?}");
        println!("built {PACKED}: {r:#?} in {:.2} s", t0.elapsed().as_secs_f32());
        if let Ok(list) = std::env::var("ICON_LIST") {
            // which picture is which app's, for a comparison
            let mut l = String::new();
            let c = children(&t);
            let b = read(&t.inodes[t.ents.iter().find(|e| e.name == "store.index").unwrap().ino]).unwrap();
            for folder in FOLDERS.iter().filter_map(|f| Some((f, find(&c, f)?))) {
                for app in c[&folder.1].keys() {
                    for q in Question::shown() {
                        let url = index::file_url(&format!("{}/{app}/", folder.0)).unwrap();
                        if let Some(p) = index::find(&b, &index::by_url(&url, DATE), &q) {
                            l += &format!("{} {}@{}{} {app}\n", index::text(&p), q.size, q.scale, if q.margin { "" } else { "-bare" });
                        }
                    }
                }
            }
            std::fs::write(list, l).unwrap();
        }
        let (mut made, mut paths) = (String::new(), HashMap::new());
        for e in &t.ents {
            paths.insert(e.ino, (e.parent, e.name.clone()));
        }
        for e in t.ents.iter().filter(|e| e.ino >= n) {
            let (mut p, mut i) = (String::new(), e.ino);
            while let Some((up, name)) = paths.get(&i) {
                p = format!("/{name}{p}");
                i = *up;
            }
            let x = &t.inodes[e.ino];
            made += &format!("{} {:o} {}:{} {:#x} {p}\n", if matches!(x.kind, Kind::Dir) { "dir" } else { "file" }, x.perm, x.uid, x.gid, x.flags);
        }
        std::fs::write(out.join("made"), made).unwrap();
        for e in t.ents.iter().filter(|e| e.ino >= n && t.inodes[e.ino].size > 0) {
            std::fs::write(out.join(&e.name), read(&t.inodes[e.ino]).unwrap()).unwrap();
        }
    }
}
