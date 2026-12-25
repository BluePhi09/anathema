//! What every icon shares: the rounded square, its bright rim and the shadow under it.

use crate::plane::{blur, shrink, Area, Plane};
use crate::shape::{Pt, Shape};
use std::sync::OnceLock;

pub struct Frame {
    pub mask: Plane,
    /// Brightness to add.
    pub rim: Plane,
    pub shadow: Plane,
}

/// The frame for a canvas of 256, 512 or 1024 pixels, made once.
pub fn frame(side: usize) -> &'static Frame {
    static MADE: [OnceLock<Frame>; 3] = [const { OnceLock::new() }; 3];
    MADE[side.ilog2() as usize - 8].get_or_init(|| make(side))
}

/// The continuous corner curve of iOS 7 as published, its radius fitted to macOS' mask.
fn square(k: f32) -> Shape {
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
            let x = if corner < 2 { 924.0 - x } else { 100.0 + x };
            let y = if corner == 0 || corner == 3 { 100.0 + y } else { 924.0 - y };
            Pt { x: x as f32 * k, y: y as f32 * k }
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

fn make(side: usize) -> Frame {
    let k = side as f32 / 1024.0;
    let mut mask = Plane::new(side);
    let mut s = square(k);
    s.finish(side);
    let (mut row, mut hits) = (vec![0.0; side + 2], vec![]);
    for y in 0..side {
        if let Some((a, b)) = s.cover(y, side, &mut row, &mut hits) {
            mask.row_mut(y)[a..b].copy_from_slice(&row[a..b]);
        }
    }

    let mut shadow = Plane::new(side);
    let down = (8.0 * k).round() as usize;
    for y in down..side {
        shadow.row_mut(y).copy_from_slice(mask.row(y - down));
    }
    blur(&mut shadow, &mut Plane::new(side), Area::all(side), 16.7 * k);
    shadow.all_mut().iter_mut().for_each(|v| *v *= 0.25);
    Frame { mask, rim: rim(side), shadow }
}

/// By depth below the outline and the outline's direction. Always made at 1024, because it has a step at a depth of 8 units.
fn rim(side: usize) -> Plane {
    const N: usize = 1024;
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
    for e in &square(1.0).edges {
        near(Pt { x: e.x0, y: e.y0 }, Pt { x: e.x0 + (e.y1 - e.y0) * e.dx, y: e.y1 });
    }
    // level lines aren't among the edges
    for y in [100.0, 924.0] {
        near(Pt { x: 427.0, y }, Pt { x: 597.0, y });
    }
    for y in 0..N {
        let top = y < N / 2;
        for (d, &t) in dist.row_mut(y).iter_mut().zip(angle.row(y)) {
            if *d > 1e8 {
                *d = 0.0;
                continue;
            }
            let depth = d.sqrt();
            let w = 0.72 * (1.0 - t / 90.0) + 0.28 * (-t / 4.0).exp();
            *d = if depth < 8.0 {
                178.0 * (-depth / 5.7).exp() * w * if top { 1.0 } else { 0.7 } - 20.0 * (-depth / 6.0).exp() * (-(90.0 - t) / 1.5).exp()
            } else {
                84.0 * (-depth / 7.5).exp() * w * if top { 1.0 } else { 0.52 }
            } / 255.0;
        }
    }
    let mut out = Plane::default();
    shrink(&dist, &mut out, N / side, Area::all(N));
    out
}
