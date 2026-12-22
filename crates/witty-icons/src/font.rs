// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Words in pictures (the wordmark on banners, Top Shelf and lockups, the line on the social picture) are drawn as
//! outlines from the website's own font, Inter, at the website's weights and spacing: the brand name bold (700) with
//! -0.02em tracking, as `.brand` in its CSS, and other lines regular (400). Kerning comes from the font's GPOS table,
//! as a browser applies it. The outlines are read the way Go's `sfnt` reads them, so the letters come out the same.

use crate::art::{Colour, Layer, fill};
use crate::geom::{Path, Pt, pt, start};
use std::sync::OnceLock;

const BOLD: &[u8] = include_bytes!("../fonts/Inter-Bold.ttf");
const REGULAR: &[u8] = include_bytes!("../fonts/Inter-Regular.ttf");

/// The website's letter-spacing for the brand name, in ems.
const WORDMARK_TRACKING: f64 = -0.02;

fn u16_at(d: &[u8], at: usize) -> usize {
    if at + 2 > d.len() { 0 } else { usize::from(u16::from_be_bytes([d[at], d[at + 1]])) }
}

fn i16_at(d: &[u8], at: usize) -> i32 {
    if at + 2 > d.len() { 0 } else { i32::from(i16::from_be_bytes([d[at], d[at + 1]])) }
}

fn u32_at(d: &[u8], at: usize) -> usize {
    if at + 4 > d.len() { 0 } else { u32::from_be_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]) as usize }
}

/// One font file, read.
struct Face {
    data: &'static [u8],
    upem: f64,
    num_glyphs: usize,
    num_h_metrics: usize,
    hmtx: usize,
    glyf: usize,
    loca_long: bool,
    loca: usize,
    cmap: Option<(usize, usize)>,
    gpos: Option<Gpos>,
}

fn table(data: &[u8], tag: &[u8; 4]) -> Option<(usize, usize)> {
    let n = u16_at(data, 4);
    (0..n).find_map(|i| {
        let rec = 12 + 16 * i;
        (data.get(rec..rec + 4)? == tag).then(|| (u32_at(data, rec + 8), u32_at(data, rec + 12)))
    })
}

impl Face {
    fn load(data: &'static [u8]) -> Option<Face> {
        let (head, _) = table(data, b"head")?;
        let (maxp, _) = table(data, b"maxp")?;
        let (hhea, _) = table(data, b"hhea")?;
        let (hmtx, _) = table(data, b"hmtx")?;
        let (glyf, _) = table(data, b"glyf")?;
        let (loca, _) = table(data, b"loca")?;
        let cmap = table(data, b"cmap");
        Some(Face {
            data,
            upem: u16_at(data, head + 18) as f64,
            num_glyphs: u16_at(data, maxp + 4),
            num_h_metrics: u16_at(data, hhea + 34),
            hmtx,
            glyf,
            loca_long: i16_at(data, head + 50) != 0,
            loca,
            cmap,
            gpos: Gpos::read(data),
        })
    }

