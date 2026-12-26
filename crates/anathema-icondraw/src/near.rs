//! How far each pixel lies from the edge of the glass, and which way that edge runs, for the edge lines of clear and tinted icons.
//! Their light reaches far inside. A blur of the outline, as for the other looks, no longer tells the depth there, least of all in
//! thin bars.

use super::{look, Canvas};
use crate::plane::Area;
use crate::{Error, Group};

/// The lines and shadows of clear icons lie on top of the last step. What they do there is a straight line in the canvas' values too.
#[derive(Clone, Copy)]
pub(crate) struct Clear {
    /// How strong the bright lines are, and the dark ones.
    pub strong: [f32; 2],
    /// The canvas' value for the white that light leads to.
    pub most: f32,
    /// How much of a shadow counts as dark, which takes from black as well.
    pub shade: f32,
    /// What a dark line takes from the canvas' lightness at once, instead of at the end.
    pub now: f32,
    /// What counts as white where groups are blended.
    pub white: f32,
}

/// How far, in the picture's pixels, an element's surroundings go in which nothing below it is lit.
const AROUND: f32 = 1.9;

/// How a picture's edge lines are drawn in clear icons. Lengths in the picture's pixels, from tilted squares in a real Mac's.
struct Lines {
    /// Where the bright line ends, in the middle of the way it takes to fade.
    core: f32,
    fade: f32,
    /// How far the weaker light reaches.
    wide: f32,
    /// How wide the dark line outside is.
    outside: f32,
    strong: f32,
}

impl Lines {
    /// `across`: how many pixels wide the picture is, with its margin. `weak`: for the smallest icons.
    fn of(across: f32, weak: bool) -> Self {
        // for pictures of 128 pixels or less, 256, 512, 1024
        const WIDTHS: [[f32; 4]; 4] = [[1.07, 1.0, 3.35, 1.05], [1.35, 1.0, 4.1, 1.3], [1.55, 1.0, 5.8, 1.55], [1.95, 3.9, 11.7, 3.1]];
        let at = (across.log2() - 7.0).clamp(0.0, 3.0);
        let i = (at as usize).min(2);
        let [core, fade, wide, outside] = std::array::from_fn(|j| WIDTHS[i][j] + (WIDTHS[i + 1][j] - WIDTHS[i][j]) * (at - i as f32));
        Lines { core, fade, wide, outside, strong: if weak { 0.48 } else { 1.0 } }
    }
}

/// A piece of the edge: where it is, and the way inside.
#[derive(Clone, Copy)]
struct Piece {
    at: [f32; 2],
    way: [f32; 2],
}

const NONE: u32 = u32::MAX;

/// The nearest piece of the edge for each pixel of an area.
struct Near {
    w: usize,
    pieces: Vec<Piece>,
    nearest: Vec<u32>,
}

impl Near {
    /// `outline`: how much of each pixel is covered, `w` pixels a row.
    fn new(w: usize, outline: &[f32]) -> Self {
        let h = outline.len() / w;
        let (mut pieces, mut nearest) = (vec![], vec![NONE; w * h]);
        for y in 1..h.saturating_sub(1) {
            for x in 1..w - 1 {
                let i = y * w + x;
                let c = outline[i];
                // the edge goes through this pixel, or right between it and the next one
                let meets = |o: f32| c >= 0.98 && o <= 0.02 || c <= 0.02 && o >= 0.98;
                if !(c > 0.02 && c < 0.98 || meets(outline[i - 1]) || meets(outline[i + 1]) || meets(outline[i - w]) || meets(outline[i + w])) {
                    continue;
                }
                let v = |dx: isize, dy: isize| outline[(i as isize + dx + dy * w as isize) as usize].clamp(0.0, 1.0);
                let gx = v(1, -1) - v(-1, -1) + 2.0 * (v(1, 0) - v(-1, 0)) + v(1, 1) - v(-1, 1);
                let gy = v(-1, 1) - v(-1, -1) + 2.0 * (v(0, 1) - v(0, -1)) + v(1, 1) - v(1, -1);
                let l = (gx * gx + gy * gy).sqrt();
                if l < 0.5 {
                    continue;
                }
                let way = [gx / l, gy / l];
                // so far inside is the middle of a pixel that is covered so much
                let deep = (c.clamp(0.0, 1.0) - 0.5) * way[0].abs().max(way[1].abs());
                nearest[i] = pieces.len() as u32;
                pieces.push(Piece { at: [x as f32 - way[0] * deep, y as f32 - way[1] * deep], way });
            }
        }
        let mut near = Near { w, pieces, nearest };
        if !near.pieces.is_empty() {
            for y in 0..h {
                near.pass(y, y.checked_sub(1));
            }
            for y in (0..h).rev() {
                near.pass(y, Some(y + 1).filter(|&y| y < h));
            }
        }
        near
    }

