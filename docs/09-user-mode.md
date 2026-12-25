# 9. User programs and system calls

Files: `kernel/src/process.rs`, `kernel/src/syscall.rs`, `kernel/src/mm/paging.rs` (`AddressSpace`), `enter_user` in `arch/isr.asm`, `user/`

The desktop apps are kernel tasks. Programs in `/bin` are different: they are separate ELF files, run in **ring 3**, have **their own page directory**, and can only reach the kernel through `int 0x80`. Type `ls /bin` in the terminal, then `hello`, `motd`, `primes`, `fault`, `life`, `calc`, `memtest`, `uniq`, `forktest` or `sh`.

## Address spaces

Each process gets its own page directory:

- Entries for the kernel's ranges (identity-mapped RAM, task stacks, heap, framebuffer) are copied from the master directory **without the user bit**, so the kernel is mapped but ring 3 cannot touch it.
- The range from 1 GiB to 2 GiB is the process's own. Pages there are mapped with the user bit and freed when the process ends.
- The kernel's half can change after a process starts (the heap grows, new task stacks appear), so it is copied again every time the process's directory is loaded. When the kernel adds a page table while a process directory is active, it writes it into the active directory too.

The scheduler loads the next task's directory into `CR3` on every switch (or the master directory for kernel tasks) and points the TSS's `esp0` at the next task's kernel stack.

## Loading a program

`process::spawn(path)`:

1. reads the file from AjFS and checks the ELF header: 32-bit, x86, and every `PT_LOAD` segment and the entry point inside 1-2 GiB;
2. starts a kernel task with a pipe that holds its output, its input and its command line;
3. that task creates the address space, maps zeroed pages for each segment, copies the file bytes in (through the new virtual addresses, since the directory is already active), maps the first 16 KiB of the stack below `0x7FFF0000`, sets the heap to start at the first page after the last segment, and
4. calls `enter_user`, which builds the stack frame an interrupt from ring 3 would have left (SS, ESP, EFLAGS with interrupts on, CS, EIP, all with privilege level 3) and executes `iret`.

## System calls

`int 0x80` has a gate with DPL 3, so ring 3 may call it. The CPU switches to the task's kernel stack (from the TSS) and the normal interrupt path saves the registers. The number is in `EAX`, arguments in `EBX`, `ECX`, `EDX`, `ESI`, and the result goes back in `EAX`.

| # | Call | |
|---|---|---|
| 0 | `exit(code)` | records the code in the pipe and ends the task |
| 1 | `write(ptr, len)` | appends to the pipe the terminal is reading |
| 2 | `sleep(ms)` | |
| 3 | `getpid()` | |
| 4 | `uptime_ms()` | |
| 5 | `read_file(path, len, buf, buf_len)` | reads a file from AjFS into the program's buffer |
| 6 | `yield()` | |
| 7 | `time()` | local Unix time |
| 8 | `free_memory()` | KiB of free physical memory |
| 9 | `win_open(w, h, title, len)` | opens a desktop window owned by the program, returns its id |
| 10 | `win_draw(id, pixels, len)` | copies a whole frame of 32-bit pixels into the window |
| 11 | `win_event(id, out)` | writes the next input event (kind and three values) or returns 0 |
| 12 | `sbrk(delta)` | moves the end of the heap, returns the old end |
| 13 | `read(buf, len)` | waits for input; returns 0 once the input is closed |
| 14 | `args(buf, len)` | copies the command line |
| 15 | `fork()` | copies the process; returns 0 in the child and the child's id in the parent |
| 16 | `exec(path, len, args, len)` | replaces the process with another program |
| 17 | `wait(pid)` | waits for a process to end and returns its exit code |
| 18, 19 | `read_fd(fd, buf, len)`, `write_fd(fd, buf, len)` | read or write a descriptor (calls 13 and 1 use descriptors 0 and 1) |
| 20 | `open(path, len, mode)` | opens a file to read, write (create or empty) or append; returns a descriptor |
| 21 | `close(fd)` | |
| 22 | `pipe(out)` | makes a pipe and writes its read and write descriptors |
| 23 | `dup2(old, new)` | makes `new` refer to the file `old` refers to |
| 24 | `thread(entry, arg, stack)` | starts a thread in this address space; `wait` joins it |
| 25 | `futex_wait(addr, value)` | sleeps while the word at `addr` holds `value` |
| 26 | `futex_wake(addr, n)` | wakes up to `n` threads sleeping on `addr` |
| 27 | `signal(handler)` | runs `handler` on Ctrl+C instead of ending; 0 restores that |
| 28 | `sigreturn(saved)` | resumes the state a signal interrupted |
| 29 | `shm_open(name, size)` | maps a named shared memory region and returns its address |
| 30 | `readdir(path, buf)` | lists a directory, one name per line, `/` after directories |
| 31 | `connect(host, port)` | opens a TCP connection and returns it as a file descriptor |
| 32 | `mmap(path, &size)` | maps a file privately; pages are read from the disk on first touch |

