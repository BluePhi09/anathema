//! For comparisons and times: `draw SCENE REPEATS OUT|- SIZE...` (512 or 16@2, x behind it = without margin; plain in front = no AVX2).
//! Reads an icon from a plain text description, writes OUT-SIZE.rgba and prints the median time.

use anathema_icondraw::*;
use std::time::Instant;

fn read(text: &str) -> Option<Icon> {
    let mut icon = Icon { look: Look::Light, background: None, groups: vec![] };
    let mut lines = text.lines();
    while let Some(l) = lines.next() {
        let mut w = l.split_whitespace();
        let kind = w.next()?;
        if kind == "end" {
            return Some(icon);
        }
        let color = |n: &mut dyn FnMut() -> Option<f32>| Some([n()?, n()?, n()?, n()?]);
        let mut n = || w.next()?.parse::<f32>().ok();
        let gradient = |n: &mut dyn FnMut() -> Option<f32>, opacity: Option<&mut f32>| {
            let (from, to) = ([n()?, n()?], [n()?, n()?]);
            if let Some(o) = opacity {
                *o = n()?;
            }
            let stops = (0..n()? as usize).map(|_| Some((n()?, color(n)?))).collect::<Option<_>>()?;
            Some(Gradient { from, to, stops })
        };
        match kind {
            "bg" => icon.background = Some(gradient(&mut n, None)?),
            "group" => {
                let v: Vec<f32> = std::iter::from_fn(&mut n).collect();
                let &[blend, opacity, on, value, shadow, shadow_opacity, last, b1, b2, _] = &v[..] else { return None };
                icon.groups.push(Group {
                    blend: blend as u32,
                    opacity,
                    translucency: value,
                    blur: 0.0,
                    edges: on != 0.0,
                    by_element: false,
                    shadow: [Shadow::None, Shadow::None, Shadow::Colored, Shadow::Neutral][shadow as usize],
                    shadow_opacity,
                    dark_inside: last == 1.0,
                    dark_outside: last == 2.0,
                    lens: [b1, b2],
                    layers: vec![],
                });
            }
            "layer" => {
                let v: Vec<f32> = (0..9).map_while(|_| n()).collect();
                let &[kind, x, y, width, height, vw, vh, blend, opacity] = &v[..] else { return None };
                let fill = match w.next()? {
                    "own" => None,
                    "solid" => Some(Paint::Solid(color(&mut || w.next()?.parse().ok())?)),
                    _ => Some(Paint::Gradient(gradient(&mut || w.next()?.parse().ok(), None)?)),
                };
                let layer = Layer {
                    glass: kind == 1.0,
                    frame: [x, y, width, height],
                    view: [vw, vh],
                    mirrored: false,
                    blend: blend as u32,
                    opacity,
                    fill,
                    ..Default::default()
                };
                icon.groups.last_mut()?.layers.push(layer);
            }
            "path" => {
                let even_odd = n()? != 0.0;
                let mut opacity = 1.0;
                let paint = match w.next()? {
                    "s" => Paint::Solid(color(&mut || w.next()?.parse().ok())?),
                    _ => Paint::Gradient(gradient(&mut || w.next()?.parse().ok(), Some(&mut opacity))?),
                };
                icon.groups.last_mut()?.layers.last_mut()?.paths.push(Path {
                    outline: Outline { d: lines.next()?.into(), even_odd, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] },
                    paint,
                    opacity,
                    clips: vec![],
                });
            }
            _ => return None,
        }
    }
    None
}

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    if a.first().is_some_and(|a| a == "plain") {
        a.remove(0);
        PLAIN.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let size = |s: &String| {
        let (points, scale) = s.trim_end_matches('x').split_once('@').unwrap_or((s.trim_end_matches('x'), "1"));
        Size { points: points.parse().unwrap(), scale: scale.parse().unwrap(), margin: !s.ends_with('x') }
    };
    let sizes: Vec<Size> = a[3..].iter().map(size).collect();
    let icon = read(&std::fs::read_to_string(&a[0]).unwrap()).expect("a scene");
    let t = Instant::now();
    let mut pictures = draw(&icon, &sizes).unwrap();
    let first = t.elapsed().as_secs_f64() * 1e3;
    let mut times: Vec<f64> = (0..a[1].parse().unwrap())
        .map(|_| {
            let t = Instant::now();
            pictures = draw(&icon, &sizes).unwrap();
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    times.sort_by(f64::total_cmp);
    println!("{} {}: first {first:.2} ms, then {:.2} ms", a[0], a[3..].join(" "), times.get(times.len() / 2).unwrap_or(&first));
    if a[2] != "-" {
        for (name, p) in a[3..].iter().zip(&pictures) {
            std::fs::write(format!("{}-{name}.rgba", a[2]), p).unwrap();
        }
    }
}
