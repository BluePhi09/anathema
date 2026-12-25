//! Hand-made blocks for packed.rs. The packer here is written from the same description, apart from the reader.

use super::*;

const KINDS: [Kind; 8] = [Kind::Grey8, Kind::GreyAlpha8, Kind::Rgb8, Kind::Rgba8, Kind::Grey16, Kind::GreyAlpha16, Kind::Rgb16, Kind::Rgba16];

/// xorshift: the same numbers in every run.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn header(form: u8, kind: Kind, w: u16, h: u16) -> Vec<u8> {
    let mut out = b"dmp2".to_vec();
    out.extend([form, 1, 10, kind as u8]);
    out.extend(w.to_le_bytes());
    out.extend(h.to_le_bytes());
    out
}

/// Compressed as the packer does it: by the size of what goes in.
fn compress(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if raw.len() >= 4096 {
        lzfse_rust::encode_bytes(raw, &mut out).unwrap();
    } else {
        out = crate::lzvn_enc::encode(raw, raw.len() * 2 + 64).unwrap();
    }
    out
}

fn with_length(mut out: Vec<u8>, stream: &[u8]) -> Vec<u8> {
    out.extend((stream.len() as u32).to_le_bytes());
    out.extend(stream);
    out
}

/// Pixel bytes with runs and some noise, as pictures have.
fn sample(n: usize) -> Vec<u8> {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ n as u64);
    (0..n).map(|i| if i % 11 == 0 { rng.next() as u8 } else { (i / 37) as u8 }).collect()
}

fn form1(kind: Kind, w: u16, h: u16, raw: &[u8]) -> Vec<u8> {
    [header(1, kind, w, h), raw.to_vec()].concat()
}

fn form3(kind: Kind, w: u16, h: u16, raw: &[u8]) -> Vec<u8> {
    with_length(header(3, kind, w, h), &compress(raw))
}

/// The planes of the predicted form from alpha bytes, one selector a row and the residuals of all samples.
fn planes(alpha: &[u8], selectors: &[u8], residuals: &[i32]) -> Vec<u8> {
    let stored: Vec<u16> = residuals.iter().map(|&r| if r < 0 { (-r << 1 | 1) as u16 } else { (r << 1) as u16 }).collect();
    let mut raw = [alpha, selectors].concat();
    raw.extend(stored.iter().map(|v| (v >> 8) as u8));
    raw.extend(stored.iter().map(|&v| v as u8));
    raw.resize(raw.len().next_multiple_of(16), 0);
    raw
}

fn form2(kind: Kind, w: u16, h: u16, alpha: &[u8], selectors: &[u8], residuals: &[i32]) -> Vec<u8> {
    with_length(header(2, kind, w, h), &compress(&planes(alpha, selectors, residuals)))
}

fn form4(w: u16, h: u16, palette: &[[u8; 4]], mode: u16, indices: &[u8]) -> Vec<u8> {
    let mut out = header(4, Kind::Rgba8, w, h);
    out.extend((palette.len() as u16).to_le_bytes());
    out.extend(mode.to_le_bytes());
    out.extend(palette.concat());
    with_length(out, &compress(indices))
}

fn bytes_of(p: &Pixels) -> Vec<u8> {
    match p {
        Pixels::U8(v) => v.clone(),
        Pixels::F16(v) => v.iter().flat_map(|x| x.to_le_bytes()).collect(),
    }
}

fn u8s(data: &[u8]) -> Vec<u8> {
    match unpack(data).unwrap().pixels {
        Pixels::U8(v) => v,
        p => panic!("{p:?}"),
    }
}

fn f16s(data: &[u8]) -> Vec<u16> {
    match unpack(data).unwrap().pixels {
        Pixels::F16(v) => v,
        p => panic!("{p:?}"),
    }
}