    fn far(&self, x: usize, y: usize, piece: u32) -> f32 {
        let Some(p) = self.pieces.get(piece as usize) else { return f32::MAX };
        let (dx, dy) = (x as f32 - p.at[0], y as f32 - p.at[1]);
        dx * dx + dy * dy
    }

    /// Hands the pieces on from the row before, and along the row both ways.
    fn pass(&mut self, y: usize, before: Option<usize>) {
        let w = self.w;
        let take = |s: &mut Self, x: usize, best: &mut (u32, f32), from: usize| {
            let piece = s.nearest[from];
            if piece != best.0 {
                let far = s.far(x, y, piece);
                if far < best.1 {
                    *best = (piece, far);
                }
            }
        };
        for x in 0..w {
            let i = y * w + x;
            let mut best = (self.nearest[i], self.far(x, y, self.nearest[i]));
            if let Some(b) = before {
                for from in (b * w + x.max(1) - 1)..=(b * w + (x + 1).min(w - 1)) {
                    take(self, x, &mut best, from);
                }
            }
            if x > 0 {
                take(self, x, &mut best, i - 1);
            }
            self.nearest[i] = best.0;
        }
        for x in (0..w - 1).rev() {
            let i = y * w + x;
            let mut best = (self.nearest[i], self.far(x, y, self.nearest[i]));
            take(self, x, &mut best, i + 1);
            self.nearest[i] = best.0;
        }
    }

    /// How far a pixel is from the edge, and how much that is turned from level (0) to upright (1); below 0 if it is a lower edge.
    fn at(&self, x: usize, y: usize) -> Option<[f32; 2]> {
        let p = self.pieces.get(self.nearest[y * self.w + x] as usize)?;
        let (dx, dy) = (x as f32 - p.at[0], y as f32 - p.at[1]);
        let deep = dx * p.way[0] + dy * p.way[1];
        // the pieces are up to a pixel and a half apart
        let beside = ((dx * p.way[1] - dy * p.way[0]).abs() - 0.7).max(0.0);
        let turned = p.way[0].abs().atan2(p.way[1].abs()) / std::f32::consts::FRAC_PI_2;
        Some([(deep * deep + beside * beside).sqrt(), turned.copysign(p.way[1])])
    }
}