    fn glyph_index(&self, ch: char) -> usize {
        let Some((cmap, _)) = self.cmap else { return 0 };
        let d = self.data;
        let r = ch as usize;
        let n = u16_at(d, cmap + 2);
        let mut best: Option<(usize, u32)> = None;
        for i in 0..n {
            let rec = cmap + 4 + 8 * i;
            let (platform, encoding, off) = (u16_at(d, rec), u16_at(d, rec + 2), cmap + u32_at(d, rec + 4));
            let rank = match (platform, encoding) {
                (3, 10) => 3,
                (3, 1) => 2,
                (0, _) => 1,
                _ => continue,
            };
            if best.is_none_or(|(_, b)| rank > b) {
                best = Some((off, rank));
            }
        }
        let Some((sub, _)) = best else { return 0 };
        match u16_at(d, sub) {
            4 => {
                let seg_x2 = u16_at(d, sub + 6);
                let (end, begin, delta, range) =
                    (sub + 14, sub + 16 + seg_x2, sub + 16 + 2 * seg_x2, sub + 16 + 3 * seg_x2);
                for s in 0..seg_x2 / 2 {
                    let e = u16_at(d, end + 2 * s);
                    if r > e {
                        continue;
                    }
                    let b = u16_at(d, begin + 2 * s);
                    if r < b {
                        return 0;
                    }
                    let ro = u16_at(d, range + 2 * s);
                    let dl = u16_at(d, delta + 2 * s);
                    if ro == 0 {
                        return (r + dl) & 0xffff;
                    }
                    let g = u16_at(d, range + 2 * s + ro + 2 * (r - b));
                    return if g == 0 { 0 } else { (g + dl) & 0xffff };
                }
                0
            }
            12 => {
                for i in 0..u32_at(d, sub + 12) {
                    let g = sub + 16 + 12 * i;
                    let (s, e, id) = (u32_at(d, g), u32_at(d, g + 4), u32_at(d, g + 8));
                    if r >= s && r <= e {
                        return id + r - s;
                    }
                }
                0
            }
            _ => 0,
        }
    }

    /// The advance of glyph `g`, in font units.
    fn advance(&self, g: usize) -> Option<f64> {
        if g >= self.num_glyphs {
            return None;
        }
        let g = g.min(self.num_h_metrics.saturating_sub(1));
        Some(u16_at(self.data, self.hmtx + 4 * g) as f64)
    }

    fn glyph_data(&self, g: usize) -> Option<&'static [u8]> {
        if g >= self.num_glyphs {
            return None;
        }
        let at = |i: usize| -> usize {
            if self.loca_long { u32_at(self.data, self.loca + 4 * i) } else { 2 * u16_at(self.data, self.loca + 2 * i) }
        };
        let (i, j) = (self.glyf + at(g), self.glyf + at(g + 1));
        if j < i {
            return None;
        }
        self.data.get(i..j)
    }
}

/// One piece of a glyph's outline, in font units with y up.
#[derive(Clone, Copy, Debug)]
enum Seg {
    Move((i32, i32)),
    Line((i32, i32)),
    Quad((i32, i32), (i32, i32)),
}

fn mid(p: (i32, i32), q: (i32, i32)) -> (i32, i32) {
    ((p.0 + q.0) / 2, (p.1 + q.1) / 2)
}

fn move_seg(s: Seg, f: &dyn Fn((i32, i32)) -> (i32, i32)) -> Seg {
    match s {
        Seg::Move(a) => Seg::Move(f(a)),
        Seg::Line(a) => Seg::Line(f(a)),
        Seg::Quad(a, b) => Seg::Quad(f(a), f(b)),
    }
}

/// Reads glyph `g` into segments, as Go's `loadGlyf` does.
fn load_glyph(face: &Face, g: usize, depth: u32, out: &mut Vec<Seg>) -> Option<()> {
    let data = face.glyph_data(g)?;
    if data.is_empty() {
        return Some(());
    }
    if data.len() < 10 {
        return None;
    }
    let n_contours = i16_at(data, 0);
    if n_contours == 0 {
        return Some(());
    }
    if n_contours < 0 {
        if n_contours != -1 {
            return None;
        }
        return load_compound(face, &data[10..], depth, out);
    }
    let n_contours = n_contours as usize;
    let mut index = 10 + 2 * n_contours;
    if index > data.len() {
        return None;
    }
    let n_points = 1 + u16_at(data, index - 2);
    index += 2;
    if index > data.len() {
        return None;
    }
    index += u16_at(data, index - 2);
    if index > data.len() {
        return None;
    }
    let flag_index = index;
    // The first pass finds where the x and y coordinates start.
    let (mut xlen, mut ylen, mut i) = (0, 0, 0);
    let mut k = index;
    while i < n_points {
        let flag = *data.get(k)?;
        k += 1;
        let mut repeat = 1;
        if flag & 8 != 0 {
            repeat += usize::from(*data.get(k)?);
            k += 1;
        }
        xlen += repeat
            * if flag & 2 != 0 {
                1
            } else if flag & 16 == 0 {
                2
            } else {
                0
            };
        ylen += repeat
            * if flag & 4 != 0 {
                1
            } else if flag & 32 == 0 {
                2
            } else {
                0
            };
        i += repeat;
    }
    if i > n_points || k + xlen + ylen > data.len() {
        return None;
    }
    let mut it = Iter {
        data,
        flag_index,
        x_index: k,
        y_index: k + xlen,
        end_index: 10,
        prev_end: -1,
        final_end: n_points as i32 - 1,
        n_contours: n_contours as i32,
        c: 0,
        p: 0,
        n_pts: 0,
        x: 0,
        y: 0,
        on: false,
        flag: 0,
        repeats: 0,
        closing: false,
        closed: false,
        first_on: None,
        first_off: None,
        last_off: None,
    };
    while it.next_contour()? {
        while let Some(seg) = it.next_segment() {
            out.push(seg);
        }
    }
    Some(())
}

