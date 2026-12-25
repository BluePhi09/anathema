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
            if room.split(|&b| b == 0).next() == Some(LIBSYSTEM) {
                ensure!(path.is_none(), "libSystem is loaded twice");
                path = Some(name..off + size);
            }
        }
        off += size;
    }
    let path = path.context("libSystem isn't loaded")?;
    let sig = sig.context("no signature")?;
    ensure!(path.len() > LIBRARY.len(), "no room for the name");
    let mut out = agent.to_vec();
    out[path.clone()].fill(0);
    out[path.start..path.start + LIBRARY.len()].copy_from_slice(LIBRARY.as_bytes());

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

/// Both or neither; says which. An agent that isn't the expected one stays as it is.
pub(crate) fn install(t: &mut Tree) -> Result<String> {
    let patched = match t.read(AGENT).and_then(|a| patch(&a)) {
        Ok(p) => p,
        Err(e) => return Ok(format!("icon queue: left out, iconservicesagent stays as it is ({e:#})")),
    };
    // the library first: a failure here ends the installation, and never leaves an agent without its library
    t.write_bytes(LIBRARY, LIBRARY_BYTES, 0o755, 0, Some(0))?;
    t.rewrite(AGENT, &patched)?;
    Ok(format!("icon queue: installed {LIBRARY}, iconservicesagent loads it"))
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
        // a second run finds no libSystem and changes nothing
        assert!(install(&mut t).unwrap().contains("left out"));
        assert_eq!(t.read(AGENT).unwrap(), p);
        assert_eq!(t.read(LIBRARY).unwrap(), LIBRARY_BYTES);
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