/// The samples of a 16-bit grey predicted picture, read back from its half floats (exact up to 2047).
fn grey(w: u16, selectors: &[u8], residuals: &[i32]) -> Vec<i32> {
    let data = form2(Kind::Grey16, w, selectors.len() as u16, &[], selectors, residuals);
    f16s(&data).iter().map(|&v| (half::finite(v).unwrap() * 512.0) as i32).collect()
}

#[test]
fn kinds_say_what_their_channels_are() {
    use {Alpha::*, ColourSpace::*, Order::*};
    assert_eq!(KINDS.map(Kind::bytes_per_pixel), [1, 2, 3, 4, 2, 4, 6, 8]);
    assert_eq!(KINDS.map(|k| k as u8), [1, 2, 3, 4, 17, 18, 19, 20]);
    assert_eq!(KINDS.map(Kind::order), [Order::Grey, GreyAlpha, Bgr, Bgra, Order::Grey, GreyAlpha, Rgb, Rgba]);
    let pre = Premultiplied;
    assert_eq!(KINDS.map(Kind::alpha), [Alpha::None, pre, Alpha::None, pre, Alpha::None, pre, Alpha::None, Straight]);
    let spaces = [GreyGamma22, GreyGamma22, Srgb, Srgb, ExtendedGrey, ExtendedGrey, ExtendedSrgb, ExtendedSrgb];
    assert_eq!(KINDS.map(Kind::colour_space), spaces);
    for id in 0..=255 {
        assert_eq!(Kind::from_id(id).is_some(), KINDS.iter().any(|&k| k as u8 == id), "kind {id}");
    }
}

#[test]
fn stored_forms_give_the_pixels_back() {
    for kind in KINDS {
        for (w, h) in [(1, 1), (1, 7), (16, 16), (64, 63), (64, 64), (200, 3), (300, 170)] {
            let raw = sample(usize::from(w) * usize::from(h) * kind.bytes_per_pixel());
            for data in [form1(kind, w, h, &raw), form3(kind, w, h, &raw)] {
                let p = unpack(&data).unwrap();
                assert_eq!((p.width, p.height, p.kind), (w, h, kind));
                assert_eq!(matches!(p.pixels, Pixels::F16(_)), kind.is_half());
                assert_eq!(bytes_of(&p.pixels), raw, "{kind:?} {w}x{h} form {}", data[4]);
            }
        }
    }
    assert_eq!(f16s(&form1(Kind::GreyAlpha16, 1, 1, &[0x00, 0x3c, 0x00, 0x38])), [0x3c00, 0x3800]);
}

#[test]
fn the_size_alone_chooses_the_compressor() {
    for (w, h, lzfse) in [(65, 63, false), (64, 64, true)] {
        let raw = sample(usize::from(w) * usize::from(h));
        let data = form3(Kind::Grey8, w, h, &raw);
        assert_eq!(data[16..].starts_with(b"bvx"), lzfse);
        assert_eq!(u8s(&data), raw);
        // the other compressor is refused
        let other = if lzfse {
            crate::lzvn_enc::encode(&raw, 1 << 16).unwrap()
        } else {
            let mut out = Vec::new();
            lzfse_rust::encode_bytes(&raw, &mut out).unwrap();
            out
        };
        assert_eq!(unpack(&with_length(header(3, Kind::Grey8, w, h), &other)), Err(Error::BadStream), "{w}x{h}");
    }
}

#[test]
fn bytes_after_a_stream_do_not_matter_but_after_stored_pixels_they_do() {
    for (w, h) in [(20, 9), (90, 60)] {
        let raw = sample(w * h);
        let (w, h) = (w as u16, h as u16);
        let good = form3(Kind::Grey8, w, h, &raw);
        for extra in [&[0u8][..], &[6, 0, 0], &[255; 40], b"bvx$"] {
            // after the length, and inside it
            assert_eq!(u8s(&[&good[..], extra].concat()), raw);
            let inside = with_length(header(3, Kind::Grey8, w, h), &[&good[16..], extra].concat());
            assert_eq!(u8s(&inside), raw, "{w}x{h} {extra:?}");
        }
        assert_eq!(unpack(&[form1(Kind::Grey8, w, h, &raw), vec![0]].concat()), Err(Error::Trailing));
        // a stream without its end
        let cut = with_length(header(3, Kind::Grey8, w, h), &good[16..good.len() - 1]);
        assert_eq!(unpack(&cut), Err(Error::BadStream));
    }
}

