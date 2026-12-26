//! The shadows glass throws on what lies behind its group.
//!
//! What throws one is not a whole layer but the rim of it, along the inside of its outline: seen through clear glass the shadow
//! is hollow. The rim is blurred and moved down. Everything here was read off a real Mac's pictures of test icons; lengths go by
//! the picture's size and are the same from 16 pixels to 1024.

use super::{look, Canvas};
use crate::lens::depth;
use crate::plane::{blur_with, wide, Area, Plane};
use crate::{Error, Gradient, Group, Shadow};

/// Where the rim begins and ends, counted from the outline inwards.
const RIM: [f32; 2] = [0.6, 12.9];
/// The blur's sigma, and where it is cut off.
const SIGMA: f32 = 14.6;
const CUT: f32 = 35.0;
const DOWN: f32 = 25.9;
/// How much of what is behind the shadow takes away, at opacity 1.
const NEUTRAL: f32 = 0.375;
const COLORED: f32 = 0.75;
/// How much of that a coloured one gives back in its layer's colour: of what is behind, or on a dark icon as light.
const OWN: f32 = 0.757;
const LIGHT: f32 = 0.75;
/// How much of its strength falls on the glass itself, coloured and neutral, once the glass is as clear as `FULL`: opaque glass
/// shows none, and in between it grows evenly.
const WITHIN: [f32; 2] = [0.5, 0.2];
const FULL: f32 = 0.3;

/// One glass layer of the group being drawn, on the grid for shadows.
struct Caster {
    own: Area,
    /// How much of a pixel its shape covers, however clear its paint is.
    shape: Vec<f32>,
    /// Red, green, blue, alpha, multiplied by it.
    paint: [Vec<f32>; 4],
}

impl Caster {
    fn at(&self, y: usize) -> std::ops::Range<usize> {
        let n = self.own.x1 - self.own.x0;
        (y - self.own.y0) * n..(y - self.own.y0 + 1) * n
    }
}

#[derive(Default)]
pub(super) struct Casters {
    /// Wanted for the group being drawn.
    pub on: bool,
    /// Coloured ones glow: for the whole icon.
    pub dark: bool,
    /// Pixels of the canvas for one here, each way.
    f: usize,
    all: Vec<Caster>,
}

impl Casters {
    pub fn start(&mut self, g: &Group, side: usize) {
        self.on = g.shadow != Shadow::None && g.shadow_opacity > 0.0 && g.opacity > 0.0;
        self.f = (side / 512).max(1);
        self.all.clear();
    }

    fn own(&self, b: Area) -> Area {
        let f = self.f;
        Area { x0: b.x0 / f, y0: b.y0 / f, x1: b.x1.div_ceil(f), y1: b.y1.div_ceil(f) }
    }

    /// What a layer that covers `b` takes: five numbers a pixel, and its rim.
    pub fn bytes(&self, b: Area) -> usize {
        let own = self.own(b);
        (own.x1 - own.x0) * (own.y1 - own.y0) * 24
    }

    pub fn add(&mut self, b: Area) {
        let own = self.own(b);
        let n = (own.x1 - own.x0) * (own.y1 - own.y0);
        self.all.push(Caster { own, shape: vec![0.0; n], paint: std::array::from_fn(|_| vec![0.0; n]) });
    }

    /// Part of a row of the layer added last, from pixel `x` on.
    pub fn row(&mut self, y: usize, x: usize, shape: &[f32], paint: [&[f32]; 4], opacity: f32) {
        let f = self.f;
        let Some(c) = self.all.last_mut() else { return };
        let at = c.at(y / f);
        let part = 1.0 / (f * f) as f32;
        let first = x - c.own.x0 * f;
        let Caster { shape: own, paint: colors, .. } = c;
        for (to, from, k) in std::iter::once((own, shape, part)).chain(colors.iter_mut().zip(paint).map(|(to, from)| (to, from, part * opacity))) {
            gather(&mut to[at.clone()], from, first, f, k);
        }
    }
}