struct Iter<'a> {
    data: &'a [u8],
    flag_index: usize,
    x_index: usize,
    y_index: usize,
    end_index: usize,
    prev_end: i32,
    final_end: i32,
    n_contours: i32,
    c: i32,
    p: i32,
    n_pts: i32,
    x: i16,
    y: i16,
    on: bool,
    flag: u8,
    repeats: u8,
    closing: bool,
    closed: bool,
    first_on: Option<(i32, i32)>,
    first_off: Option<(i32, i32)>,
    last_off: Option<(i32, i32)>,
}

impl Iter<'_> {
    fn next_contour(&mut self) -> Option<bool> {
        if self.c == self.n_contours {
            return if self.prev_end != self.final_end { None } else { Some(false) };
        }
        self.c += 1;
        let end = u16_at(self.data, self.end_index) as i32;
        self.end_index += 2;
        if end <= self.prev_end || self.final_end < end {
            return None;
        }
        self.n_pts = end - self.prev_end;
        self.p = 0;
        self.prev_end = end;
        self.closing = false;
        self.closed = false;
        self.first_on = None;
        self.first_off = None;
        self.last_off = None;
        Some(true)
    }

    fn next_point(&mut self) -> bool {
        if self.p == self.n_pts {
            return false;
        }
        self.p += 1;
        if self.repeats > 0 {
            self.repeats -= 1;
        } else {
            self.flag = self.data[self.flag_index];
            self.flag_index += 1;
            if self.flag & 8 != 0 {
                self.repeats = self.data[self.flag_index];
                self.flag_index += 1;
            }
        }
        let f = self.flag;
        if f & 2 != 0 {
            let v = i16::from(self.data[self.x_index]);
            self.x = if f & 16 != 0 { self.x.wrapping_add(v) } else { self.x.wrapping_sub(v) };
            self.x_index += 1;
        } else if f & 16 == 0 {
            self.x = self.x.wrapping_add(u16_at(self.data, self.x_index) as u16 as i16);
            self.x_index += 2;
        }
        if f & 4 != 0 {
            let v = i16::from(self.data[self.y_index]);
            self.y = if f & 32 != 0 { self.y.wrapping_add(v) } else { self.y.wrapping_sub(v) };
            self.y_index += 1;
        } else if f & 32 == 0 {
            self.y = self.y.wrapping_add(u16_at(self.data, self.y_index) as u16 as i16);
            self.y_index += 2;
        }
        self.on = f & 1 != 0;
        true
    }

    fn close(&mut self) -> Seg {
        // first_on is always set by the time a contour closes (a contour has at least one point).
        let first_on = self.first_on.unwrap_or((0, 0));
        match (self.first_off, self.last_off) {
            (None, None) => {
                self.closed = true;
                Seg::Line(first_on)
            }
            (None, Some(l)) => {
                self.closed = true;
                Seg::Quad(l, first_on)
            }
            (Some(f), None) => {
                self.closed = true;
                Seg::Quad(f, first_on)
            }
            (Some(f), Some(l)) => {
                self.last_off = None;
                Seg::Quad(l, mid(l, f))
            }
        }
    }

    fn next_segment(&mut self) -> Option<Seg> {
        while !self.closed {
            if self.closing || !self.next_point() {
                self.closing = true;
                return Some(self.close());
            }
            let p = (i32::from(self.x), i32::from(self.y));
            if self.first_on.is_none() {
                if self.on {
                    self.first_on = Some(p);
                    return Some(Seg::Move(p));
                } else if self.first_off.is_none() {
                    self.first_off = Some(p);
                    continue;
                }
                let first_off = self.first_off.unwrap_or(p);
                let m = mid(first_off, p);
                self.first_on = Some(m);
                self.last_off = Some(p);
                return Some(Seg::Move(m));
            } else if let Some(l) = self.last_off {
                if !self.on {
                    let seg = Seg::Quad(l, mid(l, p));
                    self.last_off = Some(p);
                    return Some(seg);
                }
                self.last_off = None;
                return Some(Seg::Quad(l, p));
            } else if !self.on {
                self.last_off = Some(p);
                continue;
            } else {
                return Some(Seg::Line(p));
            }
        }
        None
    }
}

