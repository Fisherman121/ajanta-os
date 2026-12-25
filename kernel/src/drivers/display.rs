//! Linear framebuffer through the Bochs/QEMU VBE interface, which v86 also
//! implements: mode registers behind ports 1CE/1CF, framebuffer address in
//! the display controller's PCI BAR 0.
use crate::arch::outw;

pub const WIDTH: usize = 800;
pub const HEIGHT: usize = 600;

const INDEX: u16 = 0x1CE;
const DATA: u16 = 0x1CF;

static mut FB: *mut u32 = core::ptr::null_mut();

fn write(reg: u16, v: u16) {
    unsafe {
        outw(INDEX, reg);
        outw(DATA, v);
    }
}

fn read(reg: u16) -> u16 {
    unsafe {
        outw(INDEX, reg);
        crate::arch::inw(DATA)
    }
}

pub fn init(devices: &[super::pci::Device]) -> bool {
    let id = read(0);
    if !(0xB0C0..=0xB0C5).contains(&id) {
        kprintln!("[fail] display: no Bochs VBE interface (id {:#x})", id);
        return false;
    }
    let lfb = devices.iter().find(|d| d.class == 0x03).map(|d| d.bar0 & !0xF).unwrap_or(0xE000_0000);
    write(4, 0); // disable while changing mode
    write(1, WIDTH as u16);
    write(2, HEIGHT as u16);
    write(3, 32);
    write(4, 0x01 | 0x40); // enable, linear framebuffer
    crate::mm::paging::map_device(lfb as usize, WIDTH * HEIGHT * 4);
    unsafe { FB = lfb as *mut u32 };
    kprintln!("[ ok ] display: {}x{} 32-bit at {:#x} (VBE id {:#x})", WIDTH, HEIGHT, lfb, id);
    true
}

/// Copies a full frame of pixels to the screen.
pub fn present(pixels: &[u32]) {
    unsafe {
        if !FB.is_null() {
            core::ptr::copy_nonoverlapping(pixels.as_ptr(), FB, WIDTH * HEIGHT);
        }
    }
}

/// Copies rows [y0, y1) of a full frame to the screen.
pub fn present_rows(pixels: &[u32], y0: usize, y1: usize) {
    unsafe {
        if !FB.is_null() && y0 < y1 {
            core::ptr::copy_nonoverlapping(pixels.as_ptr().add(y0 * WIDTH), FB.add(y0 * WIDTH), (y1 - y0) * WIDTH);
        }
    }
}

/// Writes one pixel straight to the screen (used for the mouse pointer).
pub fn put(x: i32, y: i32, c: u32) {
    if x >= 0 && y >= 0 && (x as usize) < WIDTH && (y as usize) < HEIGHT {
        unsafe {
            if !FB.is_null() {
                FB.add(y as usize * WIDTH + x as usize).write_volatile(c);
            }
        }
    }
}
