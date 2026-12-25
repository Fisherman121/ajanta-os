//! PNG decoding: chunks, inflate, scanline filters and pixel formats.
//!
//! Supports every colour type at bit depths 1 to 16, transparency
//! (alpha channels and tRNS), and Adam7 interlacing.
use super::{inflate, Image};
use alloc::vec::Vec;

const SIG: [u8; 8] = [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1A, b'\n'];

pub fn is_png(data: &[u8]) -> bool {
    data.starts_with(&SIG)
}

fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// The Paeth predictor: whichever of left, up and upper-left is closest
/// to left + up - upper-left.
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = a as i16 + b as i16 - c as i16;
    let (pa, pb, pc) = ((p - a as i16).abs(), (p - b as i16).abs(), (p - c as i16).abs());
    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
}

/// Undoes the per-row filters in place. `bpp` is bytes per pixel (at
/// least 1), `stride` the bytes in a row without its filter byte.
fn unfilter(data: &mut [u8], rows: usize, stride: usize, bpp: usize) -> Result<(), &'static str> {
    for y in 0..rows {
        let row = y * (stride + 1);
        let kind = data[row];
        for x in 0..stride {
            let i = row + 1 + x;
            let a = if x >= bpp { data[i - bpp] } else { 0 };
            let b = if y > 0 { data[i - stride - 1] } else { 0 };
            let c = if y > 0 && x >= bpp { data[i - stride - 1 - bpp] } else { 0 };
            data[i] = data[i].wrapping_add(match kind {
                0 => 0,
                1 => a,
                2 => b,
                3 => ((a as u16 + b as u16) / 2) as u8,
                4 => paeth(a, b, c),
                _ => return Err("bad filter type"),
            });
        }
    }
    Ok(())
}

struct Format {
    color: u8,
    depth: u8,
    palette: Vec<u32>,
    trns: Option<[u16; 3]>, // the transparent grey or RGB value
}

impl Format {
    fn channels(&self) -> usize {
        match self.color { 0 => 1, 2 => 3, 3 => 1, 4 => 2, _ => 4 }
    }

    fn bits_per_pixel(&self) -> usize {
        self.channels() * self.depth as usize
    }

    /// Reads sample `i` of a row: unpacking bits below 8, the high byte
    /// of 16-bit samples, and the raw value for palette indices.
    fn sample(&self, row: &[u8], i: usize) -> (u8, u16) {
        match self.depth {
            16 => {
                let v = u16::from_be_bytes([row[i * 2], row[i * 2 + 1]]);
                ((v >> 8) as u8, v)
            }
            8 => (row[i], row[i] as u16),
            d => {
                let bit = i * d as usize;
                let raw = (row[bit / 8] >> (8 - d as usize - bit % 8)) & ((1 << d) - 1);
                let scaled = if self.color == 3 { raw } else { (raw as u16 * 255 / ((1 << d) - 1)) as u8 };
                (scaled, raw as u16)
            }
        }
    }

    fn pixel(&self, row: &[u8], x: usize) -> u32 {
        let n = self.channels();
        let s = |c: usize| self.sample(row, x * n + c);
        let argb = |a: u8, r: u8, g: u8, b: u8| (a as u32) << 24 | (r as u32) << 16 | (g as u32) << 8 | b as u32;
        match self.color {
            0 => {
                let (v, raw) = s(0);
                let a = if self.trns.is_some_and(|t| t[0] == raw) { 0 } else { 255 };
                argb(a, v, v, v)
            }
            2 => {
                let ((r, rr), (g, gr), (b, br)) = (s(0), s(1), s(2));
                let a = if self.trns == Some([rr, gr, br]) { 0 } else { 255 };
                argb(a, r, g, b)
            }
            3 => self.palette.get(s(0).0 as usize).copied().unwrap_or(0xFF00_0000),
            4 => {
                let (v, a) = (s(0).0, s(1).0);
                argb(a, v, v, v)
            }
            _ => argb(s(3).0, s(0).0, s(1).0, s(2).0),
        }
    }
}

/// Adam7 passes: start x, start y, step x, step y.
const ADAM7: [(usize, usize, usize, usize); 7] =
    [(0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4), (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2)];

