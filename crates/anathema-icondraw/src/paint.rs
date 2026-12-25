//! The drawing itself: groups of layers from back to front, with shadow, bent edge, body and edge lines.

#[path = "each.rs"]
mod each;
#[path = "lines.rs"]
mod lines;
#[path = "near.rs"]
mod near;
#[path = "shadow.rs"]
mod shadow;

use self::each::Elements;
pub use self::lines::Lines;
use self::near::Clear;
use self::shadow::Casters;
use crate::cost::{self, Budget};
use crate::frame::{self, frame, Rim};
use crate::plane::{add, wide, Area, Plane, Up};
use crate::shape::{Crossings, Edge, Map, Shape};
use crate::{Color, Error, Gradient, Group, Icon, Later, Layer, Look, Mask, Outline, Paint, Path, Picture, Radial, Size, Tint};
use std::ops::Range;

/// The numbers of the effects, fitted to macOS' pictures. Lengths in units, brightness of 255.
pub(crate) mod look {
    /// The whole picture at the end, in the pictures macOS stores. The other numbers are from pictures without it.
    pub const BRIGHTER: f32 = 1.025;
    /// Every colour of an icon in layers, so that with the above it comes out as it is in the file.
    pub const WHITE: f32 = 0.977;
    /// The same in clear and tinted icons. The last step takes it out again: it only shows where a group is blended with what
    /// lies below, since a product of two such whites is darker.
    pub const CLEAR_WHITE: f32 = 0.85;
    /// Where the background's gradient starts and ends, as parts of the square's height. Beyond it nothing changes.
    pub const COURSE: [f32; 2] = [0.1, 0.9];
    /// What the bright line does to the colour it falls on: how much further from its grey, how much brighter.
    pub const BRIGHT: [f32; 2] = [0.4, 88.0];
    /// The same for the dark one inside, which also takes a part of the grey.
    pub const INSIDE: [f32; 3] = [0.2, -28.5, -0.093];
    /// And outside.
    pub const DARK: [f32; 3] = [0.23, -34.3, -0.136];
    /// The bright line in clear and tinted icons: next to the edge, and the weaker light that reaches further. 1: white.
    pub const CLEAR_LIGHT: [f32; 2] = [1.46, 0.24];
    /// And the dark one, inside and outside, in levels.
    pub const CLEAR_DARK: [f32; 2] = [1.24, 0.96];
    /// How strong a shadow is there, as part of one in the light look, and how many levels it takes from everything on top.
    pub const CLEAR_SHARE: f32 = 0.93;
    pub const CLEAR_SHADE: f32 = 70.0 / 255.0;
    /// In dark tinted icons the bright and the dark lines are weaker; in light ones light leads further than to white.
    pub const TINTED_LINES: [f32; 2] = [0.6, 0.6];
    pub const TINTED_WHITE: f32 = 1.137;
    /// The sigma of the blur behind a group of blurStrength 1. It goes by the picture's size, not the group's.
    pub const BLUR: f32 = 48.3;
    /// How far apart the points of the coarse copy lie, in the picture's pixels, behind a group of blurStrength 1 (`glass::Dots`).
    /// Above 0.5 it's half as much.
    pub const APART: f32 = 12.12;
}

/// The square's part of the canvas.
pub(crate) const SQUARE: f32 = 824.0 / 1024.0;
/// Ways to blend, numbered like Core Graphics' (CGBlendMode).
const MULTIPLY: u32 = 1;
const SCREEN: u32 = 2;
const OVERLAY: u32 = 3;
const DARKEN: u32 = 4;
const LIGHTEN: u32 = 5;
const DODGE: u32 = 6;
const BURN: u32 = 7;
const SOFT_LIGHT: u32 = 8;
const HARD_LIGHT: u32 = 9;
const DIFFERENCE: u32 = 10;
const EXCLUSION: u32 = 11;
const HUE: u32 = 12;
const SATURATION: u32 = 13;
const COLOR: u32 = 14;
const LUMINOSITY: u32 = 15;
const PLUS_DARKER: u32 = 26;
const PLUS_LIGHTER: u32 = 27;

/// How a real Mac draws `blend`: 16 to 25 (clear, copy, source in and so on) come out just like 0, on a layer and on a group.
pub(crate) fn kind(blend: u32) -> u32 {
    if matches!(blend, 16..=25) {
        0
    } else {
        blend
    }
}

pub struct Canvas {
    pub(crate) side: usize,
    lines: Lines,
    pub(crate) rim: Rim,
    /// Pixels a unit.
    pub(crate) k: f32,
    /// Where the rounded square begins, from the left and from the top, and how wide it is.
    pub(crate) start: usize,
    wide: usize,
    /// Width of the pictures' square, and how many of the canvas' pixels one of theirs is wide.
    pub(crate) square: usize,
    pub(crate) fine: usize,
    /// How much coarser the grid for shadows and bends is.
    pub(crate) coarse: usize,
    pub(crate) up: Up,
    /// Red, green, blue so far; in the end multiplied by the square's.
    pub(crate) out: [Plane; 3],
    /// The group at work: red, green, blue, alpha, multiplied by it. Empty between groups.
    group: [Plane; 4],
    /// The group's outline. Empty between groups.
    pub(crate) outline: Plane,
    pub(crate) behind: [Plane; 3],
    low: [Plane; 4],
    low_tmp: Plane,
    elements: Elements,
    /// Whether the group at work has glass with a curved outline.
    late: bool,
    /// Whether a group below has edge lines.
    pub(crate) lined: bool,
    casters: Casters,
    /// Clear and tinted icons keep only the brightness of each layer: before it is blended, not after.
    pub(crate) clear: Option<Clear>,
    pub(crate) budget: Budget,
}

/// Groups in each other.
const DEPTH: usize = 40;
/// Of a layer's picture that comes later; none of macOS' has more than 1024 x 1024.
const MOST_PIXELS: usize = 1 << 24;

/// Rows of one group of paths: red, green, blue (multiplied by it) and alpha; and the shape alone, however clear its paint is.
struct Row {
    px: [Vec<f32>; 4],
    within: Vec<f32>,
}

impl Row {
    fn new(side: usize) -> Self {
        Row { px: std::array::from_fn(|_| vec![0.0; side]), within: vec![0.0; side] }
    }
    fn clear(&mut self, a: usize, b: usize) {
        self.px.iter_mut().chain([&mut self.within]).for_each(|v| v[a..b].fill(0.0));
    }
}

/// What the parts need while they are drawn; `free` are rows nobody uses right now.
struct Desk {
    grid: Grid,
    cover: Vec<f32>,
    clip: Vec<f32>,
    hits: Crossings,
    free: Vec<Row>,
}

/// A path made ready for a canvas.
struct Part {
    what: What,
    opacity: f32,
    clips: Vec<Shape>,
    /// What the shape covers within its clips; of a group, what the clips leave.
    cover: Cover,
}

enum What {
    Shape(Shape, Ink),
    Group(Vec<Part>, Option<Vec<Part>>),
}

/// How bright a colour is as a part of a mask: a real Mac adds up the light, with sRGB's weights as seen from D50, and takes the
/// sum on sRGB's curve again. A grey is as bright as its number.
fn bright(c: [f32; 3]) -> f32 {
    if c[0] == c[1] && c[1] == c[2] {
        return c[0].clamp(0.0, 1.0);
    }
    let light = c.map(|v| v.clamp(0.0, 1.0)).map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    let sum = 0.2225 * light[0] + 0.7169 * light[1] + 0.0606 * light[2];
    if sum <= 0.0031308 {
        sum * 12.92
    } else {
        1.055 * sum.powf(1.0 / 2.4) - 0.055
    }
}

/// A box around nothing yet.
const NOWHERE: [f32; 4] = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];

/// A colour or an opacity, or nothing if no picture can show it. An x86 processor takes up to a hundred times as long for numbers
/// below 1e-38, and that is what a few such factors make: a small icon of them would take a minute within `cost::WORK`.
#[inline(always)]
fn seen(v: f32) -> f32 {
    if v.abs() < 1e-7 {
        0.0
    } else {
        v
    }
}

/// Whether nothing of a path can be seen, by its opacity or its one colour. A gradient that is clear all over isn't meant: macOS
/// takes that for glass, as it does the faintest colour.
fn clear(p: &Path) -> bool {
    p.opacity <= 0.0 || matches!(&p.paint, Paint::Solid(c) if c[3] <= 0.0)
}

/// Whether there is a curve in any of their outlines that can be seen.
fn curved(paths: &[Path]) -> bool {
    paths.iter().filter(|p| !clear(p)).any(|p| match &p.paint {
        Paint::Group(inside, _) => curved(inside),
        _ => p.outline.d.contains(|c| "cCsSqQtTaA".contains(c)),
    })
}

/// Makes the paths of one layer ready.
struct Making<'a> {
    map: &'a Map,
    side: usize,
    budget: &'a Budget,
    /// `Shape::pixel` of what is made.
    pixel: f32,
}

impl Making<'_> {
    fn shape(&self, o: &Outline) -> Result<Shape, Error> {
        let mut s = Shape::new();
        s.pixel = self.pixel;
        s.even_odd = o.even_odd;
        // a list that grows takes up to three times what it holds
        const LINE: usize = 3 * size_of::<Edge>();
        self.budget.work(cost::PATH + 100 * self.side + 4 * o.d.len())?;
        s.most = self.budget.free() / LINE;
        s.path(&o.d, &self.map.after(&o.transform)).ok_or_else(|| Error::Path(o.d.chars().take(40).collect()))?;
        if s.lost {
            return Err(Error::Number);
        }
        if s.full {
            return Err(Error::Costly);
        }
        let (rows, columns, lines) = s.size(self.side);
        self.budget.take(s.edges.len() * LINE + (lines + 2 * rows + 2) * size_of::<u32>() + size_of::<Shape>())?;
        // the lines of a row are sorted where they cross it
        let sorted = 100 + 64 * (lines / rows.max(1) + 1).ilog2() as usize;
        self.budget.work(60 * s.edges.len() + sorted * lines + rows * (200 + 16 * columns))?;
        s.finish(self.side);
        Ok(s)
    }

    /// `each` steps for every pixel in `b`.
    fn pixels(&self, b: &[f32; 4], each: usize) -> Result<(), Error> {
        let near = |v: f32| (v.max(0.0) as usize).min(self.side);
        let [w, h] = [0, 1].map(|i| (near(b[i + 2].ceil()) + 1).saturating_sub(near(b[i])));
        self.budget.work(h * (200 + each * w))
    }

    /// Under a `fill` of the whole layer only the shape counts: however faint a path is, unless it isn't there at all.
    fn all(&self, paths: &[Path], fill: bool, box_: &mut [f32; 4]) -> Result<Vec<Part>, Error> {
        let mut grow = |c: [f32; 4]| *box_ = [box_[0].min(c[0]), box_[1].min(c[1]), box_[2].max(c[2]), box_[3].max(c[3])];
        let mut parts = vec![];
        for p in paths {
            let what = match &p.paint {
                Paint::Group(inside, mask) => {
                    self.budget.work(400)?;
                    self.budget.take(size_of::<Part>())?;
                    let mut b = NOWHERE;
                    let inside = self.all(inside, fill, &mut b)?;
                    // what a mask covers says nothing about where the layer is
                    let mask = mask.as_ref().map(|Mask(m)| self.all(m, false, &mut [0.0; 4])).transpose()?;
                    self.pixels(&b, if mask.is_some() { 420 } else { 60 })?;
                    grow(b);
                    What::Group(inside, mask)
                }
                paint => {
                    let s = self.shape(&p.outline)?;
                    if s.edges.is_empty() {
                        continue;
                    }
                    grow(s.bounds);
                    self.ink(paint)?;
                    if cost::ink(paint) > 0 {
                        self.pixels(&s.bounds, cost::ink(paint))?;
                    }
                    What::Shape(s, Ink::new(if fill { &Paint::Solid([1.0; 4]) } else { paint }, self.map.after(&p.outline.transform), |t| t)?)
                }
            };
            // what is clear is no glass: no lines, no shadow, no bend. macOS still counts it for how far the layer goes. Drawings made
            // from SF Symbols have such a rectangle around them.
            if clear(p) {
                continue;
            }
            let opacity = if fill { 1.0 } else { seen(p.opacity) };
            self.budget.take(Cover::bytes(self.side))?;
            let clips = p.clips.iter().map(|o| self.shape(o)).collect::<Result<_, _>>()?;
            parts.push(Part { what, opacity, clips, cover: Cover::new(self.side) });
        }
        Ok(parts)
    }

    /// What `Ink::new` needs.
    fn ink(&self, p: &Paint) -> Result<(), Error> {
        let stops = match p {
            Paint::Gradient(g) => g.stops.len(),
            Paint::Radial(r) => r.stops.len(),
            _ => return Ok(()),
        };
        self.budget.take(1025 * size_of::<Color>())?;
        self.budget.work(1025 * (110 + 8 * stops))
    }
}

impl Part {
    /// Paints row `y` of `parts` over `row` and says which columns it touched; nothing of them when the first is not below the second.
    fn draw(parts: &mut [Part], y: usize, row: &mut Row, desk: &mut Desk) -> (usize, usize) {
        let (grid, side) = (desk.grid, desk.grid.side);
        let (mut a, mut b) = (side, 0);
        for Part { what, opacity, clips, cover } in parts {
            let (x0, x1, mut inner) = match &mut *what {
                What::Shape(s, _) => {
                    cover.row(s, clips, y, grid, &mut desk.clip, &mut desk.hits);
                    let Some((x0, x1)) = cover.part else { continue };
                    (x0, x1, None)
                }
                What::Group(inside, mask) => {
                    let mut inner = desk.free.pop().unwrap_or_else(|| Row::new(side));
                    let (x0, x1) = Part::draw(inside, y, &mut inner, desk);
                    if x0 >= x1 {
                        desk.free.push(inner);
                        continue;
                    }
                    let mut light = vec![1.0; if mask.is_some() { x1 - x0 } else { 0 }];
                    if let Some(mask) = mask {
                        let mut m = desk.free.pop().unwrap_or_else(|| Row::new(side));
                        let (m0, m1) = Part::draw(mask, y, &mut m, desk);
                        for (i, v) in light.iter_mut().enumerate() {
                            let alpha = m.px[3][x0 + i];
                            *v = if alpha > 0.0 { bright([0, 1, 2].map(|c| m.px[c][x0 + i] / alpha)) * alpha } else { 0.0 };
                        }
                        if m0 < m1 {
                            m.clear(m0, m1);
                        }
                        desk.free.push(m);
                        desk.cover[x0..x1].copy_from_slice(&light);
                    } else {
                        desk.cover[x0..x1].fill(1.0);
                    }
                    (x0, x1, Some(inner))
                }
            };
            if let (Some(row), [first, others @ ..]) = (&mut inner, &clips[..]) {
                cover.row(first, others, y, grid, &mut desk.clip, &mut desk.hits);
                let Some((c0, c1)) = cover.part else {
                    row.clear(x0, x1);
                    desk.free.extend(inner);
                    continue;
                };
                for x in x0..x1 {
                    desk.cover[x] *= if (c0..c1).contains(&x) { cover.v[x] } else { 0.0 };
                }
            }
            (a, b) = (a.min(x0), b.max(x1));
            // how much of each pixel this part may touch
            let (cover, opacity) = (if inner.is_some() { &desk.cover } else { &cover.v }, *opacity);
            match &inner {
                Some(i) => within(&mut row.within[x0..x1], &cover[x0..x1], &i.within[x0..x1]),
                None => shape_within(&mut row.within[x0..x1], &cover[x0..x1]),
            }
            if let What::Shape(_, Ink::Solid(color)) = &*what {
                solid(row.px.each_mut().map(|v| &mut v[x0..x1]), &cover[x0..x1], opacity, *color);
                continue;
            }
            let [r, g, bl, al] = &mut row.px;
            match (&*what, inner) {
                (What::Shape(_, ink), _) => ink.each(y, x0, x1, |x, c| {
                    let v = cover[x] * opacity * c[3];
                    let q = 1.0 - v;
                    r[x] = r[x] * q + c[0] * v;
                    g[x] = g[x] * q + c[1] * v;
                    bl[x] = bl[x] * q + c[2] * v;
                    al[x] = al[x] * q + v;
                }),
                (_, Some(mut inner)) => {
                    for x in x0..x1 {
                        let v = cover[x] * opacity;
                        let alpha = v * inner.px[3][x];
                        // groups in groups multiply up as well
                        if alpha < 1e-12 {
                            continue;
                        }
                        let q = 1.0 - alpha;
                        for (to, from) in [&mut *r, &mut *g, &mut *bl, &mut *al].into_iter().zip(&inner.px) {
                            to[x] = to[x] * q + from[x] * v;
                        }
                    }
                    inner.clear(x0, x1);
                    desk.free.push(inner);
                }
                _ => {}
            }
        }
        (a, b)
    }
}

