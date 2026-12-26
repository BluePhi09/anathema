//! What a pen leaves when it follows a path: SVG's strokes as outlines to fill.
//!
//! Every piece of the way, every corner and every end is a small outline of its own. All of them go round the same way, so that
//! filled as "nonzero" they are the whole stroke, without seams and without anything counted twice.

use crate::shape::{walk, Pen};
use std::f64::consts::{PI, TAU};
use std::fmt::Write;

type P = [f64; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Miter,
    Round,
    Bevel,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
    /// A corner more pointed than that is cut off: how long it may be, in widths.
    pub limit: f64,
    /// Lengths drawn and left out in turn; empty for a whole line.
    pub dashes: Vec<f64>,
    /// How far into the dashes the line starts.
    pub offset: f64,
}

/// Pieces one stroke may have; the largest of 27.3 needs some hundred.
const MOST: usize = 50_000;

/// The outline (to be filled as "nonzero") of the path `d` drawn with `pen`, in the path's own coordinates and off by `fine` at
/// most. None when `d` isn't a path or the stroke has too many pieces.
pub fn stroke(d: &str, pen: &Stroke, fine: f64) -> Option<String> {
    let good = |v: f64| (0.0..1e7).contains(&v);
    let long: f64 = pen.dashes.iter().sum();
    if !(good(pen.width) && pen.limit.is_finite() && pen.offset.abs() < 1e7 && pen.dashes.iter().all(|v| good(*v)) && good(long) && fine > 0.0) {
        return None;
    }
    let mut w = Way { r: pen.width / 2.0, pen, fine, at: vec![], out: String::new(), left: MOST };
    if w.r > 0.0 {
        walk(d, &mut w)?;
    } else {
        walk(d, &mut Edges([0.0; 4]))?;
    }
    (w.left > 0).then_some(w.out)
}

/// Left, top, right and bottom of a path; None when there is nothing, or no path.
pub fn bounds(d: &str) -> Option<[f64; 4]> {
    let mut e = Edges([f64::MAX, f64::MAX, f64::MIN, f64::MIN]);
    walk(d, &mut e)?;
    (e.0[0] <= e.0[2]).then_some(e.0)
}

struct Edges([f64; 4]);

impl Pen for Edges {
    fn start(&mut self, at: P) {
        self.line(at, at);
    }
    fn line(&mut self, a: P, b: P) {
        for p in [a, b] {
            self.0 = [self.0[0].min(p[0]), self.0[1].min(p[1]), self.0[2].max(p[0]), self.0[3].max(p[1])];
        }
    }
    fn cubic(&mut self, p: [P; 4]) {
        self.line(p[0], p[3]);
        for i in 0..2 {
            // where it stands still along this axis
            let [a, b, c, d] = p.map(|p| p[i]);
            let (u, v, w) = (d - 3.0 * c + 3.0 * b - a, 2.0 * (c - 2.0 * b + a), b - a);
            let root = (v * v - 4.0 * u * w).sqrt();
            for t in if u.abs() > 1e-12 { [(-v + root) / (2.0 * u), (-v - root) / (2.0 * u)] } else { [-w / v; 2] } {
                if t > 0.0 && t < 1.0 {
                    let q = on(&p, t);
                    self.line(q, q);
                }
            }
        }
    }
    fn end(&mut self, _: P, _: P, _: bool) {}
}

fn on(p: &[P; 4], t: f64) -> P {
    let u = 1.0 - t;
    std::array::from_fn(|i| u * u * u * p[0][i] + 3.0 * u * u * t * p[1][i] + 3.0 * u * t * t * p[2][i] + t * t * t * p[3][i])
}

/// `b - a` with length 1; None when they are the same point.
fn towards(a: P, b: P) -> Option<P> {
    let (x, y) = (b[0] - a[0], b[1] - a[1]);
    let l = x.hypot(y);
    (l > 1e-9).then(|| [x / l, y / l])
}

fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

/// The angle from `a` to `b`, -PI to PI.
fn angle(a: P, b: P) -> f64 {
    cross(a, b).atan2(a[0] * b[0] + a[1] * b[1])
}

/// From `p`, `far` to the right of direction `t` (seen with y going down).
fn beside(p: P, t: P, far: f64) -> P {
    [p[0] - t[1] * far, p[1] + t[0] * far]
}

