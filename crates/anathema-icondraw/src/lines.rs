//! The lines along the edges of glass: a bright one inside the upper and the lower edges, fading out inwards, and a dark one at the
//! sides, inside or outside. How strong they are depends on the distance to the nearest edge and on its direction, not on what
//! else is around: a thin bar has the same lines as a wide one. macOS draws them pixel by pixel of the finished picture, so that
//! is done here too, also where the canvas is finer. All numbers are from a real Mac's pictures of test icons.

use super::{look, Canvas};
use crate::cost::Budget;
use crate::plane::{wide, Area};
use crate::{Error, Group, Size};

/// How a picture's edge lines are drawn. macOS never lets them get much thinner than a pixel, and draws them weaker in small
/// icons. Lengths are in the picture's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lines {
    /// How far the bright line and the dark one inside go, and how far the dark one outside.
    pub inside: f32,
    pub outside: f32,
    /// How far the light goes that fades out behind the bright line.
    pub glow: f32,
    /// How much of a pixel the bright and the dark line take for one step of their courses.
    pub step: [f32; 2],
    /// Strength of the bright line, the dark one inside and the dark one outside.
    pub strong: [f32; 3],
    /// Large pictures of two pixels a point: the lines set in more gently, and an element keeps those below it farther away.
    pub large: bool,
}

impl Lines {
    pub fn of(s: &Size) -> Self {
        // macOS takes these from the picture of half the size for two pixels a point
        let (points, scale) = if s.scale == 1 && (33..=64).contains(&s.points) { (s.points / 2, 2) } else { (s.points, s.scale) };
        let n = if s.margin { s.pixels() as f32 } else { s.pixels() as f32 * 1024.0 / 824.0 };
        let small = points <= 32;
        let strong = match points {
            ..=28 => [0.33, 0.2, 0.235],
            ..=32 => [0.9, 0.2, 0.235],
            _ => [1.0; 3],
        };
        let large = scale >= 2 && points >= 256;
        let [inside, outside, glow] = if large {
            [1.62 + n / 580.0, 1.5 + n / 625.0, 6.2 + n / 175.0]
        } else {
            [if small { 0.99 } else { 1.15 } + n / 820.0, 0.75 + n / 640.0, (3.1 + n / 175.0).max(if small { 3.9 } else { 0.0 })]
        };
        let step = if large { [1.0, 1.0] } else { [1.0, 0.5] };
        Lines { inside, outside, glow, step, strong, large }
    }

    /// How far around an edge something can be drawn.
    pub fn reach(&self) -> f32 {
        self.glow.max(self.inside).max(self.outside) + 1.0
    }
}

/// Brightness, of 255, that the bright line adds in depths of 0, 1/4, 1/2 .. pixels at the top of a shape, and the dark one takes
/// at its sides from a grey of 125. Without what the glow has in it.
const BRIGHT: [f32; 17] = [84.0, 77.5, 68.8, 61.5, 52.4, 45.8, 42.2, 39.0, 33.9, 29.3, 25.7, 23.0, 20.0, 17.0, 14.0, 11.0, 8.0];
const DARK: [f32; 17] = [49.0, 45.0, 38.5, 32.0, 26.0, 21.0, 18.0, 15.5, 12.5, 9.8, 8.0, 7.3, 6.0, 5.0, 4.0, 3.0, 2.0];
const GLOW: f32 = 13.0;

