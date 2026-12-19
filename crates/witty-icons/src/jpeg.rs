// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A baseline JPEG writer: Go's encoder step for step (4:2:0, the standard tables, its integer transform), so the
//! pictures are the same bytes the Go generator wrote.

use crate::image::Rgba;

const UNSCALED_QUANT: [[u8; 64]; 2] = [
    [
        16, 11, 12, 14, 12, 10, 16, 14, 13, 14, 18, 17, 16, 19, 24, 40, 26, 24, 22, 22, 24, 49, 35, 37, 29, 40, 58, 51,
        61, 60, 57, 51, 56, 55, 64, 72, 92, 78, 64, 68, 87, 69, 55, 56, 80, 109, 81, 87, 95, 98, 103, 104, 103, 62, 77,
        113, 121, 112, 100, 120, 92, 101, 103, 99,
    ],
    [
        17, 18, 18, 24, 21, 24, 47, 26, 26, 47, 99, 66, 56, 66, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99, 99,
        99, 99, 99, 99, 99, 99, 99, 99,
    ],
];

struct HuffSpec {
    count: [u8; 16],
    value: &'static [u8],
}

const LUMINANCE_DC_VALUES: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

const LUMINANCE_AC_VALUES: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07, 0x22, 0x71, 0x14,
    0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0, 0x24, 0x33, 0x62, 0x72, 0x82, 0x09,
    0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a,
    0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65,
    0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88,
    0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8, 0xa9,
    0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8, 0xc9, 0xca,
    0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea,
    0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];

const CHROMINANCE_AC_VALUES: [u8; 162] = [
    0x00, 0x01, 0x02, 0x03, 0x11, 0x04, 0x05, 0x21, 0x31, 0x06, 0x12, 0x41, 0x51, 0x07, 0x61, 0x71, 0x13, 0x22, 0x32,
    0x81, 0x08, 0x14, 0x42, 0x91, 0xa1, 0xb1, 0xc1, 0x09, 0x23, 0x33, 0x52, 0xf0, 0x15, 0x62, 0x72, 0xd1, 0x0a, 0x16,
    0x24, 0x34, 0xe1, 0x25, 0xf1, 0x17, 0x18, 0x19, 0x1a, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x35, 0x36, 0x37, 0x38, 0x39,
    0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49, 0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64,
    0x65, 0x66, 0x67, 0x68, 0x69, 0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x82, 0x83, 0x84, 0x85, 0x86,
    0x87, 0x88, 0x89, 0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5, 0xc6, 0xc7, 0xc8,
    0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe2, 0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9,
    0xea, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8, 0xf9, 0xfa,
];

fn specs() -> [HuffSpec; 4] {
    [
        HuffSpec { count: [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0], value: &LUMINANCE_DC_VALUES },
        HuffSpec { count: [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125], value: &LUMINANCE_AC_VALUES },
        HuffSpec { count: [0, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0], value: &LUMINANCE_DC_VALUES },
        HuffSpec { count: [0, 2, 1, 2, 4, 4, 3, 4, 7, 5, 4, 4, 0, 1, 2, 119], value: &CHROMINANCE_AC_VALUES },
    ]
}

/// Position in the 8 by 8 block of the nth value in zig-zag order.
const UNZIG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21,
    28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54,
    47, 55, 62, 63,
];

type Block = [i32; 64];

fn div(a: i32, b: i32) -> i32 {
    if a >= 0 { (a + (b >> 1)) / b } else { -((-a + (b >> 1)) / b) }
}

fn dct_box(x0: i32, x1: i32, kcos: i32, ksin: i32) -> (i32, i32) {
    let ksum = kcos.wrapping_mul(x0.wrapping_add(x1));
    let y0 = ksum.wrapping_add(ksin.wrapping_sub(kcos).wrapping_mul(x1));
    let y1 = ksum.wrapping_sub(kcos.wrapping_add(ksin).wrapping_mul(x0));
    (y0, y1)
}

const COS1: u64 = 1130768441178740757;
const SIN1: u64 = 224923827593068887;
const COS3: u64 = 958619196450722178;
const SIN3: u64 = 640528868967736374;
const SQRT2: u64 = 1630477228166597777;
const SQRT2_COS6: u64 = 623956622067911264;
const SQRT2_SIN6: u64 = 1506364539328854985;

