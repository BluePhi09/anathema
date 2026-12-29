//! `firmware`: the files a Wi-Fi card needs that are not in our builds, each maker's under its own licence, which goes with
//! them. data/firmware.json has names, sizes, hashes and cards; the kexts are built with the same list
//! (tools/m27/kext/shared) and take nothing else. The files come from a folder that has them (--from: the installer's
//! USB drive) or from linux-firmware, and only under a licence that was accepted (--accept-licence), or that is here
//! whole with its files (--accept-shipped).
//!
//! Wi-Fi firmware cannot be fetched over the Wi-Fi it is for, so a front end calls this with that folder, or while it
//! has another network. `build` then puts what lies in CACHE/firmware onto the volume.

use crate::{default_cache, ev, kc, Args};
use anathema_media::{hash, http};
use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const LIST: &str = include_str!("../data/firmware.json");

struct List(Value);

impl List {
    fn ours() -> Self {
        List(serde_json::from_str(LIST).expect("data/firmware.json, checked by the tests"))
    }
    fn rows(&self, k: &str) -> impl Iterator<Item = &Value> {
        self.0[k].as_array().into_iter().flatten()
    }
    fn file(&self, name: &str) -> &Value {
        self.rows("files").find(|f| f["file"] == name).expect("checked by the tests")
    }
    /// where a licence's files go on the volume
    fn dir<'a>(&'a self, licence: &'a Value) -> &'a str {
        licence["dir"].as_str().unwrap_or(s(&self.0, "dir"))
    }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

/// One maker's licence and the files under it that are wanted.
struct Want<'a> {
    licence: &'a Value,
    files: Vec<&'a Value>,
    cards: Vec<String>,
}

/// "8086:2723", or "10de:2480-24ff" for a range of devices.
pub fn takes(rule: &str, vendor: u16, device: u16) -> bool {
    let hex = |t: &str| u16::from_str_radix(t, 16).ok();
    let Some((v, d)) = rule.split_once(':') else { return false };
    let (a, b) = d.split_once('-').unwrap_or((d, d));
    hex(v) == Some(vendor) && hex(a).zip(hex(b)).is_some_and(|(a, b)| (a..=b).contains(&device))
}

