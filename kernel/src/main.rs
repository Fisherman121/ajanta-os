//! Ajanta kernel.
#![no_std]
#![no_main]

extern crate alloc;

#[macro_use]
mod log;
mod arch;
mod bootinfo;
mod libc;
mod mm;
mod serial;
mod keyboard;
mod sync;
mod syscall;
mod task;
mod time;

use bootinfo::BootInfo;

#[no_mangle]
pub extern "C" fn kmain(info: &'static BootInfo) -> ! {
    serial::init();
    kprintln!("Ajanta kernel starting");
    kprintln!("boot drive {:#x}, kernel {} sectors", info.boot_drive, info.kernel_sectors);
    for e in info.memory_map() {
        kprintln!("  mem {:#010x} len {:#010x} type {}", { e.base } as u32, { e.len } as u32, { e.kind });
    }
    mm::frame::init(info);
    let ram = info.memory_map().iter().filter(|r| { r.kind } == 1)
        .map(|r| ({ r.base } + { r.len }) as usize).max().unwrap_or(16 << 20);
    mm::paging::init(ram);
    heap_selftest();
    arch::gdt::init();
    arch::idt::init();
    arch::pic::init();
    time::init();
    keyboard::init();
    arch::sti();
    time::spin_ms(50);
    kprintln!("timer running, {} ticks", time::ticks());
    kprintln!("AJANTA READY");
    loop {
        while let Some(k) = keyboard::poll() {
            kprintln!("key {:?}", k.key);
        }
        unsafe { core::arch::asm!("hlt") };
    }
}

fn heap_selftest() {
    use alloc::{boxed::Box, vec::Vec};
    let mut v: Vec<u32> = Vec::new();
    for i in 0..10_000 {
        v.push(i);
    }
    let b = Box::new([7u8; 100_000]);
    let sum: u32 = v.iter().sum();
    drop(v);
    let h = mm::heap::HEAP.lock();
    kprintln!("[ ok ] heap: {} KiB mapped, {} bytes in use, check {} {}", h.size() / 1024, h.in_use, sum, b[99_999]);
}

#[panic_handler]
fn panic(p: &core::panic::PanicInfo) -> ! {
    arch::cli();
    kprintln!("KERNEL PANIC: {}", p);
    arch::halt_forever()
}
