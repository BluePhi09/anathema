//! The drawings inside layered icons: SVG as far as the icons of 27.3 use it. Whatever isn't known here is an error, so that
//! an icon is left to macOS and never drawn without a part of it. Where macOS does something else than SVG says, this does what
//! macOS does: test icons drawn by a real Mac (27.3) showed it.

use anathema_icondraw::stroke::{bounds, stroke, Cap, Join, Stroke};
use anathema_icondraw::{Color, Gradient, Mask, Outline, Paint, Path, Radial};
use anyhow::{bail, ensure, Context, Result};
use std::cell::Cell;
use std::collections::HashMap;

/// Tags inside each other and shapes in one drawing; the largest of 27.3 have 6 and about 200.
const DEPTH: usize = 32;
const SHAPES: usize = 10_000;
/// What a visit to a tag counts, in bytes of outline.
const TAG: usize = 64;
/// How many bytes all outlines of a drawing may have, each counted as often as it is painted. No icon comes near it. Without a limit
/// a small file can `use` one long outline often enough to fill the memory.
const LONGEST: usize = 8 << 20;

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
    /// Only these may be there, next to those that change nothing, also on a real Mac.
    fn only(&self, known: &[&str]) -> Result<()> {
        const NOTHING: [&str; 8] = ["id", "class", "style", "version", "baseProfile", "role", "spreadMethod", "fr"];
        for (k, _) in &self.attrs {
            let foreign = k.contains(':') || k.starts_with("data-") || k.starts_with("aria-") || k.starts_with("xmlns");
            ensure!(known.contains(k) || foreign || NOTHING.contains(k) || STYLE.contains(k), "<{} {k}=> isn't known", self.tag);
        }
        Ok(())
    }
    fn number(&self, name: &str) -> Result<f64> {
        self.get(name).map_or(Ok(0.0), number)
    }
    fn link(&self) -> Option<&'a str> {
        self.get("xlink:href").or(self.get("href"))
    }
}

/// What can stand as an attribute, in `style` or in a class.
const STYLE: [&str; 29] = [
    "fill",
    "fill-rule",
    "fill-opacity",
    "opacity",
    "clip-path",
    "clip-rule",
    "stroke",
    "stroke-width",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-opacity",
    "stop-color",
    "stop-opacity",
    "overflow",
    "isolation",
    "enable-background",
    "mask",
    "filter",
    "color",
    "mix-blend-mode",
    "display",
    "visibility",
    "paint-order",
    "vector-effect",
    "mask-type",
    "-inkscape-stroke",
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

/// How strong something is painted. A real Mac doesn't see a percent sign here: 50% is 50, and so all of it.
fn opacity(s: &str) -> Result<f32> {
    Ok(number(s.trim().trim_end_matches('%'))?.clamp(0.0, 1.0) as f32)
}

fn numbers(s: &str) -> Result<Vec<f64>> {
    s.split(|c: char| c == ',' || c.is_ascii_whitespace()).filter(|v| !v.is_empty()).map(number).collect()
}

/// The colours that have names in CSS.
const NAMES: &str = "\
     aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure f0ffff beige f5f5dc bisque ffe4c4 black 000000 blanchedalmond ffebcd blue \
     0000ff blueviolet 8a2be2 brown a52a2a burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral ff7f50 cornflowerblue 6495ed cornsilk \
     fff8dc crimson dc143c cyan 00ffff darkblue 00008b darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkgrey a9a9a9 darkkhaki \
     bdb76b darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc darkred 8b0000 darksalmon e9967a darkseagreen 8fbc8f darkslateblue \
     483d8b darkslategray 2f4f4f darkslategrey 2f4f4f darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff dimgray 696969 dimgrey \
     696969 dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0 forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 \
     goldenrod daa520 gray 808080 green 008000 greenyellow adff2f grey 808080 honeydew f0fff0 hotpink ff69b4 indianred cd5c5c indigo 4b0082 ivory fffff0 \
     khaki f0e68c lavender e6e6fa lavenderblush fff0f5 lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080 lightcyan e0ffff \
     lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 lightgrey d3d3d3 lightpink ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue \
     87cefa lightslategray 778899 lightslategrey 778899 lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32 linen faf0e6 magenta ff00ff \
     maroon 800000 mediumaquamarine 66cdaa mediumblue 0000cd mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371 mediumslateblue 7b68ee \
     mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585 midnightblue 191970 mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 \
     navajowhite ffdead navy 000080 oldlace fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6 palegoldenrod eee8aa \
     palegreen 98fb98 paleturquoise afeeee palevioletred db7093 papayawhip ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6 \
     purple 800080 rebeccapurple 663399 red ff0000 rosybrown bc8f8f royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 sandybrown f4a460 seagreen 2e8b57 \
     seashell fff5ee sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue 6a5acd slategray 708090 slategrey 708090 snow fffafa springgreen 00ff7f steelblue \
     4682b4 tan d2b48c teal 008080 thistle d8bfd8 tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3 white ffffff whitesmoke f5f5f5 yellow ffff00 \
     yellowgreen 9acd32";

fn color(s: &str) -> Result<Color> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("transparent") {
        return Ok([0.0; 4]);
    }
    if let Some(v) = s.strip_prefix("rgb").and_then(|s| s.trim_start_matches('a').strip_prefix('(')?.strip_suffix(')')) {
        let v: Vec<&str> = v.split(|c: char| c == ',' || c == '/' || c.is_ascii_whitespace()).filter(|v| !v.is_empty()).collect();
        ensure!(matches!(v.len(), 3 | 4), "a colour of {} numbers", v.len());
        let mut c = [1.0; 4];
        for (i, (c, v)) in c.iter_mut().zip(v).enumerate() {
            ensure!(!v.ends_with('%'), "a colour in percent");
            *c = (number(v)? / if i < 3 { 255.0 } else { 1.0 }).clamp(0.0, 1.0) as f32;
        }
        return Ok(c);
    }
    let mut words = NAMES.split_ascii_whitespace();
    let named = std::iter::from_fn(|| Some((words.next()?, words.next()?))).find(|(name, _)| name.eq_ignore_ascii_case(s));
    let h = match named {
        Some((_, h)) => h,
        None => s.strip_prefix('#').with_context(|| format!("the colour {s:?} isn't known"))?,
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
            ("rotate", &[a, x, y]) => {
                let (s, c) = a.to_radians().sin_cos();
                [c, s, -s, c, x - c * x + s * y, y - s * x - c * y]
            }
            ("skewX", &[a]) => [1.0, 0.0, a.to_radians().tan(), 1.0, 0.0, 0.0],
            ("skewY", &[a]) => [1.0, a.to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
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
    stroke: &'a str,
    stroke_opacity: f32,
    width: &'a str,
    cap: &'a str,
    join: &'a str,
    limit: &'a str,
    dashes: &'a str,
    offset: &'a str,
    color: &'a str,
    /// Of all tags around it and its own.
    opacity: f32,
    map: Matrix,
    /// Where a clip lies: a real Mac cuts before it moves a tag by its own transform.
    frame: Matrix,
    clips: Vec<Outline>,
}

impl<'a> State<'a> {
    /// What a drawing starts with.
    fn new(map: Matrix) -> Self {
        State {
            fill: "#000",
            fill_opacity: 1.0,
            rule: "nonzero",
            stroke: "none",
            stroke_opacity: 1.0,
            width: "1",
            cap: "butt",
            join: "miter",
            limit: "4",
            dashes: "none",
            offset: "0",
            color: "#000",
            opacity: 1.0,
            map,
            frame: map,
            clips: vec![],
        }
    }
}

/// What a tag has for itself.
fn group(inside: Vec<Path>, mask: Option<Mask>, opacity: f32, clips: Vec<Outline>) -> Path {
    let none = Outline { d: String::new(), even_odd: false, transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0] };
    Path { outline: none, paint: Paint::Group(inside, mask), opacity, clips }
}

#[derive(Default)]
struct Own<'a> {
    opacity: Option<f32>,
    mask: Option<&'a str>,
}

