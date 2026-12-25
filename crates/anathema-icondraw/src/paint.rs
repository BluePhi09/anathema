//! The drawing itself: groups of layers from back to front, with shadow, bent edge, body and edge lines.

use crate::frame::frame;
use crate::plane::{blur, shrink, wide, Area, Plane, Up};
use crate::shape::{Crossings, Map, Shape};
use crate::{Color, Error, Gradient, Group, Icon, Layer, Outline, Paint, Picture, Shadow, Size};

/// The numbers of the effects, fitted to macOS' pictures. Lengths in units, brightness of 255.
mod look {
    /// The whole picture at the end, in the pictures macOS stores. The other numbers are from pictures without it.
    pub const BRIGHTER: f32 = 1.025;
    pub const WHITE: f32 = 0.977;
    pub const CLEAR: f32 = 0.85;
    /// sigma, how far down, strength
    pub const NEUTRAL: [f32; 3] = [14.0, 16.0, 0.25];
    pub const COLORED: [f32; 3] = [19.0, 16.0, 0.35];
    pub const RIM: [f32; 2] = [88.0, 4.2];
    pub const GLOW: [f32; 2] = [9.0, 3.5];
    /// The contact line outside: at the sides, everywhere, how wide.
    pub const CONTACT: [f32; 3] = [44.0, 12.0, 3.3];
    pub const INSIDE: [f32; 2] = [36.0, 3.0];
    pub const LENS: f32 = 1.5;
}

/// How a picture's edge lines are drawn: macOS keeps them about a pixel wide however small the picture is, and how strong they
/// are goes by the size in points. Fitted to a real Mac's pictures.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lines {
    /// Times as wide as `look` says.
    wide: f32,
    /// Times as strong: bright inside, dark outside, dark inside.
    strong: [f32; 3],
}

impl Lines {
    pub fn of(s: &Size) -> Self {
        let (wide, strong) = match (s.points, s.pixels()) {
            (..=28, ..=28) => (14.0, [0.26, 0.1, 0.65]),
            (..=28, _) => (8.0, [0.26, 0.03, 0.58]),
            (..=64, ..=48) => (9.0, [0.67, 0.07, 0.85]),
            (..=64, _) => (5.0, [0.66, 0.08, 0.68]),
            _ => (1.5, [0.43, 0.31, 0.85]),
        };
        Lines { wide, strong }
    }
}

/// The square's part of the canvas.
const SQUARE: f32 = 824.0 / 1024.0;
/// Ways to blend, numbered like Core Graphics' (CGBlendMode).
const MULTIPLY: u32 = 1;
const SCREEN: u32 = 2;
const OVERLAY: u32 = 3;
const DARKEN: u32 = 4;
const LIGHTEN: u32 = 5;
const HARD_LIGHT: u32 = 9;
const PLUS_DARKER: u32 = 26;
const PLUS_LIGHTER: u32 = 27;
/// Depth steps of the table for the edge lines.
const DEPTHS: usize = 512;

pub struct Canvas {
    side: usize,
    lines: Lines,
    /// Pixels a unit.
    k: f32,
    /// How much coarser the grid for shadows and bends is.
    coarse: usize,
    up: Up,
    /// Red, green, blue so far; in the end multiplied by `alpha`.
    out: [Plane; 3],
    alpha: Plane,
    /// The group at work: red, green, blue, alpha, multiplied by it. Empty between groups.
    group: [Plane; 4],
    /// The group's outline. Empty between groups.
    outline: Plane,
    soft: Plane,
    tmp: Plane,
    behind: [Plane; 3],
    low: [Plane; 4],
    low_tmp: Plane,
}

/// A paint made ready for a canvas: colours by `a * x + b * y + c`.
enum Ink {
    Solid(Color),
    Table { colors: Vec<Color>, a: f32, b: f32, c: f32 },
}

impl Ink {
    fn new(p: &Paint, m: Map) -> Result<Self, Error> {
        let g = match p {
            Paint::Solid(c) => return Ok(Ink::Solid(*c)),
            Paint::Gradient(g) => g,
        };
        let colors = (0..=1024).map(|i| color(g, i as f32 / 1024.0)).collect::<Option<_>>().ok_or(Error::Gradient)?;
        let (dx, dy, n) = slope(g);
        let Map([a, b, c, d, e, f]) = m.back().ok_or(Error::Number)?;
        let (dx, dy, n) = (dx as f64, dy as f64, n as f64);
        let (x, y) = (e - g.from[0] as f64, f - g.from[1] as f64);
        let [a, b, c] = [a * dx + b * dy, c * dx + d * dy, x * dx + y * dy].map(|v| (v / n) as f32);
        Ok(Ink::Table { colors, a, b, c })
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
        }
    }
}

