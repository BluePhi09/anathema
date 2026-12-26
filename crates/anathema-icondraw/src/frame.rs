//! What every icon shares: the rounded square, its bright rim and the shadow under it.

use crate::paint::shares;
use crate::plane::{add, blur, Area, Plane};
use crate::shape::{Pt, Shape};
use crate::Size;
use std::sync::{Arc, Mutex, OnceLock};

pub struct Frame {
    pub mask: Plane,
    /// Brightness to add.
    pub rim: Plane,
}

/// What was made lately, to be used again.
type Made<K, T> = Mutex<Vec<(K, Arc<T>)>>;

fn again<K: Copy + PartialEq, T>(all: &Made<K, T>, key: K, make: impl FnOnce() -> T) -> Arc<T> {
    let made = || all.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, f)) = made().iter().find(|m| m.0 == key) {
        return f.clone();
    }
    let f = Arc::new(make());
    let mut all = made();
    if all.len() >= 16 {
        all.remove(0);
    }
    all.push((key, f.clone()));
    f
}

/// The frame for a canvas `side` pixels wide with a square of `wide`. The last few stay.
pub fn frame(side: usize, wide: usize) -> Arc<Frame> {
    static MADE: Made<(usize, usize), Frame> = Mutex::new(vec![]);
    again(&MADE, (side, wide), || make(side, wide))
}

/// What of the square's rim goes by the picture's size, from a real Mac's pictures of plain squares in 16 sizes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rim {
    /// How strong it is.
    pub strong: f32,
    /// How far the line along the outline reaches, in units.
    line: f32,
    /// Pixels between the picture's border and the square's.
    pub margin: usize,
}

impl Rim {
    pub fn of(s: &Size) -> Self {
        // by the pixels of a picture with a margin, straight lines in between
        const STRONG: [(f32, f32); 9] =
            [(16.0, 0.12), (18.0, 0.2), (24.0, 0.35), (32.0, 0.48), (36.0, 0.54), (48.0, 0.59), (64.0, 0.62), (128.0, 0.9), (512.0, 1.0)];
        let n = s.pixels() as f32 * if s.margin { 1.0 } else { 1024.0 / 824.0 };
        let strong = STRONG.windows(2).find(|w| n < w[1].0).map_or(1.0, |w| {
            let [(a, from), (b, to)] = [w[0], w[1]];
            from + (to - from) * ((n - a) / (b - a)).max(0.0)
        });
        // in pixels, as measured: it doesn't grow evenly
        let line = match (s.scale, s.points) {
            (1, ..=32) => 0.73,
            (1, 65..=256) => 1.0,
            (1, _) | (_, ..=32) => 1.26,
            (_, ..=64) => 1.0,
            (_, ..=256) => 2.0,
            _ => 2.73,
        };
        Rim { strong, line: line * 1024.0 / n, margin: (s.pixels() as usize).saturating_sub(s.square()) / 2 }
    }
}

/// How much of each pixel lies on the line along the outline.
pub fn line(side: usize, wide: usize, rim: Rim) -> Arc<Plane> {
    static MADE: Made<(usize, usize, f32), Plane> = Mutex::new(vec![]);
    again(&MADE, (side, wide, rim.line), || average(|depth| (rim.line + 0.5 - depth).clamp(0.0, 1.0), &fine()[1], side, wide as f32 / 824.0))
}

/// The rim of clear and tinted icons: how strong its light is, and what the line at the sides takes away. Above and below are
/// alike. Read off a real Mac's pictures of empty and of grey icons.
pub fn clear_rim(side: usize, wide: usize, dark_tint: bool) -> Arc<[Plane; 2]> {
    static MADE: Made<(usize, usize, bool), [Plane; 2]> = Mutex::new(vec![]);
    again(&MADE, (side, wide, dark_tint), || {
        let [angle, dist] = outline();
        let of: [fn(f32, f32) -> f32; 2] = if dark_tint { [tinted_light, tinted_dark] } else { [clear_light, clear_dark] };
        of.map(|of| {
            let mut fine = Plane::new(N);
            for y in 0..N {
                for ((o, &t), &d) in fine.row_mut(y).iter_mut().zip(angle.row(y)).zip(dist.row(y)) {
                    *o = if d > 1e4 { 0.0 } else { of(d, t) };
                }
            }
            average(|v| v, &fine, side, wide as f32 / 824.0)
        })
    })
}

