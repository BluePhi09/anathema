//! `anathema-mkkext -o EXECUTABLE OBJECT.o...`: links clang objects into a kext executable for anathema-kc.

use anyhow::{bail, Context, Result};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut out, mut inputs) = (None, Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-o" => out = it.next().cloned(),
            _ => inputs.push(a.clone()),
        }
    }
    let Some(out) = out.filter(|_| !inputs.is_empty()) else { bail!("usage: anathema-mkkext -o EXECUTABLE OBJECT.o...") };
    let objs = inputs.iter().map(|p| std::fs::read(p).with_context(|| format!("reading {p}"))).collect::<Result<Vec<_>>>()?;
    let kext = anathema_kc::kext_object::mkkext(objs)?;
    std::fs::write(&out, kext).with_context(|| format!("writing {out}"))
}
