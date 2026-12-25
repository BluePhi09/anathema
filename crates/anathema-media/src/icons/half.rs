//! Half floats, the 16-bit numbers of IEEE 754 (binary16): 1 bit sign, 5 bits exponent, 10 bits fraction.

/// The value of a half float, exact; None for the infinities and for what isn't a number.
pub fn finite(bits: u16) -> Option<f32> {
    let exponent = u32::from(bits >> 10 & 31);
    let fraction = u32::from(bits & 1023);
    let size = match exponent {
        31 => return None,
        // zero and the smallest numbers: steps of 2^-24
        0 => fraction as f32 / 16_777_216.0,
        // the exponent counts from -15 here and from -127 in f32
        _ => f32::from_bits((exponent + 112) << 23 | fraction << 13),
    };
    Some(if bits >> 15 == 1 { -size } else { size })
}

/// The half float nearest to `v`, ties to the even one; too large becomes infinity.
pub fn nearest(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = (bits >> 16) as u16 & 0x8000;
    let size = bits & 0x7fff_ffff;
    sign | if size > 0x7f80_0000 {
        0x7e00
    } else if size >= 0x477f_f000 {
        // from 65520 on the nearest is infinity
        0x7c00
    } else if size >= 0x3880_0000 {
        // from 2^-14 on: change the exponent's origin, then round off 13 bits of fraction
        let size = size - (112 << 23);
        ((size + 0x0fff + (size >> 13 & 1)) >> 13) as u16
    } else {
        // below: whole steps of 2^-24
        (f32::from_bits(size) * 16_777_216.0).round_ties_even() as u16
    }
}

#[cfg(test)]
mod tests {
    use super::{finite, nearest};

    #[test]
    fn rounding_to_the_nearest_and_ties_to_even() {
        // every half comes back; a value halfway between two goes to the even one, anything nearer to its side
        for bits in 0..0x7bffu16 {
            let (a, b) = (finite(bits).unwrap(), finite(bits + 1).unwrap());
            let mid = (a + b) / 2.0;
            for (v, want) in [(a, bits), (mid, bits + (bits & 1)), (mid.next_down(), bits), (mid.next_up(), bits + 1)] {
                assert_eq!(nearest(v), want, "{v}");
                assert_eq!(nearest(-v), want | 0x8000, "-{v}");
            }
        }
        assert_eq!(nearest(65519.0), 0x7bff);
        assert_eq!(nearest(65520.0), 0x7c00);
        assert_eq!(nearest(f32::INFINITY), 0x7c00);
        assert_eq!(nearest(f32::NAN), 0x7e00);
    }

    #[test]
    fn known_values() {
        for (bits, value) in [
            (0x0000, 0.0),
            (0x3c00, 1.0),
            (0x3800, 0.5),
            (0xc000, -2.0),
            (0x3555, 0.333_251_95),
            (0x7bff, 65504.0),
            (0x0400, 2f32.powi(-14)),
            (0x0001, 2f32.powi(-24)),
        ] {
            assert_eq!(finite(bits), Some(value), "{bits:#06x}");
        }
        assert!(finite(0x8000).unwrap().is_sign_negative());
    }

    #[test]
    fn every_number_follows_the_definition() {
        for bits in 0..=u16::MAX {
            let (e, f) = (i32::from(bits >> 10 & 31), f64::from(bits & 1023));
            let sign = if bits & 0x8000 != 0 { -1.0 } else { 1.0 };
            let want = match e {
                31 => None,
                0 => Some(sign * f * 2f64.powi(-24)),
                _ => Some(sign * (1.0 + f / 1024.0) * 2f64.powi(e - 15)),
            };
            assert_eq!(finite(bits).map(f64::from), want, "{bits:#06x}");
        }
    }
}
