// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The coverage rasteriser the drawings were first made with (Go's `golang.org/x/image/vector`), ported with its exact
//! arithmetic: signed-area accumulation, in 9-bit fixed point up to 512 pixels across and in `f32` beyond. The same
//! numbers in, the same pixels out.

/// `math.Float32bits(almost65536)` is `0x477fffff`.
const ALMOST_65536: f32 = f32::from_bits(0x477f_ffff);
const PHI: u32 = 9;
const FX_ONE: i32 = 1 << PHI;
const FX_ONE_AND_A_HALF: i32 = (1 << PHI) + (1 << (PHI - 1));
const FX_ONE_MINUS_IOTA: i32 = (1 << PHI) - 1;
const FLOAT_THRESHOLD: usize = 512;

/// Adds shapes' coverage and paints it.
pub(crate) struct Rasterizer {
    buf_f32: Vec<f32>,
    buf_u32: Vec<u32>,
    float_math: bool,
    w: usize,
    h: usize,
    first: (f32, f32),
    pen: (f32, f32),
}

fn lerp(t: f32, px: f32, py: f32, qx: f32, qy: f32) -> (f32, f32) {
    (px + t * (qx - px), py + t * (qy - py))
}

fn clamp(i: i32, width: i32) -> usize {
    if i < 0 {
        0
    } else if i < width {
        i as usize
    } else {
        width as usize
    }
}

fn dev_squared(ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32) -> f32 {
    let devx = ax - 2.0 * bx + cx;
    let devy = ay - 2.0 * by + cy;
    devx * devx + devy * devy
}

impl Rasterizer {
    /// A blank rasteriser for a `w` by `h` picture.
    pub(crate) fn new(w: usize, h: usize) -> Rasterizer {
        let float_math = w > FLOAT_THRESHOLD || h > FLOAT_THRESHOLD;
        Rasterizer {
            buf_f32: if float_math { vec![0.0; w * h] } else { Vec::new() },
            buf_u32: if float_math { Vec::new() } else { vec![0; w * h] },
            float_math,
            w,
            h,
            first: (0.0, 0.0),
            pen: (0.0, 0.0),
        }
    }

    pub(crate) fn move_to(&mut self, ax: f32, ay: f32) {
        self.first = (ax, ay);
        self.pen = (ax, ay);
    }

    pub(crate) fn close_path(&mut self) {
        let (x, y) = self.first;
        self.line_to(x, y);
    }

    pub(crate) fn line_to(&mut self, bx: f32, by: f32) {
        if self.float_math {
            self.floating_line_to(bx, by);
        } else {
            self.fixed_line_to(bx, by);
        }
    }

    pub(crate) fn cube_to(&mut self, bx: f32, by: f32, cx: f32, cy: f32, dx: f32, dy: f32) {
        let (ax, ay) = self.pen;
        let mut devsq = dev_squared(ax, ay, bx, by, dx, dy);
        let alt = dev_squared(ax, ay, cx, cy, dx, dy);
        if devsq < alt {
            devsq = alt;
        }
        if devsq >= 0.333 {
            const TOL: f64 = 3.0;
            let n = 1 + (TOL * f64::from(devsq)).sqrt().sqrt() as i32;
            let mut t = 0.0_f32;
            let n_inv = 1.0 / n as f32;
            for _ in 0..n - 1 {
                t += n_inv;
                let (abx, aby) = lerp(t, ax, ay, bx, by);
                let (bcx, bcy) = lerp(t, bx, by, cx, cy);
                let (cdx, cdy) = lerp(t, cx, cy, dx, dy);
                let (abcx, abcy) = lerp(t, abx, aby, bcx, bcy);
                let (bcdx, bcdy) = lerp(t, bcx, bcy, cdx, cdy);
                let (px, py) = lerp(t, abcx, abcy, bcdx, bcdy);
                self.line_to(px, py);
            }
        }
        self.line_to(dx, dy);
    }

