//! seal_app APP: writes APP/Contents/_CodeSignature/CodeResources over what lies in APP now and binds it into the ad hoc
//! signature of the main program (CFBundleExecutable's name = the bundle's name). For our own app in the script
//! pipeline (tools/m27/r273/pipeline/45-companion.sh); the installer does the same in anathema-core's seals.rs.
use anathema_translate::code_resources::seal_files;
use std::collections::BTreeMap;
use std::{fs, io, path::Path};

fn below(dir: &Path, rel: &str, out: &mut BTreeMap<String, Vec<u8>>) -> io::Result<()> {
    for e in fs::read_dir(dir)? {
        let e = e?;
        let rel = format!("{rel}{}", e.file_name().to_string_lossy());
        if e.file_type()?.is_dir() {
            below(&e.path(), &format!("{rel}/"), out)?;
        } else if !e.file_type()?.is_file() {
            return Err(io::Error::other(format!("{rel} is not a plain file: not supported")));
        } else {
            out.insert(rel, fs::read(e.path())?);
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let app = std::env::args().nth(1).ok_or_else(|| io::Error::other("usage: seal_app APP"))?;
    let app = Path::new(&app);
    let contents = app.join("Contents");
    let name = app.file_stem().ok_or_else(|| io::Error::other("no name"))?.to_string_lossy().into_owned();
    let mut files = BTreeMap::new();
    below(&contents, "", &mut files)?;
    files.retain(|rel, _| !rel.starts_with("_CodeSignature/"));
    let main = format!("MacOS/{name}");
    let (seal, signed) = seal_files(&files, &main)?;
    fs::write(contents.join(&main), signed)?;
    fs::create_dir_all(contents.join("_CodeSignature"))?;
    fs::write(contents.join("_CodeSignature/CodeResources"), seal)
}
