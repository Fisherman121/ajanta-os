//! The desktop picture, the taskbar and the start menu.
use super::canvas::Canvas;
use super::wm::Wm;
use super::*;
use crate::apps::APPS;
use alloc::{format, vec::Vec};

const ICON_X: i32 = 20;
const ICON_Y: i32 = 18;
const ICON_STEP: i32 = 70;
const ICON_W: i32 = 72;
const PER_COLUMN: usize = ((H - TASKBAR - ICON_Y) / ICON_STEP) as usize;

/// Top-left corner of icon `i`; icons fill a column, then the next.
fn icon_pos(i: usize) -> (i32, i32) {
    (ICON_X + (i / PER_COLUMN) as i32 * (ICON_W + 8), ICON_Y + (i % PER_COLUMN) as i32 * ICON_STEP)
}

/// Paper with a faint dot grid and the app icons, drawn once at start.
pub fn background() -> Canvas {
    let mut c = Canvas::new(W, H, PAPER);
    for y in (8..H - TASKBAR).step_by(16) {
        for x in (8..W).step_by(16) {
            c.pixel(x, y, PAPER_DOT);
        }
    }
    for (i, app) in APPS.iter().enumerate() {
        let (x, y) = icon_pos(i);
        c.fill(x, y - 2, ICON_W, 62, PAPER);
        c.picture(x + (ICON_W - 32) / 2, y, app.icon, 2);
        let tw = app.name.len() as i32 * canvas::CW;
        c.text(x + (ICON_W - tw) / 2, y + 40, app.name, INK);
    }
    let note = "Ajanta 0.1, written from scratch";
    c.text(W - 12 - note.len() as i32 * 8, H - TASKBAR - 22, note, GRAY);
    c
}

pub fn icon_at(x: i32, y: i32) -> Option<usize> {
    (0..APPS.len()).find(|&i| {
        let (ix, iy) = icon_pos(i);
        x >= ix && x < ix + ICON_W && y >= iy - 2 && y < iy + 60
    })
}

pub const MENU_BUTTON_W: i32 = 92;
pub const MENU_W: i32 = 180;
pub const MENU_ITEM: i32 = 24;

/// Start menu entries: every app, then restart.
pub fn menu_items() -> usize {
    APPS.len() + 1
}

pub fn menu_top() -> i32 {
    H - TASKBAR - menu_items() as i32 * MENU_ITEM - 2
}

/// (window id, x, width) of each taskbar tab.
pub fn tabs(wm: &Wm) -> Vec<(u32, i32, i32)> {
    let mut x = MENU_BUTTON_W + 8;
    let mut out = Vec::new();
    for w in &wm.windows {
        let len = w.title.len().min(18) as i32;
        let width = len * canvas::CW + 20;
        out.push((w.id, x, width));
        x += width + 4;
    }
    out
}

pub fn draw_taskbar(c: &mut Canvas, wm: &Wm, menu_open: bool) {
    let y = H - TASKBAR;
    c.fill(0, y, W, TASKBAR, INK);
    if menu_open {
        c.fill(0, y, MENU_BUTTON_W, TASKBAR, ACCENT);
    }
    c.fill(12, y + 10, 8, 8, if menu_open { WHITE } else { ACCENT });
    c.bold(28, y + 6, "Ajanta", WHITE);
    let top = wm.top_id();
    for (id, x, width) in tabs(wm) {
        let w = wm.windows.iter().find(|w| w.id == id).unwrap();
        let title: alloc::string::String = w.title.chars().take(18).collect();
        let active = Some(id) == top;
        c.text(x + 10, y + 6, &title, if active { WHITE } else if w.hidden { GRAY } else { LIGHT });
        if active {
            c.fill(x + 6, y + TASKBAR - 4, width - 12, 2, ACCENT);
        }
    }
    let t = crate::drivers::rtc::local_now();
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let day = DAYS[(t.to_unix() / 86400 % 7) as usize];
    let s = format!("{} {} {}  {:02}:{:02}", day, t.day, MONTHS[(t.month.clamp(1, 12) - 1) as usize], t.hour, t.minute);
    c.text(W - 12 - s.len() as i32 * 8, y + 6, &s, WHITE);
}

pub fn draw_menu(c: &mut Canvas, hover: Option<usize>) {
    let top = menu_top();
    let h = menu_items() as i32 * MENU_ITEM + 2;
    c.fill(3, top + 3, MENU_W, h, SHADOW);
    c.fill(0, top, MENU_W, h, WHITE);
    c.rect(0, top, MENU_W, h, INK);
    for i in 0..menu_items() {
        let y = top + 1 + i as i32 * MENU_ITEM;
        if hover == Some(i) {
            c.fill(1, y, MENU_W - 2, MENU_ITEM, ACCENT_SOFT);
        }
        let label = if i < APPS.len() { APPS[i].name } else { "Restart" };
        if i == APPS.len() {
            c.hline(1, y, MENU_W - 2, LIGHT);
        }
        c.text(14, y + 4, label, INK);
    }
}

pub fn menu_item_at(x: i32, y: i32) -> Option<usize> {
    let top = menu_top() + 1;
    if x < 0 || x >= MENU_W || y < top {
        return None;
    }
    let i = ((y - top) / MENU_ITEM) as usize;
    (i < menu_items()).then_some(i)
}
