//! Imports of an Apple kext that are bound to functions of one of our own kexts, for that kext only.
//!
//! AppleUSBEHCI writes the lower halves of its buffers' addresses into the controller. 27.3's kernel has no pool of
//! pages below 4 GB, and Macs hide that behind their IOMMU; on a PC the controller then works on memory that isn't its
//! own. Its five memory functions therefore go to AnathemaUSB2, which hands out low memory.
//!
//! All or nothing: a kext whose imports are not exactly the ones the helper was made for, or whose helper is missing, is
//! left out of the collection together with everything that depends on it. A dead USB 2.0 socket is better than one that
//! writes into foreign memory. Mirrored in tools/kcbuild.py.

use crate::bundles::Bundle;
use crate::kpi;
use crate::macho::{x86_64_slice, Macho};
use anathema_media::plist::Value;
use anyhow::{Context, Result};
use std::collections::BTreeSet;

pub struct Rule {
    pub kext: &'static str,
    pub helper: &'static str,
    /// the version of the helper the kext's record asks for
    pub version: &'static str,
    /// (what the kext imports, what the helper exports in its place)
    pub binds: &'static [(&'static str, &'static str)],
    /// beginnings of other names that hand out memory for the controller: a kext that imports one needs a new helper
    pub unexpected: &'static [&'static str],
}

pub const RULES: [Rule; 1] = [Rule {
    kext: "com.apple.driver.usb.AppleUSBEHCI",
    helper: "net.summyt.anathema.usb2",
    version: "1.0.0",
    binds: &[
        ("__ZN24IOBufferMemoryDescriptor22inTaskWithPhysicalMaskEP4taskjyy", "_AnathemaUSB2_inTaskWithPhysicalMask"),
        ("__ZN37AppleUSBHostDMABufferMemoryDescriptor17inTaskWithOptionsEP4taskjmmjP8IOMapper", "_AnathemaUSB2_buffer_inTaskWithOptions"),
        ("__ZN12IODMACommand16createCopyBufferEjy", "_AnathemaUSB2_createCopyBuffer"),
        ("__ZN22AppleUSBHostDMACommand7prepareEyybb", "_AnathemaUSB2_prepare"),
        ("__ZN22AppleUSBHostDMACommand8completeEbb", "_AnathemaUSB2_complete"),
    ],
    unexpected: &["__ZN24IOBufferMemoryDescriptor", "__ZN37AppleUSBHostDMABufferMemoryDescriptor", "_IOMallocContiguous", "_IOKernelAllocateWithPhysicalRestrict"],
}];

impl Rule {
    pub fn target(&self, import: &str) -> Option<&'static str> {
        self.binds.iter().find(|(from, _)| *from == import).map(|(_, to)| *to)
    }

    /// Why this kext can't be bound to this helper, or None.
    fn refusal(&self, imports: &[String], helper: Option<&BTreeSet<String>>) -> Option<String> {
        let Some(helper) = helper else { return Some(format!("{} is not there", self.helper)) };
        if let Some((from, _)) = self.binds.iter().find(|(from, _)| !imports.iter().any(|i| i == from)) {
            return Some(format!("it does not import {from}"));
        }
        if let Some((_, to)) = self.binds.iter().find(|(_, to)| !helper.contains(*to)) {
            return Some(format!("{} has no {to}", self.helper));
        }
        let new = imports.iter().find(|i| self.target(i).is_none() && self.unexpected.iter().any(|u| i.starts_with(u)))?;
        Some(format!("it imports {new}, which {} does not cover", self.helper))
    }
}

fn read(b: &Bundle) -> Result<Option<Macho>> {
    let Some(name) = b.info.get("CFBundleExecutable").and_then(Value::as_str).filter(|s| !s.is_empty()) else { return Ok(None) };
    let Some(p) = [b.path.join("Contents/MacOS").join(name), b.path.join(name)].into_iter().filter(|c| c.exists()).last() else { return Ok(None) };
    let raw = std::fs::read(&p).with_context(|| format!("reading {}", p.display()))?;
    x86_64_slice(&raw).map(Macho::parse).transpose().with_context(|| format!("parsing {}", p.display()))
}

fn depends(b: &Bundle, on: &str) -> bool {
    let libs = b.info.get("OSBundleLibraries_x86_64").or_else(|| b.info.get("OSBundleLibraries"));
    libs.and_then(Value::as_dict).is_some_and(|d| d.iter().any(|(k, _)| k == on))
}

/// Checks each rule whose kext is among `bundles`. A kext that passes gets its helper as a library (`add_lib`); one that
/// doesn't leaves `bundles` with its dependents. Returns those that left, with the reason.
pub fn check(bundles: &mut Vec<(String, Bundle)>, add_lib: &mut Vec<(String, String, String)>) -> Result<Vec<(String, String)>> {
    let mut left = Vec::new();
    for rule in &RULES {
        let of = |id: &str| bundles.iter().find(|(k, _)| k == id).map(|(_, b)| read(b)).transpose().map(Option::flatten);
        if !bundles.iter().any(|(k, _)| k == rule.kext) {
            continue;
        }
        let why = match of(rule.kext)? {
            Some(m) => {
                let helper = of(rule.helper)?.map(|h| h.exports()).transpose()?;
                let helper: Option<BTreeSet<String>> = helper.map(|e| e.into_iter().map(|(n, _)| n).collect());
                rule.refusal(&kpi::imports(&m)?, helper.as_ref())
            }
            None => Some("it has no x86_64 code".to_string()),
        };
        let Some(why) = why else {
            add_lib.push((rule.kext.into(), rule.helper.into(), rule.version.into()));
            continue;
        };
        let mut out = vec![rule.kext.to_string()];
        let mut i = 0;
        while i < out.len() {
            for (k, b) in bundles.iter() {
                if !out.contains(k) && depends(b, &out[i]) {
                    out.push(k.clone());
                }
            }
            i += 1;
        }
        bundles.retain(|(k, _)| !out.contains(k));
        left.extend(out.into_iter().map(|k| {
            let why = if k == rule.kext { why.clone() } else { format!("{}: {why}", rule.kext) };
            (k, why)
        }));
    }
    Ok(left)
}
