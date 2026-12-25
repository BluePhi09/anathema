//! What shows through glass: the picture behind it, blurred.

use crate::paint::{look, Canvas};
use crate::plane::{shrink, wide, Area, Plane, Up};
use crate::Group;

wide! {
    /// `o += k * a`
    fn add(o: &mut [f32], a: &[f32], k: f32) {
        for (o, a) in o.iter_mut().zip(a) {
            *o += k * a;
        }
    }
}

/// Blurs what lies in `b`; beyond it the pixels at its border go on.
pub(crate) fn blur(p: &mut Plane, tmp: &mut Plane, b: Area, sigma: f32) {
    let r = (3.0 * sigma).ceil().max(1.0) as usize;
    let mut k: Vec<f32> = (0..=2 * r).map(|i| (-0.5 * ((i as f32 - r as f32) / sigma).powi(2)).exp()).collect();
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= sum);
    let n = b.x1 - b.x0;
    let mut line = vec![0.0; n + 2 * r];
    for y in b.y0..b.y1 {
        let row = &p.row(y)[b.x0..b.x1];
        line[..r].fill(row[0]);
        line[r..r + n].copy_from_slice(row);
        line[r + n..].fill(row[n - 1]);
        let o = &mut tmp.row_mut(y)[b.x0..b.x1];
        o.fill(0.0);
        for (i, &k) in k.iter().enumerate() {
            add(o, &line[i..i + n], k);
        }
    }
    for y in b.y0..b.y1 {
        let o = &mut p.row_mut(y)[b.x0..b.x1];
        o.fill(0.0);
        for (i, &k) in k.iter().enumerate() {
            let v = (y + i).saturating_sub(r).clamp(b.y0, b.y1 - 1);
            add(o, &tmp.row(v)[b.x0..b.x1], k);
        }
    }
}

/// How much of what is behind shows through glass, `t` from its group's top (0) to its bottom (1). Measured on a real Mac over a
/// dark and a light ground: the same for every colour, shape, blur and place of the group.
pub(crate) fn clear(translucency: f32, t: f32) -> f32 {
    let v = (translucency * t).clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}

/// The coarse copy of what is behind. In small pictures, where a group with edge lines, dark ones outside, blurs what is behind it
/// and a group below has edge lines too, macOS shows the darker of the blur and of this, colour by colour: what is behind, read at
/// points far apart and spread again as a quadratic B-spline between them. They're counted from the picture's border, in its
/// pixels, whatever its size. Beyond the icon's square lies its background. From a real Mac's pictures of a step behind glass, 16
/// to 256 pixels wide.
struct Dots {
    /// The picture's pixels: how many, where the first begins on the canvas, how many of the canvas' pixels one is wide.
    n: usize,
    start: usize,
    fine: usize,
    /// For each point, which pixels it reads. For each pixel, which points it takes. With their weights.
    read: Taps,
    spread: Taps,
}

type Taps = Vec<Vec<(usize, f32)>>;

/// `from`, `n` wide, taken together across by `taps`.
fn gather(from: &[f32], n: usize, taps: &Taps) -> Vec<f32> {
    from.chunks(n).flat_map(|row| taps.iter().map(|t| t.iter().map(|(j, w)| row[*j] * w).sum())).collect()
}

/// The same, downwards.
fn gather_down(from: &[f32], n: usize, taps: &Taps) -> Vec<f32> {
    let mut to = vec![0.0; n * taps.len()];
    for (o, t) in to.chunks_mut(n).zip(taps) {
        for (j, w) in t {
            add(o, &from[j * n..(j + 1) * n], *w);
        }
    }
    to
}

