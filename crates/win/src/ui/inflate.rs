//! A small RFC 1951 (raw DEFLATE) decompressor. It exists so the embedded fonts
//! can be stored compressed without adding a dependency. It runs once at
//! startup on trusted, build-time data, so it favours clarity over speed.

const MAX_BITS: usize = 15;

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    bit_buf: u32,
    bit_count: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bit_buf: 0,
            bit_count: 0,
        }
    }

    /// Reads `n` bits (at most 16), least significant bit first.
    fn take(&mut self, n: u32) -> Option<u32> {
        while self.bit_count < n {
            let byte = *self.data.get(self.pos)?;
            self.pos += 1;
            self.bit_buf |= u32::from(byte) << self.bit_count;
            self.bit_count += 8;
        }
        let v = self.bit_buf & ((1u32 << n) - 1);
        self.bit_buf >>= n;
        self.bit_count -= n;
        Some(v)
    }

    /// Drops the bits left in the current byte.
    fn align(&mut self) {
        self.bit_buf = 0;
        self.bit_count = 0;
    }
}

/// A canonical Huffman code: how many codes have each length, and the symbols
/// ordered by code.
struct Huffman {
    count: [u16; MAX_BITS + 1],
    symbol: Vec<u16>,
}

impl Huffman {
    /// Returns `None` for an over-subscribed set of lengths.
    fn new(lengths: &[u8]) -> Option<Self> {
        let mut count = [0u16; MAX_BITS + 1];
        for &l in lengths {
            count[l as usize] += 1;
        }
        let mut left = 1i32;
        for &c in &count[1..] {
            left = (left << 1) - i32::from(c);
            if left < 0 {
                return None;
            }
        }
        let mut offs = [0u16; MAX_BITS + 2];
        for len in 1..=MAX_BITS {
            offs[len + 1] = offs[len] + count[len];
        }
        let mut symbol = vec![0u16; lengths.len()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbol[offs[l as usize] as usize] = sym as u16;
                offs[l as usize] += 1;
            }
        }
        Some(Self { count, symbol })
    }

    fn decode(&self, bits: &mut Bits) -> Option<u16> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..=MAX_BITS {
            code |= bits.take(1)? as i32;
            let count = i32::from(self.count[len]);
            if code - count < first {
                return self.symbol.get((index + (code - first)) as usize).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CLEN_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn codes(bits: &mut Bits, out: &mut Vec<u8>, lit: &Huffman, dist: &Huffman) -> Option<()> {
    loop {
        let sym = lit.decode(bits)? as usize;
        match sym {
            0..=255 => out.push(sym as u8),
            256 => return Some(()),
            257..=285 => {
                let i = sym - 257;
                let len = LEN_BASE[i] as usize + bits.take(u32::from(LEN_EXTRA[i]))? as usize;
                let d = dist.decode(bits)? as usize;
                if d >= DIST_BASE.len() {
                    return None;
                }
                let distance =
                    DIST_BASE[d] as usize + bits.take(u32::from(DIST_EXTRA[d]))? as usize;
                if distance > out.len() {
                    return None;
                }
                // Copy byte by byte: the source may overlap the bytes being written.
                let start = out.len() - distance;
                for k in 0..len {
                    out.push(out[start + k]);
                }
            }
            _ => return None,
        }
    }
}

fn fixed_tables() -> Option<(Huffman, Huffman)> {
    let mut l = [0u8; 288];
    l[..144].fill(8);
    l[144..256].fill(9);
    l[256..280].fill(7);
    l[280..].fill(8);
    Some((Huffman::new(&l)?, Huffman::new(&[5u8; 30])?))
}

fn dynamic_tables(bits: &mut Bits) -> Option<(Huffman, Huffman)> {
    let hlit = bits.take(5)? as usize + 257;
    let hdist = bits.take(5)? as usize + 1;
    let hclen = bits.take(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return None;
    }
    let mut clens = [0u8; 19];
    for &slot in CLEN_ORDER.iter().take(hclen) {
        clens[slot] = bits.take(3)? as u8;
    }
    let clen_code = Huffman::new(&clens)?;
    let mut lengths = vec![0u8; hlit + hdist];
    let mut i = 0;
    while i < lengths.len() {
        let sym = clen_code.decode(bits)?;
        let (value, repeat) = match sym {
            0..=15 => (sym as u8, 1),
            16 => {
                if i == 0 {
                    return None;
                }
                (lengths[i - 1], 3 + bits.take(2)? as usize)
            }
            17 => (0, 3 + bits.take(3)? as usize),
            _ => (0, 11 + bits.take(7)? as usize),
        };
        if i + repeat > lengths.len() {
            return None;
        }
        lengths[i..i + repeat].fill(value);
        i += repeat;
    }
    if lengths[256] == 0 {
        return None;
    }
    Some((
        Huffman::new(&lengths[..hlit])?,
        Huffman::new(&lengths[hlit..])?,
    ))
}

/// Decompresses a raw DEFLATE stream (no zlib or gzip wrapper). Returns `None`
/// if the input is truncated or malformed.
pub fn inflate_raw(input: &[u8]) -> Option<Vec<u8>> {
    let mut bits = Bits::new(input);
    let mut out = Vec::new();
    loop {
        let last = bits.take(1)? == 1;
        match bits.take(2)? {
            0 => {
                bits.align();
                let header = input.get(bits.pos..bits.pos + 4)?;
                let len = u16::from_le_bytes([header[0], header[1]]);
                let nlen = u16::from_le_bytes([header[2], header[3]]);
                if len != !nlen {
                    return None;
                }
                let start = bits.pos + 4;
                out.extend_from_slice(input.get(start..start + len as usize)?);
                bits.pos = start + len as usize;
            }
            1 => {
                let (lit, dist) = fixed_tables()?;
                codes(&mut bits, &mut out, &lit, &dist)?;
            }
            2 => {
                let (lit, dist) = dynamic_tables(&mut bits)?;
                codes(&mut bits, &mut out, &lit, &dist)?;
            }
            _ => return None,
        }
        if last {
            return Some(out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_block() {
        let data = [0x01, 0x03, 0x00, 0xfc, 0xff, b'a', b'b', b'c'];
        assert_eq!(inflate_raw(&data).as_deref(), Some(&b"abc"[..]));
    }

    #[test]
    fn fixed_block() {
        // "hello" from zlib level 9, strategy Z_FIXED, raw.
        let data = [0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x07, 0x00];
        assert_eq!(inflate_raw(&data).as_deref(), Some(&b"hello"[..]));
    }

    #[test]
    fn fixed_block_with_overlapping_copy() {
        // "aaaaaaaaaa": literal 'a', then a copy of length 9 at distance 1.
        let data = [0x4b, 0x4c, 0x84, 0x01, 0x00];
        assert_eq!(inflate_raw(&data).as_deref(), Some(&b"aaaaaaaaaa"[..]));
    }

    #[test]
    fn rejects_bad_input() {
        assert!(inflate_raw(&[]).is_none());
        assert!(inflate_raw(&[0x07]).is_none()); // reserved block type
        assert!(inflate_raw(&[0x01, 0x03, 0x00, 0x00, 0x00, 1, 2, 3]).is_none()); // bad NLEN
        assert!(inflate_raw(&[0x01, 0x03, 0x00, 0xfc, 0xff, b'a']).is_none()); // truncated
        assert!(inflate_raw(&[0x4b, 0x4c]).is_none()); // truncated fixed block
    }

    fn check(packed: &[u8], original: &[u8]) {
        let out = inflate_raw(packed).expect("inflates");
        assert_eq!(out.len(), original.len());
        assert!(out == original, "bytes differ");
    }

    #[test]
    fn regular_font_roundtrip() {
        check(
            include_bytes!("../../assets/fonts/Inter_18pt-Regular.ttf.deflate"),
            include_bytes!("../../../../assets/fonts/Inter_18pt-Regular.ttf"),
        );
    }

    #[test]
    fn semibold_font_roundtrip() {
        check(
            include_bytes!("../../assets/fonts/Inter_18pt-SemiBold.ttf.deflate"),
            include_bytes!("../../../../assets/fonts/Inter_18pt-SemiBold.ttf"),
        );
    }
}
