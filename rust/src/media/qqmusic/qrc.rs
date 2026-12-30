//! QQ local QRC codec, adapted from https://github.com/jixunmoe-go/qrc (MIT).
/*
MIT License

Copyright (c) 2023 Jixun Wu

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
*/
use std::io::Read;
const MAX_BYTES: usize = 512 * 1024;
const MAGIC: [u8; 11] = [
    0x98, 0x25, 0xb0, 0xac, 0xe3, 0x02, 0x83, 0x68, 0xe8, 0xfc, 0x6c,
];

fn bit(index: usize) -> u64 {
    if index < 32 {
        1u64 << (31 - index)
    } else {
        1u64 << (95 - index)
    }
}
fn map(value: u64, table: &[u8]) -> u64 {
    let half = table.len() / 2;
    table.iter().enumerate().fold(0, |out, (i, &at)| {
        if value & bit(at as usize) == 0 {
            out
        } else {
            out | bit(if i < half { i } else { i - half + 32 })
        }
    })
}
fn transform(bytes: &mut [u8], key: &[u8; 8], encrypt: bool) {
    let value = map(u64::from_le_bytes(*key), &KEY_PERMUTATION_TABLE);
    let (mut c, mut d) = (value as u32, (value >> 32) as u32);
    let mut keys = [0u64; 16];
    for (i, shift) in KEY_RND_SHIFTS.into_iter().enumerate() {
        c = (c << shift) | ((c >> (28 - shift)) & 0xfffffff0);
        d = (d << shift) | ((d >> (28 - shift)) & 0xfffffff0);
        keys[if encrypt { i } else { 15 - i }] =
            map(((d as u64) << 32) | c as u64, &KEY_COMPRESSION);
    }
    for bytes in bytes.chunks_exact_mut(8) {
        let mut state = map(u64::from_le_bytes(bytes.try_into().unwrap()), &IP);
        for key in keys {
            let hi = (state >> 32) as u32;
            let expanded = map(((hi as u64) << 32) | hi as u64, &KEY_EXPANSION) ^ key;
            let mut next = 0u32;
            for (i, shift) in LARGE_STATE_SHIFTS.into_iter().enumerate() {
                next = (next << 4) | SBOXES[i][((expanded >> shift) & 63) as usize] as u32;
            }
            let mut permuted = 0u32;
            for (i, at) in P_BOX.into_iter().enumerate() {
                if next as u64 & bit(at as usize) != 0 {
                    permuted |= bit(i) as u32;
                }
            }
            state = (((permuted ^ state as u32) as u64) << 32) | hi as u64;
        }
        state = map(state.rotate_left(32), &IP_INV);
        bytes.copy_from_slice(&state.to_le_bytes());
    }
}