/// `depth` in units, `angle` in degrees: 0 where the outline is level.
fn clear_light(depth: f32, angle: f32) -> f32 {
    // down to a depth of 8 a narrow part, in rows by depth (0.5, 2.5, 4.5, 6.5, 7.5), below that a wide one
    const ANGLES: [f32; 13] = [0.0, 3.0, 8.0, 15.0, 25.0, 35.0, 45.0, 55.0, 65.0, 75.0, 82.0, 87.0, 90.0];
    const NARROW: [[f32; 13]; 5] = [
        [56.0, 56.0, 54.0, 52.0, 50.0, 43.0, 34.0, 28.0, 23.0, 19.0, 13.0, 6.0, 0.0],
        [56.0, 56.0, 54.0, 50.0, 43.0, 36.0, 28.0, 23.0, 19.0, 16.0, 11.0, 6.0, 0.0],
        [56.0, 54.0, 46.0, 38.0, 32.0, 27.0, 21.0, 18.0, 14.0, 12.0, 9.0, 5.0, 0.0],
        [53.0, 41.0, 34.0, 29.0, 25.0, 20.0, 15.0, 14.0, 12.0, 11.0, 9.0, 7.0, 0.0],
        [45.0, 34.0, 28.0, 24.0, 20.0, 15.0, 12.0, 11.0, 10.0, 9.0, 8.0, 7.0, 4.0],
    ];
    const WIDE: [f32; 13] = [22.0, 15.0, 12.0, 9.0, 6.0, 3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    const DOWN: [f32; 14] = [22.0, 20.4, 19.0, 17.8, 16.0, 14.0, 12.0, 10.5, 8.9, 7.2, 5.6, 3.7, 1.5, 0.0];
    let i = ANGLES[1..12].iter().filter(|a| **a <= angle).count();
    let t = ((angle - ANGLES[i]) / (ANGLES[i + 1] - ANGLES[i])).clamp(0.0, 1.0);
    let at = |row: &[f32; 13]| row[i] + (row[i + 1] - row[i]) * t;
    let light = if depth < 8.0 {
        // where the outline is slanted, the depths were counted from the first pixel that is wholly inside
        let depth = depth - (2.0 * angle).to_radians().sin();
        let d = if depth < 6.5 { ((depth - 0.5) / 2.0).max(0.0) } else { (depth - 3.5).min(4.0) };
        let j = (d as usize).min(3);
        let (a, b) = (at(&NARROW[j]), at(&NARROW[j + 1]));
        a + (b - a) * (d - j as f32)
    } else {
        let d = ((depth - 8.5) / 2.0).clamp(0.0, 13.0);
        let j = (d as usize).min(12);
        at(&WIDE) * (DOWN[j] + (DOWN[j + 1] - DOWN[j]) * (d - j as f32)) / DOWN[0]
    };
    light / 56.0
}

fn clear_dark(depth: f32, angle: f32) -> f32 {
    if depth < 7.0 {
        (0.358 - 0.0375 * depth) * angle / 90.0
    } else {
        0.0
    }
}

/// Of dark tinted icons, as lightness: there the light isn't cut off where the outline is level or nearly so. Read off a real Mac's
/// picture of an empty icon.
fn tinted_light(depth: f32, angle: f32) -> f32 {
    const MORE: [(f32, f32); 10] =
        [(0.0, 0.32), (2.0, 0.23), (4.0, 0.18), (6.0, 0.15), (9.0, 0.12), (12.0, 0.1), (16.0, 0.07), (20.0, 0.04), (25.0, 0.02), (30.0, 0.0)];
    let more = MORE.windows(2).find(|w| angle < w[1].0).map_or(0.0, |w| {
        let [(a, from), (b, to)] = [w[0], w[1]];
        from + (to - from) * (angle - a) / (b - a)
    });
    0.476 * clear_light(depth, angle) + (more - 0.06 * (depth - 0.5)).max(0.0)
}

fn tinted_dark(depth: f32, angle: f32) -> f32 {
    0.21 * clear_dark(depth, angle) * (angle - 89.0).clamp(0.0, 1.0)
}

/// The shadow the square throws into the margin: blur (sigma) and way down, in 1024ths of the picture, and strength. Small
/// pictures have a wider and stronger one. Read off a real Mac's pictures; one of 64 pixels is the same there for 32 points and
/// for 64, one of 128 for 64 and for 128.
#[derive(Clone, Copy, PartialEq)]
pub struct Under([f32; 3]);

impl Under {
    pub fn of(size: &Size) -> Self {
        Under(match (size.points, size.pixels()) {
            (..=28, _) => [42.0, 21.0, 0.35],
            (..=32, _) | (_, ..=64) => [32.0, 20.3, 0.25],
            (..=256, _) => [18.8, 12.2, 0.25],
            _ => [14.85, 8.14, 0.25],
        })
    }
}

/// How opaque the finished picture is: the square and its shadow. `unit`: pixels of the canvas for a 1024th of the picture.
pub fn alpha(side: usize, wide: usize, under: Under, unit: f32) -> Arc<Plane> {
    static MADE: Made<(usize, usize, Under, f32), Plane> = Mutex::new(vec![]);
    again(&MADE, (side, wide, under, unit), || {
        let f = frame(side, wide);
        let [sigma, down, strength] = under.0;
        let mut all = Plane::new(side);
        let down = (down * unit).round() as usize;
        for y in down..side {
            all.row_mut(y).copy_from_slice(f.mask.row(y - down));
        }
        blur(&mut all, &mut Plane::new(side), Area::all(side), sigma * unit);
        for y in 0..side {
            for (s, m) in all.row_mut(y).iter_mut().zip(f.mask.row(y)) {
                *s = m + strength * *s * (1.0 - m);
            }
        }
        all
    })
}

/// The continuous corner curve of iOS 7 as published, its radius fitted to macOS' mask.
fn square(k: f32, start: f32) -> Shape {
    const R: f64 = 214.3;
    const CORNER: [[f64; 2]; 10] = [
        [1.528665, 0.0],
        [1.08849296, 0.0],
        [0.86840694, 0.0],
        [0.63149379, 0.07491139],
        [0.37282383, 0.16905956],
        [0.16905956, 0.37282383],
        [0.07491139, 0.63149379],
        [0.0, 0.86840694],
        [0.0, 1.08849296],
        [0.0, 1.52866498],
    ];
    let mut s = Shape::new();
    let mut ends: Option<(Pt, Pt)> = None;
    for corner in 0..4 {
        let p: [Pt; 10] = std::array::from_fn(|i| {
            let [x, y] = CORNER[if corner % 2 == 1 { 9 - i } else { i }].map(|v| v * R);
            let x = if corner < 2 { 824.0 - x } else { x };
            let y = if corner == 0 || corner == 3 { y } else { 824.0 - y };
            Pt { x: x as f32 * k + start, y: y as f32 * k + start }
        });
        if let Some((_, last)) = ends {
            s.line(last, p[0]);
        }
        for c in p.windows(4).step_by(3) {
            s.cubic(c[0], c[1], c[2], c[3]);
        }
        ends = Some((ends.map_or(p[0], |e| e.0), p[9]));
    }
    if let Some((first, last)) = ends {
        s.line(last, first);
    }
    s
}

fn make(side: usize, wide: usize) -> Frame {
    let k = wide as f32 / 824.0;
    let mut mask = Plane::new(side);
    let mut s = square(k, ((side - wide) / 2) as f32);
    s.finish(side);
    let (mut row, mut hits) = (vec![0.0; side + 2], vec![]);
    for y in 0..side {
        if let Some((a, b)) = s.cover(y, side, &mut row, &mut hits) {
            mask.row_mut(y)[a..b].copy_from_slice(&row[a..b]);
        }
    }
    Frame { mask, rim: average(|v| v, &fine()[0], side, k) }
}

/// Averages of what `of` makes of a fine plane.
fn average(of: impl Fn(f32) -> f32, fine: &Plane, side: usize, k: f32) -> Plane {
    let shares = shares(side, (N as f32 - side as f32 / k) / 2.0, 1.0 / k, N);
    let (mut out, mut row, mut one) = (Plane::new(side), vec![0.0; N], vec![0.0; N]);
    for (y, (first, w)) in shares.iter().enumerate() {
        row.fill(0.0);
        for (j, &w) in w.iter().enumerate() {
            one.iter_mut().zip(fine.row(first + j)).for_each(|(o, &v)| *o = of(v));
            add(&mut row, &one, w);
        }
        for (o, (first, w)) in out.row_mut(y).iter_mut().zip(&shares) {
            *o = row[*first..].iter().zip(w).map(|(a, w)| a * w).sum();
        }
    }
    out
}

const N: usize = 1024;

/// The rim by depth below the outline and the outline's direction, and that depth. Made at 1024, because the rim has a step at
/// a depth of 8 units.
fn fine() -> &'static [Plane; 2] {
    static FINE: OnceLock<[Plane; 2]> = OnceLock::new();
    FINE.get_or_init(fine_rim)
}

