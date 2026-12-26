//! Reads an app's icon from its asset catalogue (`Assets.car`): the finished picture, and the layers macOS draws it from.
//!
//! A catalogue is a store of numbered blocks (big-endian, `BOMStore`) with sorted trees in it. The tree `RENDITIONS` holds
//! the pictures; what each is for is a list of 16-bit numbers whose meaning `KEYFORMAT` gives; `FACETKEYS` gives the
//! names. Written from general knowledge of the format, without anybody's code at hand, and checked against the catalogues
//! of 27.3: `real_apps` in mod.rs reads those of an installed system.

use super::svg;
#[cfg(feature = "packed")]
use super::{half, packed};
use anathema_icondraw::{Color, Gradient, Group, Icon, Layer, Look, Outline, Paint, Path, Shadow, Size};
use anyhow::{bail, ensure, Context, Result};
use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Read;

/// The parts of a picture's key this module looks at.
const APPEARANCE: u32 = 7;
const LOCALE: u32 = 13;
const DIRECTION: u32 = 4;
/// The kind of device a picture is for.
const IDIOM: u32 = 15;
const NAME: u32 = 17;
const GAMUT: u32 = 24;

/// What a picture is, by its number in the catalogue.
const DRAWING: u16 = 9;
/// A picture that is a part of a larger one, and where in which.
const LINKED: u16 = 1003;
const LINK: usize = 0x3f2;
/// Says that there are several sizes, and holds none.
const SIZES: u16 = 1010;
/// Many small pictures in one.
const SHEET: u16 = 1004;
const COLOR: u16 = 1009;
const STACK: u16 = 1019;
const GROUP: u16 = 1020;
const GRADIENT: u16 = 1021;
/// Lists in the description of a stack or a group.
const LAYERS: usize = 0x3f4;
const FILLS: usize = 0x3fc;
const LIGHT: usize = 0x3fd;
const LENS: usize = 0x3fe;
/// The same in every icon of macOS 27.3; TYPE names the kind of file.
const FIXED: [(usize, &[u8]); 2] = [(0x3ec, &[0, 0, 0, 0, 0, 0, 0x80, 0x3f]), (0x3ee, &[1, 0, 0, 0])];
const TYPE: usize = 0x3ed;

/// A picture as four numbers a pixel: red, green, blue (already multiplied by it) and alpha.
pub struct Picture {
    pub side: usize,
    pub px: Vec<[f32; 4]>,
}

/// The iPad's pictures of an icon, each drawn for its own size.
pub struct Sized {
    /// Pixels per point, and the picture.
    of: Vec<(u32, Picture)>,
}

impl Sized {
    /// The icon for one size. On a real Mac (all 14 sizes of Screen Time) it's the smallest picture of the same scale that is
    /// large enough in points, and the largest of all where none is.
    pub fn icon(&self, size: Size) -> Result<Icon> {
        let enough = self.of.iter().filter(|(scale, p)| *scale == size.scale && p.side >= size.pixels() as usize).min_by_key(|(_, p)| p.side);
        let (_, p) = enough.or_else(|| self.of.iter().max_by_key(|(_, p)| p.side)).context("no picture in any size")?;
        Ok(Icon::finished(anathema_icondraw::Picture { width: size.square(), px: resampled(p, size.square()) }))
    }
}

/// `p` with another number of pixels, as macOS does it with these: a cubic through the four nearest pixels each way (Catmull-Rom),
/// just as narrow when the picture gets smaller, and the outermost pixels go on beyond the edge.
fn resampled(p: &Picture, side: usize) -> Vec<[f32; 4]> {
    let weights: Vec<[(usize, f32); 4]> = (0..side)
        .map(|i| {
            let at = (i as f32 + 0.5) * p.side as f32 / side as f32 - 0.5;
            let (first, t) = (at.floor(), at - at.floor());
            let (t2, t3) = (t * t, t * t * t);
            let w = [(2.0 * t2 - t3 - t) / 2.0, (3.0 * t3 - 5.0 * t2 + 2.0) / 2.0, (4.0 * t2 - 3.0 * t3 + t) / 2.0, (t3 - t2) / 2.0];
            std::array::from_fn(|k| ((first + k as f32 - 1.0).clamp(0.0, (p.side - 1) as f32) as usize, w[k]))
        })
        .collect();
    let mix = |get: &dyn Fn(usize) -> [f32; 4], w: &[(usize, f32); 4]| -> [f32; 4] { std::array::from_fn(|c| w.iter().map(|(i, w)| get(*i)[c] * w).sum()) };
    let across: Vec<[f32; 4]> = p.px.chunks_exact(p.side).flat_map(|row| weights.iter().map(|w| mix(&|x| row[x], w))).collect();
    // at hard edges it swings over
    let end = |v: [f32; 4]| v.map(|v| v.clamp(0.0, 1.0));
    weights.iter().flat_map(|w| (0..side).map(|x| end(mix(&|y| across[y * side + x], w))).collect::<Vec<_>>()).collect()
}

/// The icon whose finished pictures are made for iPads and the App Store: macOS doesn't take the store's, large as it is, but
/// the iPad's, which are drawn differently for small sizes. None if its pictures are for every device. Any other mixture is an
/// error: nobody has seen yet what macOS takes then.
pub fn sized(b: &[u8], name: &str) -> Result<Option<Sized>> {
    const IPAD: u16 = 2;
    const STORE: u16 = 6;
    let car = Car::new(b)?;
    let format = car.block(*car.vars.get("KEYFORMAT").context("no KEYFORMAT in the catalogue")?)?;
    let kinds = (0..le32(format, 8)?.min(64)).map(|i| Ok(le32(format, 12 + 4 * i)? as u32)).collect::<Result<Vec<_>>>()?;
    let mut id = None;
    for (_, v) in car.tree("FACETKEYS")?.into_iter().filter(|(k, _)| *k == name.as_bytes()) {
        for i in 0..le16(v, 4)? as usize {
            if le16(v, 6 + 4 * i)? as u32 == NAME {
                id = Some(le16(v, 8 + 4 * i)?);
            }
        }
    }
    let Some(id) = id else { return Ok(None) };
    let (mut links, mut sheets, mut idioms) = (vec![], HashMap::new(), BTreeSet::new());
    let mut others = false;
    for (k, v) in car.tree("RENDITIONS")? {
        let is = |kind: u32| kinds.iter().position(|&x| x == kind).map_or(Ok(0), |i| le16(k, 2 * i));
        let kind = le16(v, 36)?;
        if kind == SHEET {
            sheets.insert(part(k, 0, 2 * kinds.len())?, v);
        } else if is(NAME)? == id {
            idioms.insert(is(IDIOM)?);
            let plain = is(APPEARANCE)? == 0 && is(GAMUT)? == 0 && is(LOCALE)? == 0;
            match (is(IDIOM)?, kind) {
                (_, SIZES) | (STORE, 10..=12) if plain => {}
                (IPAD, LINKED) if plain => links.push(v),
                _ => others = true,
            }
        }
    }
    if idioms.iter().all(|i| *i == 0) {
        return Ok(None);
    }
    ensure!(!others && !links.is_empty() && idioms.iter().eq(&[IPAD, STORE]), "finished pictures for a mixture of devices nobody has seen");
    // in pixels; unpacking even the smallest picture costs something. Screen Time needs 0.9 million
    let room = Cell::new(1 << 22);
    let of = links.into_iter().map(|v| {
        let link = Item { kind: LINKED, look: 0, gamut: 0, locale: 0, direction: 0, v }.list(LINK)?;
        // counted from the lower left corner
        let [x, y, w, h] = [le32(link, 8)?, le32(link, 12)?, le32(link, 16)?, le32(link, 20)?];
        let mut key = vec![0; 2 * kinds.len()];
        // the parts of the key of the one it lies in, and a 0 at the end
        for pair in part(link, 30, le32(link, 26)?)?.chunks_exact(4) {
            let kind = u32::from(u16::from_le_bytes([pair[0], pair[1]]));
            if kind == 0 {
                break;
            }
            let at = kinds.iter().position(|k| *k == kind).context("a link by a part no key has")?;
            key[2 * at..2 * at + 2].copy_from_slice(&pair[2..]);
        }
        let sheet = sheets.get(&key[..]).context("a link to a picture that isn't there")?;
        let (width, height) = (le32(sheet, 12)?, le32(sheet, 16)?);
        ensure!(w > 0 && w == h && x + w <= width && y + h <= height, "a part that isn't in its picture");
        ensure!((le32(v, 12)?, le32(v, 16)?) == (w, h), "a part of another size than it says");
        spend(&room, width.saturating_mul(height).saturating_add(1 << 16))?;
        let all = picture(width, height, sheet)?;
        let px: Vec<_> = all.chunks_exact(width).skip(height - y - h).take(h).flat_map(|row| &row[x..x + w]).copied().collect();
        ensure!(px.iter().all(|v| v[3] > 0.99), "its finished picture has a shape of its own");
        let scale = le32(v, 20)?;
        ensure!([100, 200, 300].contains(&scale), "a picture for a scale of {scale} percent");
        Ok((scale as u32 / 100, Picture { side: w, px }))
    });
    Ok(Some(Sized { of: of.collect::<Result<_>>()? }))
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
pub(super) fn le32(b: &[u8], o: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(at(b, o)?) as usize)
}
pub(super) fn le16(b: &[u8], o: usize) -> Result<u16> {
    Ok(u16::from_le_bytes(at(b, o)?))
}
pub(super) fn part(b: &[u8], o: usize, len: usize) -> Result<&[u8]> {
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
        // it says more often than it has: as many as fit into the file
        let count = be32(b, index)?.min((b.len() - index) / 8);
        Ok(Car { b, index: index + 4, count, vars })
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
            let n = u16::from_be_bytes(at(page, 2)?) as usize;
            // each pair has blocks of its own
            ensure!(out.len() + n <= self.count, "more in the catalogue than it has");
            for i in 0..n {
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
    best.map(|(side, v)| Ok(Picture { side, px: picture(side, side, v)? })).transpose()
}

/// Something in a catalogue: what it is, which look it's for, and what it consists of.
struct Item<'a> {
    kind: u16,
    look: u16,
    gamut: u16,
    locale: u16,
    /// 5: to be turned around where writing runs from right to left. 4: only for there. 0: the same everywhere.
    direction: u16,
    v: &'a [u8],
}

