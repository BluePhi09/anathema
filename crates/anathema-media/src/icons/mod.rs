//! Finished icon pictures in a new macOS volume.
//!
//! macOS draws every app's icon once and keeps the pictures in a store shared by all accounts, with an index for each
//! account. After an installation both are empty, and without a graphics card a drawing takes seconds of processor time:
//! the Dock and the Applications folder of the first login stay without pictures for minutes. Apple's apps carry their
//! light icon as a finished picture, too. So the volume gets a store and an index made on this PC from this PC's own copy.
//!
//! Only the light look at 128 points and scale 1 is filled; whatever else a program asks for, macOS draws as before. An
//! app that changes later has another date, so its old picture is never found again. Nothing here may stop an
//! installation: an app whose picture can't be made is left to macOS.

mod catalog;
mod index;

use crate::apfs_tree_write::{Data, Ent, Ino, Kind, Tree};
use crate::plist::Value;
use anyhow::{ensure, Context, Result};
use catalog::Picture;
use std::collections::HashMap;

/// The number macOS gives the volume it runs from in `file:///.file/id=` addresses, by which Finder names apps.
const VOLUME: u64 = 6_571_367;
const SIDE: usize = 128;
/// Where apps lie that a first login shows.
const FOLDERS: [&str; 3] = ["/System/Applications", "/System/Applications/Utilities", "/System/Cryptexes/App/System/Applications"];
const SINGLE: [&str; 1] = ["/System/Library/CoreServices/Finder.app"];
/// Its finished picture was never compared with what macOS draws.
const LEFT_OUT: [&str; 1] = ["/System/Applications/Siri.app"];
const STORE: &str = "/Library/Caches/com.apple.iconservices.store";
const SF_NOUNLINK: u32 = 0x10_0000;
/// The icon service's own account and the group admin.
const SERVICE: (u32, u32) = (240, 80);

pub struct Account<'a> {
    pub uuid: &'a str,
    pub uid: u32,
    pub gid: u32,
}

/// The names in a folder of the tree.
type Children = HashMap<usize, HashMap<String, usize>>;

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
            let w: Vec<f64> = (from..to).map(|j| (j as f64 + 0.5 - centre) / ratio).map(|x| if x.abs() < 3.0 { sinc(x) * sinc(x / 3.0) } else { 0.0 }).collect();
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

/// 0 to 1 as a half float, rounded to the nearest.
fn half(v: f32) -> u16 {
    // the smallest normal half is 2^-14; below it the steps are 2^-24 wide
    if v < 1.0 / 16384.0 {
        return (v * 16_777_216.0).round_ties_even() as u16;
    }
    let b = v.to_bits();
    let (kept, rest) = (((b >> 13) as i32 - (112 << 10)) as u16, b & 0x1FFF);
    kept + (rest > 0x1000 || rest == 0x1000 && kept & 1 == 1) as u16
}

/// A picture file as the icon service writes one with 16-bit colours: 48 bytes of what it is, then the pixels.
fn picture_file(px: &[[f32; 4]]) -> Vec<u8> {
    let whole = [9u32, 0x2_0000, 0, 1].map(u32::to_le_bytes);
    // size, the smallest size it serves, size again
    let sizes = [128f32, 128.0, 33.0, 33.0, 128.0, 128.0].map(f32::to_le_bytes);
    let kind = [0x0040_0001u32.to_le_bytes(), 1.2f32.to_le_bytes()];
    let mut b = [whole.as_flattened(), sizes.as_flattened(), kind.as_flattened()].concat();
    b.extend(px.iter().flatten().flat_map(|v| half(*v).to_le_bytes()));
    b
}

fn app_picture(t: &Tree, c: &Children, app: usize) -> Result<Option<Vec<u8>>> {
    let below = |names: [&str; 2]| names.iter().try_fold(app, |at, n| c.get(&at)?.get(*n).copied()).map(|i| &t.inodes[i]);
    let Some(info) = below(["Contents", "Info.plist"]) else { return Ok(None) };
    let info = crate::plist_io::parse_any(&read(info)?)?.0;
    let Some(name) = info.get("CFBundleIconName").and_then(Value::as_str) else { return Ok(None) };
    let resources = c.get(&app).and_then(|x| c.get(x.get("Contents")?)).and_then(|x| c.get(x.get("Resources")?));
    let Some(car) = resources.and_then(|r| r.get("Assets.car")) else { return Ok(None) };
    Ok(catalog::icon(&read(&t.inodes[*car])?, name)?.map(|p| picture_file(&scaled(&p, SIDE))))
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

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub apps: usize,
    /// apps whose icon macOS has to draw, each with the reason
    pub left: Vec<String>,
}

