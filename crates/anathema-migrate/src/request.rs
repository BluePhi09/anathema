//! What Migration Assistant wrote about the transfer: /Library/SystemMigration/Queue/In-Flight, a keyed archive. The
//! format is Apple's own and can change with any update, so everything that isn't exactly as seen in 27.3 is refused.

use plist::{Dictionary, Value};

/// Where the copy lies. macOS empties this folder about 4 seconds into every normal start.
pub const CLEANUP: &str = "private/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/Cleanup At Startup";
/// "Awaiting Shove" in macOS's log: everything is copied and only waits to be put in place.
const WAITING: i64 = 2;

#[derive(Debug, PartialEq)]
pub struct Request {
    pub id: String,
    /// the staging folder's name inside [`CLEANUP`]
    pub leaf: String,
    /// every account that comes along, by the name it has here
    pub users: Vec<String>,
    /// those for which "replace" was chosen
    pub replace: Vec<String>,
}

struct Archive<'a>(&'a [Value]);

impl<'a> Archive<'a> {
    fn at(&self, v: Option<&'a Value>) -> Option<&'a Value> {
        match v? {
            Value::Uid(u) => self.0.get(u.get() as usize),
            v => Some(v),
        }
    }
    fn list(&self, v: Option<&'a Value>, key: &str) -> Option<Vec<&'a Value>> {
        self.at(v)?.as_dictionary()?.get(key)?.as_array()?.iter().map(|x| self.at(Some(x))).collect()
    }
    fn dict(&self, v: &'a Value) -> Option<Vec<(&'a str, &'a Value)>> {
        let k = self.list(Some(v), "NS.keys")?;
        let o = self.list(Some(v), "NS.objects")?;
        (k.len() == o.len()).then(|| k.iter().zip(o).filter_map(|(k, o)| Some((k.as_string()?, o))).collect())
    }
}

fn root(v: &Value) -> Option<(Archive<'_>, &Dictionary)> {
    let d = v.as_dictionary()?;
    let a = Archive(d.get("$objects")?.as_array()?);
    let r = a.at(d.get("$top")?.as_dictionary()?.get("root"))?.as_dictionary()?;
    let class = a.at(r.get("$class"))?.as_dictionary()?.get("$classname")?.as_string()?;
    (class == "SMMigrationRequest").then_some((a, r))
}

fn good_id(s: &str) -> bool {
    s.len() == 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// One name, never a path.
fn good_name(s: &str) -> bool {
    !s.is_empty() && s != "." && s != ".." && s.len() < 256 && !s.bytes().any(|b| b == b'/' || b == 0)
}

pub fn parse(b: &[u8]) -> Result<Request, String> {
    let v = Value::from_reader(std::io::Cursor::new(b)).map_err(|e| format!("not a property list: {e}"))?;
    let (a, r) = root(&v).ok_or("not a transfer request")?;
    let id = a.at(r.get("uuid")).and_then(Value::as_string).filter(|s| good_id(s)).ok_or("no id")?;
    let state = a.at(r.get("state")).and_then(Value::as_signed_integer);
    if state != Some(WAITING) {
        return Err(format!("state {state:?}, not the one that waits to be put in place"));
    }
    let url = a.at(r.get("sandboxPath")).and_then(Value::as_dictionary).and_then(|u| a.at(u.get("NS.relative"))).and_then(Value::as_string).ok_or("no place")?;
    let path = url.strip_prefix("file:///").and_then(decoded).ok_or("a place that is no file address")?;
    let path = path.strip_suffix('/').unwrap_or(&path);
    let leaf = path.strip_prefix(CLEANUP).and_then(|p| p.strip_prefix('/')).filter(|l| good_name(l) && l.starts_with("SMSandboxTools")).ok_or("another place than the known one")?;
    let (mut users, mut replace) = (Vec::new(), Vec::new());
    for u in a.list(r.get("usersToTransfer"), "NS.objects").ok_or("no list of accounts")? {
        let d = a.dict(u).ok_or("an account in another form")?;
        let get = |k: &str| d.iter().find(|(n, _)| *n == k).map(|(_, v)| *v);
        let name = get("newShortName").and_then(Value::as_string).filter(|n| good_name(n)).ok_or("an account without a name")?;
        if get("replacePrevious").and_then(Value::as_boolean).ok_or("an account without a choice")? {
            replace.push(name.to_string());
        }
        users.push(name.to_string());
    }
    Ok(Request { id: id.into(), leaf: leaf.into(), users, replace })
}

fn decoded(s: &str) -> Option<String> {
    let (mut out, b, mut i) = (Vec::new(), s.as_bytes(), 0);
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}
