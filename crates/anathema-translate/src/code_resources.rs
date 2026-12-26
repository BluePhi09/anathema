//! What a bundle's seal is made of: the CodeResources list, the hashes of signed programs, and the two entries (Info.plist
//! and CodeResources) in the main program's signature. Bytes only, so that it works on every host.

use anathema_media::hash;
use std::collections::BTreeMap;
use std::io;

const MAGIC_SUPERBLOB: u32 = 0xfade_0cc0;
const MAGIC_CD: u32 = 0xfade_0c02;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1d;
const PAGE: usize = 4096;

/// Folders whose Mach-Os and bundles are sealed as code (by signature), not as data.
pub(crate) const NESTED: [&str; 8] = ["Frameworks/", "SharedFrameworks/", "PlugIns/", "Plug-ins/", "XPCServices/", "Helpers/", "MacOS/", "Library/LoginItems/"];

/// codesign's own rules for a macOS bundle, stored with the seal and applied when it is checked.
/// The old `files` list (SHA-1) stays empty: everything since 10.9 reads `files2`.
const RULES2: &str = r"<key>files</key><dict/>
<key>rules</key><dict>
<key>^Resources/</key><true/>
<key>^Resources/.*\.lproj/</key><dict><key>optional</key><true/><key>weight</key><real>1000</real></dict>
<key>^Resources/.*\.lproj/locversion.plist$</key><dict><key>omit</key><true/><key>weight</key><real>1100</real></dict>
<key>^Resources/Base\.lproj/</key><dict><key>weight</key><real>1010</real></dict>
<key>^version.plist$</key><true/>
</dict>
<key>rules2</key><dict>
<key>.*\.dSYM($|/)</key><dict><key>weight</key><real>11</real></dict>
<key>^.*</key><true/>
<key>^(.*/)?\.DS_Store$</key><dict><key>omit</key><true/><key>weight</key><real>2000</real></dict>
<key>^(Frameworks|SharedFrameworks|PlugIns|Plug-ins|XPCServices|Helpers|MacOS|Library/(Automator|Spotlight|LoginItems))/</key><dict><key>nested</key><true/><key>weight</key><real>10</real></dict>
<key>^[^/]+$</key><dict><key>nested</key><true/><key>weight</key><real>10</real></dict>
<key>^embedded\.provisionprofile$</key><dict><key>weight</key><real>20</real></dict>
<key>^Info\.plist$</key><dict><key>omit</key><true/><key>weight</key><real>20</real></dict>
<key>^PkgInfo$</key><dict><key>omit</key><true/><key>weight</key><real>20</real></dict>
<key>^Resources/</key><dict><key>weight</key><real>20</real></dict>
<key>^Resources/.*\.lproj/</key><dict><key>optional</key><true/><key>weight</key><real>1000</real></dict>
<key>^Resources/.*\.lproj/locversion.plist$</key><dict><key>omit</key><true/><key>weight</key><real>1100</real></dict>
<key>^Resources/Base\.lproj/</key><dict><key>weight</key><real>1010</real></dict>
<key>^version\.plist$</key><dict><key>weight</key><real>20</real></dict>
</dict>
";

pub(crate) fn bad(what: &str) -> io::Error {
    io::Error::other(format!("signature: {what}"))
}

fn sha256(data: &[u8]) -> io::Result<Vec<u8>> {
    let hex = hash::sha256_reader(data, &mut |_| {})?;
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| bad("hash"))).collect()
}

fn le32(b: &[u8], o: usize) -> io::Result<u32> {
    b.get(o..o + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap())).ok_or_else(|| bad("cut off"))
}

fn be32(b: &[u8], o: usize) -> io::Result<u32> {
    b.get(o..o + 4).map(|s| u32::from_be_bytes(s.try_into().unwrap())).ok_or_else(|| bad("cut off"))
}

/// Offset and size of one thin Mach-O's LC_CODE_SIGNATURE command and of __LINKEDIT's.
fn load_commands(m: &[u8]) -> io::Result<(Option<usize>, Option<usize>)> {
    let (mut sig, mut linkedit, mut at) = (None, None, 32);
    for _ in 0..le32(m, 16)? {
        let (cmd, size) = (le32(m, at)?, le32(m, at + 4)? as usize);
        if cmd == LC_CODE_SIGNATURE {
            sig = Some(at);
        } else if cmd == LC_SEGMENT_64 && m.get(at + 8..at + 19) == Some(b"__LINKEDIT\0") {
            linkedit = Some(at);
        }
        at += size.max(8);
    }
    Ok((sig, linkedit))
}