#[test]
fn a_stream_of_another_size_is_refused() {
    for (w, h) in [(20, 9), (90, 60)] {
        let data = form3(Kind::GreyAlpha8, w, h, &sample(usize::from(w) * usize::from(h) * 2));
        for wrong in [h - 1, h + 1] {
            let mut d = data.clone();
            d[10..12].copy_from_slice(&wrong.to_le_bytes());
            assert_eq!(unpack(&d), Err(Error::BadStream), "{w}x{h} read as {wrong} rows");
        }
    }
}

#[test]
fn a_stream_larger_than_the_direct_size_is_counted_first() {
    let (w, h) = (2048, 2100);
    assert!(w * h * 4 > DIRECT);
    // smooth, so that the stream stays under its 2 MiB
    let raw: Vec<u8> = (0..w * h * 4).map(|i| (i / 997) as u8).collect();
    let data = form3(Kind::Rgba8, w as u16, h as u16, &raw);
    assert_eq!(u8s(&data), raw);
    assert_eq!(u8s(&[&data[..], b"more"].concat()), raw);
    let mut d = data;
    d[10..12].copy_from_slice(&(h as u16 - 1).to_le_bytes());
    assert_eq!(unpack(&d), Err(Error::BadStream));
}

#[test]
fn the_worked_headers() {
    // form 2, 198 x 138: a stream of 16855 bytes; the planes have 191408
    let real = [0x64, 0x6d, 0x70, 0x32, 0x02, 0x01, 0x0a, 0x04, 0xc6, 0, 0x8a, 0, 0xd7, 0x41, 0, 0];
    assert_eq!(unpack(&real), Err(Error::Short { have: 16, need: 16 + 16855 }));
    assert_eq!(planes_len(Kind::Rgba8, (198, 138)), 191_408);
    let p = unpack(&with_length(real[..12].to_vec(), &compress(&[0; 191_408]))).unwrap();
    assert_eq!((p.width, p.height, p.kind), (198, 138, Kind::Rgba8));
    // form 3, 180 x 132: a stream of 17370 bytes that makes 95040
    let real = [0x64, 0x6d, 0x70, 0x32, 0x03, 0x01, 0x0a, 0x04, 0xb4, 0, 0x84, 0, 0xda, 0x43, 0, 0];
    assert_eq!(unpack(&real), Err(Error::Short { have: 16, need: 16 + 17370 }));
    let p = unpack(&with_length(real[..12].to_vec(), &compress(&[7; 95040]))).unwrap();
    assert_eq!((p.width, p.height, p.pixels), (180, 132, Pixels::U8(vec![7; 95040])));
    // form 1, grey and alpha, 4 x 4: 32 bytes from offset 12
    let real = [0x64, 0x6d, 0x70, 0x32, 0x01, 0x01, 0x0a, 0x02, 0x04, 0, 0x04, 0];
    let body: Vec<u8> = (0..32).collect();
    let p = unpack(&[&real[..], &body].concat()).unwrap();
    assert_eq!((p.width, p.height, p.kind, p.pixels), (4, 4, Kind::GreyAlpha8, Pixels::U8(body)));
}