`life` uses the last three: a Game of Life that computes and draws every pixel in ring 3 and hands the frame to the kernel, which copies it into the window's canvas. The compositor treats it like any other window, and closes it if the program is stopped with Ctrl+C.

**Every pointer is checked**: the whole range must lie in 1-2 GiB. A range there that is not mapped page-faults inside the system call, which ends the program, never the kernel. Interrupts are turned back on at the start of each call so a long call (a file read, a sleep) does not stop the scheduler.

## Memory on demand

`sbrk` only moves a number, the end of the heap. Nothing is mapped until the program touches an address: the page fault handler checks whether the missing page is below the break, or inside the 1 MiB reserved for the stack, and if so maps a zeroed page and returns, so the faulting instruction runs again. Anything else is a real fault. Shrinking the heap unmaps whole pages and frees their frames.

`memtest` shows it: free memory hardly moves when it reserves 4 MiB, drops by 4 MiB when it writes to all of it, and comes back when it frees it.

```
free memory at start       58476 KiB
after reserving 4 MiB      58472 KiB
after writing all of it    54372 KiB
after freeing it           58472 KiB
```

The allocator in `user/src/heap.rs` sits on top. Blocks up to 2 KiB come from free lists of seven fixed sizes, refilled a page at a time, so the common case is a pointer pop. Larger blocks live in one list sorted by address, so a freed block merges with its neighbours, and a free block of 64 KiB or more at the very end of the heap is handed back with a negative `sbrk`. Every block has a 16-byte header with its size and start, which keeps payloads 16-byte aligned and lets a stricter alignment be met by moving the payload up inside a larger block.

## Input and arguments

The terminal works like a terminal in cooked mode while a program runs: it echoes and edits the line itself and hands it over on Enter, and Ctrl+D closes the input. `read` sleeps in 10 ms steps until there is input. A program can also be a stage of a pipeline (`cat notes.txt | sort | uniq -c`): the shell gives it the previous stage's output as its whole input, already closed. As the last stage it runs in the foreground; earlier in the pipeline the terminal waits for it to finish and passes what it wrote to the next stage, so `http example.com | wc` works. Output redirection with `>` and `>>` works for programs too; the terminal writes the output to the file when the program exits.

## Floating point

User programs are built for i586, where `f64` arithmetic runs on the x87 FPU. The FPU registers belong to whichever task is on the CPU, so `switch_context` saves the 108-byte FPU image with `fnsave` and loads the next task's with `frstor`. A new task's stack starts with the image `fninit` would leave. The kernel itself never uses floating point, so a system call or interrupt does not disturb a program's FPU state. `calc` relies on this, and writes out `sqrt` (Newton's method) and `sin` (a Taylor series after reducing the angle), since a `no_std` program has no maths library.

## fork, exec and wait

`fork` copies a process without copying its memory. `AddressSpace::fork` allocates new page tables only: every writable user page becomes read-only in both parent and child and is marked copy-on-write with bit 9, which the CPU ignores, and the frame's owner count goes up by one (`mm/frame.rs` keeps a byte per frame). The first write to such a page faults with error bits "present" and "write"; the handler gives the writer its own copy, or, if it is the last owner, just turns write access back on. Because `CR0.WP` is set, a write by the kernel into a program's buffer during a system call takes the same path.

The child starts from a copy of the parent's system call frame, the registers plus the user ESP and SS the CPU pushed, with EAX set to 0. `resume_user` points ESP at that copy and jumps into the normal interrupt exit path, so the child leaves the same `int 0x80` as its parent, in the same place, seeing a different return value.

`forktest` shows the cost:

```
parent filled 2 MiB         free  56352 KiB
child after fork            free  56276 KiB    page tables and a kernel stack
child wrote 256 KiB         free  56016 KiB    64 pages copied
parent: child 8 exited (7)  free  56352 KiB
```

`exec` loads a new ELF into a fresh address space and drops the old one; `wait` sleeps until the process is gone and returns the exit code it passed to `exit`, which is kept in a small table because parent and child share one pipe. `sh` is a shell that runs in ring 3 and uses all three the Unix way: fork, exec in the child, wait in the parent. Ctrl+C in the terminal stops the newest process writing to the pipe, so it ends the program the shell started and leaves the shell running.