wide! {
    /// Adds a group's shape, as far as `cover` leaves it, to what is covered.
    fn within(o: &mut [f32], cover: &[f32], shape: &[f32]) {
        for ((o, c), s) in o.iter_mut().zip(cover).zip(shape) {
            *o += (1.0 - *o) * (c * s);
        }
    }
}

wide! {
    fn shape_within(o: &mut [f32], cover: &[f32]) {
        for (o, c) in o.iter_mut().zip(cover) {
            *o += (1.0 - *o) * c;
        }
    }
}

wide! {
    /// Paints one colour over a row where `cover` says.
    fn solid(to: [&mut [f32]; 4], cover: &[f32], opacity: f32, color: Color) {
        // alpha itself is painted like a colour of 1
        for (to, c) in to.into_iter().zip([color[0], color[1], color[2], 1.0]) {
            for (to, cover) in to.iter_mut().zip(cover) {
                let v = cover * opacity * color[3];
                *to = *to * (1.0 - v) + c * v;
            }
        }
    }
}

wide! {
    /// Gives what has the alpha `from` one colour, multiplied by its own alpha if `clear`.
    fn filled(to: [&mut [f32]; 4], from: &[f32], color: Color, clear: bool) {
        let a = if clear { color[3] } else { 1.0 };
        for (to, c) in to.into_iter().zip([color[0], color[1], color[2], 1.0]) {
            for (to, from) in to.iter_mut().zip(from) {
                *to = c * (from * a);
            }
        }
    }
}

/// A paint made ready for a canvas: colours by `a * x + b * y + c`.
enum Ink {
    Solid(Color),
    Table {
        colors: Vec<Color>,
        a: f32,
        b: f32,
        c: f32,
    },
    /// `back`: from pixels to where the focus is 0 and the circle's radius 1. `focus`: as seen from the circle's centre there.
    Round {
        colors: Vec<Color>,
        back: [f32; 6],
        focus: [f32; 2],
    },
}

impl Ink {
    /// `ease`: how far the colour has changed after a part of the way.
    fn new(p: &Paint, m: Map, ease: fn(f32) -> f32) -> Result<Self, Error> {
        let g = match p {
            Paint::Solid(c) => return Ok(Ink::Solid(c.map(seen))),
            Paint::Gradient(g) => g,
            Paint::Radial(r) => return Ink::round(r, m),
            Paint::Group(..) => return Err(Error::Gradient),
        };
        let colors = table(&g.stops, ease)?;
        let (dx, dy, n) = slope(g);
        let Map([a, b, c, d, e, f]) = m.back().ok_or(Error::Number)?;
        let (dx, dy, n) = (dx as f64, dy as f64, n as f64);
        let (x, y) = (e - g.from[0] as f64, f - g.from[1] as f64);
        let [a, b, c] = [a * dx + b * dy, c * dx + d * dy, x * dx + y * dy].map(|v| (v / n) as f32);
        Ok(Ink::Table { colors, a, b, c })
    }

    fn round(r: &Radial, m: Map) -> Result<Self, Error> {
        let unit = [r.radius, 0.0, 0.0, r.radius, r.focus[0], r.focus[1]];
        let back = m.after(&r.transform).after(&unit).back().ok_or(Error::Number)?.0.map(|v| v as f32);
        let focus = [0, 1].map(|i| (r.focus[i] - r.center[i]) / r.radius);
        // outside, or so near the circle that nothing is left to divide by
        if !(focus[0] * focus[0] + focus[1] * focus[1] < 0.999) {
            return Err(Error::Gradient);
        }
        Ok(Ink::Round { colors: table(&r.stops, |t| t)?, back, focus })
    }

    /// Calls `put` with the colour of each pixel of row `y`, columns `x0..x1`.
    #[inline(always)]
    fn each(&self, y: usize, x0: usize, x1: usize, mut put: impl FnMut(usize, &Color)) {
        match self {
            Ink::Solid(color) => (x0..x1).for_each(|x| put(x, color)),
            Ink::Table { colors, a, b, c } => {
                let row = b * (y as f32 + 0.5) + c;
                let at = |x: usize| &colors[(((a * (x as f32 + 0.5) + row).clamp(0.0, 1.0) * 1024.0 + 0.5) as usize).min(1024)];
                if (a * (x1 - x0) as f32).abs() < 1e-4 {
                    let color = at(x0);
                    (x0..x1).for_each(|x| put(x, color));
                } else {
                    (x0..x1).for_each(|x| put(x, at(x)));
                }
            }
            Ink::Round { colors, back: [a, b, c, d, e, f], focus: [fx, fy] } => {
                let y = y as f32 + 0.5;
                let q = 1.0 - fx * fx - fy * fy;
                (x0..x1).for_each(|x| {
                    let h = x as f32 + 0.5;
                    let (u, v) = (a * h + c * y + e, b * h + d * y + f);
                    // the circle through this point, of all those between the focus and the last one
                    let along = u * fx + v * fy;
                    let t = (along + (along * along + q * (u * u + v * v)).sqrt()) / q;
                    put(x, &colors[((t.clamp(0.0, 1.0) * 1024.0 + 0.5) as usize).min(1024)]);
                });
            }
        }
    }
}

fn table(stops: &[(f32, Color)], ease: fn(f32) -> f32) -> Result<Vec<Color>, Error> {
    (0..=1024).map(|i| Some(color(stops, ease(i as f32 / 1024.0))?.map(seen))).collect::<Option<_>>().ok_or(Error::Gradient)
}

/// How the picture's pixels lie on the canvas: one begins at `start`, each is `fine` wide.
#[derive(Clone, Copy)]
struct Grid {
    start: usize,
    fine: usize,
    side: usize,
}

impl Grid {
    /// Where the picture's pixel that has `v` begins, and where the next one does.
    fn around(&self, v: usize) -> (usize, usize) {
        let ahead = self.start % self.fine;
        let next = (v + self.fine - ahead) / self.fine * self.fine + ahead;
        (next.saturating_sub(self.fine), next.min(self.side))
    }
}

/// How much of each pixel of a row a path covers. macOS puts layers together in the finished picture's pixels, so all of the
/// canvas' that make up one of those have the same.
struct Cover {
    v: Vec<f32>,
    sum: Vec<f32>,
    /// The columns that may have something, and the first row that needs another look.
    part: Option<(usize, usize)>,
    next: usize,
}

impl Cover {
    /// The memory one takes.
    fn bytes(side: usize) -> usize {
        size_of::<Self>() + (2 * side + 2) * size_of::<f32>()
    }
    fn new(side: usize) -> Self {
        Cover { v: vec![0.0; side + 2], sum: vec![], part: None, next: 0 }
    }
    /// Rows have to come in order.
    fn row(&mut self, s: &Shape, clips: &[Shape], y: usize, grid: Grid, clip: &mut [f32], hits: &mut Crossings) {
        if y < self.next {
            return;
        }
        let (first, next) = grid.around(y);
        self.next = next;
        self.part = if grid.fine == 1 { self.line(s, clips, y, clip, hits) } else { self.block(s, clips, first..next, grid, clip, hits) };
    }
    fn block(&mut self, s: &Shape, clips: &[Shape], rows: Range<usize>, grid: Grid, clip: &mut [f32], hits: &mut Crossings) -> Option<(usize, usize)> {
        let high = rows.len();
        self.sum.clear();
        self.sum.resize(grid.side, 0.0);
        let mut part = (grid.side, 0);
        for y in rows {
            if let Some((a, b)) = self.line(s, clips, y, clip, hits) {
                add(&mut self.sum[a..b], &self.v[a..b], 1.0);
                part = (part.0.min(a), part.1.max(b));
            }
        }
        if part.0 >= part.1 {
            return None;
        }
        let (from, mut x) = (grid.around(part.0).0, grid.around(part.0).0);
        while x < part.1 {
            let to = grid.around(x).1;
            let all: f32 = self.sum[x..to].iter().sum();
            self.v[x..to].fill(all / (high * (to - x)) as f32);
            x = to;
        }
        Some((from, x))
    }
    fn line(&mut self, s: &Shape, clips: &[Shape], y: usize, clip: &mut [f32], hits: &mut Crossings) -> Option<(usize, usize)> {
        let side = self.v.len() - 2;
        let (x0, x1) = s.cover(y, side, &mut self.v, hits)?;
        for c in clips {
            let (c0, c1) = c.cover(y, side, clip, hits)?;
            for x in x0..x1 {
                self.v[x] *= if (c0..c1).contains(&x) { clip[x] } else { 0.0 };
            }
        }
        Some((x0, x1))
    }
}

fn slope(g: &Gradient) -> (f32, f32, f32) {
    let (dx, dy) = (g.to[0] - g.from[0], g.to[1] - g.from[1]);
    let n = dx * dx + dy * dy;
    (dx, dy, if n > 0.0 { n } else { 1.0 })
}

fn color(stops: &[(f32, Color)], t: f32) -> Option<Color> {
    let first = stops.first()?;
    let mut before = first;
    for s in stops {
        if t <= s.0 {
            let f = if s.0 > before.0 { ((t - before.0) / (s.0 - before.0)).max(0.0) } else { 1.0 };
            // mixed multiplied by alpha, as macOS does with a graphics card: a clear stop then lends no colour of its own
            let (p, q) = (before.1, s.1);
            let a = p[3] + f * (q[3] - p[3]);
            let mix = |i: usize| if a > 0.0 { (p[i] * p[3] * (1.0 - f) + q[i] * q[3] * f) / a } else { p[i] };
            return Some([mix(0), mix(1), mix(2), a]);
        }
        before = s;
    }
    Some(before.1)
}

fn check_picture(p: &Picture) -> Result<(), Error> {
    if p.width == 0 || p.px.is_empty() || p.px.len() % p.width != 0 {
        return Err(Error::Picture);
    }
    // no file of ours holds one that small, see `seen`
    let good = |c: &Color| c.iter().all(|v| v.abs() < 1e6 && (*v == 0.0 || v.abs() > 1e-30)) && (0.0..=1.0).contains(&c[3]);
    if p.px.iter().all(good) {
        Ok(())
    } else {
        Err(Error::Number)
    }
}

/// What `Later` stands for.
fn fetch(l: &Later) -> Result<Picture, Error> {
    let n = l.width.checked_mul(l.height).filter(|n| (1..=MOST_PIXELS).contains(n)).ok_or(Error::Picture)?;
    let mut p = Picture { width: l.width, px: vec![[0.0; 4]; n] };
    if !(l.get)(&mut p.px) {
        return Err(Error::Picture);
    }
    check_picture(&p).map(|_| p)
}

/// Every number of an icon has to be one, and none may be absurd: what follows counts on it.
fn check(icon: &Icon) -> Result<(), Error> {
    let good = |v: &[f32]| if v.iter().all(|v| v.abs() < 1e6) { Ok(()) } else { Err(Error::Number) };
    // more than all of it, or less than nothing, multiplies up to what is no number any more
    let share = |v: f32| if (0.0..=1.0).contains(&v) { Ok(()) } else { Err(Error::Number) };
    let color = |c: &Color| good(c).and(share(c[3]));
    let stops = |s: &[(f32, Color)]| s.iter().try_for_each(|s| good(&[s.0]).and(color(&s.1)));
    let gradient = |g: &Gradient| good(&[g.from, g.to].concat()).and(stops(&g.stops));
    let paint = |p: &Paint| match p {
        Paint::Solid(c) => color(c),
        Paint::Gradient(g) => gradient(g),
        Paint::Radial(r) if !(r.radius > 0.0) => Err(Error::Gradient),
        Paint::Radial(r) => good(&[r.radius]).and(good(&r.center)).and(good(&r.focus)).and(good(&r.transform)).and(stops(&r.stops)),
        Paint::Group(..) => Ok(()),
    };
    fn paths(all: &[Path], depth: usize, one: &impl Fn(&Path) -> Result<(), Error>) -> Result<(), Error> {
        if depth > DEPTH {
            return Err(Error::Costly);
        }
        all.iter().try_for_each(|p| {
            one(p)?;
            let Paint::Group(inside, mask) = &p.paint else { return Ok(()) };
            paths(inside, depth + 1, one)?;
            mask.iter().try_for_each(|m| paths(&m.0, depth + 1, one))
        })
    }
    if let Look::TintedLight(Tint::Custom(c)) | Look::TintedDark(Tint::Custom(c)) = &icon.look {
        c.iter().try_for_each(|v| share(*v))?;
    }
    icon.background.iter().try_for_each(gradient)?;
    for g in &icon.groups {
        if g.blend > PLUS_LIGHTER {
            return Err(Error::Blend(g.blend));
        }
        share(g.opacity)?;
        good(&[g.translucency, g.shadow_opacity, g.lens[0], g.lens[1]])?;
        // 1 is the most any icon of 27.3 has. The work grows with it, so a broken file could keep the PC busy for hours.
        if !(0.0..=1.0).contains(&g.blur) {
            return Err(Error::Number);
        }
        for l in &g.layers {
            if l.blend > PLUS_LIGHTER {
                return Err(Error::Blend(l.blend));
            }
            good(&l.frame)?;
            share(l.opacity)?;
            good(&l.view)?;
            // a drawing far smaller or larger than any would make every number in it absurd
            if !(l.view.iter().all(|v| (1e-3..=1e6).contains(v)) && l.frame[2] > 0.0 && l.frame[3] > 0.0)
                || l.mirrored && (l.picture.is_some() || l.later.is_some())
            {
                return Err(Error::Number);
            }
            l.fill.iter().try_for_each(paint)?;
            paths(&l.paths, 0, &|p| {
                share(p.opacity).and(paint(&p.paint))?;
                p.clips.iter().chain([&p.outline]).try_for_each(|o| good(&o.transform))
            })?;
            l.picture.iter().try_for_each(check_picture)?;
        }
    }
    Ok(())
}

wide! {
    /// Paints a premultiplied row over another; `o` is the opacity of what is painted.
    fn over(to: [&mut [f32]; 4], from: [&[f32]; 4], o: f32) {
        let n = from[3].len();
        let a = &from[3][..n];
        for (to, from) in to.into_iter().zip(from) {
            for ((to, from), a) in to[..n].iter_mut().zip(&from[..n]).zip(a) {
                *to = *to * (1.0 - a * o) + from * o;
            }
        }
    }
}

/// What `kind` makes of a colour `s` over `b`.
#[inline(always)]
fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

#[inline(always)]
fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// `c` made as light as `l`, and as strong as fits between 0 and 1.
#[inline(always)]
fn with_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    let c = c.map(|v| v + d);
    let (low, high) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    let k = if low < 0.0 { l / (l - low).max(1e-6) } else { 1.0 };
    let c = c.map(|v| l + (v - l) * k);
    let k = if high > 1.0 { (1.0 - l) / (high - l).max(1e-6) } else { 1.0 };
    c.map(|v| l + (v - l) * k)
}

#[inline(always)]
fn with_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (low, d) = (c[0].min(c[1]).min(c[2]), sat(c));
    // a grey has no hue, rounding must not give it one
    let k = if d > 1e-3 { s / d } else { 0.0 };
    c.map(|v| (v - low) * k)
}

