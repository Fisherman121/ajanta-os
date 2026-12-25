//! Shows copy-on-write fork. The parent fills 2 MiB, then forks. Free
//! memory barely moves at the fork, because parent and child share every
//! page. When the child writes to 256 KiB of it, only those 64 pages are
//! copied, and the parent still sees its own data afterwards.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::vec;
use user::println;

fn main() -> i32 {
    let free = || user::free_memory_kib();
    let mut data = vec![1u8; 2 << 20];
    let before = free();
    println!("parent filled 2 MiB         free {:>6} KiB", before);
    let pid = user::fork();
    if pid < 0 {
        println!("fork failed: {}", pid);
        return 1;
    }
    if pid == 0 {
        println!("child after fork            free {:>6} KiB", free());
        for b in data.iter_mut().take(256 << 10) {
            *b = 2;
        }
        println!("child wrote 256 KiB         free {:>6} KiB", free());
        let sum: u32 = data.iter().step_by(4096).map(|&b| b as u32).sum();
        user::exit(if sum == 64 * 2 + 448 { 7 } else { 1 });
    }
    let code = user::wait(pid as u32);
    let mine = data.iter().all(|&b| b == 1);
    println!("parent: child {} exited ({})  free {:>6} KiB", pid, code, free());
    if code == 7 && mine {
        println!("forktest ok: the parent's pages were never touched");
        0
    } else {
        println!("forktest failed");
        1
    }
}
user::entry!(main);