## File descriptors and pipes

Each process has a table of open files (`kernel/src/fd.rs`), and a new program starts with the console on 0, 1 and 2. A file is the console, a file on disk, or one end of a pipe. `fork` copies the table, so parent and child share the same open files, and `exec` keeps it; that is all a shell needs to connect programs. In `sh`, for each stage of `cat /docs/README.md | wc`, the child calls `dup2` to put the pipe's write end on descriptor 1 (or its read end on 0), closes the originals and calls `exec`.

A pipe is a 64 KiB buffer that counts its open ends. A reader gets 0, the end of input, only when the buffer is empty and no writer is left, so the shell must close its own copies of the pipe ends after forking, or `wc` would wait forever. A writer blocks while the pipe is full, and gets an error if every reader is gone. The ends are closed when the last reference to them is dropped, which also happens when a killed or faulted process is cleaned up.

Disk files are read whole on `open` and written back on `close` or `exit`. File system calls can sleep, and the place where a dead task's resources are dropped runs with the scheduler locked, so writing back there is not allowed; a program that is killed loses what it had not closed.

## Threads and futexes

A thread is a task that shares its creator's address space. The space is reference counted, so the page directory is freed when the last thread of the program ends. `thread` takes an entry point, one argument and the top of a stack the caller allocated; the kernel writes the argument where a cdecl function expects it and enters ring 3 there. In the runtime, `user::spawn` puts a 64 KiB stack on the heap and `join` waits for the thread before freeing it.

`user::Mutex` is the three-state futex lock: 0 free, 1 held, 2 held with someone waiting. Taking a free lock is a single compare-and-swap with no system call. A thread that finds it held swaps in 2 and calls `futex_wait(addr, 2)`, which sleeps only if the word still reads 2, so a release that happens between the swap and the call is not missed. The kernel reads the word and goes to sleep with interrupts off, which is what makes that check-and-sleep atomic on one CPU. Release swaps in 0 and calls `futex_wake` only if the old value was 2.

The `threads` program shows why this matters. Four threads each add a million to one counter. Without the lock, about three quarters of the additions are lost: a thread is preempted between reading the counter and writing it back, and its write erases everything the others added meanwhile. With the mutex the total is exact. One detail of the emulator showed up here: v86 only delivers interrupts where a block of compiled code ends, so with a straight-line loop body the preemption always fell between iterations and nothing was lost. The demo puts a real loop between the read and the write.

## Signals

Ctrl+C in Terminal used to end the program at once. A program can now install a handler instead, the way Unix programs catch `SIGINT`. The terminal marks a signal pending on the task and wakes it if it was sleeping. The signal is delivered at the last moment before the kernel returns to ring 3, at the end of every interrupt or system call: the kernel copies the user's saved registers, including the stack pointer and EFLAGS, onto the user stack, and changes the frame so that `iret` lands in the handler with the address of that copy as its argument. The handler calls `sigreturn` with it when it is done, and the program continues exactly where it was, as `sigtest` checks by comparing its result with an uninterrupted run.

`sigreturn` trusts user memory as little as it can. The segment registers are kept from the current frame, so a forged copy cannot return to ring 0, and only the arithmetic flags come from the copy, so it cannot clear the interrupt flag or raise its I/O privilege. A read that would wait for input returns `EINTR` while a signal is pending, so the handler runs straight away.

## Shared memory

`shm_open(name, size)` maps a named region of up to 1 MiB, creating it the first time. Every process that opens the same name gets the same physical frames, at the same address: regions have fixed 1 MiB slots from `0x7000_0000`, so a pointer stored inside one means the same in every process. The pages carry a "shared" bit in a spare page table bit, and `fork` leaves those pages writable instead of turning them copy-on-write, since copying them would quietly break the sharing. The table of regions holds one reference to each frame, so a region lasts until reboot, like a file in `/dev/shm` that nobody removes. `shmtest` forks, and the child hands five messages to the parent through a region, with a sequence number in the first word saying whose turn it is.

## Faults

The `fault` program reads address `0x00100000`, where the kernel lives. That page is present but supervisor-only, so the CPU raises a page fault with error code 5 (present, user mode, read). The handler sees from the saved CS that the fault came from ring 3, writes a message to the program's pipe and ends the task. Its address space is freed when the task is reaped.

The message includes a backtrace with function names:

```
page fault at 0x4000002b (address 0x00100000): program stopped
  in fault::peek+0x3
  called from fault::read_header+0x17
  called from _start+0x58
```

