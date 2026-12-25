//! Icons made to take hours or all of the memory end with an error, soon and without having taken much.

use anathema_icondraw::*;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

struct Counted;
static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        MOST.fetch_max(NOW.fetch_add(l.size(), Relaxed) + l.size(), Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static ALL: Counted = Counted;

const RED: Paint = Paint::Solid([1.0, 0.0, 0.0, 0.5]);

fn outline(d: &str) -> Outline {
    Outline { d: d.into(), even_odd: false, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] }
}

fn path(d: &str) -> Path {
    Path { outline: outline(d), paint: RED, opacity: 1.0, clips: vec![] }
}

/// An icon of one layer of these paths.
fn icon(paths: Vec<Path>) -> Icon {
    let mut i = Icon::finished(Picture { width: 1, px: vec![] });
    let l = &mut i.groups[0].layers[0];
    (l.picture, l.paths, l.view) = (None, paths, [1024.0; 2]);
    i.background = Some(Gradient { from: [0.0; 2], to: [0.0, 1.0], stops: vec![(0.0, [0.5, 0.5, 0.5, 1.0])] });
    i
}

const FULL: &str = "M0 0h1024v1024h-1024z";
const LARGE: Size = Size { points: 512, scale: 2, margin: true };

fn glass(layers: usize, groups: usize) -> Icon {
    let mut i = icon(vec![path(FULL)]);
    let g = &mut i.groups[0];
    (g.edges, g.by_element, g.blur, g.translucency, g.lens, g.shadow, g.shadow_opacity) = (true, true, 1.0, 0.5, [0.5, 1.0], Shadow::Colored, 1.0);
    g.layers[0].glass = true;
    g.layers = vec![g.layers[0].clone(); layers];
    i.groups = vec![i.groups[0].clone(); groups];
    i
}

/// `n` squares, each in `deep` groups through a mask.
fn masked(n: usize, deep: usize) -> Icon {
    let one = (0..deep).fold(path(FULL), |p, _| Path { paint: Paint::Group(vec![p], Some(Mask(vec![path(FULL)]))), ..path(FULL) });
    icon(vec![one; n])
}

fn round(n: usize) -> Icon {
    let stops = vec![(0.0, [1.0; 4]), (1.0, [0.0; 4])];
    let r = Radial { center: [512.0; 2], radius: 500.0, focus: [400.0; 2], transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], stops };
    icon(vec![Path { paint: Paint::Radial(r), ..path(FULL) }; n])
}

/// Nothing but shadows.
fn shadows(layers: usize, groups: usize) -> Icon {
    let mut i = glass(layers, groups);
    i.groups.iter_mut().for_each(|g| (g.edges, g.blur, g.lens) = (false, 0.0, [0.0; 2]));
    i
}

fn dear() -> Vec<(&'static str, Icon)> {
    let curves = |n: usize| icon(vec![path(&format!("M0 0{}", "C1024 1024 0 1024 1024 0S0 0 0 0".repeat(n)))]);
    let mut clipped = path("M0 0h9v9h-9z");
    clipped.clips = vec![outline(&format!("M0 0{}", "h900v1h-900v1".repeat(5_000)))];
    let mut colours = path(FULL);
    colours.paint = Paint::Gradient(Gradient { from: [0.0; 2], to: [1.0, 1.0], stops: (0..1_000_000).map(|i| (i as f32 / 1e6, [0.5; 4])).collect() });
    let piece = |i: i32| format!("M{} {}h900v900h-900z", i * 7919 % 1024 - 400, i * 31 % 97);
    let pieces = |n: i32| icon(vec![path(&(0..n).map(piece).collect::<String>())]);
    let mut blended = icon(vec![path(FULL)]);
    blended.groups[0].layers[0].blend = 12;
    blended.groups[0].layers = vec![blended.groups[0].layers[0].clone(); 3_000];
    let mut unseen = glass(1, 500);
    unseen.groups.iter_mut().for_each(|g| g.opacity = 0.0);
    let mut bent = glass(60, 9);
    bent.groups.iter_mut().for_each(|g| (g.edges, g.blur) = (false, 0.0));
    // bars two pixels wide and gaps of one: nearly every pixel lies at an edge
    let teeth: String = (0..274).map(|i| format!("M{} 0h2.4854v1024h-2.4854z", i as f32 * 3.7282)).collect();
    let combs = |layers, groups| {
        let mut i = glass(layers, groups);
        for g in &mut i.groups {
            (g.blur, g.lens, g.shadow) = (0.0, [0.0; 2], Shadow::None);
            g.layers.iter_mut().for_each(|l| l.paths[0].outline.d = teeth.clone());
        }
        i
    };
    vec![
        ("5000 curves", curves(5_000)),
        ("10000 curves", curves(10_000)),
        ("a million curves", curves(1_000_000)),
        ("9990 shapes under a large clip", icon(vec![clipped; 9_990])),
        ("9000 whole squares", icon(vec![path(FULL); 9_000])),
        ("a million colours", icon(vec![colours])),
        ("3000 mixed layers", blended),
        ("200 lit elements", glass(200, 1)),
        ("500 blurred and bent groups", glass(1, 500)),
        ("9 elements in 50 groups", glass(9, 50)),
        ("500 groups nobody sees", unseen),
        ("60 bent elements in 9 groups", bent),
        ("150 panes with a shadow each", shadows(150, 1)),
        ("400 groups with a shadow", shadows(1, 400)),
        ("9000 groups through a mask", masked(9000, 1)),
        ("300 times 39 masks in each other", masked(300, 39)),
        ("9000 round gradients", round(9000)),
        ("5000 large pieces in one outline", pieces(5_000)),
        // not quite too much: what is counted has to be what it takes
        ("28 masks in each other", masked(1, 28)),
        ("150 round gradients", round(150)),
        ("4000 large pieces in one outline", pieces(4_000)),
        ("a lit comb in 50 groups", combs(1, 50)),
        ("50 lit combs", combs(50, 1)),
    ]
}

