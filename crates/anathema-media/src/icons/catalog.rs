//! Reads an app's icon from its asset catalogue (`Assets.car`): the finished picture, and the layers macOS draws it from.
//!
//! A catalogue is a store of numbered blocks (big-endian, `BOMStore`) with sorted trees in it. The tree `RENDITIONS` holds
//! the pictures; what each is for is a list of 16-bit numbers whose meaning `KEYFORMAT` gives; `FACETKEYS` gives the
//! names. Written from the public descriptions of the format and from what the files of 27.3 hold.

use super::svg;
use anathema_icondraw::{Color, Gradient, Group, Icon, Layer, Paint, Shadow};
use anyhow::{bail, ensure, Context, Result};
use std::collections::{BTreeSet, HashMap, HashSet};

/// The parts of a picture's key this module looks at.
const APPEARANCE: u32 = 7;
const LOCALE: u32 = 13;
const NAME: u32 = 17;
const GAMUT: u32 = 24;

/// What a picture is, by its number in the catalogue.
const DRAWING: u16 = 9;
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
    best.map(|(side, v)| Ok(Picture { side, px: picture(side, side, v)? })).transpose()
}

/// Something in a catalogue: what it is, which look it's for, and what it consists of.
struct Item<'a> {
    kind: u16,
    look: u16,
    gamut: u16,
    locale: u16,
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
    ids: HashMap<&'a [u8], u16>,
    items: HashMap<u16, Vec<Item<'a>>>,
}

impl<'a> Items<'a> {
    fn new(car: &Car<'a>) -> Result<Self> {
        let format = car.block(*car.vars.get("KEYFORMAT").context("no KEYFORMAT in the catalogue")?)?;
        let kinds = (0..le32(format, 8)?.min(64)).map(|i| Ok(le32(format, 12 + 4 * i)? as u32)).collect::<Result<Vec<_>>>()?;
        let mut all = Items { ids: HashMap::new(), items: HashMap::new() };
        for (k, v) in car.tree("FACETKEYS")? {
            for i in 0..le16(v, 4)? as usize {
                if le16(v, 6 + 4 * i)? as u32 == NAME {
                    all.ids.insert(k, le16(v, 8 + 4 * i)?);
                }
            }
        }
        for (k, v) in car.tree("RENDITIONS")? {
            let is = |kind: u32| kinds.iter().position(|&x| x == kind).map_or(Ok(0), |i| le16(k, 2 * i));
            let item = Item { kind: le16(v, 36)?, look: is(APPEARANCE)?, gamut: is(GAMUT)?, locale: is(LOCALE)?, v };
            all.items.entry(is(NAME)?).or_default().push(item);
        }
        Ok(all)
    }

    /// The one with this name's number, kind and look.
    fn one(&self, id: u16, kinds: &[u16], look: u16) -> Result<&Item<'a>> {
        let mut found = vec![];
        for i in self.items.get(&id).into_iter().flatten().filter(|i| kinds.contains(&i.kind) && i.look == look) {
            // the picture of one language would stand on everybody's PC
            ensure!(i.locale == 0, "an icon that differs by language");
            if i.gamut == 0 {
                found.push(i);
            }
        }
        ensure!(found.len() == 1, "{} parts of an icon under one name", found.len());
        Ok(found[0])
    }

    fn named(&self, name: &str, kinds: &[u16]) -> Result<&Item<'a>> {
        self.one(*self.ids.get(name.as_bytes()).with_context(|| format!("no {name} in the catalogue"))?, kinds, 0)
    }

    fn color(&self, name: &str) -> Result<Color> {
        let d = self.named(name, &[COLOR])?.data()?;
        let n = le32(d, 12)?;
        let v = (0..n.min(4)).map(|i| Ok(f64::from_le_bytes(at(d, 16 + 8 * i)?))).collect::<Result<Vec<f64>>>()?;
        ensure!(v.iter().all(|v| v.abs() < 100.0), "a colour out of range");
        // the second byte says where the colour came from
        Ok(match (le32(d, 8)? & 0xFF, n, &v[..]) {
            (2 | 6, 2, &[w, a]) => [w, w, w, a].map(|v| v as f32),
            (1 | 4, 4, &[r, g, b, a]) => [r, g, b, a].map(|v| v as f32),
            (3, 4, &[r, g, b, a]) => from_p3([r, g, b], a),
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
            g.stops.push((float(d, o)?, self.color(text(name)?)?));
            o += 8 + name.len();
        }
        ensure!(!g.stops.is_empty() && g.stops.windows(2).all(|s| s[0].0 <= s[1].0), "a gradient without order");
        Ok(g)
    }

    fn paint(&self, name: &str) -> Result<Paint> {
        let item = self.named(name, &[COLOR, GRADIENT])?;
        Ok(if item.kind == COLOR { Paint::Solid(self.color(name)?) } else { Paint::Gradient(self.gradient(item)?) })
    }

    fn layer(&self, e: &Entry) -> Result<Layer> {
        ensure!(e.kind <= 1, "a layer of kind {}", e.kind);
        ensure!(e.blur == 0.0, "a blurred layer");
        let item = self.one(e.name, &[DRAWING, 10, 11, 12], 0)?;
        let fill = if e.fill.is_empty() { None } else { Some(self.paint(&e.fill)?) };
        let mut l = Layer { glass: e.kind == 1, frame: e.frame, view: [1.0; 2], blend: e.blend, opacity: e.opacity, fill, paths: vec![], picture: None };
        if item.kind != DRAWING {
            let (w, h) = (le32(item.v, 12)?, le32(item.v, 16)?);
            ensure!((1..=4096).contains(&w) && (1..=4096).contains(&h), "a layer of {w} x {h} pixels");
            let px = picture(w, h, item.v)?;
            ensure!(matches!(at::<1>(item.v, 28)?[0] & 15, 1 | 2 | 4 | 6), "a layer in other colours");
            l.picture = Some(anathema_icondraw::Picture { width: w, px });
            return Ok(l);
        }
        let d = item.data()?;
        let d = d.get(12..).context("the catalogue ends too early")?;
        let mut raw = vec![];
        if d.starts_with(b"bvx") {
            ensure!(d.len() < 1 << 24, "a drawing too large");
            lzfse_rust::decode_bytes(d, &mut raw).map_err(|e| anyhow::anyhow!("lzfse: {e:?}"))?;
        } else {
            raw.extend(d);
        }
        (l.view, l.paths) = svg::read(text(&raw)?)?;
        Ok(l)
    }
}

