//! Start jobs that came along: which of them may go in place.

use crate::fd::Dir;
use plist::{Dictionary, Value};
use std::io::Read;
use std::path::{Path, PathBuf};

pub const FOLDERS: [&str; 2] = ["Library/LaunchDaemons", "Library/LaunchAgents"];

pub fn read(b: &[u8]) -> Option<Dictionary> {
    Value::from_reader(std::io::Cursor::new(b)).ok()?.into_dictionary()
}

pub fn label(d: &Dictionary) -> Option<String> {
    d.get("Label")?.as_string().map(str::to_lowercase)
}

/// The labels in use here, small letters.
pub fn in_use(root: &Dir) -> Vec<String> {
    let mut all = Vec::new();
    for f in ["Library/LaunchDaemons", "Library/LaunchAgents", "System/Library/LaunchDaemons", "System/Library/LaunchAgents"] {
        let Ok(d) = root.walk(f) else { continue };
        for n in d.list().unwrap_or_default() {
            let mut b = Vec::new();
            if d.file(&n).is_ok_and(|f| f.take(4 << 20).read_to_end(&mut b).is_ok()) {
                all.extend(read(&b).as_ref().and_then(label));
            }
        }
    }
    all
}

/// Why this job stays out, or nothing. It only looks at the program; `root` is "/" but in tests.
pub fn refused(d: &Dictionary, root: &Path, in_use: &[String]) -> Option<String> {
    let Some(l) = label(d) else { return Some("it has no name".into()) };
    if ["com.anathema.", "net.summyt.", "com.apple."].iter().any(|p| l.starts_with(p)) {
        return Some("its name belongs to the system".into());
    }
    if in_use.contains(&l) {
        return Some("a job of that name is here already".into());
    }
    let program = d.get("Program").or_else(|| d.get("ProgramArguments")?.as_array()?.first()).and_then(Value::as_string);
    let Some(p) = program else { return Some("it names no program".into()) };
    let places: Vec<PathBuf> = match p.strip_prefix('/') {
        Some(p) => vec![root.join(p)],
        None => ["usr/bin", "bin", "usr/sbin", "sbin"].iter().map(|d| root.join(d).join(p)).collect(),
    };
    let Some(f) = places.iter().find(|p| p.is_file()) else { return Some(format!("its program isn't here: {p}")) };
    match runs_here(f) {
        Ok(true) => None,
        Ok(false) => Some(format!("its program is for Apple silicon only: {p}")),
        Err(e) => Some(format!("its program can't be read: {e}")),
    }
}

/// False only for a Mach-O without x86_64 code; scripts and the like run.
fn runs_here(p: &Path) -> std::io::Result<bool> {
    let mut b = Vec::new();
    std::fs::File::open(p)?.take(4096).read_to_end(&mut b)?;
    let at = |i: usize, big: bool| b.get(i..i + 4).map(|w| if big { u32::from_be_bytes(w.try_into().unwrap()) } else { u32::from_le_bytes(w.try_into().unwrap()) });
    const X86_64: u32 = 0x0100_0007;
    Ok(match (at(0, true), at(0, false)) {
        (_, Some(0xfeed_facf | 0xfeed_face)) => at(4, false) == Some(X86_64),
        (Some(m @ (0xcafe_babe | 0xcafe_babf)), _) => {
            let step = if m == 0xcafe_babe { 20 } else { 32 };
            (0..at(4, true).unwrap_or(0).min(64) as usize).any(|i| at(8 + i * step, true) == Some(X86_64))
        }
        _ => true,
    })
}