/// The blobs of a thin image's signature, by slot.
fn blobs(m: &[u8]) -> io::Result<Vec<(u32, &[u8])>> {
    let at = load_commands(m)?.0.ok_or_else(|| bad("unsigned"))?;
    let (off, len) = (le32(m, at + 8)? as usize, le32(m, at + 12)? as usize);
    let sb = m.get(off..off + len).ok_or_else(|| bad("cut off"))?;
    if be32(sb, 0)? != MAGIC_SUPERBLOB {
        return Err(bad("not a signature"));
    }
    (0..be32(sb, 8)? as usize)
        .map(|i| {
            let (slot, o) = (be32(sb, 12 + 8 * i)?, be32(sb, 16 + 8 * i)? as usize);
            let l = be32(sb, o + 4)? as usize;
            Ok((slot, sb.get(o..o + l).ok_or_else(|| bad("cut off"))?))
        })
        .collect()
}

/// The thin images in a file, x86_64 first.
pub(crate) fn slices(data: &[u8]) -> io::Result<Vec<&[u8]>> {
    let magic = be32(data, 0)?;
    if magic != 0xcafe_babe && magic != 0xcafe_babf {
        return Ok(vec![data]);
    }
    let wide = magic == 0xcafe_babf;
    let mut out = vec![];
    for i in 0..be32(data, 4)? as usize {
        let at = 8 + i * if wide { 32 } else { 20 };
        let (off, size) = if wide {
            (be32(data, at + 12)? as usize, be32(data, at + 20)? as usize)
        } else {
            (be32(data, at + 8)? as usize, be32(data, at + 12)? as usize)
        };
        let s = data.get(off..off + size).ok_or_else(|| bad("cut off"))?;
        if be32(data, at)? == 0x0100_0007 {
            out.insert(0, s);
        } else {
            out.push(s);
        }
    }
    Ok(out)
}

/// The cdhash of every slice, x86_64 first.
fn cdhashes(data: &[u8]) -> io::Result<Vec<Vec<u8>>> {
    slices(data)?
        .into_iter()
        .map(|s| {
            let cd = blobs(s)?.into_iter().find(|b| b.0 == 0).ok_or_else(|| bad("no code directory"))?.1;
            Ok(sha256(cd)?[..20].to_vec())
        })
        .collect()
}

/// Puts the hashes of the bundle's Info.plist (slot 1) and CodeResources (slot 3) into an
/// ad-hoc signed thin Mach-O, which grows the signature, and rehashes the pages.
pub(crate) fn bind(m: &[u8], info: &[u8], resources: &[u8]) -> io::Result<Vec<u8>> {
    let old = blobs(m)?;
    let cd = old.iter().find(|b| b.0 == 0).ok_or_else(|| bad("no code directory"))?.1;
    if be32(cd, 0)? != MAGIC_CD || cd.get(36..38) != Some(&[32, 2]) || cd.get(39) != Some(&12) {
        return Err(bad("not the kind m27aot writes"));
    }
    let (hash_off, nspecial, ncode, limit) = (be32(cd, 16)? as usize, be32(cd, 24)? as usize, be32(cd, 28)? as usize, be32(cd, 32)? as usize);
    let kept = hash_off.checked_sub(nspecial * 32).and_then(|end| cd.get(..end)).ok_or_else(|| bad("cut off"))?;
    let n = nspecial.max(3);
    // special slots sit below hashOffset, highest number first
    let mut special = vec![0u8; (n - nspecial) * 32];
    special.extend_from_slice(cd.get(kept.len()..hash_off).ok_or_else(|| bad("cut off"))?);
    special[(n - 1) * 32..].copy_from_slice(&sha256(info)?);
    special[(n - 3) * 32..(n - 2) * 32].copy_from_slice(&sha256(resources)?);

    let cd_len = kept.len() + special.len() + ncode * 32;
    let lens: Vec<usize> = old.iter().map(|(s, b)| if *s == 0 { cd_len } else { b.len() }).collect();
    let head = 12 + 8 * old.len();
    let sb_len = head + lens.iter().sum::<usize>();
    let sig_size = ((sb_len + 7) & !15) + 16;

    let (sig_cmd, linkedit) = load_commands(m)?;
    let (sig_cmd, linkedit) = (sig_cmd.ok_or_else(|| bad("unsigned"))?, linkedit.ok_or_else(|| bad("no __LINKEDIT"))?);
    let data_off = le32(m, sig_cmd + 8)? as usize;
    if data_off != limit || ncode != limit.div_ceil(PAGE) {
        return Err(bad("unexpected layout"));
    }
    let mut out = m.get(..data_off).ok_or_else(|| bad("cut off"))?.to_vec();
    out[sig_cmd + 12..sig_cmd + 16].copy_from_slice(&(sig_size as u32).to_le_bytes());
    let fileoff = u64::from(le32(m, linkedit + 40)?) | u64::from(le32(m, linkedit + 44)?) << 32;
    let filesize = (data_off + sig_size) as u64 - fileoff;
    out[linkedit + 48..linkedit + 56].copy_from_slice(&filesize.to_le_bytes());
    out[linkedit + 32..linkedit + 40].copy_from_slice(&filesize.next_multiple_of(0x4000).to_le_bytes());

    let mut new_cd = kept.to_vec();
    new_cd[4..8].copy_from_slice(&(cd_len as u32).to_be_bytes());
    new_cd[16..20].copy_from_slice(&((kept.len() + special.len()) as u32).to_be_bytes());
    new_cd[24..28].copy_from_slice(&(n as u32).to_be_bytes());
    new_cd.extend(special);
    for page in out.chunks(PAGE) {
        new_cd.extend(sha256(page)?);
    }

    let mut sb: Vec<u8> = [MAGIC_SUPERBLOB, sb_len as u32, old.len() as u32].iter().flat_map(|x| x.to_be_bytes()).collect();
    let mut at = head;
    for ((slot, _), len) in old.iter().zip(&lens) {
        sb.extend(slot.to_be_bytes());
        sb.extend((at as u32).to_be_bytes());
        at += len;
    }
    for (slot, b) in &old {
        sb.extend_from_slice(if *slot == 0 { &new_cd } else { b });
    }
    sb.resize(sig_size, 0);
    out.extend(sb);
    Ok(out)
}