fn c(x: u64, bits: u32) -> i32 {
    ((x + (1 << (59 - bits))) >> (60 - bits)) as i32
}

fn fdct(b: &mut Block) {
    fdct_cols(b);
    fdct_rows(b);
}

fn fdct_cols(b: &mut Block) {
    for i in 0..8 {
        let (mut x0, mut x1, mut x2, mut x3) = (b[i], b[8 + i], b[16 + i], b[24 + i]);
        let (mut x4, mut x5, mut x6, mut x7) = (b[32 + i], b[40 + i], b[48 + i], b[56 + i]);
        (x0, x7) = (x0.wrapping_add(x7), x0.wrapping_sub(x7));
        (x1, x6) = (x1.wrapping_add(x6), x1.wrapping_sub(x6));
        (x2, x5) = (x2.wrapping_add(x5), x2.wrapping_sub(x5));
        (x3, x4) = (x3.wrapping_add(x4), x3.wrapping_sub(x4));
        (x4, x7) = dct_box(x4, x7, c(COS3, 18), c(SIN3, 18));
        (x5, x6) = dct_box(x5, x6, c(COS1, 18), c(SIN1, 18));
        (x0, x3) = (x0.wrapping_add(x3), x0.wrapping_sub(x3));
        (x1, x2) = (x1.wrapping_add(x2), x1.wrapping_sub(x2));
        (x2, x3) = dct_box(x2, x3, c(SQRT2_COS6, 18), c(SQRT2_SIN6, 18));
        (x0, x1) = (x0.wrapping_add(x1), x0.wrapping_sub(x1));
        b[i] = x0.wrapping_sub(128 * 8) << 18;
        b[32 + i] = x1 << 18;
        b[16 + i] = x2;
        b[48 + i] = x3;
        (x4, x6) = (x4.wrapping_add(x6), x4.wrapping_sub(x6));
        (x7, x5) = (x7.wrapping_add(x5), x7.wrapping_sub(x5));
        x5 = (x5 >> 12).wrapping_mul(c(SQRT2, 12));
        x6 = (x6 >> 12).wrapping_mul(c(SQRT2, 12));
        (x7, x4) = (x7.wrapping_add(x4), x7.wrapping_sub(x4));
        b[8 + i] = x7;
        b[24 + i] = x5;
        b[40 + i] = x6;
        b[56 + i] = x4;
    }
}

fn fdct_rows(b: &mut Block) {
    for i in 0..8 {
        let x = &mut b[8 * i..8 * i + 8];
        let (mut x0, mut x1, mut x2, mut x3) = (x[0], x[1], x[2], x[3]);
        let (mut x4, mut x5, mut x6, mut x7) = (x[4], x[5], x[6], x[7]);
        (x0, x7) = (x0.wrapping_add(x7), x0.wrapping_sub(x7));
        (x1, x6) = (x1.wrapping_add(x6), x1.wrapping_sub(x6));
        (x2, x5) = (x2.wrapping_add(x5), x2.wrapping_sub(x5));
        (x3, x4) = (x3.wrapping_add(x4), x3.wrapping_sub(x4));
        (x4, x7) = dct_box(x4 >> 14, x7 >> 14, c(COS3, 14), c(SIN3, 14));
        (x5, x6) = dct_box(x5 >> 14, x6 >> 14, c(COS1, 14), c(SIN1, 14));
        (x0, x3) = (x0.wrapping_add(x3), x0.wrapping_sub(x3));
        (x1, x2) = (x1.wrapping_add(x2), x1.wrapping_sub(x2));
        (x2, x3) = dct_box(x2 >> 14, x3 >> 14, c(SQRT2_COS6, 14), c(SQRT2_SIN6, 14));
        (x0, x1) = (x0.wrapping_add(x1), x0.wrapping_sub(x1));
        (x4, x6) = (x4.wrapping_add(x6), x4.wrapping_sub(x6));
        (x7, x5) = (x7.wrapping_add(x5), x7.wrapping_sub(x5));
        x5 = (x5 >> 14).wrapping_mul(c(SQRT2, 14));
        x6 = (x6 >> 14).wrapping_mul(c(SQRT2, 14));
        (x7, x4) = (x7.wrapping_add(x4), x7.wrapping_sub(x4));
        // Go reads `(x0 + 1<<17) >> 18` as `(x0 + (1<<17)) >> 18`.
        let r = |v: i32| v.wrapping_add(1 << 17) >> 18;
        x[0] = r(x0);
        x[1] = r(x7);
        x[2] = r(x2);
        x[3] = r(x5);
        x[4] = r(x1);
        x[5] = r(x6);
        x[6] = r(x3);
        x[7] = r(x4);
    }
}

