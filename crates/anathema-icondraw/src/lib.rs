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
pub struct Path {
    /// The `d` of an SVG path.
    pub d: String,
    pub even_odd: bool,
    pub paint: Paint,
    pub opacity: f32,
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
    /// 0 to 1 across the rounded square; only its course from top to bottom is drawn.
    pub background: Gradient,
    pub groups: Vec<Group>,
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
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Size(n) => write!(f, "no pictures of {n} pixels"),
            Error::Blend(n) => write!(f, "blend mode {n} isn't known"),
            Error::Path(d) => write!(f, "a path isn't understood: {d}"),
            Error::Gradient => write!(f, "a gradient without colours"),
            Error::Number => write!(f, "a number out of range"),
        }
    }
}
impl std::error::Error for Error {}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    /// 1 to 1024.
    pub pixels: u32,
    /// With the usual empty margin, in which the shadow lies. Without it the square fills the picture.
    pub margin: bool,
}

/// Draws `icon` in each of `sizes`. A picture is `pixels * pixels * 4` bytes: red, green, blue, alpha, 8 bits each, sRGB,
/// multiplied by alpha, rows from the top without padding.
///
/// All sizes in one call cost little more than the largest alone.
pub fn draw(icon: &Icon, sizes: &[Size]) -> Result<Vec<Vec<u8>>, Error> {
    if let Some(s) = sizes.iter().find(|s| !(1..=1024).contains(&s.pixels)) {
        return Err(Error::Size(s.pixels));
    }
    // without the margin the square gets 1024/824 times as many pixels
    let need = |s: &Size| if s.margin { s.pixels } else { s.pixels * 5 / 4 };
    let side = sizes.iter().map(need).max().unwrap_or(0).next_power_of_two().clamp(256, 1024) as usize;
    let mut canvas = paint::Canvas::new(side);
    canvas.draw(icon)?;
    Ok(canvas.pictures(sizes))
}
