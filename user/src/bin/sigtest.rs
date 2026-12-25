//! Counts Ctrl+C presses with a signal handler instead of dying on the
//! first one. The main loop keeps computing; each press runs the handler
//! between two of its instructions and the loop carries on where it was.
#![no_std]
#![no_main]
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use user::println;

static PRESSES: AtomicU32 = AtomicU32::new(0);

fn caught() {
    let n = PRESSES.fetch_add(1, Relaxed) + 1;
    println!("caught Ctrl+C {} of 3", n);
}

fn main() -> i32 {
    user::on_interrupt(caught);
    println!("press Ctrl+C three times; the program counts instead of ending");
    let mut sum: u32 = 0;
    let mut i: u32 = 0;
    while PRESSES.load(Relaxed) < 3 {
        // Busy work, so a press lands in the middle of it.
        sum = sum.wrapping_add(i.wrapping_mul(2654435761));
        i = i.wrapping_add(1);
        if i % 4_000_000 == 0 {
            user::sleep(10);
        }
    }
    // The work was not disturbed: the total matches the closed form.
    let mut check: u32 = 0;
    for k in 0..i {
        check = check.wrapping_add(k.wrapping_mul(2654435761));
    }
    user::default_interrupt();
    if check == sum {
        println!("signals ok: handled 3 interrupts during {} steps", i);
        0
    } else {
        println!("signals failed: state was changed");
        1
    }
}
user::entry!(main);
