//! Resealing a bundle after its code was replaced.
//!
//! m27aot signs one Mach-O at a time. A bundle's signature also covers its Info.plist and every
//! other file in it (`_CodeSignature/CodeResources`), and without that `SMAppService.register`
//! fails with -67056. This writes what `codesign -s -` writes for the bundles that changed,
//! inside out, and puts the two hashes into the signature m27aot left on the main executable.

use crate::code_resources::{bad, bind, code_entry, document, file_entry, omitted, slices, xml, NESTED};
use crate::install;
use crate::macho::{self, Kind};
use anathema_media::{hash, plist_io};
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

struct Bundle {
    /// the folder that holds `_CodeSignature`: `Contents`, or a framework's current version
    root: PathBuf,
    info: PathBuf,
    exe: PathBuf,
}

/// A file's contents, read without following a link anywhere on the way.
fn read(path: &Path) -> io::Result<Vec<u8>> {
    let mut data = vec![];
    install::open_read(path)?.read_to_end(&mut data)?;
    Ok(data)
}

/// Whether `path` is what it looks like: inside `dir`, with no link anywhere in it.
fn plain(dir: &Path, path: &Path) -> bool {
    path.canonicalize().is_ok_and(|c| c == path && c.starts_with(dir))
}

/// A folder that is signed as one piece of code. Resource-only bundles are not.
fn bundle(dir: &Path) -> Option<Bundle> {
    let ext = dir.extension()?.to_str()?;
    let (root, info, exe_dir) = if ext == "framework" {
        let root = dir.join("Versions/Current").canonicalize().ok()?;
        (root.clone(), root.join("Resources/Info.plist"), root)
    } else if ["app", "xpc", "appex", "plugin", "bundle"].contains(&ext) {
        let root = dir.join("Contents");
        (root.clone(), root.join("Info.plist"), root.join("MacOS"))
    } else {
        return None;
    };
    // no link may lead the seal outside the bundle: a framework's Current, Contents, MacOS
    if !plain(dir, &root) || !plain(dir, &info) {
        return None;
    }
    let (plist, _) = plist_io::parse_any(&read(&info).ok()?).ok()?;
    let name = match plist.get("CFBundleExecutable").and_then(|n| n.as_str()) {
        Some(n) if !n.contains('/') => n.to_string(),
        Some(_) => return None,
        None => dir.file_stem()?.to_str()?.to_string(),
    };
    let exe = exe_dir.join(name);
    (plain(dir, &exe) && exe.is_file()).then_some(Bundle { root, info, exe })
}

struct Seal<'a> {
    changed: &'a [PathBuf],
    files: BTreeMap<String, String>,
}

impl Seal<'_> {
    /// Adds everything under `dir` to the seal of the bundle whose content root is `root`.
    fn walk(&mut self, root: &Path, dir: &Path, main: &Path) -> io::Result<()> {
        for e in std::fs::read_dir(dir)? {
            let path = e?.path();
            let rel = path.strip_prefix(root).map_err(|_| bad("outside the bundle"))?.to_str().ok_or_else(|| bad("file name"))?.to_string();
            if omitted(&rel) || path == main {
                continue;
            }
            let kind = std::fs::symlink_metadata(&path)?.file_type();
            let nested = !rel.contains('/') || NESTED.iter().any(|n| rel.starts_with(n));
            if kind.is_symlink() {
                let to = std::fs::read_link(&path)?;
                let to = to.to_str().ok_or_else(|| bad("link"))?;
                self.files.insert(rel, format!("<dict><key>symlink</key><string>{}</string></dict>", xml(to)));
            } else if kind.is_dir() {
                match bundle(&path).filter(|_| nested) {
                    Some(b) => {
                        seal_bundle(&b, self.changed)?;
                        self.files.insert(rel, code_entry(&read(&b.exe)?)?);
                    }
                    None => self.walk(root, &path, main)?,
                }
            } else if nested && macho::read(&path).is_ok_and(|m| m.kind != Kind::Other) {
                self.files.insert(rel, code_entry(&read(&path)?)?);
            } else {
                let hex = hash::sha256_reader(install::open_read(&path)?, &mut |_| {})?;
                let sum: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap_or(0)).collect();
                self.files.insert(rel, file_entry(&sum));
            }
        }
        Ok(())
    }
}

/// Reseals `b` if anything in it changed. Nested bundles go first: its seal names their hashes.
fn seal_bundle(b: &Bundle, changed: &[PathBuf]) -> io::Result<()> {
    if !changed.iter().any(|c| c.starts_with(&b.root)) {
        return Ok(());
    }
    let mut seal = Seal { changed, files: BTreeMap::new() };
    seal.walk(&b.root, &b.root, &b.exe)?;
    let plist = document(&seal.files);

    let exe = read(&b.exe)?;
    // a universal main executable keeps its developer's signature and can't be given a new seal
    if slices(&exe)?.len() != 1 {
        eprintln!("not resealed, its main program was not translated: {}", b.exe.display());
        return Ok(());
    }
    let signed = bind(&exe, &read(&b.info)?, plist.as_bytes())?;
    let old = install::open_read(&b.exe)?.metadata()?;
    let dir = b.root.join("_CodeSignature");
    install::make_dir(&dir, old.uid(), old.gid())?;
    install::write_new(&dir.join("CodeResources"), plist.as_bytes(), old.uid(), old.gid(), 0o644)?;
    install::write_new(&b.exe, &signed, old.uid(), old.gid(), old.mode())
}

/// Reseals `app` and the bundles inside it that hold any of the `changed` files. `app` and
/// `changed` must be canonical.
pub fn reseal(app: &Path, changed: &[PathBuf]) -> io::Result<()> {
    match bundle(app) {
        Some(b) => seal_bundle(&b, changed),
        None => Err(bad("the app has no main executable")),
    }
}
