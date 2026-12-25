//! 8259 programmable interrupt controllers, remapped to vectors 32-47 so
//! hardware interrupts do not collide with CPU exceptions.
use super::{inb, outb};

pub fn init() {
    unsafe {
        outb(0x20, 0x11); // start init, expect ICW4
        outb(0xA0, 0x11);
        outb(0x21, 32); // master vector offset
        outb(0xA1, 40); // slave vector offset
        outb(0x21, 4); // slave on IRQ2
        outb(0xA1, 2);
        outb(0x21, 0x01); // 8086 mode
        outb(0xA1, 0x01);
        outb(0x21, 0xFB); // mask all but the cascade line
        outb(0xA1, 0xFF);
    }
}

pub fn unmask(irq: u8) {
    unsafe {
        if irq < 8 {
            outb(0x21, inb(0x21) & !(1 << irq));
        } else {
            outb(0xA1, inb(0xA1) & !(1 << (irq - 8)));
        }
    }
}
