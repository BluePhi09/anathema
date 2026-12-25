//! The files of one driver on their way from whoever sends them: a line of JSON with their names and sizes, then their
//! bytes. The same form comes over the socket, goes to the child that looks into archives, and comes back from it.

use anathema_media::hash::sha256;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

pub const MOST_FILES: usize = 4000;
/// everything somebody may send, archives included
pub const MOST_SENT: u64 = 256 << 20;
/// one driver
pub const MOST_DRIVER: u64 = 64 << 20;

/// Why a file is no driver we can use, as a code of the interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct No {
    pub code: String,
    pub names: Vec<String>,
}

pub fn no(code: &str, names: impl IntoIterator<Item = String>) -> No {
    No { code: code.into(), names: names.into_iter().take(20).collect() }
}

pub fn damaged(why: impl std::fmt::Display) -> No {
    no("damaged", [why.to_string()])
}

/// Paths with `/` between their parts, and what is in the files. Never a link, never a way out of the folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Files(BTreeMap<String, Vec<u8>>);

pub fn good_path(p: &str) -> bool {
    let part = |c: &str| !c.is_empty() && c != "." && c != ".." && c.len() <= 255;
    p.len() <= 900 && p.split('/').count() <= 24 && p.split('/').all(part) && !p.chars().any(char::is_control)
}

impl Files {
    pub fn add(&mut self, path: &str, data: Vec<u8>) -> Result<(), No> {
        // the Finder's notes are no part of a driver
        if path.rsplit('/').next() == Some(".DS_Store") {
            return Ok(());
        }
        if !good_path(path) {
            return Err(damaged(format!("a file has a name that is not allowed: {:?}", path.chars().take(80).collect::<String>())));
        }
        if self.0.len() >= MOST_FILES || self.size() + data.len() as u64 > MOST_SENT {
            return Err(no("too-big", []));
        }
        if self.0.insert(path.into(), data).is_some() {
            return Err(damaged(format!("{path} is there twice")));
        }
        Ok(())
    }

    pub fn size(&self) -> u64 {
        self.0.values().map(|d| d.len() as u64).sum()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &Vec<u8>)> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// One checksum for all of them: another name, another byte or another file gives another one.
    pub fn digest(&self) -> String {
        let all: String = self.0.iter().map(|(p, d)| format!("{p}\0{}\n", sha256(d))).collect();
        sha256(all.as_bytes())
    }

    /// The one driver in here and its name: the topmost folders called something.kext count.
    pub fn driver(self) -> Result<(String, Files), No> {
        let mut found: BTreeMap<String, Files> = BTreeMap::new();
        for (path, data) in self.0 {
            let parts: Vec<&str> = path.split('/').collect();
            let Some(i) = parts[..parts.len() - 1].iter().position(|c| is_kext(c)) else { continue };
            // what the Finder's archives and compilers put beside it
            if parts[..i].iter().any(|c| *c == "__MACOSX" || c.to_lowercase().ends_with(".dsym")) {
                continue;
            }
            found.entry(parts[..=i].join("/")).or_default().0.insert(parts[i + 1..].join("/"), data);
        }
        if found.len() > 1 {
            return Err(no("several", found.into_keys().map(|k| k.rsplit('/').next().unwrap_or_default().to_string())));
        }
        let (at, files) = found.pop_first().ok_or_else(|| no("none", []))?;
        if files.size() > MOST_DRIVER {
            return Err(no("too-big", []));
        }
        Ok((at.rsplit('/').next().unwrap_or_default().into(), files))
    }

    /// Info.plist can be a binary one, which the linker doesn't read. Runs in the child: these are a stranger's bytes.
    pub fn plain_plists(mut self) -> Result<Files, No> {
        for (path, data) in self.0.iter_mut() {
            if path == "Info.plist" || path.ends_with("/Info.plist") {
                let (v, binary) = anathema_media::plist_io::parse_any(data).map_err(|e| damaged(format!("{path}: {e:#}")))?;
                if binary {
                    *data = anathema_media::plist_io::to_xml(&v).into_bytes();
                }
            }
        }
        Ok(self)
    }

    /// Writes them into the new folder `to`. Names the volume takes for the same one are an error, not a file over a file.
    pub fn write(&self, to: &Path) -> io::Result<()> {
        let mut lower = HashSet::new();
        for (path, data) in &self.0 {
            if !lower.insert(path.to_lowercase()) {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("{path} is there twice")));
            }
            let at = to.join(path);
            fs::create_dir_all(at.parent().unwrap_or(to))?;
            fs::OpenOptions::new().write(true).create_new(true).open(&at)?.write_all(data)?;
        }
        Ok(())
    }

    pub fn send(&self, name: &str, out: &mut dyn Write) -> io::Result<()> {
        let list: Vec<Value> = self.0.iter().map(|(p, d)| json!({"path": p, "size": d.len()})).collect();
        writeln!(out, "{}", json!({"name": name, "files": list}))?;
        self.0.values().try_for_each(|d| out.write_all(d))?;
        out.flush()
    }

    /// The bytes after `head`. Sizes are believed only as far as bytes really come.
    pub fn receive(head: &Value, from: &mut dyn Read) -> Result<(String, Files), No> {
        let name = head["name"].as_str().unwrap_or("").to_string();
        let list = head["files"].as_array().ok_or_else(|| damaged("no list of files"))?;
        let mut room = MOST_SENT;
        let mut files = Files::default();
        if list.len() > MOST_FILES {
            return Err(no("too-big", []));
        }
        for f in list {
            let (Some(path), Some(size)) = (f["path"].as_str(), f["size"].as_u64()) else { return Err(damaged("the list of files")) };
            room = room.checked_sub(size).ok_or_else(|| no("too-big", []))?;
            let mut data = Vec::new();
            from.take(size).read_to_end(&mut data).map_err(damaged)?;
            if data.len() as u64 != size {
                return Err(damaged("cut short"));
            }
            files.add(path, data)?;
        }
        Ok((name, files))
    }
}

pub fn is_kext(name: &str) -> bool {
    name.len() > 5 && name.to_lowercase().ends_with(".kext")
}

/// The files under a folder, for the Terminal tool. Links are left out with an error: they could point anywhere.
pub fn from_folder(dir: &Path) -> Result<Files, No> {
    fn walk(at: &Path, rel: &str, out: &mut Files) -> Result<(), No> {
        for e in fs::read_dir(at).map_err(damaged)? {
            let e = e.map_err(damaged)?;
            let name = e.file_name().into_string().map_err(|_| damaged("a name that is no text"))?;
            let path = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let kind = e.file_type().map_err(damaged)?;
            if kind.is_dir() {
                walk(&e.path(), &path, out)?;
            } else if kind.is_file() {
                if e.metadata().map_err(damaged)?.len() > MOST_SENT {
                    return Err(no("too-big", []));
                }
                out.add(&path, fs::read(e.path()).map_err(damaged)?)?;
            } else if kind.is_symlink() {
                return Err(damaged(format!("{path} is a link")));
            }
        }
        Ok(())
    }
    let mut out = Files::default();
    walk(dir, "", &mut out)?;
    Ok(out)
}
