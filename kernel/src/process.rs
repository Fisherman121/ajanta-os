//! User programs: ELF files from /bin, loaded into their own address space
//! and run in ring 3. They reach the kernel only through `int 0x80`.
use crate::mm::paging::{AddressSpace, USER_BASE, USER_END};
use crate::mm::PAGE;
use crate::sync::IrqLock;
use crate::task::{Pipe, PipeRef};
use alloc::{string::String, sync::Arc, vec::Vec};
use core::sync::atomic::Ordering::Relaxed;

const STACK_TOP: usize = 0x7FFF_0000;
/// Pages mapped for the stack at start; it can grow on demand to `STACK_MAX`.
const STACK_PAGES: usize = 4;
const STACK_MAX: usize = 1 << 20;
/// The heap may grow to this size. Pages are only used once touched.
const HEAP_MAX: usize = 64 << 20;

extern "C" {
    fn enter_user(entry: u32, esp: u32) -> !;
}

struct Segment {
    offset: usize,
    vaddr: usize,
    filesz: usize,
    memsz: usize,
}

fn u16_at(b: &[u8], o: usize) -> usize {
    u16::from_le_bytes([b[o], b[o + 1]]) as usize
}
fn u32_at(b: &[u8], o: usize) -> usize {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) as usize
}

/// Checks the ELF header and returns the entry point and loadable segments.
fn parse(elf: &[u8]) -> Result<(usize, Vec<Segment>), &'static str> {
    if elf.len() < 52 || &elf[0..4] != b"\x7fELF" {
        return Err("not an executable");
    }
    if elf[4] != 1 || u16_at(elf, 18) != 3 {
        return Err("not a 32-bit x86 program");
    }
    let entry = u32_at(elf, 24);
    let (phoff, phsize, phnum) = (u32_at(elf, 28), u16_at(elf, 42), u16_at(elf, 44));
    let mut segs = Vec::new();
    for i in 0..phnum {
        let ph = phoff + i * phsize;
        if ph + 32 > elf.len() || u32_at(elf, ph) != 1 {
            continue;
        }
        let s = Segment { offset: u32_at(elf, ph + 4), vaddr: u32_at(elf, ph + 8),
                          filesz: u32_at(elf, ph + 16), memsz: u32_at(elf, ph + 20) };
        if s.vaddr < USER_BASE || s.vaddr + s.memsz > USER_END || s.offset + s.filesz > elf.len() || s.filesz > s.memsz {
            return Err("segment outside user memory");
        }
        segs.push(s);
    }
    if !(USER_BASE..USER_END).contains(&entry) {
        return Err("entry point outside user memory");
    }
    Ok((entry, segs))
}

/// Starts the program at `path` with the command line `args`. If `input`
/// is given it is all the program will read; otherwise the caller feeds
/// the pipe. Returns the task id and the pipe.
pub fn spawn(path: &str, args: &str, input: Option<&str>) -> Result<(u32, PipeRef), String> {
    let elf = crate::fs::read(path).map_err(|e| alloc::format!("{}", e))?;
    let (entry, segs) = parse(&elf).map_err(String::from)?;
    let pipe: PipeRef = Arc::new(IrqLock::new(Pipe::new(args, input)));
    let name = crate::fs::path::split(path).1;
    let id = crate::task::spawn_with_pipe(name, Some(pipe.clone()), move || start(elf, entry, segs));
    Ok((id, pipe))
}

/// Runs in the new task: builds the address space, copies the program in
/// and drops to ring 3.
fn start(elf: Vec<u8>, entry: usize, segs: Vec<Segment>) {
    crate::task::set_space(AddressSpace::new());
    let map = |v: usize| crate::task::with_space(|a| a.map_user(v)).flatten().is_some();
    for s in &segs {
        let first = s.vaddr & !(PAGE - 1);
        for page in (first..s.vaddr + s.memsz).step_by(PAGE) {
            if !map(page) {
                return; // out of memory: the task just ends
            }
        }
        // The new address space is active, so the segment is written
        // through its virtual address.
        unsafe {
            core::ptr::copy_nonoverlapping(elf.as_ptr().add(s.offset), s.vaddr as *mut u8, s.filesz);
        }
    }
    let end = segs.iter().map(|s| s.vaddr + s.memsz).max().unwrap_or(USER_BASE);
    let heap = (end + PAGE - 1) & !(PAGE - 1);
    crate::task::with_space(|a| {
        a.heap_start.store(heap, Relaxed);
        a.brk.store(heap, Relaxed);
    });
    for i in 1..=STACK_PAGES {
        if !map(STACK_TOP - i * PAGE) {
            return;
        }
    }
    drop(elf);
    drop(segs);
    unsafe { enter_user(entry as u32, STACK_TOP as u32 - 16) }
}

/// Moves the end of the heap by `delta` bytes and returns the old end, or
/// None if that would leave the heap's range. Nothing is mapped here.
pub fn sbrk(delta: i32) -> Option<usize> {
    crate::task::with_space(|a| {
        let (start, old) = (a.heap_start.load(Relaxed), a.brk.load(Relaxed));
        let new = (old as isize + delta as isize) as usize;
        if new < start || new > start + HEAP_MAX {
            return None;
        }
        if delta < 0 {
            // Pages wholly above the new end are given back.
            let first = (new + PAGE - 1) & !(PAGE - 1);
            for page in (first..old).step_by(PAGE) {
                a.unmap_user(page);
            }
        }
        a.brk.store(new, Relaxed);
        Some(old)
    })
    .flatten()
}

/// Called on a page fault for a page that is not present. If the address
/// is in the heap below the break, or in the stack's reserved range, a
/// zeroed page is mapped there and the faulting instruction runs again.
pub fn lazy_fault(addr: usize) -> bool {
    if !(USER_BASE..USER_END).contains(&addr) {
        return false;
    }
    crate::task::with_space(|a| {
        let in_heap = (a.heap_start.load(Relaxed)..a.brk.load(Relaxed)).contains(&addr);
        let in_stack = (STACK_TOP - STACK_MAX..STACK_TOP).contains(&addr);
        (in_heap || in_stack) && !a.is_mapped(addr) && a.map_user(addr & !(PAGE - 1)).is_some()
    })
    .unwrap_or(false)
}
