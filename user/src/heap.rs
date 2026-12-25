//! The heap for user programs, built on the kernel's `sbrk` call.
//!
//! Small requests (up to 2 KiB with the header) come from free lists of
//! fixed sizes, 32 to 2048 bytes, which are refilled a page at a time.
//! Larger blocks live in one list sorted by address, so a freed block can
//! merge with its neighbours; a free block at the very end of the heap is
//! given back to the kernel once it reaches 64 KiB.
//!
//! Every block starts with a 16-byte header, which keeps payloads 16-byte
//! aligned. A stricter alignment is met by moving the payload up inside a
//! larger block; the header just before it still points at the block.
use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ptr::null_mut;

const HDR: usize = 16;
const CLASSES: usize = 7; // 32, 64, ..., 2048
const SMALL_MAX: usize = 32 << (CLASSES - 1);
const GIVE_BACK: usize = 64 << 10;

#[repr(C)]
struct Header {
    size: usize, // whole block, header included
    base: usize, // start of the block
}

#[repr(C)]
struct Free {
    size: usize,
    next: *mut Free,
}

struct State {
    small: [*mut Free; CLASSES],
    big: *mut Free,
}

pub struct Heap(UnsafeCell<State>);

// Programs have one thread, so the state is never touched by two at once.
unsafe impl Sync for Heap {}

#[global_allocator]
static HEAP: Heap = Heap(UnsafeCell::new(State { small: [null_mut(); CLASSES], big: null_mut() }));

fn class_of(total: usize) -> usize {
    let mut c = 0;
    while 32 << c < total {
        c += 1;
    }
    c
}

fn more(bytes: usize) -> *mut u8 {
    match crate::sbrk(bytes as i32) {
        Some(p) => p,
        None => null_mut(),
    }
}

impl State {
    unsafe fn alloc_small(&mut self, c: usize) -> *mut u8 {
        if self.small[c].is_null() {
            // Refill with a page's worth of blocks of this size.
            let size = 32 << c;
            let n = (4096 / size).max(1);
            let chunk = more(n * size);
            if chunk.is_null() {
                return null_mut();
            }
            for i in (0..n).rev() {
                let f = chunk.add(i * size) as *mut Free;
                (*f).size = size;
                (*f).next = self.small[c];
                self.small[c] = f;
            }
        }
        let f = self.small[c];
        self.small[c] = (*f).next;
        f as *mut u8
    }

    unsafe fn alloc_big(&mut self, total: usize) -> (*mut u8, usize) {
        let mut link: *mut *mut Free = &mut self.big;
        while !(*link).is_null() {
            let f = *link;
            if (*f).size >= total {
                let rest = (*f).size - total;
                if rest >= 64 {
                    // Keep the front of the block free and hand out its end.
                    (*f).size = rest;
                    return ((f as *mut u8).add(rest), total);
                }
                *link = (*f).next;
                return (f as *mut u8, (*f).size);
            }
            link = &mut (*f).next;
        }
        (more(total), total)
    }

    unsafe fn free_big(&mut self, block: *mut u8, size: usize) {
        let new = block as *mut Free;
        (*new).size = size;
        // Find the neighbours by address.
        let mut prev: *mut Free = null_mut();
        let mut next = self.big;
        while !next.is_null() && (next as usize) < block as usize {
            prev = next;
            next = (*next).next;
        }
        (*new).next = next;
        let mut cur = new;
        if !next.is_null() && block as usize + size == next as usize {
            (*new).size += (*next).size;
            (*new).next = (*next).next;
        }
        if prev.is_null() {
            self.big = new;
        } else if prev as usize + (*prev).size == block as usize {
            (*prev).size += (*new).size;
            (*prev).next = (*new).next;
            cur = prev;
        } else {
            (*prev).next = new;
        }
        // Give a large free block at the end of the heap back to the kernel.
        let end = crate::sbrk(0).map(|p| p as usize).unwrap_or(0);
        if (*cur).next.is_null() && cur as usize + (*cur).size == end && (*cur).size >= GIVE_BACK {
            let size = (*cur).size;
            if self.big == cur {
                self.big = null_mut();
            } else {
                let mut p = self.big;
                while (*p).next != cur {
                    p = (*p).next;
                }
                (*p).next = null_mut();
            }
            crate::sbrk(-(size as i32));
        }
    }
}

unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let s = &mut *self.0.get();
        let extra = if l.align() > HDR { l.align() } else { 0 };
        let total = (HDR + l.size() + extra + 15) & !15;
        let (block, size) = if total <= SMALL_MAX {
            let c = class_of(total);
            (s.alloc_small(c), 32 << c)
        } else {
            s.alloc_big(total)
        };
        if block.is_null() {
            return null_mut();
        }
        let p = (block as usize + HDR + l.align() - 1) & !(l.align() - 1);
        let h = (p - HDR) as *mut Header;
        (*h).size = size;
        (*h).base = block as usize;
        p as *mut u8
    }

    unsafe fn dealloc(&self, p: *mut u8, _l: Layout) {
        let s = &mut *self.0.get();
        let h = p.sub(HDR) as *const Header;
        let (size, block) = ((*h).size, (*h).base as *mut u8);
        if size <= SMALL_MAX {
            let f = block as *mut Free;
            let c = class_of(size);
            (*f).size = size;
            (*f).next = s.small[c];
            s.small[c] = f;
        } else {
            s.free_big(block, size);
        }
    }
}
