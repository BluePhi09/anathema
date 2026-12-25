//! The drawings inside layered icons: SVG as far as the icons of 27.3 use it. Whatever isn't known here is an error, so that
//! an icon is left to macOS and never drawn without a part of it.

use anathema_icondraw::{Color, Gradient, Outline, Paint, Path};
use anyhow::{bail, ensure, Context, Result};
use std::collections::HashMap;

/// Tags inside each other and shapes in one drawing; the largest of 27.3 have 6 and about 200.
const DEPTH: usize = 32;
const SHAPES: usize = 10_000;

type Matrix = [f64; 6];
const ONE: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// First `b`, then `a`.
fn times([a, b, c, d, e, f]: Matrix, [p, q, r, s, t, u]: Matrix) -> Matrix {
    [a * p + c * q, b * p + d * q, a * r + c * s, b * r + d * s, a * t + c * u + e, b * t + d * u + f]
}

#[derive(Default)]
struct Node<'a> {
    tag: &'a str,
    attrs: Vec<(&'a str, &'a str)>,
    children: Vec<usize>,
}

impl<'a> Node<'a> {
    fn get(&self, name: &str) -> Option<&'a str> {
        self.attrs.iter().find(|a| a.0 == name).map(|a| a.1)
    }
    /// Only these may be there, next to those that change nothing.
    fn only(&self, known: &[&str]) -> Result<()> {
        const NOTHING: [&str; 8] = ["id", "class", "style", "data-name", "version", "xml:space", "enable-background", "xml:id"];
        for (k, _) in &self.attrs {
            ensure!(known.contains(k) || NOTHING.contains(k) || k.starts_with("xmlns") || STYLE.contains(k), "<{} {k}=> isn't known", self.tag);
        }
        Ok(())
    }
    fn number(&self, name: &str) -> Result<f64> {
        self.get(name).map_or(Ok(0.0), number)
    }
}

/// What can stand as an attribute, in `style` or in a class.
const STYLE: [&str; 18] = [
    "fill", "fill-rule", "fill-opacity", "opacity", "clip-path", "clip-rule", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin",
    "stroke-miterlimit", "stop-color", "stop-opacity", "overflow", "isolation", "enable-background", "mask", "filter",
];

fn number(s: &str) -> Result<f64> {
    let v: f64 = s.trim().trim_end_matches("px").parse().with_context(|| format!("{:?} is no number", s.chars().take(20).collect::<String>()))?;
    ensure!(v.abs() < 1e7, "a number out of range");
    Ok(v)
}

fn share(s: &str) -> Result<f32> {
    Ok(match s.trim().strip_suffix('%') {
        Some(p) => number(p)? / 100.0,
        None => number(s)?,
    }
    .clamp(0.0, 1.0) as f32)
}

fn numbers(s: &str) -> Result<Vec<f64>> {
    s.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|v| !v.is_empty()).map(number).collect()
}

fn color(s: &str) -> Result<Color> {
    let h = match s.trim() {
        "white" => "fff",
        "black" => "000",
        s => s.strip_prefix('#').with_context(|| format!("the colour {s:?} isn't known"))?,
    };
    ensure!(h.is_ascii() && matches!(h.len(), 3 | 6), "a colour of {} digits", h.len());
    let one = h.len() / 3;
    let mut c = [1.0; 4];
    for (i, c) in c[..3].iter_mut().enumerate() {
        let v = u8::from_str_radix(&h[i * one..(i + 1) * one], 16).context("no colour")?;
        *c = if one == 1 { v * 17 } else { v } as f32 / 255.0;
    }
    Ok(c)
}

fn matrix(s: &str) -> Result<Matrix> {
    let mut m = ONE;
    let mut rest = s.trim();
    while !rest.is_empty() {
        let (name, after) = rest.split_once('(').context("no transform")?;
        let (args, after) = after.split_once(')').context("no transform")?;
        let v = numbers(args)?;
        let next = match (name.trim(), &v[..]) {
            ("matrix", &[a, b, c, d, e, f]) => [a, b, c, d, e, f],
            ("translate", &[x]) => [1.0, 0.0, 0.0, 1.0, x, 0.0],
            ("translate", &[x, y]) => [1.0, 0.0, 0.0, 1.0, x, y],
            ("scale", &[x]) => [x, 0.0, 0.0, x, 0.0, 0.0],
            ("scale", &[x, y]) => [x, 0.0, 0.0, y, 0.0, 0.0],
            ("rotate", &[a]) => {
                let (s, c) = a.to_radians().sin_cos();
                [c, s, -s, c, 0.0, 0.0]
            }
            (n, _) => bail!("the transform {n} isn't known"),
        };
        m = times(m, next);
        rest = after.trim_start_matches(|c: char| c == ',' || c.is_ascii_whitespace());
    }
    Ok(m)
}

