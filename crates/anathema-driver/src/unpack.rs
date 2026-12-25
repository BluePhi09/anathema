//! Looks into what somebody sent and finds the one driver in it. This runs in a child with the rights of whoever asked:
//! archives and disk images are strangers' files, and their readers may fail in any way but this one.

use crate::files::{damaged, is_kext, no, Files, No, MOST_DRIVER, MOST_FILES, MOST_SENT};
use anathema_media::kdk::{hfs::Hfs, udif::Udif};
use anathema_media::readat::ReadAt;
use anathema_media::{apfs, zip::Zip};
use serde_json::{json, Value};
use std::io::{self, BufRead, Read, Write};
use std::sync::Arc;

#[derive(Clone)]
struct Bytes(Arc<Vec<u8>>);

impl ReadAt for Bytes {
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> io::Result<usize> {
        let from = (offset.min(self.0.len() as u64)) as usize;
        let n = buf.len().min(self.0.len() - from);
        buf[..n].copy_from_slice(&self.0[from..from + n]);
        Ok(n)
    }
    fn len(&self) -> u64 {
        self.0.len() as u64
    }
}

/// Only files inside a *.kext are worth reading.
fn wanted(path: &str) -> bool {
    path.split('/').rev().skip(1).any(is_kext) && !path.split('/').any(|c| c == "__MACOSX" || c == ".DS_Store")
}

fn zip(data: Vec<u8>) -> Result<Files, No> {
    let src = Bytes(Arc::new(data));
    let z = Zip::open(&src).map_err(damaged)?;
    let mut out = Files::default();
    for e in z.entries.iter().filter(|e| !e.name.ends_with('/') && wanted(&e.name)) {
        // the size in the list is only a promise: stop where it ends
        let room = MOST_SENT.saturating_sub(out.size());
        if e.size > room {
            return Err(no("too-big", []));
        }
        let mut d = Vec::new();
        z.reader(e).map_err(damaged)?.take(e.size + 1).read_to_end(&mut d).map_err(damaged)?;
        if d.len() as u64 != e.size {
            return Err(damaged(format!("{} has another size than the archive says", e.name)));
        }
        out.add(&e.name, d)?;
    }
    Ok(out)
}

type Listing = Vec<(String, Option<u64>)>;

/// Walks a volume: `list` gives the names in a folder (a size for files), `read` a file. `most` folders are looked at, so
/// that a volume whose folders contain each other ends.
fn walk(list: &dyn Fn(&str) -> anyhow::Result<Listing>, read: &dyn Fn(&str) -> anyhow::Result<Vec<u8>>) -> Result<Files, No> {
    let mut out = Files::default();
    let mut todo = vec![String::new()];
    let mut seen = 0;
    while let Some(dir) = todo.pop() {
        seen += 1;
        if seen > MOST_FILES {
            return Err(no("too-big", []));
        }
        for (name, size) in list(&dir).map_err(damaged)? {
            let path = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            match size {
                None if path.split('/').count() < 24 => todo.push(path),
                None => return Err(damaged("folders without an end")),
                Some(n) if wanted(&path) => {
                    if n > MOST_DRIVER {
                        return Err(no("too-big", []));
                    }
                    out.add(&path, read(&path).map_err(damaged)?)?;
                }
                Some(_) => {}
            }
        }
    }
    Ok(out)
}

fn dmg(data: Vec<u8>) -> Result<Files, No> {
    let image = Udif::open(Arc::new(Bytes(Arc::new(data)))).map_err(damaged)?;
    for (i, _) in image.partitions().iter().enumerate() {
        if let Ok(h) = image.open_partition(i).and_then(|p| Hfs::open(Arc::new(p))) {
            return walk(&|d| h.list_dir(d), &|p| {
                let f = h.open_file(p)?;
                Ok(f.read_vec(0, f.len().min(MOST_DRIVER) as usize)?)
            });
        }
        let Ok(c) = image.open_partition(i).and_then(|p| apfs::open_disk(Box::new(p))) else { continue };
        let v = c.open_volume(0).map_err(damaged)?;
        let list = |dir: &str| -> anyhow::Result<Listing> {
            let mut all = Vec::new();
            for e in v.list_dir(v.lookup(&format!("/{dir}"), false)?.id)? {
                match e.kind_char() {
                    'd' => all.push((e.name, None)),
                    '-' => all.push((e.name.clone(), Some(v.inode(e.id)?.logical_size()))),
                    // a link is worth nothing here, but one inside a driver would be missing from it
                    _ => anyhow::ensure!(!wanted(&format!("{dir}/{}", e.name)), "{} is a link", e.name),
                }
            }
            Ok(all)
        };
        return walk(&list, &|p| v.read_file(&v.lookup(&format!("/{p}"), false)?));
    }
    Err(damaged("no volume we can read in this disk image"))
}

/// `sent` is a driver's folder, or one archive: then the driver in it.
pub fn find(name: &str, sent: Files) -> Result<(String, Files), No> {
    let one = (sent.len() == 1).then(|| sent.iter().next().map(|(p, _)| p.to_lowercase())).flatten();
    let (name, files) = match one {
        Some(p) if p.ends_with(".zip") || p.ends_with(".dmg") => {
            let data = sent.iter().next().map(|(_, d)| d.clone()).unwrap_or_default();
            if p.ends_with(".zip") { zip(data)? } else { dmg(data)? }.driver()?
        }
        _ if !is_kext(name) || !crate::files::good_path(name) || name.contains('/') => return Err(no("not-a-driver", [])),
        _ if sent.size() > MOST_DRIVER => return Err(no("too-big", [])),
        _ => (name.to_string(), sent),
    };
    if !files.iter().any(|(p, _)| p == "Contents/Info.plist" || p == "Info.plist") {
        return Err(no("not-a-driver", [name]));
    }
    Ok((name, files.plain_plists()?))
}

/// The child's work: a list of files comes in, the driver's files or `{"code":...}` go out.
pub fn child(input: &mut dyn BufRead, out: &mut dyn Write) -> io::Result<()> {
    let found = read_head(input).map_err(damaged).and_then(|h| Files::receive(&h, input)).and_then(|(n, f)| find(&n, f));
    match found {
        Ok((name, files)) => files.send(&name, out),
        Err(n) => writeln!(out, "{}", json!({"code": n.code, "names": n.names})),
    }
}

/// One line of JSON, at most 2 MB of it.
pub fn read_head(input: &mut dyn BufRead) -> io::Result<Value> {
    let mut line = Vec::new();
    input.take(2 << 20).read_until(b'\n', &mut line)?;
    if line.is_empty() {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    serde_json::from_slice(&line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// The answer of a child.
pub fn from_child(input: &mut dyn BufRead) -> Result<(String, Files), No> {
    let head = read_head(input).map_err(|_| damaged("its files can't be read"))?;
    if let Some(code) = head["code"].as_str() {
        return Err(no(code, head["names"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string)));
    }
    let (name, files) = Files::receive(&head, input)?;
    // the child had a stranger's bytes in its hands: nothing it says is taken for granted
    if !is_kext(&name) || !crate::files::good_path(&name) || name.contains('/') || files.size() > MOST_DRIVER {
        return Err(damaged("its files can't be read"));
    }
    Ok((name, files))
}
