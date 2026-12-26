//! What one picture may cost. A broken or made up icon of a few hundred bytes can ask for hours of work or all of the memory,
//! and whoever draws can't be stopped from outside. So every step says what it costs before it is done, and past the limit the
//! drawing ends with an error.

use crate::paint::Canvas;
use crate::{Error, Group, Paint};
use std::cell::Cell;

/// The work for one picture, in additions to a pixel of a row: up to a second on a Haswell of 2014.
/// The dearest icons of 27.3, Siri AI and Grapher, need a third of it at 1024 pixels.
pub(crate) const WORK: u64 = 6_600_000_000;
/// The bytes for outlines, tables and lit elements of one picture; the dearest of 27.3 needs a third. The canvas and all else of a
/// fixed size come on top, less than 100 MB.
pub(crate) const ROOM: u64 = 144 << 20;

/// For every path, on top of its length, lines and rows.
pub(crate) const PATH: usize = 40_000;
/// For every pixel whose colour is cut to what Display P3 can show, on top of `blend`. Only drawing shows which those are.
pub(crate) const CUT: usize = 470;

/// What every pixel needs that is blended in one of the other ways.
pub(crate) fn blend(kind: u32) -> usize {
    match kind {
        0 => 0,
        12..=15 => 240,
        _ => 150,
    }
}

/// What a paint needs for every pixel, on top of a single colour.
pub(crate) fn ink(p: &Paint) -> usize {
    match p {
        Paint::Gradient(_) => 60,
        Paint::Radial(_) => 110,
        _ => 0,
    }
}

pub(crate) struct Budget {
    work: Cell<u64>,
    room: Cell<u64>,
    /// The most that was in use at once.
    most: Cell<u64>,
}

impl Budget {
    pub fn new() -> Self {
        Budget { work: Cell::new(0), room: Cell::new(0), most: Cell::new(0) }
    }
    /// To be called before the work is done.
    pub fn work(&self, steps: usize) -> Result<(), Error> {
        self.work.set(self.work.get().saturating_add(steps as u64));
        if self.work.get() > WORK {
            Err(Error::Costly)
        } else {
            Ok(())
        }
    }
    /// To be called before the memory is taken.
    pub fn take(&self, bytes: usize) -> Result<(), Error> {
        self.room.set(self.room.get().saturating_add(bytes as u64));
        self.most.set(self.most.get().max(self.room.get()));
        if self.room.get() > ROOM {
            Err(Error::Costly)
        } else {
            Ok(())
        }
    }
    /// Everything taken since `room` was what is in use is free again.
    pub fn back_to(&self, room: u64) {
        self.room.set(room);
    }
    pub fn in_use(&self) -> u64 {
        self.room.get()
    }
    pub fn free(&self) -> usize {
        ROOM.saturating_sub(self.room.get()) as usize
    }
    pub fn spent(&self) -> [u64; 2] {
        [self.work.get(), self.most.get()]
    }
}

impl Canvas {
    /// The work a group needs once its layers are painted: `area` is what they cover, `lit` what each element covers that is
    /// lit on its own. Shadows and edge lines charge their own.
    pub(crate) fn group_work(&self, g: &Group, glass: bool, area: [usize; 2], lit: &[[usize; 2]]) -> usize {
        let [w, h] = area;
        // of `planes` pictures, both ways
        let blur = |[w, h]: [usize; 2], sigma: f32, planes: usize| (w * h).saturating_mul(planes * 2 * (6.0 * sigma + 3.0) as usize);
        let grown = |[w, h]: [usize; 2], by: f32| [w, h].map(|v| (v + 2 * by as usize + 2).min(self.side));
        // clear ones blend two planes and cut nothing
        let blend = match crate::paint::kind(g.blend) {
            0 => 0,
            _ if self.clear.is_some() => 150,
            k => blend(k),
        };
        let mut all = w * h * (60 + blend);
        if glass && g.blur > 0.0 {
            let sigma = g.blur * crate::paint::look::BLUR * self.k;
            let f = [8, 4, 2, 1].into_iter().find(|&f| f == 1 || sigma >= 3.0 * f as f32 && self.side / f >= 64).unwrap_or(1);
            let wide = grown(area, 3.0 * sigma + f as f32);
            all = all.saturating_add(blur(wide.map(|v| v.div_ceil(f)), sigma / f as f32, 4)).saturating_add(wide[0] * wide[1] * 40);
            if g.edges && self.square <= 256 {
                // the coarse copy (`glass::Dots`): the canvas once, then a few numbers for each of the picture's pixels
                all = all.saturating_add(self.side * self.side * 12);
            }
        }
        if g.lens[0] != 0.0 {
            // element by element where they overlap
            let each = lit.iter().fold(0usize, |n, a| n.saturating_add(self.bend_work(g.lens, *a)));
            all = all.saturating_add(self.bend_work(g.lens, area).max(each)).saturating_add(w * h * 10);
        }
        all
    }
}
