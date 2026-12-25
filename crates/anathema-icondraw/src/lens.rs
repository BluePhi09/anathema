//! Glass bends what is behind it: along its outline it shows what lies further inside, or further outside.
//!
//! The numbers were measured on a real Mac, on test icons with a grey ramp behind a pane: the grey says where a pixel looks.
//! They go by the picture's size, not the group's, and by none of the group's opacities.

use crate::glass::blur;
use crate::paint::{Canvas, SQUARE};
use crate::plane::{shrink, wide, Area, Plane, Up};

/// How far a lens of strength 1 looks at the outline, in units of the drawing.
const FAR: f32 = 641.0;
/// How deep the bend reaches, in the same units: at height 0, and what height 1 adds.
const DEEP: [f32; 2] = [13.4, 241.5];
/// In a corner the direction turns from one side's to the other's as if the depth were softened by this much. The depth itself is not.
const TURN: f32 = 4.8;

wide! {
    /// The square of the distance to the outline, from the distances along the rows `j` away. Where such a row lies outside, it
    /// holds how much of the pixel is covered, less a half; `next` is how much is covered one row nearer.
    fn nearer(m: &mut [f32], across: &[f32], next: &[f32], j: f32) {
        for ((m, a), n) in m.iter_mut().zip(across).zip(next) {
            let out = (j + a + n - 1.0).max(0.0);
            *m = m.min(if *a > 0.0 { a * a + j * j } else { out * out });
        }
    }
}

wide! {
    /// How steep the middle one of three rows is, to the right and downwards. They are one pixel wider on both sides.
    fn slope(dx: &mut [f32], dy: &mut [f32], rows: [&[f32]; 3]) {
        let n = dx.len();
        let dy = &mut dy[..n];
        let [[ul, um, ur], [dl, _, dr], [wl, wm, wr]] = rows.map(|v| [&v[..n], &v[1..n + 1], &v[2..n + 2]]);
        for x in 0..n {
            dx[x] = dr[x] - dl[x] + 0.5 * (ur[x] - ul[x] + wr[x] - wl[x]);
            dy[x] = wm[x] - um[x] + 0.5 * (wl[x] - ul[x] + wr[x] - ur[x]);
        }
    }
}

/// The distance to the outline along a row, for the pixels inside.
fn along(r: &[f32], o: &mut [f32]) {
    let mut step = |i: usize, before: Option<usize>, d: f32| {
        let v = r[i];
        let d = if v <= 0.5 {
            v - 0.5
        } else if d > 0.0 {
            d + 1.0
        } else {
            v - 0.5 + before.map_or(0.0, |b| r[b])
        };
        o[i] = o[i].min(d);
        d
    };
    let mut d = 0.0;
    for i in 0..r.len() {
        d = step(i, i.checked_sub(1), d);
    }
    d = 0.0;
    for i in (0..r.len()).rev() {
        d = step(i, (i + 1 < r.len()).then_some(i + 1), d);
    }
}

/// How far the pixels in `q` lie inside what is covered, exact up to `reach`; 0 or less outside.
pub(crate) fn depth(cover: &Plane, q: Area, reach: f32) -> Plane {
    let (mut across, mut depth) = (Plane::new(cover.side), Plane::new(cover.side));
    let nothing = vec![-0.5; q.x1 - q.x0];
    for y in q.y0..q.y1 {
        let o = &mut across.row_mut(y)[q.x0..q.x1];
        o.fill(f32::MAX);
        along(&cover.row(y)[q.x0..q.x1], o);
    }
    for y in q.y0..q.y1 {
        let (own, o) = (&across.row(y)[q.x0..q.x1], &mut depth.row_mut(y)[q.x0..q.x1]);
        o.iter_mut().zip(own).for_each(|(o, a)| *o = a * a);
        for j in 1..=(reach.ceil() as usize + 2).min(cover.side) {
            for (next, on) in [((y + 1).checked_sub(j), -1), (Some(y + j - 1), 1)] {
                let Some(next) = next.filter(|v| (q.y0..q.y1).contains(v)) else { continue };
                let row = next.checked_add_signed(on).filter(|v| (q.y0..q.y1).contains(v));
                let a = row.map_or(&nothing[..], |v| &across.row(v)[q.x0..q.x1]);
                nearer(o, a, &cover.row(next)[q.x0..q.x1], j as f32);
            }
        }
        for (v, own) in o.iter_mut().zip(own) {
            *v = if *own > 0.0 { v.sqrt() } else { *own };
        }
    }
    depth
}