/// For each place at 1024 the angle in degrees of the nearest piece of the square's outline, and how far away that is.
fn outline() -> &'static [Plane; 2] {
    static OUTLINE: OnceLock<[Plane; 2]> = OnceLock::new();
    OUTLINE.get_or_init(find_outline)
}

fn find_outline() -> [Plane; 2] {
    const REACH: f32 = 45.0;
    // the square of the distance to the nearest line, and that line's angle in degrees
    let (mut dist, mut angle) = (Plane::new(N), Plane::new(N));
    dist.all_mut().fill(1e9);
    let mut near = |a: Pt, b: Pt| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l = dx * dx + dy * dy;
        let clip = |v: f32| v.clamp(0.0, N as f32) as usize;
        let (x0, x1) = (clip(a.x.min(b.x) - REACH), clip(a.x.max(b.x) + REACH));
        let deg = dy.abs().atan2(dx.abs()).to_degrees();
        for y in clip(a.y.min(b.y) - REACH)..clip(a.y.max(b.y) + REACH) {
            let (d, g) = (&mut dist.row_mut(y)[x0..x1], &mut angle.row_mut(y)[x0..x1]);
            for (i, (d, g)) in d.iter_mut().zip(g).enumerate() {
                let (px, py) = ((x0 + i) as f32 + 0.5 - a.x, y as f32 + 0.5 - a.y);
                let t = ((px * dx + py * dy) / l).clamp(0.0, 1.0);
                let (ex, ey) = (px - t * dx, py - t * dy);
                let e = ex * ex + ey * ey;
                if e < *d {
                    (*d, *g) = (e, deg);
                }
            }
        }
    };
    for e in &square(1.0, 100.0).edges {
        near(Pt { x: e.x0, y: e.y0 }, Pt { x: e.x0 + (e.y1 - e.y0) * e.dx, y: e.y1 });
    }
    // level lines aren't among the edges
    for y in [100.0, 924.0] {
        near(Pt { x: 427.0, y }, Pt { x: 597.0, y });
    }
    dist.all_mut().iter_mut().for_each(|d| *d = d.sqrt());
    [angle, dist]
}

