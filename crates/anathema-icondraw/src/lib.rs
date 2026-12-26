//! Draws a layered glass icon on the processor, without a graphics card and without anything of macOS.
//!
//! macOS' own service needs 0.15 to 4 s for one picture on a PC without a graphics driver, one picture at a time. This
//! draws on a canvas of 256, 512 or 1024 pixels, on which the rounded square is a whole number of times as wide as in the
//! picture, so that nothing is stretched. The numbers of the effects (`paint::look`) were fitted to pictures macOS drew.
//!
//! Lengths called units are those of a canvas of 1024, on which the rounded square covers 100 to 924.
//!
//! Icons are independent of each other: draw several at once from several threads.

mod cost;
mod frame;
mod glass;
mod lens;
mod paint;
mod plane;
mod shape;
pub mod stroke;

pub use plane::PLAIN;
use std::sync::Arc;

/// Red, green, blue (sRGB, may lie outside 0 to 1 for colours sRGB doesn't have) and alpha, not multiplied by it.
pub type Color = [f32; 4];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gradient {
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// Where (0 to 1, ascending) and which colour.
    pub stops: Vec<(f32, Color)>,
}

/// Colours by how far a point is on the way from `focus` (0) to the circle (1).
#[derive(Clone, Debug, PartialEq)]
pub struct Radial {
    pub center: [f32; 2],
    pub radius: f32,
    /// Inside the circle.
    pub focus: [f32; 2],
    /// From the circle's coordinates to those of the path.
    pub transform: [f32; 6],
    pub stops: Vec<(f32, Color)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Solid(Color),
    /// Its points are in the coordinates of the path; as the fill of a whole layer, 0 to 1 across what the layer draws.
    Gradient(Gradient),
    Radial(Radial),
    /// Paths that are drawn by themselves first: the opacity and the clips of the path that has this are for all of them as one.
    /// Its own outline doesn't count.
    Group(Vec<Path>, Option<Mask>),
}

/// A group is drawn as strongly as these paths are bright, on black.
#[derive(Clone, Debug, PartialEq)]
pub struct Mask(pub Vec<Path>);

#[derive(Clone, Debug, PartialEq)]
pub struct Outline {
    /// The `d` of an SVG path.
    pub d: String,
    pub even_odd: bool,
    /// a, b, c, d, e, f: a point goes to (a x + c y + e, b x + d y + f), as in SVG.
    pub transform: [f32; 6],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub outline: Outline,
    pub paint: Paint,
    pub opacity: f32,
    /// Only what lies in all of these is painted.
    pub clips: Vec<Outline>,
}

/// Pixels in place of paths.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: usize,
    /// Rows from the top; red, green, blue (multiplied by it) and alpha.
    pub px: Vec<[f32; 4]>,
}

/// Pixels that come when it is their layer's turn and go right after it: 1024 x 1024 of them have 16 MB, and an icon can have
/// 15 such layers.
#[derive(Clone)]
pub struct Later {
    pub width: usize,
    pub height: usize,
    /// Fills in the rows, all clear before, as in `Picture`. False: it can't, and the icon fails.
    pub get: Arc<dyn Fn(&mut [[f32; 4]]) -> bool + Send + Sync>,
}

impl std::fmt::Debug for Later {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Later({} x {})", self.width, self.height)
    }
}

