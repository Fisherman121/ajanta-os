//! CMOS real-time clock.
use crate::arch::{inb, outb};

#[derive(Clone, Copy, Default)]
pub struct DateTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

fn reg(r: u8) -> u8 {
    unsafe {
        outb(0x70, r);
        inb(0x71)
    }
}

pub fn now() -> DateTime {
    let flags = crate::arch::irq_save();
    while reg(0x0A) & 0x80 != 0 {} // wait while an update is in progress
    let b = reg(0x0B);
    let bcd = |v: u8| if b & 0x04 == 0 { (v & 0x0F) + (v >> 4) * 10 } else { v };
    let mut hour = reg(0x04);
    let pm = hour & 0x80 != 0;
    hour = bcd(hour & 0x7F);
    if b & 0x02 == 0 && pm {
        hour = (hour % 12) + 12; // 12 hour mode
    }
    let t = DateTime {
        year: 2000 + bcd(reg(0x09)) as u16,
        month: bcd(reg(0x08)),
        day: bcd(reg(0x07)),
        hour,
        minute: bcd(reg(0x02)),
        second: bcd(reg(0x00)),
    };
    crate::arch::irq_restore(flags);
    t
}
