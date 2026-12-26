//! Pictures of one number a pixel, and the loops over them that decide how long an icon takes.

use std::sync::atomic::AtomicBool;

/// Tests set it to draw without AVX2.
#[doc(hidden)]
pub static PLAIN: AtomicBool = AtomicBool::new(false);

#[cfg(target_arch = "x86_64")]
pub(crate) fn avx2() -> bool {
    std::arch::is_x86_feature_detected!("avx2") && !PLAIN.load(std::sync::atomic::Ordering::Relaxed)
}

/// A function that exists twice, for every processor and for those with AVX2, from the same lines. Both give the same
/// bits: the compiler never joins a multiplication and an addition by itself.
macro_rules! wide {
    ($(#[$m:meta])* fn $name:ident($($a:ident: $t:ty),* $(,)?) $body:block) => {
        $(#[$m])*
        #[allow(clippy::too_many_arguments)]
        pub(crate) fn $name($($a: $t),*) {
            #[inline(always)]
            fn plain($($a: $t),*) $body
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2")]
                fn wide($($a: $t),*) {
                    plain($($a),*)
                }
                if $crate::plane::avx2() {
                    // SAFETY: the processor has AVX2
                    return unsafe { wide($($a),*) };
                }
            }
            plain($($a),*)
        }
    };
}
pub(crate) use wide;

#[derive(Clone, Default)]
pub struct Plane {
    pub side: usize,
    v: Vec<f32>,
}

impl Plane {
    pub fn new(side: usize) -> Self {
        Plane { side, v: vec![0.0; side * side] }
    }
    pub fn row(&self, y: usize) -> &[f32] {
        &self.v[y * self.side..][..self.side]
    }
    pub fn row_mut(&mut self, y: usize) -> &mut [f32] {
        &mut self.v[y * self.side..][..self.side]
    }
    pub fn all_mut(&mut self) -> &mut [f32] {
        &mut self.v
    }
    pub fn clear(&mut self, b: Area) {
        for y in b.y0..b.y1 {
            self.row_mut(y)[b.x0..b.x1].fill(0.0);
        }
    }
}

/// Columns `x0..x1` of rows `y0..y1`.
#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Area {
    pub fn all(side: usize) -> Self {
        Area { x0: 0, y0: 0, x1: side, y1: side }
    }
    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    pub fn grow(&self, by: usize, side: usize) -> Self {
        Area {
            x0: self.x0.saturating_sub(by),
            y0: self.y0.saturating_sub(by),
            x1: self.x1.saturating_add(by).min(side),
            y1: self.y1.saturating_add(by).min(side),
        }
    }
    pub fn join(&self, o: &Area) -> Self {
        Area { x0: self.x0.min(o.x0), y0: self.y0.min(o.y0), x1: self.x1.max(o.x1), y1: self.y1.max(o.y1) }
    }
}

wide! {
    /// `o += k * a`
    fn add(o: &mut [f32], a: &[f32], k: f32) {
        for (o, a) in o.iter_mut().zip(a) {
            *o += k * a;
        }
    }
}

fn gauss(sigma: f32) -> Vec<f32> {
    let r = (3.0 * sigma).ceil().max(1.0) as i32;
    let mut k: Vec<f32> = (-r..=r).map(|i| (-0.5 * (i * i) as f32 / (sigma * sigma)).exp()).collect();
    let sum: f32 = k.iter().sum();
    k.iter_mut().for_each(|v| *v /= sum);
    k
}

/// Blurs what lies in `b`, taking everything outside as empty.
pub fn blur(p: &mut Plane, tmp: &mut Plane, b: Area, sigma: f32) {
    blur_with(p, tmp, b, &gauss(sigma));
}

/// The same with weights of one's own, an odd number of them.
pub fn blur_with(p: &mut Plane, tmp: &mut Plane, b: Area, k: &[f32]) {
    let (r, n) = (k.len() / 2, b.x1 - b.x0);
    let mut line = vec![0.0; n + 2 * r];
    for y in b.y0..b.y1 {
        line[r..r + n].copy_from_slice(&p.row(y)[b.x0..b.x1]);
        let o = &mut tmp.row_mut(y)[b.x0..b.x1];
        o.fill(0.0);
        for (i, &k) in k.iter().enumerate() {
            add(o, &line[i..i + n], k);
        }
    }
    for y in b.y0..b.y1 {
        let o = &mut p.row_mut(y)[b.x0..b.x1];
        o.fill(0.0);
        for v in y.saturating_sub(r).max(b.y0)..(y + r + 1).min(b.y1) {
            add(o, &tmp.row(v)[b.x0..b.x1], k[v + r - y]);
        }
    }
}

