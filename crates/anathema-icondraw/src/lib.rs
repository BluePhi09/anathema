//! Draws a layered glass icon on the processor, without a graphics card and without anything of macOS.
//!
//! macOS' own service needs 0.15 to 4 s for one picture on a PC without a graphics driver, one picture at a time. This
//! draws an icon once, on a canvas of 256, 512 or 1024 pixels, and scales every wanted size down from it, which is also
//! how macOS' sizes relate to each other. The numbers of the effects (`paint::look`) were fitted to pictures macOS drew.
//!
//! Lengths called units are those of a canvas of 1024, on which the rounded square covers 100 to 924.
//!
//! Icons are independent of each other: draw several at once from several threads.

mod frame;
mod paint;
mod plane;
mod shape;

pub use plane::PLAIN;

/// Red, green, blue (sRGB, may lie outside 0 to 1 for colours sRGB doesn't have) and alpha, not multiplied by it.
pub type Color = [f32; 4];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gradient {
    pub from: [f32; 2],
    pub to: [f32; 2],
    /// Where (0 to 1, ascending) and which colour.
    pub stops: Vec<(f32, Color)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    Solid(Color),
    /// Its points are in the coordinates of the path; as the fill of a whole layer, 0 to 1 across what the layer draws.
    Gradient(Gradient),
}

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

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub glass: bool,
    /// Left, top, width, height on the square, which is 1024 wide here.
    pub frame: [f32; 4],
    /// Width and height of the drawing's own coordinates.
    pub view: [f32; 2],
    pub blend: u32,
    pub opacity: f32,
    /// Replaces the paths' own colours.
    pub fill: Option<Paint>,
    pub paths: Vec<Path>,
    /// Fills the frame, under the paths.
    pub picture: Option<Picture>,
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
    pub shadow: Shadow,
    pub shadow_opacity: f32,
    /// The glass edge is dark inside, not outside.
    pub dark_inside: bool,
    /// Amount and height of the bend at the glass edge, as parts of the group's shorter side.
    pub lens: [f32; 2],
    pub layers: Vec<Layer>,
}

/// An icon in one look, from back to front.
#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    /// 0 to 1 across the rounded square; only its course from top to bottom is drawn. None for a finished picture.
    pub background: Option<Gradient>,
    pub groups: Vec<Group>,
}

impl Icon {
    /// The icon of an app that has only a finished picture without a margin: macOS cuts it to the rounded square and adds the
    /// light at its rim and the shadow, but leaves its colours alone. The picture has to be opaque and as high as wide.
    pub fn finished(picture: Picture) -> Self {
        let layer = Layer {
            glass: false,
            frame: [0.0, 0.0, 1024.0, 1024.0],
            view: [1.0; 2],
            blend: 0,
            opacity: 1.0,
            fill: None,
            paths: vec![],
            picture: Some(picture),
        };
        let group = Group {
            blend: 0,
            opacity: 1.0,
            translucency: 0.0,
            shadow: Shadow::None,
            shadow_opacity: 0.0,
            dark_inside: false,
            lens: [0.0; 2],
            layers: vec![layer],
        };
        Icon { background: None, groups: vec![group] }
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
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Size(n) => write!(f, "no pictures of {n} pixels"),
            Error::Blend(n) => write!(f, "blend mode {n} isn't known"),
            Error::Path(d) => write!(f, "a path isn't understood: {d}"),
            Error::Gradient => write!(f, "a gradient without colours"),
            Error::Number => write!(f, "a number out of range"),
            Error::Picture => write!(f, "a picture without pixels or with an uneven last row"),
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
}

/// Draws `icon` in each of `sizes`. A picture is `pixels() * pixels() * 4` bytes: red, green, blue, alpha, 8 bits each, sRGB,
/// multiplied by alpha, rows from the top without padding.
///
/// All sizes in one call cost little more than the largest alone.
pub fn draw(icon: &Icon, sizes: &[Size]) -> Result<Vec<Vec<u8>>, Error> {
    if let Some(s) = sizes.iter().find(|s| !(1..=1024).contains(&s.pixels())) {
        return Err(Error::Size(s.pixels()));
    }
    // without the margin the square gets 1024/824 times as many pixels
    let need = |s: &Size| if s.margin { s.pixels() } else { s.pixels() * 5 / 4 };
    // one canvas for all sizes with the same edge lines; those for the small ones are small
    let mut all = vec![vec![]; sizes.len()];
    let mut left: Vec<usize> = (0..sizes.len()).collect();
    while let Some(&first) = left.first() {
        let lines = paint::Lines::of(&sizes[first]);
        let (now, later): (Vec<usize>, Vec<usize>) = left.iter().partition(|&&i| paint::Lines::of(&sizes[i]) == lines);
        let these: Vec<Size> = now.iter().map(|&i| sizes[i]).collect();
        let side = these.iter().map(need).max().unwrap_or(0).next_power_of_two().clamp(256, 1024) as usize;
        let mut canvas = paint::Canvas::new(side, lines);
        canvas.draw(icon)?;
        for (i, picture) in now.into_iter().zip(canvas.pictures(&these)) {
            all[i] = picture;
        }
        left = later;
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
        assert_eq!(draw(&grey, &[size]).unwrap()[0][4 * (64 * 128 + 64)], 105, "a layered one is a little brighter");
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

    #[test]
    fn what_cant_be_drawn() {
        let size = |points| [Size { points, scale: 2, margin: true }];
        assert_eq!(draw(&plain([1.0; 4]), &size(0)), Err(Error::Size(0)));
        assert_eq!(draw(&plain([1.0; 4]), &size(1024)), Err(Error::Size(2048)));
        assert_eq!(draw(&plain([f32::NAN; 4]), &size(16)), Err(Error::Number));
        let mut i = plain([1.0; 4]);
        i.groups[0].layers[0].blend = 8;
        assert_eq!(draw(&i, &size(16)), Err(Error::Blend(8)));
        let mut i = plain([1.0; 4]);
        i.groups[0].layers[0].picture = Some(Picture { width: 2, px: vec![[0.0; 4]; 3] });
        assert_eq!(draw(&i, &size(16)), Err(Error::Picture));
        let mut i = plain([1.0; 4]);
        i.background = Some(Gradient::default());
        assert_eq!(draw(&i, &size(16)), Err(Error::Gradient));
    }
}