User programs are built with frame pointers, so every frame starts with the caller's `EBP` and, above it, the return address. The kernel follows that chain up the user stack, checking each step is mapped, word aligned and moving upwards, and looks each address up in the `.symtab` section of the program's ELF file on disk (`kernel/src/symbols.rs`). Names are demangled from both of Rust's schemes, the legacy `_ZN...E` one and the newer v0 `_R...` one, for plain paths. Functions that the compiler inlined do not get a frame of their own, which is why `main` does not appear above: it was inlined into `_start`.

## The user runtime

`user/` is a separate crate built for the same i586 target and linked at 1 GiB. `user/src/lib.rs` provides the system call wrappers, `print!`/`println!` on top of `write`, a panic handler that exits with code 101, and the memory functions. LLVM reserves `EBX` and `ESI` and will not let inline assembly name them, so the wrapper loads those two from memory through `EDI` after pushing them. (A first version swapped them in with two `xchg` instructions; the register allocator could pick `EBX` for the other operand, which silently scrambled the arguments.)

## Questions to expect

- *Why does the kernel stay mapped in every process?* So a system call or interrupt can run kernel code without changing `CR3`. The missing user bit is what protects it.
- *What does the TSS do here?* It holds the kernel stack pointer the CPU switches to on entry from ring 3. Without it, the CPU would push the interrupt frame onto the user's stack.
- *Why map heap pages lazily?* Programs often reserve more than they use (a `Vec` that doubles its capacity). Mapping on first touch spends memory only on pages that are used, and the same fault path grows the stack.
- *Why save the FPU on every switch rather than lazily?* Lazy saving (set `CR0.TS`, save on the first `#NM` fault) is cheaper when few tasks use floating point. Saving always is 108 bytes per switch and much simpler to get right.
- *Why copy-on-write?* Most children call `exec` straight away, so copying the parent's memory would be wasted. Sharing until a write costs only page tables.
- *Why does `exec` keep the descriptors?* So the shell can set up a child's input and output with ordinary calls between `fork` and `exec`, and the program never needs to know where its output goes.
- *Why a futex rather than a kernel mutex?* The common case, a free lock, never enters the kernel. The kernel only provides sleeping and waking on an address, and the lock itself lives in user memory.
- *What stops a lost wake-up?* `futex_wait` compares the word with the expected value after interrupts are off and before sleeping. If the holder released in between, the value differs and the call returns at once.
- *Where is a signal delivered, and why there?* On the way back to user mode, with interrupts off. That is the one point where the kernel holds the complete user state in the interrupt frame and nothing of its own is in the middle of being done.
- *Why do backtraces need frame pointers?* Without them the stack holds return addresses but nothing that says where each frame starts; a debugger then needs unwind tables (DWARF CFI), which the kernel would have to parse.
- *Why the same address in every process?* So pointers inside the region stay valid everywhere. The cost is a fixed number of slots; mapping at any free address would need offsets instead of pointers.
- *How does the child know it is the child?* Its saved EAX was set to 0 before it was resumed; the parent's EAX gets the child's id.

## Sockets

`connect(host, port)` resolves the name with the kernel's DNS client,
opens a TCP connection and hands it back as a file descriptor. There is no
separate socket API: `read` returns what has arrived (0 once the server
has closed), `write` sends and waits for the acknowledgement, and `close`
sends FIN. Because a socket is just another `File`, a program's output
can go through pipes and redirects, and `fork` shares the connection the
way it shares any open file. The descriptor's `Drop` closes the
connection, so a program that crashes doesn't leave it open.

The user program `http` is built on it: `http -i example.com` prints the
headers and body, and `http example.com | wc` counts the page. In the
browser, v86's network adapter turns the connection into a `fetch`, so
the same CORS rules as Reader apply, and a site that refuses gives an
HTTP 502 from the adapter.

Question: why is a socket a file and not its own kind of handle? The
shell, pipes, `fork` and `exec` all work on descriptors already. Making
the connection one means none of them had to change.

## A 3D maze from ring 3

`maze` is the biggest user program that draws. It keeps a 400 by 300
pixel buffer in its own memory, casts one ray per column through a grid
of cells (the DDA walk Wolfenstein 3D used), and hands the frame to the
kernel with `win_draw`, which copies it into the window's canvas. The
maze is carved by a depth-first search from a seed taken from the clock.

There is no maths library in `no_std`, so there is no `sin` or `cos`.
The player only ever turns by a fixed 7.5 degrees, which needs just the
two constants cos 7.5 and sin 7.5 to rotate the direction and the camera
plane. Distances are measured to the camera plane rather than the eye,
which is what keeps straight walls from bowing out at the edges.

Walls are drawn in four flat shades by distance instead of a smooth fade,
to fit the rest of the desktop.
