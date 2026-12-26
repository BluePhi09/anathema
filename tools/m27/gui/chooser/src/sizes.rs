// The sizes offered for macOS, shared with the loader's own list.
use alloc::vec::Vec;
use core::cmp::Reverse;

/// Sizes screens have, the ones wanted most first: firmware lists many more, and the largest few would leave out 1080p.
const USUAL: [(usize, usize); 19] = [
    (3840, 2160), (2560, 1440), (1920, 1080), (2560, 1600), (1920, 1200), (3440, 1440), (5120, 2880), (2880, 1800), (3000, 2000),
    (3840, 2400), (3840, 1600), (5120, 1440), (2560, 1080), (1680, 1050), (1600, 900), (1440, 900), (1366, 768), (1280, 1024), (1280, 800),
];

/// Up to `most` of the sizes the screen's firmware can draw, usual ones before others, shown largest first; none smaller
/// than 1024x768 unless there is nothing else.
pub fn pick(modes: &[(usize, usize)], most: usize) -> Vec<(usize, usize)> {
    let mut all: Vec<_> = modes.iter().copied().filter(|m| m.0 >= 1024 && m.1 >= 768).collect();
    if all.is_empty() {
        all = modes.to_vec();
    }
    let largest = |m: &(usize, usize)| Reverse((m.0 * m.1, m.0));
    all.sort_by_key(|m| (USUAL.iter().position(|u| u == m).unwrap_or(USUAL.len()), largest(m)));
    all.dedup();
    all.truncate(most);
    all.sort_by_key(largest);
    all
}
