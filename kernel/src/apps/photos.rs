//! Photos: shows the PNG, JPEG and PPM pictures in a folder, one at a
//! time, scaled to fit. Left and right (or the buttons) move between them.
use crate::fs;
use crate::gui::ui::{self, Button, BAR};
use crate::gui::wm::{Event, Win};
use crate::gui::*;
use crate::image::Image;
use crate::keyboard::Key;
use alloc::{format, string::String, vec::Vec};

const W: i32 = 640;
const H: i32 = 460;
pub const DEFAULT_DIR: &str = "/home/guest/pictures";

pub fn is_picture(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".png") || n.ends_with(".jpg") || n.ends_with(".jpeg") || n.ends_with(".ppm")
}

pub fn open(path: Option<String>) {
    crate::task::spawn("photos", move || run(path));
}

/// The pictures in `dir`, sorted by name.
fn pictures(dir: &str) -> Vec<String> {
    let mut v: Vec<String> = fs::list(dir).unwrap_or_default().into_iter()
        .filter(|e| !e.is_dir && is_picture(&e.name))
        .map(|e| fs::path::resolve(dir, &e.name))
        .collect();
    v.sort();
    v
}

fn load(path: &str) -> Result<Image, String> {
    let data = fs::read(path).map_err(|e| format!("{}", e))?;
    let start = crate::time::uptime_ms();
    let img = crate::image::decode(&data).map_err(String::from)?;
    kprintln!("photos: decoded {} ({}x{}) in {} ms", path, img.w, img.h, crate::time::uptime_ms() - start);
    Ok(img)
}

fn run(path: Option<String>) {
    let (dir, mut list, mut index) = match &path {
        Some(p) => {
            let dir = String::from(fs::path::split(p).0);
            let list = pictures(&dir);
            let i = list.iter().position(|x| x == p).unwrap_or(0);
            (dir, list, i)
        }
        None => (String::from(DEFAULT_DIR), pictures(DEFAULT_DIR), 0),
    };
    if list.is_empty() {
        if let Some(p) = path { list.push(p) }
    }
    let win = Win::new("Photos", W, H);
    let buttons = Button::row(8, 4, ["< Previous", "Next >"]);
    let mut current: Option<(usize, Result<Image, String>)> = None;
    loop {
        if list.is_empty() {
            win.draw(|c| {
                c.clear(INK);
                c.text(20, 20, &format!("No pictures in {}.", dir), WHITE);
            });
        } else if current.as_ref().map(|(i, _)| *i) != Some(index) {
            let name = String::from(fs::path::split(&list[index]).1);
            win.set_title(&format!("Photos - {}", name));
            win.draw(|c| {
                ui::toolbar(c);
                c.fill(0, BAR, c.w, c.h - BAR, INK);
                c.text(20, BAR + 16, "Opening...", LIGHT);
            });
            current = Some((index, load(&list[index])));
            let (i, img) = current.as_ref().unwrap();
            let n = list.len();
            win.draw(|c| {
                ui::toolbar(c);
                for b in &buttons {
                    b.draw(c, n > 1);
                }
                let area_h = c.h - BAR - 20;
                c.fill(0, BAR, c.w, area_h, INK);
                let status = match img {
                    Ok(img) => {
                        let (dw, dh) = img.fit(c.w as usize - 16, area_h as usize - 16);
                        let x = (c.w - dw as i32) / 2;
                        let y = BAR + (area_h - dh as i32) / 2;
                        img.draw(c, x, y, dw, dh);
                        let scale = dw * 100 / img.w;
                        format!("{} of {}    {}    {} x {}{}", i + 1, n, name, img.w, img.h,
                                if scale < 100 { format!(", shown at {}%", scale) } else { String::new() })
                    }
                    Err(e) => {
                        c.text(20, BAR + 16, &format!("Cannot show {}: {}", name, e), WHITE);
                        format!("{} of {}    {}", i + 1, n, name)
                    }
                };
                ui::status(c, &status);
            });
        }
        let Some(ev) = win.wait(1000) else { continue };
        let n = list.len().max(1);
        match ev {
            Event::Close => return,
            Event::Key(k) if k.key == Key::Right || k.key == Key::Char(b' ') => index = (index + 1) % n,
            Event::Key(k) if k.key == Key::Left => index = (index + n - 1) % n,
            Event::Down { x, y, .. } if buttons[0].hit(x, y) => index = (index + n - 1) % n,
            Event::Down { x, y, .. } if buttons[1].hit(x, y) => index = (index + 1) % n,
            _ => {}
        }
    }
}
