//! The boot screen (the real kernel log, as it is written) and the login
//! screen. Both draw straight to the display before the compositor starts.
use super::canvas::Canvas;
use super::*;
use crate::drivers::{display, mouse};
use crate::keyboard::Key;

fn header(c: &mut Canvas) {
    c.clear(PAPER);
    c.fill(0, 0, W, 36, INK);
    c.fill(16, 14, 8, 8, ACCENT);
    let x = c.bold(32, 10, "Ajanta", WHITE);
    c.text(x + 8, 10, "0.1", LIGHT);
}

/// Shows the tail of the kernel log.
pub fn show() {
    let mut c = Canvas::new(W, H, PAPER);
    header(&mut c);
    let log = crate::log::contents();
    let lines: alloc::vec::Vec<&str> = log.lines().filter(|l| !l.starts_with("  mem")).collect();
    let fit = ((H - 64) / 18) as usize;
    let start = lines.len().saturating_sub(fit);
    for (i, line) in lines[start..].iter().enumerate() {
        let y = 52 + i as i32 * 18;
        if let Some(rest) = line.strip_prefix("[ ok ]") {
            c.text(24, y, "ok", INK);
            c.text(64, y, rest.trim_start(), INK);
        } else if let Some(rest) = line.strip_prefix("[fail]") {
            c.text(24, y, "fail", ACCENT);
            c.text(64, y, rest.trim_start(), ACCENT);
        } else {
            c.text(64, y, line, GRAY);
        }
    }
    display::present(&c.px);
}

/// Waits for Enter or a click on the button.
pub fn login() {
    let mut c = Canvas::new(W, H, PAPER);
    header(&mut c);
    let (bw, bh) = (360, 180);
    let (x, y) = ((W - bw) / 2, (H - bh) / 2);
    c.fill(x + 4, y + 4, bw, bh, SHADOW);
    c.fill(x, y, bw, bh, WHITE);
    c.rect(x, y, bw, bh, INK);
    c.fill(x, y, bw, TITLE, INK);
    c.bold(x + 10, y + 3, "Log in", WHITE);
    c.text(x + 24, y + 46, "user", GRAY);
    c.rect(x + 80, y + 40, 250, 28, INK);
    c.text(x + 90, y + 46, "guest", INK);
    c.text(x + 24, y + 86, "No password. Press Enter to start.", GRAY);
    let (btn_x, btn_y, btn_w, btn_h) = (x + bw - 124, y + bh - 48, 100, 30);
    c.fill(btn_x, btn_y, btn_w, btn_h, ACCENT);
    c.bold(btn_x + 18, btn_y + 7, "Log in", WHITE);
    display::present(&c.px);
    kprintln!("AJANTA LOGIN");
    let mut m = mouse::MouseState::default();
    loop {
        while let Some(k) = crate::keyboard::poll() {
            if k.key == Key::Enter {
                return;
            }
        }
        if mouse::poll(&mut m, W, H) && m.left
            && m.x >= btn_x && m.x < btn_x + btn_w && m.y >= btn_y && m.y < btn_y + btn_h {
            return;
        }
        crate::task::sleep_ms(20);
    }
}
