//! Reader for the packed pictures in icon catalogues that begin with `dmp2` (compression type 11).
//!
//! Written from the description "deepmap2 (dmp2) picture packing", final text for macOS 27.3 (26C62), alone and without
//! sight of any other reader. Section numbers below are its sections.
//!
//! The bytes come from files we did not make: every size is checked before memory is taken for it, and bad input gives an
//! error, never a panic. An error only means that macOS draws the picture itself, so a case nobody has seen may be refused.

use super::half;
use crate::codec;
use std::fmt;
use std::io::Read;

const MAGIC: &[u8; 4] = b"dmp2";
const HEADER: usize = 12;
/// Form 4 has two more 16-bit numbers in its header.
const HEADER_FORM4: usize = 16;
/// The most pixel bytes a picture may have; the header alone could ask for 32 GB.
const MAX_BYTES: u64 = 128_000_000;
/// The most the unpacked planes of the predicted form and the pixels may have together.
const MAX_HELD: u64 = 2 * MAX_BYTES;
/// The longest compressed stream (section 3).
const MAX_STREAM: u32 = 0x20_0000;
/// Streams that make at least this much are LZFSE, smaller ones LZVN (section 3).
const LZFSE_FROM: usize = 4096;
/// An LZVN stream ends with this command.
const LZVN_END: [u8; 8] = [0x06, 0, 0, 0, 0, 0, 0, 0];
/// A few hundred bytes of LZFSE can name many megabytes. Up to this size the memory is taken at once; a larger stream is read
/// once just to count, and only one that makes the right size gets the memory. No real picture comes near it.
const DIRECT: usize = 16 << 20;
/// Exponent in the header of every picture seen (byte 6); the 16-bit kinds are scaled by it.
const EXPONENT: u8 = 10;

/// What a pixel consists of. The numbers are the ones in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Grey8 = 1,
    GreyAlpha8 = 2,
    Rgb8 = 3,
    Rgba8 = 4,
    Grey16 = 17,
    GreyAlpha16 = 18,
    Rgb16 = 19,
    Rgba16 = 20,
}