fn load_compound(face: &Face, mut data: &[u8], depth: u32, out: &mut Vec<Seg>) -> Option<()> {
    if depth + 1 >= 4 {
        return None;
    }
    struct Elem {
        glyph: usize,
        dx: i32,
        dy: i32,
        transform: Option<[i32; 4]>,
    }
    let mut elems = Vec::new();
    loop {
        if data.len() < 4 {
            return None;
        }
        let flags = u16_at(data, 0);
        let glyph = u16_at(data, 2);
        let (dx, dy);
        if flags & 1 == 0 {
            if data.len() < 6 {
                return None;
            }
            dx = i32::from(data[4] as i8);
            dy = i32::from(data[5] as i8);
            data = &data[6..];
        } else {
            if data.len() < 8 {
                return None;
            }
            dx = i16_at(data, 4);
            dy = i16_at(data, 6);
            data = &data[8..];
        }
        if flags & 2 == 0 {
            return None;
        }
        let mut transform = None;
        if flags & 8 != 0 {
            if data.len() < 2 {
                return None;
            }
            let s = i16_at(data, 0);
            transform = Some([s, 0, 0, s]);
            data = &data[2..];
        } else if flags & 0x40 != 0 {
            if data.len() < 4 {
                return None;
            }
            transform = Some([i16_at(data, 0), 0, 0, i16_at(data, 2)]);
            data = &data[4..];
        } else if flags & 0x80 != 0 {
            if data.len() < 8 {
                return None;
            }
            transform = Some([i16_at(data, 0), i16_at(data, 2), i16_at(data, 4), i16_at(data, 6)]);
            data = &data[8..];
        }
        elems.push(Elem { glyph, dx, dy, transform });
        if flags & 0x20 == 0 {
            break;
        }
    }
    for e in elems {
        let base = out.len();
        load_glyph(face, e.glyph, depth + 1, out)?;
        for s in &mut out[base..] {
            *s = match e.transform {
                None => move_seg(*s, &|(x, y)| (x + e.dx, y + e.dy)),
                Some([txx, txy, tyx, tyy]) => move_seg(*s, &|(x, y)| {
                    let half = 1_i64 << 13;
                    (
                        e.dx + ((i64::from(x) * i64::from(txx) + half) >> 14) as i32
                            + ((i64::from(y) * i64::from(tyx) + half) >> 14) as i32,
                        e.dy + ((i64::from(x) * i64::from(txy) + half) >> 14) as i32
                            + ((i64::from(y) * i64::from(tyy) + half) >> 14) as i32,
                    )
                }),
            };
        }
    }
    Some(())
}

// ---- GPOS pair kerning ----

/// The pair-adjustment subtables (GPOS lookup type 2, also inside type 9 extensions) that the font's "kern" feature
/// uses: enough to space a line as a browser does.
struct Gpos {
    d: Vec<u8>,
    subs: Vec<usize>,
    ends: Vec<usize>,
}

