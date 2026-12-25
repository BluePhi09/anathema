//! macOS's index of finished icon pictures (`store.index`, one for each account), as macOS 27.3 writes it, and the names
//! it files an app's icon under.
//!
//! Layout, little-endian: header (20 bytes), table (8 bytes a place), entries (172 bytes each).

use anyhow::{ensure, Context, Result};
use sha2::{Digest, Sha256};
use std::fmt::Write;

pub type Id = [u8; 16];

const VERSION: u32 = 11;
const HEADER: usize = 20;
const ENTRY: usize = 172;
/// Places in a new file's table, and room for entries a place, as the icon service itself starts.
const CAPACITY: usize = 4000;
const ROOM: usize = 136;
/// Seconds from 1970 to 2001, where macOS's dates begin.
const EPOCH_2001: i64 = 978_307_200;

/// What a program asks for: the picture it wants, and which other sizes the answer will do for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Question {
    /// points
    pub size: u16,
    /// 1 or 2 pixels a point
    pub scale: u8,
    pub dark: bool,
    /// with the empty margin around the square
    pub margin: bool,
    /// the smallest and the largest size, in points, one picture serves
    pub from: u16,
    to: f64,
}

/// Points and the smallest size served by it, as macOS steps them. secinitd asks for each at both scales in both looks.
const STEPS: [(u16, u16); 7] = [(16, 0), (18, 17), (24, 19), (32, 25), (128, 33), (256, 129), (512, 257)];
/// The look, light and dark, at scale 1 and 2: the usual style with the margin around it.
const LOOKS: [[Id; 2]; 2] = [
    [0xD2EB4B7A_1417_3A4A_A4E0_A68C5EE018EC_u128.to_be_bytes(), 0x0E9F1465_D40D_34F0_9E65_ACE20C6F10F7_u128.to_be_bytes()],
    [0x658A1966_93E7_3384_B205_9C02FC2329D4_u128.to_be_bytes(), 0x153442CF_E122_388E_8184_D109DEE67BBE_u128.to_be_bytes()],
];
/// Without the margin, light, at scale 2: the look and the coarser look. The only ones of this kind anybody was seen to ask for.
const BARE: [Id; 2] = [0x018AB341_F65A_3DAE_A934_10CDAC48C8CB_u128.to_be_bytes(), 0x8A1934F2_0BED_395D_A913_B9FA07CE69FB_u128.to_be_bytes()];
/// The coarser look, light and dark alike, at scale 1 and 2.
const COARSE: [Id; 2] = [0xB1F40BA3_44EB_394D_9A78_D2443C88F0ED_u128.to_be_bytes(), 0x46160FAA_75DD_3348_A1E1_81ACF55A94EF_u128.to_be_bytes()];

impl Question {
    /// The 28 pictures secinitd wants of an app whose data folder it makes.
    pub fn all() -> Vec<Question> {
        let mut q = vec![];
        for (size, from) in STEPS {
            for scale in [1, 2] {
                // nothing is finer than the last step
                let to = if size == 512 && scale == 2 { f64::MAX } else { size as f64 };
                q.extend([false, true].map(|dark| Question { size, scale, dark, margin: true, from, to }));
            }
        }
        q
    }
    /// What a first login wants of an app it shows: from 33 points on the Dock, the Apps window and Finder's icons all take
    /// the 128 points of the screen's scale, and Screen Time's agent takes 32 points without the margin of every app.
    pub fn shown() -> [Question; 3] {
        let q = Question { size: 128, scale: 1, dark: false, margin: true, from: 33, to: 128.0 };
        [q, Question { scale: 2, ..q }, Question { size: 32, scale: 2, margin: false, from: 25, to: 32.0, ..q }]
    }
    pub fn pixels(&self) -> usize {
        self.size as usize * self.scale as usize
    }
    /// The question as it stands in the index.
    pub fn bytes(&self) -> [u8; 44] {
        let (from, to, size) = (f64::from(self.from).to_le_bytes(), self.to.to_le_bytes(), f64::from(self.size).to_le_bytes());
        let look = if self.margin { &LOOKS[self.scale as usize - 1][self.dark as usize] } else { &BARE[0] };
        [&from[..], &to, &size, &u32::from(self.scale).to_le_bytes(), look].concat().try_into().unwrap()
    }
    fn coarse(&self) -> [u8; 20] {
        let look = if self.margin { &COARSE[self.scale as usize - 1] } else { &BARE[1] };
        [&[1], &look[..], &[0; 3]].concat().try_into().unwrap()
    }
}

