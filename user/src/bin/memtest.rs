//! Shows the heap at work. It reserves 4 MiB without touching it, then
//! touches it, then frees it, printing free memory at each step: the
//! kernel only spends memory on pages that are used, and takes it back.
//! Then it checks thousands of small allocations of mixed sizes.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{string::String, vec::Vec};
use user::println;

fn main() -> i32 {
    let free = || user::free_memory_kib();
    let start = free();
    println!("free memory at start      {:>6} KiB", start);
    let mut big: Vec<u8> = Vec::with_capacity(4 << 20);
    println!("after reserving 4 MiB     {:>6} KiB", free());
    big.resize(4 << 20, 7);
    println!("after writing all of it   {:>6} KiB", free());
    let sum: u32 = big.iter().step_by(4096).map(|&b| b as u32).sum();
    drop(big);
    println!("after freeing it          {:>6} KiB", free());

    // Mixed small and medium blocks, freed in a different order.
    let mut seed = 12345u32;
    let mut next = || {
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        seed >> 16
    };
    let mut keep: Vec<String> = Vec::new();
    for i in 0..3000 {
        let len = (next() % 600) as usize;
        let c = (b'a' + (i % 26) as u8) as char;
        keep.push(core::iter::repeat(c).take(len).collect());
        if next() % 3 == 0 && !keep.is_empty() {
            let j = next() as usize % keep.len();
            keep.swap_remove(j);
        }
    }
    let bad = keep.iter().filter(|s| s.chars().any(|c| Some(c) != s.chars().next())).count();
    drop(keep);
    println!("after 3000 mixed blocks   {:>6} KiB", free());
    if bad == 0 && sum == 7 * 1024 {
        println!("memtest ok");
        0
    } else {
        println!("memtest failed: {} corrupt blocks", bad);
        1
    }
}
user::entry!(main);
