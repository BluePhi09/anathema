//! The screen size, chosen at start by pressing S: a PC with no other system has no start menu to choose it in.
//! Only keys already pressed are looked at, so a normal start does not wait.

use alloc::{format, string::String, vec, vec::Vec};
use uefi::boot;
use uefi::proto::console::gop::{BltOp, BltPixel, BltRegion, GraphicsOutput, PixelFormat};
use uefi::proto::console::text::Key;

#[path = "../../../tools/m27/gui/chooser/src/font.rs"]
mod font;
use font::{GLYPHS, H, W};

fn key() -> Option<char> {
    if uefi::table::system_table_raw().is_none_or(|st| unsafe { st.as_ref() }.stdin.is_null()) {
        return None;
    }
    match uefi::system::with_stdin(|i| i.read_key().ok().flatten())? {
        Key::Printable(c) => Some(char::from(c)),
        _ => Some('\0'),
    }
}

/// A key within `seconds`.
fn wait(seconds: u32) -> Option<char> {
    for _ in 0..seconds * 20 {
        if let Some(c) = key() {
            return Some(c);
        }
        boot::stall(core::time::Duration::from_millis(50));
    }
    None
}

/// Drawn, not printed: the firmware's text console does not follow a mode set behind its back.
fn show(gop: &mut GraphicsOutput, lines: &[String]) {
    let (width, height) = gop.current_mode_info().resolution();
    let scale = (height / 540).max(1);
    let _ = gop.blt(BltOp::VideoFill { color: BltPixel::new(17, 17, 17), dest: (0, 0), dims: (width, height) });
    let top = height.saturating_sub(lines.len() * H * scale) / 2;
    for (i, line) in lines.iter().enumerate() {
        let (w, h) = ((line.len() * W * scale).min(width), H * scale);
        if w == 0 {
            continue;
        }
        let mut px = vec![BltPixel::new(17, 17, 17); w * h];
        for (at, p) in px.iter_mut().enumerate() {
            let (x, y) = (at % w / scale, at / w / scale);
            let c = line.as_bytes().get(x / W).map_or(0, |c| (*c as usize).saturating_sub(32).min(94));
            if GLYPHS[c][y] >> (x % W) & 1 != 0 {
                *p = BltPixel::new(235, 235, 235);
            }
        }
        let _ = gop.blt(BltOp::BufferToVideo { buffer: &px, src: BltRegion::Full, dest: ((width - w) / 2, top + i * h), dims: (w, h) });
    }
}

fn set_size(gop: &mut GraphicsOutput, size: (usize, usize)) -> bool {
    let format = gop.current_mode_info().pixel_format();
    let mode = gop.modes().find(|m| m.info().resolution() == size && m.info().pixel_format() == format);
    mode.is_some_and(|m| gop.set_mode(&m).is_ok())
}

/// If S was pressed: the list of sizes. A size is kept in \anathema\xgop only after Enter on that size, so one that
/// shows nothing goes back by itself. The firmware's mode is set again before returning.
pub fn ask(gop: &mut GraphicsOutput, fs: &mut uefi::fs::FileSystem) {
    if !core::iter::from_fn(key).take(32).any(|c| matches!(c, 's' | 'S')) {
        return;
    }
    let cur = gop.current_mode_info();
    if cur.pixel_format() == PixelFormat::BltOnly {
        return;
    }
    let mut sizes: Vec<(usize, usize)> = gop.modes().filter(|m| m.info().pixel_format() == cur.pixel_format()).map(|m| m.info().resolution()).filter(|s| s.0 >= 1024 && s.1 >= 720).collect();
    sizes.sort_by_key(|s| core::cmp::Reverse((s.0 * s.1, s.0)));
    sizes.dedup();
    sizes.truncate(9);
    let mut lines: Vec<String> = vec!["Screen size for macOS".into(), String::new(), "0  Automatic".into()];
    lines.extend(sizes.iter().enumerate().map(|(i, s)| format!("{}  {} x {}", i + 1, s.0, s.1)));
    lines.extend([String::new(), "Press a number. Any other key goes on.".into()]);
    while key().is_some() {}
    show(gop, &lines);
    let Some(n) = wait(30).and_then(|c| c.to_digit(10)) else { return };
    let path = uefi::cstr16!("\\anathema\\xgop");
    if n == 0 {
        let _ = fs.remove_file(path);
        return;
    }
    let Some(&size) = sizes.get(n as usize - 1) else { return };
    if set_size(gop, size) {
        while key().is_some() {}
        show(gop, &["Can you read this?".into(), String::new(), format!("Press Enter to keep {} x {}.", size.0, size.1), "It goes back in 15 seconds.".into()]);
        if wait(15) == Some('\r') {
            let _ = fs.write(path, format!("{}x{}\n", size.0, size.1).as_bytes());
        }
    }
    set_size(gop, cur.resolution());
}