impl<'a> Item<'a> {
    fn data(&self) -> Result<&'a [u8]> {
        part(self.v, 184 + le32(self.v, 168)?, le32(self.v, 180)?)
    }
    /// The lists that describe it, by their number.
    fn lists(&self) -> Result<Vec<(usize, &'a [u8])>> {
        let mut b = part(self.v, 184, le32(self.v, 168)?)?;
        let mut out = vec![];
        while !b.is_empty() {
            let (tag, len) = (le32(b, 0)?, le32(b, 4)?);
            out.push((tag, part(b, 8, len)?));
            b = &b[8 + len..];
        }
        Ok(out)
    }

    fn list(&self, want: usize) -> Result<&'a [u8]> {
        self.lists()?.into_iter().find(|l| l.0 == want).map(|l| l.1).with_context(|| format!("no list {want:#x} in the catalogue"))
    }

    /// Refuses a stack or a group that says something nobody has a name for yet. Light and lens belong to groups, so for the
    /// layers in one they have to say nothing.
    fn nothing_unknown(&self) -> Result<()> {
        for (tag, list) in self.lists()? {
            match tag {
                LAYERS | FILLS | TYPE => {}
                LIGHT | LENS if self.kind == GROUP => ensure!(list.iter().skip(8).all(|b| *b == 0), "light or lens of a single layer"),
                LIGHT | LENS => {}
                _ => ensure!(FIXED.contains(&(tag, list)), "a list {tag:#x} that isn't known"),
            }
        }
        Ok(())
    }
}

/// One entry of a stack (a group) or a group (a layer).
struct Entry {
    name: u16,
    frame: [f32; 4],
    blend: u32,
    opacity: f32,
    /// Of a layer: 1 if it's glass. Of a group: 2 if light falls on each of its elements, 0 if on the group as a whole.
    kind: usize,
    blur: f32,
    /// The name of a colour or a gradient.
    fill: String,
}

fn float(b: &[u8], o: usize) -> Result<f32> {
    let v = f32::from_le_bytes(at(b, o)?);
    ensure!(v.is_finite(), "a number that is none");
    Ok(v)
}

fn text(b: &[u8]) -> Result<&str> {
    Ok(std::str::from_utf8(b).context("a name that is none")?.trim_end_matches('\0'))
}

fn entries(item: &Item) -> Result<Vec<Entry>> {
    let (layers, fills) = (item.list(LAYERS)?, item.list(FILLS)?);
    let (mut o, mut p) = (8, 8);
    let mut out = vec![];
    for _ in 0..le32(layers, 0)? {
        let n = |i: usize| Ok::<_, anyhow::Error>(i32::from_le_bytes(at(layers, o + 4 * i)?));
        let key = part(layers, o + 32, le32(layers, o + 28)?)?;
        let name = key.chunks_exact(4).find(|k| k[..2] == (NAME as u16).to_le_bytes()).context("a layer without a name")?;
        let fill = part(fills, p + 12, le32(fills, p + 8)?)?;
        out.push(Entry {
            name: le16(name, 2)?,
            frame: [n(1)? as f32, n(2)? as f32, n(3)? as f32, n(4)? as f32],
            blend: n(5)? as u32,
            opacity: float(layers, o + 24)?,
            kind: le32(fills, p)?,
            blur: float(fills, p + 4)?,
            fill: text(fill)?.into(),
        });
        o += 32 + key.len();
        p += 12 + fill.len();
    }
    Ok(out)
}

/// Everything in a catalogue by its name's number.
struct Items<'a> {
    /// The numbers of the languages the icon may be in, the best one first.
    languages: Vec<u16>,
    /// Those of the same language elsewhere: whether macOS would take one of these nobody has seen.
    near: Vec<u16>,
    from_right: bool,
    ids: HashMap<&'a [u8], u16>,
    items: HashMap<u16, Vec<Item<'a>>>,
    /// How many bytes the icon may still take, and how many more things may be looked at.
    room: Cell<usize>,
    looks: Cell<usize>,
}

/// The most bytes of pictures and outlines in one icon. Grapher, the largest of 27.3, has 176 MB; with what drawing takes
/// on top it stays under 768.
const ROOM: usize = 480 << 20;
const LOOKS: usize = 1 << 22;

/// Takes `n` of what is `left`.
fn spend(left: &Cell<usize>, n: usize) -> Result<()> {
    left.set(left.get().checked_sub(n).context("more in an icon than it may have")?);
    Ok(())
}

impl<'a> Items<'a> {
    fn new(car: &Car<'a>, language: &str) -> Result<Self> {
        let format = car.block(*car.vars.get("KEYFORMAT").context("no KEYFORMAT in the catalogue")?)?;
        let kinds = (0..le32(format, 8)?.min(64)).map(|i| Ok(le32(format, 12 + 4 * i)? as u32)).collect::<Result<Vec<_>>>()?;
        // Seen on a real Mac: only the first language of the system counts, Hong Kong takes Taiwan's drawing where it has none of
        // its own, and a catalogue without the language gives the icon that is for all
        let names = match language {
            "zh-HK" | "zh-Hant-HK" => vec!["zh_HK".into(), "zh_TW".into()],
            l if l.starts_with("zh-Hant") || l == "zh-TW" => vec!["zh_TW".into()],
            l if l.starts_with("zh") => vec!["zh_CN".into()],
            l => vec![l.replace('-', "_")],
        };
        let base = language.split('-').next().unwrap_or_default();
        let from_right = matches!(base, "ar" | "he");
        let mut all =
            Items { languages: vec![], near: vec![], from_right, ids: HashMap::new(), items: HashMap::new(), room: Cell::new(ROOM), looks: Cell::new(LOOKS) };
        if car.vars.contains_key("LOCALIZATIONKEYS") {
            let there = car.tree("LOCALIZATIONKEYS")?.into_iter().map(|(k, v)| Ok((text(k)?.replace('-', "_"), le16(v, 0)?))).collect::<Result<Vec<_>>>()?;
            let number = |name: &String| there.iter().find(|t| t.0 == *name).map(|t| t.1);
            all.languages = names.iter().filter_map(number).collect();
            all.near = there.iter().filter(|t| base != "zh" && t.0.split('_').next() == Some(base)).map(|t| t.1).collect();
        }
        for (k, v) in car.tree("FACETKEYS")? {
            for i in 0..le16(v, 4)? as usize {
                if le16(v, 6 + 4 * i)? as u32 == NAME {
                    all.ids.insert(k, le16(v, 8 + 4 * i)?);
                }
            }
        }
        for (k, v) in car.tree("RENDITIONS")? {
            let is = |kind: u32| kinds.iter().position(|&x| x == kind).map_or(Ok(0), |i| le16(k, 2 * i));
            let item = Item { kind: le16(v, 36)?, look: is(APPEARANCE)?, gamut: is(GAMUT)?, locale: is(LOCALE)?, direction: is(DIRECTION)?, v };
            all.items.entry(is(NAME)?).or_default().push(item);
        }
        Ok(all)
    }

    /// The one with this name's number, kind and look.
    fn one(&self, id: u16, kinds: &[u16], look: u16) -> Result<&Item<'a>> {
        spend(&self.looks, 1 + self.items.get(&id).map_or(0, |i| i.len()))?;
        let all: Vec<_> = self.items.get(&id).into_iter().flatten().filter(|i| kinds.contains(&i.kind) && i.look == look && i.gamut == 0).collect();
        let locale = self.languages.iter().copied().find(|l| all.iter().any(|i| i.locale == *l)).unwrap_or(0);
        ensure!(locale != 0 || all.iter().all(|i| !self.near.contains(&i.locale)), "an icon in the user's language as spoken elsewhere");
        let found: Vec<_> = all.into_iter().filter(|i| i.locale == locale).collect();
        ensure!(found.iter().all(|i| matches!(i.direction, 0 | 5)), "an icon with a drawing of its own for one direction of writing");
        ensure!(found.len() == 1, "{} parts of an icon under one name", found.len());
        Ok(found[0])
    }

    fn named(&self, name: &str, kinds: &[u16]) -> Result<&Item<'a>> {
        self.one(self.id(name)?, kinds, 0)
    }

    fn id(&self, name: &str) -> Result<u16> {
        self.ids.get(name.as_bytes()).copied().with_context(|| format!("no {name} in the catalogue"))
    }

    /// Whether a number belongs to the name `last`, in whatever folder.
    fn is_called(&self, id: u16, last: &str) -> Result<bool> {
        spend(&self.looks, self.ids.len())?;
        Ok(self.ids.iter().any(|(n, &i)| i == id && n.rsplit(|b| *b == b'/').next() == Some(last.as_bytes())))
    }

    fn color(&self, item: &Item) -> Result<Color> {
        let d = item.data()?;
        let n = le32(d, 12)?;
        let v = (0..n.min(4)).map(|i| Ok(f64::from_le_bytes(at(d, 16 + 8 * i)?))).collect::<Result<Vec<f64>>>()?;
        ensure!(v.iter().all(|v| v.abs() < 100.0), "a colour out of range");
        // the second byte says where the colour came from
        Ok(match (le32(d, 8)? & 0xFF, n, &v[..]) {
            (2 | 6, 2, &[w, a]) => [w, w, w, a].map(|v| v as f32),
            (1 | 4, 4, &[r, g, b, a]) => [r, g, b, a].map(|v| v as f32),
            (3, 4, &[r, g, b, a]) => svg::from_p3([r, g, b], a),
            (space, ..) => bail!("a colour of kind {space} with {n} numbers"),
        })
    }

    fn gradient(&self, item: &Item) -> Result<Gradient> {
        let d = item.data()?;
        ensure!(d.starts_with(b"ARGG"), "a gradient of another kind");
        let xy = [16, 20, 24, 28].map(|o| float(d, o));
        let [x0, y0, x1, y1] = xy;
        let mut g = Gradient { from: [x0?, y0?], to: [x1?, y1?], stops: vec![] };
        let mut o = 32;
        for _ in 0..le32(d, 4)? {
            let name = part(d, o + 8, le32(d, o + 4)?)?;
            g.stops.push((float(d, o)?, self.color(self.named(text(name)?, &[COLOR])?)?));
            o += 8 + name.len();
        }
        ensure!(!g.stops.is_empty() && g.stops.windows(2).all(|s| s[0].0 <= s[1].0), "a gradient without order");
        match le32(d, 8)? {
            // macOS makes the course itself, whatever other stops there are
            0 => g.stops = [0.0, 1.0].into_iter().zip(svg::automatic(g.stops[0].1)).collect(),
            1 => (),
            n => bail!("a gradient of kind {n}"),
        }
        Ok(g)
    }

    fn paint(&self, id: u16) -> Result<Paint> {
        let item = self.one(id, &[COLOR, GRADIENT], 0)?;
        if item.kind == COLOR {
            return Ok(Paint::Solid(self.color(item)?));
        }
        let mut g = self.gradient(item)?;
        // Two gradients are macOS' own and go by the name: other numbers in the file change nothing in a real Mac's picture, the
        // same numbers under another name do. These are measured from such pictures.
        for (name, greys) in [("system-light", [0.9964, 0.959]), ("system-dark", [0.1222, 0.0598])] {
            if self.is_called(id, name)? {
                g.stops = [0.0, 1.0].into_iter().zip(greys.map(|v| [v, v, v, 1.0])).collect();
            }
        }
        Ok(Paint::Gradient(g))
    }

    fn layer(&self, e: &Entry) -> Result<Layer> {
        ensure!(e.kind <= 1, "a layer of kind {}", e.kind);
        ensure!(e.blur == 0.0, "a blurred layer");
        let item = self.one(e.name, &[DRAWING, 10, 11, 12], 0)?;
        let fill = if e.fill.is_empty() { None } else { Some(self.paint(self.id(&e.fill)?)?) };
        let mut l = Layer {
            glass: e.kind == 1,
            frame: e.frame,
            view: [1.0; 2],
            mirrored: self.from_right && item.direction == 5,
            blend: e.blend,
            opacity: e.opacity,
            fill,
            ..Default::default()
        };
        if item.kind != DRAWING {
            ensure!(!l.mirrored, "a picture to be turned around");
            let (w, h) = (le32(item.v, 12)?, le32(item.v, 16)?);
            ensure!((1..=4096).contains(&w) && (1..=4096).contains(&h), "a layer of {w} x {h} pixels");
            spend(&self.room, w * h * size_of::<Color>())?;
            let px = picture(w, h, item.v)?;
            ensure!(matches!(at::<1>(item.v, 28)?[0] & 15, 1 | 2 | 4 | 6), "a layer in other colours");
            l.picture = Some(anathema_icondraw::Picture { width: w, px });
            return Ok(l);
        }
        let d = item.data()?;
        let d = d.get(12..).context("the catalogue ends too early")?;
        let mut raw = vec![];
        if d.starts_with(b"bvx") {
            inflate(d, &mut raw, 1 << 22).context("a drawing too large, or broken")?;
        } else {
            ensure!(d.len() <= 1 << 22, "a drawing too large");
            raw.extend(d);
        }
        spend(&self.room, raw.len())?;
        (l.view, l.paths) = svg::read(text(&raw)?, at::<1>(item.v, 28)?[0] & 15)?;
        fn long(paths: &[Path]) -> usize {
            let one = |p: &Path| {
                let inside = match &p.paint {
                    Paint::Group(inside, mask) => long(inside) + mask.as_ref().map_or(0, |m| long(&m.0)),
                    _ => 0,
                };
                size_of::<Path>() + p.outline.d.len() + p.clips.iter().map(|c| size_of::<Outline>() + c.d.len()).sum::<usize>() + inside
            };
            paths.iter().map(one).sum()
        }
        spend(&self.room, long(&l.paths))?;
        ensure!(l.fill.is_none() || !masked(&l.paths), "a mask in a layer of one colour");
        Ok(l)
    }
}

