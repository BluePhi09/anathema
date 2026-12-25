//! Reads the finished picture of an app's icon from its asset catalogue (`Assets.car`).
//!
//! A catalogue is a store of numbered blocks (big-endian, `BOMStore`) with sorted trees in it. The tree `RENDITIONS` holds
//! the pictures; what each is for is a list of 16-bit numbers whose meaning `KEYFORMAT` gives; `FACETKEYS` gives the
//! names. Written from the public descriptions of the format and from what the files of 27.3 hold.

use anyhow::{bail, ensure, Context, Result};
use std::collections::{HashMap, HashSet};

/// The parts of a picture's key this module looks at.
const APPEARANCE: u32 = 7;
const LOCALE: u32 = 13;
const NAME: u32 = 17;
const GAMUT: u32 = 24;

/// A picture with 8 or 16 bits a channel as four numbers a pixel: red, green, blue (already multiplied by it) and alpha.
pub struct Picture {
    pub side: usize,
    pub px: Vec<[f32; 4]>,
}

struct Car<'a> {
    b: &'a [u8],
    index: usize,
    count: usize,
    vars: HashMap<String, usize>,
}

fn at<const N: usize>(b: &[u8], o: usize) -> Result<[u8; N]> {
    b.get(o..o.saturating_add(N)).and_then(|s| s.try_into().ok()).context("the catalogue ends too early")
}
fn be32(b: &[u8], o: usize) -> Result<usize> {
    Ok(u32::from_be_bytes(at(b, o)?) as usize)
}
fn le32(b: &[u8], o: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(at(b, o)?) as usize)
}
fn le16(b: &[u8], o: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(at(b, o)?))
}
fn part(b: &[u8], o: usize, len: usize) -> Result<&[u8]> {
    b.get(o..).and_then(|b| b.get(..len)).context("the catalogue ends too early")
}

impl<'a> Car<'a> {
    fn new(b: &'a [u8]) -> Result<Self> {
        ensure!(b.starts_with(b"BOMStore"), "not an asset catalogue");
        let index = be32(b, 16)?;
        let mut o = be32(b, 24)?;
        let mut vars = HashMap::new();
        let n = be32(b, o)?;
        o += 4;
        for _ in 0..n {
            let len = at::<1>(b, o + 4)?[0] as usize;
            vars.insert(String::from_utf8_lossy(part(b, o + 5, len)?).into_owned(), be32(b, o)?);
            o += 5 + len;
        }
        Ok(Car { b, index: index + 4, count: be32(b, index)?, vars })
    }
    fn block(&self, i: usize) -> Result<&'a [u8]> {
        ensure!(i < self.count, "the catalogue has no block {i}");
        part(self.b, be32(self.b, self.index + 8 * i)?, be32(self.b, self.index + 8 * i + 4)?)
    }
    /// All (key, value) pairs of a tree.
    fn tree(&self, name: &str) -> Result<Vec<(&'a [u8], &'a [u8])>> {
        let mut page = self.block(be32(self.block(*self.vars.get(name).with_context(|| format!("no {name} in the catalogue"))?)?, 8)?)?;
        let leaf = |p: &[u8]| Ok::<_, anyhow::Error>(at::<2>(p, 0)? != [0, 0]);
        let mut left = self.count;
        let mut step = || {
            left = left.checked_sub(1).context("a circle in the catalogue")?;
            Ok::<_, anyhow::Error>(())
        };
        while !leaf(page)? {
            step()?;
            page = self.block(be32(page, 12)?)?;
        }
        let mut out = vec![];
        loop {
            for i in 0..u16::from_be_bytes(at(page, 2)?) as usize {
                out.push((self.block(be32(page, 16 + 8 * i)?)?, self.block(be32(page, 12 + 8 * i)?)?));
            }
            match be32(page, 4)? {
                0 => return Ok(out),
                next => {
                    step()?;
                    page = self.block(next)?;
                }
            }
        }
    }
}