#[test]
fn first_row_and_first_pixel() {
    assert_eq!(grey(3, &[0], &[5, 1, -3]), [5, 1, -3]);
    assert_eq!(grey(3, &[2], &[5, 1, -3]), [5, 6, 3]);
    let above = [10, 20, 30];
    let second = |how| grey(3, &[0, how], &[above[0], above[1], above[2], -15, 1, 2])[3..].to_vec();
    assert_eq!(second(0), [-15, 1, 2]);
    assert_eq!(second(2), [-15, -14, -12]);
    assert_eq!(second(3), [-5, 21, 32]);
    // up for the first; then (-5 + 20 + 1) / 2 = 8, and (9 + 30 + 1) / 2 = 20
    assert_eq!(second(4), [-5, 9, 22]);
    // up for the first; then |20-10| against |-5-10|: left, -5 + 1; then |30-20| against |-4-20|: left
    assert_eq!(second(1), [-5, -4, -2]);
}

#[test]
fn the_table_of_the_mean_rule() {
    let table =
        [(0, 0, 0), (1, 0, 1), (2, 1, 2), (5, 4, 5), (10, -3, 4), (3, -1, 1), (-1, 0, 0), (-1, -1, 0), (-2, -1, -1), (-3, -2, -2), (-5, -4, -4), (-4, -4, -3)];
    for (left, up, p) in table {
        // the row above is (0, up); the first pixel is its residual on top of 0, so the left neighbour
        assert_eq!(grey(2, &[0, 4], &[0, up, left, 0]), [0, up, left, p], "left {left} up {up}");
    }
    // component by component for colour: left (-4, 10, -1), above (-4, -3, -1)
    let c = [0, 0, 0, -4, -3, -1, -4, 10, -1, 0, 0, 0];
    let data = form2(Kind::Rgb16, 2, 2, &[], &[0, 4], &c);
    let want = colours(-3, 4, 0, 1).map(|v| half::nearest(f32::from(v) / 512.0));
    assert_eq!(f16s(&data)[9..], want);
}

#[test]
fn paeth_chooses_between_left_and_above_on_luma() {
    // (above left, above, left, result)
    for (corner, up, left, want) in [
        (10, 11, 30, 30),
        (10, 30, 11, 30),
        (10, 15, 5, 5),  // a tie: left
        (10, 5, 15, 15), // a tie: left
        (-10, -5, -15, -15),
        (100, 103, 90, 90),
        (100, 90, 103, 90),
    ] {
        let got = grey(2, &[0, 1], &[corner, up, left - corner, 0]);
        assert_eq!(got, [corner, up, left, want], "{corner} {up} {left}");
    }
    // luma says left (above equals the corner); the chroma differences alone would say above
    // row 0: (10, 0, 0) (10, 90, 90); row 1: (50, 0, 0) then left
    let data = form2(Kind::Rgb16, 2, 2, &[], &[0, 1], &[10, 0, 0, 10, 90, 90, 40, 0, 0, 0, 0, 0]);
    let got = f16s(&data);
    assert_eq!(got[9..], got[6..9]);
    assert_ne!(got[9..], got[3..6]);
}

#[test]
fn sums_are_kept_to_16_bits() {
    // 32767 + 1 wraps: seen through the low byte of an 8-bit picture and the sign of a 16-bit one
    let data = form2(Kind::Grey16, 2, 1, &[], &[2], &[32767, 1]);
    assert_eq!(f16s(&data), [half::nearest(32767.0 / 512.0), half::nearest(-32768.0 / 512.0)]);
    let data = form2(Kind::Grey16, 2, 2, &[], &[0, 4], &[0, 32767, 32767, 32767]);
    // mean of 32767 and 32767 is 32767, and 32767 + 32767 wraps to -2
    assert_eq!(f16s(&data)[3], half::nearest(-2.0 / 512.0));
}

