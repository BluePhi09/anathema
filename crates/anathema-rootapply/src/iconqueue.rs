//! The icons secinitd asks for are drawn after everybody else's (tools/m27/r273/iconqueue has the library and why).
//!
//! iconservicesagent reaches the library by its load command for libSystem, which the library passes on whole. An agent
//! that names a library which isn't there does not start at all, so the two go in together or not at all.

use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};

use crate::tree::Tree;

pub const AGENT: &str = "/System/Library/CoreServices/iconservicesagent";
pub const LIBRARY: &str = "/usr/lib/libIconQueue.dylib";
pub const LIBRARY_BYTES: &[u8] = include_bytes!("../../../tools/m27/r273/pipeline/guest/libIconQueue.dylib");
const LIBSYSTEM: &[u8] = b"/usr/lib/libSystem.B.dylib";

const LC_LOAD_DYLIB: u32 = 0xc;
const LC_CODE_SIGNATURE: u32 = 0x1d;
const CODE_DIRECTORY: u32 = 0xfade_0c02;
const SHA256: u8 = 2;

fn bytes4(d: &[u8], at: usize) -> Result<[u8; 4]> {
    let b = at.checked_add(4).and_then(|e| d.get(at..e)).context("cut short")?;
    Ok(b.try_into().unwrap())
}
fn le32(d: &[u8], at: usize) -> Result<usize> {
    bytes4(d, at).map(|b| u32::from_le_bytes(b) as usize)
}
fn be32(d: &[u8], at: usize) -> Result<usize> {
    bytes4(d, at).map(|b| u32::from_be_bytes(b) as usize)
}

/// The agent with libIconQueue in libSystem's place, and the ad hoc signature's hash of that page renewed. An error
/// for anything but m27aot's build of it: one x86_64 slice, one load of libSystem, SHA-256 code directories.
pub fn patch(agent: &[u8]) -> Result<Vec<u8>> {
    renamed(agent, LIBSYSTEM, LIBRARY.as_bytes())
}

/// `agent` with the load of `from` turned into one of `to`.
fn renamed(agent: &[u8], from: &[u8], to: &[u8]) -> Result<Vec<u8>> {
    ensure!(agent.get(..8) == Some(&[0xcf, 0xfa, 0xed, 0xfe, 7, 0, 0, 1]), "not a single x86_64 program");
    let (mut off, mut path, mut sig) = (32usize, None, None);
    for _ in 0..le32(agent, 16)? {
        let (cmd, size) = (le32(agent, off)? as u32, le32(agent, off + 4)?);
        ensure!(size >= 8 && off + size <= agent.len(), "bad load command");
        if cmd == LC_CODE_SIGNATURE {
            sig = Some(le32(agent, off + 8)?);
        }
        if cmd == LC_LOAD_DYLIB {
            let name = off + le32(agent, off + 8)?;
            let room = agent.get(name..off + size).context("bad library name")?;
            if room.split(|&b| b == 0).next() == Some(from) {
                ensure!(path.is_none(), "{} is loaded twice", String::from_utf8_lossy(from));
                path = Some(name..off + size);
            }
        }
        off += size;
    }
    let path = path.with_context(|| format!("{} isn't loaded", String::from_utf8_lossy(from)))?;
    let sig = sig.context("no signature")?;
    ensure!(path.len() > to.len(), "no room for the name");
    let mut out = agent.to_vec();
    out[path.clone()].fill(0);
    out[path.start..path.start + to.len()].copy_from_slice(to);

    let mut renewed = 0;
    for i in 0..be32(agent, sig + 8)? {
        let cd = sig + be32(agent, sig + 12 + 8 * i + 4)?;
        if be32(agent, cd)? as u32 != CODE_DIRECTORY {
            continue;
        }
        let (hashes, count, limit) = (cd + be32(agent, cd + 16)?, be32(agent, cd + 28)?, be32(agent, cd + 32)?);
        let [hash_size, hash_type, _, shift] = bytes4(agent, cd + 36)?;
        ensure!(hash_type == SHA256 && hash_size == 32 && (12..=16).contains(&shift), "an unknown kind of code directory");
        let page = 1usize << shift;
        for n in path.start / page..=(path.end - 1) / page {
            let (from, to) = (n * page, ((n + 1) * page).min(limit));
            let slot = hashes + n * 32;
            ensure!(n < count && from < to && to <= agent.len() && slot + 32 <= agent.len(), "bad code directory");
            if agent[slot..slot + 32] != Sha256::digest(&agent[from..to])[..] {
                bail!("the signature doesn't match the program");
            }
            let new = Sha256::digest(&out[from..to]);
            out[slot..slot + 32].copy_from_slice(&new);
        }
        renewed += 1;
    }
    ensure!(renewed > 0, "no code directory");
    Ok(out)
}

