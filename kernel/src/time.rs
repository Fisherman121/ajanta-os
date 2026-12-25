//! Programmable interval timer (channel 0) driving the system tick.
use crate::arch::{idt::Frame, outb};
use core::sync::atomic::{AtomicU32, Ordering};

pub const HZ: u32 = 100;
static TICKS: AtomicU32 = AtomicU32::new(0);

pub fn init() {
    let divisor = 1_193_182 / HZ;
    unsafe {
        outb(0x43, 0x36); // channel 0, lobyte/hibyte, square wave
        outb(0x40, divisor as u8);
        outb(0x40, (divisor >> 8) as u8);
    }
    crate::arch::idt::set_irq_handler(0, on_tick);
}

fn on_tick(_f: &mut Frame) {
    TICKS.fetch_add(1, Ordering::Relaxed);
    crate::task::tick();
}

pub fn ticks() -> u32 {
    TICKS.load(Ordering::Relaxed)
}

pub fn uptime_ms() -> u32 {
    ticks() * (1000 / HZ)
}

/// Busy wait with interrupts on. Only for early boot, before tasks exist.
pub fn spin_ms(ms: u32) {
    let end = ticks() + ms / (1000 / HZ) + 1;
    while ticks() < end {
        unsafe { core::arch::asm!("sti; hlt") };
    }
}
