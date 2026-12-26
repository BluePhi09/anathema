//! The C side of `anathema_icondraw`, for the library that macOS' icon service loads (tools/m27/r273/icondraw).
//!
//! Whatever isn't known, doesn't fit or goes wrong in here, a panic too, comes back as -1 with a reason: macOS draws that
//! picture itself then.

use anathema_icondraw::{draw_open, Error, Gradient, Group, Icon, Later, Layer, Look, Paint, Shadow, Size, Tint};
use anyhow::{bail, ensure, Context, Result};
use std::borrow::Cow;
use std::ffi::{c_char, c_int, c_void};
use std::sync::Arc;

#[path = "../../anathema-media/src/icons/svg.rs"]
mod svg;

/// Bytes of a drawing's text. Those of 27.3's apps have less than 1 MB.
const MOST_TEXT: usize = 1 << 22;

#[repr(C)]
pub struct CStop {
    at: f32,
    color: [f32; 4],
}

#[repr(C)]
pub struct CPaint {
    kind: u32,
    from: [f32; 2],
    to: [f32; 2],
    n: usize,
    stops: *const CStop,
}

type Unpack = unsafe extern "C" fn(*const c_void, *mut [f32; 4]) -> c_int;

#[repr(C)]
pub struct CLayer {
    glass: u32,
    blend: u32,
    mirrored: u32,
    frame: [f32; 4],
    opacity: f32,
    fill: CPaint,
    svg: *const u8,
    svg_len: usize,
    unpack: Option<Unpack>,
    of: *const c_void,
    width: usize,
    height: usize,
}

#[repr(C)]
pub struct CGroup {
    blend: u32,
    shadow: u32,
    edges: u32,
    by_element: u32,
    dark_inside: u32,
    dark_outside: u32,
    opacity: f32,
    translucency: f32,
    blur: f32,
    shadow_opacity: f32,
    lens: [f32; 2],
    n: usize,
    layers: *const CLayer,
}

#[repr(C)]
pub struct CIcon {
    look: u32,
    tint: [f32; 4],
    background: CPaint,
    n: usize,
    groups: *const CGroup,
}

/// # Safety
/// `p` is null or has `n` elements.
unsafe fn list<'a, T>(p: *const T, n: usize, most: usize) -> Result<&'a [T]> {
    ensure!(n <= most, "a list of {n}");
    ensure!(n == 0 || !p.is_null(), "a list that isn't there");
    Ok(if n == 0 { &[] } else { std::slice::from_raw_parts(p, n) })
}

unsafe fn paint(p: &CPaint) -> Result<Option<Paint>> {
    let stops = list(p.stops, p.n, 1000)?;
    Ok(match p.kind {
        0 => None,
        1 => Some(Paint::Solid(stops.first().context("a fill without colour")?.color)),
        2 => {
            ensure!(!stops.is_empty() && stops.windows(2).all(|s| s[0].at <= s[1].at), "a gradient without order");
            Some(Paint::Gradient(Gradient { from: p.from, to: p.to, stops: stops.iter().map(|s| (s.at, s.color)).collect() }))
        }
        n => bail!("a fill of kind {n}"),
    })
}

/// The text of a drawing and the kind of its colours, from its entry of Assets.car: a head, a list and the data, mostly packed.
fn drawing(b: &[u8], most: usize) -> Result<(String, u8)> {
    ensure!(b.starts_with(b"ISTC"), "a drawing without its entry");
    let n = |o: usize| b.get(o..o + 4).map(|v| u32::from_le_bytes([v[0], v[1], v[2], v[3]]) as usize).context("the entry ends too early");
    let (list, len) = (n(168)?, n(180)?);
    let d = b.get(184 + list..).and_then(|b| b.get(12..len)).context("the entry ends too early")?;
    let mut raw = vec![];
    if d.starts_with(b"bvx") {
        lzfse_rust::LzfseRingDecoder::default().decode(&mut &d[..], &mut Room(&mut raw, most)).map_err(|e| anyhow::anyhow!("lzfse: {e}"))?;
    } else {
        ensure!(d.len() <= most, "a drawing too large");
        raw.extend(d);
    }
    Ok((String::from_utf8(raw)?, b[28] & 15))
}