impl Gpos {
    fn read(font: &[u8]) -> Option<Gpos> {
        let mut g = None;
        let n = u16_at(font, 4);
        for i in 0..n {
            let rec = 12 + 16 * i;
            if font.get(rec..rec + 4)? == b"GPOS" {
                let (off, l) = (u32_at(font, rec + 8), u32_at(font, rec + 12));
                if off + l <= font.len() {
                    g = Some(&font[off..off + l]);
                }
            }
        }
        let g = g?;
        let (feature_list, lookup_list) = (u16_at(g, 6), u16_at(g, 8));
        let mut want = std::collections::BTreeSet::new();
        for i in 0..u16_at(g, feature_list) {
            let rec = feature_list + 2 + 6 * i;
            if g.get(rec..rec + 4)? != b"kern" {
                continue;
            }
            let feat = feature_list + u16_at(g, rec + 4);
            for j in 0..u16_at(g, feat + 2) {
                want.insert(u16_at(g, feat + 4 + 2 * j));
            }
        }
        let mut k = Gpos { d: g.to_vec(), subs: Vec::new(), ends: Vec::new() };
        for li in 0..u16_at(g, lookup_list) {
            if !want.contains(&li) {
                continue;
            }
            let lookup = lookup_list + u16_at(g, lookup_list + 2 + 2 * li);
            let kind = u16_at(g, lookup);
            for s in 0..u16_at(g, lookup + 4) {
                let mut sub = lookup + u16_at(g, lookup + 6 + 2 * s);
                let mut t = kind;
                if kind == 9 {
                    t = u16_at(g, sub + 2);
                    sub += u32_at(g, sub + 4);
                }
                if t == 2 {
                    k.subs.push(sub);
                }
            }
            k.ends.push(k.subs.len());
        }
        Some(k)
    }

