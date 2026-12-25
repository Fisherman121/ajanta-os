//! A process list built only from /proc, the way procps builds `ps` on
//! Linux: list /proc, read each task's status file, and work out CPU use
//! from two samples a second apart. Runs once; `top -n 5` refreshes five
//! times.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{collections::BTreeMap, string::String, vec::Vec};
use user::println;

struct Task {
    name: String,
    state: String,
    nice: String,
    cpu_ms: u32,
    mode: String,
}

fn field<'a>(text: &'a str, key: &str) -> &'a str {
    text.lines().find_map(|l| l.strip_prefix(key)).map(str::trim).unwrap_or("")
}

fn read(path: &str) -> String {
    let mut buf = alloc::vec![0u8; 1024];
    let n = user::read_file(path, &mut buf).max(0) as usize;
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

fn sample() -> BTreeMap<u32, Task> {
    let mut out = BTreeMap::new();
    for e in user::read_dir("/proc").unwrap_or_default() {
        let Ok(id) = e.trim_end_matches('/').parse::<u32>() else { continue };
        let s = read(&alloc::format!("/proc/{}/status", id));
        if s.is_empty() {
            continue; // ended between the listing and the read
        }
        let cpu_ms = field(&s, "CPU:").trim_end_matches(" ms").parse().unwrap_or(0);
        out.insert(id, Task {
            name: field(&s, "Name:").into(),
            state: field(&s, "State:").to_ascii_lowercase(),
            nice: field(&s, "Nice:").into(),
            cpu_ms,
            mode: field(&s, "Mode:").into(),
        });
    }
    out
}

fn main() -> i32 {
    let args = user::args();
    let rounds: u32 = args.iter().position(|a| a == "-n").and_then(|i| args.get(i + 1)).and_then(|n| n.parse().ok()).unwrap_or(1);
    let mut before = sample();
    let mut t0 = user::uptime_ms();
    for round in 0..rounds {
        user::sleep(1000);
        let now = sample();
        let t1 = user::uptime_ms();
        let span = t1.wrapping_sub(t0).max(1);
        let mem = read("/proc/meminfo");
        if round > 0 {
            println!("");
        }
        println!("uptime {} s, memory used {}", t1 / 1000, field(&mem, "MemUsed:"));
        println!("  ID  STATE     NICE  CPU%  NAME");
        let mut rows: Vec<(u32, u32, &Task)> = now.iter().map(|(&id, t)| {
            let prev = before.get(&id).map(|p| p.cpu_ms).unwrap_or(0);
            (id, t.cpu_ms.saturating_sub(prev) * 100 / span, t)
        }).collect();
        rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (id, pct, t) in rows {
            let ring = if t.mode.starts_with("user") { "  (ring 3)" } else { "" };
            println!("{:4}  {:<8}  {:>4}  {:>4}  {}{}", id, t.state, t.nice, pct, t.name, ring);
        }
        before = now;
        t0 = t1;
    }
    0
}
user::entry!(main);
