//! The type-length-value records of HomeKit pairing. A value longer than 255 bytes
//! is cut into records of the same type.

pub const METHOD: u8 = 0x00;
pub const SALT: u8 = 0x02;
pub const PUBLIC_KEY: u8 = 0x03;
pub const PROOF: u8 = 0x04;
pub const STATE: u8 = 0x06;
pub const ERROR: u8 = 0x07;
pub const FLAGS: u8 = 0x13;

pub fn encode(records: &[(u8, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    for (kind, value) in records {
        for chunk in value.chunks(255) {
            out.push(*kind);
            out.push(chunk.len() as u8);
            out.extend_from_slice(chunk);
        }
    }
    out
}

/// The whole value of `kind`, joining its pieces.
pub fn value(mut data: &[u8], kind: u8) -> Option<Vec<u8>> {
    let mut out = None;
    while let [found, length, rest @ ..] = data {
        let chunk = rest.get(..usize::from(*length))?;
        if *found == kind {
            out.get_or_insert_with(Vec::new).extend_from_slice(chunk);
        }
        data = &rest[chunk.len()..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_value_is_cut_and_joined_again() {
        let long: Vec<u8> = (0..600).map(|i| i as u8).collect();
        let data = encode(&[(STATE, &[3]), (PUBLIC_KEY, &long)]);
        assert_eq!(value(&data, PUBLIC_KEY), Some(long));
        assert_eq!(value(&data, STATE), Some(vec![3]));
        assert_eq!(value(&data, SALT), None);
    }
}
