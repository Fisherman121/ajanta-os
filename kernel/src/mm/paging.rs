//! Two-level x86 paging.
//!
//! All RAM is identity mapped so the kernel can reach any frame by its
//! physical address. The first 4 MiB use a real page table with page 0 left
//! out, so a null pointer dereference faults instead of reading memory.
//! Everything above uses 4 MiB pages (PSE). The stack and heap regions are
//! mapped one 4 KiB page at a time through `map`.
use super::{frame, PAGE};
use crate::sync::IrqLock;

const PRESENT: u32 = 1;
const WRITE: u32 = 2;
const HUGE: u32 = 1 << 7;

#[repr(align(4096))]
struct Table([u32; 1024]);

static mut DIR: Table = Table([0; 1024]);
static mut LOW: Table = Table([0; 1024]);
static LOCK: IrqLock<()> = IrqLock::new(());

pub fn init(ram_bytes: usize) {
    unsafe {
        for i in 1..1024 {
            LOW.0[i] = (i * PAGE) as u32 | PRESENT | WRITE;
        }
        DIR.0[0] = core::ptr::addr_of!(LOW) as u32 | PRESENT | WRITE;
        for i in 1..ram_bytes.div_ceil(4 << 20) {
            DIR.0[i] = (i << 22) as u32 | PRESENT | WRITE | HUGE;
        }
        let dir = core::ptr::addr_of!(DIR) as u32;
        core::arch::asm!(
            "mov eax, cr4", "or eax, 0x10", "mov cr4, eax",        // PSE
            "mov cr3, {d}",
            "mov eax, cr0", "or eax, 0x80010000", "mov cr0, eax",  // PG and WP
            d = in(reg) dir, out("eax") _,
        );
    }
    kprintln!("[ ok ] paging: {} MiB identity mapped, page 0 unmapped", ram_bytes >> 20);
}

/// Identity maps a physical range (device memory such as a framebuffer)
/// with 4 MiB pages.
pub fn map_device(phys: usize, len: usize) {
    let _g = LOCK.lock();
    let first = phys >> 22;
    let last = (phys + len - 1) >> 22;
    unsafe {
        for i in first..=last {
            DIR.0[i] = (i << 22) as u32 | PRESENT | WRITE | HUGE | (1 << 4); // cache disabled
        }
        flush_all();
    }
}

/// Maps one 4 KiB page, allocating a page table if needed.
pub fn map(virt: usize, phys: usize) {
    let _g = LOCK.lock();
    let pdi = virt >> 22;
    let pti = (virt >> 12) & 0x3FF;
    unsafe {
        if DIR.0[pdi] & PRESENT == 0 {
            let t = frame::alloc().expect("out of memory for page table");
            core::ptr::write_bytes(t as *mut u8, 0, PAGE);
            DIR.0[pdi] = t as u32 | PRESENT | WRITE;
        }
        assert!(DIR.0[pdi] & HUGE == 0, "map: {:#x} is inside a 4 MiB page", virt);
        let table = (DIR.0[pdi] & !0xFFF) as *mut u32;
        *table.add(pti) = phys as u32 | PRESENT | WRITE;
        core::arch::asm!("invlpg [{}]", in(reg) virt);
    }
}

/// Unmaps one page and returns the frame that backed it.
pub fn unmap(virt: usize) -> Option<usize> {
    let _g = LOCK.lock();
    unsafe {
        let pde = DIR.0[virt >> 22];
        if pde & PRESENT == 0 || pde & HUGE != 0 {
            return None;
        }
        let pte = ((pde & !0xFFF) as *mut u32).add((virt >> 12) & 0x3FF);
        let old = *pte;
        *pte = 0;
        core::arch::asm!("invlpg [{}]", in(reg) virt);
        (old & PRESENT != 0).then_some((old & !0xFFF) as usize)
    }
}

/// Maps fresh zeroed frames over [virt, virt + len).
pub fn map_fresh(virt: usize, len: usize) {
    for page in (virt..virt + len).step_by(PAGE) {
        let f = frame::alloc().expect("out of physical memory");
        unsafe { core::ptr::write_bytes(f as *mut u8, 0, PAGE) };
        map(page, f);
    }
}

unsafe fn flush_all() {
    core::arch::asm!("mov eax, cr3", "mov cr3, eax", out("eax") _);
}
