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

const DAYS_BEFORE_MONTH: [u32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];

fn leap(y: u32) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

impl DateTime {
    /// Seconds since 1970-01-01 00:00 UTC.
    pub fn to_unix(&self) -> u32 {
        let y = self.year as u32;
        let mut days = (1970..y).map(|y| if leap(y) { 366 } else { 365 }).sum::<u32>();
        days += DAYS_BEFORE_MONTH[(self.month.clamp(1, 12) - 1) as usize] + self.day as u32 - 1;
        if self.month > 2 && leap(y) {
            days += 1;
        }
        days * 86400 + self.hour as u32 * 3600 + self.minute as u32 * 60 + self.second as u32
    }

    pub fn from_unix(t: u32) -> DateTime {
        let mut days = t / 86400;
        let rem = t % 86400;
        let mut year = 1970;
        loop {
            let n = if leap(year) { 366 } else { 365 };
            if days < n {
                break;
            }
            days -= n;
            year += 1;
        }
        let mut month = 12;
        while month > 1 {
            let start = DAYS_BEFORE_MONTH[month - 1] + if month > 2 && leap(year) { 1 } else { 0 };
            if days >= start {
                days -= start;
                break;
            }
            month -= 1;
        }
        DateTime {
            year: year as u16, month: month as u8, day: days as u8 + 1,
            hour: (rem / 3600) as u8, minute: (rem / 60 % 60) as u8, second: (rem % 60) as u8,
        }
    }
}

/// Minutes east of UTC. The web page writes the visitor's offset into the
/// MBR (offset 0x1B8) before boot; the kernel reads it once at start.
static mut UTC_OFFSET_MIN: i32 = 0;

pub fn load_utc_offset() {
    let mut mbr = [0u8; 512];
    if super::ata::read(0, &mut mbr).is_ok() {
        let v = i16::from_le_bytes([mbr[0x1B8], mbr[0x1B9]]) as i32;
        if (-14 * 60..=14 * 60).contains(&v) {
            unsafe { UTC_OFFSET_MIN = v };
        }
    }
}

pub fn utc_offset_min() -> i32 {
    unsafe { UTC_OFFSET_MIN }
}

pub fn local_now() -> DateTime {
    DateTime::from_unix((now().to_unix() as i64 + utc_offset_min() as i64 * 60) as u32)
}
