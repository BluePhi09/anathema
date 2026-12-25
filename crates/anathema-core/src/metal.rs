//! The Metal layer in the assets: is it whole, and is it of one build with AnathemaAccel.kext? The two are halves of one
//! thing in two places. Both carry the mark of their sources (tools/m27/metal/mark.sh), and the kext looks for no other layer than
//! its own: halves that don't fit give a system that draws in software, and nobody but its user would notice.

use crate::payload::{GPU_METAL, GPU_VULKAN};
use anathema_rootapply::{METAL_JOB, METAL_JOB_DIR, METAL_LIST, METAL_PLIST};
use anyhow::{ensure, Context, Result};
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::Path;

const ACCEL: &str = "AnathemaAccel.kext";
const GATE: &str = "Contents/MacOS/AnathemaMetalGate";
const RUNTIME: &str = "Contents/Frameworks/libanametal.dylib";
/// Venus for virtual machines and lavapipe, which draws with the processor: on every PC
const DRIVERS: [&str; 2] = ["Library/Anathema/Vulkan/lib/libvulkan_virtio.dylib", "Library/Anathema/Vulkan/lib/libvulkan_lvp.dylib"];

/// The mark in a program of ours: its Info.plist has it, and the program itself the name it makes of it.
fn mark(bundle: &Path, program: &str, name: impl Fn(&str) -> String) -> Result<String> {
    let what = bundle.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mark = anathema_rootapply::metal_mark(&bundle.join("Contents/Info.plist"))?;
    let code = fs::read(bundle.join(program)).with_context(|| format!("{what} has no {program}"))?;
    let name = name(&mark);
    ensure!(code.windows(name.len()).any(|w| w == name.as_bytes()), "{what} says mark {mark}, but its program doesn't use {name}: two builds mixed");
    Ok(mark)
}

/// Both halves are there and of one build.
pub fn fits(assets: &Path) -> Result<String> {
    let kext = mark(&assets.join(ACCEL), "Contents/MacOS/AnathemaAccel", |m| format!("/System/Library/Extensions/AnathemaMetal-{m}.bundle/"))?;
    let layer = mark(&assets.join(GPU_METAL), RUNTIME, |m| format!("/Library/Anathema/Vulkan-{m}/lib"))?;
    ensure!(kext == layer, "{ACCEL} ({kext}) and {GPU_METAL} ({layer}) are of two builds: build both from one checkout (tools/m27/kext/build-all.sh, tools/m27/metal/assets.sh)");
    Ok(layer)
}

/// `assets`: may an installer be made with this layer?
pub fn check(assets: &Path) -> Result<()> {
    let job = [METAL_JOB, METAL_LIST, METAL_PLIST].map(|f| format!("{METAL_JOB_DIR}/{f}"));
    for f in ["Contents/Info.plist", GATE, RUNTIME].into_iter().chain(job.iter().map(String::as_str)) {
        let p = assets.join(GPU_METAL).join(f);
        ensure!(fs::metadata(&p).is_ok_and(|m| m.is_file() && m.len() > 0), "{GPU_METAL}/{f} is missing: tools/m27/metal/assets.sh makes the Metal layer (an image without it, on purpose: --no-metal)");
    }
    let mut tar = Vec::new();
    let gz = fs::File::open(assets.join(GPU_VULKAN)).with_context(|| format!("{GPU_VULKAN}, the Metal layer's drivers, is missing: tools/m27/metal/assets.sh makes it"))?;
    flate2::read::GzDecoder::new(gz).read_to_end(&mut tar).with_context(|| format!("{GPU_VULKAN} can't be unpacked"))?;
    let have = names(&tar);
    for f in DRIVERS {
        ensure!(have.contains(f), "{GPU_VULKAN} has no {f}");
    }
    let m = fits(assets)?;
    // root's job: launchd must find the program, the program its list and the folder the layer reads, and the list must have something in it
    let read = |f: &str| fs::read(assets.join(GPU_METAL).join(METAL_JOB_DIR).join(f)).with_context(|| format!("{GPU_METAL}/{METAL_JOB_DIR}/{f}"));
    let has = |d: &[u8], what: &str| d.windows(what.len()).any(|w| w == what.as_bytes());
    let (plist, job) = (format!("<string>/Library/Anathema/Metal-{m}/{METAL_JOB}</string>"), format!("/Library/Anathema/Metal-{m}/{METAL_LIST}"));
    ensure!(has(&read(METAL_PLIST)?, &plist), "{METAL_PLIST} doesn't start /Library/Anathema/Metal-{m}/{METAL_JOB}: two builds mixed");
    ensure!(has(&read(METAL_JOB)?, &job), "{METAL_JOB} doesn't use {job}: two builds mixed");
    ensure!(String::from_utf8_lossy(&read(METAL_LIST)?).lines().any(|l| !l.trim().is_empty() && !l.starts_with('#')), "{METAL_LIST} lists no pipeline: nothing would be compiled ahead");
    Ok(())
}