/// The picture for a question about a name.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: Id,
    pub question: Question,
    pub picture: Id,
}

/// The mark macOS gives icons that don't depend on its database of apps, which doesn't exist yet. A changed app is still
/// noticed: its date is part of its name.
const RECORDS: Id = [0x04, 0xB3, 0x70, 0xB7, 0x95, 0x73, 0x30, 0x78, 0xA4, 0x9C, 0x8A, 0xB0, 0xC5, 0xBE, 0xF2, 0x65];

/// A name-based UUID: SHA-256 folded to 16 bytes, with the marks of version 3. Picture files are called by that of their
/// whole content.
pub fn uuid(bytes: &[u8]) -> Id {
    let h = Sha256::digest(bytes);
    let mut u: Id = std::array::from_fn(|i| h[i] ^ h[i + 16]);
    u[6] = u[6] & 0x0F | 0x30;
    u[8] = u[8] & 0x3F | 0x80;
    u
}

/// The name of a bundle asked for by URL, whose folder was last changed at `ns` (Unix time).
pub fn by_url(url: &str, ns: u64) -> Id {
    let date = ((ns / 1_000_000_000) as i64 - EPOCH_2001) as f64 + (ns % 1_000_000_000) as f64 * 1e-9;
    let (a, b) = (uuid(url.as_bytes()), uuid(&date.to_le_bytes()));
    std::array::from_fn(|i| a[i] ^ b[i])
}

/// `file://` and the path. None for a path with a character whose escaping we haven't seen macOS do.
pub fn file_url(path: &str) -> Option<String> {
    let mut s = String::from("file://");
    for c in path.bytes() {
        match c {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'.' | b'-' | b'_' => s.push(c as char),
            b' ' => s.push_str("%20"),
            _ => return None,
        }
    }
    path.starts_with('/').then_some(s)
}

/// `7DD939DA-3C30-...`, as picture files are called.
pub fn text(id: &Id) -> String {
    let mut s = String::new();
    for (i, b) in id.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            s.push('-');
        }
        let _ = write!(s, "{b:02X}");
    }
    s
}

fn place(id: &Id) -> usize {
    let half = |r: std::ops::Range<usize>| u64::from_le_bytes(id[r].try_into().unwrap());
    ((half(0..8) ^ half(8..16)) % CAPACITY as u64) as usize
}

/// A complete index. The first of two answers to the same question stays.
pub fn write(entries: &[Entry]) -> Vec<u8> {
    let base = HEADER + CAPACITY * 8;
    let mut b = vec![0u8; (HEADER + CAPACITY * 44 + CAPACITY * ROOM).next_multiple_of(4096)];
    let mut last = std::collections::HashMap::new();
    let mut asked = std::collections::HashSet::new();
    let mut at = base;
    for Entry { name, question, picture } in entries {
        // a table has room for as many entries as places, macOS makes a larger one then
        if at + ENTRY > b.len() || asked.len() + 1 >= CAPACITY || !asked.insert((name, question.bytes())) {
            continue;
        }
        let reference = (((ENTRY as u64) << 32) | (at - base) as u64).to_le_bytes();
        let e = [&reference[..], name, &[0; 8], &[1, 0, 0, 0], name, &question.bytes(), picture, &[0; 16], &[0xFF; 8], &RECORDS, &question.coarse()].concat();
        b[at..at + ENTRY].copy_from_slice(&e);
        // the table points at the first entry of a place, each entry at the next one of the same place
        let slot = place(name);
        let from = last.insert(slot, at).map_or(HEADER + slot * 8, |e: usize| e + 24);
        b[from..from + 8].copy_from_slice(&reference);
        at += ENTRY;
    }
    b[0..4].copy_from_slice(&VERSION.to_le_bytes());
    b[4] = 1; // in use, not replaced
    for (o, v) in [(8, (at - base) / ENTRY), (12, CAPACITY), (16, at - base)] {
        b[o..o + 4].copy_from_slice(&(v as u32).to_le_bytes());
    }
    b
}