/// The order of the channels of a pixel, in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Grey,
    GreyAlpha,
    Bgr,
    Bgra,
    Rgb,
    Rgba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alpha {
    /// The kind has no alpha.
    None,
    /// The colours are multiplied by alpha already.
    Premultiplied,
    Straight,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColourSpace {
    GreyGamma22,
    Srgb,
    ExtendedGrey,
    /// Values below 0 and above 1 reach the wider gamut.
    ExtendedSrgb,
}

impl Kind {
    fn from_id(id: u8) -> Option<Kind> {
        Some(match id {
            1 => Kind::Grey8,
            2 => Kind::GreyAlpha8,
            3 => Kind::Rgb8,
            4 => Kind::Rgba8,
            17 => Kind::Grey16,
            18 => Kind::GreyAlpha16,
            19 => Kind::Rgb16,
            20 => Kind::Rgba16,
            _ => return None,
        })
    }

    pub fn channels(self) -> usize {
        match self {
            Kind::Grey8 | Kind::Grey16 => 1,
            Kind::GreyAlpha8 | Kind::GreyAlpha16 => 2,
            Kind::Rgb8 | Kind::Rgb16 => 3,
            Kind::Rgba8 | Kind::Rgba16 => 4,
        }
    }

    /// Whether a channel is a half float; otherwise it is a byte.
    pub fn is_half(self) -> bool {
        matches!(self, Kind::Grey16 | Kind::GreyAlpha16 | Kind::Rgb16 | Kind::Rgba16)
    }

    pub fn bytes_per_pixel(self) -> usize {
        self.channels() * if self.is_half() { 2 } else { 1 }
    }

    /// 8-bit colour is blue first, 16-bit colour red first (sections 7 and 8).
    pub fn order(self) -> Order {
        match self {
            Kind::Grey8 | Kind::Grey16 => Order::Grey,
            Kind::GreyAlpha8 | Kind::GreyAlpha16 => Order::GreyAlpha,
            Kind::Rgb8 => Order::Bgr,
            Kind::Rgba8 => Order::Bgra,
            Kind::Rgb16 => Order::Rgb,
            Kind::Rgba16 => Order::Rgba,
        }
    }

    /// Only 16-bit colour is stored straight (section 7).
    pub fn alpha(self) -> Alpha {
        match self {
            Kind::GreyAlpha8 | Kind::Rgba8 | Kind::GreyAlpha16 => Alpha::Premultiplied,
            Kind::Rgba16 => Alpha::Straight,
            Kind::Grey8 | Kind::Rgb8 | Kind::Grey16 | Kind::Rgb16 => Alpha::None,
        }
    }

    pub fn colour_space(self) -> ColourSpace {
        match self {
            Kind::Grey8 | Kind::GreyAlpha8 => ColourSpace::GreyGamma22,
            Kind::Rgb8 | Kind::Rgba8 => ColourSpace::Srgb,
            Kind::Grey16 | Kind::GreyAlpha16 => ColourSpace::ExtendedGrey,
            Kind::Rgb16 | Kind::Rgba16 => ColourSpace::ExtendedSrgb,
        }
    }

    /// Colour or grey samples of a pixel, and whether alpha follows them.
    fn planes(self) -> (usize, bool) {
        let alpha = self.alpha() != Alpha::None;
        (self.channels() - usize::from(alpha), alpha)
    }
}

/// The channels of all pixels, row by row from the top without padding, in the order `Kind::order` names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pixels {
    U8(Vec<u8>),
    /// The bits of IEEE half floats.
    F16(Vec<u16>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u16,
    pub height: u16,
    /// Says channel order, alpha and colour space.
    pub kind: Kind,
    pub pixels: Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The data ends before `need` bytes.
    Short {
        have: usize,
        need: usize,
    },
    NotPacked,
    UnknownForm(u8),
    UnknownKind(u8),
    /// The predicted form of a 16-bit kind with another exponent than every picture seen has.
    UnseenExponent(u8),
    /// The palette form of a kind other than RGBA8: the description doesn't say what its entries would be.
    UnseenPaletteKind(u8),
    /// Width or height is 0.
    Empty,
    TooLarge {
        bytes: u64,
    },
    /// A compressed stream of 0 or more than 2 MiB.
    BadLength(u32),
    /// The compressed data is damaged, cut off, or doesn't make exactly the bytes the header asks for.
    BadStream,
    /// Bytes are left over after the pixels of the stored form.
    Trailing,
    /// More than 256 palette entries, or an index mode other than 3 and 4.
    BadPalette {
        entries: u16,
        mode: u16,
    },
    /// A pixel names a palette entry that isn't there.
    BadIndex,
    /// A row names no predictor, or the first row one that needs a row above.
    BadSelector(u8),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Short { have, need } => write!(f, "packed picture: {have} bytes, needs {need}"),
            Error::NotPacked => write!(f, "packed picture: doesn't begin with dmp2"),
            Error::UnknownForm(n) => write!(f, "packed picture: unknown form {n}"),
            Error::UnknownKind(n) => write!(f, "packed picture: unknown pixel kind {n}"),
            Error::UnseenExponent(n) => write!(f, "packed picture: exponent {n}, never seen"),
            Error::UnseenPaletteKind(n) => write!(f, "packed picture: palette for pixel kind {n}, never seen"),
            Error::Empty => write!(f, "packed picture: no pixels"),
            Error::TooLarge { bytes } => write!(f, "packed picture: {bytes} bytes, more than the limit"),
            Error::BadLength(n) => write!(f, "packed picture: compressed stream of {n} bytes"),
            Error::BadStream => write!(f, "packed picture: damaged compressed data"),
            Error::Trailing => write!(f, "packed picture: bytes left over at the end"),
            Error::BadPalette { entries, mode } => write!(f, "packed picture: palette of {entries} entries, index mode {mode}"),
            Error::BadIndex => write!(f, "packed picture: palette index out of range"),
            Error::BadSelector(n) => write!(f, "packed picture: row predictor {n}"),
        }
    }
}

impl std::error::Error for Error {}