wide! {
    /// Adds `k` times `from`, `f` pixels to one of `to`, from the `first` of those on.
    fn gather(to: &mut [f32], from: &[f32], first: usize, f: usize, k: f32) {
        // up to where a pixel of `to` begins
        let (before, from) = from.split_at((first.next_multiple_of(f) - first).min(from.len()));
        before.iter().for_each(|v| to[first / f] += v * k);
        let to = &mut to[first.div_ceil(f)..];
        if f == 1 {
            to.iter_mut().zip(from).for_each(|(o, v)| *o += v * k);
        } else if f == 2 {
            let (pairs, last) = from.as_chunks::<2>();
            to.iter_mut().zip(pairs).for_each(|(o, [a, b])| *o = *o + a * k + b * k);
            last.iter().for_each(|v| to[pairs.len()] += v * k);
        } else {
            from.iter().enumerate().for_each(|(i, v)| to[i / f] += v * k);
        }
    }
}

/// Whether coloured shadows glow on an icon with this background. That goes by the lightness (between the strongest and the weakest
/// of red, green and blue) of its stops: one below 0.2 is enough, unless another is white. In a real Mac's pictures 0.1995 is dark
/// and 0.2 isn't; 0.99 is white and 0.989 isn't, tinted or grey. How bright the background is under the shadow doesn't count.
pub(super) fn dark(background: &Gradient) -> bool {
    let lightness = |c: &[f32; 4]| (c[0].max(c[1]).max(c[2]) + c[0].min(c[1]).min(c[2])) / 2.0;
    let any = |f: fn(f32) -> bool| background.stops.iter().any(|s| f(lightness(&s.1)));
    any(|l| l < 0.19975) && !any(|l| l > 0.9895)
}

wide! {
    fn darken(o: &mut [f32], alpha: &[f32], color: &[f32], strength: f32, own: f32, light: f32) {
        for ((o, a), c) in o.iter_mut().zip(alpha).zip(color) {
            // a colour brighter than its opacity allows would give back more than was taken: layer by layer that grows without end
            *o = *o * (1.0 - strength * (a - own * c)).clamp(0.0, 1.0) + strength * light * c;
        }
    }
}

impl Canvas {
    /// Charges what `shadow` and `rims` need for the casters there are, counted like `cost::WORK`.
    pub(super) fn shadow_cost(&self) -> Result<(), Error> {
        let Casters { all, f, .. } = &self.casters;
        if all.is_empty() {
            return Ok(());
        }
        let n = self.side / f;
        // the planes to work on, and one outline around all
        self.budget.take(n * n * 20)?;
        let (r, reach) = (self.coarse / f, (CUT * self.k / self.coarse as f32) as usize + 2);
        for (i, c) in all.iter().enumerate() {
            let (w, h) = (c.own.x1 - c.own.x0, c.own.y1 - c.own.y0);
            let depth = crate::lens::depth_work([w + 2, h + 2], RIM[1] * self.k / *f as f32);
            let [x, y] = [w, h].map(|v| (v / r + 2 * reach + 2).min(n / r));
            let rows = x * y * self.coarse * self.coarse;
            self.budget.work(n * n + depth + w * h * (60 + 6 * i) + x * y * 16 * (2 * reach + 1) + rows * 60)?;
        }
        Ok(())
    }