impl PartialEq for Later {
    fn eq(&self, o: &Self) -> bool {
        (self.width, self.height) == (o.width, o.height) && Arc::ptr_eq(&self.get, &o.get)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub glass: bool,
    /// Left, top, width, height on the square, which is 1024 wide here.
    pub frame: [f32; 4],
    /// Width and height of the drawing's own coordinates.
    pub view: [f32; 2],
    /// The paths are turned around inside the frame, left for right, for writing from right to left. The frame and the fill
    /// stay as they are.
    pub mirrored: bool,
    pub blend: u32,
    pub opacity: f32,
    /// Replaces the paths' own colours.
    pub fill: Option<Paint>,
    pub paths: Vec<Path>,
    /// Fills the frame, under the paths.
    pub picture: Option<Picture>,
    /// The same, in place of `picture`.
    pub later: Option<Later>,
}

/// The whole square, without anything on it. Fill in what differs and end with `..Default::default()`: then a field that is
/// added later breaks nothing.
impl Default for Layer {
    fn default() -> Self {
        Layer {
            glass: false,
            frame: [0.0, 0.0, 1024.0, 1024.0],
            view: [1.0; 2],
            mirrored: false,
            blend: 0,
            opacity: 1.0,
            fill: None,
            paths: vec![],
            picture: None,
            later: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Shadow {
    #[default]
    None,
    /// In the colours of the group.
    Colored,
    Neutral,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub blend: u32,
    pub opacity: f32,
    /// How much of what is behind shines through at the bottom, 0 to 1.
    pub translucency: f32,
    /// How much what is behind is blurred, 0 to 1. The group itself stays sharp.
    pub blur: f32,
    pub shadow: Shadow,
    pub shadow_opacity: f32,
    /// Glass has edge lines.
    pub edges: bool,
    /// Each glass layer has its own, not the group as a whole.
    pub by_element: bool,
    /// The left and right edges of glass are dark inside if the icon's background is white, else outside. This makes them dark
    /// inside in any case,
    pub dark_inside: bool,
    /// and this outside.
    pub dark_outside: bool,
    /// Strength and height of the bend at the glass edge. Below 0 it looks outwards.
    pub lens: [f32; 2],
    pub layers: Vec<Layer>,
}

/// No glass and nothing in it, fully opaque.
impl Default for Group {
    fn default() -> Self {
        Group {
            blend: 0,
            opacity: 1.0,
            translucency: 0.0,
            blur: 0.0,
            shadow: Shadow::None,
            shadow_opacity: 0.0,
            edges: false,
            by_element: false,
            dark_inside: false,
            dark_outside: false,
            lens: [0.0; 2],
            layers: vec![],
        }
    }
}

/// The colour of tinted icons: one of the eight in System Settings, or red, green and blue in sRGB with how strong the colour is,
/// all from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tint {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Pink,
    Graphite,
    Custom(Color),
}

/// The style of the icons somebody has chosen in System Settings.
///
/// Light and dark have layers of their own in a catalogue and are drawn alike; all others share a third set.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Look {
    #[default]
    Light,
    Dark,
    ClearLight,
    ClearDark,
    TintedLight(Tint),
    TintedDark(Tint),
}

/// An icon in one look, from back to front.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Icon {
    /// `groups` have to be the ones made for it.
    pub look: Look,
    /// 0 to 1 across the rounded square; only its course from top to bottom is drawn. None for a finished picture.
    pub background: Option<Gradient>,
    pub groups: Vec<Group>,
}

impl Icon {
    /// The icon of an app that has only a finished picture without a margin: macOS cuts it to the rounded square and adds the
    /// light at its rim and the shadow, but leaves its colours alone. The picture has to be opaque and as high as wide.
    pub fn finished(picture: Picture) -> Self {
        let layer = Layer { picture: Some(picture), ..Layer::default() };
        let group = Group { edges: true, layers: vec![layer], ..Group::default() };
        Icon { groups: vec![group], ..Icon::default() }
    }
}

/// Something this can't draw. The icon is to be left to macOS then.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// A size of 0 or over 1024 pixels.
    Size(u32),
    Blend(u32),
    Path(String),
    Gradient,
    /// A number that is none, or far outside what an icon has.
    Number,
    /// A picture whose rows don't come out even, or an empty one.
    Picture,
    /// More work or memory than a picture may need: a broken icon, or one made to keep the PC busy.
    Costly,
    /// Not close enough to a real Mac's picture yet.
    Look(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Size(n) => write!(f, "no pictures of {n} pixels"),
            Error::Blend(n) => write!(f, "blend mode {n} isn't known"),
            Error::Path(d) => write!(f, "a path isn't understood: {d}"),
            Error::Gradient => write!(f, "a gradient without colours"),
            Error::Number => write!(f, "a number out of range"),
            Error::Costly => write!(f, "more work than an icon may be"),
            Error::Picture => write!(f, "a picture without pixels or with an uneven last row"),
            Error::Look(why) => write!(f, "{why}"),
        }
    }
}
impl std::error::Error for Error {}

/// How macOS asks for a picture. The same number of pixels isn't the same picture: 16 points at scale 2 have a larger square
/// than 32 at scale 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub points: u32,
    pub scale: u32,
    /// With the usual empty margin, in which the shadow lies. Without it the square fills the picture.
    pub margin: bool,
}