fn need(data: &[u8], need: usize) -> Result<(), Error> {
    if data.len() < need {
        return Err(Error::Short { have: data.len(), need });
    }
    Ok(())
}

fn word(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

/// Unpacks a whole picture.
pub fn unpack(data: &[u8]) -> Result<Picture, Error> {
    need(data, HEADER)?;
    if &data[..4] != MAGIC {
        return Err(Error::NotPacked);
    }
    let form = data[4];
    if !(1..=4).contains(&form) {
        return Err(Error::UnknownForm(form));
    }
    let kind = Kind::from_id(data[7]).ok_or(Error::UnknownKind(data[7]))?;
    let mut palette = (0, 0);
    if form == 4 {
        need(data, HEADER_FORM4)?;
        let (entries, mode) = (word(data, 12), word(data, 14));
        if entries > 256 || !(3..=4).contains(&mode) {
            return Err(Error::BadPalette { entries, mode });
        }
        if kind != Kind::Rgba8 {
            return Err(Error::UnseenPaletteKind(data[7]));
        }
        palette = (usize::from(entries), mode);
    }
    let (width, height) = (word(data, 8), word(data, 10));
    if width == 0 || height == 0 {
        return Err(Error::Empty);
    }
    // at most 65535 x 65535 x 8, far below 2^64
    let area = u64::from(width) * u64::from(height);
    let bytes = area * kind.bytes_per_pixel() as u64;
    if bytes > MAX_BYTES {
        return Err(Error::TooLarge { bytes });
    }
    let (area, bytes) = (area as usize, bytes as usize);
    let size = (usize::from(width), usize::from(height));
    let pixels = match form {
        1 => {
            need(data, HEADER + bytes)?;
            if data.len() > HEADER + bytes {
                return Err(Error::Trailing);
            }
            let body = &data[HEADER..];
            if kind.is_half() {
                Pixels::F16(halves(body))
            } else {
                Pixels::U8(body.to_vec())
            }
        }
        2 => {
            if kind.is_half() && data[6] != EXPONENT {
                return Err(Error::UnseenExponent(data[6]));
            }
            let planes = planes_len(kind, size);
            let held = planes as u64 + bytes as u64;
            if held > MAX_HELD {
                return Err(Error::TooLarge { bytes: held });
            }
            let raw = inflate(stream(data, HEADER)?, planes)?;
            // byte 5: the two chroma are stored at half size unless it is 0
            predicted(kind, size, u32::from(data[5] != 0), &raw)?
        }
        3 => {
            let raw = inflate(stream(data, HEADER)?, bytes)?;
            if kind.is_half() {
                Pixels::F16(halves(&raw))
            } else {
                Pixels::U8(raw)
            }
        }
        _ => Pixels::U8(paletted(data, palette.0, palette.1, area)?),
    };
    Ok(Picture { width, height, kind, pixels })
}

fn halves(bytes: &[u8]) -> Vec<u16> {
    bytes.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect()
}

/// The compressed stream whose 32-bit length stands at `at`. What follows it is of no concern.
fn stream(data: &[u8], at: usize) -> Result<&[u8], Error> {
    need(data, at + 4)?;
    let len = u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
    if !(1..=MAX_STREAM).contains(&len) {
        return Err(Error::BadLength(len));
    }
    let end = at + 4 + len as usize;
    need(data, end)?;
    Ok(&data[at + 4..end])
}

/// Decompresses exactly `bytes` bytes. The stream ends itself; bytes after its end are allowed.
fn inflate(body: &[u8], bytes: usize) -> Result<Vec<u8>, Error> {
    if bytes < LZFSE_FROM {
        let (out, used) = codec::lzvn_raw_used(body, bytes).map_err(|_| Error::BadStream)?;
        if !body[used..].starts_with(&LZVN_END) {
            return Err(Error::BadStream);
        }
        return Ok(out);
    }
    let mut decoder = lzfse_rust::LzfseRingDecoder::default();
    if bytes > DIRECT {
        let mut reader = decoder.reader_bytes(body);
        let mut scratch = vec![0; 1 << 16];
        let mut left = bytes;
        while left > 0 {
            let n = left.min(scratch.len());
            reader.read_exact(&mut scratch[..n]).map_err(|_| Error::BadStream)?;
            left -= n;
        }
        at_end(&mut reader)?;
    }
    let mut out = vec![0; bytes];
    let mut reader = decoder.reader_bytes(body);
    reader.read_exact(&mut out).map_err(|_| Error::BadStream)?;
    if bytes <= DIRECT {
        at_end(&mut reader)?;
    }
    Ok(out)
}

/// That an LZFSE stream makes no more than was read from it, and ends properly.
fn at_end(reader: &mut impl Read) -> Result<(), Error> {
    match reader.read(&mut [0]) {
        Ok(0) => Ok(()),
        Ok(_) => Err(Error::BadStream),
        // The decoder's way of saying that its end marker is not the last thing in the data, which is allowed here.
        Err(e) => match e.into_inner().and_then(|e| e.downcast::<lzfse_rust::Error>().ok()).as_deref() {
            Some(lzfse_rust::Error::PayloadOverflow) => Ok(()),
            _ => Err(Error::BadStream),
        },
    }
}

/// Length of the planes of the predicted form: alpha, one selector a row, high and low bytes of the samples, padded to a
/// multiple of 16 (section 5). The caller has bounded the picture, so nothing overflows.
fn planes_len(kind: Kind, (width, height): (usize, usize)) -> usize {
    let (samples, alpha) = kind.planes();
    let area = width * height;
    (area * (usize::from(alpha) + 2 * samples) + height).next_multiple_of(16)
}

/// Form 2: undoes the prediction row by row and turns luma and chroma into colours. `raw` has `planes_len` bytes.
fn predicted(kind: Kind, (width, height): (usize, usize), shift: u32, raw: &[u8]) -> Result<Pixels, Error> {
    let (samples, has_alpha) = kind.planes();
    let area = width * height;
    let (alpha, rest) = raw.split_at(if has_alpha { area } else { 0 });
    let (selectors, rest) = rest.split_at(height);
    let (high, rest) = rest.split_at(samples * area);
    let low = &rest[..samples * area];
    for (y, &how) in selectors.iter().enumerate() {
        if how > MEAN || y == 0 && how != NONE && how != LEFT {
            return Err(Error::BadSelector(how));
        }
    }
    let planes = Planes { width, samples, shift, alpha, selectors, high, low };
    Ok(if kind.is_half() {
        // the exponent is 10: a sample counts 2^-9. Colours are not clamped.
        let colour = |v: i16| half::nearest(f32::from(v) / 512.0);
        let alpha = |a: u8| half::nearest((f32::from(a) / 255.0).min(1.0));
        Pixels::F16(planes.rows(area * kind.channels(), colour, alpha))
    } else {
        // the low byte, not clamped
        Pixels::U8(planes.rows(area * kind.channels(), |v| v as u8, |a| a))
    })
}

const NONE: u8 = 0;
const PAETH: u8 = 1;
const LEFT: u8 = 2;
const UP: u8 = 3;
const MEAN: u8 = 4;

struct Planes<'a> {
    width: usize,
    samples: usize,
    shift: u32,
    alpha: &'a [u8],
    selectors: &'a [u8],
    high: &'a [u8],
    low: &'a [u8],
}

