//! Tries to read kernel memory. The page is mapped supervisor-only, so the
//! CPU raises a page fault and the kernel stops this program, not itself.
//! The read happens a few calls deep, so the backtrace the kernel prints
//! has something to show.
#![no_std]
#![no_main]
use user::println;

#[inline(never)]
fn peek(addr: usize) -> u32 {
    unsafe { core::ptr::read_volatile(addr as *const u32) }
}

#[inline(never)]
fn read_header(base: usize) -> u32 {
    core::hint::black_box(peek(core::hint::black_box(base)))
}

fn main() -> i32 {
    println!("Reading the kernel at 0x00100000 from ring 3...");
    let v = read_header(0x0010_0000);
    println!("This line should never print ({:#x}).", v);
    1
}
user::entry!(main);