struct Drawing<'a> {
    /// its colours are Display P3
    p3: bool,
    nodes: Vec<Node<'a>>,
    ids: HashMap<&'a str, usize>,
    /// By `.class` or `tag`.
    classes: HashMap<&'a str, Vec<(&'a str, &'a str)>>,
    /// How far an outline may be off, in the drawing's coordinates.
    fine: f64,
    /// The numbers of the view: x, y, width, height.
    view: [f64; 4],
    /// How many bytes its outlines may still have. Every look at a tag counts a little too: a few that `use` each other can
    /// ask for endlessly many.
    left: Cell<usize>,
}

fn declarations(s: &str) -> impl Iterator<Item = (&str, &str)> {
    s.split(';').filter_map(|d| d.split_once(':')).map(|(k, v)| (k.trim(), v.trim()))
}

impl<'a> Drawing<'a> {
    fn new(text: &'a str, p3: bool) -> Result<Self> {
        let mut d =
            Drawing { p3, nodes: vec![Node::default()], ids: HashMap::new(), classes: HashMap::new(), fine: 0.0, view: [0.0; 4], left: Cell::new(LONGEST) };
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
                let n = n.trim();
                let word = n.strip_prefix(['.', '#']).unwrap_or(n);
                ensure!(!word.is_empty() && word.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'), "a style that isn't understood");
                // a real Mac doesn't look at rules for an #id
                if !n.starts_with('#') {
                    self.classes.entry(n).or_default().extend(declarations(body));
                }
            }
        }
        Ok(())
    }

    /// The style of a tag, what counts more behind.
    fn style(&self, n: &Node<'a>) -> Result<Vec<(&'a str, &'a str)>> {
        self.spend(64 + 16 * n.attrs.len())?;
        let mut out: Vec<_> = n.attrs.iter().filter(|a| STYLE.contains(&a.0)).copied().collect();
        out.extend(self.classes.get(n.tag).into_iter().flatten().copied());
        for c in n.get("class").unwrap_or("").split_ascii_whitespace() {
            let class = self.classes.get(format!(".{c}").as_str()).map_or(&[][..], |c| c);
            self.spend(16 * class.len())?;
            out.extend(class);
        }
        out.extend(declarations(n.get("style").unwrap_or("")));
        Ok(out)
    }

    fn spend(&self, bytes: usize) -> Result<()> {
        self.left.set(self.left.get().checked_sub(bytes).context("too much in one drawing")?);
        Ok(())
    }

    fn state(&self, n: &Node<'a>, outer: &State<'a>, depth: usize) -> Result<(State<'a>, Own<'a>)> {
        self.spend(outer.clips.iter().map(|c| c.d.len() / 8).sum())?;
        let mut s = outer.clone();
        if let Some(t) = n.get("transform") {
            s.map = times(s.map, matrix(t)?);
        }
        let (mut clip, mut own, mut fill, mut line) = (None, Own::default(), 1.0, 1.0);
        for (k, v) in self.style(n)? {
            match k {
                "fill" => s.fill = v,
                "fill-opacity" => fill = opacity(v)?,
                "fill-rule" => s.rule = v,
                "stroke" => s.stroke = v,
                "stroke-width" => s.width = v,
                "stroke-linecap" => s.cap = v,
                "stroke-linejoin" => s.join = v,
                "stroke-miterlimit" => s.limit = v,
                "stroke-dasharray" => s.dashes = v,
                "stroke-dashoffset" => s.offset = v,
                "stroke-opacity" => line = opacity(v)?,
                "color" => s.color = v,
                "opacity" => own.opacity = Some(opacity(v)?).filter(|&o| o < 1.0),
                "clip-path" => clip = Some(v).filter(|v| *v != "none"),
                "mask" => own.mask = Some(v).filter(|v| *v != "none"),
                // an icon's drawing isn't cut off at its edges here, and these change nothing about a single shape
                "overflow" | "isolation" | "enable-background" => {}
                // and these nothing on a real Mac: what isn't to be seen is drawn like everything else
                "clip-rule" | "mix-blend-mode" | "display" | "visibility" | "paint-order" | "vector-effect" | "mask-type" | "-inkscape-stroke" => {}
                _ if v == "none" => {}
                _ => bail!("the style {k} isn't known"),
            }
        }
        ensure!(line == 1.0 || s.stroke_opacity == 1.0, "a stroke-opacity in another");
        s.stroke_opacity *= line;
        // both count together with those of the tags around, though those are made clear as a whole, too
        s.fill_opacity *= fill;
        s.opacity *= own.opacity.unwrap_or(1.0);
        if let Some(c) = clip {
            s.clips.extend(self.clip(target(c)?, outer.frame, depth)?);
        }
        // what is used is moved as if the `use` were a part of it
        s.frame = if n.tag == "use" { outer.frame } else { s.map };
        Ok((s, own))
    }

    /// The outline to cut with; None when nothing is cut.
    fn clip(&self, id: &str, map: Matrix, depth: usize) -> Result<Option<Outline>> {
        // a real Mac draws everything when there is no such clip or no shape in it, and doesn't look at the rule for overlaps
        // nor at what the clip itself has as transform and clip
        let Some(&c) = self.ids.get(id) else { return Ok(None) };
        let c = &self.nodes[c];
        ensure!(c.tag == "clipPath", "something else to cut with");
        c.only(&["clipPathUnits", "transform"])?;
        ensure!(c.get("clipPathUnits").is_none_or(|u| u == "userSpaceOnUse"), "a clip in other units");
        let shapes: Vec<usize> = c.children.iter().copied().filter(|&i| !matches!(self.nodes[i].tag, "g" | "title" | "desc")).collect();
        let (mut at, mut map) = match shapes[..] {
            [] => return Ok(None),
            [one] => (one, map),
            _ => bail!("a clip of {} shapes", shapes.len()),
        };
        for _ in depth..DEPTH {
            let n = &self.nodes[at];
            let next = if n.tag == "use" { Some(self.used(n)?) } else { None };
            if let Some((_, moved)) = next {
                ensure!(n.get("transform").is_none(), "a clip that is moved where it is used");
                map = times(map, moved);
            }
            map = times(map, n.get("transform").map_or(Ok(ONE), matrix)?);
            match next {
                Some((i, _)) => at = i,
                None => return Ok(Some(outline(self.outline(n)?.context("something else to cut with")?, "nonzero", map)?)),
            }
        }
        bail!("too much in one drawing")
    }

    /// What a `use` names, and how far away from its place it is drawn.
    fn used(&self, n: &Node<'a>) -> Result<(usize, Matrix)> {
        n.only(&["xlink:href", "href", "x", "y", "width", "height", "transform"])?;
        // a real Mac scales what is used to these
        ensure!(n.number("width")? == 0.0 && n.number("height")? == 0.0, "something used in another size");
        let id = n.link().and_then(|h| h.strip_prefix('#')).context("something used that isn't there")?;
        let i = *self.ids.get(id).with_context(|| format!("no {id}"))?;
        let to = &self.nodes[i];
        ensure!(!HIDDEN.contains(&to.tag), "a <{}> that is used", to.tag);
        let (x, y) = (n.number("x")?, n.number("y")?);
        // there the place takes the place of both transforms, and not only of those
        ensure!((x, y) == (0.0, 0.0) || n.get("transform").or(to.get("transform")).is_none(), "something moved that is used elsewhere");
        let (own, its) = (self.style(n)?, self.style(to)?);
        if let Some((k, _)) = its.iter().find(|(k, _)| !matches!(*k, "overflow" | "enable-background") && own.iter().any(|o| o.0 == *k)) {
            bail!("{k} where something is used and in it");
        }
        Ok((i, [1.0, 0.0, 0.0, 1.0, x, y]))
    }

    /// The box around the shapes in `node`, without what a pen adds, in the coordinates `map` leads to.
    fn extent(&self, node: usize, map: Matrix, depth: usize) -> Result<Option<[f64; 4]>> {
        let n = &self.nodes[node];
        self.spend(TAG)?;
        ensure!(depth < DEPTH, "too much in one drawing");
        if HIDDEN.contains(&n.tag) || n.tag == "image" || n.tag.contains(':') {
            return Ok(None);
        }
        let map = if depth == 0 { map } else { times(map, n.get("transform").map_or(Ok(ONE), matrix)?) };
        let around = |a: Option<[f64; 4]>, b: Option<[f64; 4]>| match (a, b) {
            (Some(a), Some(b)) => Some([a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]),
            (a, b) => a.or(b),
        };
        match n.tag {
            "g" => n.children.iter().try_fold(None, |all, &c| Ok(around(all, self.extent(c, map, depth + 1)?))),
            "use" => {
                let (i, moved) = self.used(n)?;
                self.extent(i, times(map, moved), depth + 1)
            }
            _ => {
                let d = self.outline(n)?.with_context(|| format!("<{}> isn't known", n.tag))?;
                ensure!(map[1] == 0.0 && map[2] == 0.0 || map[0] == 0.0 && map[3] == 0.0, "the box of something turned");
                Ok(bounds(&d).map(|b| {
                    let at = |x: f64, y: f64| [map[0] * x + map[2] * y + map[4], map[1] * x + map[3] * y + map[5]];
                    let (p, q) = (at(b[0], b[1]), at(b[2], b[3]));
                    [p[0].min(q[0]), p[1].min(q[1]), p[0].max(q[0]), p[1].max(q[1])]
                }))
            }
        }
    }

    /// The mask `id` for `node`: what lies outside of its area, and what it lets through. None when there is no such mask: then
    /// a real Mac draws everything.
    fn mask(&self, id: &str, node: usize, s: &State<'a>, depth: usize) -> Result<Option<(Outline, Mask)>> {
        let Some(&at) = self.ids.get(id) else { return Ok(None) };
        let m = &self.nodes[at];
        ensure!(m.tag == "mask", "something else as a mask");
        m.only(&["x", "y", "width", "height", "maskUnits", "maskContentUnits", "transform"])?;
        let boxed = |k: &str, usual: bool| match m.get(k) {
            None => Ok(usual),
            Some("objectBoundingBox") => Ok(true),
            Some("userSpaceOnUse") => Ok(false),
            Some(u) => bail!("the unit {u} isn't known"),
        };
        let (area, inside) = (boxed("maskUnits", true)?, boxed("maskContentUnits", false)?);
        // where a `use` puts something moves the mask, too
        let to = &self.nodes[node];
        let moved = if to.tag == "use" { self.used(to)?.1 } else { ONE };
        let map = times(s.map, moved);
        let around = if area || inside { self.extent(node, [1.0, 0.0, 0.0, 1.0, -moved[4], -moved[5]], 0)?.unwrap_or([0.0; 4]) } else { [0.0; 4] };
        let unit = [around[2] - around[0], 0.0, 0.0, around[3] - around[1], around[0], around[1]];
        let part = |k: &str, usual: f64| m.get(k).map_or(Ok(usual), |v| if area { part(v) } else { number(v) });
        ensure!(area || ["x", "y", "width", "height"].iter().all(|k| m.get(k).is_some()), "a mask without an area");
        let (x, y, w, h) = (part("x", -0.1)?, part("y", -0.1)?, part("width", 1.2)?, part("height", 1.2)?);
        let cut = outline(format!("M{x} {y}h{w}v{h}H{x}z"), "nonzero", if area { times(map, unit) } else { map })?;
        // it takes over from the tags around it, not from what it is for; their opacity counts, too
        let (mut all, mut clear) = (1.0, 1.0);
        let mut plain = State::new(if inside { times(map, unit) } else { map });
        for i in self.above(at)? {
            let (around, own) = self.state(&self.nodes[i], &State { opacity: all, ..plain.clone() }, depth)?;
            if own.opacity.is_some() {
                all = around.opacity;
                clear *= all;
            }
            let State { fill, fill_opacity, rule, stroke, stroke_opacity, width, cap, join, limit, dashes, offset, color, .. } = around;
            plain = State { fill, fill_opacity, rule, stroke, stroke_opacity, width, cap, join, limit, dashes, offset, color, ..plain };
        }
        let (inner, own) = self.state(m, &State { opacity: all, ..plain }, depth + 1)?;
        if own.opacity.is_some() {
            clear *= inner.opacity;
        }
        ensure!(own.mask.is_none() && inner.clips.is_empty(), "a mask with a style of its own");
        let mut out = vec![];
        m.children.iter().try_for_each(|&c| self.paint(c, &inner, depth + 1, &mut out))?;
        ensure!(even(&out), "a gradient in a mask");
        if clear != 1.0 && !out.is_empty() {
            out = vec![group(out, None, clear, vec![])];
        }
        Ok(Some((cut, Mask(out))))
    }

    /// The tags around one, from the outside.
    fn above(&self, node: usize) -> Result<Vec<usize>> {
        let mut out = vec![];
        let mut at = node;
        // a tag is always behind the one it is in
        while let Some(i) = (1..at).rev().find(|&i| self.nodes[i].children.contains(&at)) {
            self.spend(self.nodes.len() / 4)?;
            out.insert(0, i);
            at = i;
        }
        Ok(out)
    }

    /// The outline of a shape, None for another tag.
    fn outline(&self, n: &Node<'a>) -> Result<Option<String>> {
        let v = |k: &str| n.number(k);
        self.spend(TAG + n.get("d").or(n.get("points")).map_or(0, str::len) / 4)?;
        let round = |x: f64, y: f64, rx: f64, ry: f64| format!("OM{} {y}A{rx} {ry} 0 1 1 {} {y}A{rx} {ry} 0 1 1 {} {y}z", x - rx, x + rx, x - rx);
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
                    format!("OM{l} {y}H{r}{a} {} {t}V{b}{a} {r} {}H{l}{a} {x} {b}V{t}{a} {l} {y}z", x + w, y + h)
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
            "line" => {
                n.only(&["x1", "y1", "x2", "y2", "transform"])?;
                format!("M{} {}L{} {}", v("x1")?, v("y1")?, v("x2")?, v("y2")?)
            }
            "polygon" | "polyline" => {
                n.only(&["points", "transform"])?;
                let p = numbers(n.get("points").unwrap_or(""))?;
                ensure!(p.len() % 2 == 0 && !p.is_empty(), "a polygon with half a point");
                p.chunks_exact(2).enumerate().map(|(i, p)| format!("{}{} {}", if i == 0 { 'M' } else { 'L' }, p[0], p[1])).collect::<String>()
                    + if n.tag == "polygon" { "z" } else { "" }
            }
            _ => return Ok(None),
        }))
    }

    /// The outline of what the pen leaves along `d`.
    fn stroke(&self, d: &str, s: &State) -> Result<String> {
        let [a, b, c, e, ..] = s.map;
        let larger = a.hypot(b).max(c.hypot(e));
        // a real Mac takes 5% of whatever for 5
        let length = |v: &str| number(v.trim().trim_end_matches('%'));
        let pen = Stroke {
            width: length(s.width)?,
            cap: match s.cap {
                "butt" => Cap::Butt,
                "round" => Cap::Round,
                "square" => Cap::Square,
                c => bail!("the line end {c} isn't known"),
            },
            join: match s.join {
                "miter" => Join::Miter,
                "round" => Join::Round,
                "bevel" => Join::Bevel,
                c => bail!("the corner {c} isn't known"),
            },
            limit: number(s.limit)?,
            dashes: if s.dashes == "none" { vec![] } else { numbers(s.dashes)? },
            offset: length(s.offset)?,
        };
        stroke(d, &pen, self.fine / larger.max(1e-9)).context("an outline that can't be drawn")
    }

    /// Paints `node` and what is in it.
    fn paint(&self, node: usize, outer: &State<'a>, depth: usize, out: &mut Vec<Path>) -> Result<()> {
        let n = &self.nodes[node];
        // what is `use`d could contain the `use`
        ensure!(depth < DEPTH && out.len() < SHAPES, "too much in one drawing");
        self.spend(TAG)?;
        if HIDDEN.contains(&n.tag) || n.tag.contains(':') {
            return Ok(());
        }
        if n.tag == "image" {
            // a picture in a file of its own can't be there; one inside the drawing can
            ensure!(n.link().is_none_or(|l| !l.trim_start().starts_with("data:")), "a picture in a drawing");
            return Ok(());
        }
        let (s, own) = self.state(n, outer, depth)?;
        let mask = own.mask.map(|m| self.mask(target(m)?, node, &s, depth)).transpose()?.flatten();
        if own.opacity.is_none() && mask.is_none() {
            return self.inside(node, s, depth, out);
        }
        let mut inside = vec![];
        let opacity = if own.opacity.is_some() { s.opacity } else { 1.0 };
        self.inside(node, s, depth, &mut inside)?;
        if mask.is_none() && matches!(&inside[..], [Path { paint: Paint::Solid(_) | Paint::Gradient(_) | Paint::Radial(_), .. }]) {
            // one shape needs no picture of its own to be clear
            let mut p = inside.remove(0);
            p.opacity *= opacity;
            out.push(p);
        } else if !inside.is_empty() {
            let (clips, mask) = mask.map(|(area, mask)| (vec![area], mask)).unzip();
            out.push(group(inside, mask, opacity, clips.unwrap_or_default()));
        }
        Ok(())
    }

    /// Paints `node` without its opacity and its mask.
    fn inside(&self, node: usize, s: State<'a>, depth: usize, out: &mut Vec<Path>) -> Result<()> {
        let n = &self.nodes[node];
        match n.tag {
            "g" => n.only(&["transform"])?,
            "use" => {
                let (i, moved) = self.used(n)?;
                let map = times(s.map, moved);
                return self.paint(i, &State { map, ..s }, depth + 1, out);
            }
            _ => {
                let d = self.outline(n)?.with_context(|| format!("<{}> isn't known", n.tag))?;
                let paint = |v: &str| match v {
                    "currentColor" | "currentcolor" => {
                        let c = color(s.color)?;
                        // a real Mac takes this one for sRGB even in a drawing in Display P3
                        ensure!(c[0] == c[1] && c[1] == c[2], "a colour of its own for text");
                        Ok(Paint::Solid(c))
                    }
                    v if v.starts_with("url") => self.gradient(target(v)?, node, v == s.stroke),
                    v => Ok(Paint::Solid(self.color(v)?)),
                };
                // a colour that isn't there is none
                let there = |v: &str| v != "none" && target(v).is_ok_and(|id| self.ids.contains_key(id)) | !v.starts_with("url");
                let drawn = if there(s.stroke) { self.stroke(&d, &s)? } else { String::new() };
                let long = d.len() + drawn.len() + s.clips.iter().map(|c| c.d.len()).sum::<usize>();
                self.spend(long)?;
                // a line has nothing inside
                if there(s.fill) && n.tag != "line" {
                    out.push(Path { outline: outline(d, s.rule, s.map)?, paint: paint(s.fill)?, opacity: s.fill_opacity, clips: s.clips.clone() });
                }
                if !drawn.is_empty() {
                    out.push(Path { outline: outline(drawn, "nonzero", s.map)?, paint: paint(s.stroke)?, opacity: s.stroke_opacity, clips: s.clips });
                }
                return Ok(());
            }
        }
        n.children.iter().try_for_each(|&c| self.paint(c, &s, depth + 1, out))
    }

    fn color(&self, s: &str) -> Result<Color> {
        // names its space itself: files from Figma have the sRGB colour first and this one behind it. A real Mac ignores an
        // opacity behind "/" or doesn't paint at all, so that isn't read
        if let Some(v) = s.trim().to_ascii_lowercase().strip_prefix("color(").and_then(|s| s.strip_suffix(')')) {
            let v: Vec<&str> = v.split_ascii_whitespace().collect();
            let &[space @ ("display-p3" | "srgb"), r, g, b] = &v[..] else { bail!("the colour {s:?} isn't known") };
            let one = |v: &str| Ok::<_, anyhow::Error>(v.strip_suffix('%').map_or_else(|| number(v), |v| Ok(number(v)? / 100.0))?.clamp(0.0, 1.0));
            let c = [one(r)?, one(g)?, one(b)?];
            return Ok(if space == "srgb" { [c[0] as f32, c[1] as f32, c[2] as f32, 1.0] } else { from_p3(c, 1.0) });
        }
        let c = color(s)?;
        Ok(if self.p3 { from_p3([c[0], c[1], c[2]].map(f64::from), c[3] as f64) } else { c })
    }

    /// The gradient `id` for the shape `node`.
    fn gradient(&self, id: &str, node: usize, pen: bool) -> Result<Paint> {
        let first = &self.nodes[*self.ids.get(id).with_context(|| format!("no {id}"))?];
        // what it doesn't say itself, those say that it refers to
        let mut chain = vec![first];
        while let Some(&i) = chain[chain.len() - 1].link().and_then(|l| self.ids.get(l.strip_prefix('#')?)) {
            ensure!(chain.len() < DEPTH, "too much in one drawing");
            chain.push(&self.nodes[i]);
        }
        for n in &chain {
            ensure!(matches!(n.tag, "linearGradient" | "radialGradient"), "the paint <{}> isn't known", n.tag);
            n.only(&["x1", "y1", "x2", "y2", "cx", "cy", "r", "fx", "fy", "gradientUnits", "gradientTransform", "xlink:href", "href"])?;
        }
        let get = |k: &str| chain.iter().find_map(|n| n.get(k));
        let mut stops: Vec<(f32, Color)> = vec![];
        for &i in chain.iter().find(|n| !n.children.is_empty()).map_or(&[][..], |n| &n.children) {
            let s = &self.nodes[i];
            ensure!(s.tag == "stop", "<{}> in a gradient", s.tag);
            s.only(&["offset"])?;
            let (mut c, mut own, mut clear) = ("#000", first.get("color").unwrap_or("#000"), 1.0);
            for (k, v) in self.style(s)? {
                match k {
                    "stop-color" => c = v,
                    "stop-opacity" => clear = opacity(v)?,
                    "color" => own = v,
                    _ => bail!("the style {k} isn't known"),
                }
            }
            let mut c = generic(self.color(if c.eq_ignore_ascii_case("currentColor") { own } else { c })?);
            c[3] *= clear;
            stops.push((share(s.get("offset").unwrap_or("0"))?, c));
        }
        // SVG would move one that lies before the last one there; a real Mac sorts them
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (Some(start), Some(end)) = (stops.first().map(|s| s.1), stops.last().map(|s| s.1)) else {
            return Ok(Paint::Solid([0.0; 4]));
        };
        let boxed = match get("gradientUnits") {
            None | Some("objectBoundingBox") => true,
            Some("userSpaceOnUse") => false,
            Some(u) => bail!("the unit {u} isn't known"),
        };
        let mut map = get("gradientTransform").map_or(Ok(ONE), matrix)?;
        if boxed {
            // the box of a line that is drawn is another one there
            ensure!(!pen, "a gradient by the box of an outline that is drawn");
            let Some([l, t, r, b]) = self.extent(node, ONE, 0)?.filter(|b| b[2] > b[0] && b[3] > b[1]) else {
                bail!("a gradient by the box of nothing");
            };
            map = times([r - l, 0.0, 0.0, b - t, l, t], map);
        }
        // a place as a part of the box, or of the view
        let at = |k: &str, usual: f64, i: usize| -> Result<f64> {
            Ok(match get(k) {
                Some(v) if boxed => part(v)?,
                Some(v) if !v.ends_with('%') => number(v)?,
                None if boxed => usual,
                v => {
                    let p = v.map_or(Ok(usual), part)?;
                    ensure!(p == 0.0 || i < 2, "a radius as a part of the view");
                    if p == 0.0 {
                        0.0
                    } else {
                        self.view[i] + p * self.view[i + 2]
                    }
                }
            })
        };
        let [a, b, c, d, e, f] = map;
        let area = a * d - b * c;
        ensure!(area.abs() > 1e-9, "a gradient without area");
        if first.tag == "radialGradient" {
            let (x, y, r) = (at("cx", 0.5, 0)?, at("cy", 0.5, 1)?, at("r", 0.5, 2)?);
            ensure!(r >= 0.0, "a gradient of negative size");
            if r == 0.0 {
                return Ok(Paint::Solid(start));
            }
            let focus = [if get("fx").is_some() { at("fx", 0.5, 0)? } else { x }, if get("fy").is_some() { at("fy", 0.5, 1)? } else { y }];
            ensure!((focus[0] - x).hypot(focus[1] - y) < 0.999 * r, "a gradient seen from outside its circle");
            let [center, focus] = [[x, y], focus].map(|p| p.map(|v| v as f32));
            return Ok(Paint::Radial(Radial { center, radius: r as f32, focus, transform: map.map(|v| v as f32), stops }));
        }
        let (x, y) = (at("x1", 0.0, 0)?, at("y1", 0.0, 1)?);
        let (dx, dy) = (at("x2", 1.0, 0)? - x, at("y2", 0.0, 1)? - y);
        let long = dx * dx + dy * dy;
        if long == 0.0 {
            // from a point to itself: all of it lies behind the last colour
            return Ok(Paint::Solid(end));
        }
        // how fast it changes, across and down: a transform that isn't the same in all directions turns that
        let (u, v) = (dx / long, dy / long);
        let (u, v) = ((d * u - b * v) / area, (a * v - c * u) / area);
        let from = [a * x + c * y + e, b * x + d * y + f];
        let to = [from[0] + u / (u * u + v * v), from[1] + v / (u * u + v * v)];
        Ok(Paint::Gradient(Gradient { from: from.map(|v| v as f32), to: to.map(|v| v as f32), stops }))
    }
}

