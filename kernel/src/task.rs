//! Tasks and the preemptive round-robin scheduler.
//!
//! Every task has its own kernel stack in the STACKS_BASE region, with an
//! unmapped guard page below it. The timer interrupt calls `tick`, which
//! switches to the next ready task when the current one has used its time
//! slice. Switching itself is `switch_context` in isr.asm.
use crate::mm::{frame, paging, PAGE, STACKS_BASE};
use crate::sync::IrqLock;
use alloc::{boxed::Box, string::String, sync::Arc, vec::Vec};
use crate::mm::paging::AddressSpace;

/// Output of a user program, read by the terminal that started it.
/// Size of the x87 state that switch_context saves, in 32-bit words.
const FPU_WORDS: usize = 27;

pub struct Pipe {
    /// What the program, and any children it forks, wrote.
    pub text: String,
    /// What the program has yet to read, and whether more can come.
    pub input: alloc::collections::VecDeque<u8>,
    pub eof: bool,
    /// The command line it was started with, program name first.
    pub args: String,
    /// The directory relative paths start from.
    pub cwd: String,
}

impl Pipe {
    pub fn new(args: &str, input: Option<&str>) -> Pipe {
        Pipe {
            text: String::new(),
            input: input.unwrap_or("").bytes().collect(),
            eof: input.is_some(),
            args: args.into(),
            cwd: "/home/guest".into(),
        }
    }
}
pub type PipeRef = Arc<IrqLock<Pipe>>;

const SLOT: usize = 64 * 1024; // guard page + 60 KiB stack
const MAX_TASKS: usize = 64;
const SLICE_TICKS: u32 = 2; // 20 ms at 100 Hz, for the default nice level
const DEFAULT_NICE: u8 = 2;

/// Ticks a task may run before the next one gets the CPU: 80, 40, 20 or
/// 10 ms for nice 0 to 3. Every ready task still gets a turn each round,
/// so a nice task runs less but never starves.
fn slice_for(nice: u8) -> u32 {
    SLICE_TICKS << DEFAULT_NICE >> nice.min(3)
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    Ready,
    Running,
    Sleeping,
    Blocked,
    Dead,
}

struct Task {
    id: u32,
    name: String,
    state: State,
    esp: u32,
    slot: Option<usize>,
    wake_at: u32,
    cpu_ticks: u32,
    /// Yielding mutexes held; a kill waits until this drops to zero.
    locks: u32,
    kill_pending: bool,
    /// A task blocked in `wait_for` on this one, woken when it ends.
    waiter: u32,
    /// 0 to 3, higher is nicer to others: a shorter time slice.
    nice: u8,
    /// User address of the program's interrupt handler, 0 for none.
    sig_handler: u32,
    /// An interrupt (Ctrl+C) that the handler has not been run for yet.
    sig_pending: bool,
    /// Set for user programs: their page directory and output.
    space: Option<Arc<AddressSpace>>,
    pipe: Option<PipeRef>,
    /// Open files, for user programs.
    fds: crate::fd::Table,
    kstack_top: u32,
}

struct Scheduler {
    tasks: Vec<Box<Task>>,
    current: usize, // index into tasks
    next_id: u32,
    slots: [bool; MAX_TASKS],
    slice: u32,
    /// Set once boot is done and task 0 only halts.
    idle_mode: bool,
}

static SCHED: IrqLock<Scheduler> = IrqLock::new(Scheduler {
    tasks: Vec::new(),
    current: 0,
    next_id: 1,
    slots: [false; MAX_TASKS],
    slice: 0,
    idle_mode: false,
});

extern "C" {
    fn switch_context(save_esp: *mut u32, next_esp: u32);
}

/// Turns the boot thread into task 0, the idle task.
pub fn init() {
    let mut s = SCHED.lock();
    s.tasks.push(Box::new(Task {
        id: 0, name: "idle".into(), state: State::Running, esp: 0, slot: None, wake_at: 0, cpu_ticks: 0, locks: 0, kill_pending: false, waiter: 0, nice: DEFAULT_NICE, sig_handler: 0, sig_pending: false,
        space: None, pipe: None, fds: Vec::new(), kstack_top: 0,
    }));
    kprintln!("[ ok ] scheduler: round robin, {} ms slices", SLICE_TICKS * 10);
}

type Entry = Box<dyn FnOnce() + Send>;

extern "C" fn task_start(entry: *mut Entry) -> ! {
    crate::arch::sti();
    let f = unsafe { Box::from_raw(entry) };
    f();
    exit()
}

/// Starts `f` as a new task and returns its id.
pub fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> u32 {
    spawn_with_pipe(name, None, f)
}