/// Whether each value of a picture is a number and one that can be: icon.h promises colours up to ICON_MOST, and none of a
/// screen's colours is below -1 in sRGB. The drawing should see to it; macOS keeps the picture for weeks if it doesn't.
fn sound(px: &[f32]) -> bool {
    const LEAST: [f32; 4] = [-1.0, -1.0, -1.0, -0.001];
    const MOST: [f32; 4] = [1.201, 1.201, 1.201, 1.001];
    // without an early end, so that it is done on many at once; NaN fails both comparisons
    px.chunks(4096).all(|c| c.chunks_exact(4).fold(true, |ok, p| (0..4).fold(ok, |ok, i| ok & (p[i] >= LEAST[i]) & (p[i] <= MOST[i]))))
}

/// A few bytes can say that they are an endlessly long text.
struct Room<'a>(&'a mut Vec<u8>, usize);

impl std::io::Write for Room<'_> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if self.0.len() + b.len() > self.1 {
            return Err(std::io::Error::other("a drawing too large"));
        }
        self.0.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Pixels as the caller of icon_draw keeps them.
struct Packed(Unpack, *const c_void);

// icon_draw returns before the caller lets go of them, and it has no other threads
unsafe impl Send for Packed {}
unsafe impl Sync for Packed {}

impl Packed {
    fn unpack(&self, px: &mut [[f32; 4]]) -> bool {
        unsafe { self.0(self.1, px.as_mut_ptr()) != 0 }
    }
}

/// `text` is how much more text the drawings of the icon may have.
unsafe fn layer(l: &CLayer, text: &mut usize) -> Result<Layer> {
    let mut to = Layer { glass: l.glass != 0, mirrored: l.mirrored != 0, frame: l.frame, blend: l.blend, opacity: l.opacity, fill: paint(&l.fill)?, ..Default::default() };
    if l.svg.is_null() {
        ensure!((1..=4096).contains(&l.width) && (1..=4096).contains(&l.height), "a layer of {} x {} pixels", l.width, l.height);
        let from = Packed(l.unpack.context("a layer of nothing")?, l.of);
        to.later = Some(Later { width: l.width, height: l.height, get: Arc::new(move |px| from.unpack(px)) });
    } else {
        let (d, space) = drawing(list(l.svg, l.svg_len, MOST_TEXT)?, *text)?;
        *text -= d.len();
        (to.view, to.paths) = svg::read(&d, space)?;
    }
    Ok(to)
}

/// The colours of System Settings as macOS 27.3 hands them over, the same in light and dark icons.
const NAMED: [(Tint, [u8; 3]); 8] = [
    (Tint::Red, [224, 56, 62]),
    (Tint::Orange, [247, 130, 27]),
    (Tint::Yellow, [255, 199, 38]),
    (Tint::Green, [98, 186, 70]),
    (Tint::Blue, [0, 122, 255]),
    (Tint::Purple, [149, 61, 150]),
    (Tint::Pink, [247, 79, 158]),
    (Tint::Graphite, [152, 152, 152]),
];

/// Any other colour is somebody's own, and whether that can be drawn is up to the drawing.
fn tint(c: [f32; 4]) -> Tint {
    let is = |to: &[u8; 3]| c[3] == 1.0 && (0..3).all(|i| (c[i] * 255.0 - f32::from(to[i])).abs() < 0.1);
    NAMED.iter().find(|(_, to)| is(to)).map_or(Tint::Custom(c), |&(name, _)| name)
}

