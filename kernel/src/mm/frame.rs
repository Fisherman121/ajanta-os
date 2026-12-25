//! Physical frame allocator: one bit per 4 KiB frame.
use crate::bootinfo::BootInfo;
use crate::sync::IrqLock;

const MAX_FRAMES: usize = (256 << 20) / 4096; // up to 256 MiB of RAM

struct Frames {
    bitmap: [u32; MAX_FRAMES / 32], // 1 = used
    total: usize,
    free: usize,
    hint: usize,
}

static FRAMES: IrqLock<Frames> =
    IrqLock::new(Frames { bitmap: [u32::MAX; MAX_FRAMES / 32], total: 0, free: 0, hint: 0 });

extern "C" {
    static __kernel_end: u8;
}

pub fn init(info: &BootInfo) {
    let kernel_end = unsafe { core::ptr::addr_of!(__kernel_end) as usize };
    let first_free = kernel_end.div_ceil(4096);
    let mut f = FRAMES.lock();
    for r in info.memory_map() {
        if { r.kind } != 1 {
            continue;
        }
        let start = (({ r.base } as usize) + 4095) / 4096;
        let end = (({ r.base + r.len }).min((MAX_FRAMES * 4096) as u64) as usize) / 4096;
        for n in start.max(first_free)..end {
            f.bitmap[n / 32] &= !(1 << (n % 32));
            f.free += 1;
            f.total = f.total.max(n + 1);
        }
    }
    f.hint = first_free;
    kprintln!("[ ok ] frames: {} free of {} ({} MiB), kernel ends at {:#x}",
              f.free, f.total, f.total * 4096 >> 20, kernel_end);
}

/// Returns the physical address of a free frame, not zeroed.
pub fn alloc() -> Option<usize> {
    let mut f = FRAMES.lock();
    let words = f.total.div_ceil(32);
    for i in 0..words {
        let w = (f.hint / 32 + i) % words;
        if f.bitmap[w] != u32::MAX {
            let bit = (!f.bitmap[w]).trailing_zeros() as usize;
            f.bitmap[w] |= 1 << bit;
            f.free -= 1;
            f.hint = w * 32 + bit;
            return Some((w * 32 + bit) * 4096);
        }
    }
    None
}

pub fn free(addr: usize) {
    let n = addr / 4096;
    let mut f = FRAMES.lock();
    assert!(f.bitmap[n / 32] & (1 << (n % 32)) != 0, "double free of frame {:#x}", addr);
    f.bitmap[n / 32] &= !(1 << (n % 32));
    f.free += 1;
}

/// (free, total) frames.
pub fn stats() -> (usize, usize) {
    let f = FRAMES.lock();
    (f.free, f.total)
}
