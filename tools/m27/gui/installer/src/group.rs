//! Drives that are only a part of something: a member of a RAID of the PC's firmware, of Linux, Windows or ZFS, one half
//! of a cache, one piece of a volume that goes on elsewhere. Such a drive looks like any other, or like one with nothing
//! known on it, and erasing it destroys what is on the others too. It is never a target. Read-only; the places and
//! signatures are those of util-linux (libblkid, superblocks/) and of the formats themselves.
//!
//! Volumes that can be on one drive alone (LVM, ZFS, Btrfs, APFS) only count when they say that there is more of them, or
//! when what they say can't be read.

use std::fs::File;
use std::os::unix::fs::FileExt;

/// A partition's type in the table that makes it a piece of a group: Linux RAID, Storage Spaces, and the two of a Windows
/// dynamic disk.
const TYPES: [&str; 4] = ["A19D880F-05FC-4D3B-A006-743F0F84911E", "E75CAF8F-F680-4CEE-AFA3-B001E56EFC2D", "5808C8AA-7E8F-42E0-85D2-E1E90434CFB3", "AF9B60A0-1431-4F62-BC68-3311714A69AD"];

struct Range<'a> {
    f: &'a File,
    start: u64,
    size: u64,
}

impl Range<'_> {
    fn read(&self, at: u64, len: usize) -> Option<Vec<u8>> {
        if at.checked_add(len as u64)? > self.size {
            return None;
        }
        let mut b = vec![0; len];
        self.f.read_exact_at(&mut b, self.start.checked_add(at)?).ok()?;
        Some(b)
    }
    fn has(&self, at: u64, bytes: &[u8]) -> bool {
        self.read(at, bytes.len()).is_some_and(|b| b == bytes)
    }
    fn near_end(&self, sectors: u64, len: usize) -> Option<Vec<u8>> {
        self.read((self.size / 512).checked_sub(sectors)? * 512, len)
    }
    /// `has`, `sectors` of 512 bytes before the end.
    fn has_near_end(&self, sectors: u64, at: u64, bytes: &[u8]) -> bool {
        self.size / 512 >= sectors && self.has((self.size / 512 - sectors) * 512 + at, bytes)
    }
}

fn le(b: &[u8], at: usize, n: usize) -> Option<u64> {
    b.get(at..at + n).map(|x| x.iter().rev().fold(0, |v, &y| v << 8 | y as u64))
}

/// What the PC's firmware (or its Windows driver) writes near the end of each member.
fn firmware_raid(r: &Range) -> bool {
    // Intel RST and VROC, Optane caching included. A drive with 4096-byte sectors has it at its own second to last one
    r.has_near_end(2, 0, b"Intel Raid ISM Cfg Sig.") || r.has_near_end(16, 0, b"Intel Raid ISM Cfg Sig.")
        // AMD RAIDXpert2 (RAIDCore), on every drive it has set up: not near the end but at sector 0x5000, with version 3.0
        // (documented by the libblkid prober of github.com/exeroom536/mdadm-amd; not tried on such a PC)
        || r.has(0x5000 * 512 + 8, b"RAIDCore") && r.has(0x5000 * 512 + 0x2C, &0x3_0000u32.to_le_bytes())
        // the industry's common format (DDF), in the last sector of 512 or 4096 bytes and in either byte order (FreeBSD, md_ddf.c),
        // and where Adaptec puts it
        || [1, 8].iter().any(|&s| r.has_near_end(s, 0, &[0xDE, 0x11, 0xDE, 0x11]) || r.has_near_end(s, 0, &[0x11, 0xDE, 0x11, 0xDE])) || r.has_near_end(257, 0, &[0xDE, 0x11, 0xDE, 0x11])
        // Promise, which AMD's older chipsets use
        || [63, 255, 256, 16, 399, 591, 675, 735, 911, 974, 991, 951, 3087].iter().any(|&s| r.has_near_end(s, 0, b"Promise Technology, Inc."))
        || r.has_near_end(2, 0, b"NVIDIA  ")
        // LSI MegaRAID
        || r.has_near_end(1, 0, b"$XIDE$")
        // Adaptec HostRAID, at byte 256 (at byte 0 nobody writes it, but the guard up to 1.1.0 has it there, see the test)
        || r.has_near_end(1, 256, b"DPTM") || r.has_near_end(1, 0, b"DPTM")
        || silicon_image(r) || via(r)
        || r.has_near_end(1, 0, b"JM") && r.has_near_end(1, 3, &[0])
        // HighPoint
        || [0x5a7816f3u32, 0x5a7816fd].iter().any(|m| r.has_near_end(11, 0, &m.to_le_bytes()) || r.has(9 * 512 + 32, &m.to_le_bytes()))
        || r.has(9 * 512 + 32, &0x5a7816f0u32.to_le_bytes())
}