/// A straight piece of the way, and where the pen looks at its two ends: along the curve it is a part of.
#[derive(Clone, Copy)]
struct Piece {
    a: P,
    b: P,
    from: P,
    to: P,
    /// Goes on from the one before in the same curve.
    smooth: bool,
}

struct Way<'a> {
    r: f64,
    pen: &'a Stroke,
    fine: f64,
    at: Vec<Piece>,
    out: String,
    left: usize,
}

impl Pen for Way<'_> {
    fn line(&mut self, a: P, b: P) {
        if let Some(t) = towards(a, b) {
            self.piece(Piece { a, b, from: t, to: t, smooth: false });
        } else if self.at.is_empty() {
            // a line without length still gets its ends
            self.piece(Piece { a, b: a, from: [1.0, 0.0], to: [1.0, 0.0], smooth: false });
        }
    }

    fn cubic(&mut self, p: [P; 4]) {
        // the pen looks to the next point that lies elsewhere
        let (Some(from), Some(to)) =
            (towards(p[0], p[1]).or(towards(p[0], p[2])).or(towards(p[0], p[3])), towards(p[2], p[3]).or(towards(p[1], p[3])).or(towards(p[0], p[3])))
        else {
            return self.line(p[0], p[3]);
        };
        let bend = |a: P, b: P, c: P| (a[0] - 2.0 * b[0] + c[0]).hypot(a[1] - 2.0 * b[1] + c[1]);
        let n = ((0.75 * bend(p[0], p[1], p[2]).max(bend(p[1], p[2], p[3])) / self.fine).sqrt().ceil() as usize).clamp(1, 200);
        let look = |t: f64| {
            let u = 1.0 - t;
            let k = |i: usize| u * u * (p[1][i] - p[0][i]) + 2.0 * u * t * (p[2][i] - p[1][i]) + t * t * (p[3][i] - p[2][i]);
            towards([0.0; 2], [k(0), k(1)])
        };
        let mut a = (0.0, p[0], from);
        for i in 1..=n {
            if self.left == 0 {
                return;
            }
            let t = i as f64 / n as f64;
            let b = if i == n { (1.0, p[3], to) } else { (t, on(&p, t), look(t).unwrap_or(a.2)) };
            self.bent(&p, &look, a, b, i == 1, 0);
            a = b;
        }
    }

    fn end(&mut self, at: P, start: P, closed: bool) {
        let mut way = std::mem::take(&mut self.at);
        if closed {
            if let Some(t) = towards(at, start) {
                way.push(Piece { a: at, b: start, from: t, to: t, smooth: false });
            }
            // a point that is closed gets nothing
            way.retain(|p| p.a != p.b);
        }
        if way.is_empty() {
            return;
        }
        if self.pen.dashes.iter().sum::<f64>() > 0.0 {
            self.dashed(&way);
        } else {
            self.draw(&way, closed);
        }
    }
}