pub fn decode(data: &[u8]) -> Result<Image, &'static str> {
    if !is_png(data) {
        return Err("not a PNG file");
    }
    let (mut w, mut h, mut interlace) = (0usize, 0usize, 0u8);
    let mut fmt = Format { color: 0, depth: 8, palette: Vec::new(), trns: None };
    let mut idat = Vec::new();
    let mut p = 8;
    while p + 12 <= data.len() {
        let len = be32(&data[p..]) as usize;
        let kind = &data[p + 4..p + 8];
        let body = data.get(p + 8..p + 8 + len).ok_or("chunk cut short")?;
        match kind {
            b"IHDR" if len >= 13 => {
                w = be32(body) as usize;
                h = be32(&body[4..]) as usize;
                fmt.depth = body[8];
                fmt.color = body[9];
                interlace = body[12];
                let ok = match fmt.color {
                    0 => matches!(fmt.depth, 1 | 2 | 4 | 8 | 16),
                    3 => matches!(fmt.depth, 1 | 2 | 4 | 8),
                    2 | 4 | 6 => matches!(fmt.depth, 8 | 16),
                    _ => false,
                };
                if !ok {
                    return Err("unsupported PNG pixel format");
                }
            }
            b"PLTE" => {
                fmt.palette = body.chunks_exact(3).map(|c| 0xFF00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32).collect();
            }
            b"tRNS" => match fmt.color {
                3 => {
                    for (i, &a) in body.iter().enumerate() {
                        if let Some(c) = fmt.palette.get_mut(i) {
                            *c = (*c & 0xFF_FFFF) | (a as u32) << 24;
                        }
                    }
                }
                0 if len >= 2 => fmt.trns = Some([u16::from_be_bytes([body[0], body[1]]), 0, 0]),
                2 if len >= 6 => {
                    let v = |i: usize| u16::from_be_bytes([body[i], body[i + 1]]);
                    fmt.trns = Some([v(0), v(2), v(4)]);
                }
                _ => {}
            },
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        p += 12 + len;
    }
    if w == 0 || h == 0 || w > 4096 || h > 4096 || w * h > 1 << 22 {
        return Err("image too large or empty");
    }
    let bpp_bits = fmt.bits_per_pixel();
    let bpp = bpp_bits.div_ceil(8);
    let mut px = alloc::vec![0u32; w * h];
    if interlace == 0 {
        let stride = (w * bpp_bits).div_ceil(8);
        let mut raw = inflate::zlib(&idat, (stride + 1) * h)?;
        if raw.len() < (stride + 1) * h {
            return Err("image data cut short");
        }
        unfilter(&mut raw, h, stride, bpp)?;
        for y in 0..h {
            let row = &raw[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
            for x in 0..w {
                px[y * w + x] = fmt.pixel(row, x);
            }
        }
    } else {
        // Seven smaller images, each a regular grid of the pixels.
        let sizes: Vec<(usize, usize)> = ADAM7.iter()
            .map(|&(x0, y0, dx, dy)| ((w + dx - 1 - x0) / dx, (h + dy - 1 - y0) / dy))
            .collect();
        let total: usize = sizes.iter().filter(|s| s.0 > 0).map(|&(pw, ph)| ((pw * bpp_bits).div_ceil(8) + 1) * ph).sum();
        let mut raw = inflate::zlib(&idat, total)?;
        if raw.len() < total {
            return Err("image data cut short");
        }
        let mut off = 0;
        for (pass, &(pw, ph)) in sizes.iter().enumerate() {
            if pw == 0 || ph == 0 {
                continue;
            }
            let stride = (pw * bpp_bits).div_ceil(8);
            let part = &mut raw[off..off + (stride + 1) * ph];
            unfilter(part, ph, stride, bpp)?;
            let (x0, y0, dx, dy) = ADAM7[pass];
            for y in 0..ph {
                let row = &part[y * (stride + 1) + 1..(y + 1) * (stride + 1)];
                for x in 0..pw {
                    px[(y0 + y * dy) * w + x0 + x * dx] = fmt.pixel(row, x);
                }
            }
            off += (stride + 1) * ph;
        }
    }
    Ok(Image { w, h, px })
}

fn crc32(parts: &[&[u8]]) -> u32 {
    let mut c = !0u32;
    for part in parts {
        for &b in *part {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 };
            }
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
}

/// Encodes 0xRRGGBB pixels as an 8-bit RGB PNG. Each row uses the Sub
/// filter, which turns runs of one colour into runs of zeros for the
/// compressor.
pub fn encode(w: usize, h: usize, px: &[u32]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(h * (w * 3 + 1));
    for row in px.chunks(w).take(h) {
        raw.push(1); // Sub
        let mut left = [0u8; 3];
        for &p in row {
            let rgb = [(p >> 16) as u8, (p >> 8) as u8, p as u8];
            for k in 0..3 {
                raw.push(rgb[k].wrapping_sub(left[k]));
            }
            left = rgb;
        }
    }
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]); // 8 bits, RGB, deflate, no interlace
    let mut out = SIG.to_vec();
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &super::deflate::zlib(&raw));
    chunk(&mut out, b"IEND", &[]);
    out
}