/// Silicon Image writes no name in the last sector: the maker's PCI number and the format's version (FreeBSD, md_sii.c), or the
/// number that blkid goes by. Either is short, so the format's own sum has to be right too: 160 words of 16 bits add up to 0.
fn silicon_image(r: &Range) -> bool {
    let Some(b) = r.near_end(1, 320) else { return false };
    (b[96..100] == [0, 0, 0, 0x2f] || b[262..264] == [0x95, 0x10] && b[266..268] == [2, 0]) && b.chunks_exact(2).fold(0u16, |s, w| s.wrapping_add(u16::from_le_bytes([w[0], w[1]]))) == 0
}

/// VIA has two bytes in the last sector, which many a sector has, and in byte 50 the sum of those before it.
fn via(r: &Range) -> bool {
    r.near_end(1, 51).is_some_and(|b| b[..2] == [0x55, 0xAA] && b[..50].iter().fold(0u8, |s, &x| s.wrapping_add(x)) == b[50])
}

/// Linux' own RAID (mdraid): the four places its superblock can be in.
fn md(r: &Range) -> bool {
    const MAGIC: u32 = 0xa92b_4efc;
    let sectors = r.size / 512;
    let old = (r.size & !0xFFFF).checked_sub(0x10000);
    [Some(0), Some(4096), sectors.checked_sub(16).map(|s| (s & !7) * 512), old].into_iter().flatten().any(|at| r.has(at, &MAGIC.to_le_bytes()) || r.has(at, &MAGIC.to_be_bytes()))
}

/// An LVM volume whose group has more than this one piece. Its description is text, on every piece.
fn lvm(r: &Range) -> bool {
    let Some(label) = (0..4).find_map(|s| r.read(s * 512, 512).filter(|b| &b[..8] == b"LABELONE")) else { return false };
    let alone = || -> Option<bool> {
        let mut at = le(&label, 20, 4)? as usize + 40; // behind the piece's own id and its size
        // the list of data areas, then the list of areas with the description, each ended by an empty one
        for list in 0..2 {
            loop {
                let (from, len) = (le(&label, at, 8)?, le(&label, at + 8, 8)?);
                at += 16;
                if from == 0 {
                    break;
                }
                if list == 1 && len > 0 {
                    let head = r.read(from, 512)?;
                    let (text, size) = (le(&head, 40, 8)?, le(&head, 48, 8)?);
                    if text == 0 {
                        return Some(true); // in no group yet
                    }
                    // the area is a ring: a description over its end isn't put together here
                    if size > 4 << 20 || text > len || size > len - text {
                        return None;
                    }
                    let b = r.read(from.checked_add(text)?, size as usize)?;
                    let s = String::from_utf8_lossy(&b);
                    let from = s.find("physical_volumes {")?;
                    // each piece has its size in there, once
                    return Some(s[from..].split("logical_volumes {").next()?.matches("pe_count =").count() == 1);
                }
            }
        }
        None
    };
    alone() != Some(true)
}

/// A ZFS pool made of more than this one piece.
fn zfs(r: &Range) -> bool {
    let Some(label) = r.read(0, 256 * 1024) else { return false };
    // a label has 128 places for its newest block, from 128 KiB on, each with this number in one byte order or the other
    let magic = 0x00ba_b10cu64;
    if !label[128 * 1024..].chunks_exact(1024).any(|b| b[..8] == magic.to_le_bytes() || b[..8] == magic.to_be_bytes()) {
        return false;
    }
    let list = &label[16 * 1024..128 * 1024];
    let find = |name: &[u8]| list.windows(name.len()).position(|w| w == name);
    // name, padded to 4 bytes, then type and count, 4 bytes each, then the number, big end first
    let children = find(b"vdev_children").and_then(|at| list.get(at + 16 + 8..at + 16 + 16)).map(|b| b.iter().fold(0u64, |v, &x| v << 8 | x as u64));
    let parts = [&b"mirror"[..], b"raidz", b"draid", b"replacing", b"spare"].iter().any(|n| find(n).is_some());
    children != Some(1) || parts
}

