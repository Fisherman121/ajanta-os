//! User programs: ELF files from /bin, loaded into their own address space
//! and run in ring 3. They reach the kernel only through `int 0x80`.
use crate::mm::paging::{AddressSpace, USER_BASE, USER_END};
use crate::arch::idt::Frame;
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
    fn resume_user(frame: *const UserFrame) -> !;
}

/// A system call frame from ring 3: the registers the stub saved, then
/// the user stack pointer and segment the CPU pushed.
#[repr(C)]
#[derive(Clone, Copy)]
struct UserFrame {
    regs: Frame,
    esp: u32,
    ss: u32,
}

/// Exit codes of programs that have ended, until someone collects them.
static EXITS: IrqLock<Vec<(u32, i32)>> = IrqLock::new(Vec::new());

pub fn record_exit(id: u32, code: i32) {
    let mut e = EXITS.lock();
    if e.len() >= 64 {
        e.remove(0);
    }
    e.push((id, code));
}

/// The exit code of a program that has ended, or None if it was stopped
/// (by a fault or Ctrl+C) rather than exiting.
pub fn take_exit(id: u32) -> Option<i32> {
    let mut e = EXITS.lock();
    let i = e.iter().position(|&(t, _)| t == id)?;
    Some(e.remove(i).1)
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

/// Reads and checks a program file.
fn load(path: &str) -> Result<(Vec<u8>, usize, Vec<Segment>), String> {
    let elf = crate::fs::read(path).map_err(|e| alloc::format!("{}", e))?;
    let (entry, segs) = parse(&elf).map_err(String::from)?;
    Ok((elf, entry, segs))
}

/// Turns a path a program gave into an absolute one, from the directory
/// it was started in.
pub fn resolve(path: &str) -> String {
    let cwd = crate::task::current_pipe().map(|p| p.lock().cwd.clone()).unwrap_or_else(|| "/".into());
    crate::fs::path::resolve(&cwd, path)
}

/// Starts the program at `path` with the command line `args`. If `input`
/// is given it is all the program will read; otherwise the caller feeds
/// the pipe. Returns the task id and the pipe.
pub fn spawn(path: &str, args: &str, input: Option<&str>, cwd: &str) -> Result<(u32, PipeRef), String> {
    let (elf, entry, segs) = load(path)?;
    let mut p = Pipe::new(args, input);
    p.cwd = cwd.into();
    let pipe: PipeRef = Arc::new(IrqLock::new(p));
    let name = crate::fs::path::split(path).1;
    let id = crate::task::spawn_with_pipe(name, Some(pipe.clone()), move || start(elf, entry, segs));
    Ok((id, pipe))
}

/// Creates a child process that is a copy of the caller. The child shares
/// every page with its parent until one of them writes to it, and starts
/// by returning 0 from the same system call; the parent gets the child's
/// id. The two share the pipe, so their output goes to the same place.
pub fn fork(f: &Frame) -> i32 {
    // The CPU pushed the user ESP and SS just past the saved registers.
    let mut child = unsafe { *(f as *const Frame as *const UserFrame) };
    child.regs.eax = 0;
    let Some(space) = crate::task::with_space(|a| a.fork()).flatten() else { return -12 };
    let name = crate::task::current_name();
    let fds = crate::task::with_fds(|t| t.clone()).unwrap_or_default();
    crate::task::spawn_with_pipe(&name, crate::task::current_pipe(), move || {
        crate::task::set_space(space);
        crate::task::with_fds(|t| *t = fds);
        let frame = child; // on this task's own stack
        unsafe { resume_user(&frame) }
    }) as i32
}

/// Replaces the calling program with the one at `path`. Only returns if
/// the file cannot be loaded; after that the old program is gone.
pub fn exec(path: String, args: String) -> i32 {
    let path = resolve(&path);
    let (elf, entry, segs) = match load(&path) {
        Ok(l) => l,
        Err(_) => return -2,
    };
    crate::task::set_name(crate::fs::path::split(&path).1);
    if let Some(p) = crate::task::current_pipe() {
        p.lock().args = args;
    }
    drop(path); // start does not return, so nothing after it is freed
    start(elf, entry, segs);
    crate::task::exit()
}

/// Waits for task `id` to end and returns its exit code, or -1 if it was
/// stopped instead.
pub fn wait(id: u32) -> i32 {
    crate::task::wait_for(id);
    take_exit(id).unwrap_or(-1)
}

/// Runs in the new task: builds the address space, copies the program in
/// and drops to ring 3. Returns only if memory runs out.
fn start(elf: Vec<u8>, entry: usize, segs: Vec<Segment>) {
    crate::task::set_space(AddressSpace::new());
    // A new program starts with the console on 0, 1 and 2; after exec it
    // keeps the files it had.
    crate::task::with_fds(|t| {
        if t.is_empty() {
            *t = crate::fd::console_table();
        }
    });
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

/// Where mmap puts files: below shared memory, above the heap's range.
const MMAP_BASE: usize = 0x6000_0000;
const MMAP_END: usize = 0x7000_0000;

/// Maps the file at `path` into the caller's memory and returns where.
/// Nothing is read yet: each page comes from the disk on first touch (see
/// `file_fault`). The mapping is private, so writes stay in this process.
/// Returns the address and the file's size.
pub fn mmap(path: &str) -> Result<(usize, usize), i32> {
    let size = match crate::fs::read_range(path, 0, 0) {
        Ok((_, n)) if n > 0 => n,
        Ok(_) => return Err(-22), // EINVAL: nothing to map
        Err(_) => return Err(-2), // ENOENT
    };
    crate::task::with_space(|a| {
        let mut maps = a.maps.lock();
        let start = maps.iter().map(|m| (m.0 + m.1 + PAGE - 1) & !(PAGE - 1)).max().unwrap_or(MMAP_BASE);
        if start + size > MMAP_END {
            return Err(-12); // ENOMEM
        }
        maps.push((start, size, String::from(path)));
        Ok((start, size))
    })
    .unwrap_or(Err(-14))
}

/// The regions of task `id`'s address space, one per line, as in Linux's
/// /proc/<pid>/maps: start-end, then what is there.
pub fn maps(id: u32) -> Option<String> {
    use core::fmt::Write;
    crate::task::with_space_of(id, |a| {
        let mut out = String::new();
        let (heap, brk) = (a.heap_start.load(Relaxed), a.brk.load(Relaxed));
        let _ = writeln!(out, "{:08x}-{:08x} program", USER_BASE, heap);
        let _ = writeln!(out, "{:08x}-{:08x} heap", heap, brk);
        for (start, len, path) in a.maps.lock().iter() {
            let _ = writeln!(out, "{:08x}-{:08x} {}", start, (start + len + PAGE - 1) & !(PAGE - 1), path);
        }
        for (i, (name, frames)) in SHM_TABLE.lock().iter().enumerate() {
            let base = SHM_BASE + i * SHM_SLOT;
            if a.is_mapped(base) {
                let _ = writeln!(out, "{:08x}-{:08x} shared memory \"{}\"", base, base + frames.len() * PAGE, name);
            }
        }
        let _ = writeln!(out, "{:08x}-{:08x} stack (grows down to {:08x})", STACK_TOP - PAGE * STACK_PAGES, STACK_TOP, STACK_TOP - STACK_MAX);
        out
    })
}

/// A fault in a mapped file: reads that page of the file and maps it.
/// Called with interrupts on, as the disk read can take a while.
pub fn file_fault(addr: usize) -> bool {
    let page = addr & !(PAGE - 1);
    let Some(Some((start, path))) = crate::task::with_space(|a| {
        a.maps.lock().iter().find(|m| (m.0..m.0 + m.1).contains(&addr)).map(|m| (m.0, m.2.clone()))
    }) else {
        return false;
    };
    let Ok((data, _)) = crate::fs::read_range(&path, page - start, PAGE) else { return false };
    crate::task::with_space(|a| {
        if a.is_mapped(page) {
            return true; // another thread got here first
        }
        let Some(frame) = a.map_user(page) else { return false };
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), frame as *mut u8, data.len()) };
        a.file_pages.fetch_add(1, Relaxed);
        true
    })
    .unwrap_or(false)
}