fn fine_rim() -> [Plane; 2] {
    let [mut rim, dist] = outline().clone();
    for y in 0..N {
        let top = y < N / 2;
        for (&depth, d) in dist.row(y).iter().zip(rim.row_mut(y)) {
            if depth > 1e4 {
                *d = 0.0;
                continue;
            }
            let t = *d;
            let w = 0.72 * (1.0 - t / 90.0) + 0.28 * (-t / 4.0).exp();
            *d = if depth < 8.0 {
                178.0 * (-depth / 5.7).exp() * w * if top { 1.0 } else { 0.7 } - 20.0 * (-depth / 6.0).exp() * (-(90.0 - t) / 1.5).exp()
            } else {
                84.0 * (-depth / 7.5).exp() * w * if top { 1.0 } else { 0.52 }
            } / 255.0;
        }
    }
    [rim, dist]
}

#[cfg(test)]
mod tests {
    use crate::{draw, Icon, Picture, Size};

    /// The alpha macOS 27.3 has right below, beside and above the middle of the square.
    #[test]
    fn the_shadow_in_the_margin() {
        let real: [(u32, u32, [i32; 3], [i32; 2]); 7] = [
            (16, 2, [49, 25, 0], [32, 18]),
            (32, 1, [35, 14, 3], [19, 10]),
            (32, 2, [41, 29, 18], [26, 12]),
            (128, 1, [42, 32, 22], [27, 14]),
            (128, 2, [45, 40, 35], [29, 15]),
            (256, 2, [46, 44, 41], [30, 16]),
            (512, 1, [43, 40, 37], [30, 18]),
        ];
        let icon = Icon::finished(Picture { width: 1, px: vec![[1.0; 4]] });
        for (points, scale, low, [left, top]) in real {
            let size = Size { points, scale, margin: true };
            let (n, from) = (size.pixels() as usize, (size.pixels() as usize - size.square()) / 2);
            let px = &draw(&icon, &[size]).unwrap()[0];
            let at = |x: usize, y: usize| if y < n { px[4 * (y * n + x) + 3] as i32 } else { 0 };
            let ours = [at(n / 2, n - from), at(n / 2, n - from + 1), at(n / 2, n - from + 2), at(from - 1, n / 2), at(n / 2, from - 1)];
            let real = [low[0], low[1], low[2], left, top];
            assert!(ours.iter().zip(real).all(|(a, b)| (a - b).abs() <= 2), "{points}@{scale}: {ours:?} for {real:?}");
        }
    }
}
