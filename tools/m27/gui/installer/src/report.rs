//! The hardware report: which chips this PC has, as a text file people can send to us, and the ids the pages show.
//!
//! Nothing that tells one PC or person from another goes in: only the files named here are read (never a `serial`, an
//! address, a UUID or a label), and the free text that does come along is scrubbed.

use crate::model::{CheckItem, Support, Versions};
use std::fs;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pci {
    /// where it sits (0000:00:1f.3)
    pub slot: String,
    pub vendor: u16,
    pub device: u16,
    pub sub_vendor: u16,
    pub sub_device: u16,
    pub class: u32,
    pub rev: u8,
    pub driver: String,
    /// a network interface came of it
    pub net: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usb {
    pub vendor: u16,
    pub device: u16,
    pub class: u8,
    /// class of each interface
    pub interfaces: Vec<u8>,
    pub drivers: Vec<String>,
    pub net: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Inventory {
    /// name and value: PC maker, model, board, BIOS
    pub pc: Vec<(&'static str, String)>,
    pub cpu: String,
    pub mem_mib: u64,
    pub uefi: bool,
    pub secure_boot: Option<bool>,
    pub pci: Vec<Pci>,
    pub usb: Vec<Usb>,
    pub codecs: Vec<String>,
    pub screens: Vec<String>,
    pub drives: Vec<String>,
    pub kernel: Vec<String>,
}

fn rd(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default()
}

fn hex(p: impl AsRef<Path>) -> u32 {
    u32::from_str_radix(rd(p).trim_start_matches("0x"), 16).unwrap_or(0)
}

fn entries(p: impl AsRef<Path>) -> Vec<(String, std::path::PathBuf)> {
    let mut v: Vec<_> = fs::read_dir(p).into_iter().flatten().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect();
    v.sort();
    v
}

fn driver(p: &Path) -> String {
    fs::read_link(p.join("driver")).ok().and_then(|l| l.file_name().map(|n| n.to_string_lossy().into_owned())).unwrap_or_default()
}

/// An interface directly, or one level down (virtio puts it under its own device).
fn has_net(p: &Path) -> bool {
    p.join("net").exists() || entries(p).iter().any(|(_, s)| s.join("net").exists())
}

/// Everything under `root` ("/" on a PC). `kernel_log` is the kernel's message buffer.
pub fn collect(root: &Path, kernel_log: &str) -> Inventory {
    let mut inv = Inventory::default();
    for (label, file) in [("PC maker", "sys_vendor"), ("PC model", "product_name"), ("Model version", "product_version"), ("Board maker", "board_vendor"), ("Board", "board_name"), ("BIOS version", "bios_version"), ("BIOS date", "bios_date")] {
        let v = scrub(&rd(root.join("sys/class/dmi/id").join(file)));
        if !v.is_empty() {
            inv.pc.push((label, v));
        }
    }
    let info = rd(root.join("proc/cpuinfo"));
    let field = |name: &str| info.lines().filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim() == name).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
    inv.cpu = format!("{} (family {}, model {}, stepping {})", field("model name"), field("cpu family"), field("model"), field("stepping"));
    let mem = rd(root.join("proc/meminfo"));
    inv.mem_mib = mem.lines().find_map(|l| l.strip_prefix("MemTotal:")).and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0) / 1024;
    inv.uefi = root.join("sys/firmware/efi").exists();
    // four bytes of attributes, then the value
    inv.secure_boot = fs::read(root.join("sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c")).ok().and_then(|b| b.get(4).map(|&v| v == 1));
    for (slot, p) in entries(root.join("sys/bus/pci/devices")) {
        let h = |f: &str| hex(p.join(f));
        inv.pci.push(Pci { slot, vendor: h("vendor") as u16, device: h("device") as u16, sub_vendor: h("subsystem_vendor") as u16, sub_device: h("subsystem_device") as u16, class: h("class"), rev: h("revision") as u8, driver: driver(&p), net: has_net(&p) });
    }
    let usb = entries(root.join("sys/bus/usb/devices"));
    for (name, p) in usb.iter().filter(|(_, p)| p.join("idVendor").exists()) {
        let mine: Vec<&std::path::PathBuf> = usb.iter().filter(|(n, _)| n.split_once(':').is_some_and(|(d, _)| d == name)).map(|(_, p)| p).collect();
        let mut drivers: Vec<String> = mine.iter().map(|i| driver(i)).filter(|d| !d.is_empty()).collect();
        drivers.dedup();
        inv.usb.push(Usb { vendor: hex(p.join("idVendor")) as u16, device: hex(p.join("idProduct")) as u16, class: hex(p.join("bDeviceClass")) as u8, interfaces: mine.iter().map(|i| hex(i.join("bInterfaceClass")) as u8).collect(), drivers, net: mine.iter().any(|i| has_net(i)) });
    }
    for (card, p) in entries(root.join("proc/asound")).into_iter().filter(|(n, _)| n.starts_with("card")) {
        for (file, f) in entries(&p).into_iter().filter(|(n, _)| n.starts_with("codec#")) {
            let text = rd(f);
            let said: Vec<&str> = text.lines().filter(|l| ["Codec:", "Vendor Id:", "Subsystem Id:", "Revision Id:"].iter().any(|k| l.starts_with(k))).collect();
            inv.codecs.push(scrub(&format!("{card} {file}: {}", said.join(", "))));
        }
    }
    for (name, p) in entries(root.join("sys/class/drm")).into_iter().filter(|(n, _)| n.starts_with("card") && n.contains('-')) {
        if rd(p.join("status")) == "connected" {
            let modes = rd(p.join("modes"));
            let mut m: Vec<&str> = modes.lines().collect();
            m.dedup();
            inv.screens.push(format!("{name}: {}", m.join(" ")));
        }
    }
    for (name, p) in entries(root.join("sys/block")) {
        if ["loop", "ram", "zram", "dm-", "sr", "md", "fd", "nbd"].iter().any(|k| name.starts_with(k)) {
            continue;
        }
        // eMMC and SD cards call their model "name"
        let mut model = rd(p.join("device/model"));
        if model.is_empty() {
            model = rd(p.join("device/name"));
        }
        let size = rd(p.join("size")).parse::<u64>().unwrap_or(0) * 512;
        let removable = if rd(p.join("removable")) == "1" { ", removable" } else { "" };
        inv.drives.push(format!("{name}: {} - {:.0} GB{removable}", if model.is_empty() { "(no model name)".to_string() } else { scrub(&model) }, size as f64 / 1e9));
    }
    inv.kernel = kernel_lines(kernel_log);
    inv
}

/// The kernel's words about firmware and drivers it could not load, and nothing else it said.
pub fn kernel_lines(log: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for line in log.lines() {
        // "<4>[    3.12] text"
        let text = line.split_once("] ").filter(|(a, _)| a.contains('[')).map_or(line, |(_, t)| t).trim();
        let low = text.to_lowercase();
        let about = (low.contains("firmware") && ["fail", "missing", "not found", "error", "unable", "can't", "could not"].iter().any(|k| low.contains(k))) || low.contains("no suitable driver") || low.contains("unsupported chip") || low.contains("unknown chip");
        if !about || ["command line", "serial", "ssid"].iter().any(|k| low.contains(k)) {
            continue;
        }
        let text = scrub(text);
        if !out.contains(&text) {
            out.push(text);
        }
    }
    let skip = out.len().saturating_sub(60);
    out.split_off(skip)
}

/// Takes out what looks like a hardware address, a network address or a UUID.
pub fn scrub(s: &str) -> String {
    let inside = |c: char| c.is_ascii_hexdigit() || matches!(c, ':' | '-' | '.');
    let mut out = String::with_capacity(s.len());
    let mut run = String::new();
    for c in s.chars().map(|c| if c.is_control() { ' ' } else { c }).chain(['\0']) {
        if inside(c) {
            run.push(c);
            continue;
        }
        let core = run.trim_matches(|c| matches!(c, ':' | '-' | '.'));
        let groups = |sep: char, n: usize| core.split(sep).count() == n && core.split(sep).all(|g| g.len() == 2 && g.chars().all(|c| c.is_ascii_hexdigit()));
        let uuid = core.split('-').map(str::len).eq([8, 4, 4, 4, 12]);
        let ipv4 = core.parse::<std::net::Ipv4Addr>().is_ok();
        let ipv6 = core.contains(':') && core.parse::<std::net::Ipv6Addr>().is_ok();
        let bare = core.len() >= 12 && core.chars().all(|c| c.is_ascii_hexdigit()) && core.chars().any(|c| c.is_ascii_digit());
        if groups(':', 6) || groups('-', 6) || uuid || ipv4 || ipv6 || bare {
            out.push_str(&run.replacen(core, "[left out]", 1));
        } else {
            out.push_str(&run);
        }
        run.clear();
        if c != '\0' {
            out.push(c);
        }
    }
    out
}

fn class_word(class: u32) -> &'static str {
    match class >> 8 {
        0x0101 => "IDE storage",
        0x0104 => "RAID storage",
        0x0106 => "SATA storage",
        0x0108 => "NVMe storage",
        0x0200 => "Ethernet",
        0x0280 => "Wi-Fi",
        0x0300 | 0x0302 | 0x0380 => "graphics",
        0x0401 | 0x0403 | 0x0480 => "sound",
        0x0805 => "card reader",
        0x0c03 => "USB",
        0x0c05 => "SMBus",
        0x0600 | 0x0601 | 0x0604 => "bridge",
        _ => "",
    }
}