/// What the installation's two kinds of tree can do with one file. No call follows a link at the path itself.
pub trait Files {
    fn read(&self, path: &str) -> Result<Vec<u8>>;
    /// (mode, owner, group) as the volume will have them; None for anything but a regular file
    fn meta(&self, path: &str) -> Option<(u32, u32, u32)>;
    /// a new file moved to `path`, 0755 root:wheel
    fn write(&mut self, path: &str, data: &[u8]) -> Result<()>;
    fn remove(&mut self, path: &str) -> Result<()>;
}

impl Files for Tree {
    fn read(&self, path: &str) -> Result<Vec<u8>> {
        self.read_at_key(&self.resolve(path, false))
    }
    fn meta(&self, path: &str) -> Option<(u32, u32, u32)> {
        let key = self.resolve(path, false);
        let m = Tree::meta(self, &key);
        (self.entry(&key)?.0 == 'f').then_some((m.mode, m.uid, m.gid))
    }
    fn write(&mut self, path: &str, data: &[u8]) -> Result<()> {
        self.write_bytes(path, data, 0o755, 0, Some(0)).map(drop)
    }
    fn remove(&mut self, path: &str) -> Result<()> {
        ensure!(self.rm_file(path) || !self.lexists(path), "{path} can't be removed");
        Ok(())
    }
}

fn check(t: &impl Files, path: &str, want: &[u8]) -> Result<()> {
    let (mode, uid, gid) = t.meta(path).with_context(|| format!("{path} is no file"))?;
    ensure!((mode, uid, gid) == (0o755, 0, 0), "{path} has mode {mode:o} and owner {uid}:{gid}");
    let is = t.read(path)?;
    ensure!(is.len() == want.len(), "{path} has {} bytes, not {}", is.len(), want.len());
    ensure!(Sha256::digest(&is) == Sha256::digest(want), "{path} has other bytes than it should");
    Ok(())
}

/// Leaves `want` at `path`, read back after writing.
fn put(t: &mut impl Files, path: &str, want: &[u8]) -> Result<()> {
    if check(t, path, want).is_ok() {
        return Ok(());
    }
    t.write(path, want)?;
    check(t, path, want)
}