pub fn spawn_with_pipe(name: &str, pipe: Option<PipeRef>, f: impl FnOnce() + Send + 'static) -> u32 {
    let entry: *mut Entry = Box::into_raw(Box::new(Box::new(f)));
    let mut s = SCHED.lock();
    let slot = s.slots.iter().position(|u| !u).expect("too many tasks");
    s.slots[slot] = true;
    let base = STACKS_BASE + slot * SLOT;
    drop(s);
    paging::map_fresh(base + PAGE, SLOT - PAGE); // base itself is the guard page

    // Build the stack switch_context expects to pop: an FPU image, eflags,
    // edi, esi, ebx, ebp, then the return address, which lands in
    // task_start(entry). The FPU image is the state after fninit: control
    // word 0x37F (all exceptions masked) and every register empty.
    let top = (base + SLOT) as *mut u32;
    let mut init = [0u32; FPU_WORDS + 8];
    init[0] = 0x37F;
    init[2] = 0xFFFF;
    init[FPU_WORDS..].copy_from_slice(&[0x2, 0, 0, 0, 0, task_start as *const () as u32, 0, entry as u32]);
    let esp = unsafe {
        let sp = top.sub(init.len());
        for (i, v) in init.iter().enumerate() {
            sp.add(i).write(*v);
        }
        sp as u32
    };
    let mut s = SCHED.lock();
    let id = s.next_id;
    s.next_id += 1;
    s.tasks.push(Box::new(Task {
        id, name: name.into(), state: State::Ready, esp, slot: Some(slot), wake_at: 0, cpu_ticks: 0,
        locks: 0, kill_pending: false, waiter: 0, nice: DEFAULT_NICE, sig_handler: 0, sig_pending: false, space: None, pipe, fds: Vec::new(), kstack_top: (base + SLOT) as u32,
    }));
    id
}

/// Picks the next task to run and switches to it.
pub fn schedule() {
    let flags = crate::arch::irq_save();
    let (save, next) = {
        let mut s = SCHED.lock();
        reap(&mut s);
        let now = crate::time::ticks();
        for t in s.tasks.iter_mut() {
            if t.state == State::Sleeping && now >= t.wake_at {
                t.state = State::Ready;
            }
        }
        let n = s.tasks.len();
        let cur = s.current;
        // Round robin over everything but idle; idle only if nothing is ready.
        let pick = (1..=n).map(|i| (cur + i) % n)
            .find(|&i| (i != 0 || !s.idle_mode) && (s.tasks[i].state == State::Ready || (i == cur && s.tasks[i].state == State::Running)))
            .unwrap_or(0);
        s.slice = 0;
        if pick == cur {
            s.tasks[cur].state = State::Running;
            None
        } else {
            if s.tasks[cur].state == State::Running {
                s.tasks[cur].state = State::Ready;
            }
            s.tasks[pick].state = State::Running;
            s.current = pick;
            // Load the next task's address space and tell the CPU which
            // kernel stack to use if it is interrupted in user mode.
            match &s.tasks[pick].space {
                Some(space) => space.activate(),
                None => crate::mm::paging::activate_kernel(),
            }
            crate::arch::gdt::set_kernel_stack(s.tasks[pick].kstack_top);
            let save = &mut s.tasks[cur].esp as *mut u32;
            Some((save, s.tasks[pick].esp))
        }
        .unzip()
    };
    if let (Some(save), Some(next)) = (save, next) {
        unsafe { switch_context(save, next) };
    }
    crate::arch::irq_restore(flags);
}

/// Frees dead tasks other than the one running now.
fn reap(s: &mut Scheduler) {
    let mut i = 1;
    while i < s.tasks.len() {
        if s.tasks[i].state == State::Dead && i != s.current {
            let t = s.tasks.remove(i);
            if i < s.current {
                s.current -= 1;
            }
            if let Some(slot) = t.slot {
                let base = STACKS_BASE + slot * SLOT;
                for page in (base + PAGE..base + SLOT).step_by(PAGE) {
                    if let Some(f) = paging::unmap(page) {
                        frame::free(f);
                    }
                }
                s.slots[slot] = false;
            }
        } else {
            i += 1;
        }
    }
}

/// Called by the boot thread when it has nothing left to do: from now on
/// task 0 only runs when no other task is ready.
pub fn become_idle() -> ! {
    SCHED.lock().idle_mode = true;
    loop {
        unsafe { core::arch::asm!("sti; hlt") };
    }
}