#[test]
fn the_colour_transform() {
    let pixel = |shift: u8, y, co, cg| {
        let mut d = form2(Kind::Rgb8, 1, 1, &[], &[0], &[y, co, cg]);
        d[5] = shift;
        u8s(&d)
    };
    // co 40, cg 14: t 93, then 107, 73 and 113
    assert_eq!(pixel(1, 100, 20, 7), [113, 107, 73]);
    // any non-zero byte 5 is one shift
    assert_eq!(pixel(2, 100, 20, 7), [113, 107, 73]);
    // no shift: t 97, then 104, 87, 107
    assert_eq!(pixel(0, 100, 20, 7), [107, 104, 87]);
    // halves toward zero: -3 / 2 is -1
    assert_eq!(pixel(0, 10, -3, 0), [8, 10, 11]);
    assert_eq!(pixel(0, 10, 0, -3), [11, 8, 11]);
    // the low byte, not clamped
    assert_eq!(pixel(1, 300, 0, 0), [44, 44, 44]);
    assert_eq!(pixel(1, -1, 0, 0), [255, 255, 255]);
}

#[test]
fn channel_order_and_alpha_of_every_kind() {
    // two pixels: (100, 20, 7) and grey 512, -256
    let co = [100, 20, 7];
    for kind in [Kind::Rgb8, Kind::Rgba8] {
        let alpha: &[u8] = if kind == Kind::Rgba8 { &[200] } else { &[] };
        let data = form2(kind, 1, 1, alpha, &[0], &co);
        // blue, green, red
        assert_eq!(u8s(&data), [&[113, 107, 73][..], alpha].concat());
    }
    for kind in [Kind::Rgb16, Kind::Rgba16] {
        let alpha: &[u8] = if kind == Kind::Rgba16 { &[128] } else { &[] };
        let data = form2(kind, 1, 1, alpha, &[0], &co);
        // red, green, blue: the same positions in the other names
        let mut want = [113.0, 107.0, 73.0].map(|v| half::nearest(v / 512.0)).to_vec();
        want.extend(alpha.iter().map(|_| 0x3804));
        assert_eq!(f16s(&data), want);
    }
    assert_eq!(u8s(&form2(Kind::Grey8, 2, 1, &[], &[0], &[77, 258])), [77, 2]);
    assert_eq!(u8s(&form2(Kind::GreyAlpha8, 2, 1, &[255, 9], &[0], &[77, 5])), [77, 255, 5, 9]);
    let data = form2(Kind::GreyAlpha16, 2, 1, &[255, 0], &[0], &[512, -256]);
    assert_eq!(f16s(&data), [0x3c00, 0x3c00, 0xb800, 0]);
    // 2000 / 512 is beyond 1 and stays
    assert_eq!(f16s(&form2(Kind::Grey16, 1, 1, &[], &[0], &[2000])), [half::nearest(3.90625)]);
}

#[test]
fn alpha_as_half_float_does_not_depend_on_the_width_of_the_division() {
    for a in 0..=255u8 {
        let near = half::nearest(f32::from(a) / 255.0);
        let exact = f64::from(a) / 255.0;
        let distance = |h: u16| (f64::from(half::finite(h).unwrap()) - exact).abs();
        assert!(distance(near) <= distance(near.saturating_sub(1)) && distance(near) <= distance(near + 1), "{a}");
    }
}

#[test]
fn large_predicted_pictures_use_both_compressors() {
    // planes of 4096 bytes and more are LZFSE
    for (w, h) in [(23usize, 24usize), (25, 24), (60, 70)] {
        let n = w * h;
        let alpha = sample(n);
        let selectors: Vec<u8> = (0..h).map(|y| if y == 0 { 2 } else { (y % 5) as u8 }).collect();
        let data = form2(Kind::Rgba8, w as u16, h as u16, &alpha, &selectors, &vec![0; 3 * n]);
        assert_eq!(data[16..].starts_with(b"bvx"), planes_len(Kind::Rgba8, (w, h)) >= 4096, "{w}x{h}");
        let got = u8s(&data);
        assert!(got.chunks_exact(4).zip(&alpha).all(|(p, &a)| p == [0, 0, 0, a]));
    }
}