/// Both or neither; says which. An agent that isn't the expected one stays as it is, and one that already names our
/// library gets it again if it's gone or different. Whatever goes wrong, the installation goes on with Apple's agent;
/// an error only when that can't be put back, since an agent without its library means no icons at all.
pub fn install(t: &mut impl Files) -> Result<String> {
    let out = |e: anyhow::Error| format!("icon queue: left out, iconservicesagent stays as it is ({e:#})");
    let found = match t.read(AGENT) {
        Ok(a) => a,
        Err(e) => return Ok(out(e)),
    };
    let (own, patched) = match (patch(&found), renamed(&found, LIBRARY.as_bytes(), LIBSYSTEM)) {
        (Ok(p), _) => (found, p),
        (_, Ok(own)) => (own, found),
        (Err(e), _) => {
            ensure!(!found.windows(LIBRARY.len()).any(|w| w == LIBRARY.as_bytes()), "iconservicesagent names {LIBRARY}, but it isn't the agent we made ({e:#})");
            return Ok(out(e));
        }
    };
    // the library first: an agent never stands there without it
    let Err(e) = put(t, LIBRARY, LIBRARY_BYTES).and_then(|()| put(t, AGENT, &patched)) else {
        return Ok(format!("icon queue: installed {LIBRARY}, iconservicesagent loads it"));
    };
    put(t, AGENT, &own).with_context(|| format!("putting Apple's iconservicesagent back after: {e:#}"))?;
    // nobody names it any more: one that can't be removed does no harm
    let left = t.remove(LIBRARY).err().map(|e| format!("; {e:#}")).unwrap_or_default();
    Ok(out(e) + &left)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(path: &[u8], signed: bool) -> Vec<u8> {
        let mut b = vec![0u8; 0x3000];
        b[..8].copy_from_slice(&[0xcf, 0xfa, 0xed, 0xfe, 7, 0, 0, 1]);
        b[16] = 2;
        for (at, v) in [(32, 0xcu32), (36, 56), (40, 24), (88, 0x1d), (92, 16), (96, 0x2000), (100, 0x1000)] {
            b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
        b[56..56 + path.len()].copy_from_slice(path);
        let cd = 0x2000 + 20;
        for (at, v) in [(0x2000, 0xfade_0cc0u32), (0x2008, 1), (0x2010, 20), (cd, CODE_DIRECTORY), (cd + 16, 64), (cd + 28, 2), (cd + 32, 0x2000), (cd + 36, 0x2002_000c)] {
            b[at..at + 4].copy_from_slice(&v.to_be_bytes());
        }
        for n in 0..2 {
            let h = Sha256::digest(&b[n * 0x1000..(n + 1) * 0x1000]);
            b[cd + 64 + n * 32..cd + 96 + n * 32].copy_from_slice(&h);
        }
        if !signed {
            b[0x500] = 1;
        }
        b
    }

    fn tree(name: &str, a: &[u8]) -> (std::path::PathBuf, Tree) {
        let d = std::env::temp_dir().join(format!("iconqueue-{name}-{}", std::process::id()));
        std::fs::create_dir_all(d.join("System/Library/CoreServices")).unwrap();
        std::fs::write(d.join(&AGENT[1..]), a).unwrap();
        let t = Tree::new(&d, Default::default());
        (d, t)
    }

    #[test]
    fn library_and_patch_together() {
        let a = agent(LIBSYSTEM, true);
        let (d, mut t) = tree("both", &a);
        assert!(install(&mut t).unwrap().contains("installed"));
        assert_eq!(t.read(LIBRARY).unwrap(), LIBRARY_BYTES);
        let p = t.read(AGENT).unwrap();
        assert_eq!(p[56..56 + LIBRARY.len() + 1], *b"/usr/lib/libIconQueue.dylib\0");
        // nothing but the name and its page's hash
        let hash = 0x2000 + 20 + 64;
        assert!((0..a.len()).filter(|&i| a[i] != p[i]).all(|i| (56..88).contains(&i) || (hash..hash + 32).contains(&i)));
        assert_eq!(p[hash..hash + 32], Sha256::digest(&p[..0x1000])[..]);
        // a second run changes nothing, and brings the library back if it's gone, different or closed
        for harm in 0..4 {
            match harm {
                1 => assert!(t.rm_file(LIBRARY)),
                2 => drop(t.write_bytes(LIBRARY, b"another", 0o755, 0, Some(0)).unwrap()),
                3 => t.chmod(LIBRARY, 0o600),
                _ => {}
            }
            assert!(install(&mut t).unwrap().contains("installed"), "{harm}");
            assert_eq!(t.read(AGENT).unwrap(), p, "{harm}");
            assert_eq!(t.read(LIBRARY).unwrap(), LIBRARY_BYTES, "{harm}");
            assert_eq!(t.meta(&t.resolve(LIBRARY, false)).mode, 0o755, "{harm}");
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn neither_for_another_agent() {
        let mut fat = agent(LIBSYSTEM, true);
        fat[0] = 0xca;
        for (name, a) in [
            ("path", agent(b"/usr/lib/libobjc.A.dylib", true)),
            ("hash", agent(LIBSYSTEM, false)),
            ("fat", fat),
            ("short", agent(LIBSYSTEM, true)[..60].to_vec()),
            ("cut", agent(LIBSYSTEM, true)[..0x2030].to_vec()),
            ("empty", vec![]),
        ] {
            let (d, mut t) = tree(name, &a);
            assert!(install(&mut t).unwrap().contains("left out"), "{name}");
            assert_eq!(t.read(AGENT).unwrap(), a, "{name}");
            assert!(!t.lexists(LIBRARY), "{name}");
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    // the installation goes on with Apple's agent when the library can't be written
    #[test]
    fn apples_agent_stays_without_a_library() {
        let a = agent(LIBSYSTEM, true);
        let (d, mut t) = tree("dir", &a);
        t.mkdir_p(LIBRARY).unwrap();
        assert!(install(&mut t).unwrap().contains("left out"));
        assert_eq!(t.read(AGENT).unwrap(), a);
        std::fs::remove_dir_all(d).unwrap();
    }

    /// A disk on which writing `path` goes wrong: `times` times (from the first), in the way `how` says.
    struct Bad {
        files: std::collections::HashMap<String, (Vec<u8>, u32, u32)>,
        path: &'static str,
        how: &'static str,
        times: usize,
    }
    impl Files for Bad {
        fn read(&self, p: &str) -> Result<Vec<u8>> {
            self.files.get(p).map(|f| f.0.clone()).context("no such file")
        }
        fn meta(&self, p: &str) -> Option<(u32, u32, u32)> {
            self.files.get(p).map(|f| (f.1, f.2, 0))
        }
        fn write(&mut self, p: &str, data: &[u8]) -> Result<()> {
            let mut f = (data.to_vec(), 0o755, 0);
            if p == self.path && self.times > 0 {
                self.times -= 1;
                match self.how {
                    "cut short" => f.0.truncate(data.len() / 2),
                    "one byte" => f.0[data.len() / 2] ^= 1,
                    "mode" => f.1 = 0o644,
                    "owner" => f.2 = 501,
                    "gone" => {
                        self.files.remove(p);
                        bail!("no space")
                    }
                    _ => bail!("no space"),
                }
            }
            self.files.insert(p.into(), f);
            Ok(())
        }
        fn remove(&mut self, p: &str) -> Result<()> {
            self.files.remove(p);
            Ok(())
        }
    }

    #[test]
    fn a_bad_write_leaves_apples_agent_alone() {
        let own = agent(LIBSYSTEM, true);
        let patched = patch(&own).unwrap();
        for path in [LIBRARY, AGENT] {
            for how in ["cut short", "one byte", "mode", "owner", "fails", "gone"] {
                // a first run and one over an agent that is patched already, its library gone
                for start in [&own, &patched] {
                    let mut t = Bad { files: [(AGENT.to_string(), (start.clone(), 0o755, 0))].into(), path, how, times: 1 };
                    let said = install(&mut t).unwrap();
                    if path == AGENT && start == &patched {
                        // nothing to write there
                        assert!(said.contains("installed") && t.files[LIBRARY].0 == LIBRARY_BYTES, "{how}: {said}");
                        continue;
                    }
                    assert!(said.contains("left out"), "{path} {how}: {said}");
                    assert_eq!(t.files.len(), 1, "{path} {how}");
                    assert!(t.files[AGENT] == (own.clone(), 0o755, 0), "{path} {how}");
                }
            }
        }
        // neither the patched agent nor Apple's can be written: that ends the installation
        let mut t = Bad { files: [(AGENT.to_string(), (own, 0o755, 0))].into(), path: AGENT, how: "gone", times: 9 };
        assert!(install(&mut t).is_err());
    }

    // it can't be put back to Apple's, and must not stay without a library
    #[test]
    fn a_strange_agent_with_our_library_ends_the_installation() {
        let mut a = patch(&agent(LIBSYSTEM, true)).unwrap();
        a[0x500] = 1;
        let mut t = Bad { files: [(AGENT.to_string(), (a, 0o755, 0))].into(), path: "", how: "", times: 0 };
        assert!(install(&mut t).is_err());
    }

    // the name the agent asks for is the one the library has
    #[test]
    fn the_library_is_the_one_named() {
        assert_eq!(LIBRARY_BYTES[..8], [0xcf, 0xfa, 0xed, 0xfe, 7, 0, 0, 1]);
        let has = |s: &[u8]| LIBRARY_BYTES.windows(s.len()).any(|w| w == s);
        assert!(has(b"/usr/lib/libIconQueue.dylib\0") && has(b"/usr/lib/libSystem.B.dylib\0"));
        assert!(!has(b"/usr/share/aot-icons"), "a test build");
    }

    // m27aot's own build of the agent (Apple's code, not in the repo): ICON_AGENT=path/of/iconservicesagent
    #[test]
    fn m27aots_agent_is_the_expected_one() {
        let Some(p) = std::env::var_os("ICON_AGENT") else { return };
        let p = patch(&std::fs::read(p).unwrap()).unwrap();
        println!("patched agent: sha256 {}", Sha256::digest(&p).iter().map(|b| format!("{b:02x}")).collect::<String>());
    }
}