/// The lines' strength by direction, from level to upright in steps of 6 degrees: bright at upper edges, bright at lower ones, the
/// glow, dark inside, dark outside.
const LEVEL: [[f32; 16]; 5] = [
    [1.0, 0.99, 0.91, 0.823, 0.735, 0.663, 0.59, 0.512, 0.443, 0.374, 0.305, 0.244, 0.188, 0.127, 0.064, 0.0],
    [1.0, 0.99, 0.898, 0.795, 0.68, 0.583, 0.469, 0.366, 0.245, 0.128, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    [1.0, 0.955, 0.885, 0.78, 0.672, 0.54, 0.43, 0.32, 0.2, 0.12, 0.02, 0.0, 0.0, 0.0, 0.0, 0.0],
    [0.0, 0.06, 0.118, 0.182, 0.265, 0.353, 0.406, 0.506, 0.607, 0.686, 0.78, 0.812, 0.894, 0.955, 1.0, 1.0],
    [0.0, 0.026, 0.06, 0.1, 0.15, 0.2, 0.264, 0.34, 0.42, 0.517, 0.622, 0.74, 0.85, 0.94, 1.0, 1.0],
];

/// How far, in the picture's pixels, an element's surroundings go in which nothing below it is lit: in large pictures the second.
const AROUND: [f32; 2] = [1.9, 3.9];

/// Steps a pixel in the table of the courses.
const FINE: f32 = 16.0;

/// A place where the outline passes: the middle of a pixel within it, next to one that isn't.
struct Spot {
    x: usize,
    y: usize,
    /// Out of the shape, of length 1.
    out: [f32; 2],
    /// How deep the pixel's middle lies.
    deep: f32,
    /// How much farther out the edge is by all that is covered: that decides which pixels belong to an element.
    lost: f32,
    strong: [f32; 4],
}

fn smooth(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    v * v * (3.0 - 2.0 * v)
}

fn course(table: &[f32; 17], at: f32) -> f32 {
    let at = (at * 4.0).clamp(0.0, 15.999);
    table[at as usize] + (table[at as usize + 1] - table[at as usize]) * at.fract()
}

wide! {
    /// Marks the pixels of the shape in `row` with one outside next to them. All rows are one pixel wider on both sides.
    fn passes(row: &[f32], above: &[f32], below: &[f32], marks: &mut [[u8; STEP]]) {
        let n = row.len() - 2;
        let marks = &mut marks.as_flattened_mut()[..n];
        let (left, right, row, above, below) = (&row[..n], &row[2..], &row[1..n + 1], &above[1..n + 1], &below[1..n + 1]);
        for x in 0..n {
            let low = |a: f32| a < 0.5;
            marks[x] = (!low(row[x]) & (low(left[x]) | low(right[x]) | low(above[x]) | low(below[x]))) as u8;
        }
    }
}

wide! {
    /// Marks the steps of `v` that have a pixel covered in part.
    fn parts(v: &[f32], marks: &mut [bool]) {
        for (o, v) in marks.iter_mut().zip(v.chunks(STEP)) {
            *o = v.iter().fold(false, |a, v| a | ((*v > 0.0) & (*v < 1.0)));
        }
    }
}

wide! {
    /// Marks the steps of `best` that have a pixel a spot reaches.
    fn reached(best: &[f32], marks: &mut [bool]) {
        for (o, v) in marks.iter_mut().zip(best.chunks(STEP)) {
            *o = v.iter().fold(false, |a, v| a | (*v < f32::MAX));
        }
    }
}

wide! {
    /// Adds what an element covers to what is taken.
    fn take(taken: &mut [bool], own: &[f32]) {
        for (t, v) in taken.iter_mut().zip(own) {
            *t |= *v >= 0.5;
        }
    }
}

wide! {
    /// Where the spot `s` is nearer than what `best` (squares of distances) has, takes it. The rows, `columns` apart, begin
    /// `down` from it, `ahead` says how far the pixels in one lie right of it.
    fn nearer(best: &mut [f32], who: &mut [f32], columns: usize, ahead: &[f32], id: f32, out: [f32; 2], down: f32, deep: f32) {
        let n = ahead.len();
        for (j, (best, who)) in best.chunks_mut(columns).zip(who.chunks_mut(columns)).enumerate() {
            let (best, who) = (&mut best[..n], &mut who[..n]);
            let down = down + j as f32;
            let (a, b) = (down * out[1] - deep, down * out[0]);
            for x in 0..n {
                let away = ahead[x] * out[0] + a;
                // half a pixel of edge belongs to each spot, a little more so that they overlap
                let along = (ahead[x] * out[1] - b).abs() - 0.6;
                let along = if along > 0.0 { along } else { 0.0 };
                let d = away * away + along * along;
                let less = d < best[x];
                best[x] = if less { d } else { best[x] };
                who[x] = if less { id } else { who[x] };
            }
        }
    }
}

wide! {
    /// Adds the lines to a row of the canvas: for each of the picture's pixels how much colour stays and how much light comes,
    /// `[bright, inside, outside]`. Each is `fine` pixels wide here.
    fn lay(to: [&mut [f32]; 3], lines: [&[f32]; 3], fine: usize) {
        let [red, green, blue] = to;
        let n = red.len();
        let (green, blue) = (&mut green[..n], &mut blue[..n]);
        let [bright, inside, outside] = lines;
        let mut one = |x: usize, bright: f32, inside: f32, outside: f32| {
            let [r, g, b] = [red[x], green[x], blue[x]];
            let grey = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let more = bright * look::BRIGHT[0] + inside * look::INSIDE[0] + outside * look::DARK[0];
            let add = (bright * look::BRIGHT[1] + inside * look::INSIDE[1] + outside * look::DARK[1]) / 255.0
                + (inside * look::INSIDE[2] + outside * look::DARK[2] - more) * grey;
            (red[x], green[x], blue[x]) = (r + more * r + add, g + more * g + add, b + more * b + add);
        };
        if fine == 1 {
            let (bright, inside, outside) = (&bright[..n], &inside[..n], &outside[..n]);
            for x in 0..n {
                one(x, bright[x], inside[x], outside[x]);
            }
        } else {
            for (i, ((&bright, &inside), &outside)) in bright.iter().zip(inside).zip(outside).enumerate() {
                for x in i * fine..(i + 1) * fine {
                    one(x, bright, inside, outside);
                }
            }
        }
    }
}

/// How much of the picture's pixels a shape covers, in `e` of the square's `n` by `n`.
struct Covered {
    n: usize,
    e: Area,
    v: Vec<f32>,
}

impl Covered {
    /// Beyond the square it goes on as it ends there.
    fn at(&self, x: usize, y: usize) -> f32 {
        let (x, y) = (x.min(self.n - 1), y.min(self.n - 1));
        if (self.e.x0..self.e.x1).contains(&x) && (self.e.y0..self.e.y1).contains(&y) {
            self.v[(y - self.e.y0) * (self.e.x1 - self.e.x0) + x - self.e.x0]
        } else {
            0.0
        }
    }

    /// Row `y` of it from the column before `x0` on.
    fn row(&self, x0: usize, y: usize, o: &mut [f32]) {
        let (y, columns, e) = (y.min(self.n - 1), self.e.x1 - self.e.x0, self.e);
        // before the first column and behind the last it goes on
        let to = |x: usize| (x + 1).saturating_sub(x0).min(o.len());
        let (a, b) = (to(e.x0), to(e.x1));
        if !(e.y0..e.y1).contains(&y) || a >= b {
            return o.fill(0.0);
        }
        o[..a].fill(0.0);
        o[b..].fill(0.0);
        let first = a + x0 - 1 - e.x0;
        o[a..b].copy_from_slice(&self.v[(y - e.y0) * columns..][first..first + b - a]);
        if x0 == 0 {
            o[0] = self.at(0, y);
        }
        if x0 + o.len() - 2 >= self.n {
            o[o.len() - 1] = self.at(self.n, y);
        }
    }

    /// The same with the square of what is covered where a level or an upright edge runs through a pixel next to a full one. A bar
    /// thinner than two pixels has none of those beside it: it keeps what it has.
    fn less(&self, b: Area) -> Vec<f32> {
        let mut less = self.v.clone();
        let columns = self.e.x1 - self.e.x0;
        let mut marks = vec![false; (b.x1 - b.x0).div_ceil(STEP)];
        for y in b.y0..b.y1 {
            parts(&self.v[(y - self.e.y0) * columns..][b.x0 - self.e.x0..b.x1 - self.e.x0], &mut marks);
            for x in steps(&marks, b.x0, b.x1) {
                let v = self.at(x, y);
                if v <= 0.0 || v >= 1.0 {
                    continue;
                }
                let alike = |a: f32, b: f32| (a - v).abs() < ALIKE && (b - v).abs() < ALIKE;
                let across = [self.at(x.saturating_sub(1), y), self.at(x + 1, y)];
                let down = [self.at(x, y.saturating_sub(1)), self.at(x, y + 1)];
                let (level, upright) = (alike(across[0], across[1]), alike(down[0], down[1]));
                let next = if level { down } else { across };
                if level != upright && next[0].max(next[1]) > 0.999 {
                    less[(y - self.e.y0) * (self.e.x1 - self.e.x0) + x - self.e.x0] = v * v;
                }
            }
        }
        less
    }
}

/// So many pixels of a row are looked at together, to pass over those where nothing is to be done.
const STEP: usize = 16;

/// The columns in the marked steps from `x0` to `x1`.
fn steps(marks: &[bool], x0: usize, x1: usize) -> impl Iterator<Item = usize> + '_ {
    let marked = marks.iter().enumerate().filter(|(_, m)| **m);
    marked.flat_map(move |(i, _)| x0 + i * STEP..(x0 + (i + 1) * STEP).min(x1))
}