/// Tags that paint nothing where they stand.
const HIDDEN: [&str; 10] = ["defs", "style", "title", "desc", "metadata", "clipPath", "linearGradient", "radialGradient", "mask", "symbol"];

/// A part of something: 0.5 or 50%, also outside of it.
fn part(s: &str) -> Result<f64> {
    Ok(match s.trim().strip_suffix('%') {
        Some(p) => number(p)? / 100.0,
        None => number(s)?,
    })
}

/// Whether nothing in a mask goes from one colour to another: a real Mac mixes those in a way that isn't known.
fn even(paths: &[Path]) -> bool {
    let same = |s: &[(f32, Color)]| s.iter().all(|c| c.1[..3] == s[0].1[..3]);
    paths.iter().all(|p| match &p.paint {
        Paint::Solid(_) => true,
        Paint::Gradient(g) => same(&g.stops),
        Paint::Radial(r) => same(&r.stops),
        Paint::Group(inside, _) => even(inside),
    })
}

fn outline(d: String, rule: &str, map: Matrix) -> Result<Outline> {
    ensure!(matches!(rule, "evenodd" | "nonzero"), "the rule {rule} isn't known");
    Ok(Outline { d, even_odd: rule == "evenodd", transform: map.map(|v| v as f32) })
}

const TO_SRGB: [[f64; 3]; 3] = [[1.224_940_18, -0.224_940_18, 0.0], [-0.042_056_95, 1.042_056_95, 0.0], [-0.019_637_55, -0.078_636_05, 1.098_273_6]];

