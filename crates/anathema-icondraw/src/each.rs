//! The edge lines of glass whose elements are lit one by one (gathersSpecularByElement=1): each of the picture's pixels belongs to
//! the uppermost element that covers it or has an edge near it, and gets that one's lines only, even where it has none or its
//! colour is clear.

use super::Canvas;
use crate::plane::{Area, Plane};
use crate::{Error, Group};

/// One glass layer of the group being drawn.
pub(super) struct Element {
    own: Area,
    outline: Vec<f32>,
    /// For `edges`.
    late: bool,
}

impl Area {
    fn width(&self) -> usize {
        self.x1 - self.x0
    }
    /// Where a row of this area lies in a list of its pixels.
    fn at(&self, y: usize) -> std::ops::Range<usize> {
        (y - self.y0) * self.width()..(y - self.y0 + 1) * self.width()
    }
}

#[derive(Default)]
pub(super) struct Elements {
    /// Wanted for the group being drawn.
    pub on: bool,
    all: Vec<Element>,
}

impl Elements {
    pub fn start(&mut self, g: &Group) {
        self.on = (g.edges || g.lens[0] != 0.0) && g.by_element && g.layers.iter().filter(|l| l.glass).count() > 1;
        self.all.clear();
    }

    /// The memory one that lies in `own` takes.
    pub fn bytes(own: Area) -> usize {
        size_of::<Element>() + own.width() * (own.y1 - own.y0) * size_of::<f32>()
    }

    pub fn add(&mut self, own: Area, curved: bool) {
        let n = own.width() * (own.y1 - own.y0);
        self.all.push(Element { own, outline: vec![0.0; n], late: curved || !self.all.is_empty() });
    }

    /// Width and height of each, none if they are lit as one.
    pub fn areas(&self) -> Vec<[usize; 2]> {
        self.all.iter().map(|e| [e.own.width(), e.own.y1 - e.own.y0]).collect()
    }

    /// A row of a glass layer's shape, from pixel `x` on.
    pub fn row(&mut self, y: usize, x: usize, shape: &[f32]) {
        let Some(e) = self.all.last_mut() else { return };
        e.outline[e.own.at(y)][x - e.own.x0..][..shape.len()].copy_from_slice(shape);
    }
}

impl Canvas {
    /// Bends what is behind a group with `lens`: behind every element by that element's own outline, the uppermost one's where they
    /// overlap. False if the group's glass bends as one.
    pub(crate) fn each_bend(&mut self, lens: [f32; 2], b: Area) -> bool {
        let all = &self.elements.all;
        // how far away another element can change an element's bends
        let far = 2 * crate::lens::soft(self.k);
        let meet = |a: &Area, b: &Area| a.x0 < b.x1 + far && b.x0 < a.x1 + far && a.y0 < b.y1 + far && b.y0 < a.y1 + far;
        if !self.elements.on || !all.iter().enumerate().any(|(i, e)| all[..i].iter().any(|o| meet(&o.own, &e.own))) {
            return false;
        }
        let all = std::mem::take(&mut self.elements.all);
        let joined = std::mem::replace(&mut self.outline, Plane::new(self.side));
        self.unbent(b);
        for e in &all {
            for y in e.own.y0..e.own.y1 {
                self.outline.row_mut(y)[e.own.x0..e.own.x1].copy_from_slice(&e.outline[e.own.at(y)]);
            }
            self.bend(lens, e.own, Some(&joined));
            self.outline.clear(e.own);
        }
        self.outline = joined;
        self.elements.all = all;
        true
    }

    /// Lights the elements of a group one by one with `edges`. False if they are to be lit together.
    pub(super) fn each_edges(&mut self, g: &Group, pale: bool) -> Result<bool, Error> {
        if !self.elements.on {
            return Ok(false);
        }
        let n = self.wide / self.fine;
        let mut taken = vec![false; n * n];
        let all = std::mem::take(&mut self.elements.all);
        all.iter().for_each(|e| self.outline.clear(e.own));
        for e in all.iter().rev() {
            for y in e.own.y0..e.own.y1 {
                self.outline.row_mut(y)[e.own.x0..e.own.x1].copy_from_slice(&e.outline[e.own.at(y)]);
            }
            self.edges(g, e.own, pale, e.late, Some(&mut taken))?;
            self.outline.clear(e.own);
        }
        Ok(true)
    }
}