/// What `kind` makes of a colour `s` over `b`. The formulas are those of the PDF specification (ISO 32000, 11.3.5) but for soft
/// light, where a real Mac uses the first half of its formula for every colour. Not cut to 0 to 1: that comes after the opacity.
#[inline(always)]
fn mixed(kind: u32, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
    let each = |f: fn(f32, f32) -> f32| [f(b[0], s[0]), f(b[1], s[1]), f(b[2], s[2])];
    let hard = |s: f32, b: f32| if s <= 0.5 { 2.0 * s * b } else { 1.0 - 2.0 * (1.0 - s) * (1.0 - b) };
    match kind {
        MULTIPLY => each(|b, s| b * s),
        SCREEN => each(|b, s| b + s - b * s),
        OVERLAY => std::array::from_fn(|i| hard(b[i], s[i])),
        DARKEN => each(f32::min),
        LIGHTEN => each(f32::max),
        HARD_LIGHT => std::array::from_fn(|i| hard(s[i], b[i])),
        PLUS_DARKER => each(|b, s| b + s - 1.0),
        PLUS_LIGHTER => each(|b, s| b + s.max(0.0)),
        DODGE => each(|b, s| if b <= 0.0 { 0.0 } else { b / (1.0 - s).max(1e-6) }),
        BURN => each(|b, s| {
            if b >= 1.0 {
                1.0
            } else if s <= 0.0 {
                0.0
            } else {
                1.0 - (1.0 - b) / s.max(1e-6)
            }
        }),
        SOFT_LIGHT => each(|b, s| b - (1.0 - 2.0 * s) * b * (1.0 - b)),
        DIFFERENCE => each(|b, s| (b - s).abs()),
        EXCLUSION => each(|b, s| b + s - 2.0 * b * s),
        HUE => with_lum(with_sat(s, sat(b)), lum(b)),
        SATURATION => with_lum(with_sat(b, sat(s)), lum(b)),
        COLOR => with_lum(s, lum(b)),
        LUMINOSITY => with_lum(b, lum(s)),
        _ => s,
    }
}

/// Cuts a colour, multiplied by `a`, to what Display P3 can show: as macOS does, last of all. The other channels change with one
/// that is cut. `most`: how far up that goes. `cuts` counts the colours that took long.
#[inline(always)]
fn within_p3(c: [f32; 3], a: f32, most: f32, cuts: &mut usize) -> [f32; 3] {
    if c.iter().all(|v| (0.0..=a).contains(v)) {
        return c;
    }
    *cuts += 1;
    let curve = |v: f32, f: fn(f32) -> f32| f(v.abs()).copysign(v);
    let linear = |v: f32| curve(v, |v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    let times = |m: [[f32; 3]; 3], c: [f32; 3]| m.map(|m| m[0] * c[0] + m[1] * c[1] + m[2] * c[2]);
    // the power of a number no colour has any more would be infinite, and 0 times that no number
    let c_p3 = c.map(|v| linear((v / a).clamp(-1e6, 1e6)));
    let p3 = times([[0.822_462, 0.177_538, 0.0], [0.033_194, 0.966_806, 0.0], [0.017_083, 0.072_397, 0.910_520]], c_p3);
    if p3.iter().all(|v| (0.0..=most).contains(v)) {
        return c;
    }
    let to = [[1.224_940_2, -0.224_940_2, 0.0], [-0.042_056_95, 1.042_057, 0.0], [-0.019_637_55, -0.078_636_05, 1.098_273_6]];
    let curved = |v: f32| curve(v, |v| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 });
    times(to, p3.map(|v| v.clamp(0.0, most))).map(|v| a * curved(v))
}

wide! {
    /// `body` with a way to blend. What shines through (`1 - q`) is left out of the blending, and out of the cut after it.
    fn body_mixed(o: [&mut [f32]; 3], c: [&[f32]; 3], alpha: &[f32], q: f32, tone: f32, op: f32, kind: u32, cuts: &mut usize) {
        let [r, g, b] = o;
        for x in 0..alpha.len() {
            if alpha[x] <= 1e-4 {
                continue;
            }
            let back = [r[x] / tone, g[x] / tone, b[x] / tone];
            let a = alpha[x] * op;
            let m = mixed(kind, back, [c[0][x] / alpha[x], c[1][x] / alpha[x], c[2][x] / alpha[x]]);
            let v: [f32; 3] = std::array::from_fn(|i| {
                let v = back[i] * (1.0 - a) + m[i] * a;
                let v = if matches!(kind, DODGE | BURN | PLUS_LIGHTER) { v.clamp(0.0, 1.0) } else { v };
                back[i] * (1.0 - q) + v * q
            });
            let v = within_p3(v, 1.0, look::BRIGHTER, cuts).map(|v| v * tone);
            (r[x], g[x], b[x]) = (v[0], v[1], v[2]);
        }
    }
}

wide! {
    /// `body_mixed` for one plane of clear icons. They blend the darker lightness the canvas holds, all others what is in the file:
    /// those have a `white` below 1.
    fn body_clear(o: &mut [f32], c: &[f32], alpha: &[f32], q: f32, tone: [f32; 2], op: f32, kind: u32) {
        let [tone, white] = tone;
        for ((o, c), alpha) in o.iter_mut().zip(c).zip(alpha) {
            if *alpha <= 1e-4 {
                continue;
            }
            let (back, a) = (*o / white, alpha * op);
            let v = back * (1.0 - a) + mixed(kind, [back; 3], [c / alpha * tone / white; 3])[0] * a;
            let v = if matches!(kind, DODGE | BURN | PLUS_LIGHTER) { v.clamp(0.0, 1.0) } else { v };
            *o = (back * (1.0 - q) + v * q).clamp(0.0, 1.0) * white;
        }
    }
}

wide! {
    /// A layer's row blended with what its group holds so far, all multiplied by their alpha.
    fn blended(to: [&mut [f32]; 4], from: [&[f32]; 4], o: f32, kind: u32, most: f32, cuts: &mut usize) {
        let [r, g, b, a] = to;
        for x in 0..a.len() {
            let (before, al) = (a[x], from[3][x] * o);
            if al <= 1e-4 {
                continue;
            }
            let (d, s) = ([r[x], g[x], b[x]], [from[0][x] * o, from[1][x] * o, from[2][x] * o]);
            let all = if kind >= PLUS_DARKER { (before + al).min(1.0) } else { before + al - before * al };
            a[x] = all;
            let v = if kind == PLUS_LIGHTER {
                std::array::from_fn(|i| (d[i] + s[i]).min(most))
            } else if kind == PLUS_DARKER {
                std::array::from_fn(|i| all - (before - d[i]) - (al - s[i]))
            } else if before <= 1e-4 {
                s
            } else {
                let m = mixed(kind, d.map(|v| v / before), s.map(|v| v / al));
                std::array::from_fn(|i| {
                    let v = s[i] * (1.0 - before) + d[i] * (1.0 - al) + al * before * m[i];
                    if kind == DODGE || kind == BURN { v.clamp(0.0, all) } else { v }
                })
            };
            let v = if kind == PLUS_LIGHTER { v } else { within_p3(v, all, look::BRIGHTER, cuts) };
            (r[x], g[x], b[x]) = (v[0], v[1], v[2]);
        }
    }
}

wide! {
    /// `q`: how solid the row is.
    fn body(o: &mut [f32], c: &[f32], alpha: &[f32], q: f32, tone: f32, op: f32) {
        let n = o.len();
        let (c, alpha) = (&c[..n], &alpha[..n]);
        for x in 0..n {
            let al = alpha[x];
            o[x] = o[x] * (1.0 - al * op) + (o[x] * al * (1.0 - q) + c[x] * tone * q) * op;
        }
    }
}

/// How light the line along the outline is on black, and from which brightness on there is none. The same in every look: from a
/// real Mac's pictures of greys and colours.
const LINE: (f32, f32) = (0.15, 0.1);

wide! {
    /// Sets `bad` if one of these is no finite number. The last steps cut an infinite one to white, so that it has to be found before.
    fn unsound(v: &[f32], bad: &mut u32) {
        *bad |= v.iter().fold(0, |b, v| b | u32::from(v.to_bits() & 0x7fff_ffff >= 0x7f80_0000));
    }
}

wide! {
    fn finish_row(o: [&mut [f32]; 3], rim: &[f32], line: &[f32], mask: &[f32], brighter: f32, strong: f32, least: f32, most: f32) {
        let [r, g, b] = o;
        for (((((r, g), b), rim), line), m) in r.iter_mut().zip(g).zip(b).zip(rim).zip(line).zip(mask) {
            let c = [*r, *g, *b].map(|c| ((c + rim * strong) * brighter).clamp(least, most));
            let not_black = c.map(|c| c.max(0.0));
            let light = 0.2126 * not_black[0] + 0.7152 * not_black[1] + 0.0722 * not_black[2];
            let part = (1.0 - light / LINE.1).max(0.0) * line;
            let c: [f32; 3] = std::array::from_fn(|i| c[i] + part * (not_black[i] - c[i] + LINE.0 * (1.0 - not_black[i])));
            (*r, *g, *b) = (c[0] * m, c[1] * m, c[2] * m);
        }
    }
}

wide! {
    /// Only the brightness stays.
    fn grey_row(o: [&mut [f32]; 3], black: f32, more: f32) {
        let [r, g, b] = o;
        for ((r, g), b) in r.iter_mut().zip(g).zip(b) {
            let light = black + more * (0.2126 * *r + 0.7152 * *g + 0.0722 * *b);
            (*r, *g, *b) = (light, light, light);
        }
    }
}

/// What a real Mac calls white in clear icons. A picture can hold 1.
const WHITEST: f32 = look::BRIGHTER;

/// What becomes of black in dark tinted icons, in the pictures macOS stores.
const TINTED_BLACK: f32 = 0.1;

/// Read off a real Mac's pictures of 144 colours in every tint. All lie on straight lines, which are cut off at black and white.
impl Tint {
    /// What becomes of black, and what white has more, in red, green and blue; None: not known.
    fn light(self) -> Option<[[f32; 2]; 3]> {
        Some(match self {
            Tint::Red => [[0.9243, 0.1352], [0.1900, 0.7585], [0.2554, 0.7028]],
            Tint::Orange => [[1.0006, 0.0713], [0.4809, 0.5092], [-0.0022, 0.7380]],
            Tint::Yellow => [[1.0059, 0.0593], [0.7513, 0.2748], [-0.1405, 0.7834]],
            Tint::Green => [[0.2618, 0.6969], [0.7241, 0.3043], [0.2331, 0.7213]],
            Tint::Blue => [[-0.1352, 0.8072], [0.4952, 0.4823], [1.0008, 0.0646]],
            Tint::Purple => [[0.6220, 0.3907], [0.2590, 0.6999], [0.5975, 0.4116]],
            Tint::Pink => [[1.0162, 0.0626], [0.2703, 0.6889], [0.6190, 0.3917]],
            Tint::Graphite => [[0.5906, 0.4176]; 3],
            Tint::Custom(_) => return None,
        })
    }

    /// What white becomes, without the black in it.
    fn dark(self) -> [f32; 3] {
        match self {
            Tint::Red => [0.8789, 0.2183, 0.2414],
            Tint::Orange => [0.9685, 0.5084, 0.1034],
            Tint::Yellow => [0.9987, 0.7789, 0.1466],
            Tint::Green => [0.3828, 0.7293, 0.2731],
            Tint::Blue => [0.0, 0.4766, 0.9974],
            Tint::Purple => [0.5851, 0.2387, 0.5894],
            Tint::Pink => [0.9685, 0.3082, 0.6182],
            Tint::Graphite => [0.5960; 3],
            Tint::Custom([r, g, b, strong]) => {
                let grey = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                [r, g, b].map(|v| grey + (v - grey) * strong)
            }
        }
    }
}

wide! {
    /// The last step of clear and tinted icons, for one of the three colours: what becomes of black, what white has more, and what
    /// the dark takes. The square's rim lies on top of that. `from`: the lightness, and what isn't dark.
    fn clear_row(o: &mut [f32], from: [&[f32]; 2], rim: [&[f32]; 2], mask: &[f32], grey: [f32; 3], tone: f32) {
        for (((((o, l), undimmed), light), dark), m) in o.iter_mut().zip(from[0]).zip(from[1]).zip(rim[0]).zip(rim[1]).zip(mask) {
            let l = *l / tone;
            // little is left of the rim's dark line below black, but not of those of the glass
            let beyond = (dark - l.max(0.0)).max(0.0);
            let v = (grey[0] + grey[1] * (l - dark + beyond * (5.0 / 6.0)) - grey[2] * (1.0 - undimmed)).clamp(0.0, WHITEST);
            // up to white, but the weaker the light, the less far
            let v = v + (light * (0.1994 + 0.15 * v)).min((WHITEST - v) * (1.55 * light).min(1.0));
            *o = v * m;
        }
    }
}

wide! {
    /// The same for dark tinted icons: there the rim's light and dark come before the colour.
    fn dark_tint_row(o: &mut [f32], from: &[f32], rim: [&[f32]; 2], mask: &[f32], grey: [f32; 3], tone: f32) {
        for ((((o, l), light), dark), m) in o.iter_mut().zip(from).zip(rim[0]).zip(rim[1]).zip(mask) {
            *o = (grey[0] + grey[1] * (*l / tone + light - dark)).clamp(TINTED_BLACK, WHITEST) * m;
        }
    }
}

wide! {
    /// The same for light tinted icons: the rim's light makes the colour stronger, too. `grey`: also for the
    /// colour's lightness.
    fn light_tint_row(
        o: &mut [f32],
        from: [&[f32]; 2],
        rim: [&[f32]; 2],
        mask: &[f32],
        grey: [[f32; 3]; 2],
        tone: f32,
    ) {
        for (((((o, l), undimmed), light), dark), m) in o.iter_mut().zip(from[0]).zip(from[1]).zip(rim[0]).zip(rim[1]).zip(mask) {
            let l = *l / tone;
            let beyond = (dark - l.max(0.0)).max(0.0);
            // what is below black stays there under the light
            let [v, mean] = grey.map(|g| (g[0] + g[1] * (l - dark + beyond) - g[2] * (1.0 - undimmed)) * (1.0 - 0.25 * beyond));
            let more = light * (0.1994 + 0.15 * v + 0.25 * (v - mean));
            let v = v + more.min((WHITEST - v).max(0.0) * (1.55 * light).min(1.0));
            *o = v.clamp(0.0, WHITEST) * m;
        }
    }
}

impl Canvas {
    /// How coarsely curves are cut, see `Shape::pixel`. macOS does it so at 14 pixels too, but there one of its icons then comes
    /// out further from it (Stocks at 16 points, by 1 of 255 in the mean; why isn't known).
    fn curves(&self) -> f32 {
        if self.square < 16 {
            0.0
        } else {
            self.fine as f32
        }
    }

    /// For pictures whose square is `square` pixels wide. The canvas' own is a multiple of that, so that nothing is stretched.
    pub fn new(square: usize, lines: Lines, rim: Rim) -> Self {
        let side = match square {
            ..=208 => 256,
            ..=416 => 512,
            _ => 1024,
        };
        let wide = match side * 13 / 16 / square {
            0 => 824,
            n => n * square,
        };
        let coarse = side / 256;
        let plane = |_| Plane::new(side);
        Canvas {
            side,
            lines,
            rim,
            k: wide as f32 / 824.0,
            start: (side - wide) / 2,
            wide,
            square,
            fine: (wide / square).max(1),
            coarse,
            up: Up::new(side, coarse),
            out: [0; 3].map(plane),
            group: [0; 4].map(plane),
            outline: Plane::new(side),
            behind: Default::default(),
            low: Default::default(),
            low_tmp: Plane::new(256),
            elements: Elements::default(),
            late: false,
            lined: false,
            casters: Casters::default(),
            clear: None,
            budget: Budget::new(),
        }
    }

