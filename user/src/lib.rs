//! The user-side runtime for Ajanta programs: system call wrappers, `print!`,
//! and the memory functions the compiler needs. Programs run in ring 3 and
//! can only reach the kernel through `int 0x80`.
#![no_std]

extern crate alloc;

mod heap;

use alloc::{string::String, vec::Vec};
use core::arch::asm;
use core::fmt::{self, Write};

/// Raw system call: number in EAX, arguments in EBX, ECX, EDX and ESI.
/// LLVM will not let inline assembly name EBX or ESI, so those two values
/// are loaded from memory (through EDI) after saving the registers.
pub fn syscall(n: u32, a: u32, b: u32, c: u32, d: u32) -> i32 {
    let r: i32;
    let ad = [a, d];
    unsafe {
        asm!("push ebx", "push esi", "mov ebx, [edi]", "mov esi, [edi + 4]", "int 0x80", "pop esi", "pop ebx",
             in("edi") ad.as_ptr(), inout("eax") n => r, in("ecx") b, in("edx") c);
    }
    r
}

pub fn exit(code: i32) -> ! {
    syscall(0, code as u32, 0, 0, 0);
    loop {}
}

pub fn write(s: &str) {
    syscall(1, s.as_ptr() as u32, s.len() as u32, 0, 0);
}

pub fn sleep(ms: u32) {
    syscall(2, ms, 0, 0, 0);
}

pub fn getpid() -> u32 {
    syscall(3, 0, 0, 0, 0) as u32
}

pub fn uptime_ms() -> u32 {
    syscall(4, 0, 0, 0, 0) as u32
}

/// Reads a whole file into `buf`; returns the number of bytes or a negative error.
pub fn read_file(path: &str, buf: &mut [u8]) -> i32 {
    syscall(5, path.as_ptr() as u32, path.len() as u32, buf.as_mut_ptr() as u32, buf.len() as u32)
}

pub fn time() -> u32 {
    syscall(7, 0, 0, 0, 0) as u32
}

pub fn free_memory_kib() -> u32 {
    syscall(8, 0, 0, 0, 0) as u32
}

/// Moves the end of the heap by `delta` bytes and returns the old end.
/// Pages are mapped by the kernel when first touched.
pub fn sbrk(delta: i32) -> Option<*mut u8> {
    let r = syscall(12, delta as u32, 0, 0, 0);
    (r > 0).then_some(r as usize as *mut u8)
}

/// Reads from standard input. Returns 0 once the input is closed.
pub fn read(buf: &mut [u8]) -> usize {
    syscall(13, buf.as_mut_ptr() as u32, buf.len() as u32, 0, 0).max(0) as usize
}

/// The command line, split on spaces. The first word is the program.
pub fn args() -> Vec<String> {
    let mut buf = [0u8; 256];
    let n = (syscall(14, buf.as_mut_ptr() as u32, buf.len() as u32, 0, 0).max(0) as usize).min(buf.len());
    String::from_utf8_lossy(&buf[..n]).split_whitespace().map(String::from).collect()
}

/// Creates a copy of this process. Returns 0 in the child, the child's
/// id in the parent, or a negative error.
pub fn fork() -> i32 {
    syscall(15, 0, 0, 0, 0)
}

/// Replaces this process with the program at `path`. `args` is its whole
/// command line, program name first. Returns only on failure.
pub fn exec(path: &str, args: &str) -> i32 {
    syscall(16, path.as_ptr() as u32, path.len() as u32, args.as_ptr() as u32, args.len() as u32)
}

/// Waits for process `pid` to end and returns its exit code, or -1 if it
/// was stopped rather than exiting.
pub fn wait(pid: u32) -> i32 {
    syscall(17, pid, 0, 0, 0)
}

pub const STDIN: u32 = 0;
pub const STDOUT: u32 = 1;

/// How `open` treats the file.
#[derive(Clone, Copy)]
pub enum Mode {
    Read = 0,
    /// Create the file, or empty it if it exists.
    Write = 1,
    Append = 2,
}

/// Opens a file and returns its descriptor, or a negative error.
pub fn open(path: &str, mode: Mode) -> i32 {
    syscall(20, path.as_ptr() as u32, path.len() as u32, mode as u32, 0)
}

pub fn close(fd: u32) -> i32 {
    syscall(21, fd, 0, 0, 0)
}

