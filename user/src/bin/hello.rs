//! The smallest program: prints who and where it is.
#![no_std]
#![no_main]
use user::println;

fn main() -> i32 {
    println!("Hello from user mode.");
    println!("I am process {}, running in ring 3 at {:p}.", user::getpid(), main as fn() -> i32);
    println!("The kernel has {} KiB of free memory.", user::free_memory_kib());
    0
}
user::entry!(main);