impl Planes<'_> {
    fn rows<T: Copy + Default>(&self, len: usize, colour: impl Fn(i16) -> T, alpha: impl Fn(u8) -> T) -> Vec<T> {
        let row = self.width * self.samples;
        let channels = self.samples + usize::from(!self.alpha.is_empty());
        let mut out = vec![T::default(); len];
        let (mut now, mut above) = (vec![0i16; row], vec![0i16; row]);
        for (y, (pixels, &how)) in out.chunks_exact_mut(self.width * channels).zip(self.selectors).enumerate() {
            let bytes = self.high[y * row..][..row].iter().zip(&self.low[y * row..][..row]);
            for (v, (&high, &low)) in now.iter_mut().zip(bytes) {
                // signed magnitude, the sign in the lowest bit
                let stored = u16::from_be_bytes([high, low]);
                let size = (stored >> 1) as i16;
                *v = if stored & 1 == 0 { size } else { -size };
            }
            unpredict(how, &mut now, &above, self.samples);
            for (pixel, s) in pixels.chunks_exact_mut(channels).zip(now.chunks_exact(self.samples)) {
                if self.samples == 3 {
                    let c = colours(s[0], s[1], s[2], self.shift);
                    pixel[0] = colour(c[0]);
                    pixel[1] = colour(c[1]);
                    pixel[2] = colour(c[2]);
                } else {
                    pixel[0] = colour(s[0]);
                }
            }
            if !self.alpha.is_empty() {
                for (pixel, &a) in pixels.chunks_exact_mut(channels).zip(&self.alpha[y * self.width..][..self.width]) {
                    pixel[self.samples] = alpha(a);
                }
            }
            std::mem::swap(&mut now, &mut above);
        }
        out
    }
}