/// Go's `color.RGBToYCbCr`.
fn rgb_to_ycbcr(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let (r1, g1, b1) = (i32::from(r), i32::from(g), i32::from(b));
    let yy = (19595 * r1 + 38470 * g1 + 7471 * b1 + (1 << 15)) >> 16;
    let mut cb = -11056 * r1 - 21712 * g1 + 32768 * b1 + (257 << 15);
    if cb as u32 & 0xff00_0000 == 0 {
        cb >>= 16;
    } else {
        cb = !(cb >> 31);
    }
    let mut cr = 32768 * r1 - 27440 * g1 - 5328 * b1 + (257 << 15);
    if cr as u32 & 0xff00_0000 == 0 {
        cr >>= 16;
    } else {
        cr = !(cr >> 31);
    }
    (yy as u8, cb as u8, cr as u8)
}

struct Encoder {
    out: Vec<u8>,
    bits: u32,
    n_bits: u32,
    quant: [[u8; 64]; 2],
    lut: [Vec<u32>; 4],
}

impl Encoder {
    fn emit(&mut self, bits: u32, n_bits: u32) {
        let mut n = n_bits + self.n_bits;
        let mut bits = bits << (32 - n);
        bits |= self.bits;
        while n >= 8 {
            let b = (bits >> 24) as u8;
            self.out.push(b);
            if b == 0xff {
                self.out.push(0);
            }
            bits <<= 8;
            n -= 8;
        }
        self.bits = bits;
        self.n_bits = n;
    }

    fn emit_huff(&mut self, h: usize, value: i32) {
        let x = self.lut[h][value as usize];
        self.emit(x & ((1 << 24) - 1), x >> 24);
    }

    fn emit_huff_rle(&mut self, h: usize, run_length: i32, value: i32) {
        let (mut a, mut b) = (value, value);
        if a < 0 {
            a = -value;
            b = value - 1;
        }
        let bit_count = |v: i32| 32 - (v as u32).leading_zeros();
        let n_bits = if a < 0x100 { bit_count(a) } else { 8 + bit_count(a >> 8) };
        self.emit_huff(h, run_length << 4 | n_bits as i32);
        if n_bits > 0 {
            self.emit(b as u32 & ((1 << n_bits) - 1), n_bits);
        }
    }

    fn marker_header(&mut self, marker: u8, len: usize) {
        self.out.extend_from_slice(&[0xff, marker, (len >> 8) as u8, (len & 0xff) as u8]);
    }

    fn write_block(&mut self, b: &mut Block, q: usize, prev_dc: i32) -> i32 {
        fdct(b);
        let dc = div(b[0], 8 * i32::from(self.quant[q][0]));
        self.emit_huff_rle(2 * q, 0, dc - prev_dc);
        let h = 2 * q + 1;
        let mut run_length = 0;
        for zig in 1..64 {
            let ac = div(b[UNZIG[zig]], 8 * i32::from(self.quant[q][zig]));
            if ac == 0 {
                run_length += 1;
            } else {
                while run_length > 15 {
                    self.emit_huff(h, 0xf0);
                    run_length -= 16;
                }
                self.emit_huff_rle(h, run_length, ac);
                run_length = 0;
            }
        }
        if run_length > 0 {
            self.emit_huff(h, 0x00);
        }
        dc
    }
}

fn to_ycbcr(m: &Rgba, px: usize, py: usize, y: &mut Block, cb: &mut Block, cr: &mut Block) {
    let (xmax, ymax) = (m.w - 1, m.h - 1);
    for j in 0..8 {
        let sj = (py + j).min(ymax);
        for i in 0..8 {
            let sx = (px + i).min(xmax);
            let p = m.at(sx, sj);
            let (yy, cbb, crr) = rgb_to_ycbcr(p[0], p[1], p[2]);
            y[8 * j + i] = i32::from(yy);
            cb[8 * j + i] = i32::from(cbb);
            cr[8 * j + i] = i32::from(crr);
        }
    }
}

