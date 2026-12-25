//! Two-level x86 paging.
//!
//! All RAM is identity mapped so the kernel can reach any frame by its
//! physical address. The first 4 MiB use a real page table with page 0 left
//! out, so a null pointer dereference faults instead of reading memory.
//! Everything above uses 4 MiB pages (PSE). The stack and heap regions are
//! mapped one 4 KiB page at a time through `map`.
use super::{frame, PAGE};
use crate::sync::IrqLock;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const PRESENT: u32 = 1;
const WRITE: u32 = 2;
const HUGE: u32 = 1 << 7;
const USER: u32 = 1 << 2;

/// User programs live between 1 GiB and 2 GiB.
pub const USER_BASE: usize = 0x4000_0000;
pub const USER_END: usize = 0x8000_0000;
/// A page table bit the CPU ignores, used to mark copy-on-write pages.
const COW: u32 = 1 << 9;
/// A page of a shared memory region: fork keeps it shared and writable.
const SHM: u32 = 1 << 10;
const USER_PDE: core::ops::Range<usize> = (USER_BASE >> 22)..(USER_END >> 22);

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
            // If a process's directory is loaded, it needs the new table too.
            let active = active_dir();
            if active != core::ptr::addr_of!(DIR) as usize {
                *(active as *mut u32).add(pdi) = DIR.0[pdi];
            }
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

fn active_dir() -> usize {
    let cr3: usize;
    unsafe { core::arch::asm!("mov {}, cr3", out(reg) cr3) };
    cr3
}

/// A user process's page directory. Kernel entries are copied from the
/// master directory (without the user bit, so ring 3 cannot touch them);
/// the 1-2 GiB range belongs to the process.
pub struct AddressSpace {
    dir: usize, // physical address of the page directory
    /// The program's heap runs from `heap_start` to `brk`. Pages in it
    /// are only mapped when first touched (see `process::lazy_fault`).
    pub heap_start: AtomicUsize,
    pub brk: AtomicUsize,
    /// Files mapped with mmap: (start, length, path). Their pages are read
    /// from the disk when first touched.
    pub maps: IrqLock<alloc::vec::Vec<(usize, usize, alloc::string::String)>>,
    /// How many of those pages have been read in.
    pub file_pages: AtomicUsize,
}

impl AddressSpace {
    pub fn new() -> AddressSpace {
        let dir = frame::alloc().expect("out of memory for page directory");
        unsafe { core::ptr::write_bytes(dir as *mut u8, 0, PAGE) };
        let a = AddressSpace { dir, heap_start: AtomicUsize::new(0), brk: AtomicUsize::new(0), maps: IrqLock::new(alloc::vec::Vec::new()), file_pages: AtomicUsize::new(0) };
        a.sync_kernel();
        a
    }

    fn entries(&self) -> &mut [u32; 1024] {
        unsafe { &mut *(self.dir as *mut [u32; 1024]) }
    }

    /// Copies the kernel's part of the master directory, which may have
    /// gained page tables (heap growth, new task stacks) since last time.
    fn sync_kernel(&self) {
        let e = self.entries();
        unsafe {
            for i in (0..1024).filter(|i| !USER_PDE.contains(i)) {
                e[i] = DIR.0[i];
            }
        }
    }

    pub fn activate(&self) {
        self.sync_kernel();
        unsafe { core::arch::asm!("mov cr3, {}", in(reg) self.dir) };
    }

    /// Maps a fresh zeroed page at `virt` (user region only) and returns it.
    pub fn map_user(&self, virt: usize) -> Option<usize> {
        if !(USER_BASE..USER_END).contains(&virt) {
            return None;
        }
        let e = self.entries();
        let pdi = virt >> 22;
        if e[pdi] & PRESENT == 0 {
            let t = frame::alloc()?;
            unsafe { core::ptr::write_bytes(t as *mut u8, 0, PAGE) };
            e[pdi] = t as u32 | PRESENT | WRITE | USER;
        }
        let table = (e[pdi] & !0xFFF) as *mut u32;
        let pte = unsafe { &mut *table.add((virt >> 12) & 0x3FF) };
        if *pte & PRESENT == 0 {
            let f = frame::alloc()?;
            unsafe { core::ptr::write_bytes(f as *mut u8, 0, PAGE) };
            *pte = f as u32 | PRESENT | WRITE | USER;
            unsafe { core::arch::asm!("invlpg [{}]", in(reg) virt) };
        }
        Some((*pte & !0xFFF) as usize)
    }

    /// Maps an existing frame of a shared memory region at `virt`, adding
    /// this space as one of its owners. Returns false if `virt` is taken.
    pub fn map_shared(&self, virt: usize, frame_addr: usize) -> bool {
        if !(USER_BASE..USER_END).contains(&virt) {
            return false;
        }
        let e = self.entries();
        let pdi = virt >> 22;
        if e[pdi] & PRESENT == 0 {
            let Some(t) = frame::alloc() else { return false };
            unsafe { core::ptr::write_bytes(t as *mut u8, 0, PAGE) };
            e[pdi] = t as u32 | PRESENT | WRITE | USER;
        }
        let pte = unsafe { &mut *((e[pdi] & !0xFFF) as *mut u32).add((virt >> 12) & 0x3FF) };
        if *pte & PRESENT != 0 {
            return (*pte & !0xFFF) as usize == frame_addr;
        }
        if !frame::share(frame_addr) {
            return false;
        }
        *pte = frame_addr as u32 | PRESENT | WRITE | USER | SHM;
        unsafe { core::arch::asm!("invlpg [{}]", in(reg) virt) };
        true
    }