/// Turns a row of differences back into samples (section 6). `step` is the number of samples of a pixel; all sums are kept
/// to 16 bits. The first row only comes here with NONE or LEFT.
fn unpredict(how: u8, row: &mut [i16], above: &[i16], step: usize) {
    match how {
        LEFT => {
            for i in step..row.len() {
                row[i] = row[i].wrapping_add(row[i - step]);
            }
        }
        UP => {
            for (v, &up) in row.iter_mut().zip(above) {
                *v = v.wrapping_add(up);
            }
        }
        MEAN => {
            // the first pixel has no left neighbour and takes the one above
            for i in 0..step {
                row[i] = row[i].wrapping_add(above[i]);
            }
            for i in step..row.len() {
                // one up, then toward zero, which for negative sums is not the usual mean
                let mean = (i32::from(row[i - step]) + i32::from(above[i]) + 1) / 2;
                row[i] = row[i].wrapping_add(mean as i16);
            }
        }
        PAETH => {
            for i in 0..step {
                row[i] = row[i].wrapping_add(above[i]);
            }
            for x in (step..row.len()).step_by(step) {
                // Not PNG's: the first sample (luma) alone chooses between left and above, for the whole pixel.
                let corner = above[x - step];
                let left = above[x].abs_diff(corner) <= row[x - step].abs_diff(corner);
                for i in x..x + step {
                    let guess = if left { row[i - step] } else { above[i] };
                    row[i] = row[i].wrapping_add(guess);
                }
            }
        }
        _ => {}
    }
}

/// YCoCg-R back to the three colours in the order they are stored in (section 7). Halves are rounded toward zero.
fn colours(y: i16, co: i16, cg: i16, shift: u32) -> [i16; 3] {
    let (co, cg) = (co.wrapping_shl(shift), cg.wrapping_shl(shift));
    let t = y.wrapping_sub(cg / 2);
    let second = cg.wrapping_add(t);
    let third = t.wrapping_sub(co / 2);
    [third.wrapping_add(co), second, third]
}

/// Form 4 (section 9): the palette, the length of the index stream, the stream.
fn paletted(data: &[u8], entries: usize, mode: u16, area: usize) -> Result<Vec<u8>, Error> {
    let after = HEADER_FORM4 + 4 * entries;
    need(data, after)?;
    let mut palette = [[0u8; 4]; 256];
    for (to, from) in palette.iter_mut().zip(data[HEADER_FORM4..after].chunks_exact(4)) {
        to.copy_from_slice(from);
    }
    // index mode 3 has a plane of alpha bytes before the indices
    let planes = if mode == 3 { 2 } else { 1 };
    let raw = inflate(stream(data, after)?, planes * area)?;
    let (alpha, indices) = raw.split_at((planes - 1) * area);
    if indices.iter().any(|&i| usize::from(i) >= entries) {
        return Err(Error::BadIndex);
    }
    let mut out = vec![0; 4 * area];
    for (pixel, &i) in out.chunks_exact_mut(4).zip(indices) {
        pixel.copy_from_slice(&palette[usize::from(i)]);
    }
    for (pixel, &a) in out.chunks_exact_mut(4).zip(alpha) {
        pixel[3] = a;
    }
    Ok(out)
}

#[cfg(test)]
#[path = "packed_tests.rs"]
mod tests;
