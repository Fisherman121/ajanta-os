//! Tries to read kernel memory. The page is mapped supervisor-only, so the
//! CPU raises a page fault and the kernel stops this program, not itself.
#![no_std]
#![no_main]
use user::println;

fn main() -> i32 {
    println!("Reading the kernel at 0x00100000 from ring 3...");
    let v = unsafe { core::ptr::read_volatile(0x0010_0000 as *const u32) };
    println!("This line should never print ({:#x}).", v);
    1
}
user::entry!(main);
