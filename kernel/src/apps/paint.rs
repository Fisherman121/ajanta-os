//! Paint: draw with the mouse or a finger, save as a PNG image on AjFS,
//! compressed by Ajanta's own DEFLATE encoder.
use crate::fs;
use crate::gui::canvas::Canvas;
use crate::gui::ui::{self, Button, BAR};
use crate::gui::wm::{Event, Win};
use crate::gui::*;
use alloc::{format, string::String};

const PW: i32 = 480;
const PH: i32 = 300;
const PAD: i32 = 8;
const COLORS: [u32; 8] = [INK, GRAY, LIGHT, WHITE, ACCENT, 0x2E3F6E, 0x4D6B3C, 0xC9962E];
const SIZES: [i32; 3] = [2, 5, 11];

pub fn open(path: Option<String>) {
    crate::task::spawn("paint", move || run(path));
}

/// Loads a picture into the canvas: pixel for pixel if it is the same
/// size, otherwise scaled to fit and centred.
fn load(data: &[u8], into: &mut Canvas) -> Result<(), &'static str> {
    let img = crate::image::decode(data)?;
    if (img.w as i32, img.h as i32) == (into.w, into.h) {
        for (d, s) in into.px.iter_mut().zip(img.px.iter()) {
            *d = s & 0xFFFFFF;
        }
    } else {
        let (w, h) = img.fit(into.w as usize, into.h as usize);
        img.draw(into, (into.w - w as i32) / 2, (into.h - h as i32) / 2, w, h);
    }
    Ok(())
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

/// Scanline flood fill: replaces the colour under (x, y) with `c` across
/// the region it reaches. It fills a whole horizontal run at a time and
/// pushes one seed per run in the rows above and below, so the explicit
/// stack stays small where a pixel-by-pixel fill would push four
/// neighbours for every pixel.
fn flood(p: &mut Canvas, x: i32, y: i32, c: u32) -> usize {
    let (w, h) = (p.w, p.h);
    if x < 0 || y < 0 || x >= w || y >= h {
        return 0;
    }
    let at = |x: i32, y: i32| (y * w + x) as usize;
    let old = p.px[at(x, y)];
    if old == c {
        return 0;
    }
    let mut filled = 0;
    let mut stack = alloc::vec![(x, y)];
    while let Some((x, y)) = stack.pop() {
        if p.px[at(x, y)] != old {
            continue;
        }
        let (mut l, mut r) = (x, x);
        while l > 0 && p.px[at(l - 1, y)] == old { l -= 1 }
        while r + 1 < w && p.px[at(r + 1, y)] == old { r += 1 }
        for i in l..=r {
            p.px[at(i, y)] = c;
        }
        filled += (r - l + 1) as usize;
        for ny in [y - 1, y + 1] {
            if ny < 0 || ny >= h {
                continue;
            }
            // One seed at the start of each run of the old colour.
            let mut i = l;
            while i <= r {
                if p.px[at(i, ny)] == old && (i == l || p.px[at(i - 1, ny)] != old) {
                    stack.push((i, ny));
                }
                i += 1;
            }
        }
    }
    filled
}

pub fn run(path: Option<String>) {
    let path = path.unwrap_or_else(|| String::from("/home/guest/pictures/drawing.png"));
    let win = Win::new("Paint", PW + PAD * 2, PH + BAR + PAD * 2 + 20);
    let mut pic = Canvas::new(PW, PH, WHITE);
    let mut note = match fs::read(&path) {
        Ok(data) => match load(&data, &mut pic) {
            Ok(()) => format!("Opened {}", path),
            Err(e) => format!("{}: {}", path, e),
        },
        Err(_) => String::from("Draw with the mouse or a finger"),
    };
    let [save, clear] = Button::row(PW + PAD * 2 - 112, 4, ["Save", "Clear"]);
    let (ox, oy) = (PAD, BAR + PAD);
    let mut color = 0;
    let mut size = 1;
    let mut fill = false;
    let fill_x = PAD + 8 * 24 + 12 + 3 * 26 + 6;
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
            c.fill(fill_x, 5, 38, 20, if fill { ACCENT_SOFT } else { WHITE });
            c.rect(fill_x, 5, 38, 20, INK);
            c.text(fill_x + 4, 7, "Fill", INK);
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
                        // Saving to a .ppm name keeps the old format.
                        let file = if path.ends_with(".ppm") {
                            let mut out = format!("P6\n{} {}\n255\n", PW, PH).into_bytes();
                            out.extend(pic.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]));
                            out
                        } else {
                            crate::image::png::encode(PW as usize, PH as usize, &pic.px)
                        };
                        note = match fs::write(&path, &file) {
                            Ok(()) => { modified = false; format!("Saved {} ({} bytes)", path, file.len()) }
                            Err(e) => format!("Could not save: {}", e),
                        };
                    } else if clear.hit(x, y) {
                        pic.clear(WHITE);
                        modified = true;
                    } else if (PAD..PAD + 8 * 24).contains(&x) {
                        color = ((x - PAD) / 24) as usize;
                    } else if (fill_x..fill_x + 38).contains(&x) {
                        fill = !fill;
                        note = String::from(if fill { "Click an area to fill it" } else { "Draw with the mouse or a finger" });
                    } else {
                        let sx = PAD + 8 * 24 + 12;
                        if x >= sx && x < sx + 3 * 26 { size = ((x - sx) / 26) as usize; fill = false; }
                    }
                } else if fill {
                    let n = flood(&mut pic, x - ox, y - oy, COLORS[color]);
                    if n > 0 {
                        modified = true;
                        note = format!("Filled {} pixels", n);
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