fn scale(dst: &mut Block, src: &[Block; 4]) {
    for (i, s) in src.iter().enumerate() {
        let dst_off = (i & 2) << 4 | (i & 1) << 2;
        for y in 0..4 {
            for x in 0..4 {
                let j = 16 * y + 2 * x;
                let sum = s[j] + s[j + 1] + s[j + 8] + s[j + 9];
                dst[8 * y + x + dst_off] = (sum + 2) >> 2;
            }
        }
    }
}

/// Encodes a picture as a baseline JPEG at `quality` (1 to 100).
pub(crate) fn encode(m: &Rgba, quality: i32) -> Vec<u8> {
    let quality = quality.clamp(1, 100);
    let scale_q = if quality < 50 { 5000 / quality } else { 200 - quality * 2 };
    let mut quant = [[0_u8; 64]; 2];
    for i in 0..2 {
        for j in 0..64 {
            let x = ((i32::from(UNSCALED_QUANT[i][j]) * scale_q + 50) / 100).clamp(1, 255);
            quant[i][j] = x as u8;
        }
    }
    let spec = specs();
    let mut lut: [Vec<u32>; 4] = [Vec::new(), Vec::new(), Vec::new(), Vec::new()];
    for (i, s) in spec.iter().enumerate() {
        let max_value = s.value.iter().copied().max().unwrap_or(0) as usize;
        let mut t = vec![0_u32; max_value + 1];
        let (mut code, mut k) = (0_u32, 0);
        for (bits, &n) in s.count.iter().enumerate() {
            let n_bits = (bits as u32 + 1) << 24;
            for _ in 0..n {
                t[s.value[k] as usize] = n_bits | code;
                code += 1;
                k += 1;
            }
            code <<= 1;
        }
        lut[i] = t;
    }
    let mut e = Encoder { out: Vec::new(), bits: 0, n_bits: 0, quant, lut };
    e.out.extend_from_slice(&[0xff, 0xd8]);
    // Quantisation tables.
    e.marker_header(0xdb, 2 + 2 * 65);
    for i in 0..2 {
        e.out.push(i as u8);
        let t = e.quant[i];
        e.out.extend_from_slice(&t);
    }
    // Frame header: 8-bit, three components, luminance at twice the size of the chrominance.
    e.marker_header(0xc0, 8 + 3 * 3);
    e.out.extend_from_slice(&[8, (m.h >> 8) as u8, (m.h & 0xff) as u8, (m.w >> 8) as u8, (m.w & 0xff) as u8, 3]);
    for i in 0..3 {
        e.out.push(i as u8 + 1);
        e.out.push([0x22, 0x11, 0x11][i]);
        e.out.push([0x00, 0x01, 0x01][i]);
    }
    // Huffman tables.
    let mut dht_len = 2;
    for s in &spec {
        dht_len += 1 + 16 + s.value.len();
    }
    e.marker_header(0xc4, dht_len);
    for (i, s) in spec.iter().enumerate() {
        e.out.push([0x00, 0x10, 0x01, 0x11][i]);
        e.out.extend_from_slice(&s.count);
        e.out.extend_from_slice(s.value);
    }
    // The scan.
    e.out.extend_from_slice(&[0xff, 0xda, 0x00, 0x0c, 0x03, 0x01, 0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3f, 0x00]);
    let mut b: Block = [0; 64];
    let mut cb: [Block; 4] = [[0; 64]; 4];
    let mut cr: [Block; 4] = [[0; 64]; 4];
    let (mut prev_y, mut prev_cb, mut prev_cr) = (0, 0, 0);
    let mut y = 0;
    while y < m.h {
        let mut x = 0;
        while x < m.w {
            for i in 0..4 {
                let (x_off, y_off) = ((i & 1) * 8, (i & 2) * 4);
                let (mut cbi, mut cri) = ([0; 64], [0; 64]);
                to_ycbcr(m, x + x_off, y + y_off, &mut b, &mut cbi, &mut cri);
                cb[i] = cbi;
                cr[i] = cri;
                prev_y = e.write_block(&mut b, 0, prev_y);
            }
            scale(&mut b, &cb);
            prev_cb = e.write_block(&mut b, 1, prev_cb);
            scale(&mut b, &cr);
            prev_cr = e.write_block(&mut b, 1, prev_cr);
            x += 16;
        }
        y += 16;
    }
    e.emit(0x7f, 7);
    e.out.extend_from_slice(&[0xff, 0xd9]);
    e.out
}
