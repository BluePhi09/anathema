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

/// 128 points at scale 1, with the margin around it: the one picture the Dock and Finder's icon view take at scale 1 for
/// everything from 33 to 128 points. Minimum and size, scale, look.
const QUESTION: [u8; 44] = [
    0, 0, 0, 0, 0, 0x80, 0x40, 0x40, 0, 0, 0, 0, 0, 0, 0x60, 0x40, 0, 0, 0, 0, 0, 0, 0x60, 0x40, 1, 0, 0, 0, //
    0xD2, 0xEB, 0x4B, 0x7A, 0x14, 0x17, 0x3A, 0x4A, 0xA4, 0xE0, 0xA6, 0x8C, 0x5E, 0xE0, 0x18, 0xEC,
];
/// The coarser look, the same in every entry of this kind.
const COARSE: [u8; 20] = [0x01, 0xB1, 0xF4, 0x0B, 0xA3, 0x44, 0xEB, 0x39, 0x4D, 0x9A, 0x78, 0xD2, 0x44, 0x3C, 0x88, 0xF0, 0xED, 0, 0, 0];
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

/// A complete index: for each name the picture (128 points, scale 1) it has. The first of two equal names stays.
pub fn write(entries: &[(Id, Id)]) -> Vec<u8> {
    let base = HEADER + CAPACITY * 8;
    let mut b = vec![0u8; (HEADER + CAPACITY * 44 + CAPACITY * ROOM).next_multiple_of(4096)];
    let mut last = std::collections::HashMap::new();
    let mut names = std::collections::HashSet::new();
    let mut at = base;
    for (name, picture) in entries {
        if at + ENTRY > b.len() || !names.insert(name) {
            continue;
        }
        let reference = (((ENTRY as u64) << 32) | (at - base) as u64).to_le_bytes();
        let e = [&reference[..], name, &[0; 8], &[1, 0, 0, 0], name, &QUESTION, picture, &[0; 16], &[0xFF; 8], &RECORDS, &COARSE].concat();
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

/// The picture filed under a name, found the way macOS looks for it.
#[cfg(test)]
pub fn find(b: &[u8], name: &Id) -> Option<Id> {
    let get = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as usize;
    let mut at = HEADER + place(name) * 8;
    while get(at + 4) != 0 {
        let e = HEADER + CAPACITY * 8 + get(at);
        if b[e + 36..e + 52] == *name {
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

    /// Every name is found again, also several in one place of the table; the file is as large as macOS's own new one.
    #[test]
    fn an_index_answers() {
        let id = |n: u64| -> Id { [n.to_le_bytes(), [0; 8]].concat().try_into().unwrap() };
        let all: Vec<(Id, Id)> = [1, 4001, 8001, 7, 2, 12001].iter().map(|&n| (id(n), [n as u8; 16])).collect();
        let b = write(&[&all[..], &[(id(7), [99; 16])]].concat());
        assert_eq!((b.len(), b[8]), (720896, 6));
        for (n, p) in &all {
            assert_eq!(find(&b, n), Some(*p));
        }
        assert_eq!(find(&b, &id(16001)), None);
        // more than fit are left out, never written past the end
        let many: Vec<(Id, Id)> = (0..5000).map(|n| (id(n), [1; 16])).collect();
        assert_eq!(write(&many).len(), 720896);
        pictures(&write(&many)).unwrap();
    }

    /// Every number that could lead a program past the end, or round in circles, is refused.
    #[test]
    fn a_damaged_index_is_refused() {
        let id = |n: u64| -> Id { [n.to_le_bytes(), [0; 8]].concat().try_into().unwrap() };
        let b = write(&[(id(1), [1; 16]), (id(4001), [2; 16]), (id(2), [1; 16])]);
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
