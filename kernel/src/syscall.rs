//! System calls. A user program puts the call number in EAX and up to
//! three arguments in EBX, ECX and EDX, then executes `int 0x80`. The
//! result comes back in EAX; negative values are errors.
use crate::arch::idt::Frame;
use crate::mm::paging::{USER_BASE, USER_END};
use alloc::string::String;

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
pub const READ: u32 = 13;
pub const ARGS: u32 = 14;
pub const FORK: u32 = 15;
pub const EXEC: u32 = 16;
pub const WAIT: u32 = 17;
pub const READ_FD: u32 = 18;
pub const WRITE_FD: u32 = 19;
pub const OPEN: u32 = 20;
pub const CLOSE: u32 = 21;
pub const PIPE: u32 = 22;
pub const DUP2: u32 = 23;
pub const THREAD: u32 = 24;
pub const FUTEX_WAIT: u32 = 25;
pub const FUTEX_WAKE: u32 = 26;
pub const SIGNAL: u32 = 27;
pub const SIGRETURN: u32 = 28;
pub const SHM_OPEN: u32 = 29;
pub const READDIR: u32 = 30;
pub const CONNECT: u32 = 31;
pub const MMAP: u32 = 32;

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

/// Reads from descriptor `fd` into the program's buffer.
fn read(fd: u32, buf: u32, len: u32) -> i32 {
    let Some((p, n)) = user_range(buf, len) else { return EFAULT };
    let Some(file) = crate::fd::get(fd) else { return crate::fd::EBADF };
    file.read(unsafe { core::slice::from_raw_parts_mut(p, n) })
}

fn write(fd: u32, buf: u32, len: u32) -> i32 {
    let Some((p, n)) = user_range(buf, len) else { return EFAULT };
    let Some(file) = crate::fd::get(fd) else { return crate::fd::EBADF };
    file.write(unsafe { core::slice::from_raw_parts(p, n) })
}

fn open(path: u32, len: u32, mode: u32) -> i32 {
    let Some((p, n)) = user_range(path, len) else { return EFAULT };
    let path = String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(p, n) }).into_owned();
    match crate::fd::open(&crate::process::resolve(&path), mode) {
        Ok(f) => crate::fd::install(f),
        Err(e) => e,
    }
}

/// Opens a TCP connection to `host`:`port` and returns it as a file
/// descriptor, so read, write and close work on it as on any file.
fn connect(host: u32, len: u32, port: u32) -> i32 {
    let Some((p, n)) = user_range(host, len) else { return EFAULT };
    let host = String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(p, n) }).into_owned();
    match crate::fd::connect(&host, port as u16) {
        Ok(f) => crate::fd::install(f),
        Err(e) => e,
    }
}

/// Lists a directory into `buf`: one entry per line, with a / after the
/// names of directories. Returns the length of the whole listing, which
/// may be more than fitted.
fn readdir(path: u32, len: u32, buf: u32, cap: u32) -> i32 {
    let (Some((p, n)), Some((out, room))) = (user_range(path, len), user_range(buf, cap)) else { return EFAULT };
    let path = String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(p, n) }).into_owned();
    match crate::fs::list(&crate::process::resolve(&path)) {
        Ok(entries) => {
            let mut text = String::new();
            for e in entries {
                text.push_str(&e.name);
                text.push_str(if e.is_dir { "/\n" } else { "\n" });
            }
            let k = text.len().min(room);
            unsafe { core::ptr::copy_nonoverlapping(text.as_ptr(), out, k) };
            text.len() as i32
        }
        Err(_) => ENOENT,
    }
}

/// Makes a pipe and writes its read and write descriptors to `out`.
fn pipe(out: u32) -> i32 {
    let Some((p, _)) = user_range(out, 8) else { return EFAULT };
    let (r, w) = crate::fd::pipe();
    let fds = [crate::fd::install(r) as u32, crate::fd::install(w) as u32];
    unsafe { core::ptr::copy_nonoverlapping(fds.as_ptr() as *const u8, p, 8) };
    0
}

/// Copies the command line into `buf` and returns its full length.
fn args(buf: u32, len: u32) -> i32 {
    let Some((p, n)) = user_range(buf, len) else { return EFAULT };
    let text = crate::task::current_pipe().map(|q| q.lock().args.clone()).unwrap_or_default();
    let k = n.min(text.len());
    unsafe { core::ptr::copy_nonoverlapping(text.as_ptr(), p, k) };
    text.len() as i32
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
    if f.eax == SIGRETURN {
        // Restores every register, so it must not write a result to EAX.
        if !crate::process::sigreturn(f, a) {
            f.eax = EFAULT as u32;
        }
        return;
    }
    let r: i32 = match f.eax {
        EXIT => {
            crate::fd::close_all();
            crate::process::record_exit(crate::task::current_id(), a as i32);
            crate::task::exit();
        }
        WRITE => write(1, a, b),
        SLEEP => {
            crate::task::sleep_ms(a);
            0
        }
        GETPID => crate::task::current_id() as i32,
        UPTIME => crate::time::uptime_ms() as i32,
        READ_FILE => match (user_range(a, b), user_range(c, f.esi)) {
            (Some((pp, pn)), Some((bp, bn))) => {
                let path = unsafe { core::slice::from_raw_parts(pp, pn) };
                match core::str::from_utf8(path).ok().and_then(|p| crate::fs::read(&crate::process::resolve(p)).ok()) {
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
        READ => read(0, a, b),
        READ_FD => read(a, b, c),
        WRITE_FD => write(a, b, c),
        OPEN => open(a, b, c),
        CLOSE => crate::fd::close(a),
        PIPE => pipe(a),
        DUP2 => crate::fd::dup2(a, b),
        THREAD => crate::process::thread(a, b, c),
        FUTEX_WAIT => crate::process::futex_wait(a, b),
        FUTEX_WAKE => crate::process::futex_wake(a, b),
        SIGNAL => match a {
            0 => crate::task::set_sig_handler(0) as i32,
            _ if user_range(a, 1).is_some() => crate::task::set_sig_handler(a) as i32,
            _ => EFAULT,
        },
        SHM_OPEN => match user_range(a, b).and_then(|(p, n)| core::str::from_utf8(unsafe { core::slice::from_raw_parts(p, n) }).ok()) {
            Some(name) => crate::process::shm_open(name, c as usize),
            None => EFAULT,
        },
        READDIR => readdir(a, b, c, f.esi),
        CONNECT => connect(a, b, c),
        MMAP => match (user_range(a, b), user_range(c, 4)) {
            (Some((p, n)), Some((out, _))) => {
                let path = String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(p, n) }).into_owned();
                match crate::process::mmap(&crate::process::resolve(&path)) {
                    Ok((addr, size)) => {
                        unsafe { (out as *mut u32).write_unaligned(size as u32) };
                        addr as i32
                    }
                    Err(e) => e,
                }
            }
            _ => EFAULT,
        },
        FORK => crate::process::fork(f),
        EXEC => match (user_range(a, b), user_range(c, f.esi)) {
            (Some((pp, pn)), Some((ap, an))) => {
                let path = String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(pp, pn) }).into_owned();
                let args = String::from_utf8_lossy(unsafe { core::slice::from_raw_parts(ap, an) }).into_owned();
                crate::process::exec(path, args)
            }
            _ => EFAULT,
        },
        WAIT => crate::process::wait(a),
        ARGS => args(a, b),
        SBRK => crate::process::sbrk(a as i32).map(|p| p as i32).unwrap_or(-12), // ENOMEM
        _ => -38, // ENOSYS
    };
    f.eax = r as u32;
}