/// Calls `f` with a colour's linear channels.
fn linear(c: [f64; 3], f: impl Fn([f64; 3]) -> [f64; 3]) -> [f32; 3] {
    let curve = |v: f64, f: fn(f64) -> f64| f(v.abs()).copysign(v);
    let c = c.map(|v| curve(v, |v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }));
    f(c).map(|v| curve(v, |v| if v <= 0.0031308 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }) as f32)
}

fn by(m: [[f64; 3]; 3], c: [f64; 3]) -> [f64; 3] {
    m.map(|m| m[0] * c[0] + m[1] * c[1] + m[2] * c[2])
}

/// Display P3 to sRGB, which has no room for the strongest of its colours: they lie outside 0 to 1 then.
pub fn from_p3(c: [f64; 3], alpha: f64) -> Color {
    let [r, g, b] = linear(c, |c| by(TO_SRGB, c));
    [r, g, b, alpha as f32]
}

const TO_P3: [[f64; 3]; 3] = [[0.822_462_1, 0.177_538, 0.0], [0.033_194_1, 0.966_805_8, 0.0], [0.017_082_7, 0.072_397_4, 0.910_519_9]];

/// Start and end of the course that Icon Composer calls automatic, made from one colour: a dark one starts lighter and ends as
/// itself, a light one starts as itself and ends darker, both with more colour. How much goes in four steps. Measured from a
/// real Mac's pictures of 102 colours, all within 1/255 or little more.
pub fn automatic(c: Color) -> [Color; 2] {
    let grey = |v: [f64; 3]| 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
    let v = linear([c[0], c[1], c[2]].map(f64::from), |c| by(TO_P3, c)).map(f64::from);
    // a grey of exactly .25, .5 or .75 still belongs to the lower step, whatever is lost in the conversion
    let light = grey(v) - 1e-6;
    let other = match light {
        ..0.25 => v.map(|v| v + 0.04 * (1.0 - v)),
        ..0.5 => v.map(|v| v + 0.08 * (1.0 - v)),
        ..0.75 => v.map(|v| v + 0.15 * (1.0 - v)),
        _ => v.map(|v| v * 0.95),
    };
    let middle = grey(other);
    let other = from_p3(other.map(|v| (middle + 1.2 * (v - middle)).clamp(0.0, 1.0)), c[3].into());
    if light < 0.75 {
        [other, c]
    } else {
        [c, other]
    }
}

