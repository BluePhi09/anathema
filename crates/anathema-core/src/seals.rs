//! The seals of the bundles our translated programs lie in.
//!
//! A bundle's signature is its main program's: special slot 3 of the code directory is the hash of the bundle's
//! `_CodeSignature/CodeResources`, which lists its files. Without it macOS calls the whole bundle modified. m27aot takes
//! Apple's entry over from the original, but its inputs here are single files (often blobs), so it can't look at the
//! CodeResources; this step does, with the file the volume gets. Anathema.app is ours and is sealed anew over its
//! translated programs.

use crate::ev;
use anathema_translate::code_resources::seal_files;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Anathema.app's new CodeResources in the translation folder, for the payload.
pub const COMPANION_SEAL: &str = "Anathema.app.CodeResources";

/// Where the CodeResources of the bundle whose main program is `rel` lies (m27aot's `code_resources_of`).
fn resources_of(rel: &str) -> Option<String> {
    let dir = rel.rsplit_once('/')?.0;
    Some(format!("{}/_CodeSignature/CodeResources", dir.strip_suffix("/MacOS").filter(|d| d.ends_with("/Contents")).unwrap_or(dir)))
}

/// Special slot 3 of a thin Mach-O's SHA-256 code directory.
pub fn seal_in(thin: &[u8]) -> Option<[u8; 32]> {
    if thin.get(..4)? != [0xcf, 0xfa, 0xed, 0xfe] {
        return None;
    }
    let le = |o: usize| Some(u32::from_le_bytes(thin.get(o..o + 4)?.try_into().ok()?) as usize);
    let mut at = 32;
    let mut sig = None;
    for _ in 0..le(16)? {
        if le(at)? == 0x1d {
            sig = Some(le(at + 8)?);
        }
        at += le(at + 4)?.max(8);
    }
    let sb = thin.get(sig?..)?;
    let be = |o: usize| Some(u32::from_be_bytes(sb.get(o..o + 4)?.try_into().ok()?) as usize);
    for i in 0..be(8)?.min(64) {
        let cd = be(16 + 8 * i)?;
        if be(cd)? == 0xfade_0c02 && sb.get(cd + 36..cd + 38)? == [32, 2] && be(cd + 24)? >= 3 {
            let o = (cd + be(cd + 16)?).checked_sub(96)?;
            let h: [u8; 32] = sb.get(o..o + 32)?.try_into().ok()?;
            return (h != [0; 32]).then_some(h);
        }
    }
    None
}

#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    /// programs whose seal names the CodeResources the volume gets
    pub sealed: usize,
    /// programs with a seal whose bundle has no CodeResources on the volume
    pub alone: usize,
    /// programs whose seal named another file: signed again without it
    pub wrong: Vec<String>,
    /// programs Apple sealed whose build has no seal: an older m27aot made it (`--aot-from`)
    pub lost: Vec<String>,
}

/// Compares the seal in every build of `aotdir`/list.tsv with the CodeResources the volume gets (`volume` reads a file of it, by path).
/// One that names another file is taken out (`unseal`): macOS then says what it said before seals were kept, and nobody
/// vouches for files Apple didn't seal. `volume` also gives the originals of the programs.
pub fn check(aotdir: &Path, volume: impl Fn(&str) -> Result<Option<Vec<u8>>>, unseal: impl Fn(&Path, &[u8]) -> Result<()>) -> Result<Summary> {
    let list = fs::read_to_string(aotdir.join("list.tsv"))?;
    let mut sum = Summary::default();
    for (rel, file) in list.lines().filter_map(|l| l.split_once('\t')) {
        let p = aotdir.join(file);
        let seal = seal_in(&fs::read(&p).with_context(|| format!("reading {}", p.display()))?);
        let Some(at) = resources_of(rel) else { continue };
        let there = volume(&at)?;
        let Some(seal) = seal else {
            if there.is_some() && volume(rel)?.is_some_and(|original| seal_in(&original).is_some()) {
                sum.lost.push(rel.to_string());
            }
            continue;
        };
        match there {
            None => sum.alone += 1,
            Some(f) if Sha256::digest(&f)[..] == seal => sum.sealed += 1,
            Some(f) => {
                ev::warn(format!("{rel}: its bundle's CodeResources is not the one Apple sealed; signed without a seal"));
                unseal(&p, &f)?;
                sum.wrong.push(rel.to_string());
            }
        }
    }
    if let Some(first) = sum.lost.first() {
        ev::warn(format!("{} programs lost their bundle's seal, {first} for one: made by an older m27aot", sum.lost.len()));
    }
    ev::log(format!("bundle seals: {} programs name their bundle's CodeResources, {} have none to compare, {} signed without", sum.sealed, sum.alone, sum.wrong.len()));
    Ok(sum)
}

/// Signs `program` again with m27aot, which drops the seal that doesn't fit `resources` and keeps everything else.
pub fn unseal_with(m27aot: &Path, program: &Path, resources: &[u8]) -> Result<()> {
    let f = program.with_extension("CodeResources");
    fs::write(&f, resources)?;
    let (ident, ents) = crate::importcheck::signature_of(&fs::read(program)?)?;
    let e = program.with_extension("seal-ents");
    let mut cmd = Command::new(m27aot);
    crate::root::keep_requirements(&mut cmd);
    cmd.arg("--sign").arg(program).arg("--code-resources").arg(&f);
    if let Some(i) = ident {
        cmd.arg("--ident").arg(i);
    }
    if let Some(x) = ents {
        fs::write(&e, x)?;
        cmd.arg("--entitlements").arg(&e);
    }
    let r = cmd.output().with_context(|| format!("running {}", m27aot.display()));
    let _ = fs::remove_file(&f);
    let _ = fs::remove_file(&e);
    let r = r?;
    anyhow::ensure!(r.status.success(), "m27aot --sign {}: {}", program.display(), String::from_utf8_lossy(&r.stderr).trim());
    anyhow::ensure!(seal_in(&fs::read(program)?).is_none(), "{} still has a seal that doesn't fit", program.display());
    Ok(())
}