#[test]
fn predictor_selectors() {
    let data = |selectors: &[u8]| form2(Kind::Grey8, 2, 2, &[], selectors, &[1, 2, 3, 4]);
    for how in 0..=255 {
        let second = unpack(&data(&[0, how]));
        assert_eq!(second.is_ok(), how <= 4, "{how}");
        let first = unpack(&data(&[how, 0]));
        assert_eq!(first.is_ok(), how == 0 || how == 2, "{how}");
        if how > 4 {
            assert_eq!(second, Err(Error::BadSelector(how)));
        }
    }
}

#[test]
fn another_exponent_is_refused_only_where_it_counts() {
    let with = |kind, exponent| {
        let mut d = form2(kind, 1, 1, &[], &[0], &[1]);
        d[6] = exponent;
        unpack(&d)
    };
    assert_eq!(with(Kind::Grey16, 9), Err(Error::UnseenExponent(9)));
    assert!(with(Kind::Grey8, 9).is_ok());
    let mut d = form1(Kind::Grey16, 1, 1, &[1, 2]);
    d[6] = 9;
    assert!(unpack(&d).is_ok());
}

#[test]
fn palette() {
    let colours = [[0, 0xcc, 0xff, 0xff], [1, 2, 3, 4]];
    let data = form4(3, 1, &colours, 4, &[1, 0, 1]);
    assert_eq!(u8s(&data), [1, 2, 3, 4, 0, 0xcc, 0xff, 0xff, 1, 2, 3, 4]);
    // mode 3: alpha plane, then index plane
    let data = form4(3, 1, &colours, 3, &[9, 8, 7, 1, 0, 1]);
    assert_eq!(u8s(&data), [1, 2, 3, 9, 0, 0xcc, 0xff, 8, 1, 2, 3, 7]);
    assert_eq!(u8s(&[data, vec![5; 3]].concat()).len(), 12);
    // the most entries, and index planes on both sides of 4096
    let many: Vec<[u8; 4]> = (0..=255).map(|i| [i, i, 1, 2]).collect();
    for (w, h) in [(91, 45), (64, 64)] {
        for mode in [3u16, 4] {
            let n = usize::from(w) * usize::from(h);
            let indices = sample(n * if mode == 3 { 2 } else { 1 });
            let got = u8s(&form4(w, h, &many, mode, &indices));
            let index = &indices[indices.len() - n..];
            assert!(got.chunks_exact(4).zip(index).all(|(p, &i)| p[..3] == [i, i, 1]), "{w}x{h} {mode}");
        }
    }
    assert_eq!(unpack(&form4(3, 1, &colours, 4, &[1, 2, 0])), Err(Error::BadIndex));
    assert_eq!(unpack(&form4(3, 1, &[], 4, &[0, 0, 0])), Err(Error::BadIndex));
    let too_many = [many.clone(), vec![[0; 4]]].concat();
    assert_eq!(unpack(&form4(1, 1, &too_many, 4, &[0])), Err(Error::BadPalette { entries: 257, mode: 4 }));
    for mode in [0, 2, 5, 0x0300] {
        assert_eq!(unpack(&form4(1, 1, &colours, mode, &[0])), Err(Error::BadPalette { entries: 2, mode }));
    }
    let mut other = form4(1, 1, &colours, 4, &[0]);
    other[7] = 2;
    assert_eq!(unpack(&other), Err(Error::UnseenPaletteKind(2)));
    assert_eq!(unpack(&header(4, Kind::Rgba8, 1, 1)), Err(Error::Short { have: 12, need: 16 }));
}

