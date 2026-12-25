//! A block of 32-bit pixels with clipped drawing primitives and text in the
//! 8x16 VGA ROM font that the bootloader saved.
use alloc::{vec, vec::Vec};

pub const CW: i32 = 8; // glyph width
pub const CH: i32 = 16; // glyph height

static mut FONT: *const [u8; 4096] = core::ptr::null();

pub fn set_font(f: &'static [u8; 4096]) {
    unsafe { FONT = f }
}

pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
}

impl Canvas {
    pub fn new(w: i32, h: i32, color: u32) -> Canvas {
        Canvas { w, h, px: vec![color; (w * h) as usize] }
    }

    #[inline]
    pub fn pixel(&mut self, x: i32, y: i32, c: u32) {
        if x >= 0 && y >= 0 && x < self.w && y < self.h {
            self.px[(y * self.w + x) as usize] = c;
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = ((x + w).min(self.w), (y + h).min(self.h));
        for yy in y0..y1 {
            let row = (yy * self.w) as usize;
            self.px[row + x0 as usize..row + x1.max(x0) as usize].fill(c);
        }
    }

    pub fn clear(&mut self, c: u32) {
        self.px.fill(c);
    }

    pub fn hline(&mut self, x: i32, y: i32, w: i32, c: u32) {
        self.fill(x, y, w, 1, c);
    }

    pub fn vline(&mut self, x: i32, y: i32, h: i32, c: u32) {
        self.fill(x, y, 1, h, c);
    }

    /// One pixel outline.
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        self.hline(x, y, w, c);
        self.hline(x, y + h - 1, w, c);
        self.vline(x, y, h, c);
        self.vline(x + w - 1, y, h, c);
    }

    pub fn glyph(&mut self, x: i32, y: i32, ch: u8, c: u32) {
        let font = unsafe { &*FONT };
        for row in 0..16 {
            let bits = font[ch as usize * 16 + row as usize];
            if bits == 0 {
                continue;
            }
            for col in 0..8 {
                if bits & (0x80 >> col) != 0 {
                    self.pixel(x + col, y + row, c);
                }
            }
        }
    }

    /// Draws ASCII text and returns the x just past it.
    pub fn text(&mut self, mut x: i32, y: i32, s: &str, c: u32) -> i32 {
        for b in s.bytes() {
            self.glyph(x, y, b, c);
            x += CW;
        }
        x
    }

    /// Text drawn twice, one pixel apart, for headings.
    pub fn bold(&mut self, x: i32, y: i32, s: &str, c: u32) -> i32 {
        self.text(x + 1, y, s, c);
        self.text(x, y, s, c) + 1
    }

    /// Copies `src` to (x, y), clipped.
    pub fn blit(&mut self, src: &Canvas, x: i32, y: i32) {
        let x0 = x.max(0);
        let x1 = (x + src.w).min(self.w);
        if x1 <= x0 {
            return;
        }
        for sy in 0..src.h {
            let dy = y + sy;
            if dy < 0 || dy >= self.h {
                continue;
            }
            let s = (sy * src.w + (x0 - x)) as usize;
            let d = (dy * self.w + x0) as usize;
            let n = (x1 - x0) as usize;
            self.px[d..d + n].copy_from_slice(&src.px[s..s + n]);
        }
    }

    /// Draws a pixel-art picture (see icons.rs) scaled by `scale`.
    pub fn picture(&mut self, x: i32, y: i32, art: &[&str], scale: i32) {
        for (r, line) in art.iter().enumerate() {
            for (col, ch) in line.bytes().enumerate() {
                let c = match ch {
                    b'#' => super::INK,
                    b'o' => super::ACCENT,
                    b'+' => super::LIGHT,
                    b'-' => super::GRAY,
                    b'w' => super::WHITE,
                    _ => continue,
                };
                self.fill(x + col as i32 * scale, y + r as i32 * scale, scale, scale, c);
            }
        }
    }
}
