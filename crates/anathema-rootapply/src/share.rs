//! The "<full name>'s Public Folder" share macOS 27.3 gives every account it creates itself (`sysadminctl -addUser`,
//! Setup Assistant), with the keys of the records `sysadminctl` leaves. The installers write dslocal themselves and take
//! it from here; anathema-update takes it for existing installations. It serves only while File Sharing is on.

use crate::pl;
use anyhow::Result;
use plist::{Dictionary, Value};
use sha2::{Digest, Sha256};

/// The hidden group of the first share; macOS counts its groups up from 1 and their gids from 701.
pub const GROUP: &str = "com.apple.sharepoint.group.1";
pub const GROUP_GID: &str = "701";
/// `everyone`, the only member of a share's group.
pub const EVERYONE: &str = "ABCDEFAB-CDEF-ABCD-EFAB-CDEF0000000C";
const SUFFIX: &str = "\u{2019}s Public Folder";
/// The longest file name, in bytes, on the file systems the installer writes through.
const NAME_MAX: usize = 255;

fn escaped_len(c: char) -> usize {
    if c == '/' || c == '%' {
        3
    } else {
        c.len_utf8()
    }
}

/// The share's name. A full name too long for the record's file name is cut.
pub fn share_name(full_name: &str) -> String {
    let mut room = NAME_MAX - SUFFIX.len() - ".plist".len();
    let kept: String = full_name
        .chars()
        .take_while(|&c| {
            let fits = escaped_len(c) <= room;
            room = room.saturating_sub(escaped_len(c));
            fits
        })
        .collect();
    kept + SUFFIX
}

/// Where the record lies below dslocal/nodes/Default: the name, with `%` and `/` written as macOS does.
pub fn share_path(name: &str) -> String {
    format!("sharepoints/{}.plist", name.replace('%', "%25").replace('/', "%2F"))
}

pub fn group_path() -> String {
    format!("groups/{GROUP}.plist")
}

/// A UUID that follows from another, so that two builds of the same account are the same.
pub fn derived_uuid(of: &str, what: &str) -> String {
    let mut b = [0u8; 16];
    b.copy_from_slice(&Sha256::digest(format!("anathema {what} {of}"))[..16]);
    b[6] = b[6] & 0x0F | 0x40;
    b[8] = b[8] & 0x3F | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02X}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

fn record(keys: &[(&str, &str)]) -> Result<Vec<u8>> {
    let mut d = Dictionary::new();
    for (k, v) in keys {
        d.insert(k.to_string(), Value::Array(vec![Value::String(v.to_string())]));
    }
    pl::dump(&Value::Dictionary(d), true)
}

/// The share of /Users/`user`/Public, open to guests as macOS has it. `group` is the generateduid of its group.
pub fn share_record(user: &str, name: &str, group: &str) -> Result<Vec<u8>> {
    record(&[
        ("com_apple_sharing_uuid", &derived_uuid(group, "sharing")),
        ("directory_path", &format!("/Users/{user}/Public")),
        ("ftp_name", name),
        ("generateduid", &derived_uuid(group, "share")),
        ("name", name),
        ("record_daemon_version", "10090000"),
        ("sharepoint_account_uuid", "FFFFEEEE-DDDD-CCCC-BBBB-AAAA00000000"),
        ("sharepoint_group_id", group),
        ("smb_createmask", "644"),
        ("smb_directorymask", "755"),
        ("smb_guestaccess", "1"),
        ("smb_name", name),
        ("smb_shared", "1"),
    ])
}

pub fn group_record(name: &str, group: &str) -> Result<Vec<u8>> {
    record(&[
        ("IsHidden", "1"),
        ("generateduid", group),
        ("gid", GROUP_GID),
        ("name", GROUP),
        ("nestedgroups", EVERYONE),
        ("realname", name),
        ("record_daemon_version", "10090000"),
    ])
}

/// Both records of the first account's share, as (path below dslocal/nodes/Default, binary plist). The files are root's,
/// mode 0600, and the folder `sharepoints` 0700.
pub fn first_account(user: &str, full_name: &str, account_uuid: &str) -> Result<[(String, Vec<u8>); 2]> {
    let name = share_name(if full_name.is_empty() { user } else { full_name });
    let group = derived_uuid(account_uuid, "share group");
    Ok([(group_path(), group_record(&name, &group)?), (share_path(&name), share_record(user, &name, &group)?)])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(b: &[u8], k: &str) -> String {
        let v = pl::load(b).unwrap().0;
        v.as_dictionary().unwrap().get(k).unwrap().as_array().unwrap()[0].as_string().unwrap().to_string()
    }

    #[test]
    fn records_hold_the_keys_macos_writes() {
        for full in ["Ada Lovelace", "J\u{fc}rgen O'Neil \u{1f388} & <Jonas>", "A/B 100%", ""] {
            let [(gp, g), (sp, s)] = first_account("ada", full, "U").unwrap();
            let name = format!("{}\u{2019}s Public Folder", if full.is_empty() { "ada" } else { full });
            assert_eq!(gp, "groups/com.apple.sharepoint.group.1.plist");
            assert_eq!(sp, share_path(&name));
            for k in ["name", "smb_name", "ftp_name"] {
                assert_eq!(read(&s, k), name);
            }
            assert_eq!(read(&s, "directory_path"), "/Users/ada/Public");
            assert_eq!((read(&s, "smb_shared"), read(&s, "smb_guestaccess")), ("1".into(), "1".into()));
            assert_eq!(read(&s, "sharepoint_group_id"), read(&g, "generateduid"));
            assert_eq!(read(&g, "nestedgroups"), EVERYONE);
            assert_eq!(read(&g, "gid"), "701");
            assert_eq!(read(&g, "IsHidden"), "1");
        }
    }

    #[test]
    fn file_names() {
        assert_eq!(share_path("A/B 100% %2F"), "sharepoints/A%2FB 100%25 %252F.plist");
        // the longest full names the installer takes: 80 characters
        for c in ["\u{1f388}", "\u{4e2d}", "/", "a"] {
            let p = share_path(&share_name(&c.repeat(80)));
            assert!(p.len() - "sharepoints/".len() <= NAME_MAX, "{p}");
        }
        assert_eq!(share_name(&"a".repeat(80)).chars().count(), 80 + 16);
    }
}