#[test]
fn headers_are_refused_by_name() {
    let good = form1(Kind::Grey8, 2, 1, &[5, 6]);
    for n in 0..12 {
        assert_eq!(unpack(&good[..n]), Err(Error::Short { have: n, need: 12 }));
    }
    let with = |at: usize, v: u8| {
        let mut d = good.clone();
        d[at] = v;
        unpack(&d)
    };
    assert_eq!(with(0, b'D'), Err(Error::NotPacked));
    assert_eq!(with(4, 0), Err(Error::UnknownForm(0)));
    assert_eq!(with(4, 5), Err(Error::UnknownForm(5)));
    for kind in [0, 5, 16, 21, 255] {
        assert_eq!(with(7, kind), Err(Error::UnknownKind(kind)));
    }
    assert_eq!(with(8, 0), Err(Error::Empty));
    assert_eq!(with(10, 0), Err(Error::Empty));
    for len in [0u32, MAX_STREAM + 1, u32::MAX] {
        for form in [2, 3] {
            let d = [header(form, Kind::Grey8, 2, 1), len.to_le_bytes().to_vec()].concat();
            assert_eq!(unpack(&d), Err(Error::BadLength(len)), "form {form}");
        }
        let d = [header(4, Kind::Rgba8, 2, 1), vec![0, 0, 4, 0], len.to_le_bytes().to_vec()].concat();
        assert_eq!(unpack(&d), Err(Error::BadLength(len)));
    }
    let d = [header(3, Kind::Grey8, 2, 1), MAX_STREAM.to_le_bytes().to_vec()].concat();
    assert_eq!(unpack(&d), Err(Error::Short { have: 16, need: 16 + 0x20_0000 }));
}

#[test]
fn huge_sizes_are_refused_before_anything_is_read() {
    for form in 1..=3 {
        let bytes = 65535 * 65535 * 8;
        assert_eq!(unpack(&header(form, Kind::Rgba16, 65535, 65535)), Err(Error::TooLarge { bytes }));
    }
    let d = header(3, Kind::Rgba16, 4000, 4001);
    assert_eq!(unpack(&d), Err(Error::TooLarge { bytes: 128_032_000 }));
    // the predicted form holds planes and pixels at once: 4900 x 4900 has 96 MB of pixels, 168 MB of planes
    let d = header(2, Kind::Rgba8, 4900, 4900);
    assert_eq!(unpack(&d), Err(Error::TooLarge { bytes: 96_040_000 + 168_074_912 }));
}

/// One good block of every form for every kind that can have it.
fn seeds() -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    for kind in KINDS {
        for (w, h) in [(9u16, 9u16), (40, 41)] {
            let n = usize::from(w) * usize::from(h);
            let raw = sample(n * kind.bytes_per_pixel());
            all.push(form1(kind, w, h, &raw));
            all.push(form3(kind, w, h, &raw));
            let (samples, alpha) = kind.planes();
            let selectors: Vec<u8> = (0..h).map(|y| if y == 0 { 2 } else { (y % 5) as u8 }).collect();
            let residuals: Vec<i32> = (0..n * samples).map(|i| (i % 7) as i32 - 3).collect();
            let alpha = if alpha { sample(n) } else { Vec::new() };
            all.push(form2(kind, w, h, &alpha, &selectors, &residuals));
        }
    }
    let colours: Vec<[u8; 4]> = (0..9).map(|i| [i, 2, 3, 4]).collect();
    for mode in [3u16, 4] {
        let indices: Vec<u8> = (0..81 * if mode == 3 { 2 } else { 1 }).map(|i| (i % 9) as u8).collect();
        all.push(form4(9, 9, &colours, mode, &indices));
    }
    all
}

fn check(data: &[u8]) {
    if let Ok(p) = unpack(data) {
        let n = usize::from(p.width) * usize::from(p.height) * p.kind.bytes_per_pixel();
        let got = match &p.pixels {
            Pixels::U8(v) => v.len(),
            Pixels::F16(v) => v.len() * 2,
        };
        assert_eq!(got, n);
    }
}

#[test]
fn every_cut_is_an_error() {
    for data in seeds() {
        for n in 0..data.len() {
            assert!(unpack(&data[..n]).is_err(), "form {} cut to {n} of {}", data[4], data.len());
        }
        assert!(unpack(&data).is_ok(), "form {} kind {}", data[4], data[7]);
    }
}