    /// Unmaps the user page at `virt` and frees its frame.
    pub fn unmap_user(&self, virt: usize) {
        let pde = self.entries()[virt >> 22];
        if pde & PRESENT == 0 || !(USER_BASE..USER_END).contains(&virt) {
            return;
        }
        let pte = unsafe { &mut *((pde & !0xFFF) as *mut u32).add((virt >> 12) & 0x3FF) };
        if *pte & PRESENT != 0 {
            frame::free((*pte & !0xFFF) as usize);
            *pte = 0;
            unsafe { core::arch::asm!("invlpg [{}]", in(reg) virt) };
        }
    }

    /// Makes a copy of the user half for a child process without copying
    /// any memory. Every writable page becomes read-only and marked
    /// copy-on-write in both spaces, and its frame gains an owner. Only
    /// page tables are allocated. Must be called on the active space.
    pub fn fork(&self) -> Option<AddressSpace> {
        let child = AddressSpace::new();
        let (pe, ce) = (self.entries(), child.entries());
        for i in USER_PDE {
            if pe[i] & PRESENT == 0 {
                continue;
            }
            let t = frame::alloc()?;
            unsafe { core::ptr::write_bytes(t as *mut u8, 0, PAGE) };
            ce[i] = t as u32 | PRESENT | WRITE | USER;
            let parent = unsafe { &mut *((pe[i] & !0xFFF) as *mut [u32; 1024]) };
            let copy = unsafe { &mut *(t as *mut [u32; 1024]) };
            for (p, c) in parent.iter_mut().zip(copy.iter_mut()) {
                if *p & PRESENT == 0 {
                    continue;
                }
                if *p & WRITE != 0 && *p & SHM == 0 {
                    *p = (*p & !WRITE) | COW;
                }
                if !frame::share((*p & !0xFFF) as usize) {
                    return None;
                }
                *c = *p;
            }
        }
        child.heap_start.store(self.heap_start.load(Relaxed), Relaxed);
        child.brk.store(self.brk.load(Relaxed), Relaxed);
        *child.maps.lock() = self.maps.lock().clone();
        // The parent's pages just became read-only: drop stale TLB entries.
        unsafe { core::arch::asm!("mov {0}, cr3", "mov cr3, {0}", out(reg) _) };
        Some(child)
    }

    /// Handles a write to a copy-on-write page. A page still shared gets
    /// a private copy; the last owner just gets write access back.
    pub fn cow_fault(&self, virt: usize) -> bool {
        let pde = self.entries()[virt >> 22];
        if pde & PRESENT == 0 || !(USER_BASE..USER_END).contains(&virt) {
            return false;
        }
        let pte = unsafe { &mut *((pde & !0xFFF) as *mut u32).add((virt >> 12) & 0x3FF) };
        if *pte & (PRESENT | COW) != PRESENT | COW {
            return false;
        }
        let old = (*pte & !0xFFF) as usize;
        if frame::is_shared(old) {
            let Some(new) = frame::alloc() else { return false };
            unsafe { core::ptr::copy_nonoverlapping(old as *const u8, new as *mut u8, PAGE) };
            frame::free(old); // drops this space's share
            *pte = new as u32 | PRESENT | WRITE | USER;
        } else {
            *pte = (*pte | WRITE) & !COW;
        }
        unsafe { core::arch::asm!("invlpg [{}]", in(reg) virt) };
        true
    }

    /// A number that identifies this address space: its directory.
    pub fn key(&self) -> usize {
        self.dir
    }

    /// Whether `virt` already has a page.
    pub fn is_mapped(&self, virt: usize) -> bool {
        let e = self.entries();
        let pde = e[virt >> 22];
        pde & PRESENT != 0 && unsafe { *((pde & !0xFFF) as *const u32).add((virt >> 12) & 0x3FF) } & PRESENT != 0
    }

    /// Number of 4 KiB pages mapped for the process.
    pub fn pages(&self) -> usize {
        let e = self.entries();
        USER_PDE.filter(|&i| e[i] & PRESENT != 0)
            .map(|i| unsafe { core::slice::from_raw_parts((e[i] & !0xFFF) as *const u32, 1024) }
                .iter().filter(|p| *p & PRESENT != 0).count())
            .sum()
    }
}

/// Switches back to the kernel's own directory.
pub fn activate_kernel() {
    let master = core::ptr::addr_of!(DIR) as usize;
    if active_dir() != master {
        unsafe { core::arch::asm!("mov cr3, {}", in(reg) master) };
    }
}

impl Drop for AddressSpace {
    fn drop(&mut self) {
        // Never free the directory we are running on.
        if active_dir() == self.dir {
            activate_kernel();
        }
        let e = self.entries();
        for i in USER_PDE {
            if e[i] & PRESENT != 0 {
                let table = (e[i] & !0xFFF) as *const u32;
                for j in 0..1024 {
                    let pte = unsafe { *table.add(j) };
                    if pte & PRESENT != 0 {
                        frame::free((pte & !0xFFF) as usize);
                    }
                }
                frame::free(table as usize);
            }
        }
        frame::free(self.dir);
    }
}
