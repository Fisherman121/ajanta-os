//! Small wrappers around x86 instructions.
use core::arch::asm;

#[inline]
pub unsafe fn outb(port: u16, v: u8) {
    asm!("out dx, al", in("dx") port, in("al") v, options(nomem, nostack, preserves_flags));
}
#[inline]
pub unsafe fn inb(port: u16) -> u8 {
    let v: u8;
    asm!("in al, dx", in("dx") port, out("al") v, options(nomem, nostack, preserves_flags));
    v
}
#[inline]
pub unsafe fn outw(port: u16, v: u16) {
    asm!("out dx, ax", in("dx") port, in("ax") v, options(nomem, nostack, preserves_flags));
}
#[inline]
pub unsafe fn inw(port: u16) -> u16 {
    let v: u16;
    asm!("in ax, dx", in("dx") port, out("ax") v, options(nomem, nostack, preserves_flags));
    v
}
#[inline]
pub unsafe fn outl(port: u16, v: u32) {
    asm!("out dx, eax", in("dx") port, in("eax") v, options(nomem, nostack, preserves_flags));
}
#[inline]
pub unsafe fn inl(port: u16) -> u32 {
    let v: u32;
    asm!("in eax, dx", in("dx") port, out("eax") v, options(nomem, nostack, preserves_flags));
    v
}

pub fn cli() {
    unsafe { asm!("cli", options(nomem, nostack)) }
}
pub fn sti() {
    unsafe { asm!("sti", options(nomem, nostack)) }
}

/// Disables interrupts and returns the previous EFLAGS.
pub fn irq_save() -> u32 {
    let f: u32;
    unsafe { asm!("pushfd", "pop {}", "cli", out(reg) f, options(nomem)) }
    f
}
pub fn irq_restore(f: u32) {
    if f & 0x200 != 0 {
        sti();
    }
}

pub fn halt_forever() -> ! {
    loop {
        unsafe { asm!("cli; hlt", options(nomem, nostack)) }
    }
}

pub mod gdt;
pub mod idt;
pub mod pic;
