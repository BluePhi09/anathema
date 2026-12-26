//! Checks every bundle of an installed disk against its own seal, without a Mac: what `codesign --verify` would say of
//! the resources. Reads only. `seal_check DISK [VOLUME-NAME] > out.tsv`, one line per bundle and one per file that differs:
//!   B bundle  slot3: ok|absent|other|unsigned|noexe  sealed files  differing  sha256 of CodeResources  program
//!   F bundle  file  changed|missing|link|nested-missing|nested-cdhash|nested-ok|nested-req-ok|no-hash|extra
//! extra = in the bundle, not in its seal, and none of the names Apple's rules leave out. Not looked at: certificates, whether requirements hold.
use anathema_media::{apfs, plist::Value, plist_io};
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

fn be32(b: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_be_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize)
}
fn le32(b: &[u8], o: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize)
}

/// (cdhash, special slot 3) of the SHA-256 code directory of each slice, x86_64 first
fn signatures(d: &[u8]) -> Vec<(Vec<u8>, Option<Vec<u8>>)> {
    let mut thin = vec![];
    if be32(d, 0) == Some(0xcafe_babe) {
        for i in 0..be32(d, 4).unwrap_or(0).min(8) {
            let at = 8 + 20 * i;
            if let (Some(cpu), Some(o), Some(n)) = (be32(d, at), be32(d, at + 8), be32(d, at + 12)) {
                if let Some(s) = d.get(o..o + n) {
                    if cpu == 0x0100_0007 { thin.insert(0, s) } else { thin.push(s) }
                }
            }
        }
    } else {
        thin.push(d);
    }
    thin.into_iter().filter_map(one).collect()
}
fn one(m: &[u8]) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
    if le32(m, 0)? != 0xfeed_facf {
        return None;
    }
    let mut at = 32;
    for _ in 0..le32(m, 16)? {
        if le32(m, at)? == 0x1d {
            let sb = m.get(le32(m, at + 8)?..)?;
            let mut best = None;
            for i in 0..be32(sb, 8)? {
                let cd = sb.get(be32(sb, 16 + 8 * i)?..)?;
                if be32(cd, 0)? == 0xfade_0c02 && cd[37] == 2 {
                    let cd = cd.get(..be32(cd, 4)?)?;
                    let (h, n) = (be32(cd, 16)?, be32(cd, 24)?);
                    let slot = (n >= 3).then(|| cd[h - 96..h - 64].to_vec()).filter(|s| s.iter().any(|b| *b != 0));
                    best = Some((Sha256::digest(cd)[..20].to_vec(), slot));
                }
            }
            return best;
        }
        at += le32(m, at + 4)?.max(8);
    }
    None
}

fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let c = apfs::open_image(std::path::Path::new(&a[1]))?;
    let vols = c.volumes()?;
    for v in &vols {
        eprintln!("volume {} {} role {}", v.index, v.name, v.role);
    }
    let v = c.open_volume(vols.iter().find(|v| a.get(2).map_or(v.role == 1, |n| *n == v.name)).or(vols.first()).context("no volume")?.index)?;
    let (mut paths, mut stack) = (BTreeMap::new(), vec![(String::new(), 2u64)]);
    while let Some((dir, id)) = stack.pop() {
        for d in v.list_dir(id)? {
            let p = format!("{dir}/{}", d.name);
            if d.kind_char() == 'd' {
                stack.push((p.clone(), d.id));
            }
            paths.insert(p, (d.kind_char(), d.id));
        }
    }
    eprintln!("{} paths", paths.len());
    let read = |p: &str| -> Option<Vec<u8>> { paths.get(p).filter(|e| e.0 == '-').and_then(|e| v.read_file(&v.inode(e.1).ok()?).ok()) };
    // the program of a bundle whose seal lies under `base`
    let program_path = |base: &str| -> Option<String> {
        let (info, dir, bundle) = match base.strip_suffix("/Contents") {
            Some(b) => (format!("{base}/Info.plist"), format!("{base}/MacOS"), b),
            None if base.contains(".framework/Versions/") => (format!("{base}/Resources/Info.plist"), base.to_string(), base.split("/Versions/").next()?),
            None => (format!("{base}/Info.plist"), base.to_string(), base),
        };
        let name = read(&info).and_then(|b| plist_io::parse_any(&b).ok()).and_then(|(p, _)| p.get("CFBundleExecutable").and_then(Value::as_str).map(str::to_string));
        let name = name.unwrap_or_else(|| bundle.rsplit('/').next().unwrap_or("").rsplit_once('.').map_or(String::new(), |x| x.0.to_string()));
        Some(format!("{dir}/{name}"))
    };
    let program = |base: &str| read(&program_path(base)?);
    // the seal's folder for nested code named by its path
    let nested = |p: &str| -> Option<Vec<u8>> {
        if paths.get(p)?.0 == '-' {
            return read(p);
        }
        if paths.contains_key(&format!("{p}/Contents")) {
            return program(&format!("{p}/Contents"));
        }
        let cur = paths.get(&format!("{p}/Versions/Current")).filter(|e| e.0 == 'l').and_then(|e| v.readlink(&v.inode(e.1).ok()?).ok());
        program(&cur.map_or(p.to_string(), |c| format!("{p}/Versions/{c}")))
    };
    let mut seals: Vec<&String> = paths.keys().filter(|p| p.ends_with("/_CodeSignature/CodeResources")).collect();
    seals.sort();
    for s in seals {
        let base = s.trim_end_matches("/_CodeSignature/CodeResources");
        let Some(raw) = read(s) else {
            let (kind, id) = paths[s];
            println!("B\t{base}\tnoseal\t{kind} {:?}", v.inode(id).and_then(|i| v.read_file(&i)).map(|d| d.len()).map_err(|e| format!("{e:#}")));
            continue;
        };
        let digest = Sha256::digest(&raw).to_vec();
        let slot = match program(base) {
            None => "noexe",
            Some(m) => match signatures(&m).first() {
                None => "unsigned",
                Some((_, None)) => "absent",
                Some((_, Some(x))) if *x == digest => "ok",
                _ => "other",
            },
        };
        let plist = match plist_io::parse_any(&raw) {
            Ok(p) => p.0,
            Err(e) => {
                println!("B\t{base}\t{slot}\tunreadable {e:#}");
                continue;
            }
        };
        let (mut n, mut bad) = (0, 0);
        if let Some(Value::Dict(files)) = plist.get("files2") {
            for (f, e) in files {
                n += 1;
                let p = format!("{base}/{f}");
                let data = |k: &str| match e.get(k) { Some(Value::Data(d)) => Some(d.clone()), _ => None };
                let what = if let Some(h) = data("hash2") {
                    match read(&p) {
                        None if matches!(e.get("optional"), Some(Value::Bool(true))) => "",
                        None => "missing",
                        Some(d) if Sha256::digest(&d)[..] == h[..] => "",
                        _ => "changed",
                    }
                } else if let Some(t) = e.get("symlink").and_then(Value::as_str) {
                    match paths.get(&p) {
                        Some(('l', id)) if v.readlink(&v.inode(*id)?)? == t => "",
                        _ => "link",
                    }
                } else if let Some(h) = data("cdhash") {
                    match nested(&p) {
                        None => "nested-missing",
                        Some(m) if signatures(&m).iter().any(|s| s.0 == h) => "nested-ok",
                        _ => "nested-cdhash",
                    }
                } else if e.get("requirement").is_some() {
                    if nested(&p).is_some_and(|m| !signatures(&m).is_empty()) { "nested-req-ok" } else { "nested-missing" }
                } else {
                    "no-hash"
                };
                if !what.is_empty() {
                    bad += usize::from(!what.ends_with("-ok"));
                    println!("F\t{base}\t{f}\t{what}");
                }
            }
        }
        if let (true, Some(Value::Dict(files))) = (slot != "noexe", plist.get("files2")) {
            let listed: std::collections::HashSet<&str> = files.iter().map(|f| f.0.as_str()).collect();
            let from = format!("{base}/");
            for (p, e) in paths.range(from.clone()..).take_while(|(p, _)| p.starts_with(&from)) {
                let f = &p[from.len()..];
                let last = f.rsplit('/').next().unwrap_or("");
                let inside = f.match_indices('/').any(|(i, _)| listed.contains(&f[..i]));
                let known = f.starts_with("_CodeSignature/") || ["Info.plist", "PkgInfo", "Resources/Info.plist"].contains(&f) || [".DS_Store", "locversion.plist"].contains(&last);
                let main = f.strip_prefix("MacOS/").unwrap_or(f) == base.trim_end_matches("/Contents").split("/Versions/").next().unwrap_or("").rsplit('/').next().unwrap_or("").rsplit_once('.').map_or("", |x| x.0);
                if e.0 != 'd' && !listed.contains(f) && !inside && !known && !main {
                    println!("F\t{base}\t{f}\textra");
                }
            }
        }
        let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        println!("B\t{base}\t{slot}\t{n}\t{bad}\t{hex}\t{}", program_path(base).unwrap_or_default());
    }
    Ok(())
}
