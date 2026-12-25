//! Four threads add to one shared counter, first without a lock and then
//! with one. Without it, a thread can be preempted between reading the
//! counter and writing it back, and the other threads' additions in that
//! gap are lost. With the futex mutex the total is always exact.
//!
//! The work between the read and the write is a real loop on purpose: the
//! emulator only takes interrupts where a block of compiled code ends, so
//! a straight-line body would never be preempted in the gap.
#![no_std]
#![no_main]
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use user::{println, Mutex};

const THREADS: usize = 4;
const ADDS: u32 = 1_000_000;

static RACY: AtomicU32 = AtomicU32::new(0);
static SAFE: Mutex<u32> = Mutex::new(0);

/// Read, do a little work, write back: the gap a preemption can land in.
fn racy(_: usize) {
    for _ in 0..ADDS {
        let v = RACY.load(Relaxed);
        let mut x = v;
        for k in 0..core::hint::black_box(20) {
            x = core::hint::black_box(x ^ k);
        }
        let _ = x;
        RACY.store(v + 1, Relaxed);
    }
}

fn locked(_: usize) {
    for _ in 0..ADDS {
        let mut c = SAFE.lock();
        let v = *c;
        let mut x = v;
        for k in 0..core::hint::black_box(20) {
            x = core::hint::black_box(x ^ k);
        }
        let _ = x;
        *c = v + 1;
    }
}

fn run(name: &str, f: fn(usize)) -> u32 {
    let start = user::uptime_ms();
    let mut handles = [None, None, None, None];
    for (i, h) in handles.iter_mut().enumerate() {
        *h = user::spawn(f, i);
    }
    for h in handles.into_iter().flatten() {
        h.join();
    }
    let ms = user::uptime_ms() - start;
    let total = if name == "no lock" { RACY.load(Relaxed) } else { *SAFE.lock() };
    println!("{:<9} {} threads x {} adds = {:>6}, expected {}  ({} ms)", name, THREADS, ADDS, total, THREADS as u32 * ADDS, ms);
    total
}

fn main() -> i32 {
    let lost = run("no lock", racy);
    let exact = run("mutex", locked);
    if exact == THREADS as u32 * ADDS {
        println!("threads ok: {} additions were lost without the lock", THREADS as u32 * ADDS - lost);
        0
    } else {
        println!("threads failed");
        1
    }
}
user::entry!(main);