fn or_none(s: &str) -> &str {
    if s.is_empty() { "none" } else { s }
}

/// The file itself. `verdicts` are the lines of "Check this PC".
pub fn text(inv: &Inventory, verdicts: &[CheckItem], v: &Versions) -> String {
    let mut s = String::from("Anathema hardware report\nIt holds no serial numbers, names, network names or addresses.\n");
    let mut section = |title: &str, lines: Vec<String>| {
        s.push_str(&format!("\n== {title} ==\n"));
        if lines.is_empty() {
            s.push_str("(nothing found)\n");
        }
        for l in lines {
            s.push_str(&l);
            s.push('\n');
        }
    };
    section("Anathema", vec![format!("release {}, installer {} ({}), engine {}, image {}", or_none(&v.release), v.installer, v.installer_commit, or_none(&v.engine_commit), or_none(&v.image_id))]);
    let mut pc: Vec<String> = inv.pc.iter().map(|(k, v)| format!("{k}: {v}")).collect();
    pc.push(format!("Processor: {}", inv.cpu));
    pc.push(format!("Memory: {} MiB", inv.mem_mib));
    pc.push(format!("Started in: {}", if inv.uefi { "UEFI mode" } else { "BIOS (legacy) mode" }));
    pc.push(format!("Secure Boot: {}", match inv.secure_boot { Some(true) => "on", Some(false) => "off", None => "not known" }));
    section("This PC", pc);
    section("Verdict per part", verdicts.iter().map(|i| {
        let status = match i.status { Support::Supported => "works", Support::Partial => "partly", Support::Unsupported => "no support", Support::Unknown => "not known" };
        scrub(&format!("{}: {status} - {} - {}", i.item, i.name, i.detail))
    }).collect());
    section("PCI devices", inv.pci.iter().map(|d| format!("{} [{:04x}:{:04x}] subsystem [{:04x}:{:04x}] class {:06x} {} rev {:02x} driver {}", d.slot, d.vendor, d.device, d.sub_vendor, d.sub_device, d.class, class_word(d.class), d.rev, or_none(&d.driver))).collect());
    section("USB devices", inv.usb.iter().map(|d| format!("[{:04x}:{:04x}] class {:02x}, interfaces {} driver {}", d.vendor, d.device, d.class, d.interfaces.iter().map(|c| format!("{c:02x}")).collect::<Vec<_>>().join(" "), or_none(&d.drivers.join(" ")))).collect());
    section("Sound codecs", inv.codecs.clone());
    section("Screens", inv.screens.clone());
    section("Drives", inv.drives.clone());
    section("Kernel messages about missing firmware or drivers", inv.kernel.clone());
    s
}

