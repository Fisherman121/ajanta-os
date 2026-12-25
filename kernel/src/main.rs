//! Ajanta kernel.
#![no_std]
#![no_main]

mod arch;
mod bootinfo;
mod libc;
#[macro_use]
mod log;
mod serial;

use bootinfo::BootInfo;

#[no_mangle]
pub extern "C" fn kmain(info: &'static BootInfo) -> ! {
    serial::init();
    kprintln!("Ajanta kernel starting");
    kprintln!("AJANTA READY");
    kprintln!("boot drive {:#x}, kernel {} sectors", info.boot_drive, info.kernel_sectors);
    for e in info.memory_map() {
        kprintln!("  mem {:#010x} len {:#010x} type {}", { e.base } as u32, { e.len } as u32, { e.kind });
    }
    arch::halt_forever()
}

#[panic_handler]
fn panic(p: &core::panic::PanicInfo) -> ! {
    arch::cli();
    kprintln!("KERNEL PANIC: {}", p);
    arch::halt_forever()
}
