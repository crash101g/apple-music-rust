//! An ALAC frame that carries its samples as they are: lossless, and no encoder
//! is needed.

/// Writes bits from the most significant one.
struct Bits {
    out: Vec<u8>,
    free: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        for at in (0..count).rev() {
            if self.free == 0 {
                self.out.push(0);
                self.free = 8;
            }
            self.free -= 1;
            let last = self.out.len() - 1;
            self.out[last] |= (((value >> at) & 1) as u8) << self.free;
        }
    }
}

/// `samples` are interleaved stereo.
pub fn frame(samples: &[i16]) -> Vec<u8> {
    let mut bits = Bits {
        out: Vec::with_capacity(samples.len() * 2 + 8),
        free: 0,
    };
    bits.put(1, 3); // a pair of channels
    bits.put(0, 4); // instance
    bits.put(0, 12); // unused
    bits.put(0, 1); // the frame has the usual length
    bits.put(0, 2); // no shifted bytes
    bits.put(1, 1); // not compressed
    for sample in samples {
        bits.put(u32::from(*sample as u16), 16);
    }
    bits.put(7, 3); // end
    bits.out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_samples_follow_the_header_of_23_bits() {
        let frame = frame(&[-1, 0]);
        // 001 0000 000000000000 0 00 1, then 0xFFFF, 0x0000 and 111.
        assert_eq!(frame, [0x20, 0x00, 0x03, 0xFF, 0xFE, 0x00, 0x01, 0xC0]);
    }
}
