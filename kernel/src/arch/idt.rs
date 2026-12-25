//! Interrupt descriptor table and the common interrupt dispatcher.
use super::{outb, pic};

/// Register state pushed by isr.asm. Field order is the push order reversed.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub gs: u32, pub fs: u32, pub es: u32, pub ds: u32,
    pub edi: u32, pub esi: u32, pub ebp: u32, pub _esp: u32,
    pub ebx: u32, pub edx: u32, pub ecx: u32, pub eax: u32,
    pub vector: u32, pub err: u32,
    pub eip: u32, pub cs: u32, pub eflags: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Gate {
    off_lo: u16,
    sel: u16,
    zero: u8,
    flags: u8,
    off_hi: u16,
}

static mut IDT: [Gate; 256] = [Gate { off_lo: 0, sel: 0, zero: 0, flags: 0, off_hi: 0 }; 256];
static mut IRQ_HANDLERS: [Option<fn(&mut Frame)>; 16] = [None; 16];

extern "C" {
    static isr_table: [u32; 49];
}

fn set_gate(n: usize, handler: u32, flags: u8) {
    unsafe {
        IDT[n] = Gate { off_lo: handler as u16, sel: 0x08, zero: 0, flags, off_hi: (handler >> 16) as u16 };
    }
}

pub fn init() {
    unsafe {
        for i in 0..48 {
            set_gate(i, isr_table[i], 0x8E); // present, ring 0, interrupt gate
        }
        set_gate(0x80, isr_table[48], 0xEE); // callable from ring 3
        #[repr(C, packed)]
        struct Ptr { limit: u16, base: u32 }
        let p = Ptr { limit: (256 * 8 - 1) as u16, base: core::ptr::addr_of!(IDT) as u32 };
        core::arch::asm!("lidt [{}]", in(reg) &p);
    }
}

pub fn set_irq_handler(irq: u8, f: fn(&mut Frame)) {
    unsafe { IRQ_HANDLERS[irq as usize] = Some(f) };
    pic::unmask(irq);
}

const EXCEPTIONS: [&str; 20] = [
    "divide error", "debug", "NMI", "breakpoint", "overflow", "bound range",
    "invalid opcode", "device not available", "double fault", "coprocessor overrun",
    "invalid TSS", "segment not present", "stack fault", "general protection fault",
    "page fault", "reserved", "x87 error", "alignment check", "machine check", "SIMD error",
];

#[no_mangle]
extern "C" fn isr_dispatch(f: &mut Frame) {
    match f.vector {
        0..=31 => exception(f),
        32..=47 => {
            let irq = (f.vector - 32) as u8;
            // Acknowledge first: the handler may switch to another task and
            // not come back here for a while.
            unsafe {
                if irq >= 8 {
                    outb(0xA0, 0x20);
                }
                outb(0x20, 0x20);
                if let Some(h) = IRQ_HANDLERS[irq as usize] {
                    h(f);
                }
            }
        }
        0x80 => crate::syscall::dispatch(f),
        _ => {}
    }
    // Interrupts are off again on the way out, so the check below and the
    // return to ring 3 cannot be split by another signal arriving.
    crate::arch::cli();
    crate::process::deliver_signal(f);
}

fn exception(f: &mut Frame) {
    let name = EXCEPTIONS.get(f.vector as usize).copied().unwrap_or("reserved");
    let cr2: u32;
    unsafe { core::arch::asm!("mov {}, cr2", out(reg) cr2) };
    // A page fault on a missing page may just be the heap or stack being
    // touched for the first time; error bit 0 is clear for "not present".
    if f.vector == 14 && f.err & 1 == 0 && crate::process::lazy_fault(cr2 as usize) {
        return;
    }
    // A page of a file mapped with mmap is read from the disk on first
    // touch. The read can take a while, so let the timer run meanwhile;
    // only faults from ring 3 (bit 2) come here, never kernel code.
    if f.vector == 14 && f.err & 5 == 4 {
        crate::arch::sti();
        let ok = crate::process::file_fault(cr2 as usize);
        crate::arch::cli();
        if ok {
            return;
        }
    }
    // A write (bit 1) to a present page may be a copy-on-write page.
    if f.vector == 14 && f.err & 3 == 3 && crate::task::with_space(|a| a.cow_fault(cr2 as usize)) == Some(true) {
        return;
    }
    kprintln!("exception {} ({}) at eip {:#010x}, error {:#x}, cr2 {:#010x}", f.vector, name, f.eip, f.err, cr2);
    let user = f.cs & 3 == 3;
    let trace = if user { crate::symbols::user_backtrace(f.eip, f.ebp) } else { alloc::string::String::new() };
    crate::task::fault(name, f.eip, cr2, user, &trace);
}