impl Dots {
    /// None in pictures that are too large for it.
    fn new(c: &Canvas, blur: f32, sigma: f32) -> Option<Self> {
        let n = c.square + 2 * c.rim.margin;
        if n > 256 {
            return None;
        }
        // closer points than the pixels change nothing
        let apart = (look::APART * if blur > 0.5 { blur / 2.0 } else { blur }).max(1.0);
        // from 128 pixels up the points read the blurred picture
        let soft = if n > 64 { sigma / c.fine as f32 } else { 0.0 };
        // points -1 and `last` + 1 lie beyond the picture, but reach into it
        let points = (n as f32 / apart).ceil() as i32 + 2;
        let read = |i: i32| {
            let at = (i as f32 - 0.5) * apart - 0.5;
            let weight = |j: f32| if soft > 0.3 { (-(j - at) * (j - at) / (2.0 * soft * soft)).exp() } else { (1.0 - (j - at).abs()).max(0.0) };
            let r = (3.0 * soft).max(1.0);
            let all = || ((at - r).ceil() as i32..=(at + r).floor() as i32).map(|j| (j, weight(j as f32)));
            let sum: f32 = all().map(|t| t.1).sum();
            // the background goes on beyond the picture
            all().map(|(j, w)| (j.clamp(0, n as i32 - 1) as usize, w / sum)).collect()
        };
        let spline = |d: f32| match d.abs() {
            d if d < 0.5 => 0.75 - d * d,
            d if d < 1.5 => (1.5 - d) * (1.5 - d) / 2.0,
            _ => 0.0,
        };
        let spread = |x: usize| {
            let at = (x as f32 + 0.5) / apart + 0.5;
            (0..points).map(|i| (i as usize, spline(at - i as f32))).filter(|t| t.1 > 0.0).collect()
        };
        let start = c.start.checked_sub(c.rim.margin * c.fine)?;
        Some(Dots { n, start, fine: c.fine, read: (0..points).map(read).collect(), spread: (0..n).map(spread).collect() })
    }

    /// The copy, a number for each of the picture's pixels. `p` counts within `outline` alone, `beyond` elsewhere.
    fn of(&self, p: &Plane, outline: Option<&Plane>, beyond: &Plane) -> Vec<f32> {
        let (n, f) = (self.n, self.fine);
        let k = 1.0 / (f * f) as f32;
        let mut px = vec![0.0; n * n];
        for (y, row) in px.chunks_mut(n).enumerate() {
            for v in self.start + y * f..self.start + (y + 1) * f {
                let (p, q) = (&p.row(v)[self.start..], &beyond.row(v)[self.start..]);
                let l = outline.map(|l| &l.row(v)[self.start..]);
                for (x, o) in row.iter_mut().enumerate() {
                    for i in x * f..(x + 1) * f {
                        *o += l.map_or(p[i], |l| q[i] + (p[i] - q[i]) * l[i]) * k;
                    }
                }
            }
        }
        let m = self.read.len();
        let points = gather_down(&gather(&px, n, &self.read), m, &self.read);
        gather_down(&gather(&points, m, &self.spread), n, &self.spread)
    }

    /// Row `y` of the canvas from column `x0` on: the smaller of `o` and the copy `v`.
    fn keep_least(&self, o: &mut [f32], v: &[f32], x0: usize, y: usize) {
        let at = |i: usize| (i.saturating_sub(self.start) / self.fine).min(self.n - 1);
        let row = &v[at(y) * self.n..][..self.n];
        for (i, o) in o.iter_mut().enumerate() {
            *o = o.min(row[at(x0 + i)]);
        }
    }
}

impl Canvas {
    /// Puts under a group's outline what its glass shows of the picture so far: bent by the lens, then blurred by `sigma` pixels.
    /// All of it, however faint the group is. The group's shadow comes in between: the lens doesn't bend it, the blur takes it
    /// along. `b` is where the glass is, `all` where the whole group is. `inward`: its dark edge lines are inside.
    pub(crate) fn look_through(&mut self, sigma: f32, g: &Group, b: Area, all: Area, inward: bool) {
        let lens = g.lens;
        // less than half a pixel can't be seen
        let (blurred, bent) = (sigma > 0.5, lens[0] != 0.0);
        if !blurred && !bent {
            self.shadow(g, false, all);
            return;
        }
        for p in &mut self.behind {
            if p.side != self.side {
                *p = Plane::new(self.side);
            }
        }
        if bent && !self.each_bend(lens, b) {
            self.unbent(b);
            self.bend(lens, b, None);
        }
        self.shadow(g, bent, all);
        if blurred {
            let dots = if g.edges && self.lined && !inward { Dots::new(self, g.blur, sigma) } else { None };
            self.soften(sigma, bent, b, dots);
        }
        for (o, v) in self.out.iter_mut().zip(&self.behind) {
            for y in b.y0..b.y1 {
                let (o, v, l) = (&mut o.row_mut(y)[b.x0..b.x1], &v.row(y)[b.x0..b.x1], &self.outline.row(y)[b.x0..b.x1]);
                for ((o, v), l) in o.iter_mut().zip(v).zip(l) {
                    *o += (v - *o) * l;
                }
            }
        }
    }