/// Reads from a descriptor. Returns 0 at the end of the input.
pub fn read_fd(fd: u32, buf: &mut [u8]) -> i32 {
    syscall(18, fd, buf.as_mut_ptr() as u32, buf.len() as u32, 0)
}

pub fn write_fd(fd: u32, data: &[u8]) -> i32 {
    syscall(19, fd, data.as_ptr() as u32, data.len() as u32, 0)
}

/// Makes a pipe: returns its read end and its write end.
pub fn pipe() -> Option<(u32, u32)> {
    let mut fds = [0u32; 2];
    (syscall(22, fds.as_mut_ptr() as u32, 0, 0, 0) == 0).then_some((fds[0], fds[1]))
}

/// Makes descriptor `new` refer to the file `old` refers to.
pub fn dup2(old: u32, new: u32) -> i32 {
    syscall(23, old, new, 0, 0)
}

/// A thread of this program. `join` waits for it and frees its stack.
pub struct Thread {
    pub id: u32,
    stack: Option<Vec<u8>>,
}

const THREAD_STACK: usize = 64 << 10;

/// Runs `f(arg)` in a new thread that shares this program's memory.
pub fn spawn(f: fn(usize), arg: usize) -> Option<Thread> {
    let stack: Vec<u8> = Vec::with_capacity(THREAD_STACK);
    // What the thread runs: kept on the heap until it starts.
    let job = alloc::boxed::Box::into_raw(alloc::boxed::Box::new((f, arg)));
    let top = stack.as_ptr() as u32 + THREAD_STACK as u32;
    let id = syscall(24, trampoline as *const () as u32, job as u32, top, 0);
    if id < 0 {
        drop(unsafe { alloc::boxed::Box::from_raw(job) });
        return None;
    }
    Some(Thread { id: id as u32, stack: Some(stack) })
}

extern "C" fn trampoline(job: *mut (fn(usize), usize)) -> ! {
    let (f, arg) = *unsafe { alloc::boxed::Box::from_raw(job) };
    f(arg);
    exit(0)
}

impl Thread {
    pub fn join(mut self) -> i32 {
        let code = wait(self.id);
        drop(self.stack.take());
        code
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        // Not joined: the thread may still be using its stack, so keep it.
        if let Some(s) = self.stack.take() {
            core::mem::forget(s);
        }
    }
}

static mut ON_INTERRUPT: Option<fn()> = None;

/// Runs `f` when the user presses Ctrl+C, instead of ending the program.
/// `f` runs on the program's own stack between two of its instructions,
/// like a Unix signal handler, so it should only set flags or print.
pub fn on_interrupt(f: fn()) {
    unsafe { ON_INTERRUPT = Some(f) };
    syscall(27, sig_entry as *const () as u32, 0, 0, 0);
}

/// Goes back to ending the program on Ctrl+C.
pub fn default_interrupt() {
    syscall(27, 0, 0, 0, 0);
}

/// Where the kernel sends a signal: `saved` is the interrupted state,
/// which sigreturn puts back.
extern "C" fn sig_entry(saved: u32) -> ! {
    if let Some(f) = unsafe { ON_INTERRUPT } {
        f();
    }
    syscall(28, saved, 0, 0, 0);
    unreachable!("sigreturn came back")
}

/// Maps the shared memory region `name` (created with `size` bytes if
/// it is new). Every process that opens the same name sees the same
/// bytes at the same address.
pub fn shm_open(name: &str, size: usize) -> Option<&'static mut [u8]> {
    let addr = syscall(29, name.as_ptr() as u32, name.len() as u32, size as u32, 0);
    if addr <= 0 {
        return None;
    }
    let len = size.div_ceil(4096) * 4096;
    Some(unsafe { core::slice::from_raw_parts_mut(addr as u32 as *mut u8, len) })
}

/// Opens a TCP connection and returns its file descriptor, or a negative
/// error: -2 for an unknown host, -111 when it can't connect.
pub fn connect(host: &str, port: u16) -> i32 {
    syscall(31, host.as_ptr() as u32, host.len() as u32, port as u32, 0)
}

/// Maps a whole file into memory, read only as its pages are touched.
pub fn mmap(path: &str) -> Option<&'static [u8]> {
    let mut size = 0u32;
    let addr = syscall(32, path.as_ptr() as u32, path.len() as u32, &mut size as *mut u32 as u32, 0);
    (addr > 0).then(|| unsafe { core::slice::from_raw_parts(addr as usize as *const u8, size as usize) })
}

