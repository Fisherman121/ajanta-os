//! Global descriptor table and task state segment.
//!
//! The bootloader's GDT only has flat kernel segments. This one adds user
//! mode segments and a TSS, which the CPU reads to find the kernel stack
//! when an interrupt arrives while running in ring 3.

#[repr(C, packed)]
pub struct Tss {
    _link: u32,
    pub esp0: u32,
    pub ss0: u32,
    _rest: [u32; 23],
    _iomap: u32,
}

pub static mut TSS: Tss = Tss { _link: 0, esp0: 0, ss0: 0x10, _rest: [0; 23], _iomap: 104 << 16 };

static mut GDT: [u64; 6] = [
    0,
    0x00CF_9A00_0000_FFFF, // 0x08 kernel code
    0x00CF_9200_0000_FFFF, // 0x10 kernel data
    0x00CF_FA00_0000_FFFF, // 0x18 user code (DPL 3)
    0x00CF_F200_0000_FFFF, // 0x20 user data (DPL 3)
    0,                     // 0x28 TSS, filled in at init
];

#[repr(C, packed)]
struct Pointer {
    limit: u16,
    base: u32,
}

pub fn init() {
    unsafe {
        let base = core::ptr::addr_of!(TSS) as u64;
        let limit = (core::mem::size_of::<Tss>() - 1) as u64;
        GDT[5] = (limit & 0xFFFF)
            | ((base & 0xFF_FFFF) << 16)
            | (0x89 << 40) // present, 32-bit available TSS
            | (((limit >> 16) & 0xF) << 48)
            | (((base >> 24) & 0xFF) << 56);
        let ptr = Pointer { limit: (6 * 8 - 1) as u16, base: core::ptr::addr_of!(GDT) as u32 };
        core::arch::asm!(
            "lgdt [{p}]",
            "push 0x08",          // far return reloads CS
            "lea {t}, [2f]",
            "push {t}",
            "retf",
            "2:",
            "mov {t:x}, 0x10",
            "mov ds, {t:x}", "mov es, {t:x}", "mov fs, {t:x}", "mov gs, {t:x}", "mov ss, {t:x}",
            "mov {t:x}, 0x28",
            "ltr {t:x}",
            p = in(reg) &ptr, t = out(reg) _,
        );
    }
}

pub fn set_kernel_stack(esp0: u32) {
    unsafe { TSS.esp0 = esp0 }
}