    /// Blurs into `behind` what is there around `b`; what a lens has bent only as far as the outline goes.
    fn soften(&mut self, sigma: f32, bent: bool, b: Area, dots: Option<Dots>) {
        // a wide blur is made on a coarser grid
        let f = [8, 4, 2].into_iter().find(|&f| sigma >= 3.0 * f as f32 && self.side / f >= 64).unwrap_or(1);
        let wide = b.grow((3.0 * sigma) as usize + 1, self.side);
        let c = Area { x0: wide.x0 / f, y0: wide.y0 / f, x1: wide.x1.div_ceil(f), y1: wide.y1.div_ceil(f) };
        let whole = Area { x0: c.x0 * f, y0: c.y0 * f, x1: c.x1 * f, y1: c.y1 * f };
        let (mut low, mut tmp) = (Plane::default(), Plane::new(self.side / f));
        let up = Up::new(self.side, f);
        let mut part = vec![];
        if bent {
            shrink(&self.outline, &mut low, f, whole);
            blur(&mut low, &mut tmp, c, sigma / f as f32);
            part = vec![0.0; (b.x1 - b.x0) * (b.y1 - b.y0)];
            for (y, o) in (b.y0..b.y1).zip(part.chunks_mut(b.x1 - b.x0)) {
                up.row(&low, y as f32, b.x0, o);
            }
        }
        for (to, from) in self.behind.iter_mut().zip(&self.out) {
            let least = dots.as_ref().map(|d| d.of(if bent { to } else { from }, bent.then_some(&self.outline), from));
            if bent {
                // beyond `b` it isn't cleared after the last group
                let mut within = Plane::new(self.side);
                for y in b.y0..b.y1 {
                    let (o, v, l) = (&mut within.row_mut(y)[b.x0..b.x1], &to.row(y)[b.x0..b.x1], &self.outline.row(y)[b.x0..b.x1]);
                    for ((o, v), l) in o.iter_mut().zip(v).zip(l) {
                        *o = v * l;
                    }
                }
                shrink(&within, &mut low, f, whole);
            } else {
                shrink(from, &mut low, f, whole);
            }
            blur(&mut low, &mut tmp, c, sigma / f as f32);
            for y in b.y0..b.y1 {
                let o = &mut to.row_mut(y)[b.x0..b.x1];
                up.row(&low, y as f32, b.x0, o);
                if bent {
                    for (o, l) in o.iter_mut().zip(&part[(y - b.y0) * (b.x1 - b.x0)..]) {
                        *o /= l.max(1e-3);
                    }
                }
                if let (Some(d), Some(v)) = (&dots, &least) {
                    d.keep_least(o, v, b.x0, y);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    /// Half clear glass over the border between grey and white, `height` units high.
    fn over_a_border(blur: f32, height: u32) -> Icon {
        let mut icon = Icon::finished(Picture { width: 1, px: vec![] });
        icon.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [0.2, 0.2, 0.2, 1.0])] });
        let first = &mut icon.groups[0];
        first.edges = false;
        let l = &mut first.layers[0];
        (l.view, l.picture) = ([1024.0; 2], None);
        let mut paint = |d: String| {
            let outline = Outline { d, even_odd: false, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
            l.paths = vec![Path { outline, paint: Paint::Solid([1.0; 4]), opacity: 1.0, clips: vec![] }];
            l.clone()
        };
        let mut pane = paint(format!("M212 {}h600v{height}h-600z", 512 - height / 2));
        paint("M512 0h512v1024h-512z".into());
        (pane.glass, pane.opacity) = (true, 0.5);
        let mut second = icon.groups[0].clone();
        (second.layers, second.blur) = (vec![pane], blur);
        icon.groups.push(second);
        icon
    }

    #[test]
    fn glass_gets_clearer_downwards_as_on_a_real_mac() {
        // translucency, depth in the group, what a real Mac let through of the ground behind
        for (translucency, t, mac) in [(0.2, 1.0, 0.104), (0.5, 0.5, 0.156), (0.5, 1.0, 0.5), (1.0, 0.5, 0.5), (1.0, 1.0, 1.0), (0.0, 1.0, 0.0)] {
            let v = super::clear(translucency, t);
            assert!((v - mac).abs() < 0.015, "translucency {translucency} at {t}: {v}");
        }
    }

    #[test]
    fn what_is_behind_is_blurred_the_glass_stays_sharp() {
        let row = |blur, height, y: usize| {
            let px = draw(&over_a_border(blur, height), &[Size { points: 512, scale: 2, margin: true }]).unwrap().remove(0);
            px[4 * 1024 * y..][..4096].chunks(4).map(|p| p[0] as f32).collect::<Vec<_>>()
        };
        // how far the border has come one sigma to its left
        let part = |r: &[f32]| (r[512 - 24] - r[400]) / (r[624] - r[400]);
        assert!(part(&row(0.0, 400, 512)).abs() < 0.02, "sharp without a blur");
        for height in [400, 160] {
            let r = row(0.5, height, 512);
            assert!((part(&r) - 0.16).abs() < 0.03, "{} at height {height}: goes by the picture's size", part(&r));
            // the pane's own left edge is at 270.6
            assert!((r[268] - r[240]).abs() < 2.0 && (r[273] - r[300]).abs() < 2.0 && r[300] - r[240] > 50.0, "the edge is blurred");
            assert_eq!(row(0.5, height, 800), row(0.0, height, 800), "changed beside the glass");
        }
    }

    /// A light and a dark half that fill the square, and clear glass with edge lines all over them. Without the coarse copy a pixel
    /// of green is up to 48 off.
    #[test]
    fn in_small_pictures_the_background_shows_far_into_blurring_glass() {
        let paint = |paints: &[(&str, f32)]| {
            let path = |&(d, c): &(&str, f32)| {
                let outline = Outline { d: d.into(), even_odd: false, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
                Path { outline, paint: Paint::Solid([c / 255.0, c / 255.0, c / 255.0, 1.0]), opacity: 1.0, clips: vec![] }
            };
            paints.iter().map(path).collect::<Vec<_>>()
        };
        let mut icon = over_a_border(0.5, 1024);
        icon.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [0.2, 0.087, 0.51, 1.0])] });
        icon.groups[0].layers[0].paths = paint(&[("M0 0h1024v1024h-1024z", 32.0), ("M0 0h512v1024h-512z", 208.0)]);
        icon.groups[1].layers[0].paths = paint(&[("M0 0h1024v1024h-1024z", 128.0)]);
        (icon.groups[1].layers[0].opacity, icon.groups[1].translucency) = (1.0, 1.0);
        // green and blue in the lower part, from the second pixel of the square to the middle; from pictures of a real Mac
        let far = [[138, 150, 162, 171, 178, 185, 188, 190, 190], [170, 175, 179, 184, 187, 189, 190, 190, 190]];
        let near = [[187, 191, 191, 191, 191, 191, 191, 191, 191], [189, 191, 191, 191, 191, 191, 191, 191, 191]];
        // edge lines on the lower and the upper group, those of the upper one inside
        for (lower, upper, inside, mac) in [(true, true, false, far), (true, true, true, near), (false, true, false, near), (true, false, false, near)] {
            (icon.groups[0].edges, icon.groups[1].edges, icon.groups[1].dark_inside) = (lower, upper, inside);
            let px = draw(&icon, &[Size { points: 32, scale: 1, margin: true }]).unwrap().remove(0);
            for (c, mac) in mac.iter().enumerate() {
                let row: Vec<_> = (4..13).map(|x| (px[4 * (22 * 32 + x) + 1 + c] as f32 / 1.025).round() as i32).collect();
                assert!(row.iter().zip(mac).all(|(a, b)| (a - b).abs() <= 4), "{lower} {upper} {inside}: {row:?}, a real Mac {mac:?}");
            }
        }
    }
}
