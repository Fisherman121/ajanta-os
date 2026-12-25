//! System calls. A user program puts the call number in EAX and up to
//! three arguments in EBX, ECX and EDX, then executes `int 0x80`. The
//! result comes back in EAX; negative values are errors.
use crate::arch::idt::Frame;
use crate::mm::paging::{USER_BASE, USER_END};

pub const EXIT: u32 = 0;
pub const WRITE: u32 = 1;
pub const SLEEP: u32 = 2;
pub const GETPID: u32 = 3;
pub const UPTIME: u32 = 4;
pub const READ_FILE: u32 = 5;
pub const YIELD: u32 = 6;
pub const TIME: u32 = 7;
pub const FREE_MEMORY: u32 = 8;

const EFAULT: i32 = -14;
const ENOENT: i32 = -2;

/// A user pointer is only accepted if the whole range is in user memory.
/// A range that is in user memory but not mapped faults, which ends the
/// program, never the kernel.
fn user_range(ptr: u32, len: u32) -> Option<(*mut u8, usize)> {
    let (p, n) = (ptr as usize, len as usize);
    (p >= USER_BASE && n <= USER_END - p && n < 1 << 20).then_some((p as *mut u8, n))
}

pub fn dispatch(f: &mut Frame) {
    // Interrupt gates enter with interrupts off. A system call may take a
    // while (file reads, sleeping), so let the timer keep preempting it.
    crate::arch::sti();
    let (a, b, c) = (f.ebx, f.ecx, f.edx);
    let r: i32 = match f.eax {
        EXIT => {
            if let Some(p) = crate::task::current_pipe() {
                p.lock().exit = Some(a as i32);
            }
            crate::task::exit();
        }
        WRITE => match user_range(a, b) {
            Some((p, n)) => {
                let bytes = unsafe { core::slice::from_raw_parts(p, n) };
                let text = alloc::string::String::from_utf8_lossy(bytes);
                match crate::task::current_pipe() {
                    Some(pipe) => pipe.lock().text.push_str(&text),
                    None => crate::log::print(format_args!("{}", text)),
                }
                n as i32
            }
            None => EFAULT,
        },
        SLEEP => {
            crate::task::sleep_ms(a);
            0
        }
        GETPID => crate::task::current_id() as i32,
        UPTIME => crate::time::uptime_ms() as i32,
        READ_FILE => match (user_range(a, b), user_range(c, f.esi)) {
            (Some((pp, pn)), Some((bp, bn))) => {
                let path = unsafe { core::slice::from_raw_parts(pp, pn) };
                match core::str::from_utf8(path).ok().and_then(|p| crate::fs::read(p).ok()) {
                    Some(data) => {
                        let n = data.len().min(bn);
                        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), bp, n) };
                        n as i32
                    }
                    None => ENOENT,
                }
            }
            _ => EFAULT,
        },
        YIELD => {
            crate::task::yield_now();
            0
        }
        TIME => crate::drivers::rtc::local_now().to_unix() as i32,
        FREE_MEMORY => (crate::mm::frame::stats().0 * 4) as i32,
        _ => -38, // ENOSYS
    };
    f.eax = r as u32;
}
