//! Ajanta kernel.
#![no_std]
#![no_main]

extern crate alloc;

#[macro_use]
mod log;
mod apps;
mod arch;
mod bootinfo;
mod drivers;
mod fd;
mod fs;
mod gui;
mod image;
mod libc;
mod mm;
mod net;
mod serial;
mod keyboard;
mod process;
mod sync;
mod symbols;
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
    arch::fpu_init();
    task::init();
    arch::sti();
    scheduler_selftest();
    let pci = drivers::pci::scan();
    for d in &pci {
        kprintln!("  pci {:02x}:{:02x}.{} {:04x}:{:04x} {}", d.bus, d.slot, d.func, d.vendor, d.device,
                  drivers::pci::class_name(d.class, d.subclass));
    }
    let have_display = drivers::display::init(&pci);
    gui::canvas::set_font(info.font());
    let step = || if have_display { gui::boot::show(); time::spin_ms(120); };
    step();
    match drivers::ata::init() {
        Some(n) => kprintln!("[ ok ] disk: ATA primary master, {} MiB", n / 2048),
        None => kprintln!("[fail] disk: no ATA drive"),
    }
    drivers::rtc::load_utc_offset();
    step();
    let t = drivers::rtc::now();
    kprintln!("[ ok ] clock: {}-{:02}-{:02} {:02}:{:02}:{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second);
    drivers::mouse::init();
    net::init(&pci);
    step();
    if let Err(e) = fs::mount() {
        kprintln!("[fail] fs: {}", e);
    }
    fs_selftest();
    step();
    time::spin_ms(400);
    gui::boot::login();
    task::spawn("compositor", gui::compositor::run);
    task::become_idle()
}

/// Two tasks that never yield must both make progress: that only happens if
/// the timer preempts them.
fn scheduler_selftest() {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static A: AtomicU32 = AtomicU32::new(0);
    static B: AtomicU32 = AtomicU32::new(0);
    let a = task::spawn("spin-a", || loop { A.fetch_add(1, Relaxed); });
    let b = task::spawn("spin-b", || loop { B.fetch_add(1, Relaxed); });
    task::sleep_ms(200);
    task::kill(a);
    task::kill(b);
    let (x, y) = (A.load(Relaxed), B.load(Relaxed));
    assert!(x > 0 && y > 0, "preemption failed");
    kprintln!("[ ok ] preemption: two busy tasks both ran ({} and {} loops)", x, y);
}

fn fs_selftest() {
    let motd = fs::read_to_string("/etc/motd").unwrap_or_default();
    let big: alloc::vec::Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
    let before = fs::usage().0;
    fs::write("/tmp-selftest", &big).expect("write");
    let back = fs::read("/tmp-selftest").expect("read");
    fs::remove("/tmp-selftest").expect("remove");
    assert!(back == big, "fs readback mismatch");
    assert_eq!(before, fs::usage().0, "fs leaked blocks");
    kprintln!("[ ok ] fs: read /etc/motd ({} bytes), 300 KB write and readback match (double indirect)", motd.len());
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