/// The name in `url(#name)`.
fn target(s: &str) -> Result<&str> {
    s.trim().strip_prefix("url(#").and_then(|s| s.strip_suffix(')')).with_context(|| format!("{s:?} names nothing"))
}

/// What a tag takes over from those around it.
#[derive(Clone)]
struct State<'a> {
    fill: &'a str,
    fill_opacity: f32,
    rule: &'a str,
    clip_rule: &'a str,
    stroke: &'a str,
    width: &'a str,
    cap: &'a str,
    opacity: f32,
    map: Matrix,
    clips: Vec<Outline>,
}

struct Drawing<'a> {
    nodes: Vec<Node<'a>>,
    ids: HashMap<&'a str, usize>,
    classes: HashMap<&'a str, Vec<(&'a str, &'a str)>>,
}

fn declarations(s: &str) -> impl Iterator<Item = (&str, &str)> {
    s.split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim(), v.trim()))
}

impl<'a> Drawing<'a> {
    fn new(text: &'a str) -> Result<Self> {
        let mut d = Drawing { nodes: vec![Node::default()], ids: HashMap::new(), classes: HashMap::new() };
        let mut open = vec![0usize];
        let mut rest = text;
        while let Some(i) = rest.find('<') {
            let words = &rest[..i];
            if d.nodes[open[open.len() - 1]].tag == "style" {
                d.classes(words)?;
            }
            rest = &rest[i..];
            let past = |s: &'a str, end: &str| s.find(end).map(|i| &s[i + end.len()..]).context("the drawing ends too early");
            if rest.starts_with("<!--") {
                rest = past(rest, "-->")?;
            } else if rest.starts_with("<?") {
                rest = past(rest, "?>")?;
            } else if let Some(r) = rest.strip_prefix("<![CDATA[") {
                let after = past(r, "]]>")?;
                if d.nodes[open[open.len() - 1]].tag == "style" {
                    d.classes(&r[..r.len() - after.len() - 3])?;
                }
                rest = after;
            } else if rest.starts_with("<!") {
                ensure!(!rest[..rest.find('>').context("the drawing ends too early")?].contains('['), "names of its own in the drawing");
                rest = past(rest, ">")?;
            } else if rest.starts_with("</") {
                ensure!(open.len() > 1, "a tag ends that never began");
                open.pop();
                rest = past(rest, ">")?;
            } else {
                rest = d.tag(&rest[1..], &mut open)?;
            }
        }
        ensure!(open.len() == 1, "the drawing ends too early");
        Ok(d)
    }