/// How alike the neighbours along an edge have to be for it to count as level or upright.
const ALIKE: f32 = 0.01;

impl Canvas {
    /// Draws the lines of the shape in `outline`, which lies in `b`. `pale`: the icon's background is white or nearly. `taken`: the
    /// picture's pixels that belong to elements above, which get nothing; those of this shape are added. `late`: of a pixel that a
    /// level or an upright edge runs through, less counts than is covered. macOS does so with curved shapes and with every element
    /// but the lowest.
    pub(super) fn edges(&mut self, g: &Group, b: Area, pale: bool, late: bool, mut taken: Option<&mut Vec<bool>>) -> Result<(), Error> {
        if let Some(clear) = self.clear {
            return self.clear_edges(g, b, clear, taken);
        }
        let (start, fine, lines) = (self.start, self.fine, self.lines);
        // what the canvas holds of the picture's pixel: only pictures above 824 pixels are stretched
        let n = self.wide / fine;
        let pixel = if self.square > n { n as f32 / self.square as f32 } else { 1.0 };
        let near = |v: usize| v.saturating_sub(start) / fine;
        let far = |v: usize| v.saturating_sub(start).div_ceil(fine).min(n);
        let b = Area { x0: near(b.x0), y0: near(b.y0), x1: far(b.x1), y1: far(b.y1) };
        if b.is_empty() {
            return Ok(());
        }
        let reach = (pixel * lines.reach()).ceil() as usize;
        let e = b.grow(reach + 1, n);
        let (columns, rows) = (e.x1 - e.x0, e.y1 - e.y0);
        // what is taken here is free again at the end
        let room = self.budget.in_use();
        self.budget.take(columns * rows * 5 * size_of::<f32>())?;
        self.budget.work(columns * rows * (60 + 40 * fine * fine))?;
        let mut shape = Covered { n, e, v: vec![0.0; columns * rows] };
        let share = 1.0 / (fine * fine) as f32;
        for y in b.y0..b.y1 {
            let to = &mut shape.v[(y - e.y0) * columns..][b.x0 - e.x0..b.x1 - e.x0];
            for j in 0..fine {
                let from = &self.outline.row(start + y * fine + j)[start + b.x0 * fine..start + b.x1 * fine];
                match fine {
                    1 => to.copy_from_slice(from),
                    _ => to.iter_mut().zip(from.chunks_exact(fine)).for_each(|(o, a)| *o += a.iter().sum::<f32>() * share),
                }
            }
        }
        let plain = late.then(|| shape.less(b)).map(|less| Covered { n, e, v: std::mem::replace(&mut shape.v, less) });
        let [bright, inside, outside] = lines.strong.map(|s| s * g.opacity);
        let (inside, outside) = if g.dark_inside || pale && !g.dark_outside { (inside, 0.0) } else { (0.0, outside) };
        let mut spots = spots(&shape, b.grow(1, n), [bright, g.opacity, inside, outside], &self.budget)?;
        if let (Some(plain), Some(_)) = (&plain, &taken) {
            for s in &mut spots {
                let upright = s.out[0].abs() > s.out[1].abs();
                let step = |v: usize, by: f32| if by > 0.0 { v + 1 } else { v.saturating_sub(1) };
                let next = if upright { (step(s.x, s.out[0]), s.y) } else { (s.x, step(s.y, s.out[1])) };
                let lost = |(x, y): (usize, usize)| plain.at(x, y) - shape.at(x, y);
                s.lost = lost((s.x, s.y)) + if next.0 < n && next.1 < n { lost(next) } else { 0.0 };
            }
        }
        let wide = 2 * reach + 1;
        self.budget
            .work(spots.len().saturating_mul(wide * (10 * wide + 20)).saturating_add(spots.len().saturating_mul(wide * wide).min(columns * rows) * 100))?;
        let mut best = vec![f32::MAX; columns * rows];
        let mut who = vec![0.0; columns * rows];
        let ahead: Vec<f32> = (0..2 * reach + 1).map(|i| i as f32 - reach as f32).collect();
        for (i, s) in spots.iter().enumerate() {
            // `e` holds all that a spot reaches of the square
            let (x0, x1) = (s.x.saturating_sub(reach), (s.x + reach + 1).min(n));
            let (y0, y1) = (s.y.saturating_sub(reach), (s.y + reach + 1).min(n));
            let part = (y0 - e.y0) * columns + x0 - e.x0..(y1 - 1 - e.y0) * columns + x1 - e.x0;
            let ahead = &ahead[x0 + reach - s.x..x1 + reach - s.x];
            nearer(&mut best[part.clone()], &mut who[part], columns, ahead, i as f32, s.out, y0 as f32 - s.y as f32, s.deep);
        }
        // the courses by depth
        let courses: Vec<[f32; 3]> = (0..=(reach as f32 * FINE) as usize)
            .map(|i| {
                let d = i as f32 / FINE;
                let on = smooth(pixel * lines.inside - d + 0.5);
                let glow = GLOW * (1.0 - d / (pixel * lines.glow)).max(0.0).powf(1.3);
                let [bright, dark] = [(&BRIGHT, lines.step[0]), (&DARK, lines.step[1])].map(|(t, s)| course(t, d / pixel * s) * on);
                [bright / look::BRIGHT[1], glow / look::BRIGHT[1], dark / 40.0]
            })
            .collect();
        let far = (reach * reach) as f32;
        let around = pixel * if lines.large { AROUND[1] } else { AROUND[0] };
        let mut row = [0; 3].map(|_| vec![0.0; columns]);
        let mut marks = vec![false; columns.div_ceil(STEP)];
        for y in e.y0..e.y1 {
            let mut any = false;
            let part = (y - e.y0) * columns..(y - e.y0 + 1) * columns;
            reached(&best[part.clone()], &mut marks);
            // where no spot reaches there is no line, and nothing taken but what the shape covers
            for (i, _) in marks.iter().enumerate().filter(|(_, m)| !**m) {
                let part = i * STEP..((i + 1) * STEP).min(columns);
                row.iter_mut().for_each(|r| r[part.clone()].fill(0.0));
                if let Some(t) = &mut taken {
                    let own = &plain.as_ref().unwrap_or(&shape).v[(y - e.y0) * columns..][part.clone()];
                    take(&mut t[y * n + e.x0..][part], own);
                }
            }
            for x in steps(&marks, e.x0, e.x1) {
                let at = (y - e.y0) * columns + x - e.x0;
                let d = best[at];
                let mut to = [0.0; 3];
                let within = shape.v[at];
                let free = match &mut taken {
                    Some(t) => {
                        let own = plain.as_ref().unwrap_or(&shape).v[at] >= 0.5;
                        let near = d < f32::MAX && d < (around + spots[who[at] as usize].lost).powi(2);
                        let was = t[y * n + x];
                        t[y * n + x] = was || own || near;
                        !was
                    }
                    None => true,
                };
                if d < far && free {
                    let s = &spots[who[at] as usize];
                    let (dx, dy) = (x as f32 - s.x as f32, y as f32 - s.y as f32);
                    let near = (dx * s.out[1] - dy * s.out[0]).abs() <= 0.6;
                    let d = if near { s.deep - dx * s.out[0] - dy * s.out[1] } else { d.sqrt().copysign(within - 0.5) };
                    // the lines inside get what the shape covers of an edge's pixel, less if its middle lies outside, and the
                    // one outside gets the rest
                    let (own, own_dark) = if lines.large {
                        let own = within * (0.68 + d).clamp(0.0, 1.0);
                        (own, own)
                    } else {
                        (within * (1.0 + (d + 0.1).min(0.0) * 1.5).max(0.0), within)
                    };
                    let beyond = 1.0 - own_dark;
                    let [lit, glow, dark] = courses[((d.max(0.0) * FINE + 0.5) as usize).min(courses.len() - 1)];
                    to = [
                        (s.strong[0] * lit + s.strong[1] * glow) * own,
                        s.strong[2] * dark * own_dark,
                        s.strong[3] * smooth(pixel * lines.outside + d + 0.5) * beyond,
                    ];
                    any = true;
                }
                (0..3).for_each(|i| row[i][x - e.x0] = to[i]);
            }
            if any {
                let mut from = 0;
                for run in marks.chunk_by(|a, b| a == b) {
                    let part = from * STEP..((from + run.len()) * STEP).min(columns);
                    from += run.len();
                    if !run[0] {
                        continue;
                    }
                    let to = start + (e.x0 + part.start) * fine..start + (e.x0 + part.end) * fine;
                    let lines = row.each_ref().map(|r| &r[part.clone()]);
                    for j in 0..fine {
                        lay(self.out.each_mut().map(|o| &mut o.row_mut(start + y * fine + j)[to.clone()]), lines, fine);
                    }
                }
            }
        }
        self.budget.back_to(room);
        Ok(())
    }
}

