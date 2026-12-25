# 9. User programs and system calls

Files: `kernel/src/process.rs`, `kernel/src/syscall.rs`, `kernel/src/mm/paging.rs` (`AddressSpace`), `enter_user` in `arch/isr.asm`, `user/`

The desktop apps are kernel tasks. Programs in `/bin` are different: they are separate ELF files, run in **ring 3**, have **their own page directory**, and can only reach the kernel through `int 0x80`. Type `ls /bin` in the terminal, then `hello`, `motd`, `primes`, `fault` or `life`.

## Address spaces

Each process gets its own page directory:

- Entries for the kernel's ranges (identity-mapped RAM, task stacks, heap, framebuffer) are copied from the master directory **without the user bit**, so the kernel is mapped but ring 3 cannot touch it.
- The range from 1 GiB to 2 GiB is the process's own. Pages there are mapped with the user bit and freed when the process ends.
- The kernel's half can change after a process starts (the heap grows, new task stacks appear), so it is copied again every time the process's directory is loaded. When the kernel adds a page table while a process directory is active, it writes it into the active directory too.

The scheduler loads the next task's directory into `CR3` on every switch (or the master directory for kernel tasks) and points the TSS's `esp0` at the next task's kernel stack.

## Loading a program

`process::spawn(path)`:

1. reads the file from AjFS and checks the ELF header: 32-bit, x86, and every `PT_LOAD` segment and the entry point inside 1-2 GiB;
2. starts a kernel task with an output pipe;
3. that task creates the address space, maps zeroed pages for each segment, copies the file bytes in (through the new virtual addresses, since the directory is already active), maps a 64 KiB stack below `0x7FFF0000`, and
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

`life` uses the last three: a Game of Life that computes and draws every pixel in ring 3 and hands the frame to the kernel, which copies it into the window's canvas. The compositor treats it like any other window, and closes it if the program is stopped with Ctrl+C.

**Every pointer is checked**: the whole range must lie in 1-2 GiB. A range there that is not mapped page-faults inside the system call, which ends the program, never the kernel. Interrupts are turned back on at the start of each call so a long call (a file read, a sleep) does not stop the scheduler.

## Faults

The `fault` program reads address `0x00100000`, where the kernel lives. That page is present but supervisor-only, so the CPU raises a page fault with error code 5 (present, user mode, read). The handler sees from the saved CS that the fault came from ring 3, writes a message to the program's pipe and ends the task. Its address space is freed when the task is reaped.

## The user runtime

`user/` is a separate crate built for the same i586 target and linked at 1 GiB. `user/src/lib.rs` provides the system call wrappers, `print!`/`println!` on top of `write`, a panic handler that exits with code 101, and the memory functions. LLVM reserves `EBX` and `ESI` and will not let inline assembly name them, so the wrapper loads those two from memory through `EDI` after pushing them. (A first version swapped them in with two `xchg` instructions; the register allocator could pick `EBX` for the other operand, which silently scrambled the arguments.)

## Questions to expect

- *Why does the kernel stay mapped in every process?* So a system call or interrupt can run kernel code without changing `CR3`. The missing user bit is what protects it.
- *What does the TSS do here?* It holds the kernel stack pointer the CPU switches to on entry from ring 3. Without it, the CPU would push the interrupt frame onto the user's stack.
- *How would you add `fork`?* Copy the user half of the directory with every page marked read-only, and copy a page on the first write fault (copy-on-write).
