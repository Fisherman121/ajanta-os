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
pub const WIN_OPEN: u32 = 9;
pub const WIN_DRAW: u32 = 10;
pub const WIN_EVENT: u32 = 11;
pub const SBRK: u32 = 12;

/// Windows opened by user programs, by owning task. The compositor drops
/// a window when its task ends; the handle here is dropped on the next open.
static WINDOWS: crate::sync::IrqLock<alloc::vec::Vec<(u32, crate::gui::wm::Win)>> =
    crate::sync::IrqLock::new(alloc::vec::Vec::new());

fn win_open(w: u32, h: u32, title: &str) -> i32 {
    if !(16..=760).contains(&w) || !(16..=520).contains(&h) {
        return -22; // EINVAL
    }
    let me = crate::task::current_id();
    let dead: alloc::vec::Vec<_> = {
        let mut list = WINDOWS.lock();
        let (gone, keep): (alloc::vec::Vec<_>, alloc::vec::Vec<_>) =
            core::mem::take(&mut *list).into_iter().partition(|(t, _)| !crate::task::exists(*t));
        *list = keep;
        gone
    };
    drop(dead); // closes those windows outside the lock
    let win = crate::gui::wm::Win::new(title, w as i32, h as i32);
    let id = win.id as i32;
    WINDOWS.lock().push((me, win));
    id
}

fn with_window<R>(id: u32, f: impl FnOnce(&crate::gui::wm::Win) -> R) -> Option<R> {
    let me = crate::task::current_id();
    let list = WINDOWS.lock();
    list.iter().find(|(t, w)| *t == me && w.id == id).map(|(_, w)| f(w))
}

/// Copies a whole frame of 32-bit pixels from the program into its window.
fn win_draw(id: u32, ptr: u32, len: u32) -> i32 {
    let Some((w, h)) = with_window(id, |win| win.size()) else { return -9 };
    let bytes = (w * h * 4) as u32;
    let Some((p, _)) = user_range(ptr, len.min(bytes)).filter(|_| len >= bytes) else { return EFAULT };
    let src = unsafe { core::slice::from_raw_parts(p as *const u32, (w * h) as usize) };
    with_window(id, |win| win.draw(|c| c.px.copy_from_slice(src)));
    0
}

/// Writes the next event as four u32s: kind, a, b, c. Returns 1, or 0 if none.
fn win_event(id: u32, out: u32) -> i32 {
    use crate::gui::wm::Event;
    use crate::keyboard::Key;
    let Some((p, _)) = user_range(out, 16) else { return EFAULT };
    let Some(ev) = with_window(id, |win| win.poll()) else { return -9 };
    let rec: [u32; 4] = match ev {
        None => return 0,
        Some(Event::Key(k)) => {
            let code = match k.key {
                Key::Char(c) => c as u32,
                Key::Enter => 10,
                Key::Backspace => 8,
                Key::Escape => 27,
                Key::Up => 0x100, Key::Down => 0x101, Key::Left => 0x102, Key::Right => 0x103,
                _ => 0,
            };
            [1, code, 0, 0]
        }
        Some(Event::Down { x, y, right }) => [2, x as u32, y as u32, right as u32],
        Some(Event::Up { x, y }) => [3, x as u32, y as u32, 0],
        Some(Event::Drag { x, y }) => [4, x as u32, y as u32, 0],
        Some(Event::Wheel(d)) => [6, d as u32, 0, 0],
        Some(Event::Close) => [5, 0, 0, 0],
    };
    unsafe { core::ptr::copy_nonoverlapping(rec.as_ptr() as *const u8, p, 16) };
    1
}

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
        WIN_OPEN => match user_range(c, f.esi) {
            Some((p, n)) => {
                let t = unsafe { core::slice::from_raw_parts(p, n.min(40)) };
                win_open(a, b, core::str::from_utf8(t).unwrap_or("program"))
            }
            None => EFAULT,
        },
        WIN_DRAW => win_draw(a, b, c),
        WIN_EVENT => win_event(a, b),
        SBRK => crate::process::sbrk(a as i32).map(|p| p as i32).unwrap_or(-12), // ENOMEM
        _ => -38, // ENOSYS
    };
    f.eax = r as u32;
}
