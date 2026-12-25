//! The memory functions the compiler expects to exist. Written with string
//! instructions so the compiler cannot turn them back into calls to
//! themselves.
use core::arch::asm;

#[no_mangle]
pub unsafe extern "C" fn memcpy(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    // LLVM reserves ESI, so swap the source pointer in and out around the copy.
    asm!("xchg {s}, esi", "rep movsb", "xchg {s}, esi", s = inout(reg) src => _,
         inout("ecx") n => _, inout("edi") dst => _, options(nostack, preserves_flags));
    dst
}

#[no_mangle]
pub unsafe extern "C" fn memmove(dst: *mut u8, src: *const u8, n: usize) -> *mut u8 {
    if (dst as usize) <= (src as usize) || (dst as usize) >= (src as usize) + n {
        return memcpy(dst, src, n);
    }
    // Overlapping with dst after src: copy backwards.
    asm!("xchg {s}, esi", "std", "rep movsb", "cld", "xchg {s}, esi",
         s = inout(reg) src.add(n - 1) => _, inout("ecx") n => _, inout("edi") dst.add(n - 1) => _,
         options(nostack));
    dst
}

#[no_mangle]
pub unsafe extern "C" fn memset(dst: *mut u8, c: i32, n: usize) -> *mut u8 {
    asm!("rep stosb", inout("ecx") n => _, inout("edi") dst => _, in("al") c as u8,
         options(nostack, preserves_flags));
    dst
}

#[no_mangle]
pub unsafe extern "C" fn memcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    let mut i = 0;
    while i < n {
        let (x, y) = (*a.add(i), *b.add(i));
        if x != y {
            return x as i32 - y as i32;
        }
        i += 1;
    }
    0
}

#[no_mangle]
pub unsafe extern "C" fn bcmp(a: *const u8, b: *const u8, n: usize) -> i32 {
    memcmp(a, b, n)
}

/// The precompiled `core` for this target is built with unwinding and
/// references this symbol. The kernel aborts on panic, so it is never called.
#[no_mangle]
pub extern "C" fn rust_eh_personality() {}

/// Also referenced by the precompiled `alloc`. Unreachable with panic=abort.
#[no_mangle]
pub extern "C" fn _Unwind_Resume() -> ! {
    crate::arch::halt_forever()
}