/// Puts the store and the account's index into a tree that is complete otherwise. `build` and `language` ("en") must be
/// the system's own: the icon service empties an index made for others.
///
/// All of it or nothing. An account's folder with a part missing is worse than none (macOS takes it for complete, and
/// the login gets no Dock), and programs crash on an index that says it is larger than its file. So what was made is
/// read back at the end, and anything unexpected takes all of it out again.
pub fn add(t: &mut Tree, account: &Account, build: &str, language: &str, time: u64) -> Result<Report> {
    let before = (t.inodes.len(), t.ents.len());
    let r = make(t, account, build, language, time).and_then(|r| {
        if r.apps > 0 {
            complete(t, before.0, account)?;
        }
        Ok(r)
    });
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
        ensure!(file.len() == 48 + SIDE * SIDE * 8 && index::uuid(&file) == picture, "{path} isn't the picture it is called");
    }
    Ok(())
}

fn make(t: &mut Tree, account: &Account, build: &str, language: &str, time: u64) -> Result<Report> {
    let mut c = Children::new();
    for e in &t.ents {
        c.entry(e.parent).or_default().insert(e.name.clone(), e.ino);
    }
    let private = user_folder(account.uuid, account.uid)?;
    ensure!(find(&c, STORE).is_none() && find(&c, &private).is_none(), "the volume has icon pictures already");
    let mut apps: Vec<(String, usize)> = SINGLE.iter().filter_map(|p| Some((p.to_string(), find(&c, p)?))).collect();
    for f in FOLDERS {
        let Some(inside) = find(&c, f).and_then(|n| c.get(&n)) else { continue };
        apps.extend(inside.iter().filter(|(n, i)| n.ends_with(".app") && matches!(t.inodes[**i].kind, Kind::Dir)).map(|(n, i)| (format!("{f}/{n}"), *i)));
    }
    apps.retain(|(p, _)| !LEFT_OUT.contains(&p.as_str()));
    apps.sort();

    let mut report = Report::default();
    let (mut pictures, mut entries) = (std::collections::BTreeMap::new(), vec![]);
    for (path, n) in &apps {
        let (Some(url), made) = (index::file_url(path), app_picture(t, &c, *n)) else { continue };
        match made {
            Ok(Some(file)) => {
                let id = index::uuid(&file);
                // the Dock asks with a slash at the end, the Apps window without, Finder by the folder's number
                let number = crate::apfs_tree_write::inode_number(*n);
                for u in [format!("{url}/"), url, format!("file:///.file/id={VOLUME}.{number}/")] {
                    entries.push((index::by_url(&u, t.inodes[*n].mtime), id));
                }
                pictures.insert(id, file);
                report.apps += 1;
            }
            Ok(None) => report.left.push(format!("{path}: no finished picture")),
            Err(e) => report.left.push(format!("{path}: {e:#}")),
        }
    }
    if report.apps == 0 {
        return Ok(report);
    }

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
    fn halves() {
        assert_eq!([0.0, 1.0, 0.5, 2f32.powi(-14), 2f32.powi(-24), 0.333251953125].map(half), [0, 0x3C00, 0x3800, 0x0400, 1, 0x3555]);
        // a tie goes to the even neighbour, and rounding up may reach the next power of two
        assert_eq!([1.0 - 2f32.powi(-12), 0.5 + 2f32.powi(-12), 0.5 + 3.0 * 2f32.powi(-12), 0.99999].map(half), [0x3C00, 0x3800, 0x3802, 0x3C00]);
    }

    #[test]
    fn scaling_keeps_what_is_even() {
        let p = Picture { side: 512, px: (0..512 * 512).map(|i| if i % 512 < 256 { [0.25, 0.5, 0.75, 1.0] } else { [0.0; 4] }).collect() };
        let s = scaled(&p, 128);
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-3);
        assert!(s.len() == 128 * 128 && near(s[128 * 64 + 20], [0.25, 0.5, 0.75, 1.0]) && near(s[128 * 64 + 100], [0.0; 4]));
        assert!(s.iter().all(|p| p[..3].iter().all(|v| *v >= 0.0 && *v <= p[3]) && p[3] <= 1.0));
    }

    fn tree() -> Tree {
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
        for (app, side) in [("/System/Applications/Mail.app", 512), ("/System/Applications/Odd.app", 128)] {
            let r = make(&mut a, &format!("{app}/Contents/Resources"));
            a.file(r, "Assets.car", catalog::made("AppIcon", side, 0, |x, _| [x as u8, 0, 0, 255]), (0, 0), 0o644);
            let c = find(&a.c, &format!("{app}/Contents")).unwrap();
            let info = Value::Dict(vec![("CFBundleIconName".into(), Value::Str("AppIcon".into()))]);
            a.file(c, "Info.plist", crate::plist_io::to_xml(&info).into_bytes(), (0, 0), 0o644);
        }
        t
    }

    const ME: Account = Account { uuid: "7B638241-CB8F-4313-8368-BB5326CD1C2E", uid: 501, gid: 20 };

    /// All three ways to ask for an app lead to a picture that is in the store under the name of its content.
    #[test]
    fn a_volume_gets_store_and_index() {
        let mut t = tree();
        let before = t.inodes.len();
        let r = add(&mut t, &ME, "26C62", "en", DATE).unwrap();
        assert_eq!((r.apps, r.left), (1, vec!["/System/Applications/Odd.app: no finished picture".to_string()]));
        let mut c = Children::new();
        for e in &t.ents {
            c.entry(e.parent).or_default().insert(e.name.clone(), e.ino);
        }
        let get = |p: &str| &t.inodes[find(&c, p).unwrap_or_else(|| panic!("{p} is missing"))];
        let own = "/private/var/folders/gd/jr4hfbjx1j70v8qd9kdl8w5r0000gn/C/com.apple.iconservices";
        let x = get(&format!("{own}/store.index"));
        assert_eq!((x.uid, x.gid, x.perm, x.size), (501, 20, 0o600, 720896));
        assert_eq!((get(own).perm, get(STORE).perm, get(STORE).uid, get(STORE).gid), (0o711, 0o711, 240, 80));
        for (n, perm) in [("0", 0o755), ("C", 0o700), ("T", 0o700), ("X", 0o755)] {
            let d = get(&format!("/private/var/folders/gd/jr4hfbjx1j70v8qd9kdl8w5r0000gn/{n}"));
            assert_eq!((d.perm, d.uid, d.gid, d.flags), (perm, 501, 20, SF_NOUNLINK), "{n}");
        }
        let app = find(&c, "/System/Applications/Mail.app").unwrap();
        assert!(app < before);
        let b = read(x).unwrap();
        for u in ["file:///System/Applications/Mail.app/".to_string(), "file:///System/Applications/Mail.app".into(), format!("file:///.file/id=6571367.{}/", app + 15)] {
            let p = index::find(&b, &index::by_url(&u, DATE)).unwrap_or_else(|| panic!("{u} isn't in the index"));
            let f = read(get(&format!("{STORE}/{}.isdata", index::text(&p)))).unwrap();
            assert_eq!((f.len(), index::uuid(&f)), (48 + 128 * 128 * 8, p));
            assert_eq!(f[..8], [9, 0, 0, 0, 0, 0, 2, 0]);
        }
        assert!(add(&mut t, &ME, "26C62", "en", DATE).is_err(), "twice");
    }

    /// An account's folder with a part missing leaves the login without a Dock: whatever goes wrong halfway, the volume is
    /// as it was.
    #[test]
    fn all_or_nothing() {
        let names = |t: &Tree| t.ents.iter().map(|e| (e.parent, e.name.clone(), e.ino)).collect::<Vec<_>>();
        // no /private/var/folders: the store is in the tree already when that shows
        let mut t = tree();
        let gone = t.ents.iter().position(|e| e.name == "folders").unwrap();
        t.ents.remove(gone);
        let (n, before) = (t.inodes.len(), names(&t));
        assert!(add(&mut t, &ME, "26C62", "en", DATE).unwrap_err().to_string().contains("folders is missing"));
        assert_eq!((t.inodes.len(), names(&t)), (n, before));

        // one thing off in what was made, each seen by the check at the end
        let n = tree().inodes.len();
        let made = || {
            let mut t = tree();
            make(&mut t, &ME, "26C62", "en", DATE).unwrap();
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

    /// Apple's own apps from a folder that has them below /System/Applications (ICON_ROOT); the store and the index go to
    /// ICON_OUT to be looked at.
    #[test]
    #[ignore = "needs an installed macOS 27.3's files"]
    fn real_apps() {
        let (root, out) = (std::env::var("ICON_ROOT").unwrap(), std::path::PathBuf::from(std::env::var("ICON_OUT").unwrap()));
        let mut t = crate::apfs_tree::load_pinned(root.as_ref(), &Default::default(), Some(DATE)).unwrap().0;
        let mut a = Adder { c: Children::new(), t: &mut t, time: DATE };
        for e in &a.t.ents {
            a.c.entry(e.parent).or_default().insert(e.name.clone(), e.ino);
        }
        for p in ["/Library", "/Library/Caches", "/private", "/private/var", "/private/var/folders"] {
            a.folder(p, (0, 0), 0o755).unwrap();
        }
        let (n, t0) = (t.inodes.len(), std::time::Instant::now());
        let r = add(&mut t, &ME, "26C62", "en", DATE).unwrap();
        println!("{} apps in {:.2} s, left: {:#?}", r.apps, t0.elapsed().as_secs_f32(), r.left);
        for e in t.ents.iter().filter(|e| e.ino >= n && t.inodes[e.ino].size > 0) {
            std::fs::write(out.join(&e.name), read(&t.inodes[e.ino]).unwrap()).unwrap();
        }
    }
}