/// The files with something in them in a ustar archive (short names are enough for what is asked above).
fn names(tar: &[u8]) -> BTreeSet<String> {
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim_matches(|c| c == '\0' || c == ' ').to_string();
    let (mut at, mut out) = (0, BTreeSet::new());
    while let Some(h) = tar.get(at..at + 512).filter(|h| h[0] != 0) {
        let Ok(size) = usize::from_str_radix(&text(&h[124..136]), 8) else { break };
        if size > 0 && matches!(h[156], b'0' | 0) {
            out.insert(text(&h[..100]).trim_start_matches("./").to_string());
        }
        at += 512 + size.div_ceil(512) * 512;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "0123456789abcdef";
    const B: &str = "fedcba9876543210";

    fn put(p: &Path, d: &str) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, d).unwrap();
    }
    fn info(p: &Path, mark: &str) {
        put(p, &format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict><key>AnathemaMetalMark</key><string>{mark}</string></dict></plist>"));
    }
    fn kext(d: &Path, plist: &str, code: &str) {
        info(&d.join(ACCEL).join("Contents/Info.plist"), plist);
        put(&d.join(ACCEL).join("Contents/MacOS/AnathemaAccel"), &format!("..\0/System/Library/Extensions/AnathemaMetal-{code}.bundle/Contents\0"));
    }
    fn drivers(d: &Path, files: &[&str]) {
        let pkg = d.join("pkg");
        let _ = fs::remove_dir_all(&pkg);
        files.iter().for_each(|f| put(&pkg.join(f), "code"));
        assert!(std::process::Command::new("tar").arg("-C").arg(&pkg).arg("-czf").arg(d.join(GPU_VULKAN)).arg(".").status().unwrap().success());
        fs::remove_dir_all(&pkg).unwrap();
    }

    #[test]
    fn a_layer_that_is_not_whole_or_not_the_kexts_is_refused() {
        let d = std::env::temp_dir().join(format!("anathema-metal-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let says = |what: &str| {
            let e = format!("{:#}", check(&d).unwrap_err());
            assert!(e.contains(what), "{e:?} doesn't say {what:?}");
        };
        kext(&d, A, A);
        says("AnathemaMetal.bundle/Contents/Info.plist is missing");
        info(&d.join(GPU_METAL).join("Contents/Info.plist"), A);
        says("AnathemaMetalGate is missing");
        put(&d.join(GPU_METAL).join(GATE), "gate");
        says("libanametal.dylib is missing");
        put(&d.join(GPU_METAL).join(RUNTIME), &format!("..\0/Library/Anathema/Vulkan-{A}/lib\0"));
        says("Metal/metalshaders is missing");
        let job = |f: &str, s: &str| put(&d.join(GPU_METAL).join(METAL_JOB_DIR).join(f), s);
        let plist = |m: &str| job(METAL_PLIST, &format!("<string>/Library/Anathema/Metal-{m}/metalshaders</string>"));
        job(METAL_JOB, &format!("..\0/Library/Anathema/Metal-{A}/pipelines.txt\0"));
        says("pipelines.txt is missing");
        job(METAL_LIST, "# only a comment\n");
        says("metalshaders.plist is missing");
        plist(A);
        says("anathema-vulkan-macos-x86_64.tar.gz, the Metal layer's drivers, is missing");
        drivers(&d, &DRIVERS[..1]);
        says("has no Library/Anathema/Vulkan/lib/libvulkan_lvp.dylib");
        drivers(&d, &DRIVERS);
        says("lists no pipeline");
        job(METAL_LIST, "# a comment\nc one\n");
        plist(B);
        says("metalshaders.plist doesn't start");
        plist(A);
        job(METAL_JOB, &format!("..\0/Library/Anathema/Metal-{B}/pipelines.txt\0"));
        says("metalshaders doesn't use");
        job(METAL_JOB, &format!("..\0/Library/Anathema/Metal-{A}/pipelines.txt\0"));
        check(&d).unwrap();
        // the kext of another build; one whose Info.plist only claims to fit; one from before the marks; one nobody filled in
        kext(&d, B, B);
        says("are of two builds");
        kext(&d, A, B);
        says("two builds mixed");
        put(&d.join(ACCEL).join("Contents/Info.plist"), "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict/></plist>");
        says("no mark");
        kext(&d, "@MARK@", A);
        says("no mark");
        kext(&d, A, A);
        info(&d.join(GPU_METAL).join("Contents/Info.plist"), B);
        says("two builds mixed");
        fs::remove_dir_all(&d).unwrap();
    }
}
