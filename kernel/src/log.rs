//! Kernel log. Lines go to the serial port and into a ring buffer that the
//! boot screen and the `dmesg` command read back.
use core::fmt::{self, Write};

const LOG_SIZE: usize = 16384;
static mut BUF: [u8; LOG_SIZE] = [0; LOG_SIZE];
static mut LEN: usize = 0;

struct Sink;

impl Write for Sink {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        for b in s.bytes() {
            if b == b'\n' {
                crate::serial::write_byte(b'\r');
            }
            crate::serial::write_byte(b);
            unsafe {
                if LEN < LOG_SIZE {
                    BUF[LEN] = b;
                    LEN += 1;
                }
            }
        }
        Ok(())
    }
}

pub fn print(args: fmt::Arguments) {
    let flags = crate::arch::irq_save();
    let _ = Sink.write_fmt(args);
    crate::arch::irq_restore(flags);
}

/// Everything logged so far (up to the first 16 KiB).
pub fn contents() -> &'static str {
    unsafe {
        let s = core::slice::from_raw_parts(core::ptr::addr_of!(BUF) as *const u8, LEN);
        core::str::from_utf8_unchecked(s)
    }
}

#[macro_export]
macro_rules! kprintln {
    ($($t:tt)*) => {{
        $crate::log::print(format_args!($($t)*));
        $crate::log::print(format_args!("\n"));
    }};
}