/// How many of the canvas' pixels away an outline still changes the way of a bend.
pub(crate) fn soft(k: f32) -> usize {
    (3.0 * TURN * SQUARE * k).ceil() as usize
}

/// What `depth` needs, counted like `cost::WORK`, and a little for what is done with it.
pub(crate) fn depth_work([w, h]: [usize; 2], reach: f32) -> usize {
    w * h * (12 * reach as usize + 200)
}

impl Canvas {
    /// What `bend` needs, counted like `cost::WORK`.
    pub(crate) fn bend_work(&self, [_, height]: [f32; 2], [w, h]: [usize; 2]) -> usize {
        let f = (self.side / 512).max(1);
        let unit = SQUARE * self.k;
        let near = 3.0 * TURN * unit / f as f32 + 1.0;
        let reach = ((DEEP[0] + DEEP[1] * height.max(0.0)) * unit / f as f32 + near).min(self.side as f32);
        let q = [w, h].map(|v| (v / f + 4 * near as usize + 2).min(self.side / f));
        depth_work(q, reach + near) + w * h * 200
    }

    /// Puts into `behind` what lies behind glass in `b` as it is.
    pub(crate) fn unbent(&mut self, b: Area) {
        for (to, from) in self.behind.iter_mut().zip(&self.out) {
            for y in b.y0..b.y1 {
                to.row_mut(y)[b.x0..b.x1].copy_from_slice(&from.row(y)[b.x0..b.x1]);
            }
        }
    }