    /// `open`: for `draw_open`, else for `draw`.
    pub fn draw(&mut self, icon: &Icon, open: bool) -> Result<(), Error> {
        check(icon)?;
        let brighter = if icon.background.is_some() { look::BRIGHTER } else { 1.0 };
        let (least, most) = if open { (-1.0, crate::OPEN_MOST) } else { (0.0, 1.0) };
        match (&icon.background, icon.look) {
            (Some(g), Look::Light | Look::Dark) => self.background(g)?,
            (Some(_), Look::TintedDark(_)) => self.tinted_ground(),
            // clear icons have none
            _ => self.out.iter_mut().for_each(|p| p.all_mut().fill(0.0)),
        }
        if !matches!(icon.look, Look::Light | Look::Dark) {
            self.out[1].all_mut().fill(1.0);
        }
        // from a real Mac's pictures of test icons: grey 0.99 isn't pale, grey 0.995 and (0.98, 1, 1) are; one such stop is enough,
        // and nothing that lies on the background counts
        let pale = icon.background.as_ref().is_some_and(|b| b.stops.iter().any(|s| s.1[..3].iter().sum::<f32>() / 3.0 > 0.991));
        self.casters.dark = icon.background.as_ref().is_some_and(shadow::dark);
        let tone = match (&icon.background, icon.look) {
            (None, _) => 1.0,
            (_, Look::Light | Look::Dark) => look::WHITE,
            _ => look::CLEAR_WHITE,
        };
        // what becomes of black and of white, in the pictures macOS stores
        let clear = match icon.look {
            Look::Light | Look::Dark => None,
            Look::ClearDark => Some([[0.1728, 0.7758]; 3]),
            Look::ClearLight => Some([[0.5023, 0.4914]; 3]),
            Look::TintedDark(t) => Some(t.dark().map(|v| [TINTED_BLACK, (1.0 - TINTED_BLACK) * v])),
            Look::TintedLight(t) => Some(t.light().ok_or(Error::Look("what a tint of one's own does to light icons isn't known"))?),
        };
        let shade = WHITEST * look::CLEAR_SHADE;
        let clear = clear.map(|c| match icon.look {
            // the lines come before the colour
            Look::TintedDark(_) => c.map(|[black, more]| [black, more, 0.0]),
            _ => c.map(|[black, more]| [black, more, shade]),
        });
        self.clear = clear.map(|[[black, more, _], ..]| match icon.look {
            Look::TintedDark(_) => {
                let whole = tone / (1.0 - TINTED_BLACK);
                Clear { strong: look::TINTED_LINES, most: whole * (WHITEST - TINTED_BLACK), shade: 0.0, now: whole * shade, white: tone }
            }
            Look::TintedLight(_) => Clear { strong: [1.0; 2], most: tone * look::TINTED_WHITE, shade: 1.0, now: 0.0, white: 1.0 },
            _ => Clear { strong: [1.0; 2], most: tone * (WHITEST - black) / more, shade: 1.0, now: 0.0, white: 1.0 },
        });
        self.lined = false;
        for g in &icon.groups {
            self.group(g, pale, tone)?;
            self.lined |= g.edges;
        }
        #[cfg(test)]
        if let Some(v) = tests::PUT.get() {
            self.out[2].row_mut(self.side / 2)[self.side / 2] = v;
        }
        self.finish(icon.look, clear, tone, brighter, [least, most])
    }

    /// The last step. A picture with anything in it that is no finite number is an error: macOS draws that icon.
    fn finish(&mut self, look: Look, clear: Option<[[f32; 3]; 3]>, tone: f32, brighter: f32, [least, most]: [f32; 2]) -> Result<(), Error> {
        let mut bad = 0;
        for y in 0..self.side {
            self.out.iter().for_each(|p| unsound(p.row(y), &mut bad));
        }
        if bad != 0 {
            return Err(Error::Number);
        }
        let f = frame(self.side, self.wide);
        if let Some(clear) = clear {
            let rim = frame::clear_rim(self.side, self.wide, matches!(look, Look::TintedDark(_)));
            // how much of a colour's lightness is red, green and blue
            let mean = [0, 1, 2].map(|i| 0.2126 * clear[0][i] + 0.7152 * clear[1][i] + 0.0722 * clear[2][i]);
            let mut from = [0; 2].map(|_| vec![0.0; self.side]);
            for y in 0..self.side {
                from.iter_mut().zip(&self.out).for_each(|(v, p)| v.copy_from_slice(p.row(y)));
                for (p, grey) in self.out.iter_mut().zip(clear) {
                    let from = from.each_ref().map(|v| &v[..]);
                    let (o, rim, mask) = (p.row_mut(y), rim.each_ref().map(|p| p.row(y)), f.mask.row(y));
                    match look {
                        Look::TintedDark(_) => dark_tint_row(o, from[0], rim, mask, grey, tone),
                        Look::TintedLight(_) => light_tint_row(o, from, rim, mask, [grey, mean], tone),
                        _ => clear_row(o, from, rim, mask, grey, tone),
                    }
                }
            }
            return Ok(());
        }
        let line = frame::line(self.side, self.wide, self.rim);
        for y in 0..self.side {
            let rgb = self.out.each_mut().map(|p| p.row_mut(y));
            finish_row(rgb, f.rim.row(y), line.row(y), f.mask.row(y), brighter, self.rim.strong, least, most);
        }
        Ok(())
    }

    /// What lies behind all in dark tinted icons, whatever the icon's own background: a weak light from above.
    fn tinted_ground(&mut self) {
        for y in 0..self.side {
            let v = (y as f32 + 0.5 - self.start as f32) / self.wide as f32;
            let v = look::CLEAR_WHITE * 0.1533 * (1.0 - (v - 0.1) / 0.8).clamp(0.0, 1.0);
            self.out.iter_mut().for_each(|p| p.row_mut(y).fill(v));
        }
    }

    fn background(&mut self, g: &Gradient) -> Result<(), Error> {
        self.budget.work(self.side * (g.stops.len() * 8 + self.side))?;
        let (dx, dy, n) = slope(g);
        for y in 0..self.side {
            let v = (y as f32 + 0.5 - self.start as f32) / self.wide as f32;
            let v = ((v - look::COURSE[0]) / (look::COURSE[1] - look::COURSE[0])).clamp(0.0, 1.0);
            let c = color(&g.stops, ((0.5 - g.from[0]) * dx + (v - g.from[1]) * dy) / n).ok_or(Error::Gradient)?;
            for (p, c) in self.out.iter_mut().zip(c) {
                p.row_mut(y).fill(c * look::WHITE);
            }
        }
        Ok(())
    }

    /// Paints a layer into the group and says where; None when nothing of it is on the canvas.
    fn layer(&mut self, l: &Layer) -> Result<Option<Area>, Error> {
        let (side, k, start) = (self.side, self.k, self.start as f32);
        let opacity = seen(l.opacity);
        let [x, y, w, h] = l.frame;
        let place = [start + x * SQUARE * k, start + y * SQUARE * k, w * SQUARE * k, h * SQUARE * k];
        let a = place[2] / l.view[0];
        let [a, e] = if l.mirrored { [-a, place[0] + place[2]] } else { [a, place[0]] };
        let map = Map([a, 0.0, 0.0, place[3] / l.view[1], e, place[1]].map(f64::from));
        let before = self.budget.in_use();
        let mut b = NOWHERE;
        let mut parts = Making { map: &map, side, budget: &self.budget, pixel: self.curves() }.all(&l.paths, l.fill.is_some(), &mut b)?;
        let later = l.later.as_ref().map(fetch).transpose()?;
        let pixels = later.as_ref().or(l.picture.as_ref()).map(|p| Pixels::new(p, place, side, self.fine));
        if let Some(p) = &pixels {
            self.budget.work(p.work())?;
        }
        if pixels.is_some() {
            b = [b[0].min(place[0]), b[1].min(place[1]), b[2].max(place[0] + place[2]), b[3].max(place[1] + place[3])];
        }
        let near = |v: f32| (v.max(0.0) as usize).min(side);
        let grid = Grid { start: self.start, fine: self.fine, side };
        let up = |v: usize| if v == 0 { 0 } else { grid.around(v - 1).1 };
        let [x0, y0] = [b[0], b[1]].map(|v| grid.around(near(v)).0);
        let area = Area { x0, y0, x1: up(near(b[2].ceil() + 1.0)), y1: up(near(b[3].ceil())) };
        if b[0] > b[2] || area.is_empty() {
            return Ok(None);
        }
        let element = l.glass && self.elements.on;
        let curved = pixels.is_some() || curved(&l.paths);
        self.late |= curved && l.glass && opacity > 0.0;
        let size = (area.x1 - area.x0) * (area.y1 - area.y0);
        self.budget.work(size * (40 + cost::blend(kind(l.blend))))?;
        let mut kept = 0;
        if element {
            kept = Elements::bytes(area);
            self.budget.take(kept)?;
            self.budget.work(size * 4)?;
            self.elements.add(area, curved);
        }
        let caster = l.glass && self.casters.on;
        if caster {
            let bytes = self.casters.bytes(area);
            kept += bytes;
            self.budget.take(bytes)?;
            self.budget.work(size * 30)?;
            self.casters.add(area);
        }
        let whole = Map([(b[2] - b[0]).max(1e-3), 0.0, 0.0, (b[3] - b[1]).max(1e-3), b[0], b[1]].map(f64::from));
        // unlike the gradients in a drawing and the background's, this one starts and ends gently
        l.fill.iter().try_for_each(|p| {
            // a caster is painted twice
            self.budget.work(size * cost::ink(p) * (1 + usize::from(caster)))?;
            Making { map: &whole, side, budget: &self.budget, pixel: self.curves() }.ink(p)
        })?;
        let fill = l.fill.as_ref().map(|p| Ink::new(p, whole, |t| t * t * (3.0 - 2.0 * t))).transpose()?;

        let mut desk = Desk { grid, clip: vec![0.0; side + 2], hits: Crossings::new(), free: vec![], cover: vec![0.0; side + 2] };
        let mut line = Row::new(side);
        let mut alpha: Vec<f32> = vec![];
        let mut cast: [Vec<f32>; 4] = std::array::from_fn(|_| vec![0.0; if caster && fill.is_some() { side } else { 0 }]);
        for y in area.y0..area.y1 {
            if let Some(p) = &pixels {
                p.row(y, &mut line.px);
                line.within.copy_from_slice(&line.px[3]);
            }
            let (mut a, mut b) = Part::draw(&mut parts, y, &mut line, &mut desk);
            if pixels.is_some() {
                (a, b) = (a.min(area.x0), b.max(area.x1));
            }
            if a >= b {
                continue;
            }
            let Row { px: row, within } = &mut line;
            if element {
                self.elements.row(y, a, &within[a..b]);
            }
            if l.glass {
                for (o, v) in self.outline.row_mut(y)[a..b].iter_mut().zip(&within[a..b]) {
                    *o = o.max(*v);
                }
            }
            if let Some(ink) = &fill {
                // a fill casts as if it were opaque, even a clear one
                if let Ink::Solid(color) = ink {
                    alpha.clear();
                    alpha.extend_from_slice(&row[3][a..b]);
                    if caster {
                        filled(cast.each_mut().map(|v| &mut v[a..b]), &alpha, *color, false);
                    }
                    filled(row.each_mut().map(|v| &mut v[a..b]), &alpha, *color, true);
                } else {
                    if caster {
                        let [r, g, bl, al] = &mut cast;
                        ink.each(y, a, b, |x, c| {
                            let v = row[3][x];
                            (r[x], g[x], bl[x], al[x]) = (c[0] * v, c[1] * v, c[2] * v, v);
                        });
                    }
                    let [r, g, bl, al] = &mut *row;
                    ink.each(y, a, b, |x, c| {
                        let v = al[x] * c[3];
                        (r[x], g[x], bl[x], al[x]) = (c[0] * v, c[1] * v, c[2] * v, v);
                    });
                }
            }
            if self.clear.is_some() {
                for [r, g, bl, _] in [&mut *row, &mut cast].into_iter().filter(|o| !o[0].is_empty()) {
                    grey_row([&mut r[a..b], &mut g[a..b], &mut bl[a..b]], 0.0, 1.0);
                }
            }
            if caster {
                let paint = if fill.is_some() { &cast } else { &row };
                self.casters.row(y, a, &within[a..b], paint.each_ref().map(|v| &v[a..b]), opacity);
            }
            if l.glass {
                within[a..b].fill(0.0);
            }
            let kind = kind(l.blend);
            let most = if self.clear.is_some() { 1.0 } else { 1.2 };
            if kind != 0 {
                let mut cuts = 0;
                blended(self.group.each_mut().map(|p| &mut p.row_mut(y)[a..b]), row.each_ref().map(|v| &v[a..b]), opacity, kind, most, &mut cuts);
                self.budget.work(cuts * cost::CUT)?;
            } else {
                over(self.group.each_mut().map(|p| &mut p.row_mut(y)[a..b]), row.each_ref().map(|v| &v[a..b]), opacity);
            }
            line.clear(a, b);
        }
        drop(parts);
        self.budget.back_to(before + kept as u64);
        Ok(Some(area))
    }

    fn group(&mut self, g: &Group, pale: bool, tone: f32) -> Result<(), Error> {
        self.budget.work(1000)?;
        let glass = g.layers.iter().any(|l| l.glass);
        // even glass that can't be seen itself bends and blurs what is behind it
        let unseen = g.opacity <= 0.0;
        let opacity = seen(g.opacity);
        if unseen && !(glass && (g.blur > 0.0 || g.lens[0] != 0.0)) {
            return Ok(());
        }
        // the elements of the last group are gone
        self.budget.back_to(0);
        self.elements.start(g);
        self.late = false;
        self.casters.start(g, self.side);
        let (mut area, mut panes): (Option<Area>, Option<Area>) = (None, None);
        for l in &g.layers {
            if let Some(a) = self.layer(l)? {
                area = Some(area.map_or(a, |b| a.join(&b)));
                if l.glass {
                    panes = Some(panes.map_or(a, |b| a.join(&b)));
                }
            }
        }
        let Some(b) = area else { return Ok(()) };
        // the glass layers alone, clear ones as well, say where the glass begins and ends; it goes for all layers of the group
        let panes = panes.unwrap_or(b);
        let lit = self.elements.areas();
        let size = [b.x1 - b.x0, b.y1 - b.y0];
        self.budget.work(self.group_work(g, glass, size, &lit))?;
        if !lit.is_empty() {
            // the joined outline while each bends on its own, and which pixels are taken
            self.budget.take(self.side * self.side * 5)?;
        }
        self.shadow_cost()?;
        if self.clear.is_some() {
            // Clear and tinted icons are lightness in the first plane, and in the second how little of it is dark: dark lines, and
            // a part of the shadows. A group is blended with both, as if it were white in the second.
            let [_, undimmed, _, alpha] = &mut self.group;
            (b.y0..b.y1).for_each(|y| undimmed.row_mut(y)[b.x0..b.x1].copy_from_slice(&alpha.row(y)[b.x0..b.x1]));
        }
        let sigma = g.blur * look::BLUR * self.k;
        if glass {
            self.look_through(sigma, g, panes, b, g.dark_inside || pale && !g.dark_outside);
        }
        if unseen {
            self.group.iter_mut().for_each(|p| p.clear(b));
            self.outline.clear(b);
            return Ok(());
        }
        // what lies beyond the icon's square doesn't count; a picture counts with its clear margins
        let (top, bottom) = (panes.y0.max(self.start), panes.y1.min(self.start + self.wide));
        for y in b.y0..b.y1 {
            // the lower, the clearer
            let t = ((y as f32 + 0.5 - top as f32) / bottom.saturating_sub(top).max(1) as f32).clamp(0.0, 1.0);
            let clear = if glass { crate::glass::clear(g.translucency, t) } else { 0.0 };
            let kind = kind(g.blend);
            if let Some(look) = self.clear {
                let alpha = &self.group[3].row(y)[b.x0..b.x1];
                for ((o, c), tone) in self.out.iter_mut().zip(&self.group).zip([tone, 1.0]) {
                    let (o, c) = (&mut o.row_mut(y)[b.x0..b.x1], &c.row(y)[b.x0..b.x1]);
                    match kind {
                        0 => body(o, c, alpha, 1.0 - clear, tone, opacity),
                        _ => body_clear(o, c, alpha, 1.0 - clear, [tone, look.white.max(tone)], opacity, kind),
                    }
                }
                continue;
            }
            if kind != 0 {
                let [c @ .., alpha] = self.group.each_ref().map(|p| &p.row(y)[b.x0..b.x1]);
                let mut cuts = 0;
                body_mixed(self.out.each_mut().map(|p| &mut p.row_mut(y)[b.x0..b.x1]), c, alpha, 1.0 - clear, tone, opacity, kind, &mut cuts);
                self.budget.work(cuts * cost::CUT)?;
                continue;
            }
            for i in 0..3 {
                let (c, alpha) = (&self.group[i].row(y)[b.x0..b.x1], &self.group[3].row(y)[b.x0..b.x1]);
                body(&mut self.out[i].row_mut(y)[b.x0..b.x1], c, alpha, 1.0 - clear, tone, opacity);
            }
        }
        if glass && g.edges && !self.each_edges(g, pale)? {
            self.edges(g, b, pale, self.late, None)?;
        }
        self.group.iter_mut().for_each(|p| p.clear(b));
        self.outline.clear(b);
        Ok(())
    }