/// Whether what begins at `start` of `f` and is `size` bytes long is a piece of something that goes on elsewhere.
fn piece(r: &Range) -> bool {
    if md(r) || lvm(r) || zfs(r) {
        return true;
    }
    // bcache (a slow and a fast drive as one), and bcachefs, which can be on many
    if r.has(4096 + 24, &[0xc6, 0x85, 0x73, 0xf6, 0x4e, 0x1a, 0x45, 0xca, 0x82, 0x65, 0xf5, 0x7f, 0x48, 0xba, 0x6d, 0x81]) || r.has(4096 + 24, &[0xc6, 0x85, 0x73, 0xf6, 0x66, 0xce, 0x90, 0xa9, 0xd9, 0x6a, 0x60, 0xcf, 0x80, 0x3d, 0xf7, 0xef]) {
        return true;
    }
    // Btrfs counts its drives; an APFS container on a fast and a slow one (Fusion Drive) has a mark for it
    r.read(65536, 144).is_some_and(|b| &b[64..72] == b"_BHRfS_M" && le(&b, 136, 8) != Some(1)) || r.read(0, 72).is_some_and(|b| &b[32..36] == b"NXSB" && le(&b, 64, 8).is_some_and(|x| x & 0x100 != 0))
}

/// Whether the drive's own table is one for a larger drive: the first member of a striped RAID holds the table of the
/// whole. It is the only sign when the firmware's own mark isn't known here (AMD's newer ones).
pub fn table_of_something_larger(f: &File, size: u64, parts: &[(u64, u64)]) -> bool {
    if parts.iter().any(|&(start, len)| start.saturating_add(len) > size) {
        return true;
    }
    let mut h = [0u8; 512];
    if f.read_exact_at(&mut h, 512).is_err() || &h[..8] != b"EFI PART" || le(&h, 12, 4) != Some(92) {
        return false;
    }
    let sum = le(&h, 16, 4);
    let mut b = h[..92].to_vec();
    b[16..20].fill(0);
    sum == Some(crate::gpt::crc32(&b) as u64) && (le(&h, 32, 8) >= Some(size / 512) || le(&h, 48, 8) >= Some(size / 512))
}