/// Called from the timer interrupt.
pub fn tick() {
    let preempt = {
        let mut s = SCHED.lock();
        if s.tasks.is_empty() {
            return;
        }
        let cur = s.current;
        s.tasks[cur].cpu_ticks += 1;
        s.slice += 1;
        (cur == 0 && s.idle_mode) || s.slice >= slice_for(s.tasks[cur].nice)
    };
    if preempt {
        schedule();
    }
}

fn set_current_state(st: State, wake_at: u32) {
    let mut s = SCHED.lock();
    let cur = s.current;
    s.tasks[cur].state = st;
    s.tasks[cur].wake_at = wake_at;
}

pub fn exit() -> ! {
    let waiter = {
        let s = SCHED.lock();
        s.tasks[s.current].waiter
    };
    set_current_state(State::Dead, 0);
    wake(waiter);
    schedule();
    unreachable!("dead task was scheduled");
}

pub fn sleep_ms(ms: u32) {
    let ticks = ms.div_ceil(1000 / crate::time::HZ).max(1);
    set_current_state(State::Sleeping, crate::time::ticks() + ticks);
    schedule();
}

pub fn yield_now() {
    schedule();
}

/// Blocks the current task until `wake` is called for it. The caller checks
/// its condition with interrupts off, so a wake cannot be lost in between.
pub fn block() {
    let flags = crate::arch::irq_save();
    set_current_state(State::Blocked, 0);
    schedule();
    crate::arch::irq_restore(flags);
}

pub fn wake(id: u32) {
    if id == 0 {
        return; // no task: 0 is the idle task, which never waits
    }
    let mut s = SCHED.lock();
    if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id) {
        if t.state == State::Blocked || t.state == State::Sleeping {
            t.state = State::Ready;
        }
    }
}

pub fn current_id() -> u32 {
    let s = SCHED.lock();
    s.tasks.get(s.current).map(|t| t.id).unwrap_or(0)
}

/// The newest task writing to `pipe`: the program in the foreground.
pub fn newest_on_pipe(pipe: &PipeRef) -> Option<u32> {
    SCHED.lock().tasks.iter()
        .filter(|t| t.state != State::Dead && t.pipe.as_ref().is_some_and(|p| Arc::ptr_eq(p, pipe)))
        .map(|t| t.id)
        .max()
}

pub fn current_name() -> String {
    let s = SCHED.lock();
    s.tasks[s.current].name.clone()
}

pub fn set_name(name: &str) {
    let mut s = SCHED.lock();
    let cur = s.current;
    s.tasks[cur].name = name.into();
}

pub fn exists(id: u32) -> bool {
    SCHED.lock().tasks.iter().any(|t| t.id == id && t.state != State::Dead)
}

/// Ends a task. Returns false if there is no such task or it is idle.
pub fn kill(id: u32) -> bool {
    if id == 0 {
        return false;
    }
    if id == current_id() {
        exit();
    }
    let mut s = SCHED.lock();
    match s.tasks.iter_mut().find(|t| t.id == id && t.state != State::Dead) {
        // Killing a task inside a yielding mutex would leave it locked.
        Some(t) if t.locks > 0 => { t.kill_pending = true; true }
        Some(t) => {
            t.state = State::Dead;
            let w = t.waiter;
            drop(s);
            wake(w);
            true
        }
        None => false,
    }
}

/// Sleeps until task `id` has ended. Its exit wakes this task, so the
/// wait doesn't cost a polling interval; interrupts stay off between the
/// check and the sleep, so the wake can't come in between and be lost.
pub fn wait_for(id: u32) {
    let me = current_id();
    let flags = crate::arch::irq_save();
    loop {
        {
            let mut s = SCHED.lock();
            match s.tasks.iter_mut().find(|t| t.id == id && t.state != State::Dead) {
                Some(t) => t.waiter = me,
                None => break,
            }
        }
        sleep_ms(100); // the wake normally comes first; this is a backstop
    }
    crate::arch::irq_restore(flags);
}

/// Ctrl+C for task `id`: runs its handler if it installed one, and ends
/// it otherwise. A sleeping task is woken so it sees the signal.
pub fn interrupt(id: u32) -> bool {
    {
        let mut s = SCHED.lock();
        if let Some(t) = s.tasks.iter_mut().find(|t| t.id == id && t.state != State::Dead) {
            if t.sig_handler != 0 {
                t.sig_pending = true;
                if t.state == State::Sleeping || t.state == State::Blocked {
                    t.state = State::Ready;
                }
                return true;
            }
        }
    }
    kill(id)
}

/// Sets task `id`'s nice level, 0 to 3. Returns false if there is no
/// such task.
pub fn set_nice(id: u32, nice: u8) -> bool {
    let mut s = SCHED.lock();
    match s.tasks.iter_mut().find(|t| t.id == id && t.state != State::Dead) {
        Some(t) => { t.nice = nice.min(3); true }
        None => false,
    }
}