pub(super) fn decode(input: &[u8]) -> Option<String> {
    if input.len() > MAX_BYTES || !input.starts_with(&MAGIC) {
        return None;
    }
    let mut bytes = input.to_vec();
    for (i, value) in bytes.iter_mut().enumerate() {
        let offset = if i > 0x7fff { i % 0x7fff } else { i };
        *value ^= QMC_KEY[offset & 127];
    }
    let bytes = &mut bytes[MAGIC.len()..];
    if bytes.is_empty() || bytes.len() % 8 != 0 {
        return None;
    }
    transform(bytes, b"!@#)(NHL", false);
    transform(bytes, b"123ZXC!@", true);
    transform(bytes, b"!@#)(*$%", false);
    let mut text = String::new();
    flate2::read::ZlibDecoder::new(&*bytes)
        .take((MAX_BYTES + 1) as u64)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() <= MAX_BYTES).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn upstream_nonstandard_des_vector() {
        let mut bytes = [1, 2, 3, 4, 5, 6, 7, 8, 9, 0, 1, 2, 3, 4, 5, 6];
        transform(&mut bytes, b"TEST!KEY", false);
        assert_eq!(
            bytes,
            [
                0xfd, 0x0e, 0x64, 0x06, 0x65, 0xbe, 0x74, 0x13, 0x77, 0x63, 0x3b, 0x02, 0x45, 0x4e,
                0x70, 0x7a
            ]
        );
        transform(&mut bytes, b"TEST!KEY", true);
        assert_eq!(bytes, [1, 2, 3, 4, 5, 6, 7, 8, 9, 0, 1, 2, 3, 4, 5, 6]);
    }
    #[test]
    fn local_qrc_layers_and_bounds() {
        use std::io::Write;
        let text = "<LyricInfo LyricContent=\"[0,800]测试(0,800)\"/>";
        let mut compressor =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        compressor.write_all(text.as_bytes()).unwrap();
        let mut bytes = compressor.finish().unwrap();
        bytes.resize(bytes.len().div_ceil(8) * 8, 0);
        transform(&mut bytes, b"!@#)(*$%", true);
        transform(&mut bytes, b"123ZXC!@", false);
        transform(&mut bytes, b"!@#)(NHL", true);
        let mut local: Vec<_> = MAGIC
            .iter()
            .enumerate()
            .map(|(i, v)| v ^ QMC_KEY[i])
            .collect();
        local.extend(bytes);
        for (i, v) in local.iter_mut().enumerate() {
            *v ^= QMC_KEY[i & 127];
        }
        assert_eq!(decode(&local).as_deref(), Some(text));
        assert!(decode(&local[..local.len() - 1]).is_none());
        assert!(decode(b"not a qrc").is_none());
        assert!(decode(&vec![0; MAX_BYTES + 1]).is_none());
    }
}
const KEY_RND_SHIFTS: [u8; 16] = [
    0x01, 0x01, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x01, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02, 0x01,
];
const LARGE_STATE_SHIFTS: [u8; 8] = [0x1a, 0x14, 0x0e, 0x08, 0x3a, 0x34, 0x2e, 0x28];
const SBOXES: [[u8; 64]; 8] = [
    [
        14, 0, 4, 15, 13, 7, 1, 4, 2, 14, 15, 2, 11, 13, 8, 1, 3, 10, 10, 6, 6, 12, 12, 11, 5, 9,
        9, 5, 0, 3, 7, 8, 4, 15, 1, 12, 14, 8, 8, 2, 13, 4, 6, 9, 2, 1, 11, 7, 15, 5, 12, 11, 9, 3,
        7, 14, 3, 10, 10, 0, 5, 6, 0, 13,
    ],
    [
        15, 3, 1, 13, 8, 4, 14, 7, 6, 15, 11, 2, 3, 8, 4, 15, 9, 12, 7, 0, 2, 1, 13, 10, 12, 6, 0,
        9, 5, 11, 10, 5, 0, 13, 14, 8, 7, 10, 11, 1, 10, 3, 4, 15, 13, 4, 1, 2, 5, 11, 8, 6, 12, 7,
        6, 12, 9, 0, 3, 5, 2, 14, 15, 9,
    ],
    [
        10, 13, 0, 7, 9, 0, 14, 9, 6, 3, 3, 4, 15, 6, 5, 10, 1, 2, 13, 8, 12, 5, 7, 14, 11, 12, 4,
        11, 2, 15, 8, 1, 13, 1, 6, 10, 4, 13, 9, 0, 8, 6, 15, 9, 3, 8, 0, 7, 11, 4, 1, 15, 2, 14,
        12, 3, 5, 11, 10, 5, 14, 2, 7, 12,
    ],
    [
        7, 13, 13, 8, 14, 11, 3, 5, 0, 6, 6, 15, 9, 0, 10, 3, 1, 4, 2, 7, 8, 2, 5, 12, 11, 1, 12,
        10, 4, 14, 15, 9, 10, 3, 6, 15, 9, 0, 0, 6, 12, 10, 11, 10, 7, 13, 13, 8, 15, 9, 1, 4, 3,
        5, 14, 11, 5, 12, 2, 7, 8, 2, 4, 14,
    ],
    [
        2, 14, 12, 11, 4, 2, 1, 12, 7, 4, 10, 7, 11, 13, 6, 1, 8, 5, 5, 0, 3, 15, 15, 10, 13, 3, 0,
        9, 14, 8, 9, 6, 4, 11, 2, 8, 1, 12, 11, 7, 10, 1, 13, 14, 7, 2, 8, 13, 15, 6, 9, 15, 12, 0,
        5, 9, 6, 10, 3, 4, 0, 5, 14, 3,
    ],
    [
        12, 10, 1, 15, 10, 4, 15, 2, 9, 7, 2, 12, 6, 9, 8, 5, 0, 6, 13, 1, 3, 13, 4, 14, 14, 0, 7,
        11, 5, 3, 11, 8, 9, 4, 14, 3, 15, 2, 5, 12, 2, 9, 8, 5, 12, 15, 3, 10, 7, 11, 0, 14, 4, 1,
        10, 7, 1, 6, 13, 0, 11, 8, 6, 13,
    ],
    [
        4, 13, 11, 0, 2, 11, 14, 7, 15, 4, 0, 9, 8, 1, 13, 10, 3, 14, 12, 3, 9, 5, 7, 12, 5, 2, 10,
        15, 6, 8, 1, 6, 1, 6, 4, 11, 11, 13, 13, 8, 12, 1, 3, 4, 7, 10, 14, 7, 10, 9, 15, 5, 6, 0,
        8, 15, 0, 14, 5, 2, 9, 3, 2, 12,
    ],
    [
        13, 1, 2, 15, 8, 13, 4, 8, 6, 10, 15, 3, 11, 7, 1, 4, 10, 12, 9, 5, 3, 6, 14, 11, 5, 0, 0,
        14, 12, 9, 7, 2, 7, 2, 11, 1, 4, 14, 1, 7, 9, 4, 12, 10, 14, 8, 2, 13, 0, 15, 6, 12, 10, 9,
        13, 0, 15, 3, 3, 5, 5, 6, 8, 11,
    ],
];
const P_BOX: [u8; 32] = [
    0x0f, 0x06, 0x13, 0x14, 0x1c, 0x0b, 0x1b, 0x10, 0x00, 0x0e, 0x16, 0x19, 0x04, 0x11, 0x1e, 0x09,
    0x01, 0x07, 0x17, 0x0d, 0x1f, 0x1a, 0x02, 0x08, 0x12, 0x0c, 0x1d, 0x05, 0x15, 0x0a, 0x03, 0x18,
];
const IP: [u8; 64] = [
    0x39, 0x31, 0x29, 0x21, 0x19, 0x11, 0x09, 0x01, 0x3b, 0x33, 0x2b, 0x23, 0x1b, 0x13, 0x0b, 0x03,
    0x3d, 0x35, 0x2d, 0x25, 0x1d, 0x15, 0x0d, 0x05, 0x3f, 0x37, 0x2f, 0x27, 0x1f, 0x17, 0x0f, 0x07,
    0x38, 0x30, 0x28, 0x20, 0x18, 0x10, 0x08, 0x00, 0x3a, 0x32, 0x2a, 0x22, 0x1a, 0x12, 0x0a, 0x02,
    0x3c, 0x34, 0x2c, 0x24, 0x1c, 0x14, 0x0c, 0x04, 0x3e, 0x36, 0x2e, 0x26, 0x1e, 0x16, 0x0e, 0x06,
];
const IP_INV: [u8; 64] = [
    0x27, 0x07, 0x2f, 0x0f, 0x37, 0x17, 0x3f, 0x1f, 0x26, 0x06, 0x2e, 0x0e, 0x36, 0x16, 0x3e, 0x1e,
    0x25, 0x05, 0x2d, 0x0d, 0x35, 0x15, 0x3d, 0x1d, 0x24, 0x04, 0x2c, 0x0c, 0x34, 0x14, 0x3c, 0x1c,
    0x23, 0x03, 0x2b, 0x0b, 0x33, 0x13, 0x3b, 0x1b, 0x22, 0x02, 0x2a, 0x0a, 0x32, 0x12, 0x3a, 0x1a,
    0x21, 0x01, 0x29, 0x09, 0x31, 0x11, 0x39, 0x19, 0x20, 0x00, 0x28, 0x08, 0x30, 0x10, 0x38, 0x18,
];
const KEY_PERMUTATION_TABLE: [u8; 56] = [
    0x38, 0x30, 0x28, 0x20, 0x18, 0x10, 0x08, 0x00, 0x39, 0x31, 0x29, 0x21, 0x19, 0x11, 0x09, 0x01,
    0x3a, 0x32, 0x2a, 0x22, 0x1a, 0x12, 0x0a, 0x02, 0x3b, 0x33, 0x2b, 0x23, 0x3e, 0x36, 0x2e, 0x26,
    0x1e, 0x16, 0x0e, 0x06, 0x3d, 0x35, 0x2d, 0x25, 0x1d, 0x15, 0x0d, 0x05, 0x3c, 0x34, 0x2c, 0x24,
    0x1c, 0x14, 0x0c, 0x04, 0x1b, 0x13, 0x0b, 0x03,
];
const KEY_COMPRESSION: [u8; 48] = [
    0x0d, 0x10, 0x0a, 0x17, 0x00, 0x04, 0x02, 0x1b, 0x0e, 0x05, 0x14, 0x09, 0x16, 0x12, 0x0b, 0x03,
    0x19, 0x07, 0x0f, 0x06, 0x1a, 0x13, 0x0c, 0x01, 0x2d, 0x38, 0x23, 0x29, 0x33, 0x3b, 0x22, 0x2c,
    0x37, 0x31, 0x25, 0x34, 0x30, 0x35, 0x2b, 0x3c, 0x26, 0x39, 0x32, 0x2e, 0x36, 0x28, 0x21, 0x24,
];
const KEY_EXPANSION: [u8; 48] = [
    0x1f, 0x00, 0x01, 0x02, 0x03, 0x04, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x07, 0x08, 0x09, 0x0a,
    0x0b, 0x0c, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10, 0x0f, 0x10, 0x11, 0x12, 0x13, 0x14, 0x13, 0x14,
    0x15, 0x16, 0x17, 0x18, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1c, 0x1b, 0x1c, 0x1d, 0x1e, 0x1f, 0x00,
];
const QMC_KEY: [u8; 128] = [
    0xc3, 0x4a, 0xd6, 0xca, 0x90, 0x67, 0xf7, 0x52, 0xd8, 0xa1, 0x66, 0x62, 0x9f, 0x5b, 0x09, 0x00,
    0xc3, 0x5e, 0x95, 0x23, 0x9f, 0x13, 0x11, 0x7e, 0xd8, 0x92, 0x3f, 0xbc, 0x90, 0xbb, 0x74, 0x0e,
    0xc3, 0x47, 0x74, 0x3d, 0x90, 0xaa, 0x3f, 0x51, 0xd8, 0xf4, 0x11, 0x84, 0x9f, 0xde, 0x95, 0x1d,
    0xc3, 0xc6, 0x09, 0xd5, 0x9f, 0xfa, 0x66, 0xf9, 0xd8, 0xf0, 0xf7, 0xa0, 0x90, 0xa1, 0xd6, 0xf3,
    0xc3, 0xf3, 0xd6, 0xa1, 0x90, 0xa0, 0xf7, 0xf0, 0xd8, 0xf9, 0x66, 0xfa, 0x9f, 0xd5, 0x09, 0xc6,
    0xc3, 0x1d, 0x95, 0xde, 0x9f, 0x84, 0x11, 0xf4, 0xd8, 0x51, 0x3f, 0xaa, 0x90, 0x3d, 0x74, 0x47,
    0xc3, 0x0e, 0x74, 0xbb, 0x90, 0xbc, 0x3f, 0x92, 0xd8, 0x7e, 0x11, 0x13, 0x9f, 0x23, 0x95, 0x5e,
    0xc3, 0x00, 0x09, 0x5b, 0x9f, 0x62, 0x66, 0xa1, 0xd8, 0x52, 0xf7, 0x67, 0x90, 0xca, 0xd6, 0x4a,
];
