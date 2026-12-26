//! Reads a finished icon file (`.icns`): big-endian blocks of a four-letter kind and a length, the larger pictures as PNG,
//! the two smallest as run lengths of alpha, red, green and blue, one after the other.

use super::catalog::Picture;
use anyhow::{bail, ensure, Context, Result};
use std::io::Read;

/// Side and kind of the pictures looked at.
const KINDS: [(usize, &[u8; 4]); 7] = [(16, b"ic04"), (32, b"ic05"), (64, b"ic12"), (128, b"ic07"), (256, b"ic08"), (512, b"ic09"), (1024, b"ic10")];

/// The picture with `side` pixels, or the next larger one, which has to be scaled then. That is also macOS's choice.
/// The one of 32 pixels is there twice, for 32 points and for 16 at scale 2, and they aren't always the same.
pub fn picture(b: &[u8], side: usize, scale: u8) -> Result<Picture> {
    ensure!(b.starts_with(b"icns"), "not an icon file");
    let doubled = (scale == 2 && side <= 32).then_some((32, b"ic11"));
    for (n, kind) in doubled.iter().chain(KINDS.iter().filter(|(n, _)| *n >= side)) {
        let mut rest = &b[8.min(b.len())..];
        while let Some(head) = rest.get(..8) {
            let len = u32::from_be_bytes(head[4..].try_into()?) as usize;
            let block = rest.get(8..len).context("the icon file ends too early")?;
            if head[..4] == kind[..] {
                // macOS takes the colours of the small kind as multiplied by the alpha already, and none may be above it
                let multiplied = block.starts_with(b"ARGB");
                let px = if multiplied { runs(&block[4..], *n)? } else { png(block, *n)? };
                let one = |[r, g, b, a]: [f32; 4]| [r, g, b].map(|v| if multiplied { v.min(a) } else { v * a });
                let px = px.iter().map(|p| p.map(|v| v as f32 / 255.0)).map(|p| (one(p), p[3])).map(|([r, g, b], a)| [r, g, b, a]).collect();
                return Ok(Picture { side: *n, px });
            }
            rest = &rest[len..];
        }
    }
    bail!("the icon file has no picture of {side} pixels or more")
}

fn runs(b: &[u8], side: usize) -> Result<Vec<[u8; 4]>> {
    let (all, mut out, mut o) = (side * side, vec![], 0);
    while out.len() < 4 * all {
        let n = *b.get(o).context("the picture ends too early")? as usize;
        let from = b.get(o + 1..).context("the picture ends too early")?;
        if n < 128 {
            out.extend(from.get(..n + 1).context("the picture ends too early")?);
            o += n + 2;
        } else {
            out.extend(std::iter::repeat_n(*from.first().context("the picture ends too early")?, n - 125));
            o += 2;
        }
    }
    ensure!(out.len() == 4 * all, "a picture of another size");
    Ok((0..all).map(|i| [out[all + i], out[2 * all + i], out[3 * all + i], out[i]]).collect())
}

/// Only what icon files hold: 8 bits, with alpha, not interlaced.
fn png(b: &[u8], side: usize) -> Result<Vec<[u8; 4]>> {
    let mut rest = b.strip_prefix(b"\x89PNG\r\n\x1a\n").context("a picture of another kind")?;
    let mut packed = vec![];
    while let Some(head) = rest.get(..8) {
        let len = u32::from_be_bytes(head[..4].try_into()?) as usize;
        let data = rest.get(8..).and_then(|r| r.get(..len)).context("the picture ends too early")?;
        match &head[4..] {
            b"IHDR" => {
                let s = (side as u32).to_be_bytes();
                ensure!(data == [&s[..], &s[..], &[8, 6, 0, 0, 0]].concat(), "a picture of another size or kind");
            }
            b"IDAT" => packed.extend(data),
            _ => {}
        }
        rest = rest.get(12 + len..).unwrap_or_default();
    }
    let row = 4 * side;
    let mut raw = vec![];
    flate2::read::ZlibDecoder::new(&packed[..]).take(((row + 1) * side + 1) as u64).read_to_end(&mut raw)?;
    ensure!(raw.len() == (row + 1) * side, "a picture of another size");
    let mut out = vec![0u8; row * side];
    for y in 0..side {
        let line = &raw[y * (row + 1)..][..row + 1];
        for x in 0..row {
            let (at, first) = (y * row + x, x < 4);
            let left = if first { 0 } else { out[at - 4] } as i32;
            let up = if y == 0 { 0 } else { out[at - row] } as i32;
            let corner = if first || y == 0 { 0 } else { out[at - row - 4] } as i32;
            let guess = match line[0] {
                0 => 0,
                1 => left,
                2 => up,
                3 => (left + up) / 2,
                4 => {
                    let p = left + up - corner;
                    [left, up, corner].into_iter().min_by_key(|v| (p - v).abs()).unwrap_or(0)
                }
                n => bail!("a picture with filter {n}"),
            };
            out[at] = line[x + 1].wrapping_add(guess as u8);
        }
    }
    Ok(out.chunks_exact(4).map(|p| [p[0], p[1], p[2], p[3]]).collect())
}