    /// Darkens the picture so far by the shadows of the group's glass, one after the other. They lie under the glass itself too,
    /// which shows them as far as it is clear, and fainter on it. A lens doesn't bend them: with `bent` they also go into what it
    /// shows. On the glass they never glow.
    pub(crate) fn shadow(&mut self, g: &Group, bent: bool, b: Area) {
        let all = std::mem::take(&mut self.casters.all);
        if !self.casters.on || all.is_empty() {
            return;
        }
        // a neutral one doesn't ask for the colour
        let (strength, own, light) = match g.shadow {
            _ if self.clear.is_some() => (NEUTRAL, 0.0, 0.0),
            Shadow::Colored if self.casters.dark => (COLORED, 0.0, LIGHT),
            Shadow::Colored => (COLORED, OWN, 0.0),
            _ => (NEUTRAL, 0.0, 0.0),
        };
        let colored = g.shadow == Shadow::Colored && self.clear.is_none();
        let strength = strength * g.shadow_opacity * g.opacity;
        let within = strength * (g.translucency / FULL).clamp(0.0, 1.0) * WITHIN[usize::from(!colored)];
        let own_within = if colored { OWN } else { 0.0 };
        let (f, n) = (self.casters.f, self.side / self.casters.f);
        let rims = self.rims(&all, g.by_element);
        // the rest on the coarse grid
        let (low, r) = (self.coarse, self.coarse / f);
        let kernel = cut_gauss(SIGMA * self.k / low as f32, CUT * self.k / low as f32);
        let down = DOWN * self.k;
        let channels = if colored { 0..4 } else { 3..4 };
        let mut row: [Vec<f32>; 4] = std::array::from_fn(|_| vec![]);
        for (c, rim) in all.iter().zip(&rims) {
            let a = Area { x0: c.own.x0 / r, y0: c.own.y0 / r, x1: c.own.x1.div_ceil(r), y1: c.own.y1.div_ceil(r) };
            let a = a.grow(kernel.len() / 2 + 1, n / r);
            for i in channels.clone() {
                let to = &mut self.low[i];
                if to.side != n / r {
                    *to = Plane::new(n / r);
                }
                to.clear(a);
                for y in c.own.y0..c.own.y1 {
                    let to = to.row_mut(y / r);
                    for (x, (v, rim)) in c.paint[i][c.at(y)].iter().zip(&rim[c.at(y)]).enumerate() {
                        to[(c.own.x0 + x) / r] += v * rim / (r * r) as f32;
                    }
                }
                blur_with(to, &mut self.low_tmp, a, &kernel);
            }
            let (x0, x1) = (a.x0 * low, a.x1 * low);
            row.iter_mut().for_each(|v| v.resize(x1 - x0, 0.0));
            for y in (a.y0 as f32 * low as f32 + down).ceil() as usize..((a.y1 * low) as f32 + down).ceil().min(self.side as f32) as usize {
                for i in channels.clone() {
                    self.up.row(&self.low[i], y as f32 - down, x0, &mut row[i]);
                }
                for i in 0..3 {
                    let color = if colored { &row[i] } else { &row[3] };
                    // clear icons have the lightness in the first plane and the dark in the second
                    let part = self.clear.map_or(1.0, |c| [look::CLEAR_SHARE, c.shade, 0.0][i]);
                    let (strength, within) = (strength * part, within * part);
                    darken(&mut self.out[i].row_mut(y)[x0..x1], &row[3], color, strength, own, light);
                    let (l, m) = (x0.max(b.x0), x1.min(b.x1));
                    if !(b.y0..b.y1).contains(&y) || l >= m {
                        continue;
                    }
                    if bent {
                        darken(&mut self.behind[i].row_mut(y)[l..m], &row[3][l - x0..], &color[l - x0..], strength, own, light);
                    }
                    if within > 0.0 {
                        darken(&mut self.group[i].row_mut(y)[l..m], &row[3][l - x0..], &color[l - x0..], within, own_within, 0.0);
                    }
                }
            }
        }
    }

