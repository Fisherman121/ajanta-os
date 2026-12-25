//! Baseline JPEG decoding: markers, Huffman-coded coefficients, the
//! inverse DCT and colour conversion.
//!
//! Handles 8-bit sequential (baseline and extended Huffman) files with
//! one or three components, any sampling factors, and restart markers.
//! Progressive files, which some cameras and sites produce, are refused
//! with a message rather than decoded wrongly.
use super::Image;
use alloc::vec::Vec;

/// Maps the order coefficients are stored in (a zig-zag from the top
/// left) to their place in the 8x8 block.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28,
    35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// cos(k * pi / 16) for k = 0..31, times 8192.
const COS: [i32; 32] = [
    8192, 8035, 7568, 6811, 5793, 4551, 3135, 1598, 0, -1598, -3135, -4551, -5793, -6811, -7568, -8035,
    -8192, -8035, -7568, -6811, -5793, -4551, -3135, -1598, 0, 1598, 3135, 4551, 5793, 6811, 7568, 8035,
];

/// A Huffman table as the standard describes it: for each code length,
/// the largest code of that length and where its symbols start.
#[derive(Clone)]
struct Huffman {
    maxcode: [i32; 18],
    valptr: [i32; 17],
    mincode: [i32; 17],
    values: Vec<u8>,
}

impl Huffman {
    fn new(counts: &[u8; 16], values: Vec<u8>) -> Huffman {
        let mut h = Huffman { maxcode: [-1; 18], valptr: [0; 17], mincode: [0; 17], values };
        let (mut code, mut k) = (0i32, 0i32);
        for len in 1..=16 {
            let n = counts[len - 1] as i32;
            if n > 0 {
                h.valptr[len] = k;
                h.mincode[len] = code;
                code += n;
                k += n;
                h.maxcode[len] = code - 1;
            }
            code <<= 1;
        }
        h.maxcode[17] = i32::MAX;
        h
    }
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u32,
    n: u32,
}

impl Bits<'_> {
    fn bit(&mut self) -> u32 {
        if self.n == 0 {
            let mut b = 0;
            if self.pos < self.data.len() {
                b = self.data[self.pos];
                if b == 0xFF {
                    let next = self.data.get(self.pos + 1).copied().unwrap_or(0);
                    if next == 0 {
                        self.pos += 2; // a stuffed zero after a real 0xFF
                    } else {
                        b = 0; // a marker: feed zeros, do not move past it
                    }
                } else {
                    self.pos += 1;
                }
            }
            self.acc = b as u32;
            self.n = 8;
        }
        self.n -= 1;
        (self.acc >> self.n) & 1
    }

    fn bits(&mut self, count: u32) -> i32 {
        let mut v = 0;
        for _ in 0..count {
            v = v << 1 | self.bit() as i32;
        }
        v
    }

    fn decode(&mut self, h: &Huffman) -> Result<u8, &'static str> {
        let mut code = self.bit() as i32;
        for len in 1..=16 {
            if code <= h.maxcode[len] {
                let i = h.valptr[len] + code - h.mincode[len];
                return h.values.get(i as usize).copied().ok_or("bad Huffman code");
            }
            code = code << 1 | self.bit() as i32;
        }
        Err("bad Huffman code")
    }

    /// A value of `size` bits; the top half of the range is positive.
    fn extend(&mut self, size: u32) -> i32 {
        if size == 0 {
            return 0;
        }
        let v = self.bits(size);
        if v < 1 << (size - 1) { v - (1 << size) + 1 } else { v }
    }

    /// Skips to the byte after the next RSTn marker.
    fn restart(&mut self) {
        self.n = 0;
        while self.pos + 1 < self.data.len() && !(self.data[self.pos] == 0xFF && (0xD0..=0xD7).contains(&self.data[self.pos + 1])) {
            self.pos += 1;
        }
        self.pos += 2;
    }
}

struct Component {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    td: usize,
    ta: usize,
    pred: i32,
    /// Decoded samples for the whole image at this component's resolution.
    plane: Vec<u8>,
    pw: usize,
}