    /// Reads one tag, from behind its `<`; gives what follows it.
    fn tag(&mut self, s: &'a str, open: &mut Vec<usize>) -> Result<&'a str> {
        let end = |s: &str| s.find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '>' | '/')).context("the drawing ends too early");
        let (tag, mut rest) = s.split_at(end(s)?);
        let mut node = Node { tag, ..Node::default() };
        let more = loop {
            rest = rest.trim_start();
            if let Some(r) = rest.strip_prefix("/>") {
                rest = r;
                break false;
            }
            if let Some(r) = rest.strip_prefix('>') {
                rest = r;
                break true;
            }
            let (name, r) = rest.split_at(end(rest)?);
            let r = r.trim_start().strip_prefix('=').context("a tag that isn't understood")?.trim_start();
            let quote = r.chars().next().filter(|c| matches!(c, '"' | '\'')).context("a tag that isn't understood")?;
            let (value, r) = r[1..].split_once(quote).context("the drawing ends too early")?;
            ensure!(!name.is_empty() && !value.contains('&'), "a tag that isn't understood");
            node.attrs.push((name, value));
            rest = r;
        };
        ensure!(open.len() < DEPTH && self.nodes.len() < SHAPES, "too much in one drawing");
        let i = self.nodes.len();
        if let Some(id) = node.get("id") {
            self.ids.insert(id, i);
        }
        self.nodes.push(node);
        self.nodes[open[open.len() - 1]].children.push(i);
        if more {
            open.push(i);
        }
        Ok(rest)
    }

    fn classes(&mut self, css: &'a str) -> Result<()> {
        for rule in css.split('}') {
            let Some((names, body)) = rule.split_once('{') else {
                ensure!(rule.trim().is_empty(), "a style that isn't understood");
                continue;
            };
            for n in names.split(',') {
                let n = n.trim().strip_prefix('.').filter(|n| !n.contains(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_'));
                self.classes.entry(n.context("a style that isn't understood")?).or_default().extend(declarations(body));
            }
        }
        Ok(())
    }

    /// The style of a tag, what counts more behind.
    fn style(&self, n: &Node<'a>) -> Result<Vec<(&'a str, &'a str)>> {
        let mut out: Vec<_> = n.attrs.iter().filter(|a| STYLE.contains(&a.0)).copied().collect();
        for c in n.get("class").unwrap_or("").split_ascii_whitespace() {
            out.extend(self.classes.get(c).into_iter().flatten().copied());
        }
        out.extend(declarations(n.get("style").unwrap_or("")));
        Ok(out)
    }

    fn state(&self, n: &Node<'a>, outer: &State<'a>, depth: usize) -> Result<State<'a>> {
        let mut s = outer.clone();
        if let Some(t) = n.get("transform") {
            s.map = times(s.map, matrix(t)?);
        }
        let (mut clip, mut opacity) = (None, 1.0);
        for (k, v) in self.style(n)? {
            match k {
                "fill" => s.fill = v,
                "fill-opacity" => s.fill_opacity = share(v)?,
                "fill-rule" => s.rule = v,
                "clip-rule" => s.clip_rule = v,
                "stroke" => s.stroke = v,
                "stroke-width" => s.width = v,
                "stroke-linecap" => s.cap = v,
                "opacity" => opacity = share(v)?,
                "clip-path" => clip = Some(v).filter(|v| *v != "none"),
                // an icon's drawing isn't cut off at its edges here, and these change nothing about a single shape
                "overflow" | "isolation" | "enable-background" | "stroke-miterlimit" | "stroke-linejoin" => {}
                _ if v == "none" => {}
                _ => bail!("the style {k} isn't known"),
            }
        }
        s.opacity *= opacity;
        if let Some(c) = clip {
            let id = target(c)?;
            let c = &self.nodes[*self.ids.get(id).with_context(|| format!("no {id}"))?];
            ensure!(c.tag == "clipPath" && c.get("transform").is_none(), "something else to cut with");
            c.only(&["clipPathUnits"])?;
            ensure!(c.get("clipPathUnits").is_none_or(|u| u == "userSpaceOnUse"), "a clip in other units");
            let &[shape] = &c.children[..] else { bail!("a clip of {} shapes", c.children.len()) };
            let plain = State { opacity: 1.0, clips: vec![], ..s.clone() };
            let (mut at, mut inner) = (shape, plain);
            for _ in depth..DEPTH {
                let n = &self.nodes[at];
                inner = self.state(n, &inner, depth + 1)?;
                ensure!(inner.clips.is_empty(), "a clip in a clip");
                if n.tag != "use" {
                    break;
                }
                at = self.used(n)?;
            }
            let d = self.outline(&self.nodes[at])?.context("something else to cut with")?;
            s.clips.push(outline(d, inner.clip_rule, inner.map)?);
        }
        Ok(s)
    }

    fn used(&self, n: &Node<'a>) -> Result<usize> {
        n.only(&["xlink:href", "href", "x", "y", "width", "height"])?;
        ensure!(n.number("x")? == 0.0 && n.number("y")? == 0.0, "something used elsewhere");
        let id = n.get("xlink:href").or(n.get("href")).and_then(|h| h.strip_prefix('#')).context("something used that isn't there")?;
        self.ids.get(id).copied().with_context(|| format!("no {id}"))
    }

    /// The outline of a shape, None for another tag.
    fn outline(&self, n: &Node<'a>) -> Result<Option<String>> {
        let v = |k: &str| n.number(k);
        let round = |x: f64, y: f64, rx: f64, ry: f64| format!("M{} {y}A{rx} {ry} 0 1 1 {} {y}A{rx} {ry} 0 1 1 {} {y}z", x - rx, x + rx, x - rx);
        Ok(Some(match n.tag {
            "path" => {
                n.only(&["d", "transform"])?;
                n.get("d").unwrap_or("").into()
            }
            "rect" => {
                n.only(&["x", "y", "width", "height", "rx", "ry", "transform"])?;
                let (x, y, w, h) = (v("x")?, v("y")?, v("width")?, v("height")?);
                let rx = v(if n.get("rx").is_some() { "rx" } else { "ry" })?.min(w / 2.0);
                let ry = v(if n.get("ry").is_some() { "ry" } else { "rx" })?.min(h / 2.0);
                if rx > 0.0 && ry > 0.0 {
                    let (l, t, r, b) = (x + rx, y + ry, x + w - rx, y + h - ry);
                    let a = format!("A{rx} {ry} 0 0 1");
                    format!("M{l} {y}H{r}{a} {} {t}V{b}{a} {r} {}H{l}{a} {x} {b}V{t}{a} {l} {y}z", x + w, y + h)
                } else {
                    format!("M{x} {y}h{w}v{h}H{x}z")
                }
            }
            "circle" => {
                n.only(&["cx", "cy", "r", "transform"])?;
                round(v("cx")?, v("cy")?, v("r")?, v("r")?)
            }
            "ellipse" => {
                n.only(&["cx", "cy", "rx", "ry", "transform"])?;
                round(v("cx")?, v("cy")?, v("rx")?, v("ry")?)
            }
            "polygon" => {
                n.only(&["points", "transform"])?;
                let p = numbers(n.get("points").unwrap_or(""))?;
                ensure!(p.len() % 2 == 0 && !p.is_empty(), "a polygon with half a point");
                p.chunks_exact(2).enumerate().map(|(i, p)| format!("{}{} {}", if i == 0 { 'M' } else { 'L' }, p[0], p[1])).collect::<String>() + "z"
            }
            _ => return Ok(None),
        }))
    }

    /// Paints `node` and what is in it.
    fn paint(&self, node: usize, outer: &State<'a>, depth: usize, out: &mut Vec<Path>) -> Result<()> {
        let n = &self.nodes[node];
        // what is `use`d could contain the `use`
        ensure!(depth < DEPTH && out.len() < SHAPES, "too much in one drawing");
        match n.tag {
            "defs" | "style" | "title" | "desc" | "clipPath" | "linearGradient" | "radialGradient" | "mask" => return Ok(()),
            _ => {}
        }
        let s = self.state(n, outer, depth)?;
        match n.tag {
            "g" => n.only(&["transform"])?,
            "use" => return self.paint(self.used(n)?, &s, depth + 1, out),
            "line" => {
                n.only(&["x1", "y1", "x2", "y2", "transform"])?;
                if s.stroke != "none" {
                    let (x, y, dx, dy) = (n.number("x1")?, n.number("y1")?, n.number("x2")? - n.number("x1")?, n.number("y2")? - n.number("y1")?);
                    let (r, long) = (number(s.width)? / 2.0, dx.hypot(dy));
                    ensure!(s.cap == "round" && long > 0.0, "a line with other ends");
                    let (u, v) = (-dy / long * r, dx / long * r);
                    let d = format!("M{} {}A{r} {r} 0 0 1 {} {}l{dx} {dy}A{r} {r} 0 0 1 {} {}z", x + u, y + v, x - u, y - v, x + dx + u, y + dy + v);
                    out.push(Path { outline: outline(d, "nonzero", s.map)?, paint: Paint::Solid(color(s.stroke)?), opacity: s.opacity, clips: s.clips });
                }
                return Ok(());
            }
            _ => {
                let d = self.outline(n)?.with_context(|| format!("<{}> isn't known", n.tag))?;
                ensure!(s.stroke == "none", "an outline that is drawn");
                if s.fill != "none" {
                    let paint = if s.fill.starts_with("url") { Paint::Gradient(self.gradient(target(s.fill)?)?) } else { Paint::Solid(color(s.fill)?) };
                    out.push(Path { outline: outline(d, s.rule, s.map)?, paint, opacity: s.opacity * s.fill_opacity, clips: s.clips });
                }
                return Ok(());
            }
        }
        n.children.iter().try_for_each(|&c| self.paint(c, &s, depth + 1, out))
    }

    fn gradient(&self, id: &str) -> Result<Gradient> {
        let n = &self.nodes[*self.ids.get(id).with_context(|| format!("no {id}"))?];
        ensure!(n.tag == "linearGradient", "the paint <{}> isn't known", n.tag);
        n.only(&["x1", "y1", "x2", "y2", "gradientUnits", "gradientTransform"])?;
        ensure!(n.get("gradientUnits") == Some("userSpaceOnUse"), "a gradient in other units");
        let (x, y) = (n.number("x1")?, n.number("y1")?);
        let (dx, dy) = (n.number("x2")? - x, n.number("y2")? - y);
        let [a, b, c, d, e, f] = n.get("gradientTransform").map_or(Ok(ONE), matrix)?;
        let (area, long) = (a * d - b * c, dx * dx + dy * dy);
        ensure!(area.abs() > 1e-9 && long > 0.0, "a gradient without length");
        // how fast it changes, across and down: a transform that isn't the same in all directions turns that
        let (u, v) = (dx / long, dy / long);
        let (u, v) = ((d * u - b * v) / area, (a * v - c * u) / area);
        let from = [a * x + c * y + e, b * x + d * y + f];
        let to = [from[0] + u / (u * u + v * v), from[1] + v / (u * u + v * v)];
        let mut stops: Vec<(f32, Color)> = vec![];
        for &i in &n.children {
            let s = &self.nodes[i];
            ensure!(s.tag == "stop", "<{}> in a gradient", s.tag);
            s.only(&["offset"])?;
            let mut c = [0.0, 0.0, 0.0, 1.0];
            let mut opacity = 1.0;
            for (k, v) in self.style(s)? {
                match k {
                    "stop-color" => c = color(v)?,
                    "stop-opacity" => opacity = share(v)?,
                    _ => bail!("the style {k} isn't known"),
                }
            }
            c[3] = opacity;
            // one that lies before the last one counts as lying there
            let at = share(s.get("offset").unwrap_or("0"))?.max(stops.last().map_or(0.0, |s| s.0));
            stops.push((at, c));
        }
        ensure!(!stops.is_empty(), "a gradient without colours");
        Ok(Gradient { from: from.map(|v| v as f32), to: to.map(|v| v as f32), stops })
    }
}