fn files_below(dir: &Path, rel: &str, out: &mut BTreeMap<String, Vec<u8>>) -> Result<()> {
    for e in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let e = e?;
        let rel = format!("{rel}{}", e.file_name().to_string_lossy());
        if e.file_type()?.is_dir() {
            files_below(&e.path(), &format!("{rel}/"), out)?;
        } else {
            out.insert(rel, fs::read(e.path())?);
        }
    }
    Ok(())
}

/// Seals Anathema.app (`app`, the arm64 bundle from the assets) over its translated `programs` (name, file in `aotdir`):
/// the main one, the first, is signed again in place, the new CodeResources goes to `aotdir`/[`COMPANION_SEAL`].
pub fn companion(app: &Path, aotdir: &Path, programs: &[(&str, PathBuf)]) -> Result<()> {
    let mut files = BTreeMap::new();
    files_below(&app.join("Contents"), "", &mut files)?;
    files.retain(|rel, _| !rel.starts_with("MacOS/") && !rel.starts_with("_CodeSignature/"));
    for (name, file) in programs {
        files.insert(format!("MacOS/{name}"), fs::read(file).with_context(|| format!("reading {}", file.display()))?);
    }
    let (main, file) = programs.first().context("the companion app has no program")?;
    let (seal, signed) = seal_files(&files, &format!("MacOS/{main}")).with_context(|| format!("sealing {}", app.display()))?;
    let tmp = file.with_extension("sealed");
    fs::write(&tmp, signed)?;
    fs::set_permissions(&tmp, fs::metadata(file)?.permissions())?;
    fs::rename(&tmp, file)?;
    fs::write(aotdir.join(COMPANION_SEAL), seal)?;
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A thin Mach-O with a code directory of `slots` special slots, slot 3 = `seal`.
    pub(crate) fn program(seal: [u8; 32], slots: usize) -> Vec<u8> {
        let mut m = vec![];
        for v in [0xfeed_facfu32, 0x0100_0007, 3, 2, 1, 16, 0, 0, 0x1d, 16, 48, 0] {
            m.extend(v.to_le_bytes());
        }
        let mut cd = vec![];
        for v in [0xfade_0c02u32, 0, 0x20400, 2, (44 + 32 * slots) as u32, (44 + 32 * slots) as u32, slots as u32, 0, 0, 0x2002_000c, 0] {
            cd.extend(v.to_be_bytes());
        }
        for k in (1..=slots).rev() {
            cd.extend(if k == 3 { seal } else { [k as u8; 32] });
        }
        cd.extend(b"it\0");
        m[44..48].copy_from_slice(&(20 + cd.len() as u32).to_le_bytes());
        for v in [0xfade_0cc0u32, 20 + cd.len() as u32, 1, 0, 20] {
            m.extend(v.to_be_bytes());
        }
        m.extend(cd);
        m
    }

    #[test]
    fn a_seal_that_names_another_file_is_found_and_taken_out() {
        let d = std::env::temp_dir().join(format!("anathema-seals-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let seal: [u8; 32] = Sha256::digest(b"resources").into();
        assert_eq!((seal_in(&program(seal, 7)), seal_in(&program(seal, 3)), seal_in(&program(seal, 2)), seal_in(b"x")), (Some(seal), Some(seal), None, None));
        // name, what its build carries, the CodeResources on the volume
        let rows: [(&str, Vec<u8>, Option<&[u8]>); 6] = [
            ("A.app/Contents/MacOS/A", program(seal, 7), Some(b"resources")),
            ("B.framework/Versions/A/B", program(seal, 3), Some(b"resources")),
            ("C.app/Contents/MacOS/C", program(seal, 7), Some(b"changed")),
            ("usr/bin/d", program(seal, 7), None),
            ("E.app/Contents/MacOS/E", program(seal, 2), Some(b"resources")),
            ("F.app/Contents/MacOS/F", program([0; 32], 7), Some(b"resources")),
        ];
        let mut volume = BTreeMap::new();
        let mut list = String::new();
        for (i, (rel, build, res)) in rows.iter().enumerate() {
            fs::write(d.join(i.to_string()), build).unwrap();
            list += &format!("{rel}\t{i}\n");
            volume.insert(rel.to_string(), program(if rel.starts_with("F") { [0; 32] } else { seal }, 7));
            if let Some(r) = res {
                let at = match *rel {
                    "B.framework/Versions/A/B" => "B.framework/Versions/A/_CodeSignature/CodeResources".to_string(),
                    r => format!("{}/Contents/_CodeSignature/CodeResources", &r[..5]),
                };
                volume.insert(at, r.to_vec());
            }
        }
        fs::write(d.join("list.tsv"), list).unwrap();
        let again = RefCell::new(vec![]);
        let sum = check(&d, |at| Ok(volume.get(at).cloned()), |p, f| Ok(again.borrow_mut().push((p.to_path_buf(), f.to_vec())))).unwrap();
        assert_eq!(sum, Summary { sealed: 2, alone: 1, wrong: vec!["C.app/Contents/MacOS/C".into()], lost: vec!["E.app/Contents/MacOS/E".into()] });
        assert_eq!(again.into_inner(), [(d.join("2"), b"changed".to_vec())]);
        fs::remove_dir_all(&d).unwrap();
    }
}
