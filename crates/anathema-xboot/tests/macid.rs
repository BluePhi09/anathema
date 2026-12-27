use anathema_xboot::macid::{generate, MacId, IMAC20_1};

extern crate alloc;
// The generator and reader as first shipped to the installer (c5fe6c89a), byte for byte: files it made must stay
// readable, and a loader built from it must take the files made now.
#[allow(dead_code)]
#[path = "first/macid.rs"]
mod first;

// a small xorshift so every run sees the same many identities
fn rng(seed: u64) -> impl FnMut() -> u64 {
    let mut x = seed | 1;
    move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x
    }
}

const B34: &str = "0123456789ABCDEFGHJKLMNPQRSTUVWXYZ";

#[test]
fn generated_values_have_the_documented_form() {
    let mut r = rng(0x5eed);
    let mut serials = std::collections::HashSet::new();
    for _ in 0..5000 {
        let id = generate(&IMAC20_1, &mut r);
        assert!(id.valid(), "{id:?}");
        let s = id.serial.as_bytes();
        assert_eq!(s.len(), 12);
        assert_eq!((&id.serial[..3], &id.mlb[..3]), ("C02", "C02"));
        assert!("CDFGHJ".contains(s[3] as char), "a 2020..2022 year: {}", id.serial);
        assert!(id.serial[5..].chars().all(|c| B34.contains(c)));
        let m = id.mlb.as_bytes();
        assert_eq!(m.len(), 17);
        assert!(id.mlb.chars().all(|c| B34.contains(c)));
        assert!(["PHC1", "PHCD"].contains(&&id.mlb[11..15]));
        // FORMAT.md's checksum, written out separately from the crate's
        let sum: usize = m.iter().enumerate().map(|(i, &c)| (((i & 1) == (m.len() & 1)) as usize * 2 + 1) * B34.find(c as char).unwrap()).sum();
        assert_eq!(sum % 34, 0, "{}", id.mlb);
        assert_eq!(id.rom[0] & 1, 0, "unicast");
        serials.insert(id.serial.clone());
    }
    assert!(serials.len() > 4900, "random, not a fixed list: {}", serials.len());
}

#[test]
fn the_file_reads_back_the_same_identity_on_every_start() {
    let id = generate(&IMAC20_1, &mut rng(42));
    let text = id.render();
    assert!(text.contains("model=iMac20,1\n") && text.contains("board-id=Mac-CFF7D910A743CAAF\n"));
    // two starts read the same file: the same values
    assert_eq!(MacId::parse(&text), Some(id.clone()));
    assert_eq!(MacId::parse(&text), MacId::parse(&text));
}

// the file with a right checksum over whatever is in it, so that only its form can be wrong
fn resum(text: &str) -> String {
    let body = &text[..text.rfind("check=").unwrap()];
    format!("{body}check={:08x}\n", crc32fast::hash(body.as_bytes()))
}

#[test]
fn a_file_of_the_wrong_form_gives_no_identity_at_all() {
    let id = generate(&IMAC20_1, &mut rng(7));
    let text = id.render();
    assert_eq!(resum(&text), text);
    assert_eq!(MacId::parse(""), None);
    for (k, bad) in [("model", "MacPro7,1"), ("board-id", "Mac-0000000000000000"), ("serial", "C02D38RC"), ("rom", "01ffffffffff"), ("rom", "zz")] {
        let line = text.lines().find(|l| l.starts_with(&format!("{k}="))).unwrap();
        assert_eq!(MacId::parse(&resum(&text.replace(line, &format!("{k}={bad}")))), None, "{k}={bad}");
    }
    // one character of the MLB changed: its own checksum no longer holds
    let mut mlb = id.mlb.clone().into_bytes();
    mlb[7] = if mlb[7] == b'1' { b'2' } else { b'1' };
    assert_eq!(MacId::parse(&resum(&text.replace(&id.mlb, std::str::from_utf8(&mlb).unwrap()))), None);
    for k in ["model", "board-id", "serial", "mlb", "rom"] {
        let line = text.lines().find(|l| l.starts_with(&format!("{k}="))).unwrap();
        assert_eq!(MacId::parse(&resum(&text.replace(line, ""))), None, "without {k}");
    }
}

#[test]
fn one_wrong_byte_or_a_cut_file_gives_no_identity_at_all() {
    let text = generate(&IMAC20_1, &mut rng(7)).render();
    for at in 0..text.len() {
        assert_eq!(MacId::parse(&text[..at]), None, "cut after {at} bytes");
        for new in *b"0A7a\n " {
            let mut b = text.clone().into_bytes();
            if b[at] != new {
                b[at] = new;
                assert_eq!(MacId::parse(std::str::from_utf8(&b).unwrap()), None, "byte {at} is {:?}", new as char);
            }
        }
    }
    assert_eq!(MacId::parse(&format!("{text}\n")), None, "something after the checksum");
}

// what a serial's places 4 to 8 say, decoded apart from the crate (macserial's FORMAT.md)
fn year_week_line(serial: &str) -> (u32, u32, usize, usize) {
    let s = serial.as_bytes();
    let y = "CDFGHJ".find(s[3] as char).unwrap() as u32;
    let week = "123456789CDFGHJKLMNPQRTVWX".find(s[4] as char).unwrap() as u32 + 1 + 26 * (y % 2);
    let v = |i: usize| B34.find(s[i] as char).unwrap();
    (2020 + y / 2, week, v(5), 68 * v(5) + 34 * v(6) + v(7))
}

#[test]
fn a_new_identity_is_like_one_of_macserials() {
    let mut r = rng(0xfeed);
    let (mut new_year, mut later_lines) = (0, 0);
    for _ in 0..20000 {
        let id = generate(&IMAC20_1, &mut r);
        let (year, week, first_char, line) = year_week_line(&id.serial);
        assert!(line <= 3399);
        // first copy: no smaller first character leaves a rest that two more characters can hold (at most 33*34+33)
        assert!(first_char == 0 || line - 68 * (first_char - 1) > 1155);
        later_lines += (line > 1155) as u32;
        let (mlb_year, mlb_week) = if week == 1 { (year - 1, 53) } else { (year, week - 1) };
        new_year += (week == 1) as u32;
        assert_eq!(id.mlb[3..6], format!("{}{mlb_week:02}", mlb_year % 10));
        assert!(!id.mlb[6..].contains(['I', 'O']));
        assert!(["1H", "1M", "AD", "1F", "A8", "UE", "JA", "JC", "8C", "CB", "FB"].contains(&&id.mlb[15..]));
        assert!([0x0017f2, 0x001cb3, 0x3c0754, 0xa45e60, 0xacbc32, 0xf0b479, 0xf45c89]
            .contains(&u32::from_be_bytes([0, id.rom[0], id.rom[1], id.rom[2]])));
        assert_eq!(id.rom[0] & 3, 0, "unicast and given out, not made up locally");
    }
    assert!(new_year > 50 && later_lines > 10000, "both cases were met: {new_year} {later_lines}");
}

#[test]
fn files_of_the_first_generator_and_the_first_loader_still_fit() {
    let (mut a, mut b) = (rng(0x01d), rng(0x2e3));
    for _ in 0..5000 {
        let old = first::generate(&first::IMAC20_1, &mut a).render();
        let read = MacId::parse(&old).expect("a file made before is read");
        assert_eq!(read.render(), old);
        let new = generate(&IMAC20_1, &mut b).render();
        let read = first::MacId::parse(&new).expect("the loader built before takes a file made now");
        assert_eq!(read.render(), new);
    }
}