/// The "vvvv:dddd" in a name of the check ("Intel I217-LM [8086:153a]", or the bare id).
fn id_of(name: &str) -> Option<(u16, u16)> {
    let id = name.rsplit('[').next()?.split(']').next()?.trim();
    let (v, d) = id.split_once(':')?;
    (v.len() == 4 && d.len() == 4).then_some(())?;
    Some((u16::from_str_radix(v, 16).ok()?, u16::from_str_radix(d, 16).ok()?))
}

/// The line under a part macOS has no full support for: what somebody needs to know which chip it is, from a photo.
pub fn id_line(inv: &Inventory, name: &str) -> Option<String> {
    let (v, d) = id_of(name)?;
    let mut s = format!("Chip ID [{v:04x}:{d:04x}]");
    if let Some(p) = inv.pci.iter().find(|p| p.vendor == v && p.device == d) {
        s.push_str(&format!("  ·  subsystem {:04x}:{:04x}  ·  revision {:02x}", p.sub_vendor, p.sub_device, p.rev));
    }
    Some(s)
}

/// Makers of USB Wi-Fi sticks: their sticks show no class that says "network".
const USB_WIFI_MAKERS: [u16; 12] = [0x0bda, 0x148f, 0x0e8d, 0x0cf3, 0x2357, 0x0846, 0x2001, 0x0b05, 0x13b1, 0x050d, 0x7392, 0x0a5c];