/// What the cards need, by licence. None: a PC that can't be asked, or a stick for another one: every card.
fn wanted<'a>(l: &'a List, pci: Option<&[(u16, u16)]>, driver: &dyn Fn(&str) -> bool) -> Vec<Want<'a>> {
    let mut names = BTreeSet::new();
    let mut cards = Vec::new();
    for c in l.rows("cards").filter(|c| c["on"] != false && c["kexts"].as_array().into_iter().flatten().filter_map(Value::as_str).any(driver)) {
        let ids: Vec<&str> = c["pci"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        let here: Vec<String> = match pci {
            Some(p) => p.iter().filter(|(v, d)| ids.iter().any(|i| takes(i, *v, *d))).map(|(v, d)| format!("{v:04x}:{d:04x}")).collect(),
            None => ids.iter().map(|i| i.to_string()).collect(),
        };
        if !here.is_empty() {
            let files: Vec<&str> = c["files"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            names.extend(files.iter().copied());
            cards.push((here, files));
        }
    }
    l.rows("licences")
        .filter_map(|licence| {
            let files: Vec<&Value> = names.iter().map(|n| l.file(n)).filter(|f| f["licence"] == licence["name"]).collect();
            let mine = cards.iter().filter(|(_, fs)| fs.iter().any(|n| files.iter().any(|f| f["file"] == **n)));
            let cards = mine.flat_map(|(ids, _)| ids.clone()).collect();
            (!files.is_empty()).then_some(Want { licence, files, cards })
        })
        .collect()
}

/// Does the native Wi-Fi driver go into the kernel collection, and the line for the log? Only for a PC with one of its
/// cards: everybody else's collection stays free of it and of the three Apple families it needs. None, as in [`wanted`],
/// keeps it: nobody can say then that there is no such card.
pub fn wifi_driver(pci: Option<&[(u16, u16)]>) -> (bool, String) {
    let cards: Vec<String> = wanted(&List::ours(), pci, &|k| k == "AnxWiFi80211").into_iter().flat_map(|w| w.cards).collect();
    match (pci, cards.is_empty()) {
        (None, _) => (true, "Wi-Fi: the cards of the PC this is for are not known here, driver included".into()),
        (_, true) => (false, "Wi-Fi: no supported card, driver left out".into()),
        _ => (true, format!("Wi-Fi: card {}, driver included", cards.join(", "))),
    }
}

/// The server these files come from, for the person who is asked.
fn official(l: &List) -> String {
    l.0["sources"][0].as_str().and_then(|u| u.split('/').nth(2)).unwrap_or_default().to_string()
}

pub fn dir(cache: &Path) -> PathBuf {
    cache.join("firmware")
}

/// The bytes of `file`, if it is there and is the pinned one.
fn right(file: &Path, sha256: &str) -> Option<Vec<u8>> {
    fs::read(file).ok().filter(|b| hash::sha256(b) == sha256)
}

/// Is `name` in the cache already, or in the folder it can be taken from?
fn at_hand(d: &Path, from: Option<&Path>, name: &str, sha256: &str) -> bool {
    [Some(d), from].into_iter().flatten().any(|x| right(&x.join(name), sha256).is_some())
}

/// Whole or not at all: the largest is 7.5 MB, no part files stay.
fn keep(target: &Path, b: &[u8]) -> Result<()> {
    let part = target.with_extension("part");
    fs::write(&part, b).and_then(|()| fs::rename(&part, target)).with_context(|| target.display().to_string())
}

/// linux-firmware's file `path` as `target`: from `from`, where it lies under the target's name, or from the first
/// server that has it with the right hash.
fn get(l: &List, path: &str, target: &Path, sha256: &str, from: Option<&Path>) -> Result<()> {
    if right(target, sha256).is_some() {
        return Ok(());
    }
    if let Some(b) = from.zip(target.file_name()).and_then(|(d, n)| right(&d.join(n), sha256)) {
        return keep(target, &b);
    }
    let client = http::client()?;
    let mut last = anyhow!("no source in the list");
    for base in l.rows("sources").filter_map(Value::as_str) {
        let url = base.replace("%s", path);
        match http::get_bytes(&client, &url) {
            Ok(b) if hash::sha256(&b) == sha256 => return keep(target, &b),
            Ok(_) => last = anyhow!("{url} is not the file this version was made with"),
            Err(e) => last = e,
        }
    }
    Err(last)
}

fn whole(d: &Path, f: &Value) -> bool {
    right(&d.join(s(f, "file")), s(f, "sha256")).is_some()
}

/// The name of a notice in CACHE/firmware, in a --from folder and on the volume.
fn notice_name(n: &Value) -> String {
    s(n, "path").replace('/', "-")
}

/// The notices that go with the wanted files of a licence: the notice of a chip lies beside its files.
fn notices<'a>(w: &Want<'a>) -> Vec<&'a Value> {
    fn folder(v: &Value) -> Option<&str> {
        s(v, "path").rsplit_once('/').map(|x| x.0)
    }
    let beside = |n: &&Value| w.files.iter().any(|f| folder(f) == folder(n));
    w.licence["notices"].as_array().into_iter().flatten().filter(beside).collect()
}

fn accepted_mark(d: &Path, licence: &Value) -> PathBuf {
    d.join(format!("accepted-{}.txt", s(licence, "name")))
}

pub fn run(a: &Args) -> Result<i32> {
    let d = dir(&a.path("cache").unwrap_or_else(default_cache));
    let pci = if a.flag("all") { None } else { Some(crate::check::pci().context("this system can't list its PCI cards: --all takes the firmware of every card")?) };
    let accepted: Vec<&str> = a.opt("accept-licence").map(|v| v.split(',').collect()).unwrap_or_default();
    let assets = crate::build::assets_dir(a)?;
    let there = |k: &str| {
        let folder = format!("{k}.kext");
        kc::OPTIONAL_KEXTS.iter().any(|(f, _)| *f == folder) && assets.join(&folder).join("Contents/Info.plist").is_file()
    };
    let from = a.path("from");
    let give = Given { accepted: &accepted, from: from.as_deref(), shipped: a.flag("accept-shipped") };
    fetch(&List::ours(), &d, pci.as_deref(), &there, &give)
}