    /// One of the pictures this canvas is for: averages over the part of the canvas each pixel covers.
    /// `to` makes of a row's values what the picture holds.
    pub fn picture<T: Copy + Default>(&self, size: Size, to: impl Fn(&mut [T], &[f32])) -> Vec<T> {
        let (n, square) = (size.pixels() as usize, size.square());
        let step = self.wide as f32 / square as f32;
        let shares = shares(n, self.start as f32 - (n as f32 - square as f32) / 2.0 * step, step, self.side);
        let alpha = frame::alpha(self.side, self.wide, frame::Under::of(&size), n as f32 / 1024.0 * step);
        let mut px = vec![T::default(); 4 * n * n];
        let mut line = vec![0.0; 4 * n];
        // mostly every pixel has one of the canvas' to itself
        let at = shares[0].0;
        if shares.iter().enumerate().all(|(i, (from, w))| *from == at + i && w[..] == [1.0]) {
            for (y, o) in px.chunks_exact_mut(4 * n).enumerate() {
                mesh(&mut line, [&self.out[0], &self.out[1], &self.out[2], &*alpha].map(|p| &p.row(at + y)[at..at + n]));
                to(o, &line);
            }
            return px;
        }
        let mut row = vec![0.0; self.side];
        for (o, (first, w)) in px.chunks_exact_mut(4 * n).zip(&shares) {
            for (c, p) in self.out.iter().chain([&*alpha]).enumerate() {
                row.fill(0.0);
                for (j, &w) in w.iter().enumerate() {
                    add(&mut row, p.row(first + j), w);
                }
                columns(&mut line[c..], &row, &shares);
            }
            to(o, &line);
        }
        px
    }
}

wide! {
    /// Puts the four values of each pixel beside each other.
    fn mesh(o: &mut [f32], from: [&[f32]; 4]) {
        let [r, g, b, a] = from;
        for ((((o, r), g), b), a) in o.as_chunks_mut::<4>().0.iter_mut().zip(r).zip(g).zip(b).zip(a) {
            // as a sum of shares would, this makes a -0 a 0
            *o = [0.0 + r, 0.0 + g, 0.0 + b, 0.0 + a];
        }
    }
}

wide! {
    fn columns(o: &mut [f32], row: &[f32], shares: &[(usize, Vec<f32>)]) {
        // the last one is short: `o` begins at the colour, not at the pixel
        for (o, (from, w)) in o.chunks_mut(4).zip(shares) {
            o[0] = row[*from..][..w.len()].iter().zip(w).map(|(a, w)| a * w).sum();
        }
    }
}

/// What part of which of the `from` pixels each of `n` new ones covers, `step` wide each, beginning at `start`: the first,
/// and the shares from there on.
pub fn shares(n: usize, start: f32, step: f32, from: usize) -> Vec<(usize, Vec<f32>)> {
    let most = from as f32;
    (0..n)
        .map(|i| {
            let a = start + i as f32 * step;
            let (a, b) = (a.clamp(0.0, most), (a + step).clamp(0.0, most));
            let first = (a as usize).min(from - 1);
            let last = (b.ceil() as usize).max(first);
            (first, (first..last).map(|j| (b.min(j as f32 + 1.0) - a.max(j as f32)) / step).collect())
        })
        .collect()
}

/// A layer's picture on its place on the canvas.
struct Pixels<'a> {
    of: &'a Picture,
    x: Vec<(usize, Vec<f32>)>,
    y: Vec<(usize, Vec<f32>)>,
}

impl<'a> Pixels<'a> {
    /// A real Mac shows a picture it makes smaller a little smaller still, about its own middle: `LOSS` of the finished picture's
    /// pixels (`fine` of the canvas' each) when many of its pixels become one, less the nearer it is to its true size.
    /// Read off 17 icons in six sizes. Paths don't shrink.
    fn new(of: &'a Picture, [x, y, w, h]: [f32; 4], side: usize, fine: usize) -> Self {
        const LOSS: f32 = 0.65;
        let along = |at: f32, len: f32, n: usize| {
            let shown = len / fine as f32;
            let less = LOSS * (1.0 - shown / n as f32).max(0.0) * fine as f32;
            let (at, len) = if less < len { (at + less / 2.0, len - less) } else { (at, len) };
            shares(side, -at * n as f32 / len, n as f32 / len, n)
        };
        Pixels { of, x: along(x, w, of.width), y: along(y, h, of.px.len() / of.width) }
    }
    /// What all rows together need.
    fn work(&self) -> usize {
        let sum = |v: &[(usize, Vec<f32>)]| v.iter().map(|(_, w)| w.len() + 1).sum::<usize>();
        24 * sum(&self.y) * self.of.width + 12 * self.y.len() * sum(&self.x)
    }
    fn row(&self, y: usize, o: &mut [Vec<f32>; 4]) {
        let (first, w) = &self.y[y];
        let mut sum = vec![[0.0f32; 4]; self.of.width];
        for (row, w) in self.of.px.chunks_exact(self.of.width).skip(*first).zip(w) {
            for (s, p) in sum.iter_mut().zip(row) {
                for (s, p) in s.iter_mut().zip(p) {
                    *s += w * p;
                }
            }
        }
        for (x, (first, w)) in self.x.iter().enumerate() {
            for (c, o) in o.iter_mut().enumerate() {
                o[x] = seen(sum[*first..].iter().zip(w).map(|(p, w)| p[c] * w).sum());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Shadow;

    thread_local! {
        /// Stands in the middle of the next pictures of this thread, as if the drawing had come to it.
        pub static PUT: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
    }

    /// They'd take up to a hundred times as long.
    #[test]
    fn no_number_is_too_small_for_the_processor() {
        let size = crate::Size { points: 32, scale: 1, margin: true };
        let id = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        let faint = [1e-39, 2e-40, 0.5, 1e-5];
        let path = |paint, opacity| crate::Path {
            outline: Outline { d: "M0 0h1024v1024h-1024z".into(), even_odd: false, transform: id },
            paint,
            opacity,
            clips: vec![],
        };
        let line = Gradient { from: [0.0; 2], to: [1024.0; 2], stops: vec![(0.0, faint), (1.0, [1e-39, 0.2, 0.3, 0.4])] };
        let deep = (0..9).fold(path(Paint::Solid(faint), 1.0), |p, _| path(Paint::Group(vec![p], None), 1e-5));
        let mut icon = Icon::finished(Picture { width: 1, px: vec![] });
        let l = &mut icon.groups[0].layers[0];
        (l.picture, l.view) = (None, [1024.0; 2]);
        let l = l.clone();
        let with = |p| Layer { paths: vec![p], ..l.clone() };
        let small = Picture { width: 1, px: vec![[1e-29, 0.1, 0.1, 0.2]] };
        for (what, l) in [
            ("a colour", with(path(Paint::Solid(faint), 1.0))),
            ("a path's opacity", with(path(Paint::Solid([0.5; 4]), 1e-39))),
            ("a gradient", with(path(Paint::Gradient(line), 1.0))),
            ("groups in groups", with(deep)),
            ("a layer's opacity", Layer { opacity: 1e-39, ..with(path(Paint::Solid([0.5; 4]), 1.0)) }),
            ("a fill", Layer { fill: Some(Paint::Solid(faint)), ..with(path(Paint::Solid([0.5; 4]), 1.0)) }),
            ("a picture", Layer { picture: Some(small), opacity: 1e-6, ..l.clone() }),
        ] {
            let mut c = Canvas::new(size.square(), Lines::of(&size), Rim::of(&size));
            c.layer(&l).unwrap().unwrap();
            for p in &mut c.group {
                assert!(!p.all_mut().iter().any(|v| v.is_subnormal()), "{what}");
            }
        }
        let bad = Picture { width: 1, px: vec![[1e-39, 0.1, 0.1, 0.2]] };
        assert!(matches!(check_picture(&bad), Err(Error::Number)));
    }

    #[test]
    fn a_clear_stop_lends_no_colour() {
        let stops = |a| vec![(0.0, [0.0, 0.0, 1.0, a]), (1.0, [1.0, 0.0, 0.0, 0.8])];
        let at = |a, t| color(&stops(a), t).unwrap();
        let near = |a: Color, b: Color| assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
        near(at(0.0, 0.5), [1.0, 0.0, 0.0, 0.4]);
        near(at(0.8, 0.5), [0.5, 0.0, 0.5, 0.8]);
        near(at(0.0, 0.0), [0.0, 0.0, 1.0, 0.0]);
    }

    /// A grey square of glass on the same grey.
    fn square() -> Icon {
        let d = "M300 300h424v424h-424z".into();
        let outline = crate::Outline { d, even_odd: false, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
        let grey = [0.4, 0.4, 0.4, 1.0];
        let mut icon = Icon::finished(crate::Picture { width: 1, px: vec![] });
        icon.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, grey)] });
        let l = &mut icon.groups[0].layers[0];
        (l.glass, l.view, l.picture) = (true, [1024.0; 2], None);
        l.paths = vec![crate::Path { outline, paint: Paint::Solid(grey), opacity: 1.0, clips: vec![] }];
        icon
    }

    /// The same as a drawing that is the other way round itself. The frame isn't in the middle and doesn't move, and
    /// the layer's fill stays as it is.
    #[test]
    fn a_drawing_turned_around() {
        let draw = |mirrored: bool, turned: bool| {
            let mut icon = square();
            let l = &mut icon.groups[0].layers[0];
            let outline = |d: &str| crate::Outline {
                d: d.into(),
                even_odd: false,
                transform: if turned { [-1.0, 0.0, 0.0, 1.0, 1024.0, 0.0] } else { [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] },
            };
            let stops = vec![(0.0, [1.0, 0.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 1.0, 1.0])];
            let inside = Paint::Gradient(Gradient { from: [100.0, 0.0], to: [500.0, 90.0], stops: stops.clone() });
            l.paths =
                vec![crate::Path { outline: outline("M100 100h700l-300 600z"), paint: inside, opacity: 1.0, clips: vec![outline("M200 0h900v900h-900z")] }];
            (l.mirrored, l.frame) = (mirrored, [200.0, 100.0, 600.0, 800.0]);
            let mut all = crate::draw(&icon, &[Size { points: 128, scale: 1, margin: true }]).unwrap();
            icon.groups[0].layers[0].fill = Some(Paint::Gradient(Gradient { from: [0.0, 0.0], to: [0.8, 0.3], stops }));
            all.extend(crate::draw(&icon, &[Size { points: 128, scale: 1, margin: true }]).unwrap());
            all.concat()
        };
        let worst = |a: Vec<u8>, b: Vec<u8>| a.iter().zip(&b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst(draw(true, false), draw(false, true)) <= 1);
        assert!(worst(draw(true, false), draw(false, false)) > 100);
    }

    /// Colours down the middle of a picture of 1024 pixels, at parts of the square's height.
    fn down(icon: &Icon, at: &[f32]) -> Vec<i32> {
        let px = &crate::draw(icon, &[Size { points: 512, scale: 2, margin: true }]).unwrap()[0];
        at.iter().map(|v| px[4 * (1024 * (100.0 + 824.0 * v) as usize + 512)] as i32).collect()
    }

    /// From a real Mac's pictures of test icons: a grey comes out the same as background and in a layer, glass or not, at any
    /// height, and a gradient in the background runs between a tenth and nine tenths.
    #[test]
    fn colours_come_out_as_they_are() {
        let mut icon = square();
        icon.groups[0].edges = false;
        for glass in [false, true] {
            icon.groups[0].layers[0].glass = glass;
            let v = down(&icon, &[0.15, 0.28, 0.5, 0.7, 0.85]);
            assert!(v.iter().all(|v| (v - 102).abs() <= 1), "{v:?}, glass {glass}");
        }
        icon.groups.clear();
        icon.background.as_mut().unwrap().stops = vec![(0.0, [0.8, 0.8, 0.8, 1.0]), (1.0, [0.2, 0.2, 0.2, 1.0])];
        let v = down(&icon, &[0.06, 0.1, 0.3, 0.5, 0.9, 0.94]);
        assert!(v.iter().zip([204, 204, 166, 128, 51, 51]).all(|(v, to)| (v - to).abs() <= 2), "{v:?}");
    }

    /// The numbers are from a real Mac's picture of a test icon: a layer from 300 to 700 filled from 0.8 to 0.2.
    #[test]
    fn a_fill_starts_and_ends_gently() {
        let mut icon = square();
        icon.groups[0].edges = false;
        let l = &mut icon.groups[0].layers[0];
        l.glass = false;
        l.paths[0].outline.d = "M300 300h400v400h-400z".into();
        l.fill = Some(Paint::Gradient(Gradient { from: [0.5, 0.0], to: [0.5, 1.0], stops: vec![(0.0, [0.8, 0.8, 0.8, 1.0]), (1.0, [0.2, 0.2, 0.2, 1.0])] }));
        let v = down(&icon, &[0.1, 0.2, 0.3, 0.5, 0.7, 0.9].map(|t| (300.0 + 400.0 * t) / 1024.0));
        let real = [0.783, 0.738, 0.672, 0.5, 0.331, 0.217].map(|v| (v * 255.0f32).round() as i32);
        assert!(v.iter().zip(real).all(|(v, to)| (v - to).abs() <= 2), "{v:?} for {real:?}");
    }