/// Starts a thread: a new task in the caller's own address space, running
/// `entry(arg)` on the stack that ends at `stack`. It shares memory with
/// the caller and gets a copy of its open files. Returns the thread's id;
/// `wait` on it to join.
pub fn thread(entry: u32, arg: u32, stack: u32) -> i32 {
    let ok = |v: u32| (USER_BASE..USER_END).contains(&(v as usize));
    if !ok(entry) || !ok(stack.wrapping_sub(8)) || !ok(stack) {
        return -14; // EFAULT
    }
    let Some(space) = crate::task::current_space() else { return -22 };
    let fds = crate::task::with_fds(|t| t.clone()).unwrap_or_default();
    let name = crate::task::current_name();
    crate::task::spawn_with_pipe(&name, crate::task::current_pipe(), move || {
        crate::task::share_space(space);
        crate::task::with_fds(|t| *t = fds);
        // The entry point sees a normal call: a return address (none, the
        // thread must exit) and its one argument above it.
        let sp = (stack & !15) - 8;
        unsafe {
            core::ptr::write_volatile(sp as *mut u32, 0);
            core::ptr::write_volatile((sp + 4) as *mut u32, arg);
            enter_user(entry, sp)
        }
    }) as i32
}

/// Tasks sleeping in futex_wait: (address space, address, task).
static WAITERS: IrqLock<Vec<(usize, u32, u32)>> = IrqLock::new(Vec::new());