/// The names in directory `path`, directories with a trailing /.
pub fn read_dir(path: &str) -> Option<Vec<String>> {
    let mut buf = alloc::vec![0u8; 4096];
    loop {
        let n = syscall(30, path.as_ptr() as u32, path.len() as u32, buf.as_mut_ptr() as u32, buf.len() as u32);
        if n < 0 {
            return None;
        }
        if n as usize <= buf.len() {
            let text = String::from_utf8_lossy(&buf[..n as usize]);
            return Some(text.lines().map(String::from).collect());
        }
        buf.resize(n as usize, 0);
    }
}

/// Sleeps while `word` holds `expected`.
pub fn futex_wait(word: &core::sync::atomic::AtomicU32, expected: u32) {
    syscall(25, word as *const _ as u32, expected, 0, 0);
}

/// Wakes up to `n` threads sleeping on `word`.
pub fn futex_wake(word: &core::sync::atomic::AtomicU32, n: u32) {
    syscall(26, word as *const _ as u32, n, 0, 0);
}

/// A lock that sleeps in the kernel when it has to wait (the classic
/// three-state futex mutex): 0 free, 1 held, 2 held with waiters. Taking
/// and releasing a free lock makes no system call at all.
pub struct Mutex<T> {
    state: core::sync::atomic::AtomicU32,
    value: core::cell::UnsafeCell<T>,
}

unsafe impl<T: Send> Sync for Mutex<T> {}

pub struct Guard<'a, T> {
    m: &'a Mutex<T>,
}

impl<T> Mutex<T> {
    pub const fn new(v: T) -> Mutex<T> {
        Mutex { state: core::sync::atomic::AtomicU32::new(0), value: core::cell::UnsafeCell::new(v) }
    }

    pub fn lock(&self) -> Guard<'_, T> {
        use core::sync::atomic::Ordering::*;
        if self.state.compare_exchange(0, 1, Acquire, Relaxed).is_err() {
            // Mark the lock contended and sleep until it is free.
            while self.state.swap(2, Acquire) != 0 {
                futex_wait(&self.state, 2);
            }
        }
        Guard { m: self }
    }
}

impl<T> Drop for Guard<'_, T> {
    fn drop(&mut self) {
        use core::sync::atomic::Ordering::*;
        if self.m.state.swap(0, Release) == 2 {
            futex_wake(&self.m.state, 1);
        }
    }
}

impl<T> core::ops::Deref for Guard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { &*self.m.value.get() }
    }
}

impl<T> core::ops::DerefMut for Guard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { &mut *self.m.value.get() }
    }
}

/// Standard input with a small buffer, so reading a line at a time does
/// not make a system call per byte.
pub struct Stdin {
    buf: Vec<u8>,
    done: bool,
}

impl Stdin {
    pub const fn new() -> Stdin {
        Stdin { buf: Vec::new(), done: false }
    }

    /// The next line without its newline, or None at the end of input.
    pub fn line(&mut self) -> Option<String> {
        loop {
            if let Some(i) = self.buf.iter().position(|&b| b == b'\n') {
                let rest = self.buf.split_off(i + 1);
                let mut line = core::mem::replace(&mut self.buf, rest);
                line.pop();
                return Some(String::from_utf8_lossy(&line).into());
            }
            if self.done {
                return (!self.buf.is_empty()).then(|| String::from_utf8_lossy(&core::mem::take(&mut self.buf)).into());
            }
            let mut chunk = [0u8; 512];
            let n = read(&mut chunk);
            if n == 0 {
                self.done = true;
            }
            self.buf.extend_from_slice(&chunk[..n]);
        }
    }

    /// Everything left on the input.
    pub fn all(&mut self) -> String {
        let mut out = String::new();
        while let Some(l) = self.line() {
            out.push_str(&l);
            out.push('\n');
        }
        out
    }
}

/// A window on the Ajanta desktop, drawn from a whole-frame pixel buffer.
pub struct Window {
    pub id: u32,
    pub w: u32,
    pub h: u32,
}

pub enum Event {
    Key(u32),
    Down { x: i32, y: i32, right: bool },
    Up { x: i32, y: i32 },
    Drag { x: i32, y: i32 },
    Wheel(i32),
    Close,
}

