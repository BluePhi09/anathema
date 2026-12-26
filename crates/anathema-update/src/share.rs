//! Gives the account the installer made the "Public Folder" share macOS creates with every account
//! (anathema_rootapply::share); installers before this one left it out.
//!
//! Only where this macOS never had a share: removing one leaves the folder `sharepoints` and the share's group behind,
//! so with either there is nothing to tell "removed on purpose" from "never had one", and nothing is done.

use crate::state::{log_line, Paths};
use anathema_rootapply::share;
use std::fs;
use std::io::{Error, Result, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

const DSLOCAL: &str = "private/var/db/dslocal/nodes/Default";

/// What the passwd database says about an account.
pub struct Account {
    pub name: String,
    pub full_name: String,
    pub home: String,
}

pub fn account_of(uid: u32) -> Option<Account> {
    let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let mut found = std::ptr::null_mut();
    let rc = unsafe { libc::getpwuid_r(uid, &mut pw, buf.as_mut_ptr(), buf.len(), &mut found) };
    if rc != 0 || found.is_null() || pw.pw_name.is_null() || pw.pw_dir.is_null() || pw.pw_gecos.is_null() {
        return None;
    }
    let text = |p| unsafe { std::ffi::CStr::from_ptr(p) }.to_str().ok().map(String::from);
    Some(Account { name: text(pw.pw_name)?, full_name: text(pw.pw_gecos)?, home: text(pw.pw_dir)? })
}

/// Whether `dslocal` has no trace of any share, past or present. An error means it can't be told.
fn never_shared(dslocal: &Path) -> Result<bool> {
    match fs::symlink_metadata(dslocal.join("sharepoints")) {
        Ok(_) => return Ok(false),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        Err(_) => {}
    }
    for e in fs::read_dir(dslocal.join("groups"))? {
        if e?.file_name().to_string_lossy().starts_with("com.apple.sharepoint.group.") {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Makes the share of `a`, if this macOS never had one. `make_group` makes the hidden group with this name of a share
/// through directory services, which must know it, or the next account would take its number, and gives back its
/// generateduid. Returns whether a share was made.
pub fn add(root: &Path, uid: u32, a: &Account, make_group: &dyn Fn(&str) -> Result<String>) -> Result<bool> {
    let dslocal = root.join(DSLOCAL);
    if a.home != format!("/Users/{}", a.name) || !dslocal.join("users").join(format!("{}.plist", a.name)).is_file() {
        return Ok(false);
    }
    let public = root.join("Users").join(&a.name).join("Public");
    if !fs::symlink_metadata(public).is_ok_and(|m| m.is_dir() && m.uid() == uid) || !never_shared(&dslocal)? {
        return Ok(false);
    }
    let name = share::share_name(if a.full_name.is_empty() { &a.name } else { &a.full_name });
    let group = make_group(&name)?;
    let record = share::share_record(&a.name, &name, &group).map_err(Error::other)?;
    let folder = dslocal.join("sharepoints");
    fs::DirBuilder::new().mode(0o700).create(&folder)?;
    // a short name first: the record's own may be as long as a file name can be
    let new = folder.join(".new");
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    f.write_all(&record)?;
    f.sync_all()?;
    fs::rename(new, dslocal.join(share::share_path(&name)))?;
    Ok(true)
}

fn dscl(args: &[&str]) -> Result<String> {
    let out = std::process::Command::new("/usr/bin/dscl").arg(".").args(args).output()?;
    if !out.status.success() {
        return Err(Error::other(format!("dscl {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim())));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The group through dscl, with the keys sysadminctl gives it.
pub fn make_group(name: &str) -> Result<String> {
    let g = format!("/Groups/{}", share::GROUP);
    dscl(&["-create", &g])?;
    for (k, v) in [("PrimaryGroupID", share::GROUP_GID), ("dsAttrTypeNative:IsHidden", "1"), ("RealName", name), ("NestedGroups", share::EVERYONE)] {
        dscl(&["-create", &g, k, v])?;
    }
    let out = dscl(&["-read", &g, "GeneratedUID"])?;
    out.split_whitespace().nth(1).map(String::from).ok_or_else(|| Error::other("the new group has no generateduid"))
}

/// [`add`] for the installer's account on the running system.
pub fn add_on_start(paths: &Paths, uid: u32) {
    let Some(a) = account_of(uid) else { return };
    match add(paths.root(), uid, &a, &make_group) {
        Ok(true) => log_line(paths, &format!("public folder of {} shared", a.name)),
        Ok(false) => {}
        Err(e) => log_line(paths, &format!("public folder of {}: {e}", a.name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: &str = "11111111-2222-4333-8444-555555555555";

    fn system(full_name: &str) -> (tempfile::TempDir, u32, Account) {
        let d = tempfile::tempdir().unwrap();
        for p in ["Users/ada/Public", "private/var/db/dslocal/nodes/Default/users", "private/var/db/dslocal/nodes/Default/groups"] {
            fs::create_dir_all(d.path().join(p)).unwrap();
        }
        fs::write(d.path().join(DSLOCAL).join("users/ada.plist"), b"").unwrap();
        let uid = fs::metadata(d.path()).unwrap().uid();
        (d, uid, Account { name: "ada".into(), full_name: full_name.into(), home: "/Users/ada".into() })
    }

    #[test]
    fn adds_the_share_once_and_leaves_a_removed_one_gone() {
        let (d, uid, a) = system("J\u{fc}rgen O'Neil \u{1f388} A/B");
        let ds = d.path().join(DSLOCAL);
        let made = std::cell::Cell::new(0);
        let group = |_: &str| {
            made.set(made.get() + 1);
            fs::write(ds.join(share::group_path()), b"").unwrap();
            Ok(GROUP.to_string())
        };
        assert!(add(d.path(), uid, &a, &group).unwrap());
        let rec = ds.join("sharepoints/J\u{fc}rgen O'Neil \u{1f388} A%2FB\u{2019}s Public Folder.plist");
        assert_eq!(fs::metadata(&rec).unwrap().mode() & 0o777, 0o600);
        assert_eq!(fs::metadata(ds.join("sharepoints")).unwrap().mode() & 0o777, 0o700);
        let v = plist::Value::from_file(&rec).unwrap();
        assert_eq!(v.as_dictionary().unwrap()["sharepoint_group_id"].as_array().unwrap()[0].as_string(), Some(GROUP));
        assert!(!add(d.path(), uid, &a, &group).unwrap());
        // removed in System Settings: the record goes, the folder and the group stay
        fs::remove_file(&rec).unwrap();
        assert!(!add(d.path(), uid, &a, &group).unwrap());
        fs::remove_dir(ds.join("sharepoints")).unwrap();
        assert!(!add(d.path(), uid, &a, &group).unwrap());
        assert_eq!(made.get(), 1);
    }

    #[test]
    fn leaves_other_homes_alone() {
        let (d, uid, mut a) = system("Ada");
        let no = |_: &str| -> Result<String> { panic!("no group") };
        assert!(!add(d.path(), uid + 1, &a, &no).unwrap());
        a.home = "/var/empty".into();
        assert!(!add(d.path(), uid, &a, &no).unwrap());
        assert!(!d.path().join(DSLOCAL).join("sharepoints").exists());
    }
}