/// Installs the current task's interrupt handler, returning the old one.
pub fn set_sig_handler(addr: u32) -> u32 {
    let mut s = SCHED.lock();
    let cur = s.current;
    core::mem::replace(&mut s.tasks[cur].sig_handler, addr)
}

pub fn signal_pending() -> bool {
    let s = SCHED.lock();
    s.tasks[s.current].sig_pending
}

/// Takes the current task's pending signal: the handler to run, if any.
pub fn take_signal() -> Option<u32> {
    let mut s = SCHED.lock();
    let cur = s.current;
    let t = &mut s.tasks[cur];
    if t.sig_pending && t.sig_handler != 0 {
        t.sig_pending = false;
        Some(t.sig_handler)
    } else {
        None
    }
}

/// Called by `sync::Mutex` when the current task takes or releases it.
pub fn lock_held(delta: i32) {
    let die = {
        let mut s = SCHED.lock();
        let cur = s.current;
        let t = &mut s.tasks[cur];
        t.locks = (t.locks as i32 + delta).max(0) as u32;
        t.locks == 0 && t.kill_pending
    };
    if die {
        exit();
    }
}

pub struct Info {
    pub nice: u8,
    pub id: u32,
    pub name: String,
    pub state: State,
    pub cpu_ticks: u32,
}

pub fn list() -> Vec<Info> {
    SCHED.lock().tasks.iter().filter(|t| t.state != State::Dead)
        .map(|t| Info { nice: t.nice, id: t.id, name: t.name.clone(), state: t.state, cpu_ticks: t.cpu_ticks })
        .collect()
}

/// Gives the current task a user address space and switches to it.
pub fn set_space(space: AddressSpace) {
    share_space(Arc::new(space));
}

/// Gives the current task an address space that other tasks also use:
/// the threads of one program share one.
pub fn share_space(space: Arc<AddressSpace>) {
    let mut s = SCHED.lock();
    let cur = s.current;
    space.activate();
    s.tasks[cur].space = Some(space);
}

pub fn current_space() -> Option<Arc<AddressSpace>> {
    let s = SCHED.lock();
    s.tasks[s.current].space.clone()
}

/// Runs `f` with the current task's table of open files. `f` must not
/// sleep or do file system work: the scheduler is locked meanwhile.
pub fn with_fds<R>(f: impl FnOnce(&mut crate::fd::Table) -> R) -> Option<R> {
    let mut s = SCHED.lock();
    let cur = s.current;
    Some(f(&mut s.tasks[cur].fds))
}

/// Runs `f` with the current task's address space.
pub fn with_space<R>(f: impl FnOnce(&AddressSpace) -> R) -> Option<R> {
    let s = SCHED.lock();
    s.tasks[s.current].space.as_deref().map(f)
}

pub fn current_pipe() -> Option<PipeRef> {
    let s = SCHED.lock();
    s.tasks[s.current].pipe.clone()
}

/// Pages mapped in a task's user address space, if it has one.
pub fn user_pages(id: u32) -> Option<usize> {
    let s = SCHED.lock();
    s.tasks.iter().find(|t| t.id == id).and_then(|t| t.space.as_ref().map(|a| a.pages()))
}

/// Runs `f` on task `id`'s address space, if it has one.
pub fn with_space_of<R>(id: u32, f: impl FnOnce(&AddressSpace) -> R) -> Option<R> {
    let s = SCHED.lock();
    s.tasks.iter().find(|t| t.id == id).and_then(|t| t.space.as_deref()).map(f)
}

/// Pages a task has read in from files it mapped with mmap.
pub fn file_pages(id: u32) -> usize {
    let s = SCHED.lock();
    s.tasks.iter().find(|t| t.id == id).and_then(|t| t.space.as_ref().map(|a| a.file_pages.load(core::sync::atomic::Ordering::Relaxed))).unwrap_or(0)
}

/// A CPU exception in a task ends that task instead of the whole system.
pub fn fault(name: &str, eip: u32, addr: u32, user: bool, trace: &str) {
    let id = current_id();
    if user {
        if let Some(p) = current_pipe() {
            let msg = alloc::format!("\n{} at {:#010x} (address {:#010x}): program stopped\n{}", name, eip, addr, trace);
            p.lock().text.push_str(&msg);
        }
        kprintln!("user task {} stopped: {} at {:#010x}", id, name, eip);
        exit();
    }
    if id == 0 {
        panic!("{} in the kernel at {:#010x} (address {:#010x})", name, eip, addr);
    }
    kprintln!("task {} killed: {} at {:#010x}", id, name, eip);
    exit();
}