unsafe fn icon(i: &CIcon) -> Result<Icon> {
    let look = match i.look {
        0 => Look::Light,
        1 => Look::Dark,
        2 => Look::ClearLight,
        3 => Look::ClearDark,
        4 => Look::TintedLight(tint(i.tint)),
        5 => Look::TintedDark(tint(i.tint)),
        n => bail!("a look of kind {n}"),
    };
    let background = match paint(&i.background)? {
        None => None,
        Some(Paint::Gradient(g)) => Some(g),
        // as anathema-media's catalog.rs does it
        Some(Paint::Solid(c)) => Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, c)] }),
        Some(_) => bail!("a background of another kind"),
    };
    let (mut to, mut text) = (Icon { look, background, ..Default::default() }, MOST_TEXT);
    for g in list(i.groups, i.n, 100)? {
        let mut to_group = Group {
            blend: g.blend,
            opacity: g.opacity,
            translucency: g.translucency,
            blur: g.blur,
            shadow: match g.shadow {
                0 => Shadow::None,
                2 => Shadow::Colored,
                3 => Shadow::Neutral,
                n => bail!("a shadow of kind {n}"),
            },
            shadow_opacity: g.shadow_opacity,
            edges: g.edges != 0,
            by_element: g.by_element != 0,
            dark_inside: g.dark_inside != 0,
            dark_outside: g.dark_outside != 0,
            lens: g.lens,
            ..Default::default()
        };
        for l in list(g.layers, g.n, 1000)? {
            to_group.layers.push(layer(l, &mut text)?);
        }
        to.groups.push(to_group);
    }
    Ok(to)
}

