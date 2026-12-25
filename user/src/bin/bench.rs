//! Measures what the kernel's basic operations cost, from ring 3. Times
//! come from the 100 Hz uptime clock, so each test repeats until it has
//! run for a good part of a second. In the browser they measure v86 as
//! much as Ajanta: compare them with each other, not with real hardware.
#![no_std]
#![no_main]
extern crate alloc;
use user::println;

/// Runs `f` `n` times and prints the time per run.
fn time(label: &str, n: u32, unit_ns: bool, mut f: impl FnMut()) {
    let t0 = user::uptime_ms();
    for _ in 0..n {
        f();
    }
    let ms = user::uptime_ms().wrapping_sub(t0).max(1);
    if unit_ns {
        println!("{:<34} {:>8} ns", label, ms as u64 * 1_000_000 / n as u64);
    } else {
        println!("{:<34} {:>8} us", label, ms as u64 * 1000 / n as u64);
    }
}

fn main() -> i32 {
    println!("each line is the average of many runs");
    time("system call (getpid)", 200_000, true, || {
        core::hint::black_box(user::getpid());
    });

    // Fresh heap pages are mapped by the page fault handler on first touch.
    let pages = 4096u32; // 16 MiB
    let base = user::sbrk((pages * 4096) as i32).unwrap_or(core::ptr::null_mut());
    if !base.is_null() {
        let mut i = 0;
        time("page fault (first touch of a page)", pages, true, || {
            unsafe { base.add(i * 4096).write_volatile(1) };
            i += 1;
        });
    }

    // One byte there and back through two pipes: four system calls and two
    // switches between the processes.
    let (Some((a_r, a_w)), Some((b_r, b_w))) = (user::pipe(), user::pipe()) else { return 1 };
    let rounds = 500;
    let pid = user::fork();
    if pid == 0 {
        let mut c = [0u8; 1];
        for _ in 0..rounds {
            user::read_fd(a_r, &mut c);
            user::write_fd(b_w, &c);
        }
        user::exit(0);
    }
    let mut c = [7u8; 1];
    time("pipe round trip between processes", rounds, false, || {
        user::write_fd(a_w, &c);
        user::read_fd(b_r, &mut c);
    });
    user::wait(pid as u32);

    time("fork, exit and wait", 40, false, || {
        let pid = user::fork();
        if pid == 0 {
            user::exit(0);
        }
        user::wait(pid as u32);
    });
    0
}
user::entry!(main);