    fn coverage_index(d: &[u8], at: usize, glyph: usize) -> Option<usize> {
        match u16_at(d, at) {
            1 => {
                let (mut lo, mut hi) = (0_i64, u16_at(d, at + 2) as i64 - 1);
                while lo <= hi {
                    let m = (lo + hi) / 2;
                    let g = u16_at(d, at + 4 + 2 * m as usize);
                    if g == glyph {
                        return Some(m as usize);
                    } else if g < glyph {
                        lo = m + 1;
                    } else {
                        hi = m - 1;
                    }
                }
                None
            }
            2 => {
                for i in 0..u16_at(d, at + 2) {
                    let r = at + 4 + 6 * i;
                    let (s, e) = (u16_at(d, r), u16_at(d, r + 2));
                    if glyph >= s && glyph <= e {
                        return Some(u16_at(d, r + 4) + glyph - s);
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn class_of(d: &[u8], at: usize, glyph: usize) -> usize {
        match u16_at(d, at) {
            1 => {
                let start = u16_at(d, at + 2);
                if glyph >= start && glyph - start < u16_at(d, at + 4) {
                    return u16_at(d, at + 6 + 2 * (glyph - start));
                }
                0
            }
            2 => {
                for i in 0..u16_at(d, at + 2) {
                    let r = at + 4 + 6 * i;
                    if glyph >= u16_at(d, r) && glyph <= u16_at(d, r + 2) {
                        return u16_at(d, r + 4);
                    }
                }
                0
            }
            _ => 0,
        }
    }

    /// The advance adjustment between glyphs `a` and `b`, in font units.
    fn pair(&self, a: usize, b: usize) -> i32 {
        let (d, mut total, mut from) = (&self.d[..], 0_i32, 0);
        for &end in &self.ends {
            for &sub in &self.subs[from..end] {
                let Some(cov) = Gpos::coverage_index(d, sub + u16_at(d, sub + 2), a) else { continue };
                let (vf1, vf2) = (u16_at(d, sub + 4), u16_at(d, sub + 6));
                let (size1, size2) = (2 * vf1.count_ones() as usize, 2 * vf2.count_ones() as usize);
                let xadv = |rec: usize| -> i32 {
                    if vf1 & 4 == 0 { 0 } else { i16_at(d, rec + 2 * (vf1 & 3).count_ones() as usize) }
                };
                if u16_at(d, sub) == 1 {
                    let set = sub + u16_at(d, sub + 10 + 2 * cov);
                    let mut found = false;
                    for i in 0..u16_at(d, set) {
                        let rec = set + 2 + i * (2 + size1 + size2);
                        if u16_at(d, rec) == b {
                            total += xadv(rec + 2);
                            found = true;
                            break;
                        }
                    }
                    if found {
                        break;
                    }
                    continue;
                }
                let c1 = Gpos::class_of(d, sub + u16_at(d, sub + 8), a);
                let c2 = Gpos::class_of(d, sub + u16_at(d, sub + 10), b);
                let n2 = u16_at(d, sub + 14);
                let rec = sub + 16 + (c1 * n2 + c2) * (size1 + size2);
                total += xadv(rec);
                break;
            }
            from = end;
        }
        total
    }
}

// ---- Words ----

/// A piece of text in one colour.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub text: String,
    pub c: Colour,
}

/// A run of text.
pub(crate) fn run(text: &str, c: Colour) -> Run {
    Run { text: text.to_string(), c }
}

fn glyph_path(segs: &[Seg], ox: f64, oy: f64, k: f64) -> Path {
    let p = |a: (i32, i32)| -> Pt { pt(ox + f64::from(a.0) * k, oy + f64::from(-a.1) * k) };
    let mut out = Path::default();
    let mut b: Option<crate::geom::Builder> = None;
    for s in segs {
        match *s {
            Seg::Move(a) => {
                if let Some(b) = b.take() {
                    out.subs.extend(b.path().subs);
                }
                b = Some(start(p(a)));
            }
            Seg::Line(a) => {
                if let Some(b) = b.as_mut() {
                    b.line(p(a));
                }
            }
            Seg::Quad(c, a) => {
                if let Some(b) = b.as_mut() {
                    b.quad(p(c), p(a));
                }
            }
        }
    }
    if let Some(b) = b {
        out.subs.extend(b.path().subs);
    }
    out
}

/// Lays runs on one line, the baseline at `y` and starting at `x`, `size` px to the em, and returns them as layers and
/// the line's width. `bold` picks the brand weight and its tracking.
pub(crate) fn text_art(runs: &[Run], x: f64, y: f64, size: f64, bold: bool) -> (Vec<Layer>, f64) {
    static BOLD_FACE: OnceLock<Option<Face>> = OnceLock::new();
    static REGULAR_FACE: OnceLock<Option<Face>> = OnceLock::new();
    let (cell, data, track) = if bold { (&BOLD_FACE, BOLD, WORDMARK_TRACKING) } else { (&REGULAR_FACE, REGULAR, 0.0) };
    let Some(face) = cell.get_or_init(|| Face::load(data)) else { return (Vec::new(), 0.0) };
    let k = size / face.upem;
    let mut pen = 0.0;
    let mut prev = 0;
    let mut first = true;
    let mut layers = Vec::new();
    for r in runs {
        let mut p = Path::default();
        for ch in r.text.chars() {
            let gi = face.glyph_index(ch);
            if !first {
                pen += f64::from(face.gpos.as_ref().map_or(0, |g| g.pair(prev, gi)));
                pen += track * face.upem;
            }
            let mut segs = Vec::new();
            if load_glyph(face, gi, 0, &mut segs).is_some() {
                p = p.add(&[glyph_path(&segs, x + pen * k, y, k)]);
            }
            pen += face.advance(gi).unwrap_or(0.0);
            prev = gi;
            first = false;
        }
        layers.push(Layer { path: p, paint: fill(r.c) });
    }
    (layers, pen * k)
}

/// How wide `text_art` would draw the runs.
pub(crate) fn text_width(runs: &[Run], size: f64, bold: bool) -> f64 {
    text_art(runs, 0.0, 0.0, size, bold).1
}
