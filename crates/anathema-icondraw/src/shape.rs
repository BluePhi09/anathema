//! Outlines: SVG path data, flattened to lines, and how much of each pixel they cover.

#[derive(Clone, Copy, Debug)]
pub struct Pt {
    pub x: f32,
    pub y: f32,
}

/// A line going down, and which way it was drawn.
#[derive(Clone, Copy)]
pub struct Edge {
    pub x0: f32,
    pub y0: f32,
    pub y1: f32,
    pub dx: f32,
    dir: i32,
}

/// From a path's coordinates to pixels: a point goes to (a x + c y + e, b x + d y + f).
#[derive(Clone, Copy)]
pub struct Map(pub [f64; 6]);

impl Map {
    fn at(&self, x: f64, y: f64) -> Pt {
        let [a, b, c, d, e, f] = self.0;
        Pt { x: (a * x + c * y + e) as f32, y: (b * x + d * y + f) as f32 }
    }
    /// First `inner`, then this one.
    pub fn after(&self, inner: &[f32; 6]) -> Self {
        let ([a, b, c, d, e, f], [p, q, r, s, t, u]) = (self.0, inner.map(f64::from));
        Map([a * p + c * q, b * p + d * q, a * r + c * s, b * r + d * s, a * t + c * u + e, b * t + d * u + f])
    }
    /// The way back; None when everything falls onto a line.
    pub fn back(&self) -> Option<Self> {
        let [a, b, c, d, e, f] = self.0;
        let n = a * d - b * c;
        (n.abs() > 1e-9).then(|| Map([d / n, -b / n, -c / n, a / n, (c * f - d * e) / n, (b * e - a * f) / n]))
    }
}

pub struct Shape {
    pub edges: Vec<Edge>,
    /// Which edges touch a row: `item[first[y - top]..first[y - top + 1]]`.
    first: Vec<u32>,
    item: Vec<u32>,
    top: usize,
    bottom: usize,
    /// Left, top, right, bottom in pixels; left is right of right when there is nothing.
    pub bounds: [f32; 4],
    pub even_odd: bool,
}

/// Room for the crossings of a line with the outline, kept between rows.
pub type Crossings = Vec<(f32, i32)>;

impl Shape {
    pub fn new() -> Self {
        Shape { edges: vec![], first: vec![], item: vec![], top: 0, bottom: 0, bounds: [1e9, 1e9, -1e9, -1e9], even_odd: false }
    }

    pub fn line(&mut self, a: Pt, b: Pt) {
        let o = &mut self.bounds;
        *o = [o[0].min(a.x).min(b.x), o[1].min(a.y).min(b.y), o[2].max(a.x).max(b.x), o[3].max(a.y).max(b.y)];
        if a.y == b.y {
            return;
        }
        let (a, b, dir) = if a.y < b.y { (a, b, 1) } else { (b, a, -1) };
        self.edges.push(Edge { x0: a.x, y0: a.y, y1: b.y, dx: (b.x - a.x) / (b.y - a.y), dir });
    }