/// See icon.h.
///
/// # Safety
/// The pointers in `i` and the lengths fit, and `unpack` writes as many pixels as icon.h says.
// Without unwinding a panic would end the icon service instead of costing one picture. So such a build has no icon_draw to link.
#[cfg_attr(panic = "unwind", no_mangle)]
pub unsafe extern "C" fn icon_draw(i: *const CIcon, points: u32, scale: u32, margin: u32, out: *mut f32, len: usize, why: *mut c_char, why_len: usize) -> c_int {
    let done = std::panic::catch_unwind(|| -> Result<()> {
        let size = Size { points, scale, margin: margin != 0 };
        #[cfg(feature = "test-panic")]
        if size.pixels() == 128 {
            drop(Vec::<u64>::with_capacity(usize::MAX));
        }
        #[allow(unused_mut)]
        let mut made = draw_open(&icon(i.as_ref().context("no icon")?)?, &[size])?;
        ensure!(!out.is_null() && made.len() == 1 && made[0].len() == len, "a picture of another size than wanted");
        #[cfg(feature = "test-broken")]
        if size.pixels() == 128 {
            made[0][64 * 128 * 4] = f32::NAN;
        }
        ensure!(made[0].iter().any(|&v| v != 0.0), "an empty picture");
        ensure!(sound(&made[0]), "a picture with colours that can't be");
        std::ptr::copy_nonoverlapping(made[0].as_ptr(), out, len);
        Ok(())
    });
    let one = matches!(&done, Ok(Err(e)) if matches!(e.downcast_ref(), Some(Error::Look(_))));
    let text = match done {
        Ok(Ok(())) => return 0,
        Ok(Err(e)) => Cow::Owned(format!("{e:#}")),
        Err(_) => Cow::Borrowed("the drawing gave up"), // build.sh looks for this text
    };
    if !why.is_null() && why_len > 0 {
        let n = text.len().min(why_len - 1);
        std::ptr::copy_nonoverlapping(text.as_ptr(), why.cast(), n);
        *why.add(n) = 0;
    }
    if one { -2 } else { -1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SVG: &str = r#"<svg viewBox="0 0 100 100"><path d="M10 10H90V90H10Z"/></svg>"#;

    /// A drawing as it lies in Assets.car, with colours of kind `space`.
    fn entry(data: &[u8], space: u8) -> Vec<u8> {
        let mut b = vec![0u8; 184 + 8 + 12];
        b[..4].copy_from_slice(b"ISTC");
        b[28] = space;
        b[168] = 8;
        b[180..184].copy_from_slice(&(12 + data.len() as u32).to_le_bytes());
        b.extend(data);
        b
    }

    fn packed(text: &[u8]) -> Vec<u8> {
        let mut to = vec![];
        lzfse_rust::encode_bytes(text, &mut to).unwrap();
        to
    }

    /// Draws two overlapping glass layers in a group that `with` changes, both the same but for their place.
    fn run(svg: &[u8], points: u32, len: usize, with: impl Fn(&mut CIcon, &mut CGroup, &mut CLayer)) -> (c_int, String, Vec<f32>) {
        run_at(svg, points, 1, len, with)
    }

    fn run_at(svg: &[u8], points: u32, scale: u32, len: usize, with: impl Fn(&mut CIcon, &mut CGroup, &mut CLayer)) -> (c_int, String, Vec<f32>) {
        let stops = [CStop { at: 0.0, color: [0.2, 0.4, 0.9, 1.0] }, CStop { at: 1.0, color: [0.1, 0.2, 0.5, 1.0] }];
        let fill = |kind| CPaint { kind, from: [0.5, 0.0], to: [0.5, 1.0], n: 2, stops: stops.as_ptr() };
        let mut l = CLayer { glass: 1, blend: 0, mirrored: 0, frame: [212.0, 212.0, 600.0, 600.0], opacity: 1.0, fill: fill(0), svg: svg.as_ptr(), svg_len: svg.len(), unpack: None, of: std::ptr::null(), width: 0, height: 0 };
        let mut g = CGroup {
            blend: 0,
            shadow: 3,
            edges: 1,
            by_element: 1,
            dark_inside: 0,
            dark_outside: 0,
            opacity: 1.0,
            translucency: 0.5,
            blur: 0.0,
            shadow_opacity: 0.5,
            lens: [0.0; 2],
            n: 2,
            layers: std::ptr::NonNull::dangling().as_ptr(),
        };
        let mut i = CIcon { look: 0, tint: [0.0; 4], background: fill(2), n: 1, groups: std::ptr::null() };
        with(&mut i, &mut g, &mut l);
        let l = [CLayer { frame: [412.0, 412.0, 400.0, 400.0], fill: fill(0), ..l }, l];
        if !g.layers.is_null() {
            g.layers = l.as_ptr();
        }
        i.groups = &g;
        let (mut out, mut why) = (vec![0f32; len], [0 as c_char; 200]);
        let r = unsafe { icon_draw(&i, points, scale, 1, out.as_mut_ptr(), len, why.as_mut_ptr(), 200) };
        (r, unsafe { std::ffi::CStr::from_ptr(why.as_ptr()) }.to_string_lossy().into(), out)
    }

    #[test]
    fn draws() {
        let (r, why, out) = run(&entry(SVG.as_bytes(), 1), 64, 64 * 64 * 4, |_, _, _| ());
        assert_eq!((r, &why[..]), (0, ""));
        assert_eq!((out[3], out[(32 * 64 + 32) * 4 + 3]), (0.0, 1.0), "clear in the corner, solid in the middle");
    }

    /// Contacts, iPhone Mirroring and Dictionary's bookmark where one reads from the right.
    #[test]
    fn a_turned_layer_is_the_other_way_round_in_its_place() {
        let [left, right] = ["M0 0H30V100H0Z", "M70 0H100V100H70Z"].map(|d| entry(SVG.replace("M10 10H90V90H10Z", d).as_bytes(), 1));
        let draw = |svg: &[u8], mirrored| run(svg, 64, 64 * 64 * 4, |_, _, l| (l.glass, l.mirrored) = (0, mirrored));
        let (plain, turned, other) = (draw(&left, 0), draw(&left, 1), draw(&right, 0));
        assert_eq!((turned.0, &turned.1[..]), (0, ""));
        let apart = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(apart(&plain.2, &other.2) > 0.1);
        assert!(apart(&turned.2, &other.2) < 0.01, "{}", apart(&turned.2, &other.2));
    }

    #[test]
    fn a_picture_with_colours_that_cant_be_is_refused() {
        let good = [[-0.9f32, 1.2, 0.0, 1.0], [0.0; 4]].concat().repeat(512 * 1024);
        let t = std::time::Instant::now();
        assert!(sound(&good));
        println!("0  the check of 1024 x 1024 {:?}", t.elapsed());
        let mut px = good;
        for (at, v) in [(0, f32::NAN), (4_194_303, f32::NAN), (5, f32::INFINITY), (6, f32::NEG_INFINITY), (4097, 1.3), (8, -1.1), (7, 1.1), (4_194_303, -0.1)] {
            let was = std::mem::replace(&mut px[at], v);
            assert!(!sound(&px), "{v} at {at}");
            px[at] = was;
        }
        assert!(sound(&px));
    }

    #[test]
    fn a_look_that_cant_be_drawn_costs_only_that_size() {
        let svg = entry(SVG.as_bytes(), 1);
        let dark = |points: u32, scale: u32| run_at(&svg, points, scale, ((points * scale).pow(2) * 4) as usize, |i, _, _| i.look = 1).0;
        // as macOS asks for one icon, a size at a time
        let asked = [(16, 1), (16, 2), (32, 1), (32, 2), (64, 1), (64, 2), (128, 1), (128, 2), (256, 1)];
        assert_eq!(asked.map(|(points, scale)| dark(points, scale)), [-2, -2, -2, -2, -2, 0, 0, 0, 0], "small ones stay with macOS");
        assert_eq!(run(&svg, 128, 128 * 128 * 4, |i, _, _| i.look = 6).0, -1, "no such look");
    }

    #[test]
    fn every_look_arrives() {
        let svg = entry(SVG.as_bytes(), 1);
        let draw = |points: u32, look, tint| run(&svg, points, (points * points * 4) as usize, |i, _, _| (i.look, i.tint) = (look, tint));
        let of = |(_, c): (Tint, [u8; 3])| [c[0], c[1], c[2], 255].map(|v| f32::from(v) / 255.0);
        let mut seen: Vec<Vec<f32>> = vec![];
        let all = (0..4).map(|look| (look, [0.0; 4])).chain([4, 5].into_iter().flat_map(|look| NAMED.map(|n| (look, of(n)))));
        for (look, tint) in all {
            let (r, why, out) = draw(256, look, tint);
            assert_eq!((r, &why[..]), (0, ""), "look {look} {tint:?}");
            // dark icons are drawn as light ones are, from layers of their own
            assert!(look == 1 || !seen.contains(&out), "look {look} {tint:?} is like another one");
            seen.push(out);
            // the drawing decides which sizes it leaves, and that costs only these
            let small = if look == 0 { 0 } else { -2 };
            assert_eq!(draw(32, look, tint).0, small, "look {look} {tint:?} at 32");
        }
        for own in [[0.2, 0.6, 0.4, 1.0], [0.8784, 0.2196, 0.2431, 0.5], [f32::NAN; 4]] {
            assert_eq!([4, 5].map(|look| draw(256, look, own).0), [-2; 2], "a tint of one's own {own:?}");
        }
    }

    /// A layer of 64 x 64 pixels, all of the colour `of` points to; without one it can't be unpacked.
    unsafe extern "C" fn plain(of: *const c_void, to: *mut [f32; 4]) -> c_int {
        let Some(c) = of.cast::<[f32; 4]>().as_ref() else { return 0 };
        std::slice::from_raw_parts_mut(to, 64 * 64).fill(*c);
        1
    }

    #[test]
    fn pixels_are_unpacked_by_the_caller() {
        let svg = entry(SVG.as_bytes(), 1);
        let with = |of: *const [f32; 4]| move |_: &mut CIcon, _: &mut CGroup, l: &mut CLayer| (l.svg, l.svg_len, l.unpack, l.of, l.width, l.height) = (std::ptr::null(), 0, Some(plain as Unpack), of.cast(), 64, 64);
        let draw = |c: [f32; 4]| run(&svg, 64, 64 * 64 * 4, with(&c));
        let (red, blue) = (draw([0.5, 0.0, 0.0, 0.5]), draw([0.0, 0.0, 0.5, 0.5]));
        assert_eq!((red.0, blue.0, &red.1[..]), (0, 0, ""));
        assert!(red.2 != blue.2);
        assert_eq!(draw([0.5, 0.0, 0.0, 1.5]).0, -1, "more than opaque");
        let (r, why, out) = run(&svg, 64, 64 * 64 * 4, with(std::ptr::null()));
        assert!(r == -1 && !why.is_empty() && out.iter().all(|&v| v == 0.0), "{r} {why}");
    }

    #[test]
    fn one_colour_as_background_is_a_gradient_of_one() {
        let svg = entry(SVG.as_bytes(), 1);
        let one = |kind| run(&svg, 64, 64 * 64 * 4, move |i, _, _| (i.background.kind, i.background.n) = (kind, 1));
        let (solid, gradient) = (one(1), one(2));
        assert_eq!((solid.0, &solid.1[..]), (0, ""));
        assert!(solid.2 == gradient.2 && solid.2 != run(&svg, 64, 64 * 64 * 4, |_, _, _| ()).2);
    }

    #[test]
    fn every_property_of_a_group_arrives() {
        let svg = entry(SVG.replace("<path", "<path fill=\"#3a6\"").as_bytes(), 1);
        let mut seen = vec![run(&svg, 128, 128 * 128 * 4, |_, _, _| ()).2];
        type With = fn(&mut CGroup);
        let all: [(&str, With); 11] = [
            ("blend", |g| g.blend = 1),
            ("opacity", |g| g.opacity = 0.5),
            ("translucency", |g| g.translucency = 0.9),
            ("blur", |g| (g.blur, g.translucency) = (1.0, 0.9)),
            ("shadow", |g| g.shadow = 0),
            ("shadow_opacity", |g| g.shadow_opacity = 1.0),
            ("edges", |g| g.edges = 0),
            ("by_element", |g| g.by_element = 0),
            ("dark_inside", |g| g.dark_inside = 1),
            ("lens", |g| g.lens = [1.0, 1.0]),
            ("lens outwards", |g| g.lens = [-1.0, 1.0]),
        ];
        for (name, with) in all {
            let (r, why, out) = run(&svg, 128, 128 * 128 * 4, |_, g, _| with(g));
            assert_eq!((r, &why[..]), (0, ""), "{name}");
            assert!(!seen.contains(&out), "{name} changes nothing");
            seen.push(out);
        }
        // only on white is it anything else than usual
        let white = [CStop { at: 0.0, color: [1.0; 4] }];
        let on_white = |outside| {
            run(&svg, 128, 128 * 128 * 4, |i, g, _| {
                (i.background.n, i.background.stops) = (1, white.as_ptr());
                g.dark_outside = outside;
            })
        };
        let (usual, outside) = (on_white(0), on_white(1));
        assert_eq!((usual.0, outside.0), (0, 0), "{} {}", usual.1, outside.1);
        assert!(usual.2 != outside.2, "dark_outside changes nothing");
    }

    #[test]
    fn a_drawing_in_display_p3_keeps_its_red() {
        let svg = SVG.replace("<path", "<path fill=\"#f00\"");
        let red = |space| run(&entry(svg.as_bytes(), space), 128, 128 * 128 * 4, |_, _, _| ()).2[(64 * 128 + 64) * 4..][..3].to_vec();
        let (srgb, p3) = (red(1), red(3));
        assert!(srgb[1] > -0.01 && p3[1] < srgb[1] - 0.05, "{srgb:?} {p3:?}");
    }

    #[test]
    fn reads_an_entry_of_a_catalogue() {
        let b = entry(SVG.as_bytes(), 0x13);
        assert_eq!(drawing(&b, MOST_TEXT).unwrap(), (SVG.to_string(), 3));
        for n in 0..b.len() {
            assert!(drawing(&b[..n], MOST_TEXT).is_err(), "{n} bytes of it");
        }
        let b = entry(&packed(SVG.as_bytes()), 1);
        assert_eq!(drawing(&b, MOST_TEXT).unwrap().0, SVG);
        for n in 0..b.len() {
            assert!(run(&b[..n], 64, 64 * 64 * 4, |_, _, _| ()).0 == -1, "{n} bytes of it");
        }
    }

    #[test]
    fn a_small_file_cant_say_it_is_endless() {
        let b = entry(&packed(&vec![b' '; MOST_TEXT + 1]), 1);
        assert!(b.len() < MOST_TEXT / 10);
        let e = format!("{:#}", drawing(&b, MOST_TEXT).unwrap_err());
        assert!(e.contains("too large"), "{e}");
        // nor can two layers that each stay below: run() draws two of them
        let b = entry(&packed(format!("{SVG}{}", " ".repeat(MOST_TEXT * 2 / 3)).as_bytes()), 1);
        assert!(drawing(&b, MOST_TEXT).is_ok());
        let (r, why, _) = run(&b, 64, 64 * 64 * 4, |_, _, _| ());
        assert!(r == -1 && why.contains("too large"), "{why}");
    }

    /// The processor time this thread has had, in seconds.
    fn busy() -> f64 {
        extern "C" {
            fn clock_gettime(clock: c_int, to: *mut [std::ffi::c_long; 2]) -> c_int;
        }
        let mut t = [0; 2];
        assert_eq!(unsafe { clock_gettime(if cfg!(target_os = "macos") { 16 } else { 3 }, &mut t) }, 0);
        t[0] as f64 + t[1] as f64 / 1e9
    }

    #[test]
    fn an_icon_made_to_take_hours_ends_soon() {
        let curves = "C1024 1024 0 1024 1024 0S0 0 0 0".repeat(5000);
        let zigzag: String = (0..100_000).map(|n| format!("L{} {}", n % 2 * 1024, n % 1024)).collect();
        let shapes = "<path d='M0 0H1024V1024H0Z'/>".repeat(9000);
        // Against a sound icon and in processor time: seconds alone say more about the build (6 without optimizing, 0.4 with it)
        // and about who else uses the machine.
        let time = |svg: &[u8]| {
            let t = busy();
            let (r, why, _) = run(svg, 1024, 1024 * 1024 * 4, |_, _, _| ());
            (busy() - t, r, why)
        };
        let (sound, r, _) = time(&entry(SVG.as_bytes(), 1));
        assert_eq!(r, 0);
        for inner in [format!("<path d='M0 0{curves}'/>"), format!("<path d='M0 0{zigzag}'/>"), shapes] {
            let b = entry(&packed(format!("<svg viewBox='0 0 1024 1024'>{inner}</svg>").as_bytes()), 1);
            let (took, r, why) = time(&b);
            println!("{r} {why} {took:.2} s, {:.1} times a sound one", took / sound);
            assert!(r == 0 || why.contains("more work"), "{why}");
            assert!(took < 10.0 * sound, "{took:.2} s, a sound one {sound:.2} s");
        }
    }

    #[test]
    fn leaves_the_unknown_to_macos() {
        let good = entry(SVG.as_bytes(), 1);
        let bad = |svg: &[u8], points, len, want: &str, with: fn(&mut CIcon, &mut CGroup, &mut CLayer)| {
            let (r, why, out) = run(svg, points, len, with);
            assert_eq!(r, -1, "{want} {points}");
            assert!(!why.is_empty() && why.contains(want), "{why}, not {want}");
            assert!(out.iter().all(|&v| v == 0.0), "nothing of a picture that failed");
        };
        let n = 64 * 64 * 4;
        bad(&good, 64, n, "a shadow of kind 1", |_, g, _| g.shadow = 1);
        bad(&good, 64, 64, "a picture of another size than wanted", |_, _, _| ());
        bad(&good, 0, 0, "no pictures of 0 pixels", |_, _, _| ());
        bad(&good, u32::MAX, n, "no pictures of", |_, _, _| ());
        bad(&good, 64, n, "blend mode 28", |_, g, _| g.blend = 28);
        bad(&good, 64, n, "number", |_, g, _| g.blur = f32::NAN);
        bad(&good, 64, n, "number", |_, _, l| l.frame[2] = f32::INFINITY);
        bad(&good, 64, n, "a list of 101", |i, _, _| i.n = 101);
        bad(&good, 64, n, "a list of 1001", |_, g, _| g.n = 1001);
        bad(&good, 64, n, "a list that isn't there", |_, g, _| g.layers = std::ptr::null());
        bad(&good, 64, n, "a layer of 4097 x 1 pixels", |_, _, l| (l.svg, l.width, l.height) = (std::ptr::null(), 4097, 1));
        bad(&good, 64, n, "a layer of nothing", |_, _, l| (l.svg, l.width, l.height) = (std::ptr::null(), 4096, 4096));
        bad(SVG.as_bytes(), 64, n, "a drawing without its entry", |_, _, _| ());
        bad(&entry(SVG.as_bytes(), 2), 64, n, "colours of kind 2", |_, _, _| ());
        bad(&entry(br#"<svg viewBox="0 0 9 9"><blink/></svg>"#, 1), 64, n, "", |_, _, _| ());
        bad(&entry(&[0xff; 40], 1), 64, n, "", |_, _, _| ());
    }
}
