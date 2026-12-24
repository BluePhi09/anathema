//! The kernel's divisions that look at their divisor first (zerodiv.rs): the bytes, where the call goes, and when it stays off.

use anathema_xboot::zerodiv::GUARDED_DIVS;

#[test]
fn installs_a_call_to_the_cave_only_over_the_expected_bytes() {
    for d in GUARDED_DIVS {
        let (mut s, mut room) = (d.expect.to_vec(), vec![0u8; d.code.len()]);
        assert!(d.install(&mut s, &mut room), "{}", d.why);
        assert_eq!(room, d.code);
        let to = (d.site + 5).wrapping_add(i32::from_le_bytes(s[1..5].try_into().unwrap()) as i64 as u64);
        assert_eq!((s[0], to), (0xe8, d.cave));
        assert!(s[5..].iter().all(|&b| b == 0x90), "nops up to the next instruction");
        assert!(!d.install(&mut s, &mut vec![0u8; d.code.len()]), "not twice");

        let mut other = d.expect.to_vec();
        other[2] ^= 1;
        let (before, mut room) = (other.clone(), vec![0u8; d.code.len()]);
        assert!(!d.install(&mut other, &mut room));
        assert_eq!((other, room), (before, vec![0u8; d.code.len()]), "another kernel: nothing written");
        let (mut s, mut full) = (d.expect.to_vec(), vec![0u8; d.code.len()]);
        full[3] = 1;
        assert!(!d.install(&mut s, &mut full));
        assert_eq!(s, d.expect, "a used cave: nothing written");
    }
}

#[test]
fn tcp_prr_cave_divides_unless_the_divisor_is_zero() {
    let c = GUARDED_DIVS[0].code;
    // cmp and div look at the same field, and the div is the kernel's own
    assert_eq!((&c[..2], c[6]), (&[0x83, 0xbb][..], 0));
    assert_eq!(c[2..6], c[11..15]);
    assert_eq!(&c[9..15], GUARDED_DIVS[0].expect);
    assert_eq!((c[7], 9 + c[8] as usize), (0x74, 16), "0: to the mov behind the first ret");
    assert_eq!((c[15], c[16], c[22]), (0xc3, 0x8b, 0xc3));
}
