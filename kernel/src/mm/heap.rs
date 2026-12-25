//! Kernel heap: a first-fit free list kept sorted by address, so freed
//! neighbours merge back into one block. The heap starts empty at HEAP_BASE
//! and maps more pages whenever no free block is large enough.
use super::{paging, HEAP_BASE, HEAP_LIMIT, PAGE};
use crate::sync::IrqLock;
use core::alloc::{GlobalAlloc, Layout};
use core::ptr::null_mut;

/// A free block. It lives inside the free memory it describes.
struct Free {
    size: usize,
    next: *mut Free,
}

const MIN: usize = core::mem::size_of::<Free>();

pub struct Heap {
    head: *mut Free,
    end: usize,
    pub in_use: usize,
}

unsafe impl Send for Heap {}

pub static HEAP: IrqLock<Heap> = IrqLock::new(Heap { head: null_mut(), end: HEAP_BASE, in_use: 0 });

fn round(n: usize) -> usize {
    (n.max(MIN) + MIN - 1) & !(MIN - 1)
}

impl Heap {
    /// Puts [addr, addr + size) on the free list, merging with neighbours.
    unsafe fn release(&mut self, addr: usize, size: usize) {
        let mut prev: *mut Free = null_mut();
        let mut cur = self.head;
        while !cur.is_null() && (cur as usize) < addr {
            prev = cur;
            cur = (*cur).next;
        }
        let node = addr as *mut Free;
        node.write(Free { size, next: cur });
        if !cur.is_null() && addr + size == cur as usize {
            (*node).size += (*cur).size;
            (*node).next = (*cur).next;
        }
        if prev.is_null() {
            self.head = node;
        } else if prev as usize + (*prev).size == addr {
            (*prev).size += (*node).size;
            (*prev).next = (*node).next;
        } else {
            (*prev).next = node;
        }
    }

    unsafe fn try_alloc(&mut self, size: usize, align: usize) -> *mut u8 {
        let mut prev: *mut Free = null_mut();
        let mut cur = self.head;
        while !cur.is_null() {
            let start = cur as usize;
            let end = start + (*cur).size;
            let mut at = (start + align - 1) & !(align - 1);
            // A gap in front must be big enough to stay a free block.
            if at != start && at - start < MIN {
                at = (start + MIN + align - 1) & !(align - 1);
            }
            if at + size <= end {
                let next = (*cur).next;
                if prev.is_null() { self.head = next } else { (*prev).next = next }
                if at > start {
                    self.release(start, at - start);
                }
                if end - (at + size) >= MIN {
                    self.release(at + size, end - (at + size));
                } else {
                    // Too small to track: hand it out with the allocation.
                    self.in_use += end - (at + size);
                }
                self.in_use += size;
                return at as *mut u8;
            }
            prev = cur;
            cur = (*cur).next;
        }
        null_mut()
    }

    unsafe fn grow(&mut self, bytes: usize) -> bool {
        let len = (bytes + PAGE - 1) & !(PAGE - 1);
        if self.end + len > HEAP_LIMIT {
            return false;
        }
        paging::map_fresh(self.end, len);
        let start = self.end;
        self.end += len;
        self.release(start, len);
        true
    }

    pub fn size(&self) -> usize {
        self.end - HEAP_BASE
    }
}

pub struct KernelAllocator;

unsafe impl GlobalAlloc for KernelAllocator {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let size = round(l.size());
        let align = l.align().max(MIN);
        let mut h = HEAP.lock();
        let p = h.try_alloc(size, align);
        if !p.is_null() {
            return p;
        }
        if !h.grow(size + align + 64 * 1024) {
            return null_mut();
        }
        h.try_alloc(size, align)
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let size = round(l.size());
        let mut h = HEAP.lock();
        h.in_use -= size;
        h.release(p as usize, size);
    }
}

#[global_allocator]
static ALLOCATOR: KernelAllocator = KernelAllocator;