/// Display P3 to sRGB, which has no room for the strongest of its colours: they lie outside 0 to 1 then.
fn from_p3(c: [f64; 3], alpha: f64) -> Color {
    let curve = |v: f64, f: fn(f64) -> f64| f(v.abs()).copysign(v);
    let c = c.map(|v| curve(v, |v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }));
    let to = |m: [f64; 3]| {
        let v = m[0] * c[0] + m[1] * c[1] + m[2] * c[2];
        curve(v, |v| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) as f32
    };
    let [r, g, b] = [[1.224_940_18, -0.224_940_18, 0.0], [-0.042_056_95, 1.042_056_95, 0.0], [-0.019_637_55, -0.078_636_05, 1.098_273_6]].map(to);
    [r, g, b, alpha as f32]
}

/// What an icon can ask for that `anathema_icondraw` doesn't do, or does without anybody having compared it with a real Mac.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unhandled {
    /// Made for iPhone and Mac alike; those for the Mac alone are platform 1.
    Platform2,
    /// Glass without edge lines (hasSpecular=0). It gets some.
    NoSpecular,
    /// Edge lines at a third place (specularPlacement 2). They are drawn like those at the second.
    SpecularPlacement2,
    /// What is behind a group shows through blurred (blurStrength). It isn't blurred.
    Blur,
    /// Light on a group as a whole (gathersSpecularByElement=0). It falls on each element.
    SpecularByGroup,
}

impl std::fmt::Display for Unhandled {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Unhandled::Platform2 => "platform 2",
            Unhandled::NoSpecular => "hasSpecular=0",
            Unhandled::SpecularPlacement2 => "specularPlacement 2",
            Unhandled::Blur => "blurred group",
            Unhandled::SpecularByGroup => "gathersSpecularByElement=0",
        })
    }
}

/// The layers of the icon `name` in its light look, for `anathema_icondraw::draw`. None if there is no layered icon under
/// this name; an error if there is something in it that isn't known or isn't handled, so that macOS has to draw it.
pub fn layered(b: &[u8], name: &str) -> Result<Option<Icon>> {
    let Some((icon, not)) = layered_and_unhandled(b, name)? else { return Ok(None) };
    let not: Vec<String> = not.iter().map(|n| n.to_string()).collect();
    ensure!(not.is_empty(), "not drawn like macOS does yet: {}", not.join(", "));
    Ok(Some(icon))
}