/// Whether something is painted through a mask that isn't empty.
fn masked(paths: &[Path]) -> bool {
    paths.iter().any(|p| matches!(&p.paint, Paint::Group(inside, m) if masked(inside) || m.as_ref().is_some_and(|m| !m.0.is_empty())))
}

/// What an icon can ask for that `anathema_icondraw` doesn't do, or does without anybody having compared it with a real Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unhandled {
    /// No look of its own for light, or two: which one macOS takes then hasn't been seen.
    LightLook,
}

impl std::fmt::Display for Unhandled {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Unhandled::LightLook => "no single light look",
        })
    }
}

/// The layers of the icon `name` in its light look and for the system's language ("de", "zh-Hant"), for `anathema_icondraw::draw`. None if there is no layered icon under
/// this name; an error if there is something in it that isn't known or isn't handled, so that macOS has to draw it.
pub fn layered(b: &[u8], name: &str, language: &str) -> Result<Option<Icon>> {
    layered_in(b, name, Look::Light, language)
}

/// The same in any look. An icon without layers keeps its finished picture in the dark look too.
pub fn layered_in(b: &[u8], name: &str, look: Look, language: &str) -> Result<Option<Icon>> {
    let Some((icon, not)) = layered_in_and_unhandled(b, name, look, language)? else { return Ok(None) };
    let not: Vec<String> = not.iter().map(|n| n.to_string()).collect();
    ensure!(not.is_empty(), "not drawn like macOS does yet: {}", not.join(", "));
    Ok(Some(icon))
}

/// The light look with what will be drawn differently from macOS.
#[cfg(test)]
fn layered_and_unhandled(b: &[u8], name: &str, language: &str) -> Result<Option<(Icon, BTreeSet<Unhandled>)>> {
    layered_in_and_unhandled(b, name, Look::Light, language)
}

/// For a caller who knows better which pictures are good enough: with what will be drawn differently from macOS.
pub fn layered_in_and_unhandled(b: &[u8], name: &str, wanted: Look, language: &str) -> Result<Option<(Icon, BTreeSet<Unhandled>)>> {
    let all = Items::new(&Car::new(b)?, language)?;
    let Some(&id) = all.ids.get(name.as_bytes()) else { return Ok(None) };
    // Light is 8 in an app made with AppKit (NSAppearanceNameAqua) and 4 in one made with UIKit (UIAppearanceLight). macOS calls
    // the second kind platform 2 and only looks its icon up by the other name: under each other's names a real Mac draws the
    // same bytes. 0 is for every look. Dark is 1 in both (NSAppearanceNameDarkAqua, UIAppearanceDark), and 10 is
    // for all looks that change the colours.
    let has = |look: u16| all.items.get(&id).is_some_and(|i| i.iter().any(|i| i.kind == STACK && i.look == look));
    let light = [8, 4, 0].into_iter().find(|&l| has(l));
    let mut not = BTreeSet::new();
    let look = match wanted {
        Look::Light => {
            let Some(look) = light else { return Ok(None) };
            if look == 0 || has(8) && has(4) {
                not.insert(Unhandled::LightLook);
            }
            look
        }
        _ => {
            let own = if wanted == Look::Dark { 1 } else { 10 };
            if !has(own) {
                let any = all.items.get(&id).is_some_and(|i| i.iter().any(|i| i.kind == STACK));
                ensure!(!any, "an icon with layers, but none for this look");
                return Ok(None);
            }
            own
        }
    };
    let stack = all.one(id, &[STACK], look)?;
    stack.nothing_unknown()?;
    let light = stack.list(LIGHT)?;
    // catalogues made before there was a lens say nothing about it; a real Mac draws them without one
    let lens = stack.lists()?.into_iter().find(|l| l.0 == LENS).map(|l| l.1);
    let mut groups = entries(stack)?.into_iter();
    let first = groups.next().context("an icon without layers")?;
    let background = match all.paint(first.name)? {
        // from top to bottom, whatever the file says: a real Mac draws the same bytes for any direction and length
        Paint::Gradient(g) => Gradient { from: [0.0; 2], to: [0.0, 1.0], ..g },
        Paint::Solid(c) => Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, c)] },
        _ => bail!("a background of another kind"),
    };
    let mut icon = Icon { look: wanted, background: Some(background), groups: vec![] };
    for (i, e) in groups.enumerate() {
        let (l, b) = (8 + 20 * (i + 1), 8 + 12 * (i + 1));
        let group = all.one(e.name, &[GROUP], look)?;
        group.nothing_unknown()?;
        let (specular, placement) = (le32(light, l)?, le32(light, l + 16)?);
        ensure!(specular <= 1 && placement <= 2, "light of kind {specular}, {placement}");
        if let Some(lens) = lens {
            ensure!(le32(lens, b + 8)? == 0, "a lens of another kind");
        }
        ensure!(matches!(e.kind, 0 | 2), "a group of kind {}", e.kind);
        icon.groups.push(Group {
            blend: e.blend,
            opacity: e.opacity,
            translucency: float(light, l + 4)?,
            blur: e.blur,
            shadow: match le32(light, l + 8)? {
                0 => Shadow::None,
                2 => Shadow::Colored,
                3 => Shadow::Neutral,
                n => bail!("a shadow of kind {n}"),
            },
            shadow_opacity: float(light, l + 12)?,
            edges: specular != 0,
            by_element: e.kind != 0,
            dark_inside: placement == 1,
            dark_outside: placement == 2,
            lens: lens.map_or(Ok([0.0; 2]), |l| Ok::<_, anyhow::Error>([float(l, b)?, float(l, b + 4)?]))?,
            layers: entries(group)?.iter().map(|e| all.layer(e)).collect::<Result<_>>()?,
        });
    }
    Ok(Some((icon, not)))
}

/// What `b` holds behind what `out` has already, at most `limit` bytes of it: a small file can say it's endlessly large.
pub(super) fn inflate(b: &[u8], out: &mut Vec<u8>, limit: usize) -> Result<()> {
    struct Room<'a>(&'a mut Vec<u8>, usize);
    impl std::io::Write for Room<'_> {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            if self.0.len() + b.len() > self.1 {
                return Err(std::io::Error::other("a picture larger than it says"));
            }
            self.0.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let end = out.len() + limit;
    lzfse_rust::LzfseRingDecoder::default().decode(&mut &b[..], &mut Room(out, end)).map_err(|e| anyhow::anyhow!("lzfse: {e}"))?;
    Ok(())
}

/// A picture that is only packed, whole or in pieces.
fn unpacked(d: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut raw = vec![];
    if d.get(16..20) != Some(b"KCBC") {
        inflate(part(d, 16, le32(d, 12)?)?, &mut raw, limit)?;
        return Ok(raw);
    }
    let mut o = 16;
    while d.get(o..o + 4) == Some(b"KCBC") {
        let len = le32(d, o + 16)?;
        let left = limit - raw.len();
        inflate(part(d, o + 20, len)?, &mut raw, left)?;
        o += 20 + len;
    }
    Ok(raw)
}

/// The same for a picture packed with gzip, as catalogues for older systems have them.
fn gunzipped(b: &[u8], limit: usize) -> Result<Vec<u8>> {
    let mut raw = vec![];
    flate2::read::GzDecoder::new(b).take(limit as u64 + 1).read_to_end(&mut raw).context("gzip")?;
    ensure!(raw.len() <= limit, "a picture larger than it says");
    Ok(raw)
}

pub(super) fn picture(width: usize, height: usize, v: &[u8]) -> Result<Vec<[f32; 4]>> {
    let format: [u8; 4] = at(v, 24)?;
    let d = part(v, 184 + le32(v, 168)?, le32(v, 180)?)?;
    let compression = le32(d, 8)?;
    let size = match &format {
        b"BGRA" => 4,
        b" 8AG" => 2,
        b"WBGR" => 8,
        f => bail!("a picture of kind {}", f.escape_ascii()),
    };
    #[cfg(feature = "packed")]
    if compression == PACKED {
        return packed_picture(width, height, size, at::<1>(v, 28)?[0] & 15, d);
    }
    ensure!(matches!(compression, 2 | 4), "a picture compressed in way {compression}: not described");
    // what they mean is only known for the packed way
    ensure!(size != 8, "a picture with 16 bits a colour: not described");
    // rows may be padded, never by more than a tenth
    let limit = width * height * size * 11 / 10 + 65536;
    let raw = match compression {
        2 => gunzipped(part(d, 16, le32(d, 12)?)?, limit)?,
        _ => unpacked(d, limit)?,
    };
    let row = raw.len() / height;
    ensure!(row >= width * size, "a picture smaller than it says");
    let n = |b: u8| b as f32 / 255.0;
    Ok(raw
        .chunks_exact(row)
        .take(height)
        .flat_map(|r| r[..width * size].chunks_exact(size))
        .map(|p| match size {
            4 => [n(p[2]), n(p[1]), n(p[0]), n(p[3])],
            _ => [n(p[0]), n(p[0]), n(p[0]), n(p[1])],
        })
        .collect())
}