/// Inverse DCT of one block, two passes of the separable 1-D transform
/// in fixed point, then level shift and clamp to 0..255.
fn idct(block: &[i32; 64], out: &mut [u8], stride: usize) {
    let mut tmp = [0i32; 64];
    for y in 0..8 {
        for x in 0..8 {
            let mut s = 0i64;
            for u in 0..8 {
                let c = if u == 0 { 5793 } else { COS[((2 * x + 1) * u) % 32] }; // C(0) = 1/sqrt(2)
                s += block[y * 8 + u] as i64 * c as i64;
            }
            tmp[y * 8 + x] = (s >> 13) as i32;
        }
    }
    for x in 0..8 {
        for y in 0..8 {
            let mut s = 0i64;
            for v in 0..8 {
                let c = if v == 0 { 5793 } else { COS[((2 * y + 1) * v) % 32] };
                s += tmp[v * 8 + x] as i64 * c as i64;
            }
            // The two passes together divide by 4, as the formula has.
            let val = ((s >> 13) + 2) / 4 + 128;
            out[y * stride + x] = val.clamp(0, 255) as u8;
        }
    }
}

pub fn is_jpeg(data: &[u8]) -> bool {
    data.starts_with(&[0xFF, 0xD8])
}

pub fn decode(data: &[u8]) -> Result<Image, &'static str> {
    if !is_jpeg(data) {
        return Err("not a JPEG file");
    }
    let mut qt = [[0i32; 64]; 4];
    let mut dc: [Option<Huffman>; 4] = [None, None, None, None];
    let mut ac: [Option<Huffman>; 4] = [None, None, None, None];
    let mut comps: Vec<Component> = Vec::new();
    let (mut w, mut h, mut restart) = (0usize, 0usize, 0usize);
    let mut p = 2;
    loop {
        // Find the next marker.
        while p < data.len() && data[p] != 0xFF {
            p += 1;
        }
        while p < data.len() && data[p] == 0xFF {
            p += 1;
        }
        if p + 2 >= data.len() {
            return Err("no image data");
        }
        let marker = data[p];
        let len = u16::from_be_bytes([data[p + 1], data[p + 2]]) as usize;
        let seg = data.get(p + 3..p + 1 + len).ok_or("segment cut short")?;
        match marker {
            0xDB => {
                let mut s = seg;
                while !s.is_empty() {
                    let (precise, id) = (s[0] >> 4, (s[0] & 3) as usize);
                    let n = if precise == 1 { 128 } else { 64 };
                    let body = s.get(1..1 + n).ok_or("bad quantisation table")?;
                    for k in 0..64 {
                        let v = if precise == 1 { (body[2 * k] as i32) << 8 | body[2 * k + 1] as i32 } else { body[k] as i32 };
                        qt[id][ZIGZAG[k]] = v;
                    }
                    s = &s[1 + n..];
                }
            }
            0xC0 | 0xC1 => {
                if seg[0] != 8 {
                    return Err("only 8-bit JPEG is supported");
                }
                h = u16::from_be_bytes([seg[1], seg[2]]) as usize;
                w = u16::from_be_bytes([seg[3], seg[4]]) as usize;
                let n = seg[5] as usize;
                if n != 1 && n != 3 {
                    return Err("only greyscale and colour JPEG are supported");
                }
                for i in 0..n {
                    let c = &seg[6 + i * 3..9 + i * 3];
                    let (hs, vs) = ((c[1] >> 4) as usize, (c[1] & 15) as usize);
                    if !(1..=2).contains(&hs) || !(1..=2).contains(&vs) {
                        return Err("unsupported sampling");
                    }
                    comps.push(Component { id: c[0], h: hs, v: vs, tq: (c[2] & 3) as usize, td: 0, ta: 0, pred: 0, plane: Vec::new(), pw: 0 });
                }
            }
            0xC2 | 0xC6 | 0xCA => return Err("progressive JPEG is not supported"),
            0xC3 | 0xC5 | 0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => return Err("this kind of JPEG is not supported"),
            0xC4 => {
                let mut s = seg;
                while s.len() > 17 {
                    let (class, id) = (s[0] >> 4, (s[0] & 3) as usize);
                    let counts: [u8; 16] = s[1..17].try_into().unwrap();
                    let total: usize = counts.iter().map(|&c| c as usize).sum();
                    let values = s.get(17..17 + total).ok_or("bad Huffman table")?.to_vec();
                    let t = Some(Huffman::new(&counts, values));
                    if class == 0 { dc[id] = t } else { ac[id] = t }
                    s = &s[17 + total..];
                }
            }
            0xDD => restart = u16::from_be_bytes([seg[0], seg[1]]) as usize,
            0xDA => {
                let n = seg[0] as usize;
                for i in 0..n {
                    let (id, t) = (seg[1 + i * 2], seg[2 + i * 2]);
                    let c = comps.iter_mut().find(|c| c.id == id).ok_or("scan names an unknown component")?;
                    c.td = (t >> 4) as usize & 3;
                    c.ta = (t & 15) as usize & 3;
                }
                p += 1 + len;
                break;
            }
            0xD9 => return Err("no image data"),
            _ => {}
        }
        p += 1 + len;
    }
    if w == 0 || h == 0 || w * h > 1 << 22 || comps.is_empty() {
        return Err("image too large or empty");
    }
    let hmax = comps.iter().map(|c| c.h).max().unwrap();
    let vmax = comps.iter().map(|c| c.v).max().unwrap();
    let (mcux, mcuy) = (w.div_ceil(8 * hmax), h.div_ceil(8 * vmax));
    for c in comps.iter_mut() {
        c.pw = mcux * c.h * 8;
        c.plane = alloc::vec![0u8; c.pw * mcuy * c.v * 8];
    }
    for c in &comps {
        if dc[c.td].is_none() || ac[c.ta].is_none() {
            return Err("missing Huffman table");
        }
    }

    let mut bits = Bits { data: &data[p..], pos: 0, acc: 0, n: 0 };
    let mut block = [0i32; 64];
    let mut count = 0;
    for my in 0..mcuy {
        for mx in 0..mcux {
            if restart > 0 && count > 0 && count % restart == 0 {
                bits.restart();
                for c in comps.iter_mut() {
                    c.pred = 0;
                }
            }
            count += 1;
            for c in comps.iter_mut() {
                let (dct, act) = (dc[c.td].as_ref().unwrap(), ac[c.ta].as_ref().unwrap());
                let q = &qt[c.tq];
                for by in 0..c.v {
                    for bx in 0..c.h {
                        block.fill(0);
                        let s = bits.decode(dct)? as u32;
                        c.pred += bits.extend(s);
                        block[0] = c.pred * q[0];
                        let mut k = 1;
                        while k < 64 {
                            let rs = bits.decode(act)?;
                            let (r, s) = ((rs >> 4) as usize, (rs & 15) as u32);
                            if s == 0 {
                                if r != 15 {
                                    break; // end of block
                                }
                                k += 16;
                                continue;
                            }
                            k += r;
                            if k > 63 {
                                return Err("bad coefficient run");
                            }
                            let z = ZIGZAG[k];
                            block[z] = bits.extend(s) * q[z];
                            k += 1;
                        }
                        let x = (mx * c.h + bx) * 8;
                        let y = (my * c.v + by) * 8;
                        let stride = c.pw;
                        idct(&block, &mut c.plane[y * stride + x..], stride);
                    }
                }
            }
        }
    }

    // Colour conversion, upsampling the smaller planes by repetition.
    let mut px = alloc::vec![0u32; w * h];
    for y in 0..h {
        for x in 0..w {
            let sample = |c: &Component| c.plane[(y * c.v / vmax) * c.pw + x * c.h / hmax] as i32;
            px[y * w + x] = if comps.len() == 1 {
                let v = sample(&comps[0]) as u32;
                0xFF00_0000 | v << 16 | v << 8 | v
            } else {
                let (yy, cb, cr) = (sample(&comps[0]), sample(&comps[1]) - 128, sample(&comps[2]) - 128);
                // ITU-R BT.601 in 16.16 fixed point.
                let r = (yy + ((91881 * cr) >> 16)).clamp(0, 255) as u32;
                let g = (yy - ((22554 * cb + 46802 * cr) >> 16)).clamp(0, 255) as u32;
                let b = (yy + ((116130 * cb) >> 16)).clamp(0, 255) as u32;
                0xFF00_0000 | r << 16 | g << 8 | b
            };
        }
    }
    Ok(Image { w, h, px })
}