fn outline(d: String, rule: &str, map: Matrix) -> Result<Outline> {
    ensure!(matches!(rule, "evenodd" | "nonzero"), "the rule {rule} isn't known");
    Ok(Outline { d, even_odd: rule == "evenodd", transform: map.map(|v| v as f32) })
}

/// The size of a drawing's own coordinates and what it paints, from back to front.
pub fn read(text: &str) -> Result<([f32; 2], Vec<Path>)> {
    let d = Drawing::new(text)?;
    let &[root] = &d.nodes[0].children[..] else { bail!("not one drawing") };
    let n = &d.nodes[root];
    ensure!(n.tag == "svg", "<{}> is no drawing", n.tag);
    n.only(&["viewBox", "x", "y", "width", "height", "preserveAspectRatio"])?;
    let view = match n.get("viewBox") {
        Some(v) => numbers(v)?,
        None => vec![0.0, 0.0, n.number("width")?, n.number("height")?],
    };
    let &[x, y, w, h] = &view[..] else { bail!("a view of {} numbers", view.len()) };
    ensure!(w > 0.0 && h > 0.0, "a view without size");
    let plain = State {
        fill: "#000",
        fill_opacity: 1.0,
        rule: "nonzero",
        clip_rule: "nonzero",
        stroke: "none",
        width: "1",
        cap: "butt",
        opacity: 1.0,
        map: [1.0, 0.0, 0.0, 1.0, -x, -y],
        clips: vec![],
    };
    let s = d.state(n, &plain, 0)?;
    let mut out = vec![];
    n.children.iter().try_for_each(|&c| d.paint(c, &s, 1, &mut out))?;
    Ok(([w as f32, h as f32], out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(inside: &str) -> Path {
        let (view, mut p) = read(&format!("<svg viewBox=\"0 0 100 50\">{inside}</svg>")).unwrap();
        assert_eq!((view, p.len()), ([100.0, 50.0], 1), "{inside}");
        p.remove(0)
    }

    #[test]
    fn styles() {
        assert_eq!(one("<path d='M0 0h1v1z'/>").paint, Paint::Solid([0.0, 0.0, 0.0, 1.0]));
        let p = one("<style type='text/css'>.a{fill:#f00;opacity:.5} .b{fill-rule:evenodd}</style><g fill='#00FF00' opacity='.5'><path class='a b' style='fill:#00f' d='M0 0h1v1z'/></g>");
        assert_eq!((p.paint, p.outline.even_odd, p.opacity), (Paint::Solid([0.0, 0.0, 1.0, 1.0]), true, 0.25));
    }

    #[test]
    fn shapes() {
        assert_eq!(one("<rect x='1' y='2' width='3' height='4'/>").outline.d, "M1 2h3v4H1z");
        assert_eq!(one("<polygon points='1,2 3,4 5 6 '/>").outline.d, "M1 2L3 4L5 6z");
        assert_eq!(one("<circle cx='5' cy='6' r='2'/>").outline.d, "M3 6A2 2 0 1 1 7 6A2 2 0 1 1 3 6z");
        let l = "<line x1='10' y1='5' x2='20' y2='5' style='fill:none;stroke:#fff;stroke-width:4;stroke-linecap:round'/>";
        assert_eq!(one(l).outline.d, "M10 7A2 2 0 0 1 10 3l10 0A2 2 0 0 1 20 7z");
        assert!(read("<svg viewBox='0 0 1 1'><line x1='1' style='fill:none;'/></svg>").unwrap().1.is_empty());
    }

    #[test]
    fn a_clip_moves_with_what_it_cuts() {
        let p = one(
            "<defs><rect id='r' width='5' height='5'/></defs><clipPath id='c'><use xlink:href='#r' style='overflow:visible;'/></clipPath>
             <g transform='translate(3 4)' style='clip-path:url(#c)'><rect width='9' height='9' transform='scale(2)'/></g>",
        );
        assert_eq!(p.outline.transform, [2.0, 0.0, 0.0, 2.0, 3.0, 4.0]);
        assert_eq!((p.clips.len(), &p.clips[0].d[..], p.clips[0].transform), (1, "M0 0h5v5H0z", [1.0, 0.0, 0.0, 1.0, 3.0, 4.0]));
    }

    #[test]
    fn a_gradient_keeps_its_lines_under_a_transform() {
        let g = |t: &str| {
            let p = one(&format!(
                "<linearGradient id='g' gradientUnits='userSpaceOnUse' x1='0' y1='0' x2='10' y2='10' gradientTransform='{t}'>
                 <stop offset='0' style='stop-color:#FFFFFF'/><stop offset='1' stop-color='#000'/></linearGradient><path style='fill:url(#g)' d='M0 0h1v1z'/>"
            ));
            let Paint::Gradient(g) = p.paint else { panic!() };
            assert_eq!(g.stops.len(), 2);
            (g.from, g.to)
        };
        assert_eq!(g("translate(1 2)"), ([1.0, 2.0], [11.0, 12.0]));
        // (20, 0) and (0, 10) were on the same line of colour as (10, 5), so they still are
        let (from, to) = g("matrix(2 0 0 1 0 0)");
        let along = |x: f32, y: f32| x * (to[0] - from[0]) + y * (to[1] - from[1]);
        assert!(from == [0.0, 0.0] && (along(20.0, 0.0) - along(0.0, 10.0)).abs() < 1e-3 && (along(20.0, 10.0) - along(to[0], to[1])).abs() < 1e-3);
    }

    #[test]
    fn what_isnt_known_is_an_error() {
        for bad in [
            "<text>a</text>",
            "<path d='M0 0' filter='url(#a)'/>",
            "<path d='M0 0' newthing='1'/>",
            "<path d='M0 0' style='stroke:#fff'/>",
            "<path d='M0 0' style='mix-blend-mode:screen'/>",
            "<path d='M0 0' fill='url(#nowhere)'/>",
            "<path d='M0 0' fill='hsl(1,2,3)'/>",
            "<path d='M0 0' transform='skewX(3)'/>",
            "<g id='a'><use xlink:href='#a'/></g>",
            "<clipPath id='c'><path clip-path='url(#c)' d='M0 0'/></clipPath><path d='M0 0' clip-path='url(#c)'/>",
            "<g>",
            "</g>",
            "<path d='",
        ] {
            assert!(read(&format!("<svg viewBox='0 0 1 1'>{bad}</svg>")).is_err(), "{bad}");
        }
    }
}