    /// Puts into `behind` what the glass in `b` shows of `out` through a lens of this strength and height. If it is one of several
    /// panes with the outline `joined`, over what those below it show.
    pub(crate) fn bend(&mut self, [strength, height]: [f32; 2], b: Area, joined: Option<&Plane>) {
        let f = (self.side / 512).max(1);
        let unit = SQUARE * self.k;
        let reach = (DEEP[0] + DEEP[1] * height.max(0.0)) * unit;
        let turn = TURN * unit / f as f32;
        let mut cover = Plane::default();
        shrink(&self.outline, &mut cover, f, b);
        let n = cover.side;
        let near = (3.0 * turn).ceil();
        let q = Area { x0: b.x0 / f, y0: b.y0 / f, x1: (b.x1 / f + 1).min(n), y1: (b.y1 / f + 1).min(n) }.grow(2 * near as usize, n);
        let inside = depth(&cover, q, reach / f as f32 + near);
        cover.all_mut().iter_mut().for_each(|v| *v = 1.0 - *v);
        let mut soft = depth(&cover, q, near);
        for y in q.y0..q.y1 {
            for (o, d) in soft.row_mut(y).iter_mut().zip(inside.row(y)) {
                *o = if *d > 0.0 { *d } else { -*o };
            }
        }
        let (mut dx, mut dy) = (Plane::new(n), Plane::new(n));
        blur(&mut soft, &mut dy, q, turn);
        // up the slope of the softened depth lies the inside
        for y in q.y0..q.y1 {
            let (d, u, w) = (soft.row(y), soft.row(y.saturating_sub(1)), soft.row((y + 1).min(n - 1)));
            let (dx, dy) = (dx.row_mut(y), dy.row_mut(y));
            let mut one = |x: usize, l: usize, r: usize| {
                dx[x] = d[r] - d[l] + 0.5 * (u[r] - u[l] + w[r] - w[l]);
                dy[x] = w[x] - u[x] + 0.5 * (w[l] - u[l] + w[r] - u[r]);
            };
            if q.x0 == 0 {
                one(0, 0, 1);
            }
            if q.x1 == n {
                one(n - 1, n - 2, n - 1);
            }
            let (x0, x1) = (q.x0.max(1), q.x1.min(n - 1));
            slope(&mut dx[x0..x1], &mut dy[x0..x1], [u, d, w].map(|v| &v[x0 - 1..x1 + 1]));
        }
        let up = Up::new(self.side, f);
        let mut rows: [Vec<f32>; 3] = std::array::from_fn(|_| vec![0.0; b.x1 - b.x0]);
        let most = self.side as f32 - 1.001;
        for y in b.y0..b.y1 {
            for (p, row) in [&inside, &dx, &dy].into_iter().zip(&mut rows) {
                up.row(p, y as f32, b.x0, row);
            }
            let (outline, joined) = (self.outline.row(y), joined.map(|p| p.row(y)));
            for x in b.x0..b.x1 {
                let [d, gx, gy] = [0, 1, 2].map(|i| rows[i][x - b.x0]);
                let v = (1.0 - d.max(0.0) * f as f32 / reach).max(0.0);
                if outline[x] <= 0.0 || v == 0.0 && joined.is_none() {
                    continue;
                }
                // at its border a pane covers a pixel of those below in part, but one of the ground wholly: the outline follows later
                let part = joined.map_or(1.0, |j| outline[x] / j[x].max(outline[x]));
                let by = strength * FAR * unit * (1.0 - (1.0 - v * v).sqrt()) / ((gx * gx + gy * gy).sqrt() + 1e-6);
                let (u, v) = ((x as f32 + gx * by).clamp(0.0, most), (y as f32 + gy * by).clamp(0.0, most));
                let (i, j) = (u as usize, v as usize);
                let (s, t) = (u - i as f32, v - j as f32);
                for (to, from) in self.behind.iter_mut().zip(&self.out) {
                    let (p, r) = (from.row(j), from.row(j + 1));
                    let (e, h) = (p[i] + s * (p[i + 1] - p[i]), r[i] + s * (r[i + 1] - r[i]));
                    let to = &mut to.row_mut(y)[x];
                    let v = e + t * (h - e);
                    *to = if part < 1.0 { *to + (v - *to) * part } else { v };
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::*;

    /// Red of row 512 of a pane of glass over a border at 512, dark on the left: 212 to 812 units, hardly there itself.
    fn row(lens: [f32; 2], opacity: f32) -> Vec<f32> {
        let mut icon = Icon::finished(Picture { width: 1, px: vec![] });
        icon.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [0.2, 0.2, 0.2, 1.0])] });
        let first = &mut icon.groups[0];
        first.edges = false;
        let l = &mut first.layers[0];
        (l.view, l.picture) = ([1024.0; 2], None);
        let mut paint = |d: &str| {
            let outline = Outline { d: d.into(), even_odd: false, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
            l.paths = vec![Path { outline, paint: Paint::Solid([0.5, 0.5, 0.5, 1.0]), opacity: 1.0, clips: vec![] }];
            l.clone()
        };
        let mut pane = paint("M452 212h400v600h-400z");
        paint("M512 0h512v1024h-512z");
        pane.glass = true;
        let mut second = icon.groups[0].clone();
        (second.layers, second.lens, second.opacity) = (vec![pane], lens, opacity);
        icon.groups.push(second);
        let px = draw(&icon, &[Size { points: 512, scale: 2, margin: true }]).unwrap().remove(0);
        px[4 * 1024 * 512..][..4096].chunks(4).map(|p| p[0] as f32).collect()
    }

    #[test]
    fn in_corners_the_direction_turns_as_on_a_real_mac() {
        // an L: 212 to 812 units, without its lower right quarter from (462, 462) on
        let size = Size { points: 512, scale: 2, margin: true };
        let mut c = crate::paint::Canvas::new(824, crate::paint::Lines::of(&size), crate::frame::Rim::of(&size));
        let k = 824.0_f32 / 1024.0;
        let within = |i: usize, a: f32| ((100.0 + 812.0 * k).min(i as f32 + 1.0) - (100.0 + a * k).max(i as f32)).clamp(0.0, 1.0);
        for y in 0..1024 {
            for x in 0..1024 {
                c.outline.row_mut(y)[x] = within(x, 212.0) * within(y, 212.0) - within(x, 462.0) * within(y, 462.0);
                (c.out[0].row_mut(y)[x], c.out[1].row_mut(y)[x]) = (x as f32, y as f32);
            }
        }
        for p in &mut c.behind {
            *p = crate::plane::Plane::new(1024);
        }
        c.bend([0.3, 0.5], crate::plane::Area { x0: 270, y0: 270, x1: 754, y1: 754 }, None);
        // pixel, and how far a real Mac looks from there, in units: on the diagonals, beside them, at a side, at the inner corner
        let mac = [
            ([290, 290], [57.7, 57.7]),
            ([738, 285], [-67.5, 67.5]),
            ([729, 289], [-18.7, 81.7]),
            ([290, 735], [42.6, -74.6]),
            ([293, 301], [74.2, 6.1]),
            ([281, 502], [109.4, 0.3]),
            ([446, 463], [-61.4, -22.3]),
        ];
        for ([x, y], want) in mac {
            let got = [(c.behind[0].row(y)[x] - x as f32) / k, (c.behind[1].row(y)[x] - y as f32) / k];
            assert!((got[0] - want[0]).hypot(got[1] - want[1]) < 4.0, "at {x}, {y}: {got:?}, a real Mac {want:?}");
        }
    }

    #[test]
    fn overlapping_glass_bends_by_element_as_on_a_real_mac() {
        // two panes over a ramp to the right: 212 to 612 by 312 to 712 units, and 412 to 812 by 212 to 812
        let panes = ["M212 312h400v400h-400z", "M412 212h400v600h-400z"];
        let picture = |order: [usize; 2], by_element, lens| {
            let mut icon = Icon::finished(Picture { width: 1, px: vec![] });
            icon.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [0.2, 0.2, 0.2, 1.0])] });
            let first = &mut icon.groups[0];
            (first.edges, first.by_element) = (false, by_element);
            let l = &mut first.layers[0];
            (l.view, l.picture) = ([1024.0; 2], None);
            let mut paint = |d: &str, paint| {
                let outline = Outline { d: d.into(), even_odd: false, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
                l.paths = vec![Path { outline, paint, opacity: 1.0, clips: vec![] }];
                l.clone()
            };
            let glass = order.map(|i| Layer { glass: true, opacity: 0.02, ..paint(panes[i], Paint::Solid([0.5, 0.5, 0.5, 1.0])) });
            let stops = vec![(0.0, [0.1, 0.1, 0.1, 1.0]), (1.0, [0.85, 0.85, 0.85, 1.0])];
            let ramp = Gradient { from: [0.0, 0.0], to: [1024.0, 0.0], stops };
            paint("M0 0h1024v1024h-1024z", Paint::Gradient(ramp));
            let mut second = icon.groups[0].clone();
            (second.layers, second.lens) = (glass.to_vec(), lens);
            icon.groups.push(second);
            draw(&icon, &[Size { points: 512, scale: 2, margin: true }]).unwrap().remove(0)
        };
        // pixel, and how far to the right a real Mac looks from there, in units: the second pane above, the first one, both as one
        let mac = [
            ([446, 512], [95.7, -0.6, -0.6]),
            ([462, 512], [58.4, 0.0, 0.0]),
            ([550, 550], [-0.3, -41.0, -0.3]),
            ([574, 512], [0.0, -87.0, 0.0]),
            ([582, 582], [-1.2, -112.6, -1.2]),
        ];
        for (i, (order, by_element)) in [([0, 1], true), ([1, 0], true), ([1, 0], false)].into_iter().enumerate() {
            let [flat, bent] = [[0.0; 2], [0.3, 0.5]].map(|lens| picture(order, by_element, lens));
            for ([x, y], want) in mac {
                let at = |p: &[u8], x: usize| p[4 * (1024 * y + x)] as f32;
                // the ramp's own steepness tells the place
                let steep = (at(&flat, 600) - at(&flat, 420)) / 180.0;
                let got = (at(&bent, x) - at(&flat, x)) / steep / 0.8047;
                assert!((got - want[i]).abs() < 8.0, "case {i} at {x}, {y}: {got}, a real Mac {}", want[i]);
            }
        }
    }

    #[test]
    fn glass_looks_inwards_by_its_strength_and_outwards_below_zero() {
        // where the border shows, in units
        let border = |r: &[f32]| {
            let half = (r[480] + r[600]) / 2.0;
            let x = (466..620).find(|&x| r[x] > half).unwrap();
            (x as f32 - 100.0) / 0.8047
        };
        assert!((border(&row([0.0, 0.5], 0.02)) - 512.0).abs() < 1.5);
        // a real Mac's shifts at a height of 0.5, strength 1: 128 at a depth of 53 units
        let r = row([0.2, 0.5], 0.02);
        assert!((r[466] - r[440]).abs() > 60.0, "the rim doesn't look inwards: {} beside {}", r[466], r[440]);
        let r = row([0.05, 0.5], 0.02);
        let x = border(&r);
        assert!((x - 505.5).abs() < 2.0, "strength 0.05: {x}");
        let x = border(&row([-0.05, 0.5], 0.02));
        assert!((x - 517.3).abs() < 2.0, "strength -0.05: {x}");
        // a thin bend is left at height 0
        assert!((border(&row([0.2, 0.0], 0.02)) - 512.0).abs() < 1.5);
    }
}
