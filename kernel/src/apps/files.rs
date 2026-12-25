//! File browser.
use crate::fs;
use crate::gui::canvas::CH;
use crate::gui::ui::{self, Button, BAR};
use crate::gui::wm::{Event, Win};
use crate::gui::*;
use crate::keyboard::Key;
use alloc::{format, string::String, vec::Vec};

const ROW: i32 = 22;
const HEAD: i32 = 20;

pub fn run() {
    let win = Win::new("Files", 540, 380);
    let (w, h) = win.size();
    let mut cwd = String::from("/home/guest");
    let mut entries: Vec<fs::Entry> = Vec::new();
    let mut sel: Option<usize> = None;
    let mut top = 0usize;
    let mut note = String::new();
    let mut last_click = (usize::MAX, 0u32);
    let mut reload = true;
    let buttons = Button::row(8, 4, ["Up", "New file", "New folder", "Delete"]);
    let list_y = BAR + HEAD;
    let rows = ((h - list_y - 20) / ROW) as usize;
    let mut idle = 0;
    loop {
        if reload {
            entries = fs::list(&cwd).unwrap_or_default();
            if sel.map(|s| s >= entries.len()).unwrap_or(false) { sel = None }
            reload = false;
        }
        win.set_title(&format!("Files - {}", cwd));
        win.draw(|c| {
            c.clear(WHITE);
            ui::toolbar(c);
            for (i, b) in buttons.iter().enumerate() {
                b.draw(c, (i != 0 || cwd != "/") && (i != 3 || sel.is_some()));
            }
            c.fill(0, BAR, w, HEAD, WHITE);
            c.text(36, BAR + 2, "Name", GRAY);
            c.text(w - 230, BAR + 2, "Size", GRAY);
            c.text(w - 150, BAR + 2, "Modified", GRAY);
            c.hline(8, BAR + HEAD - 1, w - 16, LIGHT);
            for (i, e) in entries.iter().enumerate().skip(top).take(rows) {
                let y = list_y + (i - top) as i32 * ROW;
                if sel == Some(i) {
                    c.fill(4, y, w - 8, ROW, ACCENT_SOFT);
                }
                c.picture(12, y + 3, if e.is_dir { &icons::FOLDER } else { &icons::PAGE }, 1);
                c.text(36, y + 3, &e.name, INK);
                if !e.is_dir {
                    c.text(w - 230, y + 3, &format!("{}", e.size), GRAY);
                }
                let t = crate::drivers::rtc::DateTime::from_unix(e.mtime);
                const MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
                c.text(w - 150, y + 3, &format!("{:>2} {} {:02}:{:02}", t.day, MON[(t.month.clamp(1, 12) - 1) as usize], t.hour, t.minute), GRAY);
            }
            if entries.is_empty() {
                c.text(36, list_y + 8, "This folder is empty.", GRAY);
            }
            let (used, total) = fs::usage();
            let msg = if note.is_empty() { format!("{} item{}    {} KiB free on disk", entries.len(), if entries.len() == 1 { "" } else { "s" }, total - used) } else { note.clone() };
            ui::status(c, &msg);
        });
        let Some(ev) = win.wait(1000) else {
            idle += 1;
            if idle % 3 == 0 { reload = true } // pick up changes made elsewhere
            continue;
        };
        note.clear();
        let open = |cwd: &mut String, e: &fs::Entry| -> bool {
            let p = fs::path::resolve(cwd, &e.name);
            if e.is_dir { *cwd = p; true }
            else if p.ends_with(".ppm") { super::paint::open(Some(p)); false }
            else if super::photos::is_picture(&p) { super::photos::open(Some(p)); false }
            else { super::editor::open(Some(p)); false }
        };
        match ev {
            Event::Close => return,
            Event::Down { x, y, .. } => {
                if buttons[0].hit(x, y) && cwd != "/" {
                    cwd = fs::path::resolve(&cwd, "..");
                    sel = None; top = 0; reload = true;
                } else if buttons[1].hit(x, y) {
                    let p = (1..).map(|i| fs::path::resolve(&cwd, &format!("new-{}.txt", i))).find(|p| !fs::exists(p)).unwrap();
                    note = match fs::write(&p, b"") { Ok(()) => format!("Created {}", p), Err(e) => format!("{}", e) };
                    reload = true;
                } else if buttons[2].hit(x, y) {
                    let p = (1..).map(|i| fs::path::resolve(&cwd, &format!("folder-{}", i))).find(|p| !fs::exists(p)).unwrap();
                    note = match fs::mkdir(&p) { Ok(()) => format!("Created {}", p), Err(e) => format!("{}", e) };
                    reload = true;
                } else if buttons[3].hit(x, y) {
                    if let Some(e) = sel.and_then(|s| entries.get(s)) {
                        let p = fs::path::resolve(&cwd, &e.name);
                        note = match fs::remove(&p) { Ok(()) => format!("Deleted {}", e.name), Err(err) => format!("{}: {}", e.name, err) };
                        sel = None;
                        reload = true;
                    }
                } else if y >= list_y && y < h - 20 {
                    let i = top + ((y - list_y) / ROW) as usize;
                    if i < entries.len() {
                        let now = crate::time::ticks();
                        if last_click.0 == i && now - last_click.1 < 50 {
                            if open(&mut cwd, &entries[i]) { sel = None; top = 0; reload = true; }
                            last_click = (usize::MAX, 0);
                        } else {
                            sel = Some(i);
                            last_click = (i, now);
                            note = String::from("Click again to open");
                        }
                    } else {
                        sel = None;
                    }
                }
            }
            Event::Key(k) => match k.key {
                Key::Down => sel = Some(sel.map(|s| (s + 1).min(entries.len().saturating_sub(1))).unwrap_or(0)),
                Key::Up => sel = Some(sel.map(|s| s.saturating_sub(1)).unwrap_or(0)),
                Key::Enter => if let Some(e) = sel.and_then(|s| entries.get(s)) {
                    if open(&mut cwd, e) { sel = None; top = 0; reload = true; }
                },
                Key::Backspace if cwd != "/" => { cwd = fs::path::resolve(&cwd, ".."); sel = None; top = 0; reload = true; }
                _ => {}
            },
            Event::Wheel(n) => top = (top as i32 + n * 2).clamp(0, entries.len().saturating_sub(rows) as i32) as usize,
            _ => {}
        }
        if let Some(s) = sel {
            if s < top { top = s }
            if s >= top + rows { top = s + 1 - rows }
        }
        let _ = CH;
    }
}