    /// For every caster how much of each pixel throws a shadow. Where glass lies over glass the rim of the uppermost counts for
    /// all that lies there, however clear it is: a covered edge throws none, and where one ends on another both do.
    fn rims(&self, all: &[Caster], by_element: bool) -> Vec<Vec<f32>> {
        let n = self.side / self.casters.f;
        let k = self.k / self.casters.f as f32;
        let mut plane = Plane::new(n);
        // Layers are put together in the finished picture's pixels. Where the grid is finer than those, a whole block of it is
        // covered alike, and depths have to be counted in blocks.
        let block = (self.fine > self.casters.f).then(|| Blocks::new(n, self.casters.f, self.start, self.fine));
        let own = |c: &Caster, plane: &Plane| {
            let (shape, area, k) = match &block {
                Some(b) => (b.shrink(plane, c.own), b.area(c.own), self.k / self.fine as f32),
                None => (plane.clone(), c.own, k),
            };
            let plane = depth(&shape, area.grow(1, shape.side), RIM[1] * k);
            let part = |d: f32| (d + 0.5 - RIM[0] * k).clamp(0.0, 1.0) - (d + 0.5 - RIM[1] * k).clamp(0.0, 1.0);
            // of what is covered of a pixel: the paint already goes by that
            let part = |(d, v): (&f32, &f32)| if *v > 0.0 { (part(*d) / v).min(1.0) } else { 0.0 };
            let rim: Vec<f32> = (area.y0..area.y1).flat_map(|y| plane.row(y)[area.x0..area.x1].iter().zip(&shape.row(y)[area.x0..area.x1])).map(part).collect();
            match &block {
                Some(b) => b.back(&rim, c.own),
                None => rim,
            }
        };
        if !by_element && all.len() > 1 {
            // one outline around all
            for c in all {
                for y in c.own.y0..c.own.y1 {
                    for (o, v) in plane.row_mut(y)[c.own.x0..c.own.x1].iter_mut().zip(&c.shape[c.at(y)]) {
                        *o = o.max(*v);
                    }
                }
            }
            let Some(b) = all.iter().map(|c| c.own).reduce(|a, b| a.join(&b)) else { return vec![] };
            let whole = Caster { own: b, shape: vec![], paint: Default::default() };
            let rim = own(&whole, &plane);
            return all.iter().map(|c| (c.own.y0..c.own.y1).flat_map(|y| &rim[whole.at(y)][c.own.x0 - b.x0..c.own.x1 - b.x0]).copied().collect()).collect();
        }
        let mut rims: Vec<Vec<f32>> = vec![];
        for (i, c) in all.iter().enumerate() {
            plane.all_mut().fill(0.0);
            for y in c.own.y0..c.own.y1 {
                plane.row_mut(y)[c.own.x0..c.own.x1].copy_from_slice(&c.shape[c.at(y)]);
            }
            let rim = own(c, &plane);
            for (l, below) in all[..i].iter().zip(&mut rims) {
                let (x0, x1) = (l.own.x0.max(c.own.x0), l.own.x1.min(c.own.x1));
                if x0 >= x1 {
                    continue;
                }
                for y in l.own.y0.max(c.own.y0)..l.own.y1.min(c.own.y1) {
                    let at = c.at(y).start + x0 - c.own.x0;
                    let to = &mut below[l.at(y)][x0 - l.own.x0..x1 - l.own.x0];
                    for ((o, rim), shape) in to.iter_mut().zip(&rim[at..]).zip(&c.shape[at..]) {
                        *o += (rim - *o) * shape;
                    }
                }
            }
            rims.push(rim);
        }
        rims
    }
}

/// Which of the finished picture's pixels each row and column of a finer grid belongs to.
struct Blocks {
    of: Vec<usize>,
    /// How many rows or columns a block has.
    len: Vec<f32>,
}

impl Blocks {
    /// `f` of the canvas' pixels make one of the grid's `n`, `fine` one of the picture's; one of those begins at `start`.
    fn new(n: usize, f: usize, start: usize, fine: usize) -> Self {
        let of: Vec<usize> = (0..n).map(|i| (i * f + fine - start % fine) / fine).collect();
        let mut len = vec![0.0; of[n - 1] + 1];
        of.iter().for_each(|i| len[*i] += 1.0);
        Blocks { of, len }
    }
    fn area(&self, a: Area) -> Area {
        Area { x0: self.of[a.x0], y0: self.of[a.y0], x1: self.of[a.x1 - 1] + 1, y1: self.of[a.y1 - 1] + 1 }
    }
    fn shrink(&self, from: &Plane, a: Area) -> Plane {
        let mut to = Plane::new(self.len.len());
        for y in a.y0..a.y1 {
            let row = to.row_mut(self.of[y]);
            for x in a.x0..a.x1 {
                let i = self.of[x];
                row[i] += from.row(y)[x] / (self.len[i] * self.len[self.of[y]]);
            }
        }
        to
    }
    /// Gives each pixel of `a` its block's of `v`, which holds the blocks around.
    fn back(&self, v: &[f32], a: Area) -> Vec<f32> {
        let b = self.area(a);
        (a.y0..a.y1)
            .flat_map(|y| {
                let row = &v[(self.of[y] - b.y0) * (b.x1 - b.x0)..];
                (a.x0..a.x1).map(move |x| row[self.of[x] - b.x0])
            })
            .collect()
    }
}

/// One side to the other of a gauss that ends at `cut`.
fn cut_gauss(sigma: f32, cut: f32) -> Vec<f32> {
    let r = (cut + 0.5).floor().max(1.0) as i32;
    let mut k: Vec<f32> = (-r..=r).map(|i| (-0.5 * (i * i) as f32 / (sigma * sigma)).exp() * (cut + 0.5 - i.abs() as f32).clamp(0.0, 1.0)).collect();
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= sum);
    k
}