/// Slow without optimisation. In the pictures' own time limit the work has to be believed: machines differ too much for a test.
#[test]
#[ignore]
fn dear_icons_end_soon() {
    for (what, icon) in dear() {
        let before = NOW.load(Relaxed);
        MOST.store(before, Relaxed);
        let t = Instant::now();
        let r = draw_open(&icon, &[LARGE]);
        let (s, mb) = (t.elapsed().as_secs_f64(), (MOST.load(Relaxed) - before) >> 20);
        println!("{what}: {} after {s:.2} s, {mb} MB", r.as_ref().map_or_else(|e| e.to_string(), |_| "drawn".into()));
        assert!(mb <= 256, "{what} took {mb} MB");
        assert!(s < 20.0, "{what} took {s:.1} s");
        assert!(matches!(r, Ok(_) | Err(Error::Costly)), "{what}");
    }
}

/// Those that say what they need before anything is painted.
#[test]
fn too_much_is_refused() {
    for (what, icon) in dear() {
        if ["a million", "9990"].iter().any(|w| what.starts_with(w)) {
            assert_eq!(draw(&icon, &[Size { points: 16, scale: 1, margin: true }]).unwrap_err(), Error::Costly, "{what}");
        }
    }
}

#[test]
fn numbers_out_of_range_are_refused() {
    let small = Size { points: 32, scale: 2, margin: true };
    let strange = "M8,7-4,0-3,3-2..5 9,7,8,7,8,7s1-.5.1.8C3,1,5,7,8,7";
    for (view, d) in [([4.0, 1e-40], strange), ([1e-3, 1e-3], "M0 0L9e6 9e6V1z"), ([f32::NAN, 1.0], FULL)] {
        let mut i = icon(vec![path(d)]);
        i.groups[0].layers[0].view = view;
        assert_eq!(draw(&i, &[small]).unwrap_err(), Error::Number, "{view:?} {d}");
    }
}

/// What the work counted for these has to be at least for a full budget to stay below two seconds on a Haswell of 2014, where they
/// took 45, 28, 12, 172 and 71 ms.
#[test]
fn what_takes_long_is_counted() {
    let small = Size { points: 32, scale: 1, margin: true };
    let mut blended = icon(vec![path(FULL)]);
    blended.groups[0].blend = 26;
    blended.groups = vec![blended.groups[0].clone(); 10];
    let line = Gradient { from: [0.0; 2], to: [1024.0; 2], stops: vec![(0.0, [1.0; 4]), (1.0, [0.0; 4])] };
    let mut pictures = icon(vec![]);
    let l = &mut pictures.groups[0].layers[0];
    l.picture = Some(Picture { width: 2048, px: vec![[0.5; 4]; 2048 * 2048] });
    pictures.groups[0].layers = vec![l.clone(); 6];
    let square = |i: usize| path(&format!("M{} {}h12v12h-12z", i % 80 * 12, i / 80 * 12));
    for (what, icon, least) in [
        ("10 mixed groups", blended, 0.0225),
        ("30 gradients", icon(vec![Path { paint: Paint::Gradient(line), ..path(FULL) }; 30]), 0.014),
        ("8 round gradients", round(8), 0.006),
        ("6 large pictures", pictures, 0.086),
        ("6000 small squares", icon((0..6000).map(square).collect()), 0.0355),
    ] {
        let [work, _] = cost(&icon, small).unwrap();
        assert!(work >= least, "{what}: {work}");
    }
}

#[test]
fn an_ordinary_icon_costs_little() {
    let mut i = glass(3, 2);
    i.groups.iter_mut().flat_map(|g| &mut g.layers).for_each(|l| l.paths = vec![path("M262 262h500v500h-500z")]);
    let [work, room] = cost(&i, LARGE).unwrap();
    assert!((0.001..0.5).contains(&work) && (0.001..0.5).contains(&room), "{work} {room}");
}
