//! Image files: PNG, baseline JPEG and PPM, decoded from scratch.
pub mod deflate;
pub mod inflate;
pub mod jpeg;
pub mod png;

use alloc::vec::Vec;

/// Decoded pixels, 0xAARRGGBB, row by row.
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

pub fn decode(data: &[u8]) -> Result<Image, &'static str> {
    if png::is_png(data) {
        png::decode(data)
    } else if jpeg::is_jpeg(data) {
        jpeg::decode(data)
    } else if data.starts_with(b"P6") {
        ppm(data)
    } else {
        Err("not an image Ajanta can read (PNG, JPEG or PPM)")
    }
}

/// PPM (P6), the format Paint saves: a text header, then RGB bytes.
fn ppm(data: &[u8]) -> Result<Image, &'static str> {
    let mut fields = [0usize; 3];
    let mut i = 2;
    for f in fields.iter_mut() {
        while i < data.len() && data[i].is_ascii_whitespace() {
            i += 1;
        }
        let start = i;
        while i < data.len() && data[i].is_ascii_digit() {
            i += 1;
        }
        *f = core::str::from_utf8(&data[start..i]).ok().and_then(|s| s.parse().ok()).ok_or("bad PPM header")?;
    }
    let [w, h, max] = fields;
    let body = data.get(i + 1..).ok_or("bad PPM header")?;
    if max != 255 || w == 0 || h == 0 || w * h > 1 << 22 || body.len() < w * h * 3 {
        return Err("unsupported PPM file");
    }
    let px = body.chunks_exact(3).take(w * h).map(|p| 0xFF00_0000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect();
    Ok(Image { w, h, px })
}

/// Blends `src` over `dst` by `a` (0 to 255).
pub fn blend(dst: u32, src: u32, a: u32) -> u32 {
    let mix = |s: u32| ((src >> s & 0xFF) * a + (dst >> s & 0xFF) * (255 - a)) / 255 << s;
    mix(16) | mix(8) | mix(0)
}

impl Image {
    /// The size that fits within `max_w` by `max_h` keeping the shape,
    /// never larger than the image itself.
    pub fn fit(&self, max_w: usize, max_h: usize) -> (usize, usize) {
        if self.w <= max_w && self.h <= max_h {
            return (self.w, self.h);
        }
        if self.w * max_h > self.h * max_w {
            (max_w, (self.h * max_w / self.w).max(1))
        } else {
            ((self.w * max_h / self.h).max(1), max_h)
        }
    }

    /// Draws the image scaled to `dw` by `dh` at (x, y), averaging the
    /// source pixels under each target pixel when shrinking, and blending
    /// transparent pixels over what is already there.
    pub fn draw(&self, c: &mut crate::gui::canvas::Canvas, x: i32, y: i32, dw: usize, dh: usize) {
        for ty in 0..dh {
            let py = y + ty as i32;
            if py < 0 || py >= c.h {
                continue;
            }
            let (sy0, sy1) = (ty * self.h / dh, ((ty + 1) * self.h / dh).max(ty * self.h / dh + 1));
            for tx in 0..dw {
                let px = x + tx as i32;
                if px < 0 || px >= c.w {
                    continue;
                }
                let (sx0, sx1) = (tx * self.w / dw, ((tx + 1) * self.w / dw).max(tx * self.w / dw + 1));
                // Sample at most a 4x4 grid of the box to keep this quick.
                let (stepx, stepy) = ((sx1 - sx0).div_ceil(4), (sy1 - sy0).div_ceil(4));
                let (mut a, mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32, 0u32);
                for sy in (sy0..sy1).step_by(stepy) {
                    for sx in (sx0..sx1).step_by(stepx) {
                        let p = self.px[sy * self.w + sx];
                        let pa = p >> 24;
                        a += pa;
                        r += (p >> 16 & 0xFF) * pa;
                        g += (p >> 8 & 0xFF) * pa;
                        b += (p & 0xFF) * pa;
                        n += 1;
                    }
                }
                if a == 0 {
                    continue;
                }
                let src = (r / a) << 16 | (g / a) << 8 | b / a;
                let i = (py * c.w + px) as usize;
                c.px[i] = blend(c.px[i], src, a / n);
            }
        }
    }
}
