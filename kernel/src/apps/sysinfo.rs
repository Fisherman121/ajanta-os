//! Shell commands that look at the system rather than at files.
use crate::drivers::{pci, rtc};
use alloc::{format, string::String};
use core::fmt::Write;

pub fn command(w: &[alloc::string::String], o: &mut String, cwd: &str) -> Result<(), String> {
    if let Some(r) = super::netcmds::command(w, o, cwd) {
        return r;
    }
    let arg = |i: usize| w.get(i).map(|s| s.as_str());
    match w[0].as_str() {
        "ps" => {
            let _ = writeln!(o, "  ID  STATE     NICE  CPU(s)  NAME");
            for t in crate::task::list() {
                let ring = match crate::task::user_pages(t.id) {
                    Some(n) => format!("  (ring 3, {} pages)", n),
                    None => String::new(),
                };
                let _ = writeln!(o, "{:4}  {:<8}  {:>4}  {:>6}  {}{}", t.id, format!("{:?}", t.state).to_lowercase(),
                                 t.nice, t.cpu_ticks / crate::time::HZ, t.name, ring);
            }
        }
        "kill" => {
            // kill -INT asks a program to stop, so its Ctrl+C handler runs.
            let int = arg(1) == Some("-INT");
            let id: u32 = arg(if int { 2 } else { 1 }).and_then(|s| s.parse().ok()).ok_or("usage: kill [-INT] <id>")?;
            let ok = if int { crate::task::interrupt(id) } else { crate::task::kill(id) };
            if !ok {
                return Err(format!("no task {}", id));
            }
        }
        "renice" => {
            let usage = "usage: renice <0-3> <id>  (3 is nicest, 2 is the default)";
            let nice: u8 = arg(1).and_then(|s| s.parse().ok()).filter(|&n| n <= 3).ok_or(usage)?;
            let id: u32 = arg(2).and_then(|s| s.parse().ok()).ok_or(usage)?;
            if !crate::task::set_nice(id, nice) {
                return Err(format!("no task {}", id));
            }
        }
        "spin" => {
            let id = crate::task::spawn("spin", || {
                let mut x: u32 = 1;
                loop { x = x.wrapping_mul(1_103_515_245).wrapping_add(12345); core::hint::black_box(x); }
            });
            let _ = writeln!(o, "started busy task {} (stop it with: kill {})", id, id);
        }
        "mem" => {
            let (free, total) = crate::mm::frame::stats();
            let h = crate::mm::heap::HEAP.lock();
            let _ = writeln!(o, "physical  {} KiB used of {} KiB ({} frames free)", (total - free) * 4, total * 4, free);
            let _ = writeln!(o, "heap      {} KiB in use, {} KiB mapped", h.in_use / 1024, h.size() / 1024);
        }
        "df" => {
            let (used, total) = crate::fs::usage();
            let _ = writeln!(o, "AjFS on ata0: {} KiB used of {} KiB ({}%)", used, total, used * 100 / total.max(1));
        }
        "fsck" => {
            if arg(1) == Some("--half-create") {
                let (n, b) = crate::fs::half_create().map_err(|e| format!("fsck: {}", e))?;
                let _ = writeln!(o, "took inode {} and block {}, then stopped as if the power went", n, b);
                return Ok(());
            }
            if arg(1) == Some("--crash-test") {
                // Built at run time so the text isn't in the kernel image,
                // which lets a test tell a replayed file from the binary.
                let text = format!("journal test {}\n", 6 * 7);
                let _ = writeln!(o, "writing journal-test.txt, then resetting right after the commit point");
                crate::fs::crash_test(&format!("{}/journal-test.txt", cwd), &text).map_err(|e| format!("fsck: {}", e))?;
                return Ok(());
            }
            let fix = arg(1) == Some("-f");
            let r = crate::fs::fsck(fix).map_err(|e| format!("fsck: {}", e))?;
            let _ = writeln!(o, "fsck: {} files, {} directories, {} blocks in use", r.files, r.dirs, r.blocks);
            for p in &r.problems {
                let _ = writeln!(o, "  {}", p);
            }
            let _ = writeln!(o, "{}", match (r.problems.is_empty(), r.fixed) {
                (true, _) => "clean: every bit matches the tree",
                (false, true) => "bitmaps rewritten from the tree",
                (false, false) => "run fsck -f to rewrite the bitmaps from the tree",
            });
        }
        "uptime" => {
            let s = crate::time::uptime_ms() / 1000;
            let _ = writeln!(o, "up {}:{:02}:{:02}, {} tasks", s / 3600, s / 60 % 60, s % 60, crate::task::list().len());
        }
        "date" => {
            let t = rtc::local_now();
            let off = rtc::utc_offset_min();
            let _ = writeln!(o, "{}-{:02}-{:02} {:02}:{:02}:{:02} UTC{}{:02}:{:02}", t.year, t.month, t.day,
                             t.hour, t.minute, t.second, if off < 0 { '-' } else { '+' }, off.abs() / 60, off.abs() % 60);
        }
        "uname" => {
            let v = crate::arch::cpu_vendor();
            let _ = writeln!(o, "Ajanta 0.1 i586 ({})", core::str::from_utf8(&v).unwrap_or("?"));
        }
        "lspci" => {
            for d in pci::devices() {
                let _ = writeln!(o, "{:02x}:{:02x}.{} {:04x}:{:04x}  {}", d.bus, d.slot, d.func, d.vendor, d.device,
                                 pci::class_name(d.class, d.subclass));
            }
        }
        "dmesg" => o.push_str(crate::log::contents()),
        "copy" => {
            let f = arg(1).ok_or("usage: copy <file>")?;
            let data = crate::fs::read(&crate::fs::path::resolve(cwd, f)).map_err(|e| format!("{}: {}", f, e))?;
            crate::drivers::mouse::set_host_clipboard(&data[..data.len().min(65536)]);
            let _ = writeln!(o, "copied {} bytes to the clipboard of the page", data.len().min(65536));
        }
        "read" => super::reader::open(arg(1).map(String::from)),
        "open" => {
            let name = arg(1).ok_or("usage: open <app>")?;
            let i = super::APPS.iter().position(|a| a.name.eq_ignore_ascii_case(name))
                .ok_or_else(|| format!("no app called {}", name))?;
            super::start(i);
        }
        "reboot" => crate::arch::reboot(),
        "crash" => {
            // A kernel task that dereferences a null pointer: page 0 is not
            // mapped, so it faults, and only that task ends.
            let id = crate::task::spawn("crash", || unsafe {
                core::ptr::read_volatile(core::ptr::null::<u32>());
            });
            let _ = writeln!(o, "started task {}; see dmesg for how it ended", id);
        }
        _ => return Err(String::from("command not found (try: help)")),
    }
    Ok(())
}
