//! The window after the next login.

use serde_json::Value;

pub const AGENT: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>Label</key><string>net.summyt.anathema.migration</string>\n  <key>ProgramArguments</key>\n  <array><string>/Library/Anathema/anathema-driver</string><string>migrated</string></array>\n  <key>LimitLoadToSessionType</key><string>Aqua</string>\n  <key>RunAtLoad</key><true/>\n</dict>\n</plist>\n";

/// Title, text, and whether something went wrong. None: nothing worth a window.
pub fn window(v: &Value) -> Option<(String, String, bool)> {
    let place = if let Some(p) = v["kept"].as_str() {
        Some(format!("The files that weren't put in place are in {p}. Only an administrator can open it."))
    } else if v["leftovers"] == true {
        Some("The files that weren't put in place are in the folder Migration Leftovers, next to the home folders in Users. System files in it can only be opened by an administrator.".to_string())
    } else {
        None
    };
    let replaced: Vec<&str> = v["replaced"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let old = (!replaced.is_empty()).then(|| {
        let l: Vec<String> = replaced.iter().map(|n| format!("\"{n} (replaced)\"")).collect();
        format!("The earlier home folder is still here, in Users, as {}. You can delete it when you no longer need it.", l.join(", "))
    });
    let source = "Nothing was changed on your old Mac or backup disk.";
    let (head, first, wrong) = match v["result"].as_str()? {
        "done" if place.is_none() && old.is_none() => return None,
        "done" => ("Your files have been transferred", place.is_some().then_some("Some files weren't needed here or are already on this PC in another version."), false),
        "partly" => ("The transfer wasn't completed", Some("Some files couldn't be put in place. Nothing was deleted."), true),
        _ => ("The transfer didn't work", Some("Your accounts and files weren't moved to this PC. You can start Migration Assistant again."), true),
    };
    let text: Vec<String> = first.map(Into::into).into_iter().chain(place).chain(old).chain(wrong.then(|| source.into())).collect();
    Some((head.into(), text.join("\n\n"), wrong))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn says_where_the_files_are() {
        assert!(window(&json!({"result": "done", "leftovers": false, "replaced": []})).is_none());
        let (_, t, wrong) = window(&json!({"result": "done", "leftovers": true, "replaced": ["pia"]})).unwrap();
        assert!(t.contains("Migration Leftovers") && t.contains("\"pia (replaced)\"") && !wrong);
        let (_, t, wrong) = window(&json!({"result": "partly", "leftovers": false, "kept": "/private/var/db/x.kept", "replaced": []})).unwrap();
        assert!(t.contains("Nothing was deleted") && t.contains("/private/var/db/x.kept") && wrong);
        assert!(window(&json!({"result": "not"})).unwrap().1.contains("again"));
    }
}