/// What the caller of [`fetch`] brings.
#[derive(Default)]
struct Given<'a> {
    /// the sha256 of the accepted licences
    accepted: &'a [&'a str],
    /// a folder that may have some of the files, licences and notices
    from: Option<&'a Path>,
    /// a licence that is at hand with everything under it counts as accepted
    shipped: bool,
}

/// Everything wanted under one licence, its text and its notices: is it all here, without a network?
fn all_at_hand(d: &Path, from: Option<&Path>, w: &Want) -> bool {
    at_hand(d, from, s(w.licence, "name"), s(w.licence, "sha256"))
        && notices(w).into_iter().all(|n| at_hand(d, from, &notice_name(n), s(n, "sha256")))
        && w.files.iter().all(|f| at_hand(d, from, s(f, "file"), s(f, "sha256")))
}

/// One maker's licence, and its files if the licence is accepted. -> accepted
fn one(l: &List, d: &Path, w: &Want, give: &Given) -> Result<bool> {
    let (name, sha) = (s(w.licence, "name"), s(w.licence, "sha256"));
    let shipped = give.shipped && all_at_hand(d, give.from, w);
    let file = d.join(name);
    get(l, s(w.licence, "path"), &file, sha, give.from).with_context(|| format!("the licence {name}"))?;
    let bytes: u64 = w.files.iter().filter_map(|f| f["size"].as_u64()).sum();
    let names: Vec<&str> = w.files.iter().map(|f| s(f, "file")).collect();
    ev::emit(json!({"event": "firmware-licence", "name": name, "sha256": sha, "text": fs::read_to_string(&file)?, "files": names, "bytes": bytes, "from": official(l), "cards": w.cards}));
    if !shipped && !give.accepted.contains(&sha) {
        return Ok(false);
    }
    fs::write(accepted_mark(d, w.licence), format!("sha256 {sha}\n"))?;
    for n in notices(w) {
        get(l, s(n, "path"), &d.join(notice_name(n)), s(n, "sha256"), give.from)?;
    }
    let (mut prog, mut done) = (ev::Progress::new("bytes"), 0);
    for f in &w.files {
        get(l, s(f, "path"), &d.join(s(f, "file")), s(f, "sha256"), give.from).with_context(|| format!("the firmware {}", s(f, "file")))?;
        done += f["size"].as_u64().unwrap_or(0);
        prog.at(done, bytes);
    }
    ev::log(format!("{} firmware files of {name} are here", w.files.len()));
    Ok(true)
}

fn fetch(l: &List, d: &Path, pci: Option<&[(u16, u16)]>, driver: &dyn Fn(&str) -> bool, give: &Given) -> Result<i32> {
    let mut want = wanted(l, pci, driver);
    if want.is_empty() {
        ev::log("no card of this PC needs a firmware file");
        return Ok(0);
    }
    fs::create_dir_all(d)?;
    // what needs no network first: whoever waits for one that isn't there has these already
    want.sort_by_key(|w| !all_at_hand(d, give.from, w));
    let (mut left, mut failed) = (0, None);
    for w in &want {
        match one(l, d, w, give) {
            Ok(accepted) => left += usize::from(!accepted),
            // the next maker's files may well be here
            Err(e) => {
                ev::warn(format!("{e:#}"));
                failed.get_or_insert(e);
            }
        }
    }
    if let Some(e) = failed {
        return Err(e);
    }
    if left > 0 {
        ev::error("licence", &format!("{left} of {} firmware licences not accepted: those cards stay without their firmware", want.len()), "show each text, then run again with --accept-licence and the sha256 of the accepted ones, with commas between them");
        // as `fetch`: 3 is "here are the texts", not a failure
        return Ok(3);
    }
    Ok(0)
}