impl Window {
    pub fn open(title: &str, w: u32, h: u32) -> Option<Window> {
        let id = syscall(9, w, h, title.as_ptr() as u32, title.len() as u32);
        (id > 0).then_some(Window { id: id as u32, w, h })
    }

    /// `pixels` must hold w * h values of 0xRRGGBB.
    pub fn draw(&self, pixels: &[u32]) {
        syscall(10, self.id, pixels.as_ptr() as u32, (pixels.len() * 4) as u32, 0);
    }

    pub fn event(&self) -> Option<Event> {
        let mut r = [0u32; 4];
        if syscall(11, self.id, r.as_mut_ptr() as u32, 0, 0) != 1 {
            return None;
        }
        Some(match r[0] {
            1 => Event::Key(r[1]),
            2 => Event::Down { x: r[1] as i32, y: r[2] as i32, right: r[3] != 0 },
            3 => Event::Up { x: r[1] as i32, y: r[2] as i32 },
            4 => Event::Drag { x: r[1] as i32, y: r[2] as i32 },
            6 => Event::Wheel(r[1] as i32),
            _ => Event::Close,
        })
    }
}

pub struct Out;

impl Write for Out {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        write(s);
        Ok(())
    }
}

#[macro_export]
macro_rules! print {
    ($($t:tt)*) => {{ let _ = core::fmt::Write::write_fmt(&mut $crate::Out, format_args!($($t)*)); }};
}

#[macro_export]
macro_rules! println {
    ($($t:tt)*) => {{ $crate::print!($($t)*); $crate::write("\n"); }};
}

pub struct Err;

impl Write for Err {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        write_fd(2, s.as_bytes());
        Ok(())
    }
}

/// Prints to descriptor 2, which stays on the console when a shell sends
/// the output somewhere else.
#[macro_export]
macro_rules! eprintln {
    ($($t:tt)*) => {{ let _ = core::fmt::Write::write_fmt(&mut $crate::Err, format_args!($($t)*)); $crate::write_fd(2, b"\n"); }};
}

/// Defines `_start`, which calls `main` and exits with its result.
#[macro_export]
macro_rules! entry {
    ($main:path) => {
        #[no_mangle]
        pub extern "C" fn _start() -> ! {
            $crate::exit($main())
        }
    };
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    print!("panic: {}\n", info);
    exit(101)
}

// The memory functions the compiler calls. Volatile accesses keep LLVM
// from turning these loops back into calls to themselves.
use core::ffi::c_void;

#[no_mangle]
pub unsafe extern "C" fn memcpy(d: *mut c_void, s: *const c_void, n: usize) -> *mut c_void {
    let (dp, sp) = (d as *mut u8, s as *const u8);
    let mut i = 0;
    while i < n { *dp.add(i) = core::ptr::read_volatile(sp.add(i)); i += 1; }
    d
}

#[no_mangle]
pub unsafe extern "C" fn memmove(d: *mut c_void, s: *const c_void, n: usize) -> *mut c_void {
    if (d as usize) < (s as usize) {
        memcpy(d, s, n)
    } else {
        let (dp, sp) = (d as *mut u8, s as *const u8);
        let mut i = n;
        while i > 0 { i -= 1; *dp.add(i) = core::ptr::read_volatile(sp.add(i)); }
        d
    }
}

#[no_mangle]
pub unsafe extern "C" fn memset(d: *mut c_void, c: i32, n: usize) -> *mut c_void {
    let dp = d as *mut u8;
    let mut i = 0;
    while i < n { core::ptr::write_volatile(dp.add(i), c as u8); i += 1; }
    d
}

#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    let (a, b) = (a as *const u8, b as *const u8);
    let mut i = 0;
    while i < n {
        let (x, y) = (core::ptr::read_volatile(a.add(i)), core::ptr::read_volatile(b.add(i)));
        if x != y { return x as i32 - y as i32 }
        i += 1;
    }
    0
}

#[no_mangle]
pub unsafe extern "C" fn bcmp(a: *const c_void, b: *const c_void, n: usize) -> i32 {
    memcmp(a, b, n)
}

#[no_mangle]
pub extern "C" fn rust_eh_personality() {}

#[no_mangle]
pub extern "C" fn _Unwind_Resume() -> ! {
    exit(102)
}
