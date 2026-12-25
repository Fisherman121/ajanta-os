//! PCI bus enumeration through configuration mechanism #1 (ports CF8/CFC).
use crate::arch::{inl, outl};
use alloc::vec::Vec;

#[derive(Clone, Copy)]
pub struct Device {
    pub bus: u8,
    pub slot: u8,
    pub func: u8,
    pub vendor: u16,
    pub device: u16,
    pub class: u8,
    pub subclass: u8,
    pub bar0: u32,
}

pub fn read32(bus: u8, slot: u8, func: u8, offset: u8) -> u32 {
    let addr = 0x8000_0000 | (bus as u32) << 16 | (slot as u32) << 11 | (func as u32) << 8 | (offset as u32 & 0xFC);
    unsafe {
        outl(0xCF8, addr);
        inl(0xCFC)
    }
}

static FOUND: crate::sync::IrqLock<Vec<Device>> = crate::sync::IrqLock::new(Vec::new());

/// Devices found by the boot-time scan.
pub fn devices() -> Vec<Device> {
    FOUND.lock().clone()
}

pub fn scan() -> Vec<Device> {
    let mut out = Vec::new();
    for bus in 0..8u8 {
        for slot in 0..32u8 {
            for func in 0..8u8 {
                let id = read32(bus, slot, func, 0);
                if id & 0xFFFF == 0xFFFF {
                    if func == 0 { break } else { continue }
                }
                let class = read32(bus, slot, func, 8);
                out.push(Device {
                    bus, slot, func,
                    vendor: id as u16,
                    device: (id >> 16) as u16,
                    class: (class >> 24) as u8,
                    subclass: (class >> 16) as u8,
                    bar0: read32(bus, slot, func, 0x10),
                });
                let header = read32(bus, slot, func, 0x0C) >> 16;
                if func == 0 && header & 0x80 == 0 {
                    break; // single function device
                }
            }
        }
    }
    *FOUND.lock() = out.clone();
    out
}

pub fn class_name(class: u8, sub: u8) -> &'static str {
    match (class, sub) {
        (0x01, 0x01) => "IDE controller",
        (0x01, _) => "storage controller",
        (0x02, _) => "network controller",
        (0x03, _) => "display controller",
        (0x04, _) => "multimedia device",
        (0x06, 0x00) => "host bridge",
        (0x06, 0x01) => "ISA bridge",
        (0x06, 0x80) => "other bridge",
        (0x06, _) => "bridge",
        (0x0C, 0x03) => "USB controller",
        _ => "device",
    }
}