    /// One colour over another in the middle of an icon at 512@2: on a group, or on a layer over another.
    fn over_each_other(back: [f32; 3], source: [f32; 3], blend: u32, opacity: f32, on_layer: bool) -> [u8; 3] {
        let solid = |c: [f32; 3]| Icon::finished(crate::Picture { width: 1, px: vec![[c[0], c[1], c[2], 1.0]] }).groups.remove(0);
        let stops = vec![(0.0, [back[0], back[1], back[2], 1.0])];
        let mut icon = Icon { look: Default::default(), background: Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops }), groups: vec![] };
        let mut g = solid(source);
        if on_layer {
            (g.layers[0].blend, g.layers[0].opacity) = (blend, opacity);
            g.layers.insert(0, solid(back).layers.remove(0));
        } else {
            (g.blend, g.opacity) = (blend, opacity);
        }
        icon.groups.push(g);
        let px = &crate::draw(&icon, &[Size { points: 32, scale: 1, margin: true }]).unwrap()[0];
        px[4 * (32 * 16 + 16)..][..3].try_into().unwrap()
    }

    /// Colours a real Mac (27.3) showed for test icons, with the group fully and half opaque. Its picture is 1.025 times that.
    #[test]
    fn blended_like_a_real_mac() {
        // source and what is behind it: #e0e0e0 on #d04030, #404040 on #a0a0a0, #d04030 on #30a050, #c0a040 on #3050c0,
        // #808080 on #d04030, all Display P3
        let colors = [
            ([0.8784; 3], [0.8866, 0.1789, 0.1336]),
            ([0.251; 3], [0.6275; 3]),
            ([0.8866, 0.1789, 0.1336], [-0.229, 0.6383, 0.2714]),
            ([0.7776, 0.6214, 0.1443], [0.1436, 0.3178, 0.7809]),
            ([0.502; 3], [0.8866, 0.1789, 0.1336]),
        ];
        let shown: [(u32, [[[i32; 3]; 5]; 2]); 17] = [
            (
                MULTIPLY,
                [
                    [[194, 39, 29], [40, 40, 40], [0, 27, 7], [28, 50, 28], [111, 22, 17]],
                    [[208, 42, 31], [98, 98, 98], [0, 94, 38], [32, 64, 112], [166, 33, 25]],
                ],
            ),
            (
                SCREEN,
                [
                    [[245, 224, 223], [179, 179, 179], [214, 175, 91], [202, 184, 202], [235, 147, 142]],
                    [[233, 134, 128], [168, 168, 168], [79, 167, 80], [119, 132, 198], [228, 96, 87]],
                ],
            ),
            (
                OVERLAY,
                [
                    [[243, 78, 58], [111, 111, 111], [0, 101, 14], [56, 98, 156], [221, 44, 33]],
                    [[232, 61, 46], [133, 133, 133], [0, 130, 42], [45, 89, 175], [221, 44, 33]],
                ],
            ),
            (
                DARKEN,
                [
                    [[219, 44, 33], [63, 63, 63], [0, 44, 33], [36, 80, 36], [126, 45, 33]],
                    [[221, 44, 33], [110, 110, 110], [0, 102, 50], [36, 79, 115], [173, 44, 33]],
                ],
            ),
            (
                LIGHTEN,
                [
                    [[221, 218, 218], [156, 156, 156], [221, 159, 68], [194, 155, 194], [222, 125, 125]],
                    [[222, 132, 126], [156, 156, 156], [82, 159, 68], [115, 117, 194], [221, 85, 79]],
                ],
            ),
            (
                HARD_LIGHT,
                [
                    [[242, 199, 197], [79, 79, 79], [180, 57, 18], [154, 121, 56], [222, 45, 34]],
                    [[232, 122, 115], [118, 118, 118], [61, 108, 43], [95, 100, 125], [222, 45, 33]],
                ],
            ),
            (PLUS_DARKER, [[[191, 14, 3], [0, 0, 0], [0, 0, 0], [0, 0, 0], [91, 0, 0]], [[206, 29, 18], [63, 63, 63], [0, 56, 0], [8, 32, 88], [160, 0, 0]]]),
            (
                PLUS_LIGHTER,
                [
                    [[249, 249, 249], [218, 218, 218], [164, 204, 101], [229, 234, 230], [249, 170, 158]],
                    [[249, 154, 142], [187, 187, 187], [53, 181, 84], [133, 157, 213], [249, 107, 95]],
                ],
            ),
            (
                DODGE,
                [
                    [[249, 249, 249], [208, 208, 208], [0, 193, 78], [161, 209, 227], [249, 89, 67]],
                    [[249, 205, 153], [182, 182, 182], [0, 177, 73], [98, 144, 211], [249, 67, 50]],
                ],
            ),
            (BURN, [[[218, 16, 3], [0, 0, 0], [0, 0, 0], [0, 0, 0], [194, 0, 0]], [[220, 30, 18], [18, 18, 18], [0, 0, 0], [5, 28, 33], [207, 0, 0]]]),
            (
                SOFT_LIGHT,
                [
                    [[239, 72, 55], [127, 127, 127], [0, 122, 31], [52, 92, 164], [221, 44, 33]],
                    [[230, 58, 44], [142, 142, 142], [0, 141, 50], [44, 86, 179], [221, 44, 33]],
                ],
            ),
            (
                DIFFERENCE,
                [
                    [[2, 175, 185], [94, 94, 94], [255, 114, 34], [158, 76, 159], [97, 81, 92]],
                    [[112, 110, 110], [125, 125, 125], [110, 137, 51], [97, 77, 177], [159, 63, 63]],
                ],
            ),
            (
                EXCLUSION,
                [
                    [[51, 185, 193], [141, 141, 141], [255, 146, 83], [174, 136, 175], [125, 125, 125]],
                    [[137, 115, 114], [149, 149, 149], [104, 153, 75], [105, 107, 185], [173, 85, 79]],
                ],
            ),
            (
                HUE,
                [
                    [[97, 97, 97], [156, 156, 156], [227, 24, 11], [106, 80, 0], [97, 97, 97]],
                    [[160, 70, 65], [156, 156, 156], [86, 92, 40], [71, 80, 97], [160, 70, 65]],
                ],
            ),
            (
                SATURATION,
                [
                    [[97, 97, 97], [156, 156, 156], [0, 129, 74], [36, 79, 194], [97, 97, 97]],
                    [[160, 70, 65], [156, 156, 156], [0, 144, 71], [36, 79, 194], [160, 70, 65]],
                ],
            ),
            (
                COLOR,
                [
                    [[97, 97, 97], [156, 156, 156], [209, 32, 21], [106, 80, 0], [97, 97, 97]],
                    [[160, 70, 65], [156, 156, 156], [76, 96, 45], [71, 80, 97], [160, 70, 65]],
                ],
            ),
            (
                LUMINOSITY,
                [
                    [[249, 207, 203], [63, 63, 63], [0, 148, 85], [118, 154, 249], [249, 73, 62]],
                    [[235, 125, 118], [110, 110, 110], [0, 153, 76], [76, 116, 222], [235, 59, 48]],
                ],
            ),
        ];
        for (blend, both) in shown {
            for (opacity, all) in [1.0, 0.5].into_iter().zip(both) {
                for ((source, back), want) in colors.into_iter().zip(all) {
                    // not known yet: what layers do whose sum is over 1
                    for on_layer in if blend == PLUS_LIGHTER { &[false][..] } else { &[false, true] } {
                        let got = over_each_other(back, source, blend, opacity, *on_layer);
                        let near = got.iter().zip(want).all(|(g, w)| (*g as f32 - (w as f32 * 1.025).min(255.0)).abs() <= 2.5);
                        assert!(near, "{blend} at {opacity}, on a layer: {on_layer}: {source:?} on {back:?}: {got:?}, shown {want:?}");
                    }
                }
            }
        }
    }

    /// Six elevenths of #e0e0e0 over six elevenths of #303030 in a group on #a0a0a0: how clear the group is then.
    #[test]
    fn plus_darker_and_lighter_add_up_the_alpha() {
        let grey = |v: f32| over_each_other([v; 3], [v; 3], 0, 1.0, false)[0] as i32;
        assert_eq!(grey(0.5), 128);
        for (blend, want) in [(PLUS_DARKER, 123), (PLUS_LIGHTER, 145)] {
            let picture = |v: f32| crate::Picture { width: 1, px: vec![[v / 255.0, v / 255.0, v / 255.0, 1.0]] };
            let mut icon = Icon::finished(picture(48.0));
            let mut upper = Icon::finished(picture(224.0)).groups.remove(0).layers.remove(0);
            (upper.blend, upper.opacity, icon.groups[0].layers[0].opacity) = (blend, 6.0 / 11.0, 6.0 / 11.0);
            icon.groups[0].layers.push(upper);
            let back = [160.0 / 255.0, 160.0 / 255.0, 160.0 / 255.0, 1.0];
            icon.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, back)] });
            let px = &crate::draw(&icon, &[Size { points: 32, scale: 1, margin: true }]).unwrap()[0];
            let got = px[4 * (32 * 16 + 16)] as f32;
            assert!((got - want as f32 * 1.025).abs() <= 2.0, "{blend}: {got}, shown {want}");
        }
    }

    #[test]
    fn sixteen_to_twenty_five_are_like_normal() {
        let (back, source) = ([0.6, 0.3, 0.2], [0.2, 0.5, 0.9]);
        for on_layer in [false, true] {
            let at = |blend| over_each_other(back, source, blend, 0.5, on_layer);
            assert!((16..=25).all(|b| at(b) == at(0)) && at(1) != at(0));
        }
    }

    /// Two nearly clear pictures in the brightest blue a file may hold, the upper one in soft light.
    #[test]
    fn colours_far_too_bright_stay_numbers() {
        assert!(within_p3([0.0, 0.0, 1e20], 1.0, look::BRIGHTER, &mut 0).iter().all(|v| v.is_finite()));
        let mut icon = square();
        let l = &mut icon.groups[0].layers[0];
        (l.glass, l.paths, l.picture) = (false, vec![], Some(crate::Picture { width: 1, px: vec![[0.0, 0.0, 9e5, 1e-3]] }));
        let upper = icon.groups[0].layers[0].clone();
        icon.groups[0].layers.push(upper);
        for blend in 0..=PLUS_LIGHTER {
            icon.groups[0].layers[1].blend = blend;
            let px = crate::draw_open(&icon, &[Size { points: 128, scale: 1, margin: true }]).unwrap().remove(0);
            assert!(px.iter().all(|v| v.is_finite()), "{blend}");
        }
    }

    /// The guard behind `check`, for whatever nobody has thought of: no icon is known that still gets there, so the test puts the
    /// number into the finished picture itself.
    #[test]
    fn what_holds_no_number_is_left_to_macos() {
        let size = [Size { points: 512, scale: 1, margin: true }];
        let (light, dark) = (Look::TintedLight(crate::Tint::Blue), Look::TintedDark(crate::Tint::Blue));
        for look in [Look::Light, Look::Dark, Look::ClearLight, Look::ClearDark, light, dark] {
            let icon = Icon { look, ..square() };
            for plain in [true, false] {
                for v in [None, Some(0.5), Some(3e38), Some(f32::NAN), Some(f32::INFINITY), Some(f32::NEG_INFINITY)] {
                    crate::PLAIN.store(plain, std::sync::atomic::Ordering::Relaxed);
                    PUT.set(v);
                    let got = [crate::draw(&icon, &size).map(|_| ()), crate::draw_open(&icon, &size).map(|px| assert!(px[0].iter().all(|v| v.is_finite())))];
                    PUT.set(None);
                    crate::PLAIN.store(false, std::sync::atomic::Ordering::Relaxed);
                    let want = if v.is_none_or(f32::is_finite) { Ok(()) } else { Err(Error::Number) };
                    assert_eq!(got, [want.clone(), want], "{look:?} {v:?} plain {plain}");
                }
            }
        }
    }

    /// The shorter way for processors with AVX2 gives the same bits as the plain one, for clear and for impossible colours too.
    #[test]
    fn mixed_in_rows() {
        let row = |k: usize| -> Vec<f32> { (0..67).map(|i| ((i * k) % 29) as f32 / 20.0 - 0.2).collect() };
        let alpha: Vec<f32> = (0..67).map(|i| (i % 12) as f32 / 11.0).collect();
        for kind in (1..=PLUS_LIGHTER).filter(|&k| kind(k) != 0) {
            let run = |plain: bool| {
                crate::PLAIN.store(plain, std::sync::atomic::Ordering::Relaxed);
                let (mut o, mut to) = ([row(3), row(5), row(7)], [row(3), row(5), row(7), alpha.iter().rev().copied().collect()]);
                let c = [row(11), row(13), row(17)];
                body_mixed(o.each_mut().map(|v| &mut v[..]), c.each_ref().map(|v| &v[..]), &alpha, 0.7, look::WHITE, 0.6, kind, &mut 0);
                blended(to.each_mut().map(|v| &mut v[..]), [&c[0], &c[1], &c[2], &alpha], 0.6, kind, 1.2, &mut 0);
                crate::PLAIN.store(false, std::sync::atomic::Ordering::Relaxed);
                o.iter().chain(&to).flatten().map(|v| v.to_bits()).collect::<Vec<_>>()
            };
            let (a, b) = (run(true), run(false));
            assert!(a == b && a.iter().all(|v| f32::from_bits(*v).abs() < 10.0), "{kind}");
        }
    }

    #[test]
    fn glass_without_edge_lines_is_flat() {
        let size = Size { points: 256, scale: 1, margin: true };
        // the darkest and the brightest from outside the square to its middle, from above and from the side
        let range = |edges| {
            let mut icon = square();
            icon.groups[0].edges = edges;
            let px = &crate::draw(&icon, &[size]).unwrap()[0];
            let v: Vec<u8> = (68..100).flat_map(|i| [px[4 * (256 * i + 128)], px[4 * (256 * 128 + i)]]).collect();
            v.iter().max().unwrap() - v.iter().min().unwrap()
        };
        // the glass itself is a little darker than its colour
        assert!(range(false) <= 3 && range(true) > 20, "{} without, {} with", range(false), range(true));
    }

    /// Colours across the upper, the left and the lower edge of a square on `back`, from 4 units outside to 12 units inside.
    fn across(back: f32, dark_inside: bool, dark_outside: bool) -> [Vec<i32>; 3] {
        let mut icon = square();
        (icon.groups[0].dark_inside, icon.groups[0].dark_outside) = (dark_inside, dark_outside);
        icon.background.as_mut().unwrap().stops[0].1 = [back, back, back, 1.0];
        let px = &crate::draw(&icon, &[Size { points: 512, scale: 2, margin: true }]).unwrap()[0];
        let at = |x: f32, y: f32| px[4 * (1024 * (y as usize) + x as usize)] as i32;
        // the square lies in the picture's, which is smaller than its own coordinates
        let (low, high) = (100.0 + 300.0 * SQUARE, 100.0 + 724.0 * SQUARE);
        let d = || (0..16).map(|i| i as f32 - 3.5);
        [d().map(|d| at(512.0, low + d)).collect(), d().map(|d| at(low + d, 512.0)).collect(), d().map(|d| at(512.0, high - d)).collect()]
    }

    #[test]
    fn where_the_edge_lines_lie() {
        let dark = |back, dark_inside, dark_outside| {
            let [top, side, bottom] = across(back, dark_inside, dark_outside);
            // light falls inside the upper and the lower edge alike, and none outside
            for v in [&top, &bottom] {
                assert!(v[5] > v[15] + 40 && (v[2] - v[0]).abs() <= 2, "{v:?}");
            }
            (side[6] < side[15] - 5, side[2] < side[0] - 10)
        };
        // the square is a grey of 0.4
        let (inside, outside) = ((true, false), (false, true));
        // left to the icon, only a white background puts it inside, whichever of the two is lighter
        assert_eq!([0.2, 0.8, 0.99, 0.995, 1.0].map(|back| dark(back, false, false)), [outside, outside, outside, inside, inside]);
        assert_eq!([0.2, 0.8, 1.0].map(|back| dark(back, true, false)), [inside; 3]);
        assert_eq!([0.2, 0.8, 1.0].map(|back| dark(back, false, true)), [outside; 3]);
    }

    /// The upper quarter of the icon as glass, like Calendar's: only its lower edge has a line.
    #[test]
    fn no_edge_lines_where_the_square_ends() {
        let mut icon = square();
        icon.groups[0].layers[0].paths[0].outline.d = "M0 0h1024v256H0z".into();
        for size in [Size { points: 32, scale: 1, margin: true }, Size { points: 512, scale: 2, margin: true }] {
            let mut draw = |edges| {
                icon.groups[0].edges = edges;
                crate::draw(&icon, &[size]).unwrap().remove(0)
            };
            let (with, without) = (draw(true), draw(false));
            let n = size.pixels() as usize;
            // the largest difference in a column and in a row, each through the middle of the glass
            let most = |at: &dyn Fn(usize) -> usize, to: usize| (0..to).map(|i| with[4 * at(i)].abs_diff(without[4 * at(i)])).max().unwrap();
            // well above the lower edge: at 32 pixels its glow reaches four of them
            assert_eq!([most(&|y| n * y + n / 2, n / 7), most(&|x| n * (n / 7) + x, n)], [0, 0], "{n} pixels");
            assert!(most(&|y| n * y + n / 2, n / 2) > 15, "{n} pixels: a line at the lower edge");
        }
    }

    /// Measured on a real Mac: a bar in a larger rectangle that is clear in one of several ways.
    #[test]
    fn what_is_clear_is_no_glass() {
        let path = |d: &str, paint, opacity| Path {
            outline: crate::Outline { d: d.into(), even_odd: false, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] },
            paint,
            opacity,
            clips: vec![],
        };
        let grey = |a| Paint::Solid([0.5, 0.5, 0.5, a]);
        let around = |paint, opacity| path("M212 212h600v600h-600z", paint, opacity);
        let draw = |first: Option<Path>, fill: bool| {
            let mut icon = square();
            icon.background.as_mut().unwrap().stops[0].1 = [0.4, 0.4, 0.4, 1.0];
            let g = &mut icon.groups[0];
            (g.edges, g.shadow) = (true, Shadow::Neutral);
            (g.layers[0].glass, g.layers[0].fill) = (true, fill.then(|| grey(1.0)));
            g.layers[0].paths = first.into_iter().chain([path("M392 392h240v240h-240z", grey(1.0), 1.0)]).collect();
            crate::draw(&icon, &[Size { points: 128, scale: 2, margin: true }]).unwrap().remove(0)
        };
        let ramp = |a| Paint::Gradient(Gradient { from: [212.0, 0.0], to: [812.0, 0.0], stops: vec![(0.0, [0.5, 0.5, 0.5, a]), (1.0, [0.5, 0.5, 0.5, a])] });
        for fill in [false, true] {
            let alone = draw(None, fill);
            // a curve among what is seen would change the lines of the bar
            let circle = path("M212 800a40 40 0 1 0 80 0a40 40 0 1 0 -80 0z", grey(1.0), 0.0);
            for clear in [circle, around(grey(1.0), 0.0), around(grey(0.0), 1.0), around(Paint::Group(vec![around(grey(1.0), 1.0)], None), 0.0)] {
                assert!(draw(Some(clear.clone()), fill) == alone, "{clear:?} is seen");
            }
            for faint in [around(grey(1.0), 0.001), around(ramp(0.0), 1.0)] {
                assert!(draw(Some(faint.clone()), fill) != alone, "{faint:?} isn't seen");
            }
        }
    }

    #[test]
    fn a_fill_leaves_only_the_shape_of_a_path() {
        let grey = |opacity, alpha, fill| {
            let mut icon = square();
            icon.groups[0].edges = false;
            icon.groups[0].shadow = Shadow::None;
            let l = &mut icon.groups[0].layers[0];
            (l.glass, l.fill) = (false, fill);
            (l.paths[0].outline.d, l.paths[0].opacity) = ("M0 0h1024v1024h-1024z".into(), opacity);
            l.paths[0].paint = Paint::Solid([0.0, 0.0, 0.0, alpha]);
            crate::draw(&icon, &[Size { points: 128, scale: 1, margin: true }]).unwrap()[0][4 * (128 * 64 + 64)]
        };
        for fill in [[0.8, 0.8, 0.8, 1.0], [0.8, 0.8, 0.8, 0.5]].map(|c| Some(Paint::Solid(c))) {
            // a real Mac drew each of these alike, and nothing for 0
            let v = [(1.0, 1.0), (0.8, 1.0), (0.3, 1.0), (0.3, 0.5), (0.0005, 1.0)].map(|(o, a)| grey(o, a, fill.clone()));
            assert_eq!(v, [v[0]; 5]);
            assert_eq!([(0.0, 1.0), (1.0, 0.0)].map(|(o, a)| grey(o, a, fill.clone())), [grey(0.0, 1.0, None); 2]);
            assert_ne!(v[0], grey(0.0, 1.0, None));
        }
        assert!(grey(1.0, 1.0, None) < grey(0.3, 1.0, None), "without a fill it counts");
    }

    /// A shape that ends between two pixels of the picture has a sharp edge there.
    #[test]
    fn nothing_is_stretched() {
        let mut icon = square();
        icon.groups[0].edges = false;
        icon.groups[0].shadow = Shadow::None;
        let l = &mut icon.groups[0].layers[0];
        l.glass = false;
        (l.paths[0].outline.d, l.paths[0].paint) = ("M256 0h768v1024h-768z".into(), Paint::Solid([0.0, 0.0, 0.0, 1.0]));
        // the square's width in pixels, a quarter of which is empty
        for (points, scale, wide) in [(128, 1, 104), (128, 2, 208), (256, 2, 412), (512, 2, 824)] {
            let size = Size { points, scale, margin: true };
            let px = &crate::draw(&icon, &[size]).unwrap()[0];
            let n = size.pixels() as usize;
            let edge = (n - wide) / 2 + wide / 4;
            let v: Vec<u8> = (edge - 2..edge + 2).map(|x| px[4 * (n * (n / 2) + x)]).collect();
            assert!(v[0].abs_diff(v[1]) <= 1 && v[2].abs_diff(v[3]) <= 1 && v[1] > v[2] + 80, "{n} pixels: {v:?}");
        }
    }

    /// Two layers that each cover a half of the same pixels: macOS puts them together in the finished picture's pixels, where the
    /// halves don't add up to a whole.
    #[test]
    fn layers_meet_in_the_pictures_pixels() {
        let mut icon = square();
        icon.background.as_mut().unwrap().stops[0].1 = [1.0; 4];
        (icon.groups[0].edges, icon.groups[0].shadow) = (false, Shadow::None);
        let l = &mut icon.groups[0].layers[0];
        l.glass = false;
        (l.paths[0].outline.d, l.paths[0].paint) = ("M0 0h1024v512h-1024z".into(), Paint::Solid([0.0, 0.0, 0.0, 1.0]));
        let mut lower = l.clone();
        lower.paths[0].outline.d = "M0 512h1024v512h-1024z".into();
        icon.groups[0].layers.push(lower);
        // the square is 13 pixels wide there, so that the seam runs through the middle of the seventh
        let size = Size { points: 13, scale: 1, margin: false };
        let mut c = Canvas::new(13, Lines::of(&size), Rim::of(&size));
        c.draw(&icon, false).unwrap();
        let all = c.picture(size, |o, v| o.iter_mut().zip(v).for_each(|(o, v)| *o = (v * 255.0 + 0.5) as u8));
        let v: Vec<u8> = all.chunks(4 * 13).map(|r| r[4 * 6]).collect();
        assert!(v[6].abs_diff(64) <= 6 && v[4] < 8 && v[8] < 8, "{v:?}");
    }

    /// How much light the lines bring to the pixels `rows` of the middle column, for layers of a path and a grey,
    /// each above the one before.
    fn light(size: Size, by_element: bool, layers: &[(&str, f32)], rows: Range<usize>) -> Vec<i32> {
        let mut icon = square();
        let g = &mut icon.groups[0];
        g.by_element = by_element;
        let mut l = g.layers.remove(0);
        for (d, grey) in layers {
            (l.paths[0].outline.d, l.paths[0].paint) = (d.to_string(), Paint::Solid([*grey, *grey, *grey, 1.0]));
            g.layers.push(l.clone());
        }
        let mut draw = |edges| {
            icon.groups[0].edges = edges;
            crate::draw(&icon, &[size]).unwrap().remove(0)
        };
        let (with, without, n) = (draw(true), draw(false), size.pixels() as usize);
        rows.map(|y| 4 * (n * y + n / 2)).map(|i| with[i] as i32 - without[i] as i32).collect()
    }

    /// From a real Mac's pictures of a grey disc of glass, alone in an icon, with a colourful background it isn't to show: from the
    /// top edge down, at the left side, and the square's rim.
    #[test]
    fn clear_icons_are_greys_with_light_from_above_and_below() {
        let mut icon = square();
        icon.background.as_mut().unwrap().stops[0].1 = [0.9, 0.2, 0.1, 1.0];
        let path = &mut icon.groups[0].layers[0].paths[0];
        path.outline.d = "M512 262a250 250 0 0 1 0 500a250 250 0 0 1 0 -500z".into();
        // as bright as the grey of 128
        path.paint = Paint::Solid([0.7, 0.4427, 0.503, 1.0]);
        let of = |look| {
            let px = crate::draw(&Icon { look, ..icon.clone() }, &[Size { points: 128, scale: 2, margin: true }]).unwrap().remove(0);
            assert!(px.chunks(4).all(|p| p[0] == p[1] && p[1] == p[2]), "{look:?} has colours");
            // the icon service's store takes the brightness out again
            let at = |x: usize, y: usize| (px[4 * (256 * y + x)] as f32 / look::BRIGHTER).round() as i32;
            let top: Vec<i32> = (74..82).map(|y| at(128, y)).collect();
            let foot: Vec<i32> = (174..182).rev().map(|y| at(128, y)).collect();
            assert!(top.iter().zip(&foot).all(|(a, b)| (a - b).abs() <= 1), "{look:?}: {top:?} above, {foot:?} below");
            (top, (74..80).map(|x| at(x, 128)).collect::<Vec<_>>(), (24..32).map(|y| at(128, y)).collect::<Vec<_>>())
        };
        let (top, left, rim) = of(Look::ClearDark);
        near(&top, &[43, 43, 42, 242, 231, 153, 146, 142], 12);
        near(&left, &[43, 43, 0, 92, 140, 140], 12);
        near(&rim, &[98, 99, 64, 61, 57, 54, 51, 47], 6);
        let (top, left, rim) = of(Look::ClearLight);
        near(&top, &[125, 125, 125, 251, 245, 195, 191, 188], 12);
        near(&left, &[125, 125, 58, 148, 187, 187], 12);
        near(&rim, &[194, 194, 151, 147, 143, 139, 135, 131], 6);
    }

    /// A full grey and discs of glass on it, `count` groups of the same.
    fn discs(look: Look, count: usize) -> Icon {
        let mut icon = Icon { look, ..square() };
        let mut disc = icon.groups.remove(0);
        disc.dark_inside = false;
        let path = &mut disc.layers[0].paths[0];
        path.outline.d = "M512 262a250 250 0 0 1 0 500a250 250 0 0 1 0 -500z".into();
        path.paint = Paint::Solid([64.0 / 255.0, 64.0 / 255.0, 64.0 / 255.0, 1.0]);
        icon.groups.push(full([48.0 / 255.0; 3]));
        icon.groups.extend(vec![disc; count]);
        icon
    }

    fn full(c: [f32; 3]) -> Group {
        let mut g = square().groups.remove(0);
        (g.edges, g.layers[0].glass) = (false, false);
        g.layers[0].paths[0].outline.d = "M0 0h1024v1024h-1024z".into();
        g.layers[0].paths[0].paint = Paint::Solid([c[0], c[1], c[2], 1.0]);
        g
    }

    /// From a real Mac's pictures: the dark lines at the left side of three equal discs on each other are as dark as that of one.
    #[test]
    fn dark_lines_on_each_other_are_no_darker_than_one() {
        let size = [Size { points: 512, scale: 2, margin: true }];
        let looks = [(Look::ClearDark, [79, 79, 12, 12]), (Look::ClearLight, [149, 149, 82, 82]), (Look::TintedDark(crate::Tint::Blue), [67, 67, 31, 31])];
        for (look, real) in looks {
            for count in [1, 3] {
                let px = crate::draw(&discs(look, count), &size).unwrap().remove(0);
                let at = |x: usize| (px[4 * (1024 * 512 + x) + 2] as f32 / look::BRIGHTER).round() as i32;
                near(&[304, 306, 308, 309].map(at), &real, 5);
            }
        }
    }

    /// From a real Mac's pictures of an empty icon: the rim at the foot, 0, 4, 8, 12 and 24 pixels in, has the tint's colour.
    #[test]
    fn the_rim_is_tinted_too() {
        use crate::Tint::*;
        let size = [Size { points: 512, scale: 2, margin: true }];
        for (look, real) in [
            (Look::TintedDark(Blue), [[25, 113, 209], [25, 85, 154], [25, 45, 68], [25, 42, 62], [25, 33, 43]]),
            (Look::TintedDark(Red), [[185, 65, 70], [136, 53, 56], [63, 34, 35], [58, 33, 34], [40, 29, 29]]),
            (Look::TintedLight(Blue), [[0, 186, 255], [0, 186, 255], [0, 151, 255], [0, 146, 255], [0, 134, 253]]),
            (Look::TintedLight(Green), [[102, 255, 92], [102, 255, 92], [81, 214, 72], [78, 209, 70], [71, 194, 64]]),
        ] {
            let px = crate::draw(&Icon { look, groups: vec![], ..square() }, &size).unwrap().remove(0);
            for (up, real) in [0, 4, 8, 12, 24].into_iter().zip(real) {
                let v = [0, 1, 2].map(|i| (px[4 * (1024 * (923 - up) + 512) + i] as f32 / look::BRIGHTER).round() as i32);
                near(&v, &real.map(|v| v.min(249)), 12);
            }
        }
    }

    /// From a real Mac's pictures: black, the grey in the middle and white in the eight tints, light and dark.
    #[test]
    fn tints() {
        use crate::Tint::*;
        let size = [Size { points: 512, scale: 1, margin: true }];
        let real = [
            (Red, [[230, 47, 64], [247, 142, 151], [255, 234, 236]], [[25, 25, 25], [124, 50, 52], [222, 74, 79]]),
            (Orange, [[249, 119, 0], [255, 183, 92], [255, 243, 180]], [[25, 25, 25], [134, 82, 37], [242, 139, 48]]),
            (Yellow, [[250, 186, 0], [255, 222, 63], [255, 251, 157]], [[25, 25, 25], [138, 113, 42], [248, 199, 58]]),
            (Green, [[65, 180, 58], [152, 218, 148], [236, 253, 235]], [[25, 25, 25], [68, 107, 56], [111, 188, 86]]),
            (Blue, [[0, 122, 249], [68, 185, 255], [165, 239, 255]], [[25, 25, 25], [25, 79, 138], [24, 132, 249]]),
            (Purple, [[155, 64, 149], [204, 152, 200], [251, 238, 251]], [[25, 25, 25], [91, 52, 92], [156, 79, 157]]),
            (Pink, [[253, 67, 154], [255, 153, 203], [255, 235, 247]], [[25, 25, 25], [134, 60, 95], [242, 94, 163]]),
            (Graphite, [[147, 147, 147], [199, 199, 199], [250, 250, 250]], [[25, 25, 25], [92, 92, 92], [159, 159, 159]]),
        ];
        for (tint, light, dark) in real {
            for (look, real) in [(Look::TintedLight(tint), light), (Look::TintedDark(tint), dark)] {
                for (grey, real) in [0.0, 0.5, 1.0].into_iter().zip(real) {
                    let icon = Icon { look, groups: vec![full([grey; 3])], ..square() };
                    let px = crate::draw(&icon, &size).unwrap().remove(0);
                    let v = [0, 1, 2].map(|i| (px[4 * (512 * 256 + 256) + i] as f32 / look::BRIGHTER).round() as i32);
                    // 255 in a picture is 249 for the icon service's store
                    near(&v, &real.map(|v| v.min(249)), 4);
                }
            }
        }
    }

    fn near(v: &[i32], real: &[i32], off: i32) {
        assert!(v.len() == real.len() && v.iter().zip(real).all(|(v, to)| (v - to).abs() <= off), "{v:?} for {real:?}");
    }

    /// The loss in finished pixels a real Mac's icons show for pictures of 1024 pixels, by the width they are shown in; a picture
    /// in its true size or larger, and one of a single pixel, stays where it is.
    #[test]
    fn a_picture_made_smaller_loses_a_part_of_a_pixel() {
        let wide = |n: usize, width: f32, side: usize, fine: usize| {
            let p = crate::Picture { width: n, px: vec![[1.0; 4]; n] };
            let q = Pixels::new(&p, [8.0, 8.0, width, width], side, fine);
            let all: f32 = q.x.iter().flat_map(|(_, w)| w).sum();
            let middle = q.x.iter().enumerate().map(|(i, (_, w))| (i as f32 + 0.5) * w.iter().sum::<f32>()).sum::<f32>() / all;
            assert!((middle - 8.0 - width / 2.0).abs() < 0.01, "{n} in {width}: the middle is at {middle}");
            (width - all) / fine as f32
        };
        for (square, fine, mac) in [(26, 8, 0.7), (52, 4, 0.7), (104, 2, 0.65), (208, 1, 0.6), (412, 1, 0.4), (824, 1, 0.0)] {
            let less = wide(1024, (square * fine) as f32, 1024, fine);
            assert!((less - mac).abs() < 0.15, "in {square} pixels: {less}, a real Mac {mac}");
        }
        for (n, width) in [(64, 64.0), (32, 64.0), (1, 200.0)] {
            assert!(wide(n, width, 256, 1).abs() < 1e-3, "{n} in {width}");
        }
    }

    /// The numbers are from a real Mac's pictures of a test icon: in small pictures the line has one bright pixel, shared with the
    /// pixel that the edge runs through.
    #[test]
    fn edge_lines_of_small_pictures() {
        let d = [("M300 300h424v424h-424z", 0.5)];
        let at = |scale, rows| light(Size { points: 32, scale, margin: true }, false, &d, rows);
        near(&at(1, 8..14), &[0, -1, 25, 49, 5, 2], 9);
        near(&at(2, 19..25), &[0, -2, 67, 12, 3, 1], 9);
    }

    /// The numbers are from a real Mac's pictures of a test icon: a bar on the upper edge of an area. The bar has its line, the area
    /// none, as its edge lies under the bar.
    #[test]
    fn an_element_near_an_edge_takes_its_line() {
        let size = Size { points: 32, scale: 2, margin: true };
        let area = ("M0 534h1024v490h-1024z", 0.5);
        near(&light(size, true, &[area, ("M0 900h1024v32h-1024z", 0.75)], 32..36), &[-3, 70, 6, 2], 9);
        near(&light(size, true, &[area, ("M0 518h1024v32h-1024z", 0.75)], 33..37), &[67, -4, 0, 2], 9);
    }

    /// The same bar is less than two pixels thick: both of its edges have a line.
    #[test]
    fn a_thin_bar_has_two_edges() {
        let size = Size { points: 32, scale: 2, margin: true };
        near(&light(size, true, &[("M0 534h1024v490h-1024z", 0.5), ("M0 518h1024v32h-1024z", 0.75)], 31..35), &[-2, 48, 67, -4], 10);
    }

    /// The numbers are from a real Mac's pictures of test icons, 32 pixels: where a level edge goes through the middle of a pixel, a
    /// plain square has half of its line in there, a shape with round corners less, and so does what lies above another element.
    #[test]
    fn a_level_edge_counts_less_in_curved_shapes_and_upper_elements() {
        let size = Size { points: 32, scale: 1, margin: true };
        let round = "M290 256H734A90 90 0 0 1 824 346V678A90 90 0 0 1 734 768H290A90 90 0 0 1 200 678V346A90 90 0 0 1 290 256Z";
        near(&light(size, false, &[(round, 0.5)], 8..12), &[-1, 18, 53, 4], 9);
        near(&light(size, false, &[("M200 256h624v512h-624z", 0.5)], 8..12), &[-1, 47, 35, 4], 9);
        let far = ("M0 900h1024v32h-1024z", 0.5);
        near(&light(size, true, &[far, ("M200 256h624v512h-624z", 0.5)], 8..12), &[-1, 18, 53, 4], 9);
    }

    /// An upright bar less than a pixel thick above another element: genuine pictures have no darker ground beside it.
    #[test]
    fn beside_a_thin_bar_the_ground_stays() {
        let size = Size { points: 32, scale: 1, margin: true };
        let bar = ("M602 0h36v1024h-36z", 0.5);
        let mut icon = square();
        let g = &mut icon.groups[0];
        (g.by_element, g.shadow) = (true, Shadow::None);
        let mut l = g.layers.remove(0);
        for (d, grey) in [("M0 1000h6v6h-6z", 0.5), bar] {
            (l.paths[0].outline.d, l.paths[0].paint) = (d.to_string(), Paint::Solid([grey, grey, grey, 1.0]));
            g.layers.push(l.clone());
        }
        let mut draw = |edges| {
            icon.groups[0].edges = edges;
            crate::draw(&icon, &[size]).unwrap().remove(0)
        };
        let (with, without) = (draw(true), draw(false));
        let v: Vec<i32> = (20..24).map(|x| 4 * (32 * 16 + x)).map(|i| with[i] as i32 - without[i] as i32).collect();
        near(&v, &[0; 4], 3);
    }

    #[test]
    fn the_glass_layers_alone_say_where_glass_gets_clearer() {
        let size = Size { points: 512, scale: 2, margin: true };
        // how much of the ground a group lets through at x = 700 units, where only its plain layer is: that one reaches from 212 to
        // 812, the glass beside it from 312 to 712
        let through = |y: f32| {
            let [dark, light] = [0.125, 0.75].map(|v| {
                let mut icon = square();
                icon.background = Some(crate::Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [v, v, v, 1.0])] });
                let g = &mut icon.groups[0];
                (g.translucency, g.edges, g.shadow) = (0.6, false, Shadow::None);
                let mut plain = g.layers[0].clone();
                (g.layers[0].glass, plain.glass) = (true, false);
                g.layers[0].paths[0].outline.d = "M212 312h400v400h-400z".into();
                plain.paths[0].outline.d = "M412 212h400v600h-400z".into();
                g.layers.push(plain);
                let px = crate::draw(&icon, &[size]).unwrap().remove(0);
                let at = |y: f32| px[4 * (1024 * (100.0 + y * SQUARE) as usize + (100.0 + 700.0 * SQUARE) as usize)] as f32;
                [at(y), at(150.0)]
            });
            (light[0] - dark[0]) / (light[1] - dark[1])
        };
        for (y, mac) in [(230.0, 0.0), (390.0, 0.04), (510.0, 0.21), (590.0, 0.37), (670.0, 0.57), (710.0, 0.65), (790.0, 0.65)] {
            assert!((through(y) - mac).abs() < 0.02, "at {y}: {}, a real Mac {mac}", through(y));
        }
    }

    #[test]
    fn glass_gets_clearer_within_the_square_and_over_a_pictures_clear_margins() {
        let size = Size { points: 512, scale: 2, margin: true };
        // a drawing from 424 to 1424, and a picture from -300 to 700 that only shows from 70 to 330
        let through = |picture: bool, y: f32| {
            let [dark, light] = [0.125, 0.75].map(|v| {
                let mut icon = square();
                icon.background = Some(crate::Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [v, v, v, 1.0])] });
                let g = &mut icon.groups[0];
                (g.translucency, g.edges, g.shadow) = (1.0, false, Shadow::None);
                let l = &mut g.layers[0];
                if picture {
                    let px = (0..100).map(|i| if (37..63).contains(&i) { [0.5, 0.5, 0.5, 1.0] } else { [0.0; 4] }).collect();
                    (l.paths, l.picture, l.frame) = (vec![], Some(crate::Picture { width: 1, px }), [-200.0, -300.0, 1200.0, 1000.0]);
                } else {
                    l.paths[0].outline.d = "M300 424h400v1000h-400z".into();
                }
                let px = crate::draw(&icon, &[size]).unwrap().remove(0);
                let at = |y: f32| px[4 * (1024 * (100.0 + y * SQUARE) as usize + 512)] as f32;
                [at(y), at(if picture { 900.0 } else { 200.0 })]
            });
            (light[0] - dark[0]) / (light[1] - dark[1])
        };
        for (y, mac) in [(500.0, 0.043), (650.0, 0.314), (800.0, 0.679), (950.0, 0.957)] {
            assert!((through(false, y) - mac).abs() < 0.02, "at {y}: {}, a real Mac {mac}", through(false, y));
        }
        for (y, mac) in [(100.0, 0.056), (200.0, 0.198), (300.0, 0.395)] {
            assert!((through(true, y) - mac).abs() < 0.02, "picture at {y}: {}, a real Mac {mac}", through(true, y));
        }
    }

    #[test]
    fn a_clear_group_of_glass_still_bends_and_blurs() {
        // a disc over a zigzag of greys, each side 128 units wide
        let row = |blur, lens| {
            let mut icon = square();
            let mut glass = icon.groups[0].clone();
            icon.groups[0].layers[0].glass = false;
            let p = &mut icon.groups[0].layers[0].paths[0];
            p.outline.d = "M0 0h1024v1024h-1024z".into();
            let stops = (0..9).map(|i| (i as f32 / 8.0, if i % 2 == 0 { [0.0627, 0.0627, 0.0627, 1.0] } else { [0.8784, 0.8784, 0.8784, 1.0] }));
            p.paint = Paint::Gradient(Gradient { from: [0.0; 2], to: [1024.0, 0.0], stops: stops.collect() });
            glass.layers[0].paths[0].outline.d = "M252 500a260 260 0 1 0 520 0a260 260 0 1 0 -520 0z".into();
            // neither light nor shadow is left of it
            (glass.opacity, glass.blur, glass.lens) = (0.0, blur, lens);
            icon.groups.push(glass);
            let px = crate::draw(&icon, &[Size { points: 512, scale: 2, margin: true }]).unwrap().remove(0);
            [240, 280, 320, 360, 480, 640, 720].map(|x| px[4 * (1024 * 502 + (100.0 + x as f32 * SQUARE) as usize)] as i32)
        };
        for (blur, lens, mac) in [(0.0, [0.4, 0.5], [42, 213, 171, 189, 67, 217, 178]), (0.4, [0.0; 2], [42, 60, 117, 175, 69, 189, 92])] {
            let got = row(blur, lens);
            assert!(got.iter().zip(mac).all(|(a, b)| (a - b).abs() < 9), "{got:?}, a real Mac {mac:?}");
        }
    }

    #[test]
    fn overlapping_glass_lit_by_element_keeps_its_own_lines() {
        let size = Size { points: 256, scale: 1, margin: true };
        // the column through the middle; a second square lies `down` below the first and over it
        let column = |by_element, down: f32, opacity| {
            let mut icon = square();
            icon.groups[0].by_element = by_element;
            let mut l = icon.groups[0].layers[0].clone();
            l.paths[0].outline.transform = [0.5, 0.0, 0.0, 0.5, 256.0, down];
            l.opacity = opacity;
            icon.groups[0].layers.push(l);
            let px = &crate::draw(&icon, &[size]).unwrap()[0];
            (0..256).map(|y| px[4 * (256 * y + 128)] as i32).collect::<Vec<_>>()
        };
        // it reaches from 550 to 762, the first one to 724
        let row = |v: f32| ((100.0 + v * SQUARE) / 4.0) as usize;
        let (each, together) = (column(true, 400.0, 1.0), column(false, 400.0, 1.0));
        let line = |c: &[i32], v| (row(v) - 1..row(v) + 3).map(|y| c[y]).max().unwrap() - c[row(650.0)];
        assert!(line(&each, 550.0) > 20 && line(&together, 550.0) < 3, "{} and {}", line(&each, 550.0), line(&together, 550.0));
        for c in [each, column(true, 400.0, 0.0)] {
            assert!(line(&c, 724.0) < 3, "the line below shines through: {}", line(&c, 724.0));
        }
        // apart only the upper one differs, whose level edges count less
        let (each, together) = (column(true, 600.0, 1.0), column(false, 600.0, 1.0));
        let first = row(740.0);
        assert_eq!(each[..first], together[..first], "apart");
        // two of the same shape: their lines don't add up
        let twice = |by_element| {
            let mut icon = square();
            let g = &mut icon.groups[0];
            g.by_element = by_element;
            g.layers.push(g.layers[0].clone());
            crate::draw(&icon, &[size]).unwrap()
        };
        // the light in the middle column: the same, but for the edges' own pixels
        let [each, together] = [true, false].map(|by| (0..256).map(|y| twice(by)[0][4 * (256 * y + 128)] as i32).sum::<i32>());
        assert!((each - together).abs() < 25, "{each} and {together}");
    }

    /// Measured in a real Mac's pictures of shapes drawn through masks of these colours.
    #[test]
    fn masks_are_as_bright_as_on_a_real_mac() {
        for (c, light) in [
            ([1.0, 0.0, 0.0], 0.516),
            ([0.0, 1.0, 0.0], 0.87),
            ([0.0, 0.0, 1.0], 0.28),
            ([1.0, 1.0, 0.0], 0.98),
            ([0.0, 1.0, 1.0], 0.89),
            ([1.0, 0.0, 1.0], 0.58),
            ([0.502, 0.0, 0.0], 0.247),
            ([0.251; 3], 0.26),
            ([0.753; 3], 0.76),
        ] {
            assert!((bright(c) - light).abs() < 0.012, "{c:?}: {}", bright(c));
        }
    }

    /// White on black, all without glass: how bright the middle is.
    fn flat(paths: Vec<Path>) -> i32 {
        let mut icon = square();
        icon.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [0.0, 0.0, 0.0, 1.0])] });
        icon.groups[0].edges = false;
        let l = &mut icon.groups[0].layers[0];
        (l.glass, l.paths) = (false, paths);
        down(&icon, &[0.5])[0]
    }

    fn white(opacity: f32) -> Path {
        let mut p = square().groups.remove(0).layers.remove(0).paths.remove(0);
        (p.paint, p.opacity) = (Paint::Solid([1.0; 4]), opacity);
        p
    }

    #[test]
    fn a_group_is_clear_as_one() {
        let group = |inside, mask, opacity| Path { paint: Paint::Group(inside, mask), ..white(opacity) };
        let half = flat(vec![white(0.5)]);
        assert!((flat(vec![white(1.0)]) - 2 * half).abs() <= 2, "{half}");
        assert!(flat(vec![white(0.5), white(0.5)]) > half + 40);
        assert_eq!(flat(vec![group(vec![white(1.0), white(1.0)], None, 0.5)]), half);
        // through a mask that is half as bright as white, also when it is so because it is half clear
        let grey = Path { paint: Paint::Solid([0.5, 0.5, 0.5, 1.0]), ..white(1.0) };
        for m in [grey, white(0.5)] {
            assert_eq!(flat(vec![group(vec![white(1.0), white(1.0)], Some(Mask(vec![m])), 1.0)]), half);
        }
        assert_eq!(flat(vec![group(vec![white(1.0)], Some(Mask(vec![])), 1.0)]), 0);
        // nothing of a group is left behind for the next one
        let nowhere = Outline { d: "M0 0h9v9z".into(), even_odd: false, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
        let cut = Path { clips: vec![nowhere], ..group(vec![white(1.0)], None, 1.0) };
        assert_eq!(flat(vec![cut, group(vec![white(0.5)], None, 1.0)]), half);
        let deep = (0..DEPTH + 2).fold(white(1.0), |p, _| group(vec![p], None, 1.0));
        let mut icon = square();
        icon.groups[0].layers[0].paths = vec![deep];
        assert_eq!(crate::draw(&icon, &[Size { points: 16, scale: 1, margin: true }]), Err(Error::Costly));
    }

    #[test]
    fn a_round_gradient_runs_from_its_focus_to_its_circle() {
        let r = Radial {
            center: [512.0; 2],
            radius: 200.0,
            focus: [512.0; 2],
            transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            stops: vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [1.0; 4])],
        };
        let at = |r: Radial| flat(vec![Path { paint: Paint::Radial(r), ..white(1.0) }]);
        let all = flat(vec![white(1.0)]);
        assert!(at(r.clone()) <= 2);
        // the middle lies half way to the edge of a circle that is moved by half its radius
        for r in [Radial { center: [412.0, 512.0], focus: [412.0, 512.0], ..r.clone() }, Radial { transform: [1.0, 0.0, 0.0, 1.0, 0.0, 100.0], ..r.clone() }] {
            assert!((at(r.clone()) * 2 - all).abs() <= 3, "{}", at(r));
        }
        // from a focus half way to the left edge the middle is 100 of 300 away
        assert!((at(Radial { focus: [412.0, 512.0], ..r.clone() }) * 3 - all).abs() <= 4);
        let mut icon = square();
        for r in [Radial { focus: [900.0, 512.0], ..r.clone() }, Radial { radius: 0.0, ..r.clone() }, Radial { stops: vec![], ..r }] {
            icon.groups[0].layers[0].paths = vec![Path { paint: Paint::Radial(r), ..white(1.0) }];
            assert!(crate::draw(&icon, &[Size { points: 16, scale: 1, margin: true }]).is_err());
        }
    }
}