/// Sleeps while the u32 at `addr` still holds `expected`; returns -11
/// (EAGAIN) at once if it does not. Checking the value and going to sleep
/// happen with interrupts off, so a wake cannot slip in between: the race
/// a lock built on this must not lose.
pub fn futex_wait(addr: u32, expected: u32) -> i32 {
    if addr & 3 != 0 || !(USER_BASE..USER_END - 4).contains(&(addr as usize)) {
        return -14;
    }
    let Some(key) = crate::task::with_space(|a| a.key()) else { return -22 };
    let flags = crate::arch::irq_save();
    let now = unsafe { core::ptr::read_volatile(addr as *const u32) };
    if now != expected {
        crate::arch::irq_restore(flags);
        return -11;
    }
    WAITERS.lock().push((key, addr, crate::task::current_id()));
    crate::task::block();
    crate::arch::irq_restore(flags);
    0
}

/// Wakes up to `n` tasks waiting on `addr` in this address space.
pub fn futex_wake(addr: u32, n: u32) -> i32 {
    let Some(key) = crate::task::with_space(|a| a.key()) else { return -22 };
    let woken: Vec<u32> = {
        let mut w = WAITERS.lock();
        let mut out = Vec::new();
        w.retain(|&(k, a, id)| {
            if k == key && a == addr && (out.len() as u32) < n && crate::task::exists(id) {
                out.push(id);
                false
            } else {
                // Drop waiters that have ended meanwhile, keep the rest.
                crate::task::exists(id)
            }
        });
        out
    };
    for &id in &woken {
        crate::task::wake(id);
    }
    woken.len() as i32
}