    pub fn cubic(&mut self, a: Pt, b: Pt, c: Pt, d: Pt) {
        let m = (a.x - 2.0 * b.x + c.x).hypot(a.y - 2.0 * b.y + c.y).max((b.x - 2.0 * c.x + d.x).hypot(b.y - 2.0 * c.y + d.y));
        let n = ((0.75 * m / 0.01).sqrt().ceil() as usize).clamp(1, 200);
        let mut p = a;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let u = 1.0 - t;
            let k = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
            let q = if i == n {
                d
            } else {
                Pt { x: k[0] * a.x + k[1] * b.x + k[2] * c.x + k[3] * d.x, y: k[0] * a.y + k[1] * b.y + k[2] * c.y + k[3] * d.y }
            };
            self.line(p, q);
            p = q;
        }
    }

    /// An arc from end point to end point (SVG 1.1, appendix F.6), as cubics of a quarter turn at most.
    #[allow(clippy::too_many_arguments)]
    fn arc(&mut self, m: &Map, x0: f64, y0: f64, rx: f64, ry: f64, angle: f64, large: bool, sweep: bool, x1: f64, y1: f64) {
        use std::f64::consts::PI;
        if rx == 0.0 || ry == 0.0 {
            return self.line(m.at(x0, y0), m.at(x1, y1));
        }
        if x0 == x1 && y0 == y1 {
            return;
        }
        let (mut rx, mut ry) = (rx.abs(), ry.abs());
        let (sin, cos) = angle.to_radians().sin_cos();
        let (dx, dy) = ((x0 - x1) / 2.0, (y0 - y1) / 2.0);
        let (x, y) = (cos * dx + sin * dy, cos * dy - sin * dx);
        let l = x * x / (rx * rx) + y * y / (ry * ry);
        if l > 1.0 {
            rx *= l.sqrt();
            ry *= l.sqrt();
        }
        let q = rx * rx * y * y + ry * ry * x * x;
        let k = ((rx * rx * ry * ry - q) / q).max(0.0).sqrt() * if large == sweep { -1.0 } else { 1.0 };
        let (cx, cy) = (k * rx * y / ry, -k * ry * x / rx);
        let start = ((y - cy) / ry).atan2((x - cx) / rx);
        let mut turn = ((-y - cy) / ry).atan2((-x - cx) / rx) - start;
        if sweep && turn < 0.0 {
            turn += 2.0 * PI;
        }
        if !sweep && turn > 0.0 {
            turn -= 2.0 * PI;
        }
        let (mx, my) = (cos * cx - sin * cy + (x0 + x1) / 2.0, sin * cx + cos * cy + (y0 + y1) / 2.0);
        let n = ((turn.abs() / (PI / 2.0) - 1e-6).ceil() as usize).clamp(1, 4);
        let h = turn / n as f64;
        let z = 4.0 / 3.0 * (h / 4.0).tan();
        let p = |u: f64, v: f64| m.at(mx + cos * rx * u - sin * ry * v, my + sin * rx * u + cos * ry * v);
        for i in 0..n {
            let (s0, c0) = (start + i as f64 * h).sin_cos();
            let (s1, c1) = (start + (i + 1) as f64 * h).sin_cos();
            let from = if i == 0 { m.at(x0, y0) } else { p(c0, s0) };
            let to = if i == n - 1 { m.at(x1, y1) } else { p(c1, s1) };
            self.cubic(from, p(c0 - z * s0, s0 + z * c0), p(c1 + z * s1, s1 - z * c1), to);
        }
    }

    /// Adds the outline `d`; None when it isn't a path.
    pub fn path(&mut self, d: &str, m: &Map) -> Option<()> {
        let mut r = Reader { b: d.as_bytes(), at: 0 };
        // where the pen is, where the outline began, the last control point
        let (mut x, mut y, mut x0, mut y0, mut cx, mut cy) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        let (mut cmd, mut last, mut open) = (0u8, 0u8, false);
        while let Some(c) = r.peek() {
            if c.is_ascii_alphabetic() {
                cmd = c;
                r.at += 1;
            } else if matches!(cmd, 0 | b'z' | b'Z') {
                return None;
            }
            let (ox, oy) = if cmd.is_ascii_lowercase() { (x, y) } else { (0.0, 0.0) };
            let kind = cmd.to_ascii_uppercase();
            // the control point a smooth curve goes on with
            let smooth = |a: u8, b: u8| if last == a || last == b { (2.0 * x - cx, 2.0 * y - cy) } else { (x, y) };
            match kind {
                b'M' => {
                    let to = (r.number()? + ox, r.number()? + oy);
                    if open {
                        self.line(m.at(x, y), m.at(x0, y0));
                    }
                    (x, y) = to;
                    (x0, y0) = to;
                    open = true;
                    cmd = if cmd == b'm' { b'l' } else { b'L' };
                }
                b'L' | b'H' | b'V' => {
                    let to = match kind {
                        b'L' => (r.number()? + ox, r.number()? + oy),
                        b'H' => (r.number()? + ox, y),
                        _ => (x, r.number()? + oy),
                    };
                    self.line(m.at(x, y), m.at(to.0, to.1));
                    (x, y) = to;
                    open = true;
                }
                b'C' | b'S' => {
                    let a = if kind == b'C' { (r.number()? + ox, r.number()? + oy) } else { smooth(b'C', b'S') };
                    let b = (r.number()? + ox, r.number()? + oy);
                    let to = (r.number()? + ox, r.number()? + oy);
                    self.cubic(m.at(x, y), m.at(a.0, a.1), m.at(b.0, b.1), m.at(to.0, to.1));
                    (cx, cy) = b;
                    (x, y) = to;
                    open = true;
                }
                b'Q' | b'T' => {
                    let a = if kind == b'Q' { (r.number()? + ox, r.number()? + oy) } else { smooth(b'Q', b'T') };
                    let to = (r.number()? + ox, r.number()? + oy);
                    let near = |x: f64, y: f64| m.at(x + 2.0 * (a.0 - x) / 3.0, y + 2.0 * (a.1 - y) / 3.0);
                    self.cubic(m.at(x, y), near(x, y), near(to.0, to.1), m.at(to.0, to.1));
                    (cx, cy) = a;
                    (x, y) = to;
                    open = true;
                }
                b'A' => {
                    let (rx, ry, angle) = (r.number()?, r.number()?, r.number()?);
                    let (large, sweep) = (r.flag()?, r.flag()?);
                    let to = (r.number()? + ox, r.number()? + oy);
                    self.arc(m, x, y, rx, ry, angle, large, sweep, to.0, to.1);
                    (x, y) = to;
                    open = true;
                }
                b'Z' => {
                    if open {
                        self.line(m.at(x, y), m.at(x0, y0));
                    }
                    (x, y) = (x0, y0);
                }
                _ => return None,
            }
            last = kind;
        }
        if open {
            self.line(m.at(x, y), m.at(x0, y0));
        }
        Some(())
    }

    /// Sorts the lines by row, for a canvas of `side` pixels.
    pub fn finish(&mut self, side: usize) {
        let row = |v: f32| (v.max(0.0) as usize).min(side);
        self.top = row(self.bounds[1]);
        self.bottom = row(self.bounds[3].ceil()).max(self.top);
        let (top, bottom) = (self.top, self.bottom);
        let rows = |e: &Edge| if e.y1 < top as f32 { 0..0 } else { row(e.y0) - top..(row(e.y1) + 1).min(bottom).max(top) - top };
        self.first = vec![0; bottom - top + 1];
        for e in &self.edges {
            for y in rows(e) {
                self.first[y + 1] += 1;
            }
        }
        for y in 0..bottom - top {
            self.first[y + 1] += self.first[y];
        }
        let mut next = self.first.clone();
        self.item = vec![0; self.first[bottom - top] as usize];
        for (i, e) in self.edges.iter().enumerate() {
            for y in rows(e) {
                self.item[next[y] as usize] = i as u32;
                next[y] += 1;
            }
        }
    }

    /// How much of each pixel of row `y` is covered, 0 to 1, and which columns were written. Four lines a row, each exact
    /// across. `out` has two more than `side` places.
    pub fn cover(&self, y: usize, side: usize, out: &mut [f32], hits: &mut Crossings) -> Option<(usize, usize)> {
        const LINES: usize = 4;
        const SHARE: f32 = 1.0 / LINES as f32;
        if y < self.top || y >= self.bottom {
            return None;
        }
        let edges = &self.item[self.first[y - self.top] as usize..self.first[y - self.top + 1] as usize];
        let (a, b) = (self.bounds[0].max(0.0) as usize, ((self.bounds[2].ceil().max(0.0) as usize).saturating_add(1)).min(side));
        if edges.is_empty() || b <= a {
            return None;
        }
        out[a..b + 2].fill(0.0);
        for k in 0..LINES {
            let line = y as f32 + (k as f32 + 0.5) * SHARE;
            hits.clear();
            for &i in edges {
                let e = &self.edges[i as usize];
                if line >= e.y0 && line < e.y1 {
                    let x = (e.x0 + (line - e.y0) * e.dx).max(a as f32).min(b as f32);
                    let at = hits.iter().rposition(|h| h.0 <= x).map_or(0, |i| i + 1);
                    hits.insert(at, (x, e.dir));
                }
            }
            let mut wind = 0;
            for i in 1..hits.len() {
                wind += hits[i - 1].1;
                if if self.even_odd { i % 2 == 0 } else { wind == 0 } {
                    continue;
                }
                for (x, v) in [(hits[i - 1].0, SHARE), (hits[i].0, -SHARE)] {
                    let j = x as usize;
                    let f = x - j as f32;
                    out[j] += v * (1.0 - f);
                    out[j + 1] += v * f;
                }
            }
        }
        let mut sum = 0.0;
        for v in &mut out[a..b] {
            sum += *v;
            *v = sum;
        }
        Some((a, b))
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn peek(&mut self) -> Option<u8> {
        while matches!(self.b.get(self.at), Some(b' ' | b',' | b'\t' | b'\r' | b'\n')) {
            self.at += 1;
        }
        self.b.get(self.at).copied()
    }
    fn digits(&mut self) {
        while self.b.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
    }
    /// A number; the next one may follow without a gap ("1.5.5-2").
    fn number(&mut self) -> Option<f64> {
        self.peek()?;
        let from = self.at;
        if matches!(self.b[self.at], b'-' | b'+') {
            self.at += 1;
        }
        self.digits();
        if self.b.get(self.at) == Some(&b'.') {
            self.at += 1;
            self.digits();
        }
        if matches!(self.b.get(self.at), Some(b'e' | b'E')) {
            let e = self.at;
            self.at += 1;
            if matches!(self.b.get(self.at), Some(b'-' | b'+')) {
                self.at += 1;
            }
            let digits = self.at;
            self.digits();
            if self.at == digits {
                self.at = e;
            }
        }
        std::str::from_utf8(&self.b[from..self.at]).ok()?.parse().ok().filter(|v: &f64| v.abs() < 1e7)
    }
    /// A flag of an arc; no gap is needed behind it either.
    fn flag(&mut self) -> Option<bool> {
        let c = self.peek()?;
        self.at += 1;
        match c {
            b'0' => Some(false),
            b'1' => Some(true),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ONE: Map = Map([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn area(d: &str, even_odd: bool) -> f32 {
        let mut s = Shape::new();
        s.path(d, &ONE).unwrap();
        s.even_odd = even_odd;
        s.finish(32);
        let (mut row, mut hits, mut sum) = (vec![0.0; 34], vec![], 0.0);
        for y in 0..32 {
            if let Some((a, b)) = s.cover(y, 32, &mut row, &mut hits) {
                sum += row[a..b].iter().sum::<f32>();
            }
        }
        sum
    }

    #[test]
    fn areas() {
        assert!((area("M2,2h8v5H2z", false) - 40.0).abs() < 1e-3);
        assert!((area("m2.5 2.25l8,0 0,5-8,0", false) - 40.0).abs() < 1e-3, "an outline left open is closed");
        let circle = "M26 16A10 10 0 1 1 6 16a10 10 0 0120 0z";
        assert!((area(circle, false) - std::f32::consts::PI * 100.0).abs() < 0.5, "flags without gaps");
        let ring = "M2 2h20v20h-20zM7 7h10v10h-10z";
        assert!((area(ring, false) - 400.0).abs() < 1e-3);
        assert!((area(ring, true) - 300.0).abs() < 1e-3);
        assert!((area("M-20-20h100v100h-100z", false) - 1024.0).abs() < 1e-2, "larger than the canvas");
        assert_eq!(area("M50 50h9v9z", false) + area("M-9-9h5v5z", false), 0.0);
        assert!((area("M0 0Q8 0 8 8T16 16V0z", false) - 128.0).abs() < 22.0);
    }

    #[test]
    fn maps_there_and_back() {
        let m = Map([2.0, 1.0, -1.0, 3.0, 5.0, -7.0]);
        let turned = Map([0.0, 1.0, -1.0, 0.0, 768.0, 256.0]).after(&[1.0, 0.0, 0.0, 1.0, 10.0, 20.0]).at(0.0, 0.0);
        assert_eq!((turned.x, turned.y), (748.0, 266.0), "moved first, then turned");
        let (p, b) = (m.at(3.0, 4.0), m.back().unwrap());
        let p = b.at(p.x as f64, p.y as f64);
        assert!((p.x - 3.0).abs() < 1e-5 && (p.y - 4.0).abs() < 1e-5);
        assert!(Map([1.0, 2.0, 2.0, 4.0, 0.0, 0.0]).back().is_none());
    }

    #[test]
    fn what_is_no_path() {
        for d in ["L", "M1", "M1 1 2", "12 3", "M0 0zz5", "M0 0A1 1 0 2 0 5 5", "M0 0X4", "M0 0L1e99 1", "M0 0L.. 1", "M0 0L\u{e9}"] {
            assert!(Shape::new().path(d, &ONE).is_none(), "{d}");
        }
        assert!(Shape::new().path("", &ONE).is_some());
    }
}