/// An icon file with a picture for each side given, for tests: nothing of Apple's is needed for them. The rows go through
/// all five filters.
/// Stands for the picture of 16 points at scale 2 in `made`.
#[cfg(test)]
const DOUBLED: usize = 0;
#[cfg(test)]
pub(crate) fn made(sides: &[usize], rgba: impl Fn(usize, usize, usize) -> [u8; 4]) -> Vec<u8> {
    use std::io::Write;
    let mut b = b"icns\0\0\0\0".to_vec();
    for &n in sides {
        let (side, kind) = if n == DOUBLED { (32, b"ic11") } else { *KINDS.iter().find(|(k, _)| *k == n).unwrap() };
        let row = 4 * side;
        let px: Vec<u8> = (0..side * side).flat_map(|i| rgba(side, i % side, i / side)).collect();
        let block = if side <= 32 && n != DOUBLED {
            // one plane as repeated values where it can be, the others as they are
            let mut d = b"ARGB".to_vec();
            for c in [3, 0, 1, 2] {
                let plane: Vec<u8> = px.iter().skip(c).step_by(4).copied().collect();
                for r in plane.chunks(side) {
                    if r.iter().all(|v| *v == r[0]) {
                        d.extend([side as u8 + 125, r[0]]);
                    } else {
                        d.push(side as u8 - 1);
                        d.extend(r);
                    }
                }
            }
            d
        } else {
            let mut raw = vec![];
            for y in 0..side {
                let filter = (y % 5) as u8;
                raw.push(filter);
                for x in 0..row {
                    let get = |dx: usize, dy: usize| if x < dx || y < dy { 0 } else { px[(y - dy) * row + x - dx] as i32 };
                    let (left, up, corner) = (get(4, 0), get(0, 1), if x < 4 || y < 1 { 0 } else { get(4, 1) });
                    let p = left + up - corner;
                    let (l, u, c) = ((p - left).abs(), (p - up).abs(), (p - corner).abs());
                    let paeth = if l <= u && l <= c {
                        left
                    } else if u <= c {
                        up
                    } else {
                        corner
                    };
                    let guess = [0, left, up, (left + up) / 2, paeth][filter as usize];
                    raw.push(px[y * row + x].wrapping_sub(guess as u8));
                }
            }
            let mut z = flate2::write::ZlibEncoder::new(vec![], flate2::Compression::fast());
            z.write_all(&raw).unwrap();
            let z = z.finish().unwrap();
            let mut d = b"\x89PNG\r\n\x1a\n".to_vec();
            let s = (side as u32).to_be_bytes();
            let (one, two) = z.split_at(z.len() / 2);
            for (kind, data) in [(b"IHDR", &[&s[..], &s[..], &[8, 6, 0, 0, 0]].concat()[..]), (b"sRGB", &[0]), (b"IDAT", one), (b"IDAT", two), (b"IEND", &[])] {
                d.extend((data.len() as u32).to_be_bytes());
                d.extend(kind);
                d.extend(data);
                d.extend([0; 4]);
            }
            d
        };
        b.extend(kind);
        b.extend((block.len() as u32 + 8).to_be_bytes());
        b.extend(block);
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_kinds_come_out_with_their_colours() {
        let colour = |side: usize, x: usize, y: usize| [(x * 7) as u8, (y * 3) as u8, side as u8, if y % 2 == 0 { 255 } else { (x * 5) as u8 }];
        let b = made(&[16, 32, 64, 128], colour);
        for (asked, side) in [(16, 16), (18, 32), (32, 32), (36, 64), (64, 64), (128, 128)] {
            let p = picture(&b, asked, 1).unwrap();
            assert_eq!((p.side, p.px.len()), (side, side * side));
            for (i, got) in p.px.iter().enumerate() {
                let [r, g, b, a] = colour(side, i % side, i / side).map(|v| v as f32 / 255.0);
                let of = |v: f32| if side <= 32 { v.min(a) } else { v * a };
                assert!([of(r), of(g), of(b), a].iter().zip(got).all(|(x, y)| (x - y).abs() < 1e-6), "{asked}: pixel {i}");
            }
        }
        assert!(picture(&b, 256, 1).is_err(), "nothing is made larger");
        // 16 points at scale 2 have a picture of their own, if the file has it
        assert_eq!(picture(&b, 32, 2).unwrap().px, picture(&b, 32, 1).unwrap().px);
        let own = made(&[32, DOUBLED, 64], |n, _, _| [200, 100, n as u8, 128]);
        let first = |points: usize, scale: u8| picture(&own, points * scale as usize, scale).unwrap().px[0].map(|v| (v * 255.0).round() as u8);
        assert_eq!((first(32, 1), first(16, 2), first(32, 2)), ([128, 100, 32, 128], [100, 50, 16, 128], [100, 50, 32, 128]));
    }

    /// Whatever is broken gives an error or a picture, never a crash; a file cut short never gives a wrong picture.
    #[test]
    fn broken_files() {
        let good = made(&[16, 64], |_, x, y| [x as u8, y as u8, 0, 255]);
        for side in [16, 36] {
            let whole = picture(&good, side, 1).unwrap();
            for n in 0..good.len() {
                assert!(picture(&good[..n], side, 1).map_or(true, |p| p.side == whole.side && p.px == whole.px), "cut at {n}");
            }
            for at in 0..good.len() {
                for v in [0, 1, 0x7F, 0xFF] {
                    let mut b = good.clone();
                    b[at] = v;
                    let _ = picture(&b, side, 1);
                }
            }
        }
    }
}