/// Cuts a colour of a drawing's gradient to what macOS' Generic RGB has room for. That goes for drawings in sRGB, too: full red
/// becomes #ff2500. Single colours and the catalogue's own gradients aren't cut. Seen in a real Mac's pictures of test icons; the
/// numbers follow from that space's published primaries.
fn generic(c: Color) -> Color {
    let there = [[0.974_849_18, 0.027_309_56, -0.002_151_11], [-0.020_014_55, 1.054_191_99, -0.034_223_54], [0.001_684_41, 0.001_557_43, 0.996_742_6]];
    let back = [[1.025_252_12, -0.026_561_77, 0.001_300_63], [0.019_407_87, 0.948_042_89, 0.032_593_3], [-0.001_762_92, -0.001_436_45, 1.003_214_92]];
    let rgb = [c[0], c[1], c[2]].map(f64::from);
    let inside = |c: [f64; 3]| by(there, c).iter().all(|v| (-1e-4..=1.0001).contains(v));
    let cut = linear(rgb, |c| if inside(c) { c } else { by(back, by(there, c).map(|v| v.clamp(0.0, 1.0))) });
    // what lies inside stays as it is to the last bit
    if cut.iter().zip(rgb).all(|(a, b)| (*a as f64 - b).abs() < 1e-6) {
        c
    } else {
        [cut[0], cut[1], cut[2], c[3]]
    }
}