/// The pictures an index leads to, once every number in it has been held against the file's real size: macOS's programs
/// map the file and trust those numbers.
pub fn pictures(b: &[u8]) -> Result<std::collections::BTreeSet<Id>> {
    let get = |o: usize| b.get(o..o + 4).map(|v| u32::from_le_bytes(v.try_into().unwrap()) as usize).context("the index is cut off");
    let (count, capacity, used) = (get(8)?, get(12)?, get(16)?);
    ensure!(get(0)? == VERSION as usize && get(4)? == 1 && capacity == CAPACITY, "the index has another head");
    let base = HEADER + CAPACITY * 8;
    ensure!(used == count * ENTRY && base + used <= b.len(), "the index is larger than its file");
    let (mut seen, mut found) = (std::collections::HashSet::new(), std::collections::BTreeSet::new());
    for slot in 0..CAPACITY {
        let mut from = HEADER + slot * 8;
        while get(from + 4)? != 0 {
            let (at, length) = (get(from)?, get(from + 4)?);
            ensure!(length == ENTRY && at % ENTRY == 0 && at + ENTRY <= used && seen.insert(at), "a wrong reference in the index");
            let e = &b[base + at..base + at + ENTRY];
            let name: Id = e[8..24].try_into().unwrap();
            ensure!(e[..8] == b[from..from + 8] && e[36..52] == name && place(&name) == slot, "a wrong entry in the index");
            found.insert(e[96..112].try_into().unwrap());
            from = base + at + 24;
        }
    }
    ensure!(seen.len() == count && count > 0, "the index says {count} entries and has {}", seen.len());
    Ok(found)
}

