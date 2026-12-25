//! About this computer.
use crate::gui::wm::{Event, Win};
use crate::gui::*;
use alloc::format;

pub fn run() {
    let win = Win::new("About Ajanta", 420, 250);
    loop {
        win.draw(|c| {
            c.clear(WHITE);
            c.picture(20, 20, &crate::gui::icons::INFO, 3);
            c.bold(84, 22, "Ajanta 0.1", INK);
            c.text(84, 42, "A 32-bit OS written from scratch", GRAY);
            c.text(84, 58, "in Rust and x86 assembly.", GRAY);
            let vendor = crate::arch::cpu_vendor();
            let (free, total) = crate::mm::frame::stats();
            let up = crate::time::uptime_ms() / 1000;
            let rows = [
                ("CPU", format!("{}", core::str::from_utf8(&vendor).unwrap_or("?"))),
                ("Memory", format!("{} MiB, {} MiB free", total * 4 / 1024, free * 4 / 1024)),
                ("Display", format!("{}x{}, 32-bit", W, H)),
                ("Uptime", format!("{}:{:02}:{:02}", up / 3600, up / 60 % 60, up % 60)),
                ("Tasks", format!("{}", crate::task::list().len())),
            ];
            for (i, (k, v)) in rows.iter().enumerate() {
                let y = 100 + i as i32 * 22;
                c.text(24, y, k, GRAY);
                c.text(110, y, v, INK);
            }
        });
        if let Some(Event::Close) = win.wait(1000) {
            return;
        }
    }
}