/// The size of a drawing's own coordinates and what it paints, from back to front, in sRGB. `space` is the number in the low four
/// bits at 28 in the head of the catalogue's entry, which says how the colours are meant.
pub fn read(text: &str, space: u8) -> Result<([f32; 2], Vec<Path>)> {
    ensure!(matches!(space, 0 | 1 | 3), "a drawing in colours of kind {space}");
    let mut d = Drawing::new(text, space == 3)?;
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
    d.view = [x, y, w, h];
    let plain = State::new([1.0, 0.0, 0.0, 1.0, -x, -y]);
    // a fiftieth of a pixel on the largest canvas
    d.fine = w.max(h) / 1024.0 / 50.0;
    let n = &d.nodes[root];
    let (s, own) = d.state(n, &plain, 0)?;
    ensure!(own.opacity.is_none() && own.mask.is_none() && s.clips.is_empty(), "a whole drawing that is clear or cut");
    let mut out = vec![];
    n.children.iter().try_for_each(|&c| d.paint(c, &s, 1, &mut out))?;
    Ok(([w as f32, h as f32], out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anathema_icondraw::stroke::bounds;

    fn one(inside: &str) -> Path {
        let (view, mut p) = read(&format!("<svg viewBox=\"0 0 100 50\">{inside}</svg>"), 1).unwrap();
        assert_eq!((view, p.len()), ([100.0, 50.0], 1), "{inside}");
        p.remove(0)
    }

    #[test]
    fn styles() {
        assert_eq!(one("<path d='M0 0h1v1z'/>").paint, Paint::Solid([0.0, 0.0, 0.0, 1.0]));
        let p = one("<style type='text/css'>.a{fill:#f00;opacity:.5} .b{fill-rule:evenodd}</style><g fill='#00FF00' opacity='.5'><path class='a b' style='fill:#00f' d='M0 0h1v1z'/></g>");
        assert_eq!((p.paint, p.outline.even_odd, p.opacity), (Paint::Solid([0.0, 0.0, 1.0, 1.0]), true, 0.125));
    }

    #[test]
    fn shapes() {
        assert_eq!(one("<rect x='1' y='2' width='3' height='4'/>").outline.d, "M1 2h3v4H1z");
        assert_eq!(one("<polygon points='1,2 3,4 5 6 '/>").outline.d, "M1 2L3 4L5 6z");
        assert_eq!(one("<circle cx='5' cy='6' r='2'/>").outline.d, "OM3 6A2 2 0 1 1 7 6A2 2 0 1 1 3 6z");
        let l = "<line x1='10' y1='5' x2='20' y2='5' style='fill:none;stroke:#fff;stroke-width:4;stroke-linecap:round'/>";
        assert_eq!(bounds(&one(l).outline.d).map(|b| b.map(|v| v.round())), Some([8.0, 3.0, 22.0, 7.0]));
        assert_eq!(one("<polyline points='1,2 3,4 5 6 '/>").outline.d, "M1 2L3 4L5 6");
        assert!(read("<svg viewBox='0 0 1 1'><line x1='1' style='fill:none;'/></svg>", 1).unwrap().1.is_empty());
    }

    #[test]
    fn a_small_file_cant_fill_the_memory() {
        let often = |how: &str, n: usize| {
            let d = "h9v9".repeat(5_000);
            let uses = "<use href='#a'/>".repeat(n);
            read(&format!("<svg viewBox='0 0 100 50'><defs><path id='a' {how} d='M0 0{d}'/></defs>{uses}</svg>"), 1).map(|p| p.1.len())
        };
        for how in ["", "fill='none' stroke='#fff'", "fill='none' stroke='#fff' stroke-width='0'"] {
            assert!(often(how, 9_000).unwrap_err().to_string().contains("too much"), "{how}");
        }
        // nothing is painted, but looked at 9 to the power of 20 times
        let all: String = (1..20).map(|i| format!("<g id='a{i}'>{}</g>", format!("<use href='#a{}'/>", i - 1).repeat(9))).collect();
        let e = read(&format!("<svg viewBox='0 0 9 9'><defs><g id='a0'/>{all}</defs><use href='#a19'/></svg>"), 1).unwrap_err();
        assert!(e.to_string().contains("too much"), "{e:#}");
        assert_eq!(often("", 9).unwrap(), 9);
    }

    #[test]
    fn an_outline_that_is_drawn() {
        let all = |s: &str| read(&format!("<svg viewBox='0 0 100 50'>{s}</svg>"), 1).unwrap().1;
        let p =
            all("<g fill='#f00' stroke='#0f0' stroke-width='4%' stroke-opacity='.5' transform='scale(2)'><path fill-opacity='.25' d='M10 10h20v10h-20z'/></g>");
        assert_eq!((p.len(), &p[0].outline.d[..], p[0].opacity, &p[0].paint), (2, "M10 10h20v10h-20z", 0.25, &Paint::Solid([1.0, 0.0, 0.0, 1.0])));
        assert_eq!((p[1].opacity, &p[1].paint, p[1].outline.transform[0]), (0.5, &Paint::Solid([0.0, 1.0, 0.0, 1.0]), 2.0));
        assert_eq!(bounds(&p[1].outline.d), Some([8.0, 8.0, 32.0, 22.0]));
        // nothing to paint inside, and with a pen of no width nothing at all
        assert_eq!(all("<path fill='none' stroke='#fff' d='M1 1h9'/>").len(), 1);
        assert_eq!(all("<path fill='none' stroke='#fff' stroke-width='0' d='M1 1h9'/>").len(), 0);
        // dashes of 1 and 2, half a dash in
        let p = all("<path fill='none' stroke='#fff' stroke-dasharray='1, 2' stroke-dashoffset='.5' d='M1 1h4'/>");
        assert_eq!((p.len(), p[0].outline.d.matches('M').count(), bounds(&p[0].outline.d)), (1, 4, Some([1.0, 0.5, 4.5, 1.5])));
    }

    #[test]
    fn a_clip_moves_with_the_tags_around_what_it_cuts() {
        let p = one("<defs><rect id='r' width='5' height='5'/></defs><clipPath id='c'><use xlink:href='#r' style='overflow:visible;'/></clipPath>
             <g transform='translate(3 4)'><g style='clip-path:url(#c)' transform='translate(7 7)'><rect width='9' height='9' transform='scale(2)'/></g></g>");
        assert_eq!(p.outline.transform, [2.0, 0.0, 0.0, 2.0, 10.0, 11.0]);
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

    /// Finder has one; a real Mac paints the last colour everywhere.
    #[test]
    fn a_gradient_without_length_is_its_last_colour() {
        let p = one("<linearGradient id='g' gradientUnits='userSpaceOnUse' x1='7' y1='7' x2='7' y2='7' gradientTransform='rotate(9)'>
             <stop offset='0' stop-color='#f00'/><stop offset='1' stop-color='#336' stop-opacity='.5'/></linearGradient><path fill='url(#g)' d='M0 0h1v1z'/>");
        assert_eq!(p.paint, Paint::Solid([0.2, 0.2, 0.4, 0.5]));
    }

    /// The colours a real Mac drew for these, whole numbers of 255; a gradient without length is no exception.
    #[test]
    fn a_gradient_s_colours_are_cut_to_generic_rgb() {
        let read = |space, x, color: &str| {
            let svg = format!(
                "<svg viewBox='0 0 9 9'><linearGradient id='g' x1='1' y1='0' x2='{x}' y2='0' gradientUnits='userSpaceOnUse'><stop stop-color='{color}'/>
                 </linearGradient><path fill='url(#g)' d='M0 0h9v9z'/><path fill='{color}' d='M0 0h9v9z'/></svg>"
            );
            let p = read(&svg, space).unwrap().1;
            let c = match &p[0].paint {
                Paint::Gradient(g) => g.stops[0].1,
                Paint::Solid(c) => *c,
                _ => panic!("{p:?}"),
            };
            (c.map(|v| v * 255.0), p[1].paint.clone())
        };
        for (space, color, mac) in [
            (1, "#ff0000", [255.0, 37.3, 0.1]),
            (1, "#0000ff", [4.2, 50.2, 254.4]),
            (1, "#ff00ff", [254.2, 63.8, 254.4]),
            (1, "#d01030", [208.2, 29.6, 47.8]),
            (1, "#30d010", [47.6, 208.2, 15.6]),
            (3, "#d01030", [227.3, 32.7, 38.0]),
            (3, "#1030d0", [2.2, 48.5, 216.8]),
        ] {
            for x in [8, 1] {
                let (c, _) = read(space, x, color);
                assert!((0..3).all(|i| (c[i] - mac[i]).abs() < 1.0), "{color} in {space}: {c:?}, a real Mac {mac:?}");
            }
        }
        assert_eq!(read(1, 8, "#ff0000").1, Paint::Solid([1.0, 0.0, 0.0, 1.0]), "a single colour stays");
        assert_eq!(read(1, 8, "#30d010").0, [48.0, 208.0, 16.0, 255.0].map(|v: f32| v / 255.0 * 255.0), "and one that has room");
    }

    #[test]
    fn what_isnt_known_is_an_error() {
        let known: Vec<_> = [
            "<text>a</text>",
            "<path d='M0 0' filter='url(#a)'/>",
            "<path d='M0 0' newthing='1'/>",
            "<path d='M0 0h1' style='stroke:#fff;stroke-width:-1'/>",
            "<path d='M0 0h1' style='stroke:#fff;stroke-linecap:odd'/>",
            "<path d='M0 0' fill='hsl(1,2,3)'/>",
            "<path d='M0 0' transform='turn(3)'/>",
            "<path d='M0 0' style='transform:scale(2)'/>",
            "<image width='1' height='1' href='data:image/png;base64,AAAA'/>",
            "<symbol id='s'><path d='M0 0h1v1'/></symbol><use href='#s'/>",
            "<path id='p' d='M0 0h1v1' transform='scale(2)'/><use href='#p' x='1'/>",
            "<path id='p' d='M0 0h1v1' fill='#fff'/><use href='#p' fill='#000'/>",
            "<use href='#p' width='3'/><path id='p' d='M0 0h1v1'/>",
            "<clipPath id='c'><path d='M0 0h1'/><path d='M0 0h1'/></clipPath><path clip-path='url(#c)' d='M0 0h1v1'/>",
            "<clipPath id='c' clipPathUnits='objectBoundingBox'><path d='M0 0h1'/></clipPath><path clip-path='url(#c)' d='M0 0h1v1'/>",
            "<radialGradient id='g' cx='0' cy='0' r='1' fx='2'/><radialGradient id='h' href='#g'><stop/></radialGradient><path fill='url(#h)' d='M0 0h1v1'/>",
            "<linearGradient id='g' href='#h'/><linearGradient id='h' href='#g'/><path fill='url(#g)' d='M0 0h1v1'/>",
            "<linearGradient id='g'><stop/></linearGradient><path stroke='url(#g)' d='M0 0h1v1'/>",
            "<linearGradient id='g'><stop/><stop stop-color='#fff'/></linearGradient><mask id='m'><path fill='url(#g)' d='M0 0h1v1'/></mask><path mask='url(#m)' d='M0 0h1v1'/>",
            "<mask id='m'><path d='M0 0h1v1' mask='url(#m)'/></mask><path mask='url(#m)' d='M0 0h1v1'/>",
            "<g id='a'><use xlink:href='#a'/></g>",
            "<g>",
            "</g>",
            "<path d='",
        ]
        .into_iter()
        .filter(|bad| read(&format!("<svg viewBox='0 0 1 1'>{bad}</svg>"), 1).is_ok())
        .collect();
        assert_eq!(known, [""; 0]);
    }

    fn all(inside: &str) -> Vec<Path> {
        read(&format!("<svg viewBox='0 0 100 50'>{inside}</svg>"), 1).unwrap().1
    }

    /// The numbers are those a real Mac's pictures show.
    #[test]
    fn opacity_counts_for_the_whole_and_for_each_part() {
        let p = |s: &str| all(s).iter().map(|p| p.opacity).collect::<Vec<_>>();
        let d = "d='M0 0h1v1'";
        assert_eq!(p(&format!("<g opacity='.5'><g opacity='.5'><path {d}/></g></g>")), [0.125]);
        assert_eq!(p(&format!("<g opacity='.5'><g opacity='1'><path {d}/></g></g>")), [0.5]);
        assert_eq!(p(&format!("<g fill-opacity='.5'><g fill-opacity='.5'><path {d}/></g></g>")), [0.25]);
        assert_eq!(p(&format!("<path opacity='50%' {d}/>")), [1.0]);
        // two that may lie over each other are drawn first and made clear then
        for two in [format!("<g opacity='.5'><path {d}/><path opacity='.5' {d}/></g>"), format!("<path {d} opacity='.5' stroke='#fff'/>")] {
            let g = all(&two);
            let Paint::Group(inside, None) = &g[0].paint else { panic!("{g:?}") };
            assert_eq!((g.len(), g[0].opacity, inside.len()), (1, 0.5, 2));
        }
    }

    #[test]
    fn a_mask_has_an_area_and_moves_with_what_it_is_for() {
        let one = |m: &str, at: &str| {
            let g = all(&format!("<g fill='#f00'><mask id='m' {m}><path d='M1 1h2v2'/></mask></g><path d='M10 20h10v20h-10z' {at} mask='url(#m)'/>")).remove(0);
            let Paint::Group(inside, Some(Mask(m))) = g.paint else { panic!() };
            assert_eq!((inside.len(), m.len(), &m[0].paint, g.clips.len()), (1, 1, &Paint::Solid([1.0, 0.0, 0.0, 1.0]), 1));
            (g.clips[0].d.clone(), g.clips[0].transform, m[0].outline.transform)
        };
        assert_eq!(one("", ""), ("M-0.1 -0.1h1.2v1.2H-0.1z".into(), [10.0, 0.0, 0.0, 20.0, 10.0, 20.0], [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]));
        let user = "maskUnits='userSpaceOnUse' x='1' y='2' width='3' height='4'";
        assert_eq!(one(user, "transform='translate(5 6)'"), ("M1 2h3v4H1z".into(), [1.0, 0.0, 0.0, 1.0, 5.0, 6.0], [1.0, 0.0, 0.0, 1.0, 5.0, 6.0]));
        assert_eq!(one("maskContentUnits='objectBoundingBox'", "").2, [10.0, 0.0, 0.0, 20.0, 10.0, 20.0]);
        // without a mask of that name all is drawn; through one whose picture isn't there nothing
        assert!(matches!(all("<path mask='url(#no)' d='M0 0h1v1'/>")[0].paint, Paint::Solid(_)));
        let p = all("<mask id='m'><image href='a.png'/></mask><path mask='url(#m)' d='M0 0h1v1'/>").remove(0);
        assert!(matches!(p.paint, Paint::Group(_, Some(Mask(m))) if m.is_empty()));
    }

    /// A real Mac's masks are an eighth as clear for two halves, wherever these stand.
    #[test]
    fn opacity_around_a_mask_counts() {
        let clear = |o: &str, on: &str, i: &str| {
            let g = all(&format!("<g {o}><g><mask id='m' {on}><path d='M1 1h2v2' {i}/></mask></g></g><path d='M0 0h9v9' mask='url(#m)'/>")).remove(0);
            let Paint::Group(_, Some(Mask(m))) = g.paint else { panic!() };
            match &m[0].paint {
                Paint::Group(p, None) => m[0].opacity * p[0].opacity,
                _ => m[0].opacity,
            }
        };
        let half = "opacity='.5'";
        assert_eq!([clear(half, "", ""), clear("", half, "")], [0.5; 2]);
        assert_eq!([clear(half, half, ""), clear(half, "", half), clear("", half, half)], [0.125; 3]);
    }

    #[test]
    fn a_round_gradient() {
        let r = |a: &str| {
            let Paint::Radial(r) = one(&format!("<radialGradient id='g' {a}><stop offset='1' stop-color='#fff'/><stop offset='.5'/></radialGradient><path fill='url(#g)' d='M10 10h20v10h-20z'/>")).paint else {
                panic!()
            };
            (r.center, r.radius, r.focus, r.transform, r.stops.iter().map(|s| s.0).collect::<Vec<_>>())
        };
        let half = vec![0.5, 1.0];
        assert_eq!(r(""), ([0.5; 2], 0.5, [0.5; 2], [20.0, 0.0, 0.0, 10.0, 10.0, 10.0], half.clone()));
        let user = "gradientUnits='userSpaceOnUse' cx='5' cy='6' r='7' fx='8' gradientTransform='translate(1 2)'";
        assert_eq!(r(user), ([5.0, 6.0], 7.0, [8.0, 6.0], [1.0, 0.0, 0.0, 1.0, 1.0, 2.0], half));
    }

    #[test]
    fn a_gradient_takes_over_from_another_and_goes_by_the_box() {
        let p = one("<linearGradient id='a' xlink:href='#b' y2='50%'/><linearGradient id='b' x1='.5' x2='.5'><stop/></linearGradient><path fill='url(#a)' d='M10 10h20v10h-20z'/>");
        let Paint::Gradient(g) = p.paint else { panic!() };
        assert_eq!((g.from, g.to, g.stops.len()), ([20.0, 10.0], [20.0, 15.0], 1));
    }

    #[test]
    fn what_is_used_is_drawn_where_it_is_used() {
        let p = one("<defs><path id='p' d='M0 0h1v1'/></defs><use xlink:href='#p' x='3' y='4' fill='red'/>");
        assert_eq!((p.outline.transform, p.paint), ([1.0, 0.0, 0.0, 1.0, 3.0, 4.0], Paint::Solid([1.0, 0.0, 0.0, 1.0])));
    }

    /// As a real Mac draws them, in a drawing in sRGB (1) and in Display P3 (3) alike.
    #[test]
    fn colours_that_name_their_space() {
        let p3 = from_p3([1.0, 0.25, 0.0], 1.0);
        for space in [1, 3] {
            let all = |inside: &str| read(&format!("<svg viewBox='0 0 9 9'>{inside}</svg>"), space);
            let fill = |c: &str| all(&format!("<path d='M0 0h1v1z' style='{c}'/>")).map(|mut l| l.1.remove(0).paint);
            assert_eq!(fill("fill:#fff;fill:color(display-p3 1 .25 0)").unwrap(), Paint::Solid(p3), "the last one counts");
            assert_eq!(fill("fill:Color(Display-P3 100% 25% 0%)").unwrap(), Paint::Solid(p3));
            assert_eq!(fill("fill:color(srgb 1 .25 0)").unwrap(), Paint::Solid([1.0, 0.25, 0.0, 1.0]));
            let line = all("<path d='M0 0h4' fill='none' stroke='color(display-p3 1 .25 0)'/>").unwrap().1.remove(0);
            assert_eq!(line.paint, Paint::Solid(p3));
            for bad in ["display-p3 1 1", "display-p3 1 1 1 1", "display-p3 1 1 1 / 0.5", "a98-rgb 1 1 1", "", "srgb a b c"] {
                assert!(fill(&format!("fill:color({bad})")).is_err(), "{bad}");
            }
        }
    }

    #[test]
    fn colours_with_names_and_numbers() {
        for (s, c) in [("RED", [1.0, 0.0, 0.0, 1.0]), ("rgba(255, 0,51,.5)", [1.0, 0.0, 0.2, 0.5]), ("#F0f", [1.0, 0.0, 1.0, 1.0]), ("transparent", [0.0; 4])] {
            assert_eq!(color(s).unwrap(), c);
        }
        assert!(["reddish", "hsl(1,2,3)", "#12345", "rgb(1,2)", "#ff00ff80"].iter().all(|s| color(s).is_err()));
    }

    #[test]
    fn a_small_drawing_cannot_ask_for_endless_work() {
        let mut s = String::from("<g id='a0'><path d='M0 0h1v1'/></g>");
        for i in 1..30 {
            s += &format!("<g id='a{i}'><use href='#a{0}'/><use href='#a{0}'/></g>", i - 1);
        }
        let empty = s.replace("<path d='M0 0h1v1'/>", "");
        for s in [s, empty] {
            assert!(read(&format!("<svg viewBox='0 0 1 1'><defs>{s}</defs><use href='#a29'/></svg>"), 1).is_err());
        }
    }
}