/// The picture that answers a question, found the way macOS looks for it.
#[cfg(test)]
pub fn find(b: &[u8], name: &Id, question: &Question) -> Option<Id> {
    let get = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as usize;
    let mut at = HEADER + place(name) * 8;
    while get(at + 4) != 0 {
        let e = HEADER + CAPACITY * 8 + get(at);
        if b[e + 36..e + 52] == *name && b[e + 52..e + 96] == question.bytes() {
            return Some(b[e + 96..e + 112].try_into().unwrap());
        }
        at = e + 24;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    const DATE: u64 = 1_796_594_400_000_000_000;

    /// Values the icon service of macOS 27.3 gave for Mail.
    #[test]
    fn names_as_macos_gives_them() {
        let id = |u: &str| by_url(u, DATE);
        assert_eq!(text(&id("file:///System/Applications/Mail.app/")), "7DD939DA-3C30-02AC-0C7B-58810A349C71");
        assert_eq!(text(&id("file:///System/Applications/Mail.app")), "74093C90-5132-0ACB-2A1A-4FC12E7F8CEE");
        assert_eq!(text(&id("file:///.file/id=6571367.390008/")), "9F82BDCE-C515-08E9-0FA8-219EC5B1774C");
        assert_eq!(["", "/"].map(|e| place(&id(&format!("file:///System/Applications/Mail.app{e}")))), [2974, 3825]);
        assert_ne!(by_url("file:///a", DATE), by_url("file:///a", DATE + 1_000_000));
        assert_eq!(file_url("/System/Applications/App Store.app/").unwrap(), "file:///System/Applications/App%20Store.app/");
        assert_eq!((file_url("/Applications/B\u{fc}cher.app"), file_url("relative.app")), (None, None));
    }

    fn id(n: u64) -> Id {
        [n.to_le_bytes(), [0; 8]].concat().try_into().unwrap()
    }
    fn entry(n: u64, picture: u8) -> Entry {
        Entry { name: id(n), question: Question::shown()[0], picture: [picture; 16] }
    }

    /// Every name is found again, also several in one place of the table; the file is as large as macOS's own new one.
    #[test]
    fn an_index_answers() {
        let all: Vec<Entry> = [1, 4001, 8001, 7, 2, 12001].iter().map(|&n| entry(n, n as u8)).collect();
        let b = write(&[&all[..], &[entry(7, 99)]].concat());
        assert_eq!((b.len(), b[8]), (720896, 6));
        for e in &all {
            assert_eq!(find(&b, &e.name, &e.question), Some(e.picture));
        }
        assert_eq!(find(&b, &id(16001), &Question::shown()[0]), None);
        // more than fit are left out, never written past the end, and never as many as the table has places
        let many: Vec<Entry> = (0..5000).map(|n| entry(n, 1)).collect();
        assert_eq!(write(&many).len(), 720896);
        pictures(&write(&many)).unwrap();
    }

    /// What secinitd asks for, as it stands in an index macOS 27.3 wrote.
    #[test]
    fn questions_as_macos_writes_them() {
        let all = Question::all();
        let hex = |b: &[u8]| b.iter().map(|v| format!("{v:02x}")).collect::<String>();
        let get = |size, scale, dark| all.iter().find(|q| (q.size, q.scale, q.dark) == (size, scale, dark)).unwrap();
        assert_eq!(all.len(), 28);
        assert_eq!(hex(&get(16, 1, true).bytes()), "000000000000000000000000000030400000000000003040010000000e9f1465d40d34f09e65ace20c6f10f7");
        assert_eq!(hex(&get(24, 1, false).bytes()), "00000000000033400000000000003840000000000000384001000000d2eb4b7a14173a4aa4e0a68c5ee018ec");
        assert_eq!(hex(&get(256, 2, true).bytes()), "00000000002060400000000000007040000000000000704002000000153442cfe122388e8184d109dee67bbe");
        assert_eq!(hex(&get(512, 2, false).bytes()), "0000000000107040ffffffffffffef7f000000000000804002000000658a196693e73384b2059c02fc2329d4");
        assert_eq!(hex(&get(512, 2, false).coarse()), "0146160faa75dd3348a1e181acf55a94ef000000");
        assert_eq!(hex(&get(128, 1, true).coarse()), "01b1f40ba344eb394d9a78d2443c88f0ed000000");
        // and what the Dock and Screen Time's agent asked for at a first login; the wide screen's is the one secinitd wants too
        let [dock, dock2, list] = Question::shown();
        assert_eq!((dock, dock2), (*get(128, 1, false), *get(128, 2, false)));
        assert_eq!(hex(&list.bytes()), "00000000000039400000000000004040000000000000404002000000018ab341f65a3daea93410cdac48c8cb");
        assert_eq!(hex(&list.coarse()), "018a1934f20bed395da913b9fa07ce69fb000000");
        // one name, 28 answers, all in one place of the table
        let entries: Vec<Entry> = all.iter().enumerate().map(|(i, q)| Entry { name: id(5), question: *q, picture: [i as u8; 16] }).collect();
        let b = write(&entries);
        assert!(entries.iter().all(|e| find(&b, &e.name, &e.question) == Some(e.picture)));
        assert_eq!(pictures(&b).unwrap().len(), 28);
    }

    /// Every number that could lead a program past the end, or round in circles, is refused.
    #[test]
    fn a_damaged_index_is_refused() {
        let b = write(&[entry(1, 1), entry(4001, 2), entry(2, 1)]);
        assert_eq!(pictures(&b).unwrap().into_iter().collect::<Vec<_>>(), [[1; 16], [2; 16]]);
        let base = HEADER + CAPACITY * 8;
        for o in [0, 4, 8, 12, 13, 16, HEADER + 8, HEADER + 12, base, base + 4, base + 8, base + 24, base + 28, base + 36] {
            let mut x = b.clone();
            x[o] ^= 0x40;
            assert!(pictures(&x).is_err(), "byte {o}");
        }
        assert!(pictures(&b[..base + 2 * ENTRY]).is_err() && pictures(&b[..10]).is_err());
        assert!(pictures(&write(&[])).is_err());
    }
}