    fn floating_line_to(&mut self, bx: f32, by: f32) {
        let (mut ax, mut ay) = self.pen;
        self.pen = (bx, by);
        let (mut bx, mut by) = (bx, by);
        let mut dir = 1.0_f32;
        if ay > by {
            dir = -1.0;
            std::mem::swap(&mut ax, &mut bx);
            std::mem::swap(&mut ay, &mut by);
        }
        if by - ay <= 0.000001 {
            return;
        }
        let dxdy = (bx - ax) / (by - ay);
        let mut x = ax;
        let mut y = ay.floor() as i32;
        let mut y_max = by.ceil() as i32;
        if y_max > self.h as i32 {
            y_max = self.h as i32;
        }
        let width = self.w as i32;
        while y < y_max {
            let dy = ((y + 1) as f32).min(by) - (y as f32).max(ay);
            let x_next = x + dy * dxdy;
            if y < 0 {
                x = x_next;
                y += 1;
                continue;
            }
            let buf = &mut self.buf_f32[(y * width) as usize..];
            let d = dy * dir;
            let (mut x0, mut x1) = (x, x_next);
            if x > x_next {
                std::mem::swap(&mut x0, &mut x1);
            }
            let x0i = x0.floor() as i32;
            let x0_floor = x0i as f32;
            let x1i = x1.ceil() as i32;
            let x1_ceil = x1i as f32;
            let mut add = |i: usize, v: f32| {
                if i < buf.len() {
                    buf[i] += v;
                }
            };
            if x1i <= x0i + 1 {
                let xmf = 0.5 * (x + x_next) - x0_floor;
                add(clamp(x0i, width), d - d * xmf);
                add(clamp(x0i + 1, width), d * xmf);
            } else {
                let s = 1.0 / (x1 - x0);
                let x0f = x0 - x0_floor;
                let one_minus_x0f = 1.0 - x0f;
                let a0 = 0.5 * s * one_minus_x0f * one_minus_x0f;
                let x1f = x1 - x1_ceil + 1.0;
                let am = 0.5 * s * x1f * x1f;
                add(clamp(x0i, width), d * a0);
                if x1i == x0i + 2 {
                    add(clamp(x0i + 1, width), d * (1.0 - a0 - am));
                } else {
                    let a1 = s * (1.5 - x0f);
                    add(clamp(x0i + 1, width), d * (a1 - a0));
                    let d_times_s = d * s;
                    for xi in x0i + 2..x1i - 1 {
                        add(clamp(xi, width), d_times_s);
                    }
                    let a2 = a1 + s * (x1i - x0i - 3) as f32;
                    add(clamp(x1i - 1, width), d * (1.0 - a2 - am));
                }
                add(clamp(x1i, width), d * am);
            }
            x = x_next;
            y += 1;
        }
    }

    fn fixed_line_to(&mut self, bx: f32, by: f32) {
        let (mut ax, mut ay) = self.pen;
        self.pen = (bx, by);
        let (mut bx, mut by) = (bx, by);
        let mut dir: i32 = 1;
        if ay > by {
            dir = -1;
            std::mem::swap(&mut ax, &mut bx);
            std::mem::swap(&mut ay, &mut by);
        }
        if by - ay <= 0.000001 {
            return;
        }
        let dxdy = (bx - ax) / (by - ay);
        let ay_phi = (ay * FX_ONE as f32) as i32;
        let by_phi = (by * FX_ONE as f32) as i32;
        let mut x = (ax * FX_ONE as f32) as i32;
        let mut y = ay_phi >> PHI;
        let mut y_max = by_phi.wrapping_add(FX_ONE_MINUS_IOTA) >> PHI;
        if y_max > self.h as i32 {
            y_max = self.h as i32;
        }
        let width = self.w as i32;
        while y < y_max {
            let dy = (((y + 1) << PHI).min(by_phi)).wrapping_sub((y << PHI).max(ay_phi));
            let x_next = x.wrapping_add((dy as f32 * dxdy) as i32);
            if y < 0 {
                x = x_next;
                y += 1;
                continue;
            }
            let buf = &mut self.buf_u32[(y * width) as usize..];
            let d = dy.wrapping_mul(dir);
            let (mut x0, mut x1) = (x, x_next);
            if x > x_next {
                std::mem::swap(&mut x0, &mut x1);
            }
            let x0i = x0 >> PHI;
            let x0_floor = x0i << PHI;
            let x1i = x1.wrapping_add(FX_ONE_MINUS_IOTA) >> PHI;
            let x1_ceil = x1i << PHI;
            let mut add = |i: usize, v: i32| {
                if i < buf.len() {
                    buf[i] = buf[i].wrapping_add(v as u32);
                }
            };
            if x1i <= x0i + 1 {
                let xmf = (x.wrapping_add(x_next) >> 1).wrapping_sub(x0_floor);
                add(clamp(x0i, width), d.wrapping_mul(FX_ONE.wrapping_sub(xmf)));
                add(clamp(x0i + 1, width), d.wrapping_mul(xmf));
            } else {
                let one_over_s = x1.wrapping_sub(x0);
                let two_over_s = one_over_s.wrapping_mul(2);
                let x0f = x0.wrapping_sub(x0_floor);
                let one_minus_x0f = FX_ONE.wrapping_sub(x0f);
                let one_minus_x0f_sq = one_minus_x0f.wrapping_mul(one_minus_x0f);
                let x1f = x1.wrapping_sub(x1_ceil).wrapping_add(FX_ONE);
                let x1f_sq = x1f.wrapping_mul(x1f);
                let div = |a: i32, b: i32| a.wrapping_div(b);
                add(clamp(x0i, width), div(one_minus_x0f_sq.wrapping_mul(d), two_over_s));
                if x1i == x0i + 2 {
                    let v = (two_over_s << PHI).wrapping_sub(one_minus_x0f_sq).wrapping_sub(x1f_sq);
                    add(clamp(x0i + 1, width), div(v.wrapping_mul(d), two_over_s));
                } else {
                    let v = ((FX_ONE_AND_A_HALF.wrapping_sub(x0f)) << (PHI + 1)).wrapping_sub(one_minus_x0f_sq);
                    add(clamp(x0i + 1, width), div(v.wrapping_mul(d), two_over_s));
                    let d_times_s = div(d << (2 * PHI), one_over_s);
                    for xi in x0i + 2..x1i - 1 {
                        add(clamp(xi, width), d_times_s);
                    }
                    const C: i32 = (1 << (PHI + 2)) - (FX_ONE_AND_A_HALF << 1);
                    let mut v = (x1f << 1).wrapping_add(C);
                    v <<= PHI;
                    v = v.wrapping_sub(x1f_sq);
                    add(clamp(x1i - 1, width), div(v.wrapping_mul(d), two_over_s));
                }
                add(clamp(x1i, width), div(x1f_sq.wrapping_mul(d), two_over_s));
            }
            x = x_next;
            y += 1;
        }
    }