wide! {
    fn add_shrunk(o: &mut [f32], a: &[f32], f: usize) {
        match f {
            2 => for (o, a) in o.iter_mut().zip(a.as_chunks::<2>().0) { *o += a[0] + a[1] },
            4 => for (o, a) in o.iter_mut().zip(a.as_chunks::<4>().0) { *o += (a[0] + a[1]) + (a[2] + a[3]) },
            _ => for (o, a) in o.iter_mut().zip(a.chunks_exact(f)) { *o += a.iter().sum::<f32>() },
        }
    }
}

/// `o` = the averages of `f` times `f` pixels of `a`, which is empty outside `b`.
pub fn shrink(a: &Plane, o: &mut Plane, f: usize, b: Area) {
    let n = a.side / f;
    if o.side != n {
        *o = Plane::new(n);
    }
    let k = 1.0 / (f * f) as f32;
    for y in 0..n {
        let d = o.row_mut(y);
        d.fill(0.0);
        if (y + 1) * f <= b.y0 || y * f >= b.y1 {
            continue;
        }
        if f == 1 {
            d.copy_from_slice(a.row(y));
            continue;
        }
        let (x0, x1) = (b.x0 / f, b.x1.div_ceil(f).min(n));
        let d = &mut d[x0..x1];
        for j in 0..f {
            add_shrunk(d, &a.row(y * f + j)[x0 * f..x1 * f], f);
        }
        d.iter_mut().for_each(|v| *v *= k);
    }
}

/// Reads rows of a plane that is `f` times coarser, smoothly.
pub struct Up {
    f: usize,
    at: Vec<(u32, f32)>,
}

impl Up {
    pub fn new(side: usize, f: usize) -> Self {
        let at = (0..side).map(|x| {
            let u = (x as f32 + 0.5) / f as f32 - 0.5;
            let i = (u.floor().max(0.0) as usize).min(side / f - 2);
            (i as u32, (u - i as f32).clamp(0.0, 1.0))
        });
        Up { f, at: at.collect() }
    }
    /// Row `y` (of the fine plane, may lie between two), columns `x0..x0 + o.len()`.
    pub fn row(&self, p: &Plane, y: f32, x0: usize, o: &mut [f32]) {
        let v = ((y + 0.5) / self.f as f32 - 0.5).max(0.0);
        let j = (v as usize).min(p.side - 2);
        let t = (v - j as f32).min(1.0);
        let (a, b) = (p.row(j), p.row(j + 1));
        if self.f == 1 {
            return between(o, &a[x0..], &b[x0..], t);
        }
        let at = &self.at[x0..][..o.len()];
        let (Some(first), Some(last)) = (at.first(), at.last()) else { return };
        let (first, last) = (first.0 as usize, last.0 as usize + 2);
        // the canvas has 1024 rows at the most
        let mut row = [0.0; 512];
        let row = &mut row[..last - first];
        between(row, &a[first..last], &b[first..last], t);
        across(o, at, row, self.f);
    }
}

wide! {
    /// Between the pixels of `row`, `f` for each. `at` says where the first and the last few lie.
    fn across(o: &mut [f32], at: &[(u32, f32)], row: &[f32], f: usize) {
        #[inline(always)]
        fn blocks<const F: usize>(o: &mut [f32], row: &[f32]) -> usize {
            let weights: [f32; F] = std::array::from_fn(|i| (i as f32 + 0.5) / F as f32);
            let (blocks, _) = o.as_chunks_mut::<F>();
            for (o, g) in blocks.iter_mut().zip(row.windows(2)) {
                for (o, w) in o.iter_mut().zip(weights) {
                    *o = g[0] + w * (g[1] - g[0]);
                }
            }
            blocks.len().min(row.len() - 1) * F
        }
        let first = at[0].0;
        let one = |o: &mut [f32], at: &[(u32, f32)]| {
            for (o, (i, w)) in o.iter_mut().zip(at) {
                let i = (i - first) as usize;
                *o = row[i] + w * (row[i + 1] - row[i]);
            }
        };
        // a block begins where the weight is the smallest there is
        let begin = at.iter().position(|a| a.1 == 0.5 / f as f32).unwrap_or(o.len());
        one(&mut o[..begin], &at[..begin]);
        if begin == o.len() {
            return;
        }
        let from = &row[(at[begin].0 - first) as usize..];
        let done = begin
            + match f {
                2 => blocks::<2>(&mut o[begin..], from),
                4 => blocks::<4>(&mut o[begin..], from),
                _ => 0,
            };
        one(&mut o[done..], &at[done..]);
    }
}

wide! {
    fn between(o: &mut [f32], a: &[f32], b: &[f32], t: f32) {
        for ((o, a), b) in o.iter_mut().zip(a).zip(b) {
            *o = a + t * (b - a);
        }
    }
}