fn slope(g: &Gradient) -> (f32, f32, f32) {
    let (dx, dy) = (g.to[0] - g.from[0], g.to[1] - g.from[1]);
    let n = dx * dx + dy * dy;
    (dx, dy, if n > 0.0 { n } else { 1.0 })
}

fn color(g: &Gradient, t: f32) -> Option<Color> {
    let first = g.stops.first()?;
    let mut before = first;
    for s in &g.stops {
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

/// Every number of an icon has to be one, and none may be absurd: what follows counts on it.
fn check(icon: &Icon) -> Result<(), Error> {
    let good = |v: &[f32]| if v.iter().all(|v| v.abs() < 1e6) { Ok(()) } else { Err(Error::Number) };
    let gradient = |g: &Gradient| {
        good(&[g.from, g.to].concat())?;
        g.stops.iter().try_for_each(|s| good(&[s.0]).and(good(&s.1)))
    };
    let paint = |p: &Paint| match p {
        Paint::Solid(c) => good(c),
        Paint::Gradient(g) => gradient(g),
    };
    icon.background.iter().try_for_each(gradient)?;
    for g in &icon.groups {
        if !matches!(g.blend, 0..=LIGHTEN | HARD_LIGHT | PLUS_DARKER | PLUS_LIGHTER) {
            return Err(Error::Blend(g.blend));
        }
        good(&[g.opacity, g.translucency, g.shadow_opacity, g.lens[0], g.lens[1]])?;
        for l in &g.layers {
            if !matches!(l.blend, 0..=LIGHTEN | HARD_LIGHT | PLUS_DARKER | PLUS_LIGHTER) {
                return Err(Error::Blend(l.blend));
            }
            good(&l.frame)?;
            good(&[l.view[0], l.view[1], l.opacity])?;
            if !(l.view[0] > 0.0 && l.view[1] > 0.0 && l.frame[2] > 0.0 && l.frame[3] > 0.0) {
                return Err(Error::Number);
            }
            l.fill.iter().try_for_each(paint)?;
            for p in &l.paths {
                good(&[p.opacity]).and(paint(&p.paint))?;
                p.clips.iter().chain([&p.outline]).try_for_each(|o| good(&o.transform))?;
            }
            if let Some(p) = &l.picture {
                if p.width == 0 || p.px.is_empty() || p.px.len() % p.width != 0 {
                    return Err(Error::Picture);
                }
                p.px.iter().try_for_each(|p| good(p))?;
            }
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

wide! {
    fn colored_shadow(o: &mut [f32], shadow: &[f32], alpha: &[f32], own: &[f32], strength: f32, opacity: f32) {
        for (((o, s), a), own) in o.iter_mut().zip(shadow).zip(alpha).zip(own) {
            let e = strength * (1.0 - own * opacity);
            *o = *o * (1.0 - a * e) + s * e;
        }
    }
}

wide! {
    fn neutral_shadow(o: &mut [f32], alpha: &[f32], own: &[f32], strength: f32, opacity: f32) {
        for ((o, a), own) in o.iter_mut().zip(alpha).zip(own) {
            *o *= 1.0 - a * strength * (1.0 - own * opacity);
        }
    }
}

/// What `kind` makes of a colour `s` over `b`.
#[inline(always)]
fn mixed(kind: u32, b: f32, s: f32) -> f32 {
    let hard = |s: f32, b: f32| if s <= 0.5 { 2.0 * s * b } else { 1.0 - 2.0 * (1.0 - s) * (1.0 - b) };
    match kind {
        MULTIPLY => b * s,
        SCREEN => b + s - b * s,
        OVERLAY => hard(b, s),
        DARKEN => b.min(s),
        LIGHTEN => b.max(s),
        HARD_LIGHT => hard(s, b),
        PLUS_DARKER => (b + s - 1.0).max(0.0),
        PLUS_LIGHTER => (b + s).min(1.0),
        _ => s,
    }
}

wide! {
    /// `q`: how solid the row is. `behind`: what shines through, bent at the edge; None where it is `o` itself.
    fn body(o: &mut [f32], behind: Option<&[f32]>, c: &[f32], alpha: &[f32], q: f32, tone: f32, op: f32, blend: u32) {
        let n = o.len();
        let (c, alpha) = (&c[..n], &alpha[..n]);
        if blend != 0 {
            for x in 0..n {
                let (b, al) = (behind.map_or(o[x], |b| b[x]), alpha[x]);
                if al > 1e-4 {
                    o[x] = o[x] * (1.0 - al * op) + al * op * (b * (1.0 - q) + mixed(blend, b, c[x] * tone / al) * q);
                }
            }
            return;
        }
        let mix = |o: f32, b: f32, c: f32, al: f32| o * (1.0 - al * op) + (b * al * (1.0 - q) + c * tone * q) * op;
        match behind {
            Some(b) => {
                let b = &b[..n];
                for x in 0..n { o[x] = mix(o[x], b[x], c[x], alpha[x]); }
            }
            None => for x in 0..n { o[x] = mix(o[x], o[x], c[x], alpha[x]); },
        }
    }
}

/// A layer's row blended with what its group holds so far, all multiplied by their alpha.
fn blended(to: [&mut [f32]; 4], from: [&[f32]; 4], o: f32, kind: u32) {
    let [r, g, b, a] = to;
    for x in 0..a.len() {
        let (before, al) = (a[x], from[3][x] * o);
        if al <= 1e-4 {
            continue;
        }
        a[x] = before + al - before * al;
        for (to, from) in [&mut *r, &mut *g, &mut *b].into_iter().zip(from) {
            let (d, s) = (to[x], from[x] * o);
            to[x] = match kind {
                PLUS_DARKER => ((before + al).min(1.0) - (before - d) - (al - s)).max(0.0),
                _ if before <= 1e-4 => s,
                _ => s * (1.0 - before) + d * (1.0 - al) + al * before * mixed(kind, d / before, s / al),
            };
        }
        if kind == PLUS_DARKER {
            a[x] = (before + al).min(1.0);
        }
    }
}

/// Strengths of the edge lines by depth: bright inside, dark inside, dark outside.
type EdgeTable = [[f32; 3]; DEPTHS + 1];

wide! {
    /// What the edge lines add to a row. `p`, `above`, `below`: rows of the softened outline, one pixel wider on both sides.
    fn edge(add: &mut [f32], p: &[f32], above: &[f32], below: &[f32], outline: &[f32], table: &EdgeTable, k: f32, op: f32, dark_inside: bool) {
        let n = add.len();
        let (left, right, p) = (&p[..n], &p[2..n + 2], &p[1..n + 1]);
        let (above, below, outline) = (&above[1..n + 1], &below[1..n + 1], &outline[..n]);
        for x in 0..n {
            let (gx, gy) = (0.5 * (right[x] - left[x]), 0.5 * (below[x] - above[x]));
            let l = (gx * gx + gy * gy).sqrt() + 1e-6;
            let (nx, ny) = (gx.abs() / l, gy.abs() / l);
            let [bright, inside, outside] = table[((p[x].clamp(0.0, 1.0) * DEPTHS as f32) as usize).min(DEPTHS)];
            let n2 = nx * nx;
            let dark = if dark_inside {
                inside * n2 * n2 * outline[x]
            } else {
                (look::CONTACT[0] * n2 + look::CONTACT[1]) * outside * (1.0 - outline[x])
            };
            add[x] = (bright * ny * outline[x] - dark) * (l * 20.0 * k).min(1.0) * op;
        }
    }
}

fn edge_table([bright, outer, inner]: [f32; 3]) -> EdgeTable {
    std::array::from_fn(|i| {
        // the softened outline is the normal distribution's integral over the depth: this is its inverse
        let v = (i as f32 / DEPTHS as f32).clamp(0.0005, 0.9995);
        let t = (-2.0 * v.min(1.0 - v).ln()).sqrt();
        let d = t - (2.30753 + 0.27061 * t) / (1.0 + 0.99229 * t + 0.04481 * t * t);
        let d = if v > 0.5 { d } else { -d } * 3.0;
        let (inside, outside) = (d.max(0.0), (-d).max(0.0));
        [
            bright * (look::RIM[0] * (1.0 - inside / look::RIM[1]).max(0.0) + look::GLOW[0] * (-inside / look::GLOW[1]).exp()) / 255.0,
            inner * look::INSIDE[0] * (1.0 - inside / look::INSIDE[1]).max(0.0) / 255.0,
            outer * (look::CONTACT[2] - outside + 0.5).clamp(0.0, 1.0) / 255.0,
        ]
    })
}

wide! {
    /// The square of the distance to the outline, from the distances along the rows `j` away.
    fn nearer(m: &mut [f32], across: Option<&[f32]>, j: f32) {
        match across {
            Some(a) => for (m, a) in m.iter_mut().zip(a) { *m = m.min(a * a + j * j) },
            None => for m in m { *m = m.min(j * j) },
        }
    }
}

wide! {
    fn finish_row(o: &mut [f32], rim: &[f32], mask: &[f32], brighter: f32) {
        for ((o, r), m) in o.iter_mut().zip(rim).zip(mask) {
            *o = ((*o + r) * brighter).clamp(0.0, 1.0) * m;
        }
    }
}

wide! {
    fn add(o: &mut [f32], a: &[f32]) {
        for (o, a) in o.iter_mut().zip(a) {
            *o += a;
        }
    }
}

impl Canvas {
    pub fn new(side: usize, lines: Lines) -> Self {
        let coarse = side / 256;
        let plane = |_| Plane::new(side);
        Canvas {
            side,
            lines,
            k: side as f32 / 1024.0,
            coarse,
            up: Up::new(side, coarse),
            out: [0; 3].map(plane),
            alpha: Plane::new(side),
            group: [0; 4].map(plane),
            outline: Plane::new(side),
            soft: Plane::default(),
            tmp: Plane::default(),
            behind: Default::default(),
            low: Default::default(),
            low_tmp: Plane::new(256),
        }
    }

    pub fn draw(&mut self, icon: &Icon) -> Result<(), Error> {
        check(icon)?;
        let brighter = if icon.background.is_some() { look::BRIGHTER } else { 1.0 };
        match &icon.background {
            Some(g) => self.background(g)?,
            None => self.out.iter_mut().for_each(|p| p.all_mut().fill(0.0)),
        }
        for g in &icon.groups {
            self.group(g)?;
        }
        let f = frame(self.side);
        for y in 0..self.side {
            for p in &mut self.out {
                finish_row(p.row_mut(y), f.rim.row(y), f.mask.row(y), brighter);
            }
            for ((a, m), s) in self.alpha.row_mut(y).iter_mut().zip(f.mask.row(y)).zip(f.shadow.row(y)) {
                *a = m + s * (1.0 - m);
            }
        }
        Ok(())
    }

    fn background(&mut self, g: &Gradient) -> Result<(), Error> {
        // the system's own two gradients come out a little different from what the file says
        let is = |a: f32, b: f32| matches!(&g.stops[..], [(_, x), (_, y)] if x[..3] == [a; 3] && y[..3] == [b; 3]);
        let (light, dark) = (is(1.0, 0.925), is(0.192, 0.078));
        let (dx, dy, n) = slope(g);
        for y in 0..self.side {
            let v = ((y as f32 + 0.5) / self.k - 100.0) / 824.0;
            let c = color(g, ((0.5 - g.from[0]) * dx + (v - g.from[1]) * dy) / n).ok_or(Error::Gradient)?;
            for (p, c) in self.out.iter_mut().zip(c) {
                p.row_mut(y).fill(if light {
                    0.979 - 0.047 * v
                } else if dark {
                    0.128 - 0.078 * v
                } else {
                    c * (1.0 - 0.05 * v)
                });
            }
        }
        Ok(())
    }

    /// Paints a layer into the group and says where; None when nothing of it is on the canvas.
    fn layer(&mut self, l: &Layer) -> Result<Option<Area>, Error> {
        let (side, k) = (self.side, self.k);
        let [x, y, w, h] = l.frame;
        let place = [(100.0 + x * SQUARE) * k, (100.0 + y * SQUARE) * k, w * SQUARE * k, h * SQUARE * k];
        let map = Map([place[2] / l.view[0], 0.0, 0.0, place[3] / l.view[1], place[0], place[1]].map(f64::from));
        let shape = |o: &Outline| {
            let mut s = Shape::new();
            s.even_odd = o.even_odd;
            s.path(&o.d, &map.after(&o.transform)).ok_or_else(|| Error::Path(o.d.chars().take(40).collect()))?;
            s.finish(side);
            Ok::<_, Error>(s)
        };
        let mut parts = vec![];
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut grow = |c: [f32; 4]| b = [b[0].min(c[0]), b[1].min(c[1]), b[2].max(c[2]), b[3].max(c[3])];
        for p in &l.paths {
            let s = shape(&p.outline)?;
            if s.edges.is_empty() {
                continue;
            }
            grow(s.bounds);
            // under a fill of the whole layer only the shape counts
            let ink = Ink::new(if l.fill.is_some() { &Paint::Solid([1.0; 4]) } else { &p.paint }, map.after(&p.outline.transform))?;
            let opacity = match (&l.fill, &p.paint) {
                (Some(_), Paint::Solid(c)) => p.opacity * c[3],
                _ => p.opacity,
            };
            parts.push((s, ink, opacity, p.clips.iter().map(shape).collect::<Result<Vec<_>, _>>()?));
        }
        let pixels = l.picture.as_ref().map(|p| Pixels::new(p, place, side));
        if pixels.is_some() {
            grow([place[0], place[1], place[0] + place[2], place[1] + place[3]]);
        }
        let near = |v: f32| (v.max(0.0) as usize).min(side);
        let area = Area { x0: near(b[0]), y0: near(b[1]), x1: near(b[2].ceil() + 1.0), y1: near(b[3].ceil()) };
        if b[0] > b[2] || area.is_empty() {
            return Ok(None);
        }
        let whole = Map([(b[2] - b[0]).max(1e-3), 0.0, 0.0, (b[3] - b[1]).max(1e-3), b[0], b[1]].map(f64::from));
        let fill = l.fill.as_ref().map(|p| Ink::new(p, whole)).transpose()?;

        let mut cover = vec![0.0; side + 2];
        let mut clip = vec![0.0; side + 2];
        let mut hits = Crossings::new();
        let mut row: [Vec<f32>; 4] = std::array::from_fn(|_| vec![0.0; side]);
        for y in area.y0..area.y1 {
            let (mut a, mut b) = (side, 0);
            if let Some(p) = &pixels {
                p.row(y, &mut row);
                (a, b) = (area.x0, area.x1);
            }
            'parts: for (s, ink, opacity, clips) in &parts {
                let Some((x0, x1)) = s.cover(y, side, &mut cover, &mut hits) else { continue };
                for c in clips {
                    let Some((c0, c1)) = c.cover(y, side, &mut clip, &mut hits) else { continue 'parts };
                    for x in x0..x1 {
                        cover[x] *= if (c0..c1).contains(&x) { clip[x] } else { 0.0 };
                    }
                }
                (a, b) = (a.min(x0), b.max(x1));
                let [r, g, bl, al] = &mut row;
                ink.each(y, x0, x1, |x, c| {
                    let v = cover[x] * opacity * c[3];
                    let q = 1.0 - v;
                    r[x] = r[x] * q + c[0] * v;
                    g[x] = g[x] * q + c[1] * v;
                    bl[x] = bl[x] * q + c[2] * v;
                    al[x] = al[x] * q + v;
                });
            }
            if a >= b {
                continue;
            }
            if l.glass {
                for (o, v) in self.outline.row_mut(y)[a..b].iter_mut().zip(&row[3][a..b]) {
                    *o = o.max(*v);
                }
            }
            if let Some(ink) = &fill {
                let [r, g, bl, al] = &mut row;
                ink.each(y, a, b, |x, c| {
                    let v = al[x] * c[3];
                    (r[x], g[x], bl[x], al[x]) = (c[0] * v, c[1] * v, c[2] * v, v);
                });
            }
            if l.blend == PLUS_LIGHTER {
                for (to, from) in self.group.iter_mut().zip(&row[..3]) {
                    for (to, v) in to.row_mut(y)[a..b].iter_mut().zip(&from[a..b]) {
                        *to = (*to + v * l.opacity).min(1.2);
                    }
                }
            } else if l.blend != 0 {
                blended(self.group.each_mut().map(|p| &mut p.row_mut(y)[a..b]), row.each_ref().map(|v| &v[a..b]), l.opacity, l.blend);
            } else {
                over(self.group.each_mut().map(|p| &mut p.row_mut(y)[a..b]), row.each_ref().map(|v| &v[a..b]), l.opacity);
            }
            row.iter_mut().for_each(|v| v[a..b].fill(0.0));
        }
        Ok(Some(area))
    }

    fn group(&mut self, g: &Group) -> Result<(), Error> {
        if g.opacity <= 0.0 {
            return Ok(());
        }
        let mut area: Option<Area> = None;
        for l in &g.layers {
            if let Some(a) = self.layer(l)? {
                area = Some(area.map_or(a, |b| a.join(&b)));
            }
        }
        let Some(b) = area else { return Ok(()) };
        let glass = g.layers.iter().any(|l| l.glass);
        if !glass {
            for y in b.y0..b.y1 {
                self.outline.row_mut(y)[b.x0..b.x1].copy_from_slice(&self.group[3].row(y)[b.x0..b.x1]);
            }
        }
        self.shadow(g, b);
        let bent = glass && g.lens[0] > 0.0 && g.lens[1] > 0.0;
        if bent {
            self.bend(g.lens, b);
        }
        for y in b.y0..b.y1 {
            // the lower, the clearer
            let t = (y as f32 + 0.5 - b.y0 as f32) / (b.y1 - b.y0) as f32;
            let q = if glass { 1.0 - g.translucency * look::CLEAR * t * t } else { 1.0 };
            let tone = if glass { look::WHITE } else { 1.0 };
            for i in 0..3 {
                let behind = bent.then(|| &self.behind[i].row(y)[b.x0..b.x1]);
                let (c, alpha) = (&self.group[i].row(y)[b.x0..b.x1], &self.group[3].row(y)[b.x0..b.x1]);
                body(&mut self.out[i].row_mut(y)[b.x0..b.x1], behind, c, alpha, q, tone, g.opacity, g.blend);
            }
        }
        if glass {
            self.edges(g, b);
        }
        self.group.iter_mut().for_each(|p| p.clear(b));
        self.outline.clear(b);
        Ok(())
    }

    /// The shadow a group throws on what is behind it, made on the coarse grid.
    fn shadow(&mut self, g: &Group, b: Area) {
        let ([sigma, down, strength], colored) = match g.shadow {
            Shadow::None => return,
            Shadow::Colored => (look::COLORED, true),
            Shadow::Neutral => (look::NEUTRAL, false),
        };
        let (sigma, down, strength) = (sigma * self.k, down * self.k, strength * g.shadow_opacity * g.opacity);
        let f = self.coarse;
        let c = Area { x0: b.x0 / f, y0: b.y0 / f, x1: b.x1.div_ceil(f), y1: b.y1.div_ceil(f) };
        let c = c.grow((3.0 * sigma / f as f32) as usize + 2, self.side / f);
        for i in if colored { 0..4 } else { 3..4 } {
            shrink(if colored { &self.group[i] } else { &self.outline }, &mut self.low[i], f, b);
            blur(&mut self.low[i], &mut self.low_tmp, c, sigma / f as f32);
        }
        let (x0, x1) = (c.x0 * f, c.x1 * f);
        let mut row: [Vec<f32>; 4] = std::array::from_fn(|_| vec![0.0; x1 - x0]);
        for y in c.y0 * f + down as usize..(c.y1 * f + down as usize + 1).min(self.side) {
            if (y as f32) < down {
                continue;
            }
            for i in if colored { 0..4 } else { 3..4 } {
                self.up.row(&self.low[i], y as f32 - down, x0, &mut row[i]);
            }
            let own = &self.group[3].row(y)[x0..x1];
            for (i, p) in self.out.iter_mut().enumerate() {
                let o = &mut p.row_mut(y)[x0..x1];
                if colored {
                    colored_shadow(o, &row[i], &row[3], own, strength, g.opacity);
                } else {
                    neutral_shadow(o, &row[3], own, strength, g.opacity);
                }
            }
        }
    }

    /// Glass bends what is behind it: in a band along the outline it shows what lies further inside.
    fn bend(&mut self, [amount, height]: [f32; 2], b: Area) {
        let f = self.coarse;
        let mut inside = Plane::default();
        shrink(&self.outline, &mut inside, f, b);
        let n = inside.side;
        let width = (b.x1 - b.x0).min(b.y1 - b.y0) as f32 / f as f32;
        let (reach, amount) = (height * width, amount * width * look::LENS * f as f32);
        let q = Area { x0: b.x0 / f, y0: b.y0 / f, x1: b.x1 / f + 1, y1: b.y1 / f + 1 }.grow(1, n);
        // the distance to the outline along the row, then the shortest over the rows around
        let mut across = Plane::new(n);
        for y in q.y0..q.y1 {
            let (r, o) = (&inside.row(y)[q.x0..q.x1], &mut across.row_mut(y)[q.x0..q.x1]);
            let mut d = 0.0;
            for (o, r) in o.iter_mut().zip(r) {
                d = if *r > 0.5 { d + 1.0 } else { 0.0 };
                *o = d;
            }
            d = 0.0;
            for (o, r) in o.iter_mut().zip(r).rev() {
                d = if *r > 0.5 { d + 1.0 } else { 0.0 };
                *o = o.min(d);
            }
        }
        for y in q.y0..q.y1 {
            let o = &mut inside.row_mut(y)[q.x0..q.x1];
            o.fill(f32::MAX);
            nearer(o, Some(&across.row(y)[q.x0..q.x1]), 0.0);
            for j in 1..=(reach.ceil() as usize + 2).min(n) {
                for v in [y.checked_sub(j), Some(y + j)] {
                    let row = v.filter(|&v| (q.y0..q.y1).contains(&v)).map(|v| &across.row(v)[q.x0..q.x1]);
                    nearer(o, row, j as f32);
                }
            }
            o.iter_mut().for_each(|v| *v = v.sqrt());
        }
        // where each pixel looks instead: up the slope of the distance
        let (mut dx, mut dy) = (across, Plane::new(n));
        for y in q.y0..q.y1 {
            let (d, u, w) = (inside.row(y), inside.row(y.saturating_sub(1)), inside.row((y + 1).min(n - 1)));
            for x in q.x0..q.x1 {
                let (l, r) = (x.saturating_sub(1), (x + 1).min(n - 1));
                let gx = d[r] - d[l] + 0.5 * (u[r] - u[l] + w[r] - w[l]);
                let gy = w[x] - u[x] + 0.5 * (w[l] - u[l] + w[r] - u[r]);
                let m = (gx * gx + gy * gy).sqrt() + 1e-6;
                let h = (1.0 - d[x] / reach.max(0.5)).max(0.0);
                dx.row_mut(y)[x] = gx / m * h * h * amount;
                dy.row_mut(y)[x] = gy / m * h * h * amount;
            }
        }
        let (mut fx, mut fy) = (vec![0.0; b.x1 - b.x0], vec![0.0; b.x1 - b.x0]);
        for p in &mut self.behind {
            if p.side != self.side {
                *p = Plane::new(self.side);
            }
        }
        let most = self.side as f32 - 1.001;
        for y in b.y0..b.y1 {
            self.up.row(&dx, y as f32, b.x0, &mut fx);
            self.up.row(&dy, y as f32, b.x0, &mut fy);
            for (to, from) in self.behind.iter_mut().zip(&self.out) {
                to.row_mut(y)[b.x0..b.x1].copy_from_slice(&from.row(y)[b.x0..b.x1]);
            }
            let outline = self.outline.row(y);
            for (i, (fx, fy)) in fx.iter().zip(&fy).enumerate() {
                let x = b.x0 + i;
                if outline[x] <= 0.5 || fx * fx + fy * fy < 0.01 {
                    continue;
                }
                let (u, v) = ((x as f32 + fx).clamp(0.0, most), (y as f32 + fy).clamp(0.0, most));
                let (i, j) = (u as usize, v as usize);
                let (s, t) = (u - i as f32, v - j as f32);
                for (to, from) in self.behind.iter_mut().zip(&self.out) {
                    let (p, r) = (from.row(j), from.row(j + 1));
                    let (e, h) = (p[i] + s * (p[i + 1] - p[i]), r[i] + s * (r[i + 1] - r[i]));
                    to.row_mut(y)[x] = e + t * (h - e);
                }
            }
        }
    }

    /// The bright line inside level edges and the dark one where the glass touches what is behind. A small blur of the
    /// outline gives the depth.
    fn edges(&mut self, g: &Group, b: Area) {
        let (side, k) = (self.side, self.k * self.lines.wide);
        for p in [&mut self.soft, &mut self.tmp] {
            if p.side != side {
                *p = Plane::new(side);
            }
        }
        // one pixel more than is drawn, so that every row and column has neighbours
        let e = b.grow((9.0 * k).ceil() as usize + 1, side);
        for y in e.y0..e.y1 {
            self.soft.row_mut(y)[e.x0..e.x1].copy_from_slice(&self.outline.row(y)[e.x0..e.x1]);
        }
        blur(&mut self.soft, &mut self.tmp, e, 3.0 * k);
        let table = edge_table(self.lines.strong);
        let mut row = vec![0.0; e.x1 - e.x0 - 2];
        for y in e.y0 + 1..e.y1 - 1 {
            let [p, above, below] = [y, y - 1, y + 1].map(|y| &self.soft.row(y)[e.x0..e.x1]);
            edge(&mut row, p, above, below, &self.outline.row(y)[e.x0 + 1..e.x1 - 1], &table, k, g.opacity, g.dark_inside);
            for o in &mut self.out {
                add(&mut o.row_mut(y)[e.x0 + 1..e.x1 - 1], &row);
            }
        }
    }

    pub fn pictures(&self, sizes: &[Size]) -> Vec<Vec<u8>> {
        let mut planes: [Option<Plane>; 4] = Default::default();
        let mut made: Vec<(Size, usize)> = vec![];
        let mut order: Vec<usize> = (0..sizes.len()).collect();
        order.sort_by_key(|&i| std::cmp::Reverse(sizes[i].pixels()));
        let mut all = vec![vec![]; sizes.len()];
        for i in order {
            if let Some(&(_, j)) = made.iter().find(|(s, _)| *s == sizes[i]) {
                all[i] = all[j].clone();
                continue;
            }
            // small ones from a canvas of half the size, over and over, as long as twelve pixels or more go into one
            loop {
                let side = planes[0].as_ref().map_or(self.side, |p| p.side);
                if side / 2 < 12 * sizes[i].pixels() as usize || side <= 128 {
                    break;
                }
                planes = std::array::from_fn(|c| {
                    let mut o = Plane::default();
                    let from = planes[c].as_ref().unwrap_or_else(|| if c < 3 { &self.out[c] } else { &self.alpha });
                    shrink(from, &mut o, 2, Area::all(side));
                    Some(o)
                });
            }
            let from = std::array::from_fn(|c| planes[c].as_ref().unwrap_or_else(|| if c < 3 { &self.out[c] } else { &self.alpha }));
            all[i] = picture(from, sizes[i]);
            made.push((sizes[i], i));
        }
        all
    }
}

wide! {
    fn columns(o: &mut [u8], row: &[f32], shares: &[(usize, Vec<f32>)]) {
        // the last one is short: `o` begins at the colour, not at the pixel
        for (o, (from, w)) in o.chunks_mut(4).zip(shares) {
            let v: f32 = row[*from..][..w.len()].iter().zip(w).map(|(a, w)| a * w).sum();
            o[0] = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
}

wide! {
    fn add_row(o: &mut [f32], a: &[f32], w: f32) {
        for (o, a) in o.iter_mut().zip(a) {
            *o += w * a;
        }
    }
}

/// What part of which of the `from` pixels each of `n` new ones covers, `step` wide each, beginning at `start`: the first,
/// and the shares from there on.
fn shares(n: usize, start: f32, step: f32, from: usize) -> Vec<(usize, Vec<f32>)> {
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
    fn new(of: &'a Picture, [x, y, w, h]: [f32; 4], side: usize) -> Self {
        let along = |at: f32, len: f32, n: usize| shares(side, -at * n as f32 / len, n as f32 / len, n);
        Pixels { of, x: along(x, w, of.width), y: along(y, h, of.px.len() / of.width) }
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
                o[x] = sum[*first..].iter().zip(w).map(|(p, w)| p[c] * w).sum();
            }
        }
    }
}

/// Averages over the part of the canvas each pixel covers. macOS puts the square on whole points: the next even number at
/// or above 824/1024 of the size.
fn picture(from: [&Plane; 4], size: Size) -> Vec<u8> {
    let (side, n) = (from[0].side, size.pixels() as usize);
    let square = if size.margin { 2.0 * (size.points as f32 * SQUARE / 2.0 - 1e-3).ceil() * size.scale as f32 } else { n as f32 };
    let step = side as f32 * SQUARE / square;
    let shares = shares(n, (side as f32 - n as f32 * step) / 2.0, step, side);
    let mut px = vec![0; 4 * n * n];
    let mut row = vec![0.0; side];
    for (o, (first, w)) in px.chunks_exact_mut(4 * n).zip(&shares) {
        for (c, p) in from.iter().enumerate() {
            row.fill(0.0);
            for (j, &w) in w.iter().enumerate() {
                add_row(&mut row, p.row(first + j), w);
            }
            columns(&mut o[c..], &row, &shares);
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clear_stop_lends_no_colour() {
        let stops = |a| vec![(0.0, [0.0, 0.0, 1.0, a]), (1.0, [1.0, 0.0, 0.0, 0.8])];
        let at = |a, t| color(&Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: stops(a) }, t).unwrap();
        let near = |a: Color, b: Color| assert!(a.iter().zip(&b).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
        near(at(0.0, 0.5), [1.0, 0.0, 0.0, 0.4]);
        near(at(0.8, 0.5), [0.5, 0.0, 0.5, 0.8]);
        near(at(0.0, 0.0), [0.0, 0.0, 1.0, 0.0]);
    }

    #[test]
    fn edge_lines_stay_visible_in_small_pictures() {
        let d = "M300 300h424v424h-424z".into();
        let outline = crate::Outline { d, even_odd: false, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
        let grey = [0.4, 0.4, 0.4, 1.0];
        let mut icon = Icon::finished(crate::Picture { width: 1, px: vec![] });
        icon.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, grey)] });
        let l = &mut icon.groups[0].layers[0];
        (l.glass, l.view, l.picture) = (true, [1024.0; 2], None);
        l.paths = vec![crate::Path { outline, paint: Paint::Solid(grey), opacity: 1.0, clips: vec![] }];
        let size = Size { points: 32, scale: 1, margin: true };
        // how much brighter the brightest pixel inside the upper edge is than the middle
        let line = |lines| {
            let mut c = Canvas::new(256, lines);
            c.draw(&icon).unwrap();
            let px = &c.pictures(&[size])[0];
            let at = |y: usize| px[4 * (32 * y + 16)] as i32;
            (8..13).map(at).max().unwrap() - at(16)
        };
        let (now, thin) = (line(Lines::of(&size)), line(Lines { wide: 1.0, strong: [1.0; 3] }));
        assert!(now >= 2 * thin.max(4), "{now} and {thin} with lines that shrink with the picture");
    }
}
