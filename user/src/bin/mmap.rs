//! Shows a file mapped with mmap being read from the disk a page at a
//! time. `mmap <file>` maps it, reads the first line, then the whole file,
//! and after each step prints how many pages the kernel has read in, from
//! /proc/self/status, then the process's memory map from /proc/self/maps.
#![no_std]
#![no_main]
extern crate alloc;
use user::println;

fn pages_read() -> u32 {
    let mut buf = [0u8; 512];
    let n = user::read_file("/proc/self/status", &mut buf).max(0) as usize;
    let text = core::str::from_utf8(&buf[..n]).unwrap_or("");
    text.lines().find_map(|l| l.strip_prefix("File:")).and_then(|l| l.split_whitespace().next()).and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn main() -> i32 {
    let args = user::args();
    let path = args.get(1).map(|s| s.as_str()).unwrap_or("/docs/09-user-mode.md");
    let Some(data) = user::mmap(path) else {
        println!("mmap: can't map {}", path);
        return 1;
    };
    let total = data.len().div_ceil(4096);
    println!("mapped {} ({} bytes, {} pages) at {:#010x}", path, data.len(), total, data.as_ptr() as usize);
    println!("pages read so far: {}", pages_read());
    let first = data.iter().position(|&b| b == b'\n').unwrap_or(data.len());
    println!("first line: {}", core::str::from_utf8(&data[..first.min(60)]).unwrap_or("?"));
    println!("pages read after the first line: {}", pages_read());
    let lines = data.iter().filter(|&&b| b == b'\n').count();
    println!("{} lines in all; pages read after the whole file: {}", lines, pages_read());
    let mut buf = [0u8; 1024];
    let n = user::read_file("/proc/self/maps", &mut buf).max(0) as usize;
    println!("/proc/self/maps:\n{}", core::str::from_utf8(&buf[..n]).unwrap_or(""));
    0
}
user::entry!(main);
