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

/// Resets the machine through the keyboard controller.
pub fn reboot() -> ! {
    cli();
    unsafe {
        while inb(0x64) & 2 != 0 {}
        outb(0x64, 0xFE);
    }
    halt_forever()
}

/// CPU vendor string from CPUID leaf 0.
pub fn cpu_vendor() -> [u8; 12] {
    let r = unsafe { core::arch::x86::__cpuid(0) };
    let mut v = [0u8; 12];
    v[0..4].copy_from_slice(&r.ebx.to_le_bytes());
    v[4..8].copy_from_slice(&r.edx.to_le_bytes());
    v[8..12].copy_from_slice(&r.ecx.to_le_bytes());
    v
}

/// Time stamp counter, used to seed random numbers.
pub fn rdtsc() -> u64 {
    let (lo, hi): (u32, u32);
    unsafe { core::arch::asm!("rdtsc", out("eax") lo, out("edx") hi, options(nomem, nostack)) };
    (hi as u64) << 32 | lo as u64
}

/// Turns the x87 FPU on for user programs: no emulation (EM), native
/// error reporting (NE) and WAIT honouring TS (MP), then a clean state.
pub fn fpu_init() {
    unsafe {
        core::arch::asm!(
            "mov eax, cr0", "and eax, 0xFFFFFFF3", "or eax, 0x22", "mov cr0, eax", "fninit",
            out("eax") _,
        );
    }
}
