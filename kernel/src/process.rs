//! User programs: ELF files from /bin, loaded into their own address space
//! and run in ring 3. They reach the kernel only through `int 0x80`.
use crate::mm::paging::{AddressSpace, USER_BASE, USER_END};
use crate::mm::PAGE;
use crate::sync::IrqLock;
use crate::task::{Pipe, PipeRef};
use alloc::{string::String, sync::Arc, vec::Vec};

const STACK_TOP: usize = 0x7FFF_0000;
const STACK_PAGES: usize = 16;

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

/// Starts the program at `path` and returns its task id and output pipe.
pub fn spawn(path: &str) -> Result<(u32, PipeRef), String> {
    let elf = crate::fs::read(path).map_err(|e| alloc::format!("{}", e))?;
    let (entry, segs) = parse(&elf).map_err(String::from)?;
    let pipe: PipeRef = Arc::new(IrqLock::new(Pipe { text: String::new(), exit: None }));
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
    for i in 1..=STACK_PAGES {
        if !map(STACK_TOP - i * PAGE) {
            return;
        }
    }
    drop(elf);
    drop(segs);
    unsafe { enter_user(entry as u32, STACK_TOP as u32 - 16) }
}