/// The same for a caller who knows better which pictures are good enough: with what will be drawn differently from macOS.
pub fn layered_and_unhandled(b: &[u8], name: &str) -> Result<Option<(Icon, BTreeSet<Unhandled>)>> {
    let all = Items::new(&Car::new(b)?)?;
    let Some(&id) = all.ids.get(name.as_bytes()) else { return Ok(None) };
    // the look for the Mac before the common one; the others are dark or have one colour
    let has = |look: u16| all.items.get(&id).is_some_and(|i| i.iter().any(|i| i.kind == STACK && i.look == look));
    let Some(look) = [8, 4, 0].into_iter().find(|&l| has(l)) else { return Ok(None) };
    let mut not = BTreeSet::new();
    if look != 8 {
        not.insert(Unhandled::Platform2);
    }
    let stack = all.one(id, &[STACK], look)?;
    stack.nothing_unknown()?;
    let (light, lens) = (stack.list(LIGHT)?, stack.list(LENS)?);
    let mut groups = entries(stack)?.into_iter();
    let first = groups.next().context("an icon without layers")?;
    let mut icon = Icon { background: Some(all.gradient(all.one(first.name, &[GRADIENT], 0)?)?), groups: vec![] };
    for (i, e) in groups.enumerate() {
        let (l, b) = (8 + 20 * (i + 1), 8 + 12 * (i + 1));
        let group = all.one(e.name, &[GROUP], look)?;
        group.nothing_unknown()?;
        let (specular, placement) = (le32(light, l)?, le32(light, l + 16)?);
        ensure!(specular <= 1 && placement <= 2, "light of kind {specular}, {placement}");
        ensure!(le32(lens, b + 8)? == 0, "a lens of another kind");
        ensure!(matches!(e.kind, 0 | 2), "a group of kind {}", e.kind);
        for (is, what) in [
            (specular == 0, Unhandled::NoSpecular),
            (placement == 2, Unhandled::SpecularPlacement2),
            (e.blur != 0.0, Unhandled::Blur),
            (e.kind == 0, Unhandled::SpecularByGroup),
        ] {
            if is {
                not.insert(what);
            }
        }
        icon.groups.push(Group {
            blend: e.blend,
            opacity: e.opacity,
            // macOS has a translucency without specular light too: part of what NoSpecular stands for
            translucency: if specular != 0 { float(light, l + 4)? } else { 0.0 },
            shadow: match le32(light, l + 8)? {
                0 => Shadow::None,
                2 => Shadow::Colored,
                3 => Shadow::Neutral,
                n => bail!("a shadow of kind {n}"),
            },
            shadow_opacity: float(light, l + 12)?,
            dark_inside: placement != 0,
            lens: [float(lens, b)?, float(lens, b + 4)?],
            layers: entries(group)?.iter().map(|e| all.layer(e)).collect::<Result<_>>()?,
        });
    }
    Ok(Some((icon, not)))
}

fn picture(width: usize, height: usize, v: &[u8]) -> Result<Vec<[f32; 4]>> {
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
    let limit = width * height * size * 11 / 10 + 65536;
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
    let row = raw.len() / height;
    ensure!(row >= width * size, "a picture smaller than it says");
    let n = |b: u8| b as f32 / 255.0;
    Ok(raw
        .chunks_exact(row)
        .take(height)
        .flat_map(|r| r[..width * size].chunks_exact(size))
        .map(|p| match size {
            4 => [n(p[2]), n(p[1]), n(p[0]), n(p[3])],
            2 => [n(p[0]), n(p[0]), n(p[0]), n(p[1])],
            _ => std::array::from_fn(|i| u16::from_le_bytes([p[2 * i], p[2 * i + 1]]) as f32 / 65535.0),
        })
        .collect())
}