/// The way of packing that packed.rs reads.
#[cfg(feature = "packed")]
const PACKED: usize = 11;

/// The blocks of a picture packed in that way, from top to bottom, before anything is unpacked. Seen in the catalogues of 27.3: a
/// tall picture is in several pieces, and before each block stand a 1, the kind of its pixels (the number the block has too, 20
/// for 16 bits a colour), its length and a 0. A block that says fewer rows than its piece has goes on after its stream with the
/// length and the stream of the next so many rows, without a second head: that keeps every stream below 2 MB unpacked. packed.rs
/// only knows one block and doesn't mind what follows it, so here the rows have to add up to the picture's and every byte has to
/// belong to something: half a picture must not pass for one.
#[cfg(feature = "packed")]
fn blocks(width: usize, height: usize, d: &[u8]) -> Result<Vec<Vec<u8>>> {
    let mut pieces = vec![];
    if d.get(16..20) == Some(b"KCBC") {
        let mut o = 16;
        while o < d.len() {
            ensure!((part(d, o, 4)?, le32(d, o + 4)?, le32(d, o + 8)?) == (&b"KCBC"[..], 0, 0), "a packed picture with something between its pieces");
            let len = le32(d, o + 16)?;
            pieces.push((part(d, o + 20, len)?, le32(d, o + 12)?));
            o += 20 + len;
        }
        ensure!(pieces.len() == le32(d, 12)?, "a packed picture with a piece missing or one too many");
    } else {
        ensure!(d.len() == 16 + le32(d, 12)?, "a packed picture with something after it");
        pieces.push((&d[16..], height));
    }
    let (mut all, mut left) = (vec![], height);
    for (b, rows) in pieces {
        ensure!(
            (le32(b, 0)?, le32(b, 4)?, le32(b, 12)?) == (1, part(b, 23, 1)?[0].into(), 0) && b.len() == le32(b, 8)? + 16,
            "a packed picture with another head"
        );
        let b = &b[16..];
        let strip = le16(b, 10)? as usize;
        ensure!(le16(b, 8)? as usize == width && 0 < strip && strip <= rows && rows <= left, "a packed picture of another size than it says");
        left -= rows;
        let (form, mut o, mut rows) = (b[4], 12, rows);
        ensure!(strip == rows || matches!(form, 2 | 3), "a packed picture in strips of form {form}");
        // the pixels as they are: packed.rs knows their length
        if form == 1 {
            all.push(b.to_vec());
            continue;
        }
        while rows > 0 {
            let n = strip.min(rows);
            // colours come before the stream
            let from = o + if form == 4 { 4 + 4 * le16(b, 12)? as usize } else { 0 };
            let stream = part(b, from, 4 + le32(b, from)?)?;
            ensure!(stream.ends_with(b"bvx$") || stream.ends_with(&[6, 0, 0, 0, 0, 0, 0, 0]), "a packed picture with something after a stream");
            all.push([&b[..10], &(n as u16).to_le_bytes(), &b[o..from], stream].concat());
            (o, rows) = (from + stream.len(), rows - n);
        }
        ensure!(o == b.len(), "a packed picture with more in it than it says");
    }
    ensure!(left == 0, "a packed picture with rows missing");
    Ok(all)
}

/// The same for a picture packed in that way. `size` and `space` are what the catalogue says about the pixels.
#[cfg(feature = "packed")]
fn packed_picture(width: usize, height: usize, size: usize, space: u8, d: &[u8]) -> Result<Vec<[f32; 4]>> {
    let blocks = blocks(width, height, d)?;
    let mut px = Vec::with_capacity(width * height);
    for block in blocks {
        let p = packed::unpack(&block)?;
        let n = |b: u8| b as f32 / 255.0;
        match (size, p.kind, &p.pixels) {
            (4, packed::Kind::Rgba8, packed::Pixels::U8(v)) => px.extend(v.chunks_exact(4).map(|p| [n(p[2]), n(p[1]), n(p[0]), n(p[3])])),
            (2, packed::Kind::GreyAlpha8, packed::Pixels::U8(v)) => px.extend(v.chunks_exact(2).map(|p| [n(p[0]), n(p[0]), n(p[0]), n(p[1])])),
            // red first; below 0 and above 1 are colours sRGB doesn't have, which is why a colour can be more than its opacity. It is
            // multiplied already all the same: macOS 27.3 gives the 43 such pictures of its own apps out number for number as stored
            (8, packed::Kind::Rgba16, packed::Pixels::F16(v)) => {
                ensure!(space == 4, "a picture with 16 bits a colour in colours of kind {space}");
                let f = |h: u16| half::finite(h).context("a colour that is no number");
                for p in v.chunks_exact(4) {
                    let a = f(p[3])?;
                    ensure!((0.0..=1.0).contains(&a), "an opacity out of range");
                    px.push([f(p[0])?, f(p[1])?, f(p[2])?, a]);
                }
            }
            (_, kind, _) => bail!("a packed picture of kind {kind:?} where the catalogue says {size} bytes a pixel"),
        }
    }
    ensure!(px.len() == width * height, "a packed picture of another size than it says");
    Ok(px)
}

/// A part of a catalogue for tests: what it is, its size, how it's described and what it holds.
#[cfg(test)]
pub(super) fn made_item(kind: u16, side: usize, lists: &[(usize, Vec<u8>)], data: &[u8]) -> Vec<u8> {
    let about: Vec<u8> = lists.iter().flat_map(|(tag, l)| [&(*tag as u32).to_le_bytes(), &(l.len() as u32).to_le_bytes(), &l[..]].concat()).collect();
    let mut v = vec![0u8; 184];
    v[..4].copy_from_slice(b"ISTC");
    v[12..16].copy_from_slice(&(side as u32).to_le_bytes());
    v[16..20].copy_from_slice(&(side as u32).to_le_bytes());
    v[24..28].copy_from_slice(b"BGRA");
    v[28] = 1;
    v[36..38].copy_from_slice(&kind.to_le_bytes());
    v[168..172].copy_from_slice(&(about.len() as u32).to_le_bytes());
    v[180..184].copy_from_slice(&(data.len() as u32).to_le_bytes());
    v.extend(about);
    v.extend(data);
    v
}

/// A picture as a catalogue holds it.
#[cfg(test)]
fn made_pixels(side: usize, bgra: impl Fn(usize, usize) -> [u8; 4]) -> Vec<u8> {
    let raw: Vec<u8> = (0..side * side).flat_map(|i| bgra(i % side, i / side)).collect();
    let mut packed = vec![];
    lzfse_rust::encode_bytes(&raw, &mut packed).unwrap();
    [b"MLEC".as_slice(), &[0; 4], &4u32.to_le_bytes(), &(packed.len() as u32).to_le_bytes(), &packed].concat()
}

