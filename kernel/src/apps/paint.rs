//! Paint: draw with the mouse or a finger, save as a PPM image on AjFS.
use crate::fs;
use crate::gui::canvas::Canvas;
use crate::gui::ui::{self, Button, BAR};
use crate::gui::wm::{Event, Win};
use crate::gui::*;
use alloc::{format, string::String, vec::Vec};

const PW: i32 = 480;
const PH: i32 = 300;
const PAD: i32 = 8;
const COLORS: [u32; 8] = [INK, GRAY, LIGHT, WHITE, ACCENT, 0x2E3F6E, 0x4D6B3C, 0xC9962E];
const SIZES: [i32; 3] = [2, 5, 11];

pub fn open(path: Option<String>) {
    crate::task::spawn("paint", move || run(path));
}

/// PPM (P6): a short text header, then 3 bytes per pixel.
fn encode(p: &Canvas) -> Vec<u8> {
    let mut out = format!("P6\n{} {}\n255\n", p.w, p.h).into_bytes();
    for px in &p.px {
        out.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
    }
    out
}

fn decode(data: &[u8], into: &mut Canvas) -> bool {
    // Header: "P6", width, height, max value, each separated by whitespace.
    let mut fields = Vec::new();
    let mut i = 0;
    while fields.len() < 4 && i < data.len() {
        while i < data.len() && data[i].is_ascii_whitespace() { i += 1 }
        let start = i;
        while i < data.len() && !data[i].is_ascii_whitespace() { i += 1 }
        fields.push(core::str::from_utf8(&data[start..i]).unwrap_or(""));
    }
    i += 1;
    let num = |s: &str| s.parse::<i32>().unwrap_or(0);
    if fields.len() < 4 || fields[0] != "P6" || num(fields[1]) != into.w || num(fields[2]) != into.h || num(fields[3]) != 255 {
        return false;
    }
    let body = &data[i.min(data.len())..];
    if body.len() < (into.w * into.h * 3) as usize {
        return false;
    }
    for (n, px) in into.px.iter_mut().enumerate() {
        *px = (body[n * 3] as u32) << 16 | (body[n * 3 + 1] as u32) << 8 | body[n * 3 + 2] as u32;
    }
    true
}

fn dab(p: &mut Canvas, x: i32, y: i32, size: i32, c: u32) {
    p.fill(x - size / 2, y - size / 2, size, size, c);
}

/// Bresenham line made of square dabs.
fn stroke(p: &mut Canvas, (x0, y0): (i32, i32), (x1, y1): (i32, i32), size: i32, c: u32) {
    let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
    let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
    let (mut x, mut y, mut err) = (x0, y0, dx + dy);
    loop {
        dab(p, x, y, size, c);
        if x == x1 && y == y1 { break }
        let e2 = 2 * err;
        if e2 >= dy { err += dy; x += sx }
        if e2 <= dx { err += dx; y += sy }
    }
}

pub fn run(path: Option<String>) {
    let path = path.unwrap_or_else(|| String::from("/home/guest/drawing.ppm"));
    let win = Win::new("Paint", PW + PAD * 2, PH + BAR + PAD * 2 + 20);
    let mut pic = Canvas::new(PW, PH, WHITE);
    let mut note = match fs::read(&path) {
        Ok(data) if decode(&data, &mut pic) => format!("Opened {}", path),
        Ok(_) => format!("{} is not a {}x{} PPM image", path, PW, PH),
        Err(_) => String::from("Draw with the mouse or a finger"),
    };
    let [save, clear] = Button::row(PW + PAD * 2 - 112, 4, ["Save", "Clear"]);
    let (ox, oy) = (PAD, BAR + PAD);
    let mut color = 0;
    let mut size = 1;
    let mut last: Option<(i32, i32)> = None;
    let mut title = String::new();
    let mut modified = false;
    loop {
        let t = format!("{}{} - Paint", fs::path::split(&path).1, if modified { " *" } else { "" });
        if t != title { win.set_title(&t); title = t; }
        win.draw(|c| {
            c.clear(PAPER);
            ui::toolbar(c);
            for (i, col) in COLORS.iter().enumerate() {
                let x = PAD + i as i32 * 24;
                c.fill(x, 5, 20, 20, *col);
                c.rect(x, 5, 20, 20, INK);
                if i == color {
                    c.rect(x - 2, 3, 24, 24, ACCENT);
                }
            }
            for (i, s) in SIZES.iter().enumerate() {
                let x = PAD + 8 * 24 + 12 + i as i32 * 26;
                c.fill(x, 5, 22, 20, if i == size { ACCENT_SOFT } else { WHITE });
                c.rect(x, 5, 22, 20, INK);
                c.fill(x + 11 - s / 2, 15 - s / 2, *s, *s, INK);
            }
            save.draw(c, modified);
            clear.draw(c, true);
            c.blit(&pic, ox, oy);
            c.rect(ox - 1, oy - 1, PW + 2, PH + 2, INK);
            ui::status(c, &note);
        });
        let Some(ev) = win.wait(1000) else { continue };
        match ev {
            Event::Close => return,
            Event::Down { x, y, .. } => {
                if y < BAR {
                    if save.hit(x, y) {
                        note = match fs::write(&path, &encode(&pic)) {
                            Ok(()) => { modified = false; format!("Saved {} ({} KB)", path, PW * PH * 3 / 1024) }
                            Err(e) => format!("Could not save: {}", e),
                        };
                    } else if clear.hit(x, y) {
                        pic.clear(WHITE);
                        modified = true;
                    } else if (PAD..PAD + 8 * 24).contains(&x) {
                        color = ((x - PAD) / 24) as usize;
                    } else {
                        let sx = PAD + 8 * 24 + 12;
                        if x >= sx && x < sx + 3 * 26 { size = ((x - sx) / 26) as usize; }
                    }
                } else {
                    let p = (x - ox, y - oy);
                    dab(&mut pic, p.0, p.1, SIZES[size], COLORS[color]);
                    last = Some(p);
                    modified = true;
                }
            }
            Event::Drag { x, y } => {
                if let Some(prev) = last {
                    let p = (x - ox, y - oy);
                    stroke(&mut pic, prev, p, SIZES[size], COLORS[color]);
                    last = Some(p);
                }
            }
            Event::Up { .. } => last = None,
            _ => {}
        }
    }
}
