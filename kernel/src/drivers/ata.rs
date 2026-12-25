//! ATA disk driver, PIO mode, primary channel master, 28-bit LBA.
//! Polls the status register instead of using the disk interrupt.
use crate::arch::{inb, outb};
use crate::sync::IrqLock;

const DATA: u16 = 0x1F0;
const COUNT: u16 = 0x1F2;
const LBA0: u16 = 0x1F3;
const LBA1: u16 = 0x1F4;
const LBA2: u16 = 0x1F5;
const DRIVE: u16 = 0x1F6;
const CMD: u16 = 0x1F7; // status on read
const CTRL: u16 = 0x3F6;

const BSY: u8 = 0x80;
const DRQ: u8 = 0x08;
const ERR: u8 = 0x01;

static LOCK: IrqLock<()> = IrqLock::new(());
static mut SECTORS: u32 = 0;

fn wait(drq: bool) -> Result<(), ()> {
    for _ in 0..1_000_000 {
        let s = unsafe { inb(CMD) };
        if s & BSY == 0 {
            if s & ERR != 0 {
                return Err(());
            }
            if !drq || s & DRQ != 0 {
                return Ok(());
            }
        }
    }
    Err(())
}

pub fn init() -> Option<u32> {
    let _g = LOCK.lock();
    let mut id = [0u16; 256];
    unsafe {
        outb(CTRL, 0x02); // no interrupts, we poll
        outb(DRIVE, 0xA0);
        outb(CMD, 0xEC); // IDENTIFY
        if inb(CMD) == 0 || wait(true).is_err() {
            return None;
        }
        core::arch::asm!("rep insw", in("dx") DATA, inout("edi") id.as_mut_ptr() => _,
                         inout("ecx") 256 => _, options(nostack));
        SECTORS = id[60] as u32 | (id[61] as u32) << 16;
        Some(SECTORS)
    }
}

unsafe fn setup(lba: u32, count: u8) {
    outb(DRIVE, 0xE0 | ((lba >> 24) & 0x0F) as u8);
    outb(COUNT, count);
    outb(LBA0, lba as u8);
    outb(LBA1, (lba >> 8) as u8);
    outb(LBA2, (lba >> 16) as u8);
}

/// Reads `buf.len() / 512` sectors starting at `lba`.
pub fn read(lba: u32, buf: &mut [u8]) -> Result<(), ()> {
    let n = buf.len() / 512;
    let _g = LOCK.lock();
    unsafe {
        setup(lba, n as u8);
        outb(CMD, 0x20); // READ SECTORS
        for s in 0..n {
            wait(true)?;
            core::arch::asm!("rep insw", in("dx") DATA, inout("edi") buf.as_mut_ptr().add(s * 512) => _,
                             inout("ecx") 256 => _, options(nostack));
        }
    }
    Ok(())
}

/// Writes whole sectors from `buf` starting at `lba` and flushes the cache.
pub fn write(lba: u32, buf: &[u8]) -> Result<(), ()> {
    let n = buf.len() / 512;
    let _g = LOCK.lock();
    unsafe {
        setup(lba, n as u8);
        outb(CMD, 0x30); // WRITE SECTORS
        for s in 0..n {
            wait(true)?;
            core::arch::asm!("xchg {p}, esi", "rep outsw", "xchg {p}, esi", in("dx") DATA,
                             p = inout(reg) buf.as_ptr().add(s * 512) => _,
                             inout("ecx") 256 => _, options(nostack));
        }
        outb(CMD, 0xE7); // CACHE FLUSH
        wait(false)?;
    }
    Ok(())
}
