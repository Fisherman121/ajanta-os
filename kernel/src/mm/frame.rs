//! Physical frame allocator: one bit per 4 KiB frame, plus a count of
//! extra owners for frames that address spaces share after a fork.
use crate::bootinfo::BootInfo;
use crate::sync::IrqLock;

const MAX_FRAMES: usize = (256 << 20) / 4096; // up to 256 MiB of RAM

struct Frames {
    bitmap: [u32; MAX_FRAMES / 32], // 1 = used
    total: usize,
    free: usize,
    hint: usize,
}

/// Owners beyond the first, per frame. A shared frame is only freed when
/// this is zero; until then `free` just drops one owner. Kept apart from
/// `FRAMES` so it is zero-initialised and costs nothing in the image.
static SHARED: IrqLock<[u8; MAX_FRAMES]> = IrqLock::new([0; MAX_FRAMES]);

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
    {
        let mut shared = SHARED.lock();
        if shared[n] > 0 {
            shared[n] -= 1;
            return;
        }
    }
    let mut f = FRAMES.lock();
    assert!(f.bitmap[n / 32] & (1 << (n % 32)) != 0, "double free of frame {:#x}", addr);
    f.bitmap[n / 32] &= !(1 << (n % 32));
    f.free += 1;
}

/// Adds an owner to a frame. Returns false if it already has too many.
pub fn share(addr: usize) -> bool {
    let mut shared = SHARED.lock();
    let n = addr / 4096;
    if shared[n] == u8::MAX {
        return false;
    }
    shared[n] += 1;
    true
}

/// Whether more than one address space maps this frame.
pub fn is_shared(addr: usize) -> bool {
    SHARED.lock()[addr / 4096] > 0
}

/// (free, total) frames.
pub fn stats() -> (usize, usize) {
    let f = FRAMES.lock();
    (f.free, f.total)
}