/// A part of a catalogue for tests: what it is, its size, how it's described and what it holds.
#[cfg(test)]
fn made_item(kind: u16, side: usize, lists: &[(usize, Vec<u8>)], data: &[u8]) -> Vec<u8> {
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
fn made_catalogue(kinds: &[u32], names: &[(&str, u16)], items: &[(Vec<u16>, Vec<u8>)]) -> Vec<u8> {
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
    let mut vars = 3u32.to_be_bytes().to_vec();
    for (i, n) in [(1u32, "KEYFORMAT"), (names, "FACETKEYS"), (items, "RENDITIONS")] {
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
        &[(name, 77), (&format!("{name}_Assets/letters"), 5)],
        &[
            (vec![77, 0, 0], made_item(12, side, &[], &made_pixels(side, bgra))),
            (vec![5, layers_locale, 0], made_item(DRAWING, side, &[], b"")),
        ],
    )
}

/// A layered icon as in `tests`, for the look it is given; for others' tests.
#[cfg(test)]
pub fn made_layers(look: u16) -> Vec<u8> {
    tests::made_layers(look, tests::SQUARE, 0)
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

    pub fn made_layers(look: u16, svg: &str, locale: u16) -> Vec<u8> {
        made_with(look, svg, locale, |_, _| ())
    }

    type Lists = Vec<(usize, Vec<u8>)>;
    /// A layered icon: a grey background and one group with a red square from a drawing and a picture above it. `change` may
    /// change what describes the stack and the group.
    fn made_with(look: u16, svg: &str, locale: u16, change: impl Fn(&mut Lists, &mut Lists)) -> Vec<u8> {
        let le = |v: &[u32]| v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
        let f = |v: f32| v.to_bits();
        // the number of a name, a frame, how to blend, how opaque
        let entry = |id: u32, frame: [u32; 4], blend: u32, opacity: f32| {
            le(&[0, frame[0], frame[1], frame[2], frame[3], blend, f(opacity), 8, 0, NAME | id << 16])
        };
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
        let gradient = [b"ARGG".to_vec(), le(&[1, 0, 0, 0, 0, 0, f(1.0), f(0.0), 4]), b"grey".to_vec()].concat();
        let drawing = [&[0u8; 12], svg.as_bytes()].concat();
        made_catalogue(
            &[APPEARANCE, NAME, LOCALE, GAMUT],
            &[("AppIcon", 1), ("back", 2), ("group", 3), ("drawing", 4), ("picture", 5), ("red", 6), ("grey", 7)],
            &[
                (vec![look, 1, 0, 0], made_item(STACK, 0, &stack, b"")),
                (vec![1, 1, 0, 0], made_item(STACK, 0, &[], b"")),
                (vec![0, 2, 0, 0], made_item(GRADIENT, 0, &[], &gradient)),
                (vec![look, 3, 0, 0], made_item(GROUP, 0, &group, b"")),
                (vec![0, 4, locale, 0], made_item(DRAWING, 0, &[], &drawing)),
                (vec![0, 5, 0, 0], made_item(12, 8, &[], &made_pixels(8, |_, _| [0, 255, 0, 255]))),
                (vec![0, 6, 0, 0], color(0x101, &[1.0, 0.0, 0.0, 1.0])),
                (vec![0, 7, 0, 0], color(2, &[0.5, 1.0])),
            ],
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

    #[test]
    fn which_icons_have_layers() {
        assert!(layered_and_unhandled(&made_layers(4, SQUARE, 0), "AppIcon").unwrap().is_some());
        assert!(layered(&made_layers(2, SQUARE, 0), "AppIcon").unwrap().is_none(), "only a dark look");
        assert!(layered(&made_layers(8, SQUARE, 0), "Other").unwrap().is_none());
        assert!(layered(&made("AppIcon", 128, 0, |_, _| [0; 4]), "AppIcon").unwrap().is_none(), "only a finished picture");
        assert!(layered(&made_layers(8, SQUARE, 3), "AppIcon").is_err(), "differs by language");
        assert!(layered(&made_layers(8, "<svg viewBox='0 0 1 1'><text/></svg>", 0), "AppIcon").is_err());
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
            let not: Vec<_> = layered_and_unhandled(&car, "AppIcon").unwrap().unwrap().1.into_iter().collect();
            match layered(&car, "AppIcon") {
                Ok(i) => assert!(i.is_some() && not.is_empty()),
                Err(e) => assert!(!not.is_empty() && not.iter().all(|n| e.to_string().contains(&n.to_string())), "{e}"),
            }
            not
        };
        assert_eq!(not(8, |_, _| ()), []);
        assert_eq!(not(4, |_, _| ()), [Unhandled::Platform2]);
        assert_eq!(not(8, |s, _| set(s, LIGHT, 28, 0)), [Unhandled::NoSpecular]);
        assert_eq!(not(8, |s, _| set(s, LIGHT, 44, 2)), [Unhandled::SpecularPlacement2]);
        // the second entry of the fills, after one without a name
        assert_eq!(not(8, |s, _| set(s, FILLS, 24, 0.01f32.to_bits())), [Unhandled::Blur]);
        assert_eq!(not(8, |s, _| set(s, FILLS, 20, 0)), [Unhandled::SpecularByGroup]);
        let two = not(4, |s, _| (set(s, LIGHT, 44, 2), set(s, FILLS, 24, 0.5f32.to_bits())).0);
        assert_eq!(two, [Unhandled::Platform2, Unhandled::SpecularPlacement2, Unhandled::Blur]);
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
            assert!(layered_and_unhandled(&made_with(8, SQUARE, 0, change), "AppIcon").is_err(), "{what} was dropped without a word");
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
        let white = from_p3([1.0; 3], 0.5);
        assert!(white[..3].iter().all(|v| (v - 1.0).abs() < 1e-4) && white[3] == 0.5);
        let red = from_p3([1.0, 0.0, 0.0], 1.0);
        assert!((red[0] - 1.093).abs() < 1e-3 && (red[1] + 0.227).abs() < 1e-3 && (red[2] + 0.150).abs() < 1e-3, "{red:?}");
    }
}