    /// The 16-bit coverage of every pixel, row by row.
    fn mask16(&mut self) -> Vec<u32> {
        let mut out = vec![0_u32; self.w * self.h];
        if self.float_math {
            let src = &self.buf_f32;
            let mut offset = 0.0_f32;
            let body = src.len() & !3;
            for i in (0..body).step_by(4) {
                // The SSE4.1 routine Go uses on amd64 adds each group of four as a prefix sum, so the float sums
                // associate as it does: (s0, s0+s1, (s1+s2)+s0, (s2+s3)+(s0+s1)), then the carry.
                let (s0, s1, s2, s3) = (src[i], src[i + 1], src[i + 2], src[i + 3]);
                let x = [s0, s1 + s0, s2 + s1, s3 + s2];
                let x = [x[0], x[1], x[2] + x[0], x[3] + x[1]];
                let x = [x[0] + offset, x[1] + offset, x[2] + offset, x[3] + offset];
                for k in 0..4 {
                    out[i + k] = (ALMOST_65536 * x[k].abs().min(1.0)) as u32;
                }
                offset = x[3];
            }
            for i in body..src.len() {
                let x = src[i] + offset;
                offset = x;
                out[i] = (ALMOST_65536 * x.abs().min(1.0)) as u32;
            }
        } else {
            let mut acc: i32 = 0;
            for (o, v) in out.iter_mut().zip(&self.buf_u32) {
                acc = acc.wrapping_add(*v as i32);
                let mut a = acc;
                if a < 0 {
                    a = a.wrapping_neg();
                }
                a >>= 2 * PHI - 16;
                if a > 0xffff {
                    a = 0xffff;
                }
                *o = a as u32;
            }
        }
        out
    }

    /// The coverage of every pixel as 8 bits, as Go's `Draw` onto an empty `image.Alpha` gives it.
    pub(crate) fn coverage8(&mut self) -> Vec<u8> {
        if self.float_math {
            self.mask16().into_iter().map(|m| (m >> 8) as u8).collect()
        } else {
            self.mask16().into_iter().map(|m| (m >> 8) as u8).collect()
        }
    }

    /// Paints the coverage in one straight colour over `pix` (RGBA, premultiplied, `w * 4` bytes a row).
    pub(crate) fn draw_uniform(&mut self, pix: &mut [u8], c: [u8; 4]) {
        let [r, g, b, a] = c;
        let (a16, r16, g16, b16) =
            (u32::from(a) * 0x101, u32::from(r) * 0x101, u32::from(g) * 0x101, u32::from(b) * 0x101);
        // color.NRGBA to premultiplied 16-bit, as image.Uniform reports it.
        let sa = a16;
        let sr = r16.wrapping_mul(a16) / 0xffff;
        let sg = g16.wrapping_mul(a16) / 0xffff;
        let sb = b16.wrapping_mul(a16) / 0xffff;
        let mask = self.mask16();
        for (i, ma) in mask.iter().enumerate() {
            let ma = *ma;
            let a = 0xffff_u32.wrapping_sub(sa.wrapping_mul(ma) / 0xffff);
            let p = &mut pix[i * 4..i * 4 + 4];
            let blend = |d: u8, s: u32| -> u8 {
                (((u32::from(d).wrapping_mul(0x101).wrapping_mul(a).wrapping_add(s.wrapping_mul(ma))) / 0xffff) >> 8)
                    as u8
            };
            p[0] = blend(p[0], sr);
            p[1] = blend(p[1], sg);
            p[2] = blend(p[2], sb);
            p[3] = blend(p[3], sa);
        }
    }
}