/// The finished picture of the icon `name` in its light look, None if the catalogue has none that would do: none at all,
/// or an icon that differs by language (its one finished picture is in one of the languages, not in the user's).
pub fn icon(b: &[u8], name: &str) -> Result<Option<Picture>> {
    let car = Car::new(b)?;
    let format = car.block(*car.vars.get("KEYFORMAT").context("no KEYFORMAT in the catalogue")?)?;
    let kinds = (0..le32(format, 8)?.min(64)).map(|i| Ok(le32(format, 12 + 4 * i)? as u32)).collect::<Result<Vec<_>>>()?;
    let mut id = None;
    let mut layers = HashSet::new();
    let folder = format!("{name}_Assets/");
    for (k, v) in car.tree("FACETKEYS")? {
        for i in 0..le16(v, 4)? as usize {
            if le16(v, 6 + 4 * i)? as u32 == NAME {
                if k == name.as_bytes() {
                    id = Some(le16(v, 8 + 4 * i)?);
                } else if k.starts_with(folder.as_bytes()) {
                    layers.insert(le16(v, 8 + 4 * i)?);
                }
            }
        }
    }
    let Some(id) = id else { return Ok(None) };
    let mut best: Option<(usize, &[u8])> = None;
    for (k, v) in car.tree("RENDITIONS")? {
        let is = |kind: u32| kinds.iter().position(|&x| x == kind).map_or(Ok(0), |i| le16(k, 2 * i));
        // the layers of an icon that differs by language carry the language; nothing in the finished picture says so
        if is(LOCALE)? != 0 && layers.contains(&is(NAME)?) {
            return Ok(None);
        }
        let layout = le16(v, 36)?;
        if is(NAME)? != id || !(10..=12).contains(&layout) || is(APPEARANCE)? != 0 || is(GAMUT)? != 0 {
            continue;
        }
        let side = le32(v, 12)?;
        // 512 before 1024: both are finer than anything made from them, and it's a quarter of the work
        if side == le32(v, 16)? && (512..=1024).contains(&side) && best.is_none_or(|(s, _)| side < s) {
            best = Some((side, v));
        }
    }
    best.map(|(side, v)| picture(side, v)).transpose()
}

fn picture(side: usize, v: &[u8]) -> Result<Picture> {
    let format: [u8; 4] = at(v, 24)?;
    let d = part(v, 184 + le32(v, 168)?, le32(v, 180)?)?;
    let compression = le32(d, 8)?;
    ensure!(compression == 4, "a picture compressed in way {compression}");
    let size = match &format {
        b"BGRA" => 4,
        b" 8AG" => 2,
        b"WBGR" => 8,
        f => bail!("a picture of kind {}", f.escape_ascii()),
    };
    // rows may be padded, never by more than a tenth
    let limit = side * side * size * 11 / 10 + 65536;
    let mut raw = vec![];
    let mut unpack = |b: &[u8]| -> Result<()> {
        ensure!(raw.len() <= limit, "a picture larger than it says");
        lzfse_rust::decode_bytes(b, &mut raw).map_err(|e| anyhow::anyhow!("lzfse: {e:?}"))?;
        Ok(())
    };
    if d.get(16..20) == Some(b"KCBC") {
        let mut o = 16;
        while d.get(o..o + 4) == Some(b"KCBC") {
            let len = le32(d, o + 16)?;
            unpack(part(d, o + 20, len)?)?;
            o += 20 + len;
        }
    } else {
        unpack(part(d, 16, le32(d, 12)?)?)?;
    }
    let row = raw.len() / side;
    ensure!(row >= side * size, "a picture smaller than it says");
    let n = |b: u8| b as f32 / 255.0;
    let px = raw
        .chunks_exact(row)
        .take(side)
        .flat_map(|r| r[..side * size].chunks_exact(size))
        .map(|p| match size {
            4 => [n(p[2]), n(p[1]), n(p[0]), n(p[3])],
            2 => [n(p[0]), n(p[0]), n(p[0]), n(p[1])],
            _ => std::array::from_fn(|i| u16::from_le_bytes([p[2 * i], p[2 * i + 1]]) as f32 / 65535.0),
        })
        .collect();
    Ok(Picture { side, px })
}