/// Where the outline passes in `b`. What ends at the square's own edge has no line there, only the square's rim: it goes on
/// outside.
fn spots(shape: &Covered, b: Area, strong: [f32; 4], budget: &Budget) -> Result<Vec<Spot>, Error> {
    let n = b.x1 - b.x0 + 2;
    let mut rows = [0; 3].map(|_| vec![0.0; n]);
    shape.row(b.x0, b.y0.saturating_sub(1), &mut rows[1]);
    shape.row(b.x0, b.y0, &mut rows[2]);
    let mut marks = vec![[0; STEP]; (n - 2).div_ceil(STEP)];
    let mut spots = Vec::<Spot>::new();
    for y in b.y0..b.y1 {
        rows.rotate_left(1);
        shape.row(b.x0, y + 1, &mut rows[2]);
        let [above, row, below] = &rows;
        passes(row, above, below, &mut marks);
        let marked = |m: &[u8; STEP]| *m != [0; STEP];
        if !marks.iter().any(marked) {
            continue;
        }
        // two for each pixel at the most
        if spots.capacity() - spots.len() < 2 * n {
            let more = spots.len().max(4 * n);
            budget.take(more * size_of::<Spot>())?;
            spots.reserve_exact(more);
        }
        let marked = marks.iter().enumerate().filter(|(_, m)| marked(m));
        for x in marked.flat_map(|(i, m)| (0..STEP).filter(|j| m[*j] != 0).map(move |j| i * STEP + j + 1)) {
            let v = row[x];
            let [left, right, up, down] = [row[x - 1], row[x + 1], above[x], below[x]];
            let gx = 2.0 * (left - right) + (above[x - 1] - above[x + 1]) + (below[x - 1] - below[x + 1]);
            let gy = 2.0 * (up - down) + (above[x - 1] - below[x - 1]) + (above[x + 1] - below[x + 1]);
            if gx.abs().max(gy.abs()) < 0.07 {
                // a line one pixel wide, as much of it on one side as on the other: macOS finds no edge there
                continue;
            }
            let mut spot = |gx: f32, gy: f32| {
                let l = (gx * gx + gy * gy).sqrt();
                let out = [gx / l, gy / l];
                let next = match (gx.abs() > gy.abs(), gx > 0.0, gy > 0.0) {
                    (true, true, _) => right,
                    (true, false, _) => left,
                    (false, _, true) => down,
                    (false, _, false) => up,
                };
                let deep = (v + next - 0.5) * out[0].abs().max(out[1].abs());
                // from level (0) to upright (1): the inverse cosine, off by less than 0.0001
                let u = out[1].abs();
                let t = (1.0 - u).max(0.0).sqrt() * (0.99998 - u * (0.13504 - u * (0.04728 - u * 0.01192)));
                let at = (t * 15.0).clamp(0.0, 14.999);
                let by = |i: usize| LEVEL[i][at as usize] + (LEVEL[i][at as usize + 1] - LEVEL[i][at as usize]) * at.fract();
                let [bright, glow, inside, outside] = strong;
                let strong = [bright * by((out[1] > 0.0) as usize), glow * by(2), inside * by(3), outside * by(4)];
                spots.push(Spot { x: b.x0 + x - 1, y, out, deep, lost: 0.0, strong });
            };
            spot(gx, gy);
            // so thin that the other side ends here too: that is an edge of its own if a part of the next pixel is covered
            let back = match (gx.abs() > gy.abs(), gx > 0.0, gy > 0.0) {
                (true, true, _) => left,
                (true, false, _) => right,
                (false, _, true) => up,
                (false, _, false) => down,
            };
            if back < 0.5 && back >= 0.07 {
                spot(-gx, -gy);
            }
        }
    }
    Ok(spots)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_holds_what_its_pixels_do() {
        // the shape's part of a square of 40: in its middle, at each of its sides, and all of it
        for [x0, y0, x1, y1] in [[7, 9, 30, 31], [0, 0, 12, 12], [21, 25, 40, 40], [0, 0, 40, 40]] {
            let e = Area { x0, y0, x1, y1 };
            let shape = Covered { n: 40, e, v: (1..=(x1 - x0) * (y1 - y0)).map(|v| v as f32).collect() };
            for (from, to) in [(x0, x1), (x0 + 1, x1 - 1), (x0 + 5, x0 + 6)] {
                for y in [0, y0, y0 + 3, y1 - 1, y1, 40] {
                    let mut row = vec![-1.0; to - from + 2];
                    shape.row(from, y, &mut row);
                    let want: Vec<f32> = (0..row.len()).map(|i| shape.at((from + i).saturating_sub(1), y)).collect();
                    assert_eq!(row, want, "{e:?}, columns {from} to {to} of row {y}");
                }
            }
        }
    }
}
