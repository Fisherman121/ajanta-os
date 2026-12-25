//! System monitor: CPU load, memory and the task list, refreshed twice a second.
use crate::gui::ui::{self, Button, BAR};
use crate::gui::wm::{Event, Win};
use crate::gui::*;
use crate::task::State;
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};

const SAMPLES: usize = 120;
const ROW: i32 = 18;

fn bar(c: &mut crate::gui::canvas::Canvas, x: i32, y: i32, w: i32, frac_milli: u32) {
    c.rect(x, y, w, 12, INK);
    c.fill(x + 1, y + 1, ((w - 2) as u32 * frac_milli.min(1000) / 1000) as i32, 10, ACCENT);
}

pub fn run() {
    let win = Win::new("Monitor", 480, 420);
    let (w, h) = win.size();
    let [end] = Button::row(8, 4, ["End task"]);
    let mut history: Vec<u32> = Vec::new(); // CPU busy, per mille
    let mut prev: BTreeMap<u32, u32> = BTreeMap::new();
    let mut prev_tick = crate::time::ticks();
    let mut sel: Option<u32> = None;
    let mut note = String::from("Select a task to end it");
    let mut rows: Vec<(u32, String, State, u32)> = Vec::new();
    let list_y = 230;
    loop {
        let now = crate::time::ticks();
        let dt = (now - prev_tick).max(1);
        prev_tick = now;
        rows.clear();
        let mut idle = 0;
        for t in crate::task::list() {
            let used = t.cpu_ticks - prev.get(&t.id).copied().unwrap_or(t.cpu_ticks);
            prev.insert(t.id, t.cpu_ticks);
            if t.id == 0 { idle = used }
            rows.push((t.id, t.name, t.state, used * 1000 / dt));
        }
        prev.retain(|id, _| rows.iter().any(|r| r.0 == *id));
        let busy = 1000u32.saturating_sub(idle * 1000 / dt);
        history.push(busy);
        if history.len() > SAMPLES { history.remove(0); }
        let (free, total) = crate::mm::frame::stats();
        let (heap_use, heap_size) = { let hp = crate::mm::heap::HEAP.lock(); (hp.in_use, hp.size()) };
        let (disk_used, disk_total) = crate::fs::usage();

        win.draw(|c| {
            c.clear(WHITE);
            ui::toolbar(c);
            end.draw(c, sel.is_some());
            let up = crate::time::uptime_ms() / 1000;
            c.text(w - 160, 7, &format!("up {}:{:02}:{:02}", up / 3600, up / 60 % 60, up % 60), GRAY);
            // CPU graph
            let (gx, gy, gw, gh) = (12, BAR + 26, w - 24, 80);
            c.bold(12, BAR + 8, &format!("CPU {}%", busy / 10), INK);
            c.rect(gx, gy, gw, gh, INK);
            for i in 1..4 { c.hline(gx + 1, gy + gh * i / 4, gw - 2, LIGHT); }
            let step = (gw - 2) as usize / SAMPLES;
            let x0 = gx + gw - 1 - (history.len() * step) as i32;
            for (i, v) in history.iter().enumerate() {
                let bh = ((gh - 2) as u32 * v / 1000) as i32;
                c.fill(x0 + (i * step) as i32, gy + gh - 1 - bh, step as i32, bh, ACCENT);
            }
            // Memory
            let my = gy + gh + 12;
            let lines = [
                ("Physical", (total - free) as u32 * 1000 / total.max(1) as u32, format!("{} / {} KiB", (total - free) * 4, total * 4)),
                ("Heap", (heap_use * 1000 / heap_size.max(1)) as u32, format!("{} / {} KiB mapped", heap_use / 1024, heap_size / 1024)),
                ("Disk", disk_used * 1000 / disk_total.max(1), format!("{} / {} KiB", disk_used, disk_total)),
            ];
            for (i, (name, frac, label)) in lines.iter().enumerate() {
                let y = my + i as i32 * 20;
                c.text(12, y, name, GRAY);
                bar(c, 92, y + 2, 140, *frac);
                c.text(244, y, label, INK);
            }
            // Tasks
            c.text(12, list_y, "ID", GRAY);
            c.text(48, list_y, "Task", GRAY);
            c.text(220, list_y, "State", GRAY);
            c.text(320, list_y, "CPU", GRAY);
            c.hline(8, list_y + 17, w - 16, LIGHT);
            for (i, (id, name, state, cpu)) in rows.iter().enumerate() {
                let y = list_y + 20 + i as i32 * ROW;
                if y > h - 40 { break }
                if sel == Some(*id) { c.fill(4, y - 1, w - 8, ROW, ACCENT_SOFT); }
                c.text(12, y, &format!("{}", id), INK);
                c.text(48, y, name, INK);
                c.text(220, y, &format!("{:?}", state).to_lowercase(), GRAY);
                c.text(320, y, &format!("{:>3}.{}%", cpu / 10, cpu % 10), INK);
                bar(c, 390, y + 2, 70, *cpu);
            }
            ui::status(c, &note);
        });
        let deadline = crate::time::ticks() + 50;
        while crate::time::ticks() < deadline {
            let Some(ev) = win.wait(100) else { continue };
            match ev {
                Event::Close => return,
                Event::Down { x, y, .. } => {
                    if end.hit(x, y) {
                        if let Some(id) = sel {
                            let name = rows.iter().find(|r| r.0 == id).map(|r| r.1.clone()).unwrap_or_default();
                            note = if name == "idle" || name == "compositor" {
                                format!("{} keeps the system running and cannot be ended", name)
                            } else if crate::task::kill(id) {
                                format!("Ended task {} ({})", id, name)
                            } else {
                                format!("Task {} has already ended", id)
                            };
                            sel = None;
                        }
                    } else if y >= list_y + 20 {
                        sel = rows.get(((y - list_y - 20) / ROW) as usize).map(|r| r.0);
                    }
                    break;
                }
                _ => {}
            }
        }
    }
}