impl Canvas {
    /// The edge lines of clear icons: light from above and below, inside, and a dark line at the sides, outside or inside. From a
    /// real Mac's pictures of circles and bars of many greys, on many grounds. Like the other looks' they are drawn by the
    /// finished picture's pixels: a pixel is lit as a whole, however little of it is glass. `taken`: as for `edges`.
    pub(super) fn clear_edges(&mut self, g: &Group, b: Area, clear: Clear, mut taken: Option<&mut Vec<bool>>) -> Result<(), Error> {
        let (start, fine) = (self.start, self.fine);
        let (n, k) = (self.wide / fine, self.k / fine as f32);
        let near = |v: usize| v.saturating_sub(start) / fine;
        let far = |v: usize| v.saturating_sub(start).div_ceil(fine).min(n);
        let b = Area { x0: near(b.x0), y0: near(b.y0), x1: far(b.x1), y1: far(b.y1) };
        if b.is_empty() {
            return Ok(());
        }
        let lines = Lines::of(k * 1024.0, self.lines.strong[0] < 0.5);
        let reach = lines.wide.max(lines.core + lines.fade).max(lines.outside) + 1.0;
        let e = b.grow(lines.outside.ceil() as usize + 2, n);
        let (columns, rows) = (e.x1 - e.x0, e.y1 - e.y0);
        let room = self.budget.in_use();
        // one more on each side, so that all have neighbours
        self.budget.take((columns + 2) * (rows + 2) * 28)?;
        self.budget.work(columns * rows * (100 + 40 * fine * fine))?;
        let mut shape = vec![0.0; columns * rows];
        let share = 1.0 / (fine * fine) as f32;
        for y in b.y0..b.y1 {
            let to = &mut shape[(y - e.y0) * columns..][b.x0 - e.x0..b.x1 - e.x0];
            for j in 0..fine {
                let from = &self.outline.row(start + y * fine + j)[start + b.x0 * fine..start + b.x1 * fine];
                to.iter_mut().zip(from.chunks_exact(fine)).for_each(|(o, a)| *o += a.iter().sum::<f32>() * share);
            }
        }
        // what ends at the square's own edge has no line there, only the square's rim: it goes on outside
        let w = columns + 2;
        let at = |i: usize, n: usize| i.clamp(1, n) - 1;
        let outline: Vec<f32> = (0..w * (rows + 2))
            .map(|i| (i % w, i / w))
            .map(|(x, y)| {
                let beside = |i: usize, from: usize, to: usize, n: usize| i == 0 && from > 0 || i == n + 1 && to < self.wide / fine;
                if beside(x, e.x0, e.x1, columns) || beside(y, e.y0, e.y1, rows) {
                    0.0
                } else {
                    shape[at(y, rows) * columns + at(x, columns)]
                }
            })
            .collect();
        let near = Near::new(w, &outline);
        let bright = lines.strong * g.opacity * clear.strong[0];
        let [_, inside, outside] = self.lines.strong.map(|s| s * g.opacity * clear.strong[1]);
        let (inside, outside) = if g.dark_inside { (inside * look::CLEAR_DARK[0], 0.0) } else { (0.0, outside * look::CLEAR_DARK[1]) };
        for y in e.y0..e.y1 {
            for x in e.x0..e.x1 {
                let cover = shape[(y - e.y0) * columns + x - e.x0].clamp(0.0, 1.0);
                let edge = near.at(x - e.x0 + 1, y - e.y0 + 1);
                if let Some(taken) = &mut taken {
                    let own = cover >= 0.5 || edge.is_some_and(|[far, _]| far < AROUND);
                    let was = taken[y * n + x];
                    taken[y * n + x] = was || own;
                    if was {
                        continue;
                    }
                }
                let Some([far, t]) = edge.filter(|e| e[0] <= reach) else { continue };
                // the middle of the part of the pixel that lies on that side
                let deep = if cover > 0.5 { far } else { -far };
                let (within, beyond) = (deep.max(0.5 * deep + 0.25).max(0.0), (-deep).max(0.25 - 0.5 * deep).max(0.0));
                let core = ((lines.core - within) / lines.fade + 0.5).clamp(0.0, 1.0);
                // from below comes less light, and what reaches far is the same from both
                let (upper, t) = (t.is_sign_positive(), t.abs());
                let low = (1.0 - 1.5 * t).max(0.0);
                let lit = if upper { (1.0 - t) * (1.0 + 0.2 * t) } else { low * (1.55 - 0.55 * low) };
                let light = look::CLEAR_LIGHT[0] * lit * core + look::CLEAR_LIGHT[1] * low * (1.0 - within / lines.wide).max(0.0);
                let light = light * bright * cover;
                let light = (light - 0.13 * light * light * light).clamp(0.0, 1.0);
                let sin = (t * std::f32::consts::FRAC_PI_2).sin();
                let off = (lines.outside - beyond + 0.5).clamp(0.0, 1.0);
                let dark = inside * t * t * core * core * cover + outside * 0.5 * (sin * sin + t * t) * off * (1.0 - cover);
                let [lightness, undimmed, _] = &mut self.out;
                for j in 0..fine {
                    let at = start + x * fine..start + (x + 1) * fine;
                    let undimmed = &mut undimmed.row_mut(start + y * fine + j)[at.clone()];
                    for (l, o) in lightness.row_mut(start + y * fine + j)[at].iter_mut().zip(undimmed) {
                        // dark lines of several groups at one place are no darker than one of them
                        let less = (*o - 1.0 + dark).max(0.0);
                        *l += light * (clear.most - *l) - less * clear.now;
                        *o -= less;
                    }
                }
            }
        }
        self.budget.back_to(room);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_edge() {
        // a slanted edge: everything right of a line through the middle
        for deg in [0.0f32, 20.0, 45.0, 70.0, 90.0] {
            let (sin, cos) = deg.to_radians().sin_cos();
            let deep = |x: f32, y: f32| (x - 20.0) * sin + (y - 20.0) * cos;
            let part = |x: usize, y: usize| {
                let n = (0..64).filter(|i| deep(x as f32 + (i % 8) as f32 / 8.0 - 0.4375, y as f32 + (i / 8) as f32 / 8.0 - 0.4375) > 0.0).count();
                n as f32 / 64.0
            };
            let near = Near::new(41, &(0..41 * 41).map(|i| part(i % 41, i / 41)).collect::<Vec<_>>());
            for (x, y) in [(20, 20), (23, 20), (20, 26), (15, 17), (28, 24)] {
                let [far, t] = near.at(x, y).unwrap();
                assert!((far - deep(x as f32, y as f32).abs()).abs() < 0.15, "{deg}: {far} at {x} {y}");
                // read off nine pixels
                assert!((t.abs() * 90.0 - deg).abs() < 5.0, "{deg}: {} at {x} {y}", t * 90.0);
            }
        }
        assert!(Near::new(9, &[1.0; 81]).at(4, 4).is_none());
    }
}