/// Whether the drive is one member of a group. `parts`: start and size of its partitions, in bytes.
pub fn member(f: &File, size: u64, parts: &[(u64, u64)]) -> bool {
    let whole = Range { f, start: 0, size };
    if firmware_raid(&whole) || piece(&whole) || table_of_something_larger(f, size, parts) {
        return true;
    }
    let mut table = vec![0u8; 34 * 512];
    if f.read_exact_at(&mut table, 0).is_ok() {
        if &table[512..520] == b"EFI PART" && table[1024..].chunks_exact(128).any(|e| TYPES.contains(&crate::gpt::guid_text(&e[..16]).as_str())) {
            return true;
        }
        // the old table: a Windows dynamic disk and Linux RAID
        if table[510..512] == [0x55, 0xAA] && &table[512..520] != b"EFI PART" && table[446..510].chunks_exact(16).any(|e| matches!(e[4], 0x42 | 0xfd)) {
            return true;
        }
    }
    parts.iter().any(|&(start, size)| piece(&Range { f, start, size }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: u64 = 64 << 20;

    struct Image(std::path::PathBuf);
    impl Drop for Image {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
    impl Image {
        fn new(name: &str, writes: &[(u64, &[u8])]) -> Image {
            let i = Image(std::env::temp_dir().join(format!("anathema-group-{name}-{}", std::process::id())));
            let f = File::create(&i.0).unwrap();
            f.set_len(SIZE).unwrap();
            for (at, b) in writes {
                f.write_all_at(b, *at).unwrap();
            }
            i
        }
        fn member(&self, parts: &[(u64, u64)]) -> bool {
            member(&File::open(&self.0).unwrap(), SIZE, parts)
        }
    }

    /// The installed system's guard (AnathemaDriveGuard) has its marks in a file of its own language: every one is known here too
    #[test]
    fn the_guard_of_the_installed_system_knows_the_same_marks() {
        let list = include_str!("../../../kext/AnathemaDriveGuard/raid_marks.h");
        let mut n = 0;
        for l in list.lines().filter_map(|l| l.trim().strip_prefix("MARK(")) {
            let f: Vec<&str> = l.split(',').map(|x| x.trim().trim_matches('"')).collect();
            let (from_end, at): (u64, u64) = (f[0].parse().unwrap(), f[1].parse().unwrap());
            let bytes: Vec<u8> = (0..f[2].len() / 2).map(|i| u8::from_str_radix(&f[2][2 * i..2 * i + 2], 16).unwrap_or(0xee)).collect();
            let at = if from_end == 0 { at } else { SIZE - from_end * 512 + at };
            assert!(Image::new(&format!("guard-{n}"), &[(at, &bytes)]).member(&[]), "not known here: {l}");
            n += 1;
        }
        // Intel 2, AMD, DDF 2, Promise 13, NVIDIA, $XIDE$, DPTM, JMicron, HighPoint 5: whoever adds one to firmware_raid adds it there
        assert!(n >= 27, "{n}");
        // the guard's marks with a sum: SUMMED(sector, byte, bytes, 8 or 16 bits, how many bytes, whose)
        for l in list.lines().filter_map(|l| l.trim().strip_prefix("SUMMED(")) {
            let f: Vec<&str> = l.split(',').map(|x| x.trim().trim_matches('"')).collect();
            let (from_end, at, bits, len): (u64, usize, u32, usize) = (f[0].parse().unwrap(), f[1].parse().unwrap(), f[3].parse().unwrap(), f[4].parse().unwrap());
            let mut b = vec![0; len];
            (0..f[2].len() / 2).for_each(|i| b[at + i] = u8::from_str_radix(&f[2][2 * i..2 * i + 2], 16).unwrap_or(0));
            add_sum(&mut b, bits);
            assert!(Image::new(&format!("summed-{n}"), &[(SIZE - from_end * 512, &b)]).member(&[]), "not known here: {l}");
            n += 1;
        }
    }

    /// 8: the last byte is the sum of those before it. 16: all words together are 0.
    fn add_sum(b: &mut [u8], bits: u32) {
        let n = b.len();
        if bits == 8 {
            b[n - 1] = b[..n - 1].iter().fold(0, |s, &x| s.wrapping_add(x));
        } else {
            let s = b[..n - 2].chunks_exact(2).fold(0u16, |s, w| s.wrapping_add(u16::from_le_bytes([w[0], w[1]])));
            b[n - 2..].copy_from_slice(&s.wrapping_neg().to_le_bytes());
        }
    }

    /// Made after FreeBSD's structures (md_sii.c; VIA by what blkid takes), and blkid calls each a RAID member. Where there is no
    /// blkid (a Mac), only `member` is asked.
    #[test]
    fn makers_without_a_name_in_their_mark_are_known() {
        let mut adaptec = [0u8; 512];
        adaptec[..4].copy_from_slice(&[0x37, 0xFC, 0x4D, 0x1E]);
        adaptec[256..260].copy_from_slice(b"DPTM");
        let mut sii = [0u8; 320];
        sii[96..100].copy_from_slice(&[0, 0, 0, 0x2f]);
        sii[260..268].copy_from_slice(&[0x12, 0x31, 0x95, 0x10, 0, 0, 2, 0]);
        add_sum(&mut sii, 16);
        let mut via = [0u8; 51];
        via[..12].copy_from_slice(&[0x55, 0xAA, 1, 4, 0, 0, 0, 0, 2, 0, 0x34, 0x12]);
        add_sum(&mut via, 8);
        let mut wrong = 0;
        for (name, kind, b) in [("adaptec", "adaptec_raid_member", &adaptec[..]), ("sii", "silicon_medley_raid_member", &sii), ("via", "via_raid_member", &via), ("lsi", "lsi_mega_raid_member", b"$XIDE$")] {
            let i = Image::new(name, &[(SIZE - 512, b)]);
            if let Ok(o) = std::process::Command::new("blkid").args(["-p", "-o", "value", "-s", "TYPE"]).arg(&i.0).output() {
                assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), kind, "{name}: blkid");
            }
            if !i.member(&[]) {
                eprintln!("not known: {name}");
                wrong += 1;
            }
            // one byte off, the sum or the mark is wrong
            let mut b = b.to_vec();
            b[if name == "adaptec" { 257 } else { 1 }] ^= 1;
            assert!(!Image::new(name, &[(SIZE - 512, &b)]).member(&[]), "{name}: found in a damaged sector");
        }
        assert_eq!(wrong, 0);
        // an ordinary drive's boot sector at the very end is no VIA
        let mut boot = [0u8; 512];
        (boot[0], boot[1], boot[510], boot[511]) = (0x55, 0xAA, 0x55, 0xAA);
        assert!(!Image::new("not-via", &[(SIZE - 512, &boot)]).member(&[]));
    }

    #[test]
    fn a_member_of_a_raid_is_known_wherever_its_mark_is() {
        let md = 0xa92b_4efcu32.to_le_bytes();
        let marks: [(&str, u64, &[u8]); 9] = [
            ("intel", SIZE - 1024, b"Intel Raid ISM Cfg Sig. 1.3.00"),
            ("intel-4k", SIZE - 8192, b"Intel Raid ISM Cfg Sig. 1.3.00"),
            ("ddf", SIZE - 512, &[0xDE, 0x11, 0xDE, 0x11]),
            ("promise", SIZE - 63 * 512, b"Promise Technology, Inc."),
            ("md-1.2", 4096, &md),
            ("md-1.1", 0, &md),
            ("md-1.0", SIZE - 8192, &md),
            ("md-0.90", SIZE - 65536, &md),
            ("bcache", 4096 + 24, &[0xc6, 0x85, 0x73, 0xf6, 0x4e, 0x1a, 0x45, 0xca, 0x82, 0x65, 0xf5, 0x7f, 0x48, 0xba, 0x6d, 0x81]),
        ];
        for (name, at, mark) in marks {
            assert!(Image::new(name, &[(at, mark)]).member(&[]), "{name}");
        }
        let mut amd = [0u8; 512];
        amd[8..16].copy_from_slice(b"RAIDCore");
        amd[0x2C..0x30].copy_from_slice(&0x3_0000u32.to_le_bytes());
        assert!(Image::new("amd", &[(0x5000 * 512, &amd)]).member(&[]));
        assert!(!Image::new("nothing", &[]).member(&[(1 << 20, 8 << 20)]));
        // in a partition too
        assert!(Image::new("in-partition", &[((1 << 20) + 4096, &md)]).member(&[(1 << 20, 8 << 20)]));
    }

    #[test]
    fn a_table_for_a_larger_drive_or_with_a_piece_of_a_group_in_it_is_known() {
        use crate::gpt::{gpt, GptPart, LINUX_GUID};
        let part = |kind| GptPart { kind, unique: [1; 16], first: 2048, last: 40_000, name: "x" };
        let (own, back) = gpt(SIZE / 512, [9; 16], &[part(LINUX_GUID)]);
        assert!(!Image::new("own-table", &[(0, &own), (SIZE - back.len() as u64, &back)]).member(&[(1 << 20, 8 << 20)]));
        let (larger, _) = gpt(SIZE / 512 * 2, [9; 16], &[part(LINUX_GUID)]);
        assert!(Image::new("larger", &[(0, &larger)]).member(&[]));
        assert!(Image::new("larger-mbr", &[]).member(&[(1 << 20, SIZE)]), "a partition that goes on past the end");
        for (i, t) in TYPES.into_iter().enumerate() {
            let (f, _) = gpt(SIZE / 512, [9; 16], &[part(t)]);
            assert!(Image::new(&format!("type-{i}"), &[(0, &f)]).member(&[]), "{t}");
        }
        let mut mbr = [0u8; 512];
        (mbr[450], mbr[510], mbr[511]) = (0x42, 0x55, 0xAA);
        assert!(Image::new("dynamic", &[(0, &mbr)]).member(&[]));
        mbr[450] = 0x07;
        assert!(!Image::new("plain-mbr", &[(0, &mbr)]).member(&[]));
    }

    #[test]
    fn a_volume_on_one_drive_is_no_group() {
        let btrfs = |n: u8| {
            let mut b = vec![0u8; 144];
            b[64..72].copy_from_slice(b"_BHRfS_M");
            b[136] = n;
            b
        };
        assert!(!Image::new("btrfs-1", &[(65536, &btrfs(1))]).member(&[]));
        assert!(Image::new("btrfs-2", &[(65536, &btrfs(2))]).member(&[]));
        let mut apfs = [0u8; 72];
        apfs[32..36].copy_from_slice(b"NXSB");
        assert!(!Image::new("apfs", &[(0, &apfs)]).member(&[]));
        apfs[65] = 1;
        assert!(Image::new("fusion", &[(0, &apfs)]).member(&[]));
        assert!(Image::new("lvm-unreadable", &[(512, b"LABELONE")]).member(&[]), "what can't be read counts as a group");
    }

    /// Members and single drives made by the real tools (`tests/make-groups.sh`): ANATHEMA_GROUPS names their folder. The
    /// name says what each is.
    #[test]
    fn what_the_real_tools_make_is_told_apart() {
        let Some(dir) = std::env::var_os("ANATHEMA_GROUPS") else { return };
        let mut n = 0;
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let f = File::open(e.path()).unwrap();
            let size = f.metadata().unwrap().len();
            assert_eq!(member(&f, size, &[]), name.starts_with("member-"), "{name}");
            n += 1;
        }
        assert!(n >= 8, "{n}");
    }
}
