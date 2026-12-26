//! How much memory the reader for packed pictures takes, for good and for hostile input. Alone in its file: the counter
//! sees everything the process allocates, so there is a single test.

use anathema_media::icons::packed::{unpack, Error, Pixels};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

struct Counter;
static NOW: AtomicUsize = AtomicUsize::new(0);
static MOST: AtomicUsize = AtomicUsize::new(0);

// realloc is left to the default, which has the old and the new block at the same time: the worst case
unsafe impl GlobalAlloc for Counter {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        MOST.fetch_max(NOW.fetch_add(l.size(), Relaxed) + l.size(), Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        System.dealloc(p, l)
    }
}

#[global_allocator]
static COUNTER: Counter = Counter;

fn packed(form: u8, kind: u8, w: u16, h: u16, body: &[u8]) -> Vec<u8> {
    let mut out = b"dmp2".to_vec();
    out.extend([form, 1, 10, kind]);
    out.extend(w.to_le_bytes());
    out.extend(h.to_le_bytes());
    out.extend(body);
    out
}

/// An LZFSE stream behind its length, as forms 2 to 4 have it.
fn lzfse(len: usize) -> Vec<u8> {
    let mut stream = Vec::new();
    lzfse_rust::encode_bytes(&vec![0u8; len], &mut stream).unwrap();
    [(stream.len() as u32).to_le_bytes().to_vec(), stream].concat()
}

/// The result and the most memory it took on top of what was there before.
fn measure(data: &[u8]) -> (Result<usize, Error>, usize) {
    let before = NOW.load(Relaxed);
    MOST.store(before, Relaxed);
    let got = unpack(data).map(|p| match p.pixels {
        Pixels::U8(v) => v.len(),
        Pixels::F16(v) => v.len() * 2,
    });
    (got, MOST.load(Relaxed) - before)
}

#[test]
fn memory_follows_the_real_data() {
    /// The decoder's own tables and rings, and the rows of the predicted form.
    const DECODER: usize = 2 << 20;

    // the largest stored picture: twice its size, not more
    let big = packed(3, 20, 4000, 4000, &lzfse(128_000_000));
    let (got, most) = measure(&big);
    assert_eq!(got, Ok(128_000_000));
    assert!(most <= 256_000_000 + DECODER, "{most}");

    // near the largest predicted ones: planes and pixels together
    for (kind, w, h, planes, pixels) in [(4, 4800, 4800, 161_284_800, 92_160_000), (20, 4000, 4000, 112_004_000, 128_000_000)] {
        let (got, most) = measure(&packed(2, kind, w, h, &lzfse(planes)));
        assert_eq!(got, Ok(pixels), "kind {kind}");
        assert!(most <= planes + pixels + DECODER && most <= 256_000_000, "kind {kind}: {most}");
    }

    // the largest palette picture
    let body = [&[0, 1, 3, 0][..], &[0; 1024], &lzfse(2 * 5600 * 5600)].concat();
    let (got, most) = measure(&packed(4, 4, 5600, 5600, &body));
    assert_eq!(got, Ok(4 * 5600 * 5600));
    assert!(most <= 6 * 5600 * 5600 + DECODER, "{most}");

    // large sizes asked for by a header with little or nothing behind it
    let small = lzfse(5000);
    let odd = [&b""[..], b"\x04\0\0\0bvx2", b"\x04\0\0\0bvx$", b"\x08\0\0\0bvx-\xff\xff\xff\x7f", &small];
    for body in odd {
        for (form, kind, side) in [(1, 20, 4000), (2, 20, 4000), (3, 20, 4000), (4, 4, 5600)] {
            let body = if form == 4 { [&[0, 1, 4, 0][..], &[0; 1024], body].concat() } else { body.to_vec() };
            let (got, most) = measure(&packed(form, kind, side, side, &body));
            assert!(got.is_err());
            assert!(most <= DECODER, "form {form}, body of {}: {most}", body.len());
        }
    }

    // a stream that makes far more than the picture has
    let (got, most) = measure(&packed(3, 1, 64, 64, &big[12..]));
    assert_eq!(got, Err(Error::BadStream));
    assert!(most <= DECODER, "{most}");
}
