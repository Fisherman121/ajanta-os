//! Mouse input.
//!
//! The PS/2 auxiliary port is enabled so the emulator turns the mouse on,
//! but positions come from the VMware "backdoor" absolute pointer protocol:
//! in a browser the host pointer is absolute, and relative PS/2 motion
//! would drift away from it. The backdoor is an `in` on port 5658h with a
//! magic value in EAX and a command in ECX.
use crate::arch::{idt::Frame, inb, outb};

const MAGIC: u32 = 0x564D_5868;
const PORT: u16 = 0x5658;

#[derive(Clone, Copy, Default, Debug)]
pub struct MouseState {
    pub x: i32,
    pub y: i32,
    pub left: bool,
    pub right: bool,
    pub wheel: i8,
}

static mut ENABLED: bool = false;

fn backdoor(cmd: u32, arg: u32) -> [u32; 4] {
    let (a, b, c, d): (u32, u32, u32, u32);
    unsafe {
        // EBX is reserved by LLVM, so swap the argument in and out of it.
        core::arch::asm!("xchg {b}, ebx", "in eax, dx", "xchg {b}, ebx",
            b = inout(reg) arg => b, inout("eax") MAGIC => a, inout("ecx") cmd => c,
            inout("edx") PORT as u32 => d, options(nostack));
    }
    [a, b, c, d]
}

fn ps2_wait_write() {
    for _ in 0..100_000 {
        if unsafe { inb(0x64) } & 2 == 0 {
            return;
        }
    }
}

fn ps2_enable() {
    // Interrupts off, or the keyboard handler would eat the config byte.
    let flags = crate::arch::irq_save();
    unsafe {
        ps2_wait_write();
        outb(0x64, 0xA8); // enable aux port
        ps2_wait_write();
        outb(0x64, 0x20); // read controller config
        let mut n = 0;
        while inb(0x64) & 1 == 0 && n < 100_000 {
            n += 1;
        }
        let cfg = (inb(0x60) | 0x02) & !0x20; // aux IRQ on, aux clock on
        ps2_wait_write();
        outb(0x64, 0x60);
        ps2_wait_write();
        outb(0x60, cfg);
        ps2_wait_write();
        outb(0x64, 0xD4); // next byte to the mouse
        ps2_wait_write();
        outb(0x60, 0xF4); // enable reporting
    }
    crate::arch::irq_restore(flags);
    crate::arch::idt::set_irq_handler(12, |_f: &mut Frame| unsafe {
        inb(0x60); // PS/2 packets are drained; the backdoor has the position
    });
}

pub fn init() -> bool {
    ps2_enable();
    if backdoor(10, 0)[1] != MAGIC {
        kprintln!("[fail] mouse: no absolute pointer");
        return false;
    }
    backdoor(41, 0x4541_4552); // enable
    backdoor(39, 1); // read the version packet
    backdoor(41, 0x5342_4152); // request absolute mode
    unsafe { ENABLED = true };
    kprintln!("[ ok ] mouse: PS/2 port enabled, absolute pointer via backdoor");
    true
}

/// Applies all queued pointer packets to `st`. Returns true if anything changed.
pub fn poll(st: &mut MouseState, w: i32, h: i32) -> bool {
    if unsafe { !ENABLED } {
        return false;
    }
    let mut changed = false;
    loop {
        let status = backdoor(40, 0)[0];
        if status & 0xFFFF_0000 == 0xFFFF_0000 || status & 0xFFFF < 4 {
            return changed;
        }
        let [b, x, y, z] = backdoor(39, 4);
        st.x = (x as i32 * w) / 65536;
        st.y = (y as i32 * h) / 65536;
        st.left = b & 0x20 != 0;
        st.right = b & 0x10 != 0;
        st.wheel = z as i8;
        changed = true;
    }
}

/// Host clipboard text, through the same backdoor (commands 6 and 7). The
/// web page hands the emulator whatever is pasted into it. Returns the text
/// once, when it is new.
pub fn host_clipboard() -> Option<alloc::vec::Vec<u8>> {
    let len = backdoor(6, 0)[0];
    if len == u32::MAX || len == 0 || len > 65536 {
        return None;
    }
    let mut out = alloc::vec::Vec::with_capacity(len as usize);
    while out.len() < len as usize {
        let word = backdoor(7, 0)[0];
        for b in word.to_le_bytes() {
            if out.len() < len as usize {
                out.push(b);
            }
        }
    }
    Some(out)
}

/// Sends text to the host clipboard (commands 8 and 9).
pub fn set_host_clipboard(text: &[u8]) {
    backdoor(8, text.len() as u32);
    for chunk in text.chunks(4) {
        let mut w = [0u8; 4];
        w[..chunk.len()].copy_from_slice(chunk);
        backdoor(9, u32::from_le_bytes(w));
    }
}