/// The files in CACHE/firmware that go onto the volume, with their folder there: right by hash, and under a licence that
/// was accepted. The licence and notices go along.
fn ready(l: &List, d: &Path) -> Vec<(String, Vec<PathBuf>)> {
    let mut out: Vec<(String, Vec<PathBuf>)> = Vec::new();
    for licence in l.rows("licences").filter(|x| accepted_mark(d, x).is_file()) {
        let mut files: Vec<PathBuf> = l.rows("files").filter(|f| f["licence"] == licence["name"] && whole(d, f)).map(|f| d.join(s(f, "file"))).collect();
        if files.is_empty() {
            continue;
        }
        let good = |p: PathBuf, sha: &str| right(&p, sha).is_some().then_some(p);
        files.extend(good(d.join(s(licence, "name")), s(licence, "sha256")));
        for n in licence["notices"].as_array().into_iter().flatten() {
            files.extend(good(d.join(notice_name(n)), s(n, "sha256")));
        }
        match out.iter_mut().find(|(dir, _)| dir == l.dir(licence)) {
            Some((_, all)) => all.extend(files),
            None => out.push((l.dir(licence).to_string(), files)),
        }
    }
    out
}

/// For the stamp of the step that makes the volume's files.
pub fn stamp(cache: &Path) -> String {
    ready(&List::ours(), &dir(cache)).iter().flat_map(|(_, f)| f).filter_map(|p| p.file_name()).map(|n| format!(" {}", n.to_string_lossy())).collect()
}

/// For root-apply: PAY/firmware/N/files, and the folder they go to in PAY/firmware/N/dir.
pub fn payload(pay: &Path, cache: &Path) -> Result<()> {
    put(pay, &ready(&List::ours(), &dir(cache)))
}