impl Size {
    /// Width and height of the picture, at most 1024.
    pub fn pixels(&self) -> u32 {
        self.points.saturating_mul(self.scale)
    }

    /// Width of the rounded square in pixels. macOS puts it on whole points: the next even number at or above 824/1024 of the
    /// size.
    pub fn square(self) -> usize {
        let points = self.points as usize;
        (if self.margin { (points * 824).div_ceil(2048) * 2 } else { points }) * self.scale as usize
    }
}

/// Draws `icon` in each of `sizes`. A picture is `pixels() * pixels() * 4` bytes: red, green, blue, alpha, 8 bits each, sRGB,
/// multiplied by alpha, rows from the top without padding.
///
/// Sizes with the same square and the same edge lines are drawn once. Every other one costs its own drawing.
pub fn draw(icon: &Icon, sizes: &[Size]) -> Result<Vec<Vec<u8>>, Error> {
    draw_as(icon, sizes, false, bytes)
}

plane::wide! {
    fn bytes(o: &mut [u8], v: &[f32]) {
        for (o, v) in o.iter_mut().zip(v) {
            *o = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
}

/// The brightest `draw_open` gets: what macOS' own pictures give as their headroom.
pub const OPEN_MOST: f32 = 1.2;

/// `draw` for macOS' icon service: 4 floats a pixel in extended sRGB, not cut to 0 to 1, so that wide colours and lights brighter
/// than white stay in. The brightness of 1.025 is in it, as in the pictures macOS' own method gives there.
pub fn draw_open(icon: &Icon, sizes: &[Size]) -> Result<Vec<Vec<f32>>, Error> {
    draw_as(icon, sizes, true, |o, v| o.copy_from_slice(v))
}

/// What one picture takes, as part of what it may take: the work, and the memory that depends on the icon.
#[doc(hidden)]
pub fn cost(icon: &Icon, size: Size) -> Result<[f64; 2], Error> {
    let mut canvas = paint::Canvas::new(size.square(), paint::Lines::of(&size), frame::Rim::of(&size));
    canvas.draw(icon, false)?;
    let [work, room] = canvas.budget.spent();
    Ok([work as f64 / cost::WORK as f64, room as f64 / cost::ROOM as f64])
}

/// Which pictures come close enough to a real Mac's: the mean over an icon at most 6 of 255, and at most 5 % of its pixels (10 %
/// at 32 pixels) further off than 25.
fn proven(icon: &Icon, sizes: &[Size]) -> Result<(), Error> {
    // the icon of an app without layers is the same picture in the dark look
    let finished = icon.background.is_none();
    // dark and clear are close from 128 points up and at 64@2
    let near = |s: &Size| s.points >= 128 || (s.points, s.scale) == (64, 2);
    match icon.look {
        Look::Light => Ok(()),
        // all of 27.3's are close there. In small ones the thin edges are off, and stand out more on a dark ground:
        // about one in seven is too far off at 32 points
        Look::Dark if finished || sizes.iter().all(near) => Ok(()),
        Look::Dark => Err(Error::Look("small icons in the dark look aren't like macOS' yet")),
        // macOS takes the small picture of an app without layers apart to make it clear, which is another job
        _ if finished => Err(Error::Look("the clear or tinted look of a finished picture isn't known")),
        // below those sizes the thin edges are off as in the dark look
        _ if !sizes.iter().all(near) => Err(Error::Look("small clear and tinted icons aren't like macOS' yet")),
        Look::TintedLight(Tint::Custom(_)) | Look::TintedDark(Tint::Custom(_)) => {
            Err(Error::Look("icons in a tint of one's own haven't been compared with macOS'"))
        }
        // from 256 pixels up all of 27.3's are close
        Look::TintedLight(_) | Look::TintedDark(_) if sizes.iter().any(|s| s.pixels() < 256) => Err(Error::Look("small tinted icons aren't like macOS' yet")),
        // the modes compared with a real Mac. Of groups, 10, 11, 12, 14 and 15 come out differently there
        _ if icon
            .groups
            .iter()
            .all(|g| [0, 1, 2, 3, 5, 8, 9, 26, 27].contains(&g.blend) && g.layers.iter().all(|l| [0, 1, 2, 4, 9, 26, 27].contains(&l.blend))) =>
        {
            Ok(())
        }
        _ => Err(Error::Look("a blend mode whose clear and tinted look isn't known")),
    }
}

fn draw_as<T: Copy + Default>(icon: &Icon, sizes: &[Size], open: bool, to: impl Fn(&mut [T], &[f32])) -> Result<Vec<Vec<T>>, Error> {
    if let Some(s) = sizes.iter().find(|s| !(1..=1024).contains(&s.pixels())) {
        return Err(Error::Size(s.pixels()));
    }
    if !cfg!(feature = "unproven") {
        proven(icon, sizes)?;
    }
    // one canvas for all sizes with the same square and edge lines
    let like = |s: &Size| (s.square(), paint::Lines::of(s), frame::Rim::of(s));
    let mut all = vec![vec![]; sizes.len()];
    let mut left: Vec<usize> = (0..sizes.len()).collect();
    while let Some(&first) = left.first() {
        let (square, lines, rim) = like(&sizes[first]);
        let mut canvas = paint::Canvas::new(square, lines, rim);
        canvas.draw(icon, open)?;
        left.retain(|&i| {
            let same = like(&sizes[i]) == (square, lines, rim);
            if same {
                all[i] = canvas.picture(sizes[i], &to);
            }
            !same
        });
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(c: [f32; 4]) -> Icon {
        Icon::finished(Picture { width: 1, px: vec![c] })
    }

    #[test]
    fn a_finished_picture_keeps_its_colours() {
        let size = Size { points: 128, scale: 1, margin: true };
        let px = &draw(&plain([0.2, 0.4, 0.6, 1.0]), &[size]).unwrap()[0];
        assert_eq!(px[4 * (64 * 128 + 64)..][..4], [51, 102, 153, 255]);
        let mut grey = plain([0.4, 0.4, 0.4, 1.0]);
        grey.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [0.0, 0.0, 0.0, 1.0])] });
        assert_eq!(draw(&grey, &[size]).unwrap()[0][4 * (64 * 128 + 64)], 102, "and so does one in layers");
    }

    /// What a real Mac adds to a plain grey square in its outermost pixels, at the middle of the top and of the left side.
    #[test]
    fn the_rim_goes_by_the_size_and_dark_squares_have_a_line_around_them() {
        let real: [(u32, u32, [i32; 2], i32, [i32; 4]); 8] = [
            // grey 40: top, left; black: left
            (512, 2, [167, 135], -18, [38, 38, 28, 0]),
            (512, 1, [149, 102], -18, [38, 10, 0, 0]),
            (128, 2, [122, 62], -16, [38, 38, 0, 0]),
            (128, 1, [86, 18], -12, [38, 0, 0, 0]),
            (32, 2, [36, 4], -2, [38, 10, 0, 0]),
            (32, 1, [14, 0], -1, [28, 0, 0, 0]),
            (24, 1, [8, 0], -1, [28, 0, 0, 0]),
            (16, 1, [2, 0], -1, [28, 0, 0, 0]),
        ];
        for (points, scale, top, left, dark) in real {
            let size = Size { points, scale, margin: true };
            let added = |grey: f32, down: bool| {
                let g = Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [grey, grey, grey, 1.0])] };
                let px = draw(&Icon { background: Some(g), ..Icon::default() }, &[size]).unwrap().remove(0);
                let (n, wide) = (size.pixels() as usize, size.square());
                // the first pixel wholly inside the square
                let first = (n - wide) / 2;
                let at = |i: usize| px[4 * if down { i * n + n / 2 } else { n / 2 * n + i }] as i32;
                [0, 1, 2, 3].map(|i| ((at(first + i) - at(n / 2)) as f32 / 1.025).round() as i32)
            };
            let (t, l, d) = (added(0.25, true), added(0.25, false), added(0.0, false));
            let near = |a: i32, b: i32, by: i32| (a - b).abs() <= by;
            assert!(near(t[0], top[0], 7) && near(t[1], top[1], 7), "{points}@{scale} top: {t:?}");
            assert!(near(l[0], left, 4), "{points}@{scale} left: {l:?}");
            assert!(d.iter().zip(dark).all(|(&a, b)| near(a, b, 3)), "{points}@{scale} black: {d:?}");
        }
    }

    #[test]
    #[cfg(not(feature = "unproven"))]
    fn what_isnt_like_macos_yet_is_left_to_it() {
        let size = |points| Size { points, scale: 2, margin: true };
        let finished = plain([0.2, 0.4, 0.6, 1.0]);
        let layered = Icon { background: Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [0.1, 0.1, 0.1, 1.0])] }), ..finished.clone() };
        let of = |icon: &Icon, look, sizes: &[Size]| draw(&Icon { look, ..icon.clone() }, sizes);
        let (small, large) = ([size(128), size(32)], [size(128), size(512)]);
        assert!(of(&layered, Look::Light, &small).is_ok());
        assert_eq!(of(&layered, Look::Dark, &large), of(&layered, Look::Light, &large), "one way to draw both");
        assert!(matches!(of(&layered, Look::Dark, &small), Err(Error::Look(_))));
        let one = |points, scale| [Size { points, scale, margin: true }];
        // 64@2 is let through in dark and clear, 64@1 and 32 are not
        for look in [Look::Dark, Look::ClearLight, Look::ClearDark] {
            assert!(of(&layered, look, &one(64, 2)).is_ok(), "{look:?}");
            for left in [one(64, 1), one(32, 2)] {
                assert!(matches!(of(&layered, look, &left), Err(Error::Look(_))), "{look:?}");
            }
        }
        assert_eq!(of(&finished, Look::Dark, &small), of(&finished, Look::Light, &small), "a finished picture stays as it is");
        let own = Tint::Custom([0.0, 0.5, 1.0, 1.0]);
        let blended = |group, layer| {
            let l = Layer { blend: layer, ..layered.groups[0].layers[0].clone() };
            Icon { groups: vec![Group { blend: group, layers: vec![l], ..Group::default() }], ..layered.clone() }
        };
        for look in [Look::ClearLight, Look::ClearDark, Look::TintedLight(Tint::Blue), Look::TintedDark(Tint::Red)] {
            assert!(of(&layered, look, &large).is_ok() && of(&blended(1, 9), look, &large).is_ok(), "{look:?}");
            assert!(matches!(of(&layered, look, &small), Err(Error::Look(_))), "{look:?}");
            for (group, layer) in [(10, 0), (0, 10)] {
                assert!(matches!(of(&blended(group, layer), look, &large), Err(Error::Look(_))), "{look:?} {group} {layer}");
            }
        }
        for (look, drawn, left) in [
            (Look::TintedLight(Tint::Blue), one(128, 2), one(128, 1)),
            (Look::TintedDark(Tint::Blue), one(128, 2), one(128, 1)),
            (Look::TintedLight(Tint::Blue), one(128, 2), one(64, 2)),
        ] {
            assert!(of(&layered, look, &drawn).is_ok() && matches!(of(&layered, look, &left), Err(Error::Look(_))), "{look:?}");
        }
        for look in [Look::TintedLight(own), Look::TintedDark(own)] {
            assert!(matches!(of(&layered, look, &large), Err(Error::Look(_))));
        }
        for look in [Look::ClearLight, Look::ClearDark, Look::TintedLight(Tint::Blue), Look::TintedDark(own)] {
            assert!(matches!(draw_open(&Icon { look, ..finished.clone() }, &large), Err(Error::Look(_))), "{look:?}");
        }
    }

    #[test]
    fn the_square_goes_by_points() {
        let one = |points, scale, margin| Size { points, scale, margin };
        let sizes = [one(32, 1, true), one(16, 2, true), one(16, 2, false), one(512, 2, true)];
        let all = draw(&plain([1.0; 4]), &sizes).unwrap();
        // how much of the middle row is the square
        let wide = |i: usize| {
            let n = sizes[i].pixels() as usize;
            assert_eq!(all[i].len(), 4 * n * n);
            all[i][4 * n * (n / 2)..][..4 * n].chunks(4).filter(|p| p[3] > 200).count()
        };
        assert_eq!([wide(0), wide(1), wide(2), wide(3)], [26, 28, 32, 824]);
    }

    /// What an effect reaches is wider than its group and ends with the picture. A group can be a sliver at an edge, lie outside
    /// or be far larger than the picture, and still nothing may be cut to less than nothing.
    #[test]
    fn effects_at_and_beyond_the_edges() {
        let sizes = [(16, 1), (32, 1), (512, 2)].map(|(points, scale)| Size { points, scale, margin: true });
        let frames = [
            [1023.5, 1023.5, 0.5, 0.5],
            [-150.0, -150.0, 51.0, 51.0],
            [1100.0, 1100.0, 60.0, 60.0],
            [5000.0, 0.0, 9.0, 9.0],
            [-9e5, -9e5, 9e5, 9e5],
            [-9e4, -9e4, 9e5, 9e5],
        ];
        let effects: [(f32, [f32; 2]); 5] = [(0.0, [0.0; 2]), (1.0, [0.0; 2]), (0.0, [9e5, 9e5]), (1.0, [-9e5, -9e5]), (0.02, [0.5, 0.0])];
        for frame in frames {
            for (i, (blur, lens)) in effects.into_iter().enumerate() {
                let mut icon = plain([0.2, 0.4, 0.6, 1.0]);
                let g = &mut icon.groups[0];
                (g.blur, g.lens, g.translucency, g.shadow_opacity) = (blur, lens, 0.5, 1.0);
                g.shadow = if i % 2 == 0 { Shadow::Colored } else { Shadow::Neutral };
                (g.edges, g.by_element, g.dark_inside, g.dark_outside) = (true, i % 2 == 0, i == 1, i == 2);
                (g.layers[0].glass, g.layers[0].frame) = (true, frame);
                assert!(draw(&icon, if i < 4 { &sizes[..2] } else { &sizes }).is_ok(), "{frame:?}, blur {blur}, lens {lens:?}");
            }
        }
    }

    /// Icons out of dice: whatever a file says that passes the checks has to end in a picture.
    #[test]
    fn random_icons_are_drawn() {
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut dice = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 20) as usize % n
        };
        for round in 0..1500 {
            let mut icon = plain([0.9, 0.1, 0.3, 0.5]);
            icon.background = (dice(4) > 0).then(|| Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [1.0; 4]), (1.0, [0.1, 0.5, 0.2, 1.0])] });
            icon.groups = (0..1 + dice(3))
                .map(|_| {
                    let mut g = plain([0.2, 0.4, 0.6, 1.0]).groups.remove(0);
                    (g.blend, g.opacity, g.translucency) = (dice(28) as u32, [0.0, 0.5, 1.0][dice(3)], [0.0, 0.5, 1.0, -9e5, 9e5][dice(5)]);
                    (g.blur, g.shadow_opacity) = ([0.0, 0.01, 0.1, 1.0][dice(4)], [0.0, 1.0, 9e5][dice(3)]);
                    g.shadow = [Shadow::None, Shadow::Colored, Shadow::Neutral][dice(3)];
                    g.lens = [0; 2].map(|_| [0.0, 1.0, -1.0, 0.3, 9e5, -9e5][dice(6)]);
                    (g.edges, g.by_element, g.dark_inside, g.dark_outside) = (dice(3) > 0, dice(2) > 0, dice(2) > 0, dice(2) > 0);
                    g.layers = (0..1 + dice(3))
                        .map(|_| {
                            let mut l = g.layers[0].clone();
                            let place = |v| [-9e5, -400.0, -110.0, -3.0, 0.0, 511.7, 1020.0, 1030.0, 1130.0][v];
                            let long = |v| [1e-6, 0.3, 40.0, 700.0, 1024.0, 9e5][v];
                            l.frame = [place(dice(9)), place(dice(9)), long(dice(6)), long(dice(6))];
                            (l.glass, l.blend, l.opacity) = (dice(4) > 0, dice(28) as u32, [0.0, 0.5, 1.0][dice(3)]);
                            l.fill = (dice(4) == 0).then_some(Paint::Solid([1.3, -0.2, 0.5, 0.7]));
                            if dice(3) > 0 {
                                let d = ["M0 0h.5v1h-.5z", "M.1.1C2 0 0 2 .9.9z", "M-9-9h.1v99z", "M0 0A.5.2 9 1 1 1 1", "M3 3h1"][dice(5)].into();
                                let outline = Outline { d, even_odd: dice(2) > 0, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
                                let clips = if dice(3) == 0 { vec![outline.clone()] } else { vec![] };
                                (l.picture, l.paths) = (None, vec![Path { outline, paint: Paint::Solid([0.1, 0.2, 1.0, 0.8]), opacity: 1.0, clips }]);
                            }
                            l
                        })
                        .collect();
                    g
                })
                .collect();
            let size = Size { points: [16, 17, 32, 128][dice(4)], scale: 1 + dice(2) as u32, margin: dice(2) > 0 };
            // `draw` would make a 0 of what is no number
            let open = draw_open(&icon, &[size]).unwrap_or_else(|e| panic!("round {round}: {e:?}, {size:?} {icon:?}"));
            assert!(open[0].iter().all(|v| (-1.01..=OPEN_MOST + 0.01).contains(v)), "round {round}: {size:?} {icon:?}");
        }
    }

    #[test]
    fn open_pictures_keep_wide_colours_and_lights() {
        // glass on the red that only Display P3 has, and white, whose edge lines are brighter than white
        let red = [1.0930, -0.2267, -0.1501, 1.0];
        let mut icon = plain([1.0; 4]);
        icon.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, red)] });
        let layer = &mut icon.groups[0].layers[0];
        (layer.glass, layer.frame) = (true, [312.0, 312.0, 400.0, 400.0]);
        let size = [Size { points: 128, scale: 1, margin: true }];
        let (open, cut) = (&draw_open(&icon, &size).unwrap()[0], &draw(&icon, &size).unwrap()[0]);
        let at = |x: usize, y: usize| 4 * (y * 128 + x);
        assert!(open[at(24, 64) + 1] < -0.15 && cut[at(24, 64) + 1] == 0, "{:?}", &open[at(24, 64)..][..4]);
        let most = open.iter().fold(0.0f32, |a, &b| a.max(b));
        assert!(most > 1.03 && most <= OPEN_MOST, "{most}");
        // cut to 8 bits it is what `draw` makes. In smaller pictures a pixel can hold cut and uncut parts, here none does.
        let large = [Size { points: 512, scale: 2, margin: true }];
        let (o, c) = (&draw_open(&icon, &large).unwrap()[0], &draw(&icon, &large).unwrap()[0]);
        for (o, c) in o.chunks(4).zip(c.chunks(4)).filter(|(o, _)| o[3] == 1.0) {
            assert!((0..3).all(|i| (o[i].clamp(0.0, 1.0) * 255.0 - c[i] as f32).abs() < 0.51), "{o:?} {c:?}");
        }
        PLAIN.store(true, std::sync::atomic::Ordering::Relaxed);
        let plain = draw_open(&icon, &size).unwrap();
        PLAIN.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(plain[0].iter().zip(open).all(|(a, b)| a.to_bits() == b.to_bits()), "another picture without AVX2");
    }

    /// Found with random catalogues: an opacity of 999999 in a group that is mixed in with dodge gave pixels that are no number.
    #[test]
    fn nothing_is_more_than_opaque() {
        let size = [Size { points: 16, scale: 1, margin: true }];
        let set: [fn(&mut Icon, f32); 6] = [
            |i, v| i.groups[0].opacity = v,
            |i, v| i.groups[0].layers[0].opacity = v,
            |i, v| i.groups[0].layers[0].paths[0].opacity = v,
            |i, v| i.groups[0].layers[0].paths[0].paint = Paint::Solid([0.5, 0.5, 0.5, v]),
            |i, v| i.groups[0].layers[0].picture = Some(Picture { width: 1, px: vec![[0.5, 0.5, 0.5, v]] }),
            |i, v| i.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.5, [0.5, 0.5, 0.5, v])] }),
        ];
        for (n, set) in set.iter().enumerate() {
            for blend in [0, 8, 14] {
                let with = |v| {
                    let mut i = plain([0.4, 0.4, 0.4, 1.0]);
                    i.groups[0].blend = blend;
                    i.groups[0].layers[0].paths = vec![Path {
                        outline: Outline { d: "M0 0h1v1h-1z".into(), even_odd: false, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] },
                        paint: Paint::Solid([0.5, 0.5, 0.5, 1.0]),
                        opacity: 1.0,
                        clips: vec![],
                    }];
                    set(&mut i, v);
                    draw_open(&i, &size)
                };
                for v in [0.0, 0.5, 1.0] {
                    assert!(with(v).unwrap()[0].iter().all(|v| v.is_finite()), "{n}, {blend}: {v}");
                }
                for v in [999999.0, 1.01, -0.01, f32::NAN] {
                    assert_eq!(with(v), Err(Error::Number), "{n}, {blend}: {v}");
                }
            }
        }
    }

    #[test]
    fn what_cant_be_drawn() {
        let size = |points| [Size { points, scale: 2, margin: true }];
        assert_eq!(draw(&plain([1.0; 4]), &size(0)), Err(Error::Size(0)));
        assert_eq!(draw(&plain([1.0; 4]), &size(1024)), Err(Error::Size(2048)));
        assert_eq!(draw(&plain([f32::NAN; 4]), &size(16)), Err(Error::Number));
        let mut i = plain([1.0; 4]);
        i.groups[0].layers[0].blend = 28;
        assert_eq!(draw(&i, &size(16)), Err(Error::Blend(28)));
        for blur in [-1.0, 1.1, 1e30, f32::NAN] {
            let mut i = plain([1.0; 4]);
            i.groups[0].blur = blur;
            assert_eq!(draw(&i, &size(16)), Err(Error::Number), "{blur}");
        }
        let mut i = plain([1.0; 4]);
        i.groups[0].layers[0].picture = Some(Picture { width: 2, px: vec![[0.0; 4]; 3] });
        assert_eq!(draw(&i, &size(16)), Err(Error::Picture));
        i.groups[0].layers[0].picture = None;
        for (width, height, v, want) in [
            (2, 2, 0.5, None),
            (2, 2, 1.1, Some(Error::Number)),
            (2, 2, f32::NAN, Some(Error::Number)),
            (2, 2, -1.0, Some(Error::Picture)),
            (0, 2, 0.5, Some(Error::Picture)),
            (1 << 40, 1 << 30, 0.5, Some(Error::Picture)),
        ] {
            let get = move |px: &mut [[f32; 4]]| {
                px.fill([0.5, 0.5, 0.5, v]);
                v >= 0.0 || v.is_nan()
            };
            i.groups[0].layers[0].later = Some(Later { width, height, get: Arc::new(get) });
            assert_eq!(draw(&i, &size(16)).err(), want, "{width} x {height}, {v}");
        }
        let mut i = plain([1.0; 4]);
        i.background = Some(Gradient::default());
        assert_eq!(draw(&i, &size(16)), Err(Error::Gradient));
        for blur in [f32::NAN, -0.1, 1e5] {
            let mut i = plain([1.0; 4]);
            i.groups[0].blur = blur;
            assert_eq!(draw(&i, &size(16)), Err(Error::Number), "{blur}");
        }
    }

    #[test]
    fn pixels_that_come_later_make_the_same_picture() {
        use std::sync::Mutex;
        let px =
            |n: usize| (0..64 * 48).map(|i| if (i / 7 + n) % 3 == 0 { [0.0; 4] } else { [0.1 * n as f32, 0.3, i as f32 / 6200.0, 0.7] }).collect::<Vec<_>>();
        let mut there = plain([0.2, 0.4, 0.9, 1.0]);
        let one = Layer { glass: true, frame: [100.0, 200.0, 700.0, 500.0], ..Default::default() };
        there.groups = vec![Group { layers: vec![one.clone(), one.clone()], ..Default::default() }, Group { layers: vec![one], ..Default::default() }];
        let (mut later, asked) = (there.clone(), Arc::new(Mutex::new(vec![])));
        for (n, (a, b)) in there.groups.iter_mut().flat_map(|g| &mut g.layers).zip(later.groups.iter_mut().flat_map(|g| &mut g.layers)).enumerate() {
            a.picture = Some(Picture { width: 64, px: px(n) });
            let (px, asked) = (px(n), asked.clone());
            let get = move |to: &mut [[f32; 4]]| {
                asked.lock().unwrap().push((n, to.iter().all(|p| *p == [0.0; 4])));
                to.copy_from_slice(&px);
                true
            };
            b.later = Some(Later { width: 64, height: 48, get: Arc::new(get) });
        }
        for points in [32, 128] {
            let size = [Size { points, scale: 1, margin: true }];
            assert!(draw(&later, &size).unwrap() == draw(&there, &size).unwrap(), "{points}");
            // each once, when it is its turn, into clear memory
            assert_eq!(std::mem::take(&mut *asked.lock().unwrap()), [(0, true), (1, true), (2, true)]);
        }
    }
}