pub(crate) fn xml(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

pub(crate) fn base64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let v = c.iter().enumerate().fold(0u32, |v, (i, b)| v | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= c.len() { T[(v >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

/// The `files2` entry for nested code: its cdhash and a requirement any of its slices meets.
pub(crate) fn code_entry(program: &[u8]) -> io::Result<String> {
    let all = cdhashes(program)?;
    let requirement: Vec<String> =
        all.iter().map(|h| format!("cdhash H\"{}\"", h.iter().map(|b| format!("{b:02x}")).collect::<String>())).collect();
    Ok(format!("<dict><key>cdhash</key><data>{}</data><key>requirement</key><string>{}</string></dict>", base64(&all[0]), requirement.join(" or ")))
}

/// The `files2` entry of an ordinary file.
pub(crate) fn file_entry(sum: &[u8]) -> String {
    format!("<dict><key>hash2</key><data>{}</data></dict>", base64(sum))
}

/// Whether codesign's rules leave the path (relative to `Contents`) out of the seal.
pub(crate) fn omitted(rel: &str) -> bool {
    matches!(rel, "_CodeSignature" | "Info.plist" | "PkgInfo" | "CodeResources")
        || rel.starts_with("_CodeSignature/")
        || rel.rsplit('/').next() == Some(".DS_Store")
        || (rel.starts_with("Resources/") && rel.ends_with(".lproj/locversion.plist"))
}

/// The CodeResources that seals `files` (`files2` entries by path).
pub(crate) fn document(files: &BTreeMap<String, String>) -> String {
    let mut plist = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict>\n<key>files2</key><dict>\n",
    );
    for (rel, entry) in files {
        plist += &format!("<key>{}</key>{entry}\n", xml(rel));
    }
    plist += "</dict>\n";
    plist += RULES2;
    plist += "</dict></plist>\n";
    plist
}

/// Seals an app that is still a set of files (an image being put together, on any host): `files` by path below
/// `Contents`, no links and no nested bundles, its programs signed already. Returns its CodeResources and `main` (a
/// path in `files`) signed over it.
pub fn seal_files(files: &BTreeMap<String, Vec<u8>>, main: &str) -> io::Result<(Vec<u8>, Vec<u8>)> {
    let get = |rel: &str| files.get(rel).ok_or_else(|| bad(&format!("no {rel}")));
    let mut entries = BTreeMap::new();
    for (rel, data) in files.iter().filter(|(rel, _)| *rel != main && !omitted(rel)) {
        let nested = !rel.contains('/') || NESTED.iter().any(|n| rel.starts_with(n));
        let code = nested && matches!(data.get(..4), Some([0xcf, 0xfa, 0xed, 0xfe] | [0xca, 0xfe, 0xba, 0xbe | 0xbf]));
        entries.insert(rel.clone(), if code { code_entry(data)? } else { file_entry(&sha256(data)?) });
    }
    let plist = document(&entries).into_bytes();
    let signed = bind(get(main)?, get("Info.plist")?, &plist)?;
    Ok((plist, signed))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A thin Mach-O of one page, signed ad hoc the way m27aot signs (code directory with two special slots, the empty
    /// requirements set).
    pub(crate) fn signed(cputype: u32, ident: &str, fill: u8) -> Vec<u8> {
        let mut m = vec![];
        for v in [0xfeed_facfu32, cputype, 3, 2, 2, 88, 0, 0, LC_SEGMENT_64, 72] {
            m.extend(v.to_le_bytes());
        }
        m.extend(b"__LINKEDIT\0\0\0\0\0\0");
        for v in [0x1000u64, 0x4000, 0x1000, 0] {
            m.extend(v.to_le_bytes());
        }
        m.extend([0; 16]);
        for v in [LC_CODE_SIGNATURE, 16, 0x1000, 0] {
            m.extend(v.to_le_bytes());
        }
        m.resize(0x1000, fill);
        let reqs = [0xfade_0c01u32, 12, 0].map(u32::to_be_bytes).concat();
        let hash_off = 88 + ident.len() + 1 + 64;
        let mut cd = vec![];
        for v in [MAGIC_CD, (hash_off + 32) as u32, 0x20400, 2, hash_off as u32, 88, 2, 1, 0x1000, 0x2002_000c] {
            cd.extend(v.to_be_bytes());
        }
        cd.resize(88, 0);
        cd.extend(ident.as_bytes());
        cd.push(0);
        cd.extend(sha256(&reqs).unwrap());
        cd.extend([0; 32]);
        cd.extend(sha256(&m).unwrap());
        let mut sb: Vec<u8> = [MAGIC_SUPERBLOB, (28 + cd.len() + reqs.len()) as u32, 2, 0, 28, 2, (28 + cd.len()) as u32].map(u32::to_be_bytes).concat();
        sb.extend(cd);
        sb.extend(reqs);
        let at = 32 + 72 + 12;
        m[at..at + 4].copy_from_slice(&(sb.len() as u32).to_le_bytes());
        m.extend(sb);
        m
    }

    fn slot(m: &[u8], k: usize) -> Vec<u8> {
        let b = blobs(m).unwrap();
        let cd = b[0].1;
        let at = be32(cd, 16).unwrap() as usize - 32 * k;
        cd[at..at + 32].to_vec()
    }

    #[test]
    fn an_app_is_sealed_from_its_files() {
        let (main, helper) = (signed(0x0100_0007, "a", 1), signed(0x0100_0007, "b", 2));
        let mut files: BTreeMap<String, Vec<u8>> = [("Info.plist", &b"info"[..]), ("PkgInfo", b"APPL????"), ("Resources/x.json", b"x"), ("Library/LaunchDaemons/d.plist", b"d")]
            .map(|(k, v)| (k.to_string(), v.to_vec()))
            .into();
        files.insert("MacOS/Main".into(), main.clone());
        files.insert("MacOS/helper".into(), helper.clone());
        files.insert("_CodeSignature/CodeResources".into(), b"old".to_vec());
        let (seal, out) = seal_files(&files, "MacOS/Main").unwrap();
        let (doc, _) = anathema_media::plist_io::parse_any(&seal).unwrap();
        let listed = doc.get("files2").unwrap();
        for (rel, there) in [("Resources/x.json", true), ("Library/LaunchDaemons/d.plist", true), ("MacOS/helper", true), ("MacOS/Main", false), ("Info.plist", false), ("PkgInfo", false), ("_CodeSignature/CodeResources", false)] {
            assert_eq!(listed.get(rel).is_some(), there, "{rel}");
        }
        assert!(listed.get("MacOS/helper").unwrap().get("cdhash").is_some(), "code by its signature");
        assert!(listed.get("Resources/x.json").unwrap().get("hash2").is_some());
        assert_eq!((slot(&out, 1), slot(&out, 3)), (sha256(b"info").unwrap(), sha256(&seal).unwrap()));
        assert_eq!(slot(&out, 2), slot(&main, 2), "the requirements stay");
        // the page hash covers the grown header
        let b = blobs(&out).unwrap();
        assert_eq!(b[0].1[b[0].1.len() - 32..], sha256(&out[..0x1000]).unwrap()[..]);
        // sealing the result again (a resumed build) gives the same
        files.insert("MacOS/Main".into(), out.clone());
        assert_eq!(seal_files(&files, "MacOS/Main").unwrap(), (seal.clone(), out));
        // another helper is another seal
        files.insert("MacOS/helper".into(), signed(0x0100_0007, "b", 3));
        assert_ne!(seal_files(&files, "MacOS/Main").unwrap().0, seal);
        files.remove("Info.plist");
        assert!(seal_files(&files, "MacOS/Main").is_err());
    }
}