impl Way<'_> {
    fn piece(&mut self, p: Piece) {
        // a line without length counts only as long as it is the only one
        if self.at.len() == 1 && self.at[0].a == self.at[0].b {
            self.at.clear();
        }
        if self.at.len() < MOST {
            self.at.push(p);
        } else {
            self.left = 0;
        }
    }

    /// A piece of a curve, cut again until its outer side is fine enough as well.
    fn bent(&mut self, p: &[P; 4], look: &impl Fn(f64) -> Option<P>, a: (f64, P, P), b: (f64, P, P), first: bool, depth: usize) {
        if self.left == 0 {
            return;
        }
        let most = (8.0 * self.fine / self.r).sqrt().clamp(0.02, 0.6);
        let turn = angle(a.2, b.2).abs();
        if turn > most && depth < 10 {
            let t = (a.0 + b.0) / 2.0;
            let m = (t, on(p, t), look(t).unwrap_or(a.2));
            self.bent(p, look, a, m, first, depth + 1);
            self.bent(p, look, m, b, false, depth + 1);
        } else if turn > most {
            // a cusp: round, as the turn of a pen in a curve is
            let Some(t) = towards(a.1, b.1) else { return self.pie(a.1, a.2, b.2) };
            self.pie(a.1, a.2, t);
            self.pie(b.1, t, b.2);
            self.piece(Piece { a: a.1, b: b.1, from: t, to: t, smooth: !first });
        } else if a.1 != b.1 {
            self.piece(Piece { a: a.1, b: b.1, from: a.2, to: b.2, smooth: !first });
        }
    }

    fn dashed(&mut self, way: &[Piece]) {
        let d = &self.pen.dashes;
        // an odd number of them goes round twice
        let all: f64 = d.iter().sum::<f64>() * if d.len() % 2 == 1 { 2.0 } else { 1.0 };
        let (mut i, mut left) = (0, self.pen.offset.rem_euclid(all));
        while left > 0.0 && left >= d[i % d.len()] {
            left -= d[i % d.len()];
            i += 1;
            if i > 2 * d.len() {
                break;
            }
        }
        left = (d[i % d.len()] - left).max(0.0);
        let mut now: Vec<Piece> = vec![];
        for &whole in way {
            let mut p = whole;
            let long = (p.b[0] - p.a[0]).hypot(p.b[1] - p.a[1]);
            let mut done = 0.0;
            loop {
                if self.left == 0 {
                    return;
                }
                let rest = long - done;
                if left > rest {
                    left -= rest;
                    if i % 2 == 0 && p.a != p.b {
                        now.push(p);
                    }
                    break;
                }
                done += left;
                let f = if long > 0.0 { (done / long).min(1.0) } else { 1.0 };
                let mid = |a: P, b: P| [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
                let (m, t) = (mid(whole.a, whole.b), towards([0.0; 2], mid(whole.from, whole.to)).unwrap_or(whole.to));
                if i % 2 == 0 {
                    now.push(Piece { b: m, to: t, ..p });
                    let dash = std::mem::take(&mut now);
                    self.draw(&dash, false);
                }
                p = Piece { a: m, from: t, smooth: true, ..p };
                i += 1;
                left = d[i % d.len()];
                self.left = self.left.saturating_sub(1);
            }
        }
        if !now.is_empty() {
            self.draw(&now, false);
        }
    }

    fn draw(&mut self, way: &[Piece], closed: bool) {
        let r = self.r;
        for p in way.iter().filter(|p| p.a != p.b) {
            for r in [r, -r] {
                let (c, d) = (beside(p.b, p.to, r), beside(p.a, p.from, r));
                // the inner side of a bend narrower than the pen runs backwards
                let (one, two) = (sub(p.b, p.a), sub(c, d));
                if one[0] * two[0] + one[1] * two[1] > 0.0 {
                    self.put(&[p.a, p.b, c, d]);
                } else {
                    self.put(&[p.a, p.b, c]);
                    self.put(&[p.a, c, d]);
                }
            }
        }
        for two in way.windows(2) {
            self.corner(two[0], two[1]);
        }
        let (first, last) = (way[0], way[way.len() - 1]);
        if closed {
            self.corner(last, first);
            return;
        }
        let back = [-first.from[0], -first.from[1]];
        match self.pen.cap {
            Cap::Butt => {}
            Cap::Round => {
                self.pie(first.a, back, first.from);
                self.pie(last.b, last.to, [-last.to[0], -last.to[1]]);
            }
            // a point has no direction to be square in
            Cap::Square if first.a == last.b && way.len() == 1 => {}
            Cap::Square => {
                for (p, t) in [(first.a, back), (last.b, last.to)] {
                    let q = [p[0] + t[0] * r, p[1] + t[1] * r];
                    self.put(&[beside(p, t, r), beside(q, t, r), beside(q, t, -r), beside(p, t, -r)]);
                }
            }
        }
    }

    fn corner(&mut self, one: Piece, two: Piece) {
        let (p, turn) = (two.a, angle(one.to, two.from));
        if two.smooth || turn.abs() < 1e-6 {
            return;
        }
        // the open side is on the left of a turn to the right
        let r = if turn > 0.0 { -self.r } else { self.r };
        let (a, b) = (beside(p, one.to, r), beside(p, two.from, r));
        let long = 1.0 / (turn / 2.0).cos().abs().max(1e-9);
        match self.pen.join {
            Join::Round => self.pie(p, one.to, two.from),
            Join::Miter if long <= self.pen.limit => {
                let m = [(a[0] + b[0]) / 2.0 - p[0], (a[1] + b[1]) / 2.0 - p[1]];
                // the middle of both is `cos` of the way out, the tip 1 / `cos`
                let k = long * long;
                self.put(&[p, a, [p[0] + m[0] * k, p[1] + m[1] * k], b]);
            }
            _ => self.put(&[p, a, b]),
        }
    }

    /// What the pen's end sweeps on the open side while it turns from direction `a` to `b`.
    fn pie(&mut self, p: P, a: P, b: P) {
        let turn = angle(a, b);
        let step = (8.0 * self.fine / self.r).sqrt().clamp(0.02, 0.6);
        let n = (turn.abs() / step).ceil().max(1.0);
        let r = if turn > 0.0 { -self.r } else { self.r };
        let start = a[1].atan2(a[0]);
        let mut all = vec![p];
        all.extend((0..=n as usize).map(|i| {
            let (s, c) = (start + turn * i as f64 / n).rem_euclid(TAU).sin_cos();
            beside(p, [c, s], r)
        }));
        debug_assert!(turn.abs() <= PI + 1e-9);
        self.put(&all);
    }

    /// One outline, always the same way round.
    fn put(&mut self, p: &[P]) {
        let area: f64 = (0..p.len()).map(|i| cross(sub(p[i], p[0]), sub(p[(i + 1) % p.len()], p[0]))).sum();
        if area == 0.0 || self.left == 0 {
            return;
        }
        self.left -= 1;
        let mut add = |i: usize, p: &P| write!(self.out, "{}{} {}", if i == 0 { 'M' } else { 'L' }, p[0] as f32, p[1] as f32).unwrap();
        if area > 0.0 {
            p.iter().enumerate().for_each(|(i, p)| add(i, p));
        } else {
            p.iter().rev().enumerate().for_each(|(i, p)| add(i, p));
        }
        self.out.push('z');
    }
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::{Map, Shape};

    fn pen(width: f64, cap: Cap, join: Join) -> Stroke {
        Stroke { width, cap, join, limit: 4.0, dashes: vec![], offset: 0.0 }
    }

    /// The area of a stroke on 64 x 64 pixels.
    fn area(d: &str, pen: &Stroke) -> f64 {
        let mut s = Shape::new();
        s.path(&stroke(d, pen, 0.005).unwrap(), &Map([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])).unwrap();
        s.finish(64);
        let (mut row, mut hits, mut sum) = (vec![0.0; 66], vec![], 0.0);
        for y in 0..64 {
            if let Some((a, b)) = s.cover(y, 64, &mut row, &mut hits) {
                assert!(row[a..b].iter().all(|v| (-1e-4..1.0001).contains(v)), "nothing is covered twice");
                sum += row[a..b].iter().sum::<f32>() as f64;
            }
        }
        sum
    }

    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 0.12, "{a} for {b}");
    }

    #[test]
    fn ends() {
        for (cap, more) in [(Cap::Butt, 0.0), (Cap::Square, 16.0), (Cap::Round, PI * 4.0)] {
            close(area("M10 10H30", &pen(4.0, cap, Join::Miter)), 80.0 + more);
            close(area("M30 40L18 24", &pen(4.0, cap, Join::Miter)), 80.0 + more);
        }
        // a point: a dot from a round pen, nothing from another; a bare M or a closed one is nothing
        close(area("M10 10h0", &pen(4.0, Cap::Round, Join::Miter)), PI * 4.0);
        for d in ["M10 10", "M10 10z", ""] {
            assert!(stroke(d, &pen(4.0, Cap::Round, Join::Round), 0.01).unwrap().is_empty(), "{d}");
        }
        assert!(stroke("M10 10h0", &pen(4.0, Cap::Square, Join::Round), 0.01).unwrap().is_empty());
    }

    #[test]
    fn corners() {
        let corner = |join, d| area(d, &pen(4.0, Cap::Butt, join));
        for d in ["M10 30H30V10", "M10 10H30V30", "M30 30V10H10"] {
            close(corner(Join::Miter, d), 160.0);
            close(corner(Join::Bevel, d), 158.0);
            close(corner(Join::Round, d), 156.0 + PI);
        }
        // closed all round, and closed by a line of its own
        close(corner(Join::Miter, "M10 10h20v20h-20z"), 24.0 * 24.0 - 16.0 * 16.0);
        close(corner(Join::Miter, "M10 10h20v20h-20v-20z"), 24.0 * 24.0 - 16.0 * 16.0);
        // left open there, one corner is missing
        close(corner(Join::Miter, "M10 10h20v20h-20v-20"), 24.0 * 24.0 - 16.0 * 16.0 - 4.0);
        // too pointed for the limit of 4: cut off
        close(corner(Join::Miter, "M10 30L40 32L10 34"), corner(Join::Bevel, "M10 30L40 32L10 34"));
        // after a z the path goes on where it began
        close(corner(Join::Miter, "M10 10h20v20h-20zv-6"), 24.0 * 24.0 - 16.0 * 16.0 + 16.0);
    }

    #[test]
    fn curves() {
        let ring = |r: f64, w: f64| area(&format!("M{} 32A{r} {r} 0 1 1 {} 32A{r} {r} 0 1 1 {0} 32z", 32.0 - r, 32.0 + r), &pen(w, Cap::Butt, Join::Miter));
        close(ring(20.0, 4.0), PI * (22.0 * 22.0 - 18.0 * 18.0));
        // a bend narrower than the pen has no hole
        close(ring(3.0, 20.0), PI * 13.0 * 13.0);
        // a curve that turns back on itself
        let back = area("M20 20C50 20 0 20 30 20", &pen(4.0, Cap::Round, Join::Miter));
        assert!(back > 4.0 * 10.0 + PI * 4.0, "{back}");
    }

    #[test]
    fn dashes() {
        let dashed = |d: &str, dashes: &[f64], offset, cap| area(d, &Stroke { dashes: dashes.into(), offset, ..pen(4.0, cap, Join::Miter) });
        close(dashed("M10 10h20", &[5.0, 3.0], 0.0, Cap::Butt), 4.0 * (5.0 + 5.0 + 4.0));
        close(dashed("M10 10h20", &[5.0, 3.0], 4.0, Cap::Butt), 4.0 * (1.0 + 5.0 + 5.0));
        close(dashed("M10 10h20", &[5.0, 3.0], -3.0, Cap::Butt), 4.0 * (5.0 + 5.0 + 1.0));
        close(dashed("M10 10h20", &[4.0], 0.0, Cap::Butt), 4.0 * 12.0);
        close(dashed("M10 10h20", &[0.0, 10.0], 0.0, Cap::Round), 3.0 * PI * 4.0);
        // round a corner in one dash
        close(dashed("M10 30h20v-20", &[30.0, 100.0], 0.0, Cap::Butt), 4.0 * 30.0);
        close(dashed("M10 10h20", &[0.0, 0.0], 0.0, Cap::Butt), 80.0);
    }

    #[test]
    fn boxes() {
        assert_eq!(bounds("M1 2h3v4z"), Some([1.0, 2.0, 4.0, 6.0]));
        let b = bounds("M0 0C0 4 8 4 8 0").unwrap();
        assert!((b[3] - 3.0).abs() < 1e-9 && b[2] == 8.0, "{b:?}");
        assert_eq!((bounds(""), bounds("M1")), (None, None));
    }

    #[test]
    fn never_more_than_so_many_pieces() {
        let p = pen(1.0, Cap::Round, Join::Round);
        assert!(stroke(&format!("M0 0{}", "l1 1l-1 2".repeat(100_000)), &p, 0.01).is_none());
        assert!(stroke(&format!("M0 0{}", "c900 0 0 900 -900 -900".repeat(100_000)), &p, 1e-6).is_none());
        let dots = Stroke { dashes: vec![1e-6], ..p.clone() };
        assert!(stroke("M0 0h1000000", &dots, 0.01).is_none());
        for (width, limit) in [(f64::NAN, 4.0), (-1.0, 4.0), (1.0, f64::INFINITY)] {
            assert!(stroke("M0 0h9", &Stroke { width, limit, ..p.clone() }, 0.01).is_none());
        }
        assert!(stroke("M0 0h9", &Stroke { dashes: vec![-1.0, 2.0], ..p.clone() }, 0.01).is_none() && stroke("M0 0k", &p, 0.01).is_none());
    }
}