/// The numbers marked real are what macOS 27.3 drew for the same shapes, 1024 pixels wide.
#[cfg(test)]
mod tests {
    use crate::{draw, Gradient, Group, Icon, Layer, Look, Outline, Paint, Path, Picture, Shadow, Size};

    const ORANGE: [f32; 3] = [1.0, 0.502, 0.125];
    const GREY: [f32; 3] = [0.816; 3];

    fn rect([x, y, w, h]: [f32; 4], c: [f32; 3]) -> Layer {
        let mut l = Icon::finished(Picture { width: 1, px: vec![] }).groups.remove(0).layers.remove(0);
        let outline = Outline { d: format!("M{x} {y}h{w}v{h}h-{w}z"), even_odd: false, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
        (l.glass, l.view, l.picture) = (true, [1024.0; 2], None);
        l.paths = vec![Path { outline, paint: Paint::Solid([c[0], c[1], c[2], 1.0]), opacity: 1.0, clips: vec![] }];
        l
    }

    fn icon(stops: &[f32], shadow: Shadow, layers: Vec<Layer>) -> Icon {
        let mut icon = Icon::finished(Picture { width: 1, px: vec![] });
        let stops = stops.iter().enumerate().map(|(i, v)| (i as f32, [*v, *v, *v, 1.0])).collect();
        icon.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops });
        let g: &mut Group = &mut icon.groups[0];
        (g.shadow, g.shadow_opacity, g.by_element, g.edges, g.layers) = (shadow, 1.0, true, false, layers);
        icon
    }

    /// The square most of the test icons have. Its lower edge is at 713.
    fn square(c: [f32; 3]) -> Layer {
        rect([262.0, 262.0, 500.0, 500.0], c)
    }

    fn at(icon: &Icon, points: &[(usize, usize)]) -> Vec<[i32; 3]> {
        let px = &draw(icon, &[Size { points: 512, scale: 2, margin: true }]).unwrap()[0];
        points.iter().map(|(x, y)| std::array::from_fn(|i| px[4 * (1024 * y + x) + i] as i32)).collect()
    }

    #[track_caller]
    fn near(got: Vec<[i32; 3]>, real: &[[f32; 3]]) {
        within(2, got, real);
    }

    #[track_caller]
    fn within(off: i32, got: Vec<[i32; 3]>, real: &[[f32; 3]]) {
        // pictures come out brighter than the ones measured
        let to: Vec<_> = real.iter().map(|c| c.map(|v| (v * crate::paint::look::BRIGHTER).round() as i32)).collect();
        assert!(got.len() == to.len() && got.iter().flatten().zip(to.iter().flatten()).all(|(a, b)| (a - b).abs() <= off), "{got:?} for {to:?}");
    }

    const BELOW: [(usize, usize); 4] = [(512, 718), (512, 730), (512, 745), (512, 760)];

    #[test]
    fn below_glass() {
        let v = |s| at(&icon(&[0.5], s, vec![square(ORANGE)]), &BELOW);
        near(v(Shadow::None), &[[125.2; 3]; 4]);
        near(v(Shadow::Neutral), &[[115.2; 3], [110.0; 3], [114.9; 3], [122.7; 3]]);
        near(v(Shadow::Colored), &[[120.2, 112.8, 107.4], [117.7, 105.4, 96.8], [120.2, 112.3, 106.6], [124.2, 121.8, 120.0]]);
    }

    #[test]
    fn coloured_ones_glow_on_a_dark_icon() {
        let v = |stops: &[f32], s, c| at(&icon(stops, s, vec![square(c)]), &BELOW);
        near(v(&[0.0], Shadow::Neutral, ORANGE), &[[0.0; 3]; 4]);
        near(v(&[0.0], Shadow::Colored, ORANGE), &[[30.0, 15.5, 3.9], [47.9, 23.5, 6.0], [31.6, 15.8, 4.1], [9.1, 4.2, 0.9]]);
        near(v(&[0.0], Shadow::Colored, [0.125, 0.753, 1.0]), &[[5.7, 22.8, 31.0], [7.2, 35.4, 47.7], [4.5, 23.9, 31.0], [0.7, 7.1, 9.4]]);
        // where dark ends
        near(v(&[0.1995], Shadow::Colored, ORANGE), &[[71.8, 57.5, 46.0], [85.0, 61.0, 43.4], [73.4, 57.3, 45.8], [56.8, 52.0, 48.7]]);
        near(v(&[0.2], Shadow::Colored, ORANGE), &[[48.0, 45.2, 43.0], [47.0, 42.4, 38.7], [48.0, 44.9, 42.6], [49.6, 48.7, 48.0]]);
        // a white stop makes up for a dark one
        let dark = |stops: &[f32]| super::dark(icon(stops, Shadow::None, vec![]).background.as_ref().unwrap());
        assert_eq!([[0.0, 0.989], [0.0, 0.99], [0.99, 0.0], [0.5, 0.2], [0.5, 0.19]].map(|s| dark(&s)), [true, false, false, false, true]);
    }

    /// Colours far brighter than their opacity allows, under a hundred shadows a hundred times as strong as they should be.
    #[test]
    fn no_shadow_makes_anything_brighter() {
        let size = Size { points: 128, scale: 1, margin: true };
        let v = |shadow, look, count: usize| {
            let mut l = square(ORANGE);
            l.frame = [262.0, 262.0, 500.0, 500.0];
            (l.paths, l.opacity) = (vec![], 0.5);
            l.picture = Some(Picture { width: 1, px: vec![[2.0, 1.8, 1.6, 0.6]] });
            let mut icon = icon(&[0.5], shadow, vec![l; count]);
            (icon.look, icon.groups[0].shadow_opacity, icon.groups[0].translucency) = (look, 100.0, 0.6);
            crate::draw_open(&icon, &[size]).unwrap().remove(0)
        };
        for look in [Look::Light, Look::Dark, Look::ClearLight, Look::ClearDark] {
            assert!(v(Shadow::Colored, look, 120).iter().all(|v| v.is_finite()), "{look:?}");
            let (with, without) = (v(Shadow::Colored, look, 1), v(Shadow::None, look, 1));
            assert!(with.iter().zip(&without).all(|(a, b)| *a <= b + 1e-3), "{look:?}");
        }
    }

    #[test]
    fn only_glass_casts() {
        let mut flat = square(ORANGE);
        flat.glass = false;
        assert_eq!(at(&icon(&[0.5], Shadow::Colored, vec![flat.clone()]), &BELOW), at(&icon(&[0.5], Shadow::None, vec![flat]), &BELOW));
    }

    #[test]
    fn a_fill_casts_as_if_it_were_opaque_a_drawing_does_not() {
        let red = [0.878, 0.251, 0.502];
        let v = |alpha: f32, fill: Option<f32>| {
            let mut l = square(red);
            l.paths[0].opacity = alpha;
            l.fill = fill.map(|a| Paint::Solid([red[0], red[1], red[2], a]));
            at(&icon(&[0.1], Shadow::Colored, vec![l]), &BELOW[..2])
        };
        near(v(0.0, None), &[[25.0; 3]; 2]);
        near(v(0.5, None), &[[36.2, 27.3, 30.6], [42.6, 28.2, 33.8]]);
        near(v(1.0, None), &[[47.7, 29.2, 36.7], [59.7, 31.1, 42.3]]);
        assert_eq!([0.0, 0.5, 1.0].map(|a| v(1.0, Some(a))), [0; 3].map(|_| v(1.0, None)));
        // a path's own opacity doesn't count under a fill, unless there is nothing
        assert_eq!([0.0, 0.5, 1.0].map(|a| v(0.2, Some(a))), [0; 3].map(|_| v(1.0, None)));
        assert_eq!(v(0.0, Some(1.0)), v(0.0, None));
    }

    #[test]
    fn clear_glass_shows_a_little_of_its_own_shadow() {
        // the middle and near the lower edge of the glass
        let v = |translucency, s| {
            let mut icon = icon(&[0.45], s, vec![square([0.502; 3])]);
            icon.groups[0].translucency = translucency;
            let v = at(&icon, &[(512, 500), (512, 700)]);
            [v[0][0], v[1][0]]
        };
        let less = |t, s| std::array::from_fn(|i| v(t, Shadow::None)[i] - v(t, s)[i]);
        assert_eq!((less(0.0, Shadow::Colored), less(0.0, Shadow::Neutral)), ([0, 0], [0, 0]));
        // real: 121.0 to 119.6 and to 120.2
        let (colored, neutral): ([i32; 2], [i32; 2]) = (less(0.4, Shadow::Colored), less(0.4, Shadow::Neutral));
        assert!(colored[0] == 0 && (1..=2).contains(&colored[1]), "{colored:?}");
        assert!(neutral[0] == 0 && (0..=1).contains(&neutral[1]), "{neutral:?}");
    }

    /// Below the upper edge of clear glass, where the shadow is strongest: more than half of it lies on the glass itself.
    #[test]
    fn a_strong_shadow_on_clear_glass() {
        let v = |s| {
            let mut icon = icon(&[0.45], s, vec![square([0.753; 3])]);
            (icon.groups[0].translucency, icon.groups[0].shadow_opacity) = (0.4, 3.0);
            at(&icon, &[(512, 335), (512, 345), (512, 360)]).iter().map(|c| c[0]).collect::<Vec<i32>>()
        };
        let none = v(Shadow::None);
        // real: 187.0 without, 161.7 158.0 172.0 coloured, 176.3 174.0 179.3 neutral. The neutral one is a little too strong here.
        for (s, real, off) in [(Shadow::Colored, [25.9, 29.7, 15.4], 2.0), (Shadow::Neutral, [11.0, 13.3, 7.9], 4.0)] {
            let less: Vec<i32> = none.iter().zip(v(s)).map(|(a, b)| a - b).collect();
            assert!(less.iter().zip(real).all(|(a, b)| (*a as f32 - b).abs() <= off), "{less:?} for {real:?}");
        }
    }

    /// The rim is thinner than a pixel in small pictures, but throws as much there. Its first pixel counts by how much of it
    /// is covered, once.
    #[test]
    fn the_same_shadow_at_every_size() {
        let sum = |size: Size| {
            let v = |s| {
                let mut icon = icon(&[0.6], s, vec![square([0.0; 3])]);
                icon.groups[0].shadow_opacity = 3.0;
                draw(&icon, &[size]).unwrap().remove(0)
            };
            let n: i64 = v(Shadow::None).iter().zip(&v(Shadow::Neutral)).map(|(a, b)| *a as i64 - *b as i64).sum();
            n as f32 / (size.pixels() as f32).powi(2)
        };
        let whole = sum(Size { points: 512, scale: 2, margin: false });
        for points in [32, 64, 128, 256] {
            let v = sum(Size { points, scale: 1, margin: false }) / whole;
            assert!((0.97..1.03).contains(&v), "{points}: {v} of the largest");
        }
    }

    /// Two squares, the second over the lower right corner of the first.
    #[test]
    fn glass_over_glass() {
        let v = |by_element, glass: [bool; 2]| {
            let mut a = rect([232.0, 332.0, 360.0, 360.0], [0.251; 3]);
            let mut b = rect([412.0, 472.0, 400.0, 300.0], [0.753, 0.376, 0.188]);
            (a.glass, b.glass) = (glass[0], glass[1]);
            // a dark icon, though none of it is to be seen
            let mut icon = icon(&[0.1], Shadow::Colored, vec![a, b]);
            let mut back = icon.groups[0].clone();
            let mut plate = rect([0.0, 0.0, 1024.0, 1024.0], GREY);
            plate.glass = false;
            (back.shadow, back.layers) = (Shadow::None, vec![plate]);
            icon.groups.insert(0, back);
            (icon.groups[1].shadow_opacity, icon.groups[1].by_element) = (1.5, by_element);
            // below the second, and below the first right beside the second
            at(&icon, &[(623, 738), (423, 673)])
        };
        // at this strength the peak is up to 6 too weak; the wrong edges would make 12 and more
        within(6, v(true, [true; 2]), &[[179.0, 151.3, 137.7], [133.5, 117.8, 110.3]]);
        within(6, v(true, [true, false]), &[[202.0; 3], [145.7, 145.3, 145.7]]);
        within(6, v(true, [false, true]), &[[179.0, 150.7, 138.7], [189.5, 174.4, 167.4]]);
        // one outline around both: no edge where they meet
        within(6, v(false, [true; 2]), &[[179.0, 151.3, 137.7], [150.1, 141.1, 137.5]]);
    }
}