/// A catalogue with one picture and the names given, for tests: nothing of Apple's is needed for them.
#[cfg(test)]
pub(crate) fn made(name: &str, side: usize, layers_locale: u16, bgra: impl Fn(usize, usize) -> [u8; 4]) -> Vec<u8> {
    let raw: Vec<u8> = (0..side * side).flat_map(|i| bgra(i % side, i / side)).collect();
    let mut packed = vec![];
    lzfse_rust::encode_bytes(&raw, &mut packed).unwrap();
    let rendition = |layout: u16, data: &[u8]| {
        let mut v = vec![0u8; 184];
        v[..4].copy_from_slice(b"ISTC");
        v[12..16].copy_from_slice(&(side as u32).to_le_bytes());
        v[16..20].copy_from_slice(&(side as u32).to_le_bytes());
        v[24..28].copy_from_slice(b"BGRA");
        v[36..38].copy_from_slice(&layout.to_le_bytes());
        v[180..184].copy_from_slice(&(data.len() as u32).to_le_bytes());
        v.extend(data);
        v
    };
    let mut data = b"MLEC".to_vec();
    for n in [0, 4, packed.len() as u32] {
        data.extend(n.to_le_bytes());
    }
    data.extend(&packed);
    let le = |v: &[u16]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let tree = |page: u32| [b"tree".as_slice(), &1u32.to_be_bytes(), &page.to_be_bytes()].concat();
    let page = |pairs: &[(u32, u32)]| {
        let mut p = [1u16.to_be_bytes(), (pairs.len() as u16).to_be_bytes()].concat();
        p.extend([0u8; 8]);
        for (v, k) in pairs {
            p.extend(v.to_be_bytes());
            p.extend(k.to_be_bytes());
        }
        p
    };
    let blocks: Vec<Vec<u8>> = vec![
        vec![],
        [b"tmfk".as_slice(), &[0; 4], &3u32.to_le_bytes(), &NAME.to_le_bytes(), &LOCALE.to_le_bytes(), &GAMUT.to_le_bytes()].concat(),
        tree(3),
        page(&[(5, 4), (13, 12)]),
        name.as_bytes().to_vec(),
        le(&[0, 0, 1, NAME as u16, 77]),
        tree(7),
        page(&[(9, 8), (11, 10)]),
        le(&[77, 0, 0]),
        rendition(12, &data),
        le(&[5, layers_locale, 0]),
        rendition(9, b""),
        format!("{name}_Assets/letters").into_bytes(),
        le(&[0, 0, 1, NAME as u16, 5]),
    ];
    let mut b = vec![0u8; 512];
    b[..8].copy_from_slice(b"BOMStore");
    let mut index = (blocks.len() as u32).to_be_bytes().to_vec();
    for x in &blocks {
        index.extend((b.len() as u32).to_be_bytes());
        index.extend((x.len() as u32).to_be_bytes());
        b.extend(x);
    }
    let mut vars = 3u32.to_be_bytes().to_vec();
    for (i, n) in [(1u32, "KEYFORMAT"), (2, "FACETKEYS"), (6, "RENDITIONS")] {
        vars.extend(i.to_be_bytes());
        vars.push(n.len() as u8);
        vars.extend(n.as_bytes());
    }
    for (o, x) in [(16, &index), (24, &vars)] {
        let at = b.len() as u32;
        b[o..o + 4].copy_from_slice(&at.to_be_bytes());
        b[o + 4..o + 8].copy_from_slice(&(x.len() as u32).to_be_bytes());
        b.extend(x);
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_comes_out_with_its_colours() {
        let car = made("AppIcon", 512, 0, |x, _| if x < 256 { [0, 0, 255, 255] } else { [10, 20, 30, 40] });
        let p = icon(&car, "AppIcon").unwrap().unwrap();
        assert_eq!((p.side, p.px.len()), (512, 512 * 512));
        assert_eq!(p.px[0], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(p.px[511].map(|v| (v * 255.0).round() as u8), [30, 20, 10, 40]);
        assert!(icon(&car, "Other").unwrap().is_none());
        assert!(icon(&made("AppIcon", 128, 0, |_, _| [0; 4]), "AppIcon").unwrap().is_none(), "too small to be scaled down");
    }

    /// Dictionary and Font Book: one finished picture, in a script that isn't the user's.
    #[test]
    fn an_icon_that_differs_by_language_is_left_out() {
        assert!(icon(&made("AppIcon", 512, 3, |_, _| [0; 4]), "AppIcon").unwrap().is_none());
    }

    /// Whatever is broken in a catalogue gives an error or no picture, never a crash: the installer goes on without it.
    #[test]
    fn broken_catalogues() {
        let good = made("AppIcon", 512, 0, |x, y| [x as u8, y as u8, 0, 255]);
        for n in (0..good.len()).step_by(97) {
            let _ = icon(&good[..n], "AppIcon");
        }
        for at in 0..good.len().min(600) {
            for v in [0, 1, 0x7F, 0xFF] {
                let mut b = good.clone();
                b[at] = v;
                let _ = icon(&b, "AppIcon");
            }
        }
        assert!(icon(b"BOMStore", "AppIcon").is_err() && icon(b"", "AppIcon").is_err());
    }
}