/// Before returning to ring 3, runs the program's interrupt handler if a
/// Ctrl+C is pending. The interrupted state is saved on the user stack and
/// the frame is pointed at the handler, whose one argument is the address
/// of that saved state; the handler hands it back through `sigreturn`.
pub fn deliver_signal(f: &mut Frame) {
    if f.cs & 3 != 3 {
        return;
    }
    let Some(handler) = crate::task::take_signal() else { return };
    let uf = unsafe { &mut *(f as *mut Frame as *mut UserFrame) };
    let size = core::mem::size_of::<UserFrame>() as u32;
    let saved = (uf.esp - size) & !15;
    let sp = saved - 8;
    if (sp as usize) < USER_END - STACK_MAX {
        return; // no room on the stack: drop it
    }
    unsafe {
        core::ptr::write_volatile(saved as *mut UserFrame, *uf);
        core::ptr::write_volatile(sp as *mut u32, 0); // no return address
        core::ptr::write_volatile((sp + 4) as *mut u32, saved);
    }
    uf.regs.eip = handler;
    uf.esp = sp;
}

/// Puts back the state `deliver_signal` saved at `saved`. Only the parts a
/// program may change are taken from user memory: the code and stack
/// segments stay ring 3 and only the arithmetic flags of EFLAGS change.
pub fn sigreturn(f: &mut Frame, saved: u32) -> bool {
    let size = core::mem::size_of::<UserFrame>();
    if !(USER_BASE..USER_END - size).contains(&(saved as usize)) {
        return false;
    }
    let old = unsafe { core::ptr::read_volatile(saved as *const UserFrame) };
    let uf = unsafe { &mut *(f as *mut Frame as *mut UserFrame) };
    let (cs, ss, ds, es, fs, gs) = (uf.regs.cs, uf.ss, uf.regs.ds, uf.regs.es, uf.regs.fs, uf.regs.gs);
    let keep = uf.regs.eflags & !0xCD5;
    *uf = old;
    uf.regs.cs = cs;
    uf.ss = ss;
    (uf.regs.ds, uf.regs.es, uf.regs.fs, uf.regs.gs) = (ds, es, fs, gs);
    uf.regs.eflags = keep | (old.regs.eflags & 0xCD5);
    true
}

/// Where shared memory regions are mapped: one 1 MiB slot per region,
/// at the same address in every process that opens it.
const SHM_BASE: usize = 0x7000_0000;
const SHM_SLOT: usize = 1 << 20;
const SHM_REGIONS: usize = 16;

/// Named shared memory regions and their frames. The table keeps one
/// share of each frame itself, so a region outlives the processes that
/// use it, like a file in /dev/shm.
static SHM_TABLE: IrqLock<Vec<(String, Vec<usize>)>> = IrqLock::new(Vec::new());

/// Maps the region called `name` into this process, creating it with
/// `size` bytes (rounded up to pages, at most 1 MiB) if it does not exist.
/// Returns its address, the same in every process.
pub fn shm_open(name: &str, size: usize) -> i32 {
    if name.is_empty() || name.len() > 32 || size == 0 || size > SHM_SLOT {
        return -22; // EINVAL
    }
    let (slot, frames) = {
        let mut t = SHM_TABLE.lock();
        match t.iter().position(|r| r.0 == name) {
            Some(i) => (i, t[i].1.clone()),
            None => {
                if t.len() == SHM_REGIONS {
                    return -28; // ENOSPC
                }
                let mut frames = Vec::new();
                for _ in 0..size.div_ceil(PAGE) {
                    let Some(f) = crate::mm::frame::alloc() else {
                        frames.into_iter().for_each(crate::mm::frame::free);
                        return -12;
                    };
                    unsafe { core::ptr::write_bytes(f as *mut u8, 0, PAGE) };
                    frames.push(f);
                }
                t.push((String::from(name), frames.clone()));
                (t.len() - 1, frames)
            }
        }
    };
    let base = SHM_BASE + slot * SHM_SLOT;
    let ok = crate::task::with_space(|a| frames.iter().enumerate().all(|(i, &f)| a.map_shared(base + i * PAGE, f)));
    if ok == Some(true) { base as i32 } else { -14 }
}
