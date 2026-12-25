# Measuring it

`bench` is a user program that times the kernel's basic operations from
ring 3. It repeats each one until it has run for a good part of a second,
because the only clock is the 100 Hz timer. In the browser the numbers
measure v86 as much as Ajanta, so they are for comparing with each other
and with earlier versions, not with real hardware.

| operation | before | after |
|---|---|---|
| system call (`getpid`) | 950 ns | 900 ns |
| page fault, first touch of a heap page | not timed | 7.3 µs |
| one byte there and back through two pipes | 10,000 µs | 40 µs |
| fork, exit and wait | 10,000 µs | 750 µs |

Both 10,000 µs results were the same number for a reason. A reader on an
empty pipe, and a parent in `wait`, slept for 10 ms and then looked again.
Any wait at all cost a whole polling interval, so a pipe round trip was
pinned at one timer period, however little work it was.

The fix is to sleep until the other side says something changed:

- A pipe keeps the id of a reader waiting for data and of a writer waiting
  for room. A write wakes the reader, a read wakes the writer, and closing
  either end wakes the other side so it sees the end of input or `EPIPE`.
- A task keeps the id of the task waiting in `wait` for it, and its exit
  or kill wakes that task.

The check and the sleep must not have a gap between them. If the reader
found the pipe empty, then the writer ran, wrote and tried to wake a reader
that hadn't gone to sleep yet, the wake would be lost. So both happen with
interrupts off: on one CPU nothing else can run in between, and the
switch to another task happens inside the sleep. The 10 ms timeout stays
as a backstop, but a wake normally comes first.

Questions to expect:

- *Why did the pipe test show exactly 10 ms?* Each round trip waited for
  the timer to wake the reader, which happens once per 10 ms period.
- *What is a lost wakeup?* A wake that arrives after the sleeper checked
  its condition but before it slept. It is avoided here by keeping
  interrupts off across the check and the sleep; with more than one CPU it
  would take a lock that the sleep releases, like a condition variable.
- *Why is a page fault eight times a system call?* Besides the trap, it
  takes a frame from the allocator, zeroes all 4 KiB of it and writes the
  page table entry, where `getpid` only reads one field.