/// A catalogue for tests: the parts of a key, the names with their numbers, and what is in it by its key.
#[cfg(test)]
fn made_catalogue(kinds: &[u32], languages: &[(&str, u16)], names: &[(&str, u16)], items: &[(Vec<u16>, Vec<u8>)]) -> Vec<u8> {
    let le = |v: &[u16]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    let numbers: Vec<u8> = kinds.iter().flat_map(|k| k.to_le_bytes()).collect();
    let mut blocks = vec![vec![], [b"tmfk".as_slice(), &[0; 4], &(kinds.len() as u32).to_le_bytes(), &numbers].concat()];
    let mut tree = |pairs: Vec<(Vec<u8>, Vec<u8>)>| {
        let first = blocks.len() as u32;
        blocks.push([b"tree".as_slice(), &1u32.to_be_bytes(), &(first + 1).to_be_bytes()].concat());
        let mut p = [1u16.to_be_bytes(), (pairs.len() as u16).to_be_bytes()].concat();
        p.extend([0u8; 8]);
        for i in 0..pairs.len() as u32 {
            p.extend((first + 2 + 2 * i).to_be_bytes());
            p.extend((first + 3 + 2 * i).to_be_bytes());
        }
        blocks.push(p);
        blocks.extend(pairs.into_iter().flat_map(|(k, v)| [v, k]));
        first
    };
    let languages = tree(languages.iter().map(|(n, id)| (n.as_bytes().to_vec(), le(&[*id]))).collect());
    let names = tree(names.iter().map(|(n, id)| (n.as_bytes().to_vec(), le(&[0, 0, 1, NAME as u16, *id]))).collect());
    let items = tree(items.iter().map(|(k, v)| (le(k), v.clone())).collect());
    let mut b = vec![0u8; 512];
    b[..8].copy_from_slice(b"BOMStore");
    let mut index = (blocks.len() as u32).to_be_bytes().to_vec();
    for x in &blocks {
        index.extend((b.len() as u32).to_be_bytes());
        index.extend((x.len() as u32).to_be_bytes());
        b.extend(x);
    }
    let mut vars = 4u32.to_be_bytes().to_vec();
    for (i, n) in [(1u32, "KEYFORMAT"), (languages, "LOCALIZATIONKEYS"), (names, "FACETKEYS"), (items, "RENDITIONS")] {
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

/// A catalogue with one picture and the names given, for tests: nothing of Apple's is needed for them.
#[cfg(test)]
pub(crate) fn made(name: &str, side: usize, layers_locale: u16, bgra: impl Fn(usize, usize) -> [u8; 4]) -> Vec<u8> {
    made_catalogue(
        &[NAME, LOCALE, GAMUT],
        &[],
        &[(name, 77), (&format!("{name}_Assets/letters"), 5)],
        &[(vec![77, 0, 0], made_item(12, side, &[], &made_pixels(side, bgra))), (vec![5, layers_locale, 0], made_item(DRAWING, side, &[], b""))],
    )
}

/// A layered icon as in `tests`, for the look it is given; for others' tests.
#[cfg(test)]
pub fn made_layers(look: u16) -> Vec<u8> {
    tests::made_layers(look, tests::SQUARE, 0)
}

/// A catalogue with pictures of 20 and 40 pixels in one of 100 for `small` devices, and one of 512 for the App Store. The one
/// of 20 is green with its upper half white, the one of 40 blue, the store's and what no part is red.
#[cfg(test)]
pub(crate) fn made_small(small: u16, change: impl Fn(&mut Vec<u8>)) -> Vec<u8> {
    let sheet = made_pixels(100, |x, y| match (x, y) {
        (10..30, 5..15) => [255; 4],
        (10..30, 15..25) => [0, 255, 0, 255],
        (50..90, 30..70) => [255, 0, 0, 255],
        _ => [0, 0, 255, 255],
    });
    let link = |side: u32, x: u32, from_below: u32| {
        let mut l = [0, 0, x, from_below, side, side].map(u32::to_le_bytes).concat();
        l.extend([12, 0, 16, 0, 0, 0]);
        l.extend([1, 9, 2, 181, IDIOM as u16, small, 0, 0].iter().flat_map(|v| v.to_le_bytes()));
        change(&mut l);
        let mut v = made_item(LINKED, side as usize, &[(LINK, l)], b"");
        v[20..24].copy_from_slice(&100u32.to_le_bytes());
        v
    };
    let store = made_item(12, 512, &[], &made_pixels(512, |_, _| [0, 0, 255, 255]));
    made_catalogue(
        &[IDIOM, 9, NAME, 1, 2],
        &[],
        &[("AppIcon", 77)],
        &[
            (vec![small, 0, 0, 9, 181], made_item(SHEET, 100, &[], &sheet)),
            (vec![small, 1, 77, 85, 220], link(20, 10, 75)),
            (vec![small, 2, 77, 85, 220], link(40, 50, 30)),
            (vec![6, 3, 77, 85, 220], store),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layered(b: &[u8], name: &str) -> Result<Option<Icon>> {
        super::layered(b, name, "en")
    }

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

    /// The rule is from a real Mac's pictures of Screen Time.
    #[test]
    fn an_ipads_pictures_go_by_size() {
        let s = sized(&made_small(2, |_| ()), "AppIcon").unwrap().unwrap();
        let of = |points, scale| {
            let size = Size { points, scale, margin: true };
            let icon = s.icon(size).unwrap();
            let p = icon.groups[0].layers[0].picture.clone().unwrap();
            assert_eq!((p.width, p.px.len()), (size.square(), size.square() * size.square()));
            // the weights add up to 1 only nearly
            [p.width / 4, p.width * 3 / 4].map(|y| p.px[p.width * y + p.width / 2].map(|v| (v * 255.0).round() as u8))
        };
        let (white, green, blue) = ([255; 4], [0, 255, 0, 255], [0, 0, 255, 255]);
        assert_eq!((of(16, 1), of(18, 1)), ([white, green], [white, green]), "the smallest that is large enough");
        assert_eq!(of(24, 1), [blue, blue], "20 is too small");
        assert_eq!((of(128, 1), of(512, 1)), ([blue, blue], [blue, blue]), "the largest, but not the App Store's");
        assert_eq!(of(16, 2), [blue, blue], "none of this scale");
    }

    #[test]
    fn pictures_for_other_devices_are_left_to_macos() {
        assert!(sized(&made_small(1, |_| ()), "AppIcon").is_err(), "an iPhone's");
        assert!(sized(&made("AppIcon", 512, 0, |_, _| [255; 4]), "AppIcon").unwrap().is_none(), "for all devices");
        assert!(sized(&made_small(2, |_| ()), "Other").unwrap().is_none());
        // a part beyond the edge, one far beyond, an empty one, one of another picture, and a list that ends early
        let broken: [fn(&mut Vec<u8>); 5] = [|l| l[8] = 81, |l| l[8..16].fill(255), |l| l[16..24].fill(0), |l| l[36] = 8, |l| l.truncate(33)];
        for b in broken {
            assert!(sized(&made_small(2, b), "AppIcon").is_err());
        }
    }

    /// Made smaller by three, macOS shows every third pixel as it is and doesn't mix in the ones between.
    #[test]
    fn an_ipads_pictures_are_sampled() {
        let p = Picture { side: 6, px: (0..36).map(|i| if i % 3 == 1 { [1.0; 4] } else { [0.0, 0.0, 0.0, 1.0] }).collect() };
        assert_eq!(resampled(&p, 2), [[1.0; 4]; 4]);
        assert_eq!(resampled(&p, 6), p.px);
        // between two pixels: 9/16 of the nearer ones each, less 1/16 of the outer ones
        let p = Picture { side: 4, px: (0..16).map(|i| [[0.0, 0.5, 0.5, 1.0][i % 4]; 4]).collect() };
        let half = resampled(&p, 2);
        assert_eq!(half[0][0], 0.5 * 9.0 / 16.0 - 0.5 / 16.0);
    }

    /// Found with broken files: under 1 KB, and the memory was full.
    #[test]
    fn a_catalogue_that_never_ends_is_an_error() {
        let good = made("AppIcon", 512, 0, |_, _| [0; 4]);
        let be = |b: &[u8], o: usize| u32::from_be_bytes(b[o..o + 4].try_into().unwrap()) as usize;
        let index = be(&good, 16);
        // the page of names: block 5, behind KEYFORMAT, the two of the languages and the head of the tree
        let page = be(&good, index + 4 + 8 * 5);
        for count in [be(&good, index) as u32, u32::MAX] {
            let mut b = good.clone();
            b[index..index + 4].copy_from_slice(&count.to_be_bytes());
            assert!(icon(&b, "AppIcon").is_ok_and(|p| p.is_some()), "the count alone does no harm");
            b[page + 4..page + 8].copy_from_slice(&5u32.to_be_bytes()); // the page itself is its next one
            for e in [icon(&b, "AppIcon").err().unwrap(), layered(&b, "AppIcon").err().unwrap()] {
                assert!(["more in the catalogue than it has", "a circle in the catalogue"].contains(&&e.to_string()[..]), "{e:#}");
            }
        }
    }

    /// A picture in a way or of a kind we don't read makes the icon one for macOS, nothing worse.
    #[test]
    fn a_picture_in_an_unknown_way_is_an_error() {
        let v = |way: u32| [&b"MLEC"[..], &[0; 4], &way.to_le_bytes(), &4u32.to_le_bytes(), &[0; 4]].concat();
        // 11 is read, if the reader is there
        for way in [9, 11].into_iter().filter(|w| *w == 9 || cfg!(not(feature = "packed"))) {
            let e = picture(512, 512, &made_item(12, 512, &[], &v(way))).unwrap_err().to_string();
            assert_eq!(e, format!("a picture compressed in way {way}: not described"));
        }
        let mut packed = vec![];
        lzfse_rust::encode_bytes(&[0; 8], &mut packed).unwrap();
        let d = [&b"MLEC"[..], &[0; 4], &4u32.to_le_bytes(), &(packed.len() as u32).to_le_bytes(), &packed].concat();
        let mut wide = made_item(12, 1, &[], &d);
        wide[24..28].copy_from_slice(b"WBGR");
        assert_eq!(picture(1, 1, &wide).unwrap_err().to_string(), "a picture with 16 bits a colour: not described");
    }

    /// Heads as they stand in the catalogues of 27.3, copied from there and not made by this file: the shortest block of every kind and
    /// form. All 2,968 packed pictures of 125 catalogues have the kind twice, in the second number and in the block (kind 2 1,744
    /// times, 4 1,177, 18 4, 20 43).
    #[cfg(feature = "packed")]
    #[test]
    fn heads_from_real_catalogues() {
        #[rustfmt::skip]
        let heads: [[u8; 28]; 8] = [
            [1, 0, 0, 0, 2, 0, 0, 0, 0x34, 0, 0, 0, 0, 0, 0, 0, b'd', b'm', b'p', b'2', 2, 1, 10, 2, 0x10, 0, 0x05, 0],
            [1, 0, 0, 0, 2, 0, 0, 0, 0x21, 0, 0, 0, 0, 0, 0, 0, b'd', b'm', b'p', b'2', 3, 1, 10, 2, 0x01, 0, 0x30, 0],
            [1, 0, 0, 0, 4, 0, 0, 0, 0x05, 1, 0, 0, 0, 0, 0, 0, b'd', b'm', b'p', b'2', 2, 1, 10, 4, 0x2c, 0, 0x06, 0],
            [1, 0, 0, 0, 4, 0, 0, 0, 0x18, 4, 0, 0, 0, 0, 0, 0, b'd', b'm', b'p', b'2', 3, 1, 10, 4, 0x20, 0, 0x20, 0],
            [1, 0, 0, 0, 4, 0, 0, 0, 0x5f, 0, 0, 0, 0, 0, 0, 0, b'd', b'm', b'p', b'2', 4, 1, 10, 4, 0x2c, 0, 0x2c, 0],
            [1, 0, 0, 0, 18, 0, 0, 0, 0x98, 1, 0, 0, 0, 0, 0, 0, b'd', b'm', b'p', b'2', 2, 1, 10, 18, 0xc6, 0, 0x7c, 0],
            [1, 0, 0, 0, 20, 0, 0, 0, 0xc4, 8, 0, 0, 0, 0, 0, 0, b'd', b'm', b'p', b'2', 2, 1, 10, 20, 0xf6, 0, 0x54, 0],
            [1, 0, 0, 0, 20, 0, 0, 0, 0xb4, 2, 0, 0, 0, 0, 0, 0, b'd', b'm', b'p', b'2', 3, 1, 10, 20, 0x3c, 0, 0x3c, 0],
        ];
        for head in heads {
            let (width, height, len) = (le16(&head, 24).unwrap().into(), le16(&head, 26).unwrap().into(), le32(&head, 8).unwrap());
            // what follows is ours: no colours in the table, a stream of nothing but its end
            let table: &[u8] = if head[20] == 4 { &[0, 0, 0, 0] } else { &[] };
            let n = len - 12 - table.len() - 4;
            let b = [&head[..], table, &(n as u32).to_le_bytes(), &vec![0; n - 4], b"bvx$"].concat();
            let d = [&b"MLEC"[..], &[0; 4], &11u32.to_le_bytes(), &(b.len() as u32).to_le_bytes(), &b].concat();
            let read = blocks(width, height, &d).unwrap_or_else(|e| panic!("kind {} form {}: {e:#}", head[23], head[20]));
            assert_eq!((read.len(), &read[0][..12]), (1, &head[16..]));
        }
    }

    /// The packed way: the catalogue and the blocks have to say the same, and the numbers come out in the order the drawing takes.
    #[cfg(feature = "packed")]
    #[test]
    fn a_packed_picture() {
        let framed = |b: &[u8]| [&[1u32, b[7].into(), b.len() as u32, 0].iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>()[..], b].concat();
        let block =
            |kind: u8, (w, h): (u16, u16), pixels: &[u8]| framed(&[&b"dmp2\x01\x01\x0a"[..], &[kind], &w.to_le_bytes(), &h.to_le_bytes(), pixels].concat());
        let payload = |n: usize, d: &[u8]| [&b"MLEC"[..], &[0; 4], &11u32.to_le_bytes(), &(n as u32).to_le_bytes(), d].concat();
        let tall = |rows: u32, b: &[u8]| [&b"KCBC"[..], &[0; 8], &rows.to_le_bytes(), &(b.len() as u32).to_le_bytes(), b].concat();
        let read_raw = |format: &[u8; 4], space: u8, (w, h): (usize, usize), d: &[u8]| {
            let mut v = made_item(12, 1, &[], d);
            v[24..28].copy_from_slice(format);
            v[28] = space;
            picture(w, h, &v).map_err(|e| e.to_string())
        };
        let read = |format: &[u8; 4], space: u8, (w, h): (usize, usize), blocks: &[Vec<u8>]| {
            let d = match blocks {
                [one] => payload(one.len(), one),
                _ => payload(blocks.len(), &blocks.iter().zip([1, 2]).flat_map(|(b, rows)| tall(rows, b)).collect::<Vec<u8>>()),
            };
            read_raw(format, space, (w, h), &d)
        };
        let one = |format, space, b: Vec<u8>| read(format, space, (1, 1), &[b]).map(|p| p[0]);
        let red = block(4, (1, 1), &[51, 102, 153, 255]);
        assert_eq!(one(b"BGRA", 1, red.clone()).unwrap(), [0.6, 0.4, 0.2, 1.0]);
        assert_eq!(one(b" 8AG", 2, block(2, (1, 1), &[51, 102])).unwrap(), [0.2, 0.2, 0.2, 0.4]);
        // 1.5, -0.25, 1 at half opacity: outside sRGB, and as they are
        let wide: Vec<u8> = [0x3e00u16, 0xb400, 0x3c00, 0x3800].iter().flat_map(|h| h.to_le_bytes()).collect();
        assert_eq!(one(b"WBGR", 4, block(20, (1, 1), &wide)).unwrap(), [1.5, -0.25, 1.0, 0.5]);
        assert_eq!(one(b"WBGR", 3, block(20, (1, 1), &wide)).unwrap_err(), "a picture with 16 bits a colour in colours of kind 3");
        for (at, half, error) in
            [(6, 0x4000u16, "an opacity out of range"), (0, 0x7e00, "a colour that is no number"), (6, 0x7c00, "a colour that is no number")]
        {
            let mut wide = wide.clone();
            wide[at..at + 2].copy_from_slice(&half.to_le_bytes());
            assert_eq!(one(b"WBGR", 4, block(20, (1, 1), &wide)).unwrap_err(), error);
        }
        // from top to bottom, and neither more rows nor fewer
        let two = block(4, (1, 2), &[0, 0, 0, 0, 255, 0, 0, 255]);
        let rows = read(b"BGRA", 1, (1, 3), &[red.clone(), two.clone()]).unwrap();
        assert_eq!(rows, [[0.6, 0.4, 0.2, 1.0], [0.0; 4], [0.0, 0.0, 1.0, 1.0]]);
        let size = "a packed picture of another size than it says";
        assert_eq!(read(b"BGRA", 1, (1, 4), &[red.clone(), two.clone()]).unwrap_err(), "a packed picture with rows missing");
        assert_eq!(read(b"BGRA", 1, (1, 2), &[red.clone(), two.clone()]).unwrap_err(), size);
        assert_eq!(read(b"BGRA", 1, (2, 1), &[red.clone()]).unwrap_err(), size);
        // a block goes on in strips: two rows, two, one; each stream is the pixels as they are, and an end
        let strip = |rows: &[u8]| {
            let data: Vec<u8> = rows.iter().flat_map(|n| [*n, 0, 0, 255]).collect();
            [&(data.len() as u32 + 9).to_le_bytes()[..], &[0xe0 + data.len() as u8], &data, &[6, 0, 0, 0, 0, 0, 0, 0]].concat()
        };
        let strips = |form: u8, all: &[&[u8]]| {
            let b: Vec<u8> = all.iter().flat_map(|s| strip(s)).collect();
            framed(&[&b"dmp2"[..], &[form, 1, 10, 4, 1, 0, 2, 0], &b].concat())
        };
        let all: [&[u8]; 3] = [&[0, 51], &[102, 153], &[255]];
        let blue: Vec<f32> = read(b"BGRA", 1, (1, 5), &[strips(3, &all)]).unwrap().iter().map(|p| p[2]).collect();
        assert_eq!(blue, [0.0, 0.2, 0.4, 0.6, 1.0]);
        assert_eq!(read(b"BGRA", 1, (1, 4), &[strips(3, &all)]).unwrap_err(), "a packed picture with more in it than it says");
        assert!(read(b"BGRA", 1, (1, 6), &[strips(3, &all)]).is_err());
        assert_eq!(read(b"BGRA", 1, (1, 5), &[strips(4, &all)]).unwrap_err(), "a packed picture in strips of form 4");
        assert_eq!(read(b"BGRA", 1, (1, 5), &[strips(1, &all)]).unwrap_err(), "a packed picture in strips of form 1");

        // whatever its form and kind, a picture is all there and nothing else, or refused. Here each stands in one block of two
        // rows, in two pieces of them, and (forms 2 and 3) in two strips
        let lz = |raw: &[u8]| {
            let z = crate::lzvn_enc::encode(raw, raw.len() * 2 + 64).unwrap();
            [&(z.len() as u32).to_le_bytes()[..], &z].concat()
        };
        for (format, space, kind, size, planes) in [(b"BGRA", 1, 4u8, 4u32, 240), (b" 8AG", 2, 2, 2, 112), (b"WBGR", 4, 20, 8, 240)] {
            // colours from a table are only known for one kind
            for form in 1..=if kind == 4 { 4u8 } else { 3 } {
                let row = 16 * size as usize;
                let stream = match form {
                    1 => vec![0; 2 * row],
                    3 => lz(&vec![0; 2 * row]),
                    2 => lz(&vec![0; planes]),
                    _ => [&[1, 0, 4, 0, 0, 0, 0, 0][..], &lz(&[0; 32])].concat(),
                };
                let block = |streams: &[&[u8]]| framed(&[&b"dmp2"[..], &[form, 1, 10, kind, 16, 0, 2, 0], &streams.concat()].concat());
                let whole = block(&[&stream]);
                let get = |h: usize, d: Vec<u8>| read_raw(format, space, (16, h), &d);
                let what = format!("form {form} kind {kind}");
                assert_eq!(get(2, payload(whole.len(), &whole)).expect(&what).len(), 32);
                let two = [tall(2, &whole), tall(2, &whole)].concat();
                assert_eq!(get(4, payload(2, &two)).expect(&what).len(), 64);
                // one part missing, one too many
                assert!(get(4, payload(whole.len(), &whole)).is_err(), "{what}: half a picture");
                assert!(get(1, payload(whole.len(), &whole)).is_err(), "{what}: more than the picture");
                assert!(get(4, payload(1, &tall(2, &whole))).is_err(), "{what}: a piece missing");
                assert!(get(4, payload(2, &tall(2, &whole))).is_err(), "{what}: a piece missing that is counted");
                assert!(get(6, payload(2, &two)).is_err(), "{what}: two of three pieces");
                assert!(get(2, payload(2, &two)).is_err(), "{what}: a piece too many");
                assert!(get(4, payload(1, &two)).is_err(), "{what}: a piece too many that isn't counted");
                let twice = block(&[&stream, &stream]);
                assert!(get(2, payload(twice.len(), &twice)).is_err(), "{what}: a strip too many");
                assert!(get(6, payload(twice.len(), &twice)).is_err(), "{what}: a strip missing");
                assert_eq!(get(4, payload(twice.len(), &twice)).is_ok(), matches!(form, 2 | 3), "{what}: two strips");
                // bytes left over: after the picture, in the piece, in the block, after a stream's end
                assert!(get(2, [payload(whole.len(), &whole), vec![0]].concat()).is_err(), "{what}: after the picture");
                assert!(get(4, [payload(2, &two), vec![0]].concat()).is_err(), "{what}: after the pieces");
                assert!(get(2, payload(whole.len() - 1, &whole)).is_err(), "{what}: longer than it says");
                let mut more = [&whole[..], &[0]].concat();
                assert!(get(2, payload(more.len(), &more)).is_err(), "{what}: in the piece");
                more[8..12].copy_from_slice(&(whole.len() as u32 - 15).to_le_bytes());
                assert!(get(2, payload(more.len(), &more)).is_err(), "{what}: in the block");
                if form > 1 {
                    let at = 16 + if form == 4 { 20 } else { 12 };
                    let len = (more.len() - at - 4) as u32;
                    more[at..at + 4].copy_from_slice(&len.to_le_bytes());
                    assert!(get(2, payload(more.len(), &more)).is_err(), "{what}: after the stream's end");
                }
            }
        }
        let head = "a packed picture with another head";
        assert_eq!(one(b"BGRA", 1, red[..red.len() - 1].to_vec()).unwrap_err(), head);
        let mut other = red.clone();
        other[16 + 7] = 18;
        assert_eq!(one(b"BGRA", 1, other.clone()).unwrap_err(), head);
        other[4] = 18;
        assert_eq!(one(b"BGRA", 1, other).unwrap_err(), "a packed picture of kind GreyAlpha16 where the catalogue says 4 bytes a pixel");
        assert!(one(b"BGRA", 1, b"dmp2".to_vec()).is_err());
    }

    #[test]
    fn a_picture_in_gzip() {
        let read = |raw: &[u8], cut: usize| {
            let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::default());
            std::io::Write::write_all(&mut z, raw).unwrap();
            let packed = z.finish().unwrap();
            let packed = &packed[..packed.len() - cut];
            let d = [&b"MLEC"[..], &[0; 4], &2u32.to_le_bytes(), &(packed.len() as u32).to_le_bytes(), packed].concat();
            picture(2, 2, &made_item(12, 2, &[], &d))
        };
        let raw: Vec<u8> = (0..16).map(|v| v * 17).collect();
        assert_eq!(read(&raw, 0).unwrap()[3].map(|v| (v * 255.0).round() as u8), [14 * 17, 13 * 17, 12 * 17, 15 * 17]);
        assert!(read(&raw, 9).is_err() && read(&raw[..12], 0).is_err(), "cut off, too short");
        assert_eq!(read(&vec![0; 1 << 24], 0).unwrap_err().to_string(), "a picture larger than it says");
    }

    /// One small file, unpacked again for each layer that names it: what the icon may take has to end that.
    #[test]
    fn a_small_picture_that_fills_the_memory_layer_by_layer() {
        let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::best());
        std::io::Write::write_all(&mut z, &[0; 4 * 256 * 256]).unwrap();
        let packed = z.finish().unwrap();
        assert!(packed.len() < 1000);
        let v = made_item(12, 256, &[], &[&b"MLEC"[..], &[0; 4], &2u32.to_le_bytes(), &(packed.len() as u32).to_le_bytes(), &packed].concat());
        let item = Item { kind: 12, look: 0, gamut: 0, locale: 0, direction: 0, v: &v };
        let one = 256 * 256 * size_of::<Color>();
        let all = Items {
            languages: vec![],
            near: vec![],
            from_right: false,
            ids: HashMap::new(),
            items: HashMap::from([(5, vec![item])]),
            room: Cell::new(3 * one),
            looks: Cell::new(LOOKS),
        };
        let layer = Entry { name: 5, frame: [0.0, 0.0, 1024.0, 1024.0], blend: 0, opacity: 1.0, kind: 0, blur: 0.0, fill: String::new() };
        assert!((0..3).all(|_| all.layer(&layer).is_ok()));
        assert_eq!(all.layer(&layer).unwrap_err().to_string(), "more in an icon than it may have");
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

    pub fn made_layers(look: u16, svg: &str, locale: u16) -> Vec<u8> {
        made_with(look, svg, locale, |_, _| ())
    }

    type Lists = Vec<(usize, Vec<u8>)>;
    /// A layered icon: a grey background and one group with a red square from a drawing and a picture above it. `change` may
    /// change what describes the stack and the group.
    fn made_with(look: u16, svg: &str, locale: u16, change: impl Fn(&mut Lists, &mut Lists)) -> Vec<u8> {
        made_on("back", look, &[(locale, 0, svg)], change)
    }

    /// The same with another name for its background.
    /// Its drawing comes in one or more languages and directions.
    fn made_on(back: &str, look: u16, drawings: &[(u16, u16, &str)], change: impl Fn(&mut Lists, &mut Lists)) -> Vec<u8> {
        let le = |v: &[u32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let f = |v: f32| v.to_bits();
        // the number of a name, a frame, how to blend, how opaque
        let entry =
            |id: u32, frame: [u32; 4], blend: u32, opacity: f32| le(&[0, frame[0], frame[1], frame[2], frame[3], blend, f(opacity), 8, 0, NAME | id << 16]);
        let layers = |e: &[Vec<u8>]| (LAYERS, [le(&[e.len() as u32, 0]), e.concat()].concat());
        let fills = |e: &[(u32, &str)]| {
            let mut v = le(&[1, e.len() as u32]);
            for (kind, name) in e {
                v.extend(le(&[*kind, 0, name.len() as u32]));
                v.extend(name.as_bytes());
            }
            (FILLS, v)
        };
        let all = [0, 0, 1024, 1024];
        let mut stack = vec![
            layers(&[entry(2, all, 0, 1.0), entry(3, all, 27, 0.5)]),
            fills(&[(0, ""), (2, "")]),
            (LIGHT, le(&[1, 2, 0, 0, 0, 0, 0, 1, f(0.25), 3, f(0.75), 1])),
            (LENS, le(&[1, 2, 0, 0, 0, f(0.125), f(0.5), 0])),
        ];
        let mut group = vec![
            layers(&[entry(4, all, 0, 1.0), entry(5, [1, 2, 3, 4], 1, 0.5)]),
            fills(&[(1, "red\0"), (0, "")]),
            (LIGHT, le(&[2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0])),
        ];
        for (tag, list) in FIXED {
            stack.push((tag, list.to_vec()));
            group.push((tag, list.to_vec()));
        }
        change(&mut stack, &mut group);
        let color = |space: u32, v: &[f64]| {
            let numbers: Vec<u8> = v.iter().flat_map(|v| v.to_le_bytes()).collect();
            made_item(COLOR, 0, &[], &[b"RLOC".to_vec(), le(&[0, space, v.len() as u32]), numbers].concat())
        };
        let gradient = [b"ARGG".to_vec(), le(&[1, 1, 0, 0, 0, 0, f(1.0), f(0.0), 4]), b"grey".to_vec()].concat();
        made_catalogue(
            &[APPEARANCE, NAME, LOCALE, GAMUT, DIRECTION],
            &[("ar", 30), ("ja", 31), ("zh_CN", 32), ("zh_HK", 33), ("zh_TW", 34), ("pt_BR", 35)],
            &[("AppIcon", 1), (back, 2), ("group", 3), ("drawing", 4), ("picture", 5), ("red", 6), ("grey", 7)],
            &[
                (vec![look, 1, 0, 0, 0], made_item(STACK, 0, &stack, b"")),
                (vec![3, 1, 0, 0, 0], made_item(STACK, 0, &[], b"")),
                (vec![0, 2, 0, 0, 0], made_item(GRADIENT, 0, &[], &gradient)),
                (vec![look, 3, 0, 0, 0], made_item(GROUP, 0, &group, b"")),
                (vec![0, 5, 0, 0, 0], made_item(12, 8, &[], &made_pixels(8, |_, _| [0, 255, 0, 255]))),
                (vec![0, 6, 0, 0, 0], color(0x101, &[1.0, 0.0, 0.0, 1.0])),
                (vec![0, 7, 0, 0, 0], color(2, &[0.5, 1.0])),
            ]
            .into_iter()
            .chain(
                drawings
                    .iter()
                    .map(|&(locale, direction, svg)| (vec![0, 4, locale, 0, direction], made_item(DRAWING, 0, &[], &[&[0u8; 12], svg.as_bytes()].concat()))),
            )
            .collect::<Vec<_>>(),
        )
    }
    pub const SQUARE: &str = "<svg viewBox='0 0 100 100'><path d='M20 20h60v60h-60z'/></svg>";

    #[test]
    fn layers() {
        let icon = layered(&made_layers(8, SQUARE, 0), "AppIcon").unwrap().unwrap();
        assert_eq!(icon.background, Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [0.5, 0.5, 0.5, 1.0])] }));
        let [g] = &icon.groups[..] else { panic!() };
        assert_eq!((g.blend, g.opacity, g.translucency), (27, 0.5, 0.25));
        assert_eq!((g.shadow, g.shadow_opacity, g.dark_inside, g.lens), (Shadow::Neutral, 0.75, true, [0.125, 0.5]));
        let [a, b] = &g.layers[..] else { panic!() };
        assert_eq!((a.glass, a.view, &a.fill, a.paths.len()), (true, [100.0; 2], &Some(Paint::Solid([1.0, 0.0, 0.0, 1.0])), 1));
        assert_eq!((b.glass, b.frame, b.blend, b.opacity), (false, [1.0, 2.0, 3.0, 4.0], 1, 0.5));
        assert_eq!(b.picture.as_ref().map(|p| (p.width, p.px.len(), p.px[0])), Some((8, 64, [0.0, 1.0, 0.0, 1.0])));

        let size = anathema_icondraw::Size { points: 128, scale: 1, margin: true };
        let px = &anathema_icondraw::draw(&icon, &[size]).unwrap()[0];
        let at = |x: usize, y: usize| &px[4 * (128 * y + x)..][..4];
        assert!(at(64, 64)[0] > 180 && at(64, 24)[0] == at(64, 24)[1] && at(0, 0)[3] < 30, "red in the middle of a grey square with a margin");
    }

    /// The number in a drawing's head says how its colours are meant. From a real Mac's pictures of one drawing with this number
    /// changed: #d02020 stays as it is with 0 and 1 and is far redder with 3, less so in a gradient.
    #[test]
    fn a_drawing_in_display_p3() {
        let svg = "<svg viewBox='0 0 9 9'><linearGradient id='g' x1='0' y1='0' x2='9' y2='0' gradientUnits='userSpaceOnUse'><stop stop-color='#d02020'/><stop offset='1' stop-color='#20d020'/></linearGradient>
                   <path fill='#d02020' d='M0 0h9v9z'/><path fill='url(#g)' d='M0 0h9v9z'/></svg>";
        let read = |space: u8| {
            let mut car = made_layers(8, svg, 0);
            let at = car.windows(9).position(|w| w == b"<svg view").unwrap() - 12 - 184;
            assert_eq!(car[at..at + 4], *b"ISTC");
            car[at + 28] = space;
            layered(&car, "AppIcon").map(|i| i.unwrap().groups.remove(0).layers.remove(0).paths)
        };
        let bytes = |c: Color| c.map(|v| (v * 255.0).round() as i32);
        let red = [208, 32, 32, 255];
        let plain = (red, red, [32, 208, 32, 255]);
        for (space, colors) in [(0, plain), (1, plain), (3, ([227, -28, 8, 255], [227, 32, 8, 255], [-37, 212, -3, 255]))] {
            let p = read(space).unwrap();
            let Paint::Solid(c) = p[0].paint else { panic!() };
            let Paint::Gradient(g) = &p[1].paint else { panic!() };
            assert_eq!((bytes(c), bytes(g.stops[0].1), bytes(g.stops[1].1)), colors, "space {space}");
        }
        assert!(read(2).is_err());
    }

    /// Audio MIDI Setup: a colour where others have a gradient.
    #[test]
    fn one_colour_as_background() {
        let car = made_with(8, SQUARE, 0, |s, _| set(s, LAYERS, 44, NAME | 6 << 16));
        assert_eq!(layered(&car, "AppIcon").unwrap().unwrap().background.unwrap().stops, [(0.0, [1.0, 0.0, 0.0, 1.0])]);
    }

    /// Dictionary and Font Book, seen on a real Mac in ten languages. The numbers are those of the test catalogue.
    #[test]
    fn the_drawing_in_the_user_s_language() {
        let svg = |n: u16| format!("<svg viewBox='0 0 {n} 9'><path d='M0 0h1v1z'/></svg>");
        let car = |there: &[(u16, u16)]| {
            let all: Vec<_> = there.iter().map(|&(l, d)| (l, d, svg(l + 1))).collect();
            made_on("back", 8, &all.iter().map(|(l, d, s)| (*l, *d, &s[..])).collect::<Vec<_>>(), |_, _| ())
        };
        let drawn = |car: &[u8], language: &str| {
            super::layered(car, "AppIcon", language).map(|i| {
                let l = i.unwrap().groups.remove(0).layers.remove(0);
                (l.view[0] as u16 - 1, l.mirrored)
            })
        };
        let all = car(&[(33, 0), (0, 5), (30, 0), (31, 0), (32, 0), (34, 0)]);
        for (language, want) in
            [("en", 0), ("de", 0), ("mr", 0), ("ja", 31), ("zh-Hans", 32), ("zh-CN", 32), ("zh-Hant", 34), ("zh-TW", 34), ("zh-HK", 33), ("zh-Hant-HK", 33)]
        {
            assert_eq!(drawn(&all, language).unwrap(), (want, false), "{language}");
        }
        assert_eq!(drawn(&all, "ar").unwrap(), (30, false), "a letter isn't turned around");
        assert_eq!(drawn(&all, "he").unwrap(), (0, true), "no letter of its own, but from right to left");
        assert_eq!(drawn(&car(&[(0, 5), (34, 0)]), "zh-HK").unwrap(), (34, false), "Hong Kong without a drawing of its own");
        assert_eq!(drawn(&car(&[(0, 0)]), "ar").unwrap(), (0, false), "looks the same from both sides");
        // what nobody has seen on a real Mac
        let near = car(&[(0, 5), (35, 0)]);
        assert_eq!((drawn(&near, "pt-BR").unwrap(), drawn(&near, "es").unwrap()), ((35, false), (0, false)));
        assert!(drawn(&near, "pt-PT").is_err() && drawn(&car(&[(0, 5), (0, 4)]), "ar").is_err() && drawn(&car(&[(0, 4)]), "en").is_err());
    }

    /// Catalogues from an earlier Xcode have no list for the lens.
    #[test]
    fn a_stack_without_a_lens() {
        let icon = |change: fn(&mut Lists, &mut Lists)| layered(&made_with(8, SQUARE, 0, change), "AppIcon").unwrap().unwrap();
        let mut with = icon(|_, _| ());
        assert_eq!(std::mem::take(&mut with.groups[0].lens), [0.125, 0.5]);
        assert_eq!(icon(|s, _| s.retain(|l| l.0 != LENS)), with);
    }

    /// The numbers are a real Mac's for the same colours, brought to 0 to 1.
    #[test]
    fn a_course_made_from_one_colour() {
        let near = |a: Color, b: [f32; 3]| (0..3).all(|i| (a[i].clamp(0.0, 1.0) - b[i]).abs() < 0.005) && a[3] == 0.5;
        for (c, top) in [
            ([0.0, 0.0, 0.0], [0.041, 0.041, 0.041]),
            ([0.24, 0.24, 0.24], [0.272, 0.272, 0.272]),
            ([0.25, 0.25, 0.25], [0.282, 0.282, 0.282]),
            ([0.2501, 0.2501, 0.2501], [0.312, 0.312, 0.312]),
            ([0.5, 0.5, 0.5], [0.543, 0.543, 0.543]),
            ([0.54, 0.54, 0.54], [0.609, 0.609, 0.609]),
            ([0.75, 0.75, 0.75], [0.788, 0.788, 0.788]),
            ([0.0, 0.0, 0.75], [0.029, 0.029, 0.893]),
            ([0.7, 0.0, 0.0], [0.801, 0.0, 0.0]),
            ([0.75, 0.0, 0.0], [0.865, 0.068, 0.053]),
            ([0.0, 0.75, 0.35], [0.136, 0.811, 0.401]),
        ] {
            let c = [c[0], c[1], c[2], 0.5];
            let [a, b] = svg::automatic(c);
            assert!(near(a, top) && b == c, "{c:?}: {a:?} {b:?}");
        }
        for (c, end) in [([1.0, 1.0, 1.0], [0.949, 0.949, 0.949]), ([0.1, 0.9, 0.9], [0.0, 0.874, 0.874])] {
            let c = [c[0], c[1], c[2], 0.5];
            let [a, b] = svg::automatic(c);
            assert!(a == c && near(b, end), "{c:?}: {a:?} {b:?}");
        }
    }

    /// The word before a gradient's direction: 0 makes the course from the first colour, 1 takes the stops as they are.
    #[test]
    fn kinds_of_gradients() {
        let back = |kind: u8, to: f32| {
            let mut car = made_layers(8, SQUARE, 0);
            let at = car.windows(4).position(|w| w == b"ARGG").unwrap();
            car[at + 8] = kind;
            car[at + 28..at + 32].copy_from_slice(&to.to_le_bytes());
            layered(&car, "AppIcon").map(|i| i.unwrap().background.unwrap())
        };
        assert_eq!(back(1, 1.0).unwrap().stops, [(0.0, [0.5, 0.5, 0.5, 1.0])]);
        let made = back(0, 1.0).unwrap();
        assert!(made.stops.len() == 2 && made.stops[0].1[0] > 0.53 && made.stops[1] == (1.0, [0.5, 0.5, 0.5, 1.0]), "{made:?}");
        // a background goes from top to bottom in any case
        assert_eq!((back(0, 0.7).unwrap(), back(1, 0.7).unwrap()), (made, back(1, 1.0).unwrap()));
        assert!(back(2, 1.0).is_err(), "a real Mac draws that one differently from both");
    }

    #[test]
    fn the_systems_own_gradients_go_by_name() {
        let greys = |back: &str| {
            let icon = layered(&made_on(back, 8, &[(0, 0, SQUARE)], |_, _| ()), "AppIcon").unwrap().unwrap();
            icon.background.unwrap().stops.iter().map(|s| s.1[0]).collect::<Vec<_>>()
        };
        assert_eq!([greys("AppIcon_Assets/system-light"), greys("system-dark")], [[0.9964, 0.959], [0.1222, 0.0598]]);
        assert_eq!([greys("AppIcon_Assets/not-system-light"), greys("system-dark/x")], [[0.5], [0.5]]);
    }

    /// The light of a group: hasSpecular=0 takes only the edge lines away.
    #[test]
    fn light() {
        let group = |change: fn(&mut Lists, &mut Lists)| {
            let g = layered(&made_with(8, SQUARE, 0, change), "AppIcon").unwrap().unwrap().groups.remove(0);
            (g.edges, g.dark_inside, g.dark_outside, g.translucency, g.shadow_opacity)
        };
        assert_eq!(group(|_, _| ()), (true, true, false, 0.25, 0.75));
        for (placement, dark) in [(0, (false, false)), (1, (true, false)), (2, (false, true))] {
            let g = layered(&made_with(8, SQUARE, 0, |s, _| set(s, LIGHT, 44, placement)), "AppIcon").unwrap().unwrap().groups.remove(0);
            assert_eq!((g.dark_inside, g.dark_outside), dark, "specularPlacement {placement}");
        }
        assert_eq!(group(|s, _| set(s, LIGHT, 28, 0)), (false, true, false, 0.25, 0.75));
    }

    #[test]
    fn which_icons_have_layers() {
        // made with AppKit or with UIKit: the same icon
        assert_eq!(layered(&made_layers(4, SQUARE, 0), "AppIcon").unwrap(), layered(&made_layers(8, SQUARE, 0), "AppIcon").unwrap());
        assert!(layered(&made_layers(1, SQUARE, 0), "AppIcon").unwrap().is_none(), "only a dark look");
        assert!(layered(&made_layers(8, SQUARE, 0), "Other").unwrap().is_none());
        assert!(layered(&made("AppIcon", 128, 0, |_, _| [0; 4]), "AppIcon").unwrap().is_none(), "only a finished picture");
        assert!(layered(&made_layers(8, SQUARE, 3), "AppIcon").is_err(), "only in some other language");
        assert!(layered(&made_layers(8, "<svg viewBox='0 0 1 1'><text/></svg>", 0), "AppIcon").is_err());
    }

    /// The dark look has layers of its own, whatever the light ones are, and nobody has seen what macOS does without them.
    #[test]
    fn dark_has_layers_of_its_own() {
        let dark = |car: &[u8]| layered_in(car, "AppIcon", Look::Dark, "en");
        let car = made_layers(1, SQUARE, 0);
        let light = layered(&made_layers(8, SQUARE, 0), "AppIcon").unwrap().unwrap();
        assert_eq!(dark(&car).unwrap(), Some(Icon { look: Look::Dark, ..light.clone() }));
        assert!(layered(&car, "AppIcon").unwrap().is_none());
        for light in [8, 4, 0] {
            assert!(dark(&made_layers(light, SQUARE, 0)).is_err(), "only a light look, {light}");
        }
        assert!(dark(&made("AppIcon", 128, 0, |_, _| [0; 4])).unwrap().is_none(), "only a finished picture");
        assert!(layered_in(&car, "AppIcon", Look::ClearDark, "en").is_err(), "no layers to change the colours of");
        let clear = layered_in(&made_layers(10, SQUARE, 0), "AppIcon", Look::ClearDark, "en").unwrap();
        assert_eq!(clear, Some(Icon { look: Look::ClearDark, ..light }));
    }

    /// The place of a number in the list `tag` of the stack or the group.
    fn set(lists: &mut Lists, tag: usize, at: usize, v: u32) {
        lists.iter_mut().find(|l| l.0 == tag).unwrap().1[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// A picture that differs from macOS' has to have a reason somebody can read.
    #[test]
    fn what_isnt_handled_has_a_name() {
        let not = |look, change: fn(&mut Lists, &mut Lists)| {
            let car = made_with(look, SQUARE, 0, change);
            let not: Vec<_> = layered_and_unhandled(&car, "AppIcon", "en").unwrap().unwrap().1.into_iter().collect();
            match layered(&car, "AppIcon") {
                Ok(i) => assert!(i.is_some() && not.is_empty()),
                Err(e) => assert!(!not.is_empty() && not.iter().all(|n| e.to_string().contains(&n.to_string())), "{e}"),
            }
            not
        };
        assert_eq!(not(8, |_, _| ()), []);
        assert_eq!(not(4, |_, _| ()), []);
        assert_eq!(not(0, |_, _| ()), [Unhandled::LightLook]);
        assert_eq!(not(8, |s, _| set(s, LIGHT, 28, 0)), []);
        assert_eq!(not(8, |s, _| set(s, LIGHT, 44, 2)), []);
        // the second entry of the fills, after one without a name
        assert_eq!(not(8, |s, _| set(s, FILLS, 24, 0.5f32.to_bits())), []);
        assert_eq!(not(8, |s, _| set(s, FILLS, 20, 0)), []);
    }

    #[test]
    fn glass_is_lit_by_element_or_as_a_group() {
        let lit = |kind| {
            let car = match kind {
                0 => made_with(8, SQUARE, 0, |s, _| set(s, FILLS, 20, 0)),
                _ => made_with(8, SQUARE, 0, |s, _| set(s, FILLS, 20, 2)),
            };
            layered(&car, "AppIcon").unwrap().unwrap().groups[0].by_element
        };
        assert_eq!([lit(0), lit(2)], [false, true]);
    }

    #[test]
    fn what_isnt_known_is_refused() {
        let changes: [(&str, fn(&mut Lists, &mut Lists)); 11] = [
            ("a new list", |s, _| s.push((0x3f0, vec![1, 0, 0, 0]))),
            ("a new list of a group", |_, g| g.push((0x3f0, vec![1, 0, 0, 0]))),
            ("another value in a fixed list", |s, _| set(s, 0x3ee, 0, 0)),
            ("another value in a group's fixed list", |_, g| set(g, 0x3ec, 4, 0)),
            ("another light", |s, _| set(s, LIGHT, 28, 2)),
            ("another place of light", |s, _| set(s, LIGHT, 44, 3)),
            ("another shadow", |s, _| set(s, LIGHT, 36, 1)),
            ("another lens", |s, _| set(s, LENS, 28, 1)),
            ("another kind of group", |s, _| set(s, FILLS, 20, 1)),
            ("light of a single layer", |_, g| set(g, LIGHT, 32, 1)),
            ("a blurred layer", |_, g| set(g, FILLS, 12, 1)),
        ];
        for (what, change) in changes {
            assert!(layered_and_unhandled(&made_with(8, SQUARE, 0, change), "AppIcon", "en").is_err(), "{what} was dropped without a word");
        }
    }

    #[test]
    fn broken_layers() {
        let good = made_layers(8, SQUARE, 0);
        for n in 0..good.len() {
            let _ = layered(&good[..n], "AppIcon");
        }
        for at in 0..good.len() {
            for v in [0, 1, 0x7F, 0xFF] {
                let mut b = good.clone();
                b[at] = v;
                let _ = layered(&b, "AppIcon");
            }
        }
    }

    /// The same, drawn as well: about a minute with --release.
    #[test]
    #[ignore = "slow"]
    fn broken_layers_are_drawn_or_refused() {
        let good = made_layers(8, SQUARE, 0);
        let size = [anathema_icondraw::Size { points: 16, scale: 1, margin: true }];
        let mut drawn = 0;
        for at in 0..good.len() {
            for v in [0, 1, 0x3F, 0x7F, 0x80, 0xFF] {
                let mut b = good.clone();
                b[at] = v;
                drawn += layered(&b, "AppIcon").ok().flatten().is_some_and(|i| anathema_icondraw::draw(&i, &size).is_ok()) as usize;
            }
        }
        assert!(drawn > good.len());
    }

    #[test]
    fn strong_colours_lie_outside_srgb() {
        let white = svg::from_p3([1.0; 3], 0.5);
        assert!(white[..3].iter().all(|v| (v - 1.0).abs() < 1e-4) && white[3] == 0.5);
        let red = svg::from_p3([1.0, 0.0, 0.0], 1.0);
        assert!((red[0] - 1.093).abs() < 1e-3 && (red[1] + 0.227).abs() < 1e-3 && (red[2] + 0.150).abs() < 1e-3, "{red:?}");
    }
}
