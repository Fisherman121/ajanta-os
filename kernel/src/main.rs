//! Ajanta kernel.
#![no_std]
#![no_main]

#[macro_use]
mod log;
mod arch;
mod bootinfo;
mod libc;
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

#[panic_handler]
fn panic(p: &core::panic::PanicInfo) -> ! {
    arch::cli();
    kprintln!("KERNEL PANIC: {}", p);
    arch::halt_forever()
}
