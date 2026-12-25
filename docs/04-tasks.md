# 4. Tasks and scheduling

Files: `kernel/src/task.rs`, `switch_context` in `kernel/src/arch/isr.asm`

## Model

Every app, the compositor and the idle loop are **tasks**: kernel threads with their own stack, sharing one address space. A task is a `Box<Task>` holding its id, name, state (`Ready`, `Running`, `Sleeping`, `Blocked`, `Dead`), saved stack pointer, stack slot, wake-up tick and CPU tick count.

## Switching

`switch_context(save: *mut u32, next: u32)` is eleven instructions of assembly:

```
push ebp, ebx, esi, edi      ; callee-saved registers
pushfd                       ; including the interrupt flag
mov [save], esp              ; remember where we stopped
mov esp, next                ; jump onto the other stack
popfd, pop edi, esi, ebx, ebp
ret                          ; return into the other task
```

Only callee-saved registers need saving, because the C calling convention already makes the caller save the rest. EFLAGS is saved so a task resumes with its own interrupt state.

A **new task** gets a hand-built stack: EFLAGS with interrupts off, four zero registers, the address of `task_start` as the return address, a dummy return address and the boxed closure as the argument. The first switch into it "returns" into `task_start(closure)`, which turns interrupts on, runs the closure and calls `exit`.

## Scheduling

Round robin, with a time slice that depends on the task's nice level:

- The timer calls `tick`, which charges the tick to the running task and calls `schedule` when the slice is used up.
- `schedule` wakes sleepers whose time has come, then picks the next `Ready` task after the current one. Task 0 (idle, which only runs `hlt`) is picked only when nothing else is ready, and when idle is running, every tick checks for work.
- Dead tasks are reaped on the next schedule: their stack pages are unmapped and the frames freed. A task cannot free its own stack while running on it, so this always happens from another task.

Each task has a nice level from 0 to 3, 2 by default, set with `renice <level> <id>`. It only changes the slice: 80, 40, 20 or 10 ms. Every ready task still gets a turn in each round, so a nice task gets less of the CPU but can never be starved, which strict priorities (always run the highest ready task) would allow without aging. With two busy `spin` tasks at levels 0 and 3, the first gets about eight times the CPU of the second, which Monitor and `/proc/<id>/status` show.

`schedule` disables interrupts itself, so it is safe to call from a task (`yield_now`, `sleep_ms`, `block`) and from the timer interrupt.

## Blocking without lost wake-ups

Window events wake the owning task with `wake(id)`. A task waiting for input checks its queue and sleeps; if an event arrives between the check and the sleep, the worst case is that it sleeps until its timeout (the apps use 100 ms to 1 s), so no event is lost.

## Faults and killing

A CPU exception inside a task (for example a page fault from a bad pointer) prints the fault and **ends only that task**; the window manager then removes its windows. A fault in task 0 is a kernel bug and panics. `kill` marks a task dead. Most locks in the kernel disable interrupts while held, so a task cannot be preempted (or killed) inside them. The file system lock is a yielding mutex, so a task can be preempted while holding it; killing such a task is deferred until it releases the lock, otherwise the file system would stay locked forever.

## Proof it works

At boot, two tasks spin in tight loops that never yield. After 200 ms both counters must have moved; that only happens if the timer preempts them. In the desktop, `spin` in the terminal starts a busy task and the Monitor shows the scheduler sharing the CPU.

## Limits and next steps

- The exception handler runs on the faulting task's stack, so overflowing into the guard page faults again while the CPU pushes the exception frame. On real hardware that becomes a double fault, and a task gate for `#DF` (or for `#PF`) would switch to a fresh stack and let the kernel end just that task. I tried this: v86 enters the page-fault task correctly, but it does not implement switching back with a far jump or a nested-task `iret`, and it never raises `#DF` for a fault during exception delivery. So in the browser a kernel stack overflow stops the emulator, and the design note records why.
- Nice levels change how long a task runs, not how soon it runs. An interactive task that wakes up still waits for its turn; a scheduler that favours tasks that slept (like CFS or a multilevel feedback queue) would answer faster.
- The kernel itself avoids floating point. User programs may use it, since the FPU state is saved on every switch (see the user mode note).

## Questions to expect

- *Why not strict priorities?* A busy high-priority task would keep a lower one from ever running. Weighting the slice keeps every task moving with no extra bookkeeping.
- *How long does a task wait for the CPU?* At most one round: the sum of the other ready tasks' slices.