fn put(pay: &Path, ready: &[(String, Vec<PathBuf>)]) -> Result<()> {
    let _ = fs::remove_dir_all(pay.join("firmware"));
    for (n, (to, files)) in ready.iter().enumerate() {
        let f = pay.join("firmware").join(n.to_string());
        fs::create_dir_all(f.join("files"))?;
        fs::write(f.join("dir"), to)?;
        for p in files {
            fs::copy(p, f.join("files").join(p.file_name().context("no name")?)).with_context(|| p.display().to_string())?;
        }
        ev::log(format!("{} firmware files and licences go to {to}", files.len()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(w: &[Want]) -> Vec<String> {
        w.iter().flat_map(|w| w.files.iter().map(|f| s(f, "file").to_string())).collect()
    }

    #[test]
    fn a_pc_gets_the_files_of_its_own_cards() {
        let l = List::ours();
        assert!(wanted(&l, Some(&[(0x8086, 0x15bc), (0x10ec, 0x8168)]), &|_| true).is_empty());
        let w = wanted(&l, Some(&[(0x8086, 0x15bc), (0x8086, 0x2723)]), &|_| true);
        assert_eq!(names(&w), ["iwlwifi-cc-a0-77.ucode"]);
        assert_eq!((s(w[0].licence, "name"), w[0].cards.as_slice()), ("LICENCE.iwlwifi_firmware", &["8086:2723".to_string()][..]));
        assert!(wanted(&l, Some(&[(0x8086, 0x2723)]), &|k| k == "AnathemaE1000").is_empty(), "no Wi-Fi driver, no question");
        let two = wanted(&l, Some(&[(0x14c3, 0x0616), (0x8086, 0x2723)]), &|_| true);
        assert_eq!(two.len(), 2, "two makers, two licences");
        assert_eq!(names(&wanted(&l, Some(&[(0x17cb, 0x1103)]), &|_| true)).len(), 4, "Qualcomm's: image, board data, rules");
        // the person who is asked reads whose server it is
        assert_eq!(official(&l), "gitlab.com");
        // Realtek's RTL8852CE, and its sisters, which no driver of ours takes: nobody is asked about a licence for nothing
        let rtl = wanted(&l, Some(&[(0x10ec, 0xc852)]), &|_| true);
        assert_eq!((names(&rtl), s(rtl[0].licence, "name")), (vec!["rtw8852c_fw-2.bin".to_string()], "LICENCE.rtlwifi_firmware.txt"));
        assert!(wanted(&l, Some(&[(0x10ec, 0x8852), (0x10ec, 0xb852), (0x10ec, 0xb851), (0x10ec, 0x8922)]), &|_| true).is_empty());
        // an unknown PC gets the files of every generation that is on
        let off = |f: &Value| !l.rows("cards").any(|c| c["on"] != false && c["files"].as_array().unwrap().contains(&f["file"]));
        assert_eq!(names(&wanted(&l, None, &|_| true)).len(), l.rows("files").filter(|f| !off(f)).count());
        assert!(wanted(&l, Some(&[(0x10de, 0x2484)]), &|_| true).is_empty(), "a graphics card needs none");
    }

    #[test]
    fn only_a_pc_with_a_wifi_card_gets_the_driver() {
        for id in [(0x8086, 0x2723), (0x14c3, 0x0616), (0x17cb, 0x1103), (0x10ec, 0xc852)] {
            let (on, line) = wifi_driver(Some(&[(0x8086, 0x15bc), id]));
            assert_eq!((on, line), (true, format!("Wi-Fi: card {:04x}:{:04x}, driver included", id.0, id.1)));
        }
        // Ethernet of the same makers, and a Realtek Wi-Fi card that no driver of ours takes
        let without = [(0x8086, 0x15bc), (0x10ec, 0x8168), (0x10ec, 0xb852)];
        assert_eq!(wifi_driver(Some(&without)), (false, "Wi-Fi: no supported card, driver left out".to_string()));
        assert!(wifi_driver(None).0, "an unknown PC keeps it");
    }

    #[test]
    fn the_list_is_whole() {
        let l = List::ours();
        for c in l.rows("cards") {
            for f in c["files"].as_array().unwrap() {
                l.file(f.as_str().unwrap());
            }
        }
        for f in l.rows("files") {
            assert!(l.rows("licences").any(|x| x["name"] == f["licence"]), "{f}");
            assert!(f["size"].as_u64().is_some_and(|n| n > 0) && s(f, "sha256").len() == 64 && !s(f, "file").contains('/'), "{f}");
        }
        for x in l.rows("licences") {
            assert!(l.dir(x).starts_with("/private/var/db/"), "on the Data volume, root's");
        }
    }

    /// Nothing gets onto the volume without the accepted licence, and nothing with a wrong byte.
    #[test]
    fn only_accepted_and_whole_files_reach_the_volume() {
        let cache = std::env::temp_dir().join(format!("anathema-fw-{}", std::process::id()));
        let d = dir(&cache);
        fs::create_dir_all(&d).unwrap();
        let l = List::ours();
        let licence = l.rows("licences").next().unwrap();
        fs::write(d.join("iwlwifi-cc-a0-77.ucode"), b"not Intel's file").unwrap();
        assert!(ready(&l, &d).is_empty(), "no licence accepted");
        fs::write(accepted_mark(&d, licence), "").unwrap();
        assert!(ready(&l, &d).is_empty(), "the file is not the pinned one");
        payload(&cache.join("pay"), &cache).unwrap();
        assert!(!cache.join("pay/firmware").exists());
        fs::remove_dir_all(&cache).unwrap();
    }

    /// A server of our own: every path answers with "bytes of PATH" ("bad.bin" with other bytes). -> sources, asked
    fn server() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Write};
        use std::sync::{Arc, Mutex};
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = server.local_addr().unwrap();
        let asked = Arc::new(Mutex::new(Vec::<String>::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for c in server.incoming().flatten() {
                let mut r = BufReader::new(c.try_clone().unwrap());
                let (mut first, mut line) = (String::new(), String::new());
                r.read_line(&mut first).unwrap();
                while r.read_line(&mut line).unwrap() > 2 {
                    line.clear();
                }
                let path = first.split(' ').nth(1).unwrap_or("/").trim_start_matches('/').to_string();
                // "bad.bin" comes with other bytes than its name's hash says
                let body = if path == "bad.bin" { "tampered".to_string() } else { format!("bytes of {path}") };
                log.lock().unwrap().push(path);
                let _ = write!(&c, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        (format!("http://{at}/%s"), asked)
    }

    fn sha(p: &str) -> String {
        hash::sha256(format!("bytes of {p}").as_bytes())
    }

    fn file(name: &str, path: &str, licence: &str) -> Value {
        json!({"file": name, "path": path, "size": format!("bytes of {path}").len(), "sha256": sha(path), "licence": licence})
    }

    fn fresh(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("anathema-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn accepting<'a>(accepted: &'a [&'a str]) -> Given<'a> {
        Given { accepted, ..Default::default() }
    }

    /// Two makers' files from a server of our own: only the accepted licence's come, and a changed file is not taken.
    #[test]
    fn fetches_only_under_an_accepted_licence_and_only_the_pinned_bytes() {
        let (source, asked) = server();
        let plain = |p: &str, l: &str| file(p, p, l);
        let l = List(json!({
            "dir": "/private/var/x", "sources": [source],
            "licences": [{"name": "A", "path": "a.txt", "sha256": sha("a.txt")}, {"name": "B", "path": "b.txt", "sha256": sha("b.txt")}],
            "files": [plain("one.bin", "A"), plain("two.bin", "B"), plain("bad.bin", "B")],
            "cards": [{"kexts": ["K"], "pci": ["8086:0001"], "files": ["one.bin"]}, {"kexts": ["K"], "pci": ["17cb:0002"], "files": ["two.bin"]}, {"kexts": ["K"], "pci": ["17cb:0003"], "files": ["bad.bin"]}],
        }));
        let d = fresh("fwget");
        let pc = [(0x8086, 1), (0x17cb, 2)];
        let bins = || asked.lock().unwrap().iter().filter(|p| p.ends_with(".bin")).cloned().collect::<Vec<_>>();
        // the texts only
        assert_eq!(fetch(&l, &d, Some(&pc), &|_| true, &accepting(&[])).unwrap(), 3);
        assert!(bins().is_empty() && ready(&l, &d).is_empty(), "{:?}", bins());
        assert_eq!(fetch(&l, &d, Some(&pc), &|_| true, &accepting(&[&sha("a.txt")])).unwrap(), 3, "one of two");
        assert_eq!(bins(), ["one.bin"]);
        assert_eq!(ready(&l, &d), [("/private/var/x".to_string(), vec![d.join("one.bin"), d.join("A")])]);
        assert_eq!(fetch(&l, &d, Some(&pc), &|_| true, &accepting(&[&sha("a.txt"), &sha("b.txt")])).unwrap(), 0);
        assert_eq!(bins(), ["one.bin", "two.bin"], "what is there already is not fetched again");
        assert_eq!(ready(&l, &d)[0].1.len(), 4);
        assert!(fetch(&l, &d, Some(&[(0x17cb, 3)]), &|_| true, &accepting(&[&sha("b.txt")])).is_err(), "the wrong bytes");
        assert!(!d.join("bad.bin").exists());
        fs::remove_dir_all(&d).unwrap();
    }

    /// Two makers, one with a notice, and a folder that has their files under the names of CACHE/firmware.
    fn shipped_list(source: &str) -> List {
        List(json!({
            "dir": "/private/var/x", "sources": [source],
            "licences": [{"name": "A", "path": "a.txt", "sha256": sha("a.txt"), "notices": [{"path": "chip/Notice.txt", "sha256": sha("chip/Notice.txt")}]},
                         {"name": "B", "path": "b.txt", "sha256": sha("b.txt")}],
            "files": [file("one.bin", "chip/one.bin", "A"), file("two.bin", "two.bin", "B")],
            "cards": [{"kexts": ["K"], "pci": ["8086:0001"], "files": ["one.bin"]}, {"kexts": ["K"], "pci": ["17cb:0002"], "files": ["two.bin"]}],
        }))
    }

    const SHIPPED: [(&str, &str); 5] = [("A", "a.txt"), ("chip-Notice.txt", "chip/Notice.txt"), ("one.bin", "chip/one.bin"), ("B", "b.txt"), ("two.bin", "two.bin")];

    fn folder(name: &str) -> PathBuf {
        let d = fresh(name);
        for (flat, path) in SHIPPED {
            fs::write(d.join(flat), format!("bytes of {path}")).unwrap();
        }
        d
    }

    const BOTH: [(u16, u16); 2] = [(0x8086, 1), (0x17cb, 2)];

    fn names_of(ready: &[(String, Vec<PathBuf>)]) -> Vec<String> {
        let mut n: Vec<String> = ready.iter().flat_map(|(_, f)| f).map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        n.sort();
        n
    }

    #[test]
    fn a_folder_gives_the_right_files_and_the_network_the_rest() {
        let (source, asked) = server();
        let l = shipped_list(&source);
        let from = folder("fwfrom");
        // one file is wrong and one is missing
        fs::write(from.join("one.bin"), b"damaged").unwrap();
        fs::remove_file(from.join("two.bin")).unwrap();
        let d = fresh("fwfrom-cache");
        let all = [sha("a.txt"), sha("b.txt")];
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        let give = Given { accepted: &all, from: Some(&from), shipped: false };
        assert_eq!(fetch(&l, &d, Some(&BOTH), &|_| true, &give).unwrap(), 0);
        let mut got = asked.lock().unwrap().clone();
        got.sort();
        assert_eq!(got, ["chip/one.bin", "two.bin"]);
        assert_eq!(names_of(&ready(&l, &d)), ["A", "B", "chip-Notice.txt", "one.bin", "two.bin"]);
        fs::remove_dir_all(&from).unwrap();
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_whole_folder_needs_no_question_and_no_network() {
        let (source, asked) = server();
        let l = shipped_list(&source);
        let from = folder("fwship");
        let d = fresh("fwship-cache");
        let give = Given { accepted: &[], from: Some(&from), shipped: true };
        assert_eq!(fetch(&l, &d, Some(&BOTH), &|_| true, &give).unwrap(), 0);
        assert!(asked.lock().unwrap().is_empty(), "{:?}", asked.lock().unwrap());
        assert_eq!(names_of(&ready(&l, &d)), ["A", "B", "chip-Notice.txt", "one.bin", "two.bin"]);
        assert!(accepted_mark(&d, l.rows("licences").next().unwrap()).is_file());
        // without the switch the folder accepts nothing
        let e = fresh("fwship-none");
        assert_eq!(fetch(&l, &e, Some(&BOTH), &|_| true, &Given { from: Some(&from), ..Default::default() }).unwrap(), 3);
        assert!(ready(&l, &e).is_empty());
        for x in [from, d, e] {
            fs::remove_dir_all(x).unwrap();
        }
    }

    /// A maker whose notice or file is missing or damaged in the folder is not accepted by it; the other one is.
    #[test]
    fn an_incomplete_or_damaged_folder_accepts_only_what_is_whole() {
        for (case, broken) in [("notice", "chip-Notice.txt"), ("file", "one.bin"), ("licence", "A")] {
            for damaged in [false, true] {
                let (source, asked) = server();
                let l = shipped_list(&source);
                let from = folder(&format!("fwpart-{case}-{damaged}"));
                match damaged {
                    true => fs::write(from.join(broken), b"damaged").unwrap(),
                    false => fs::remove_file(from.join(broken)).unwrap(),
                }
                let d = fresh(&format!("fwpart-{case}-{damaged}-cache"));
                let give = Given { accepted: &[], from: Some(&from), shipped: true };
                assert_eq!(fetch(&l, &d, Some(&BOTH), &|_| true, &give).unwrap(), 3, "{case} {damaged}");
                assert_eq!(names_of(&ready(&l, &d)), ["B", "two.bin"], "{case} {damaged}");
                // only the licence's text may be asked for, to show it
                assert!(asked.lock().unwrap().iter().all(|p| p == "a.txt"), "{:?}", asked.lock().unwrap());
                fs::remove_dir_all(&from).unwrap();
                fs::remove_dir_all(&d).unwrap();
            }
        }
    }

    /// One maker's file can't be had: the next maker's are taken all the same, and the failure is said at the end.
    #[test]
    fn a_maker_that_cannot_be_fetched_does_not_stop_the_next() {
        let (source, _) = server();
        let mut l = shipped_list(&source);
        // A's server has other bytes, and neither maker is whole without the network
        l.0["files"][0] = file("bad.bin", "bad.bin", "A");
        l.0["cards"][0]["files"] = json!(["bad.bin"]);
        let d = fresh("fwgone-cache");
        let all = [sha("a.txt"), sha("b.txt")];
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        assert!(fetch(&l, &d, Some(&BOTH), &|_| true, &accepting(&all)).is_err());
        assert_eq!(fs::read(d.join("two.bin")).unwrap(), b"bytes of two.bin");
        assert!(!d.join("bad.bin").exists());
        fs::remove_dir_all(&d).unwrap();
    }
}
