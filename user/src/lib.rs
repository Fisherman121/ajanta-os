//! The user-side runtime for Ajanta programs: system call wrappers, `print!`,
//! and the memory functions the compiler needs. Programs run in ring 3 and
//! can only reach the kernel through `int 0x80`.
#![no_std]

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

#[no_mangle]
pub unsafe extern "C" fn memcpy(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    let mut i = 0;
    while i < n { *d.add(i) = core::ptr::read_volatile(s.add(i)); i += 1; }
    d
}

#[no_mangle]
pub unsafe extern "C" fn memmove(d: *mut u8, s: *const u8, n: usize) -> *mut u8 {
    if (d as usize) < (s as usize) {
        memcpy(d, s, n)
    } else {
        let mut i = n;
        while i > 0 { i -= 1; *d.add(i) = core::ptr::read_volatile(s.add(i)); }
        d
    }
}

#[no_mangle]
pub unsafe extern "C" fn memset(d: *mut u8, c: i32, n: usize) -> *mut u8 {
    let mut i = 0;
    while i < n { core::ptr::write_volatile(d.add(i), c as u8); i += 1; }
    d
}

#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0;
    while i < n {
        let (x, y) = (core::ptr::read_volatile(a.add(i)), core::ptr::read_volatile(b.add(i)));
        if x != y { return x as i32 - y as i32 }
        i += 1;
    }
    0
}

#[no_mangle]
pub unsafe extern "C" fn bcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    memcmp(a, b, n)
}

#[no_mangle]
pub extern "C" fn rust_eh_personality() {}

#[no_mangle]
pub extern "C" fn _Unwind_Resume() -> ! {
    exit(102)
}