/// A network adapter that is in the PC and gave this installer no interface.
#[derive(Clone, Debug, PartialEq)]
pub struct Unused {
    pub wifi: bool,
    pub words: String,
}

pub fn unused_network(inv: &Inventory) -> Vec<Unused> {
    let maker = |v: u16| {
        match v {
            0x8086 => "Intel ",
            0x10ec | 0x0bda => "Realtek ",
            0x14e4 | 0x0a5c => "Broadcom ",
            0x168c | 0x17cb | 0x0cf3 => "Qualcomm Atheros ",
            0x14c3 | 0x0e8d => "MediaTek ",
            0x148f => "Ralink ",
            0x11ab | 0x1b4b => "Marvell ",
            0x1969 => "Atheros ",
            0x1d6a => "Aquantia ",
            0x2357 => "TP-Link ",
            _ => "",
        }
    };
    let mut out: Vec<Unused> = inv.pci.iter().filter(|d| d.class >> 16 == 0x02 && !d.net).map(|d| Unused { wifi: d.class >> 8 == 0x0280, words: format!("{}[{:04x}:{:04x}], subsystem {:04x}:{:04x}, revision {:02x}", maker(d.vendor), d.vendor, d.device, d.sub_vendor, d.sub_device, d.rev) }).collect();
    out.extend(inv.usb.iter().filter(|d| !d.net && d.drivers.is_empty() && USB_WIFI_MAKERS.contains(&d.vendor) && d.interfaces.contains(&0xff)).map(|d| Unused { wifi: true, words: format!("{}[{:04x}:{:04x}] on USB", maker(d.vendor), d.vendor, d.device) }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRETS: [&str; 9] = ["PF2XSERIAL", "4c4c4544-0042-3510-8058-b4c04f4a5a32", "a4:bb:6d:12:34:56", "HomeNet-of-Jane", "192.168.7.23", "fe80::a6bb:6dff:fe12:3456", "S4EWNX0M123456", "janedoe", "Janes Backup"];

    fn put(root: &Path, file: &str, text: &str) {
        let p = root.join(file);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    /// A made-up PC with a made-up value in every place a secret could come from.
    #[test]
    fn the_report_names_the_chips_and_nothing_personal() {
        let root = std::env::temp_dir().join(format!("anathema-report-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let [serial, uuid, mac, ssid, ip, ip6, disk_serial, user, volume] = SECRETS;
        for (f, v) in [("product_serial", serial), ("board_serial", serial), ("chassis_serial", serial), ("product_uuid", uuid), ("chassis_asset_tag", volume), ("sys_vendor", "LENOVO"), ("product_name", "20L5"), ("bios_version", "N24ET76W")] {
            put(&root, &format!("sys/class/dmi/id/{f}"), v);
        }
        put(&root, "etc/hostname", user);
        put(&root, "proc/cpuinfo", "vendor_id\t: GenuineIntel\ncpu family\t: 6\nmodel\t\t: 142\nmodel name\t: Intel(R) Core(TM) i5-8250U\nstepping\t: 10\nSerial\t\t: PF2XSERIAL\n");
        put(&root, "proc/meminfo", "MemTotal:       16000000 kB\n");
        let pci = "sys/bus/pci/devices/0000:02:00.0";
        for (f, v) in [("vendor", "0x14e4"), ("device", "0x43a0"), ("subsystem_vendor", "0x106b"), ("subsystem_device", "0x0134"), ("class", "0x028000"), ("revision", "0x03"), ("serial_number", serial)] {
            put(&root, &format!("{pci}/{f}"), v);
        }
        for (f, v) in [("idVendor", "0bda"), ("idProduct", "8812"), ("bDeviceClass", "00"), ("serial", serial), ("product", volume), ("manufacturer", user)] {
            put(&root, &format!("sys/bus/usb/devices/1-2/{f}"), v);
        }
        put(&root, "sys/bus/usb/devices/1-2:1.0/bInterfaceClass", "ff");
        put(&root, "sys/block/nvme0n1/device/model", "Samsung SSD 970 EVO\n");
        put(&root, "sys/block/nvme0n1/device/serial", disk_serial);
        put(&root, "sys/block/nvme0n1/wwid", uuid);
        put(&root, "sys/block/nvme0n1/size", "976773168");
        put(&root, "proc/asound/card0/codec#0", "Codec: Realtek ALC257\nAddress: 0\nVendor Id: 0x10ec0257\nSubsystem Id: 0x17aa2258\n");
        put(&root, "sys/class/drm/card0-eDP-1/status", "connected");
        put(&root, "sys/class/drm/card0-eDP-1/modes", "1920x1080\n1920x1080\n");
        put(&root, "sys/class/drm/card0-eDP-1/edid", serial);
        let log = format!("<6>[    1.0] Kernel command line: firmware error {ssid}\n<4>[    2.0] brcmfmac 0000:02:00.0: Direct firmware load for brcm/brcmfmac4350-pcie.txt failed with error -2 ({mac}, {ip}, {ip6}, {uuid}, a4bb6d123456)\n<6>[    3.0] usb 1-2: SerialNumber: {serial}\n<6>[    4.0] wlan0: associated with {ssid} {mac}\n<6>[    5.0] EXT4-fs: mounted {volume} for {user}\n");
        let inv = collect(&root, &log);
        let out = text(&inv, &[CheckItem { item: "network".into(), name: "14e4:43a0".into(), status: Support::Unsupported, detail: "no driver".into() }], &Versions::of_this_program());
        let _ = fs::remove_dir_all(&root);
        for s in SECRETS.iter().chain(["a4bb6d123456"].iter()) {
            assert!(!out.contains(s), "{s} is in the report:\n{out}");
        }
        for s in ["LENOVO", "20L5", "N24ET76W", "family 6, model 142, stepping 10", "15625 MiB", "[14e4:43a0] subsystem [106b:0134] class 028000 Wi-Fi rev 03 driver none", "[0bda:8812]", "Samsung SSD 970 EVO - 500 GB", "Vendor Id: 0x10ec0257", "card0-eDP-1: 1920x1080\n", "brcmfmac4350-pcie.txt failed", "brcmfmac 0000:02:00.0:", "network: no support"] {
            assert!(out.contains(s), "{s} is missing:\n{out}");
        }
        assert_eq!(id_line(&inv, "14e4:43a0").unwrap(), "Chip ID [14e4:43a0]  ·  subsystem 106b:0134  ·  revision 03");
        assert_eq!(id_line(&inv, "Intel Core i5"), None);
        let unused = unused_network(&inv);
        assert_eq!(unused.len(), 2);
        assert!(unused.iter().all(|u| u.wifi), "{unused:?}");
    }
}