/// PACKED_ROUNDS says how many inputs; PACKED_SEED where to start, so that runs side by side differ.
#[test]
fn random_input_never_panics() {
    let number = |name, or| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok()).unwrap_or(or);
    let rounds = number("PACKED_ROUNDS", 30_000);
    let mut rng = Rng(0x2545_f491_4f6c_dd1d ^ number("PACKED_SEED", 0) << 17);
    let seeds = seeds();
    for i in 0..rounds {
        let mut d = seeds[rng.below(seeds.len())].clone();
        match i % 6 {
            // nothing right but the header
            0 => {
                d.truncate(12);
                d.extend((0..rng.below(200)).map(|_| rng.next() as u8).collect::<Vec<_>>());
            }
            // damage in the body
            1 => {
                for _ in 0..1 + rng.below(8) {
                    let at = 12 + rng.below(d.len() - 12);
                    d[at] = rng.next() as u8;
                }
            }
            // damage anywhere, and a cut
            2 => {
                for _ in 0..1 + rng.below(4) {
                    let at = rng.below(d.len());
                    d[at] ^= 1 << rng.below(8);
                }
                if rng.below(2) == 0 {
                    d.truncate(rng.below(d.len() + 1));
                }
            }
            // sound compression, random planes: this reaches the predictors
            3 | 4 => {
                let kind = KINDS[rng.below(8)];
                let (w, h) = (1 + rng.below(9), 1 + rng.below(6));
                let mut raw = vec![0; planes_len(kind, (w, h))];
                raw.fill_with(|| rng.next() as u8);
                let at = if kind.planes().1 { w * h } else { 0 };
                for (y, s) in raw[at..at + h].iter_mut().enumerate() {
                    *s = if y == 0 { *s & 2 } else { *s % if i % 1000 < 10 { 7 } else { 5 } };
                }
                d = with_length(header(2, kind, w as u16, h as u16), &compress(&raw));
                d[5] = rng.below(2) as u8;
            }
            // sound compression, random palette and indices
            _ => {
                let (w, h) = (1 + rng.below(12), 1 + rng.below(8));
                let palette: Vec<[u8; 4]> = (0..rng.below(20)).map(|_| (rng.next() as u32).to_le_bytes()).collect();
                let mode = 3 + rng.below(2) as u16;
                let n = w * h * if mode == 3 { 2 } else { 1 };
                let indices: Vec<u8> = (0..n).map(|_| rng.below(palette.len() + 1) as u8).collect();
                d = form4(w as u16, h as u16, &palette, mode, &indices);
            }
        }
        check(&d);
    }
}

/// `cargo test --release ... -- --ignored --nocapture speed`
#[test]
#[ignore]
fn speed() {
    let (w, h) = (1024usize, 1024usize);
    let n = w * h;
    let selectors: Vec<u8> = (0..h).map(|y| if y == 0 { 2 } else { (y % 5) as u8 }).collect();
    let mut rng = Rng(5);
    let small: Vec<i32> = (0..3 * n).map(|i| if i % 9 == 0 { rng.below(5) as i32 - 2 } else { 0 }).collect();
    let colours: Vec<[u8; 4]> = (0..=255).map(|i| [i, i, 1, 2]).collect();
    let blocks = [
        ("form 2, RGBA8", form2(Kind::Rgba8, 1024, 1024, &sample(n), &selectors, &small)),
        ("form 2, RGBA16", form2(Kind::Rgba16, 1024, 1024, &sample(n), &selectors, &small)),
        ("form 3, RGBA8", form3(Kind::Rgba8, 1024, 1024, &sample(4 * n))),
        ("form 4", form4(1024, 1024, &colours, 3, &sample(2 * n))),
    ];
    for (name, data) in blocks {
        let start = std::time::Instant::now();
        for _ in 0..50 {
            std::hint::black_box(unpack(std::hint::black_box(&data)).unwrap());
        }
        println!("speed {name}: {:.0} Mpx/s", 50.0 * n as f64 / 1e6 / start.elapsed().as_secs_f64());
    }
}
