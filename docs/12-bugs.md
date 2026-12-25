# Bugs worth telling

Interviewers often ask for the hardest bug in a project. These are the ones
from building Ajanta that taught something, each with how it showed up, what
the cause was and how it was fixed.

## The system call that scrambled its own arguments

**Symptom.** User programs worked until the compiler was given a little more
to do around a system call. Then `write` printed garbage or nothing, and
`read_file` opened the wrong file.

**Cause.** LLVM reserves `EBX` and `ESI` on 32-bit x86 and refuses to let
inline assembly name them, but Ajanta's system calls pass arguments in them.
The first wrapper swapped the values in with `xchg reg, ebx`. The register
allocator was free to pick `EBX` itself for `reg`, which made the swap a no-op
on one argument and moved another into the wrong place.

**Fix.** The wrapper now pushes both registers, loads them from memory through
`EDI`, makes the call and pops them back, so no operand can alias them
(`user/src/lib.rs`). Lesson: an inline-assembly trick that depends on which
register the compiler picks is a bug waiting for a different optimisation.

## A data race the emulator would not show

**Symptom.** The `threads` demo adds to a shared counter from four threads
without a lock, to show lost updates. It lost none: four million additions,
four million on the counter, run after run.

**Cause.** The loop body was straight-line code, and v86 compiles each such
block to WebAssembly and only checks for interrupts where a block ends. The
timer could only preempt a thread at the top of the loop, never between its
read of the counter and its write, so the race could not happen. A real CPU
takes the interrupt between any two instructions.

**Fix.** The demo puts a real loop, with a branch, between the read and the
write. Now about three quarters of the additions are lost without the lock
and none with it. Lesson: a test that passes on an emulator has only shown
that it passes on that emulator's timing.

## Fake links in Wikipedia articles

**Symptom.** In Reader, Wikipedia articles showed links called things like
`[[File:Codex icon map...` and Tab landed on them.

**Cause.** Wikipedia's HTML stores JSON in `data-mw` attributes, and the JSON
contains `>`. The tag scanner ended a tag at the first `>`, so the rest of the
attribute became page text, including what looked like links.

**Fix.** The scanner tracks quotes and only ends a tag at a `>` outside them
(`kernel/src/apps/html.rs`). Lesson: real-world input breaks the shortcut a
parser gets away with on hand-written test pages.

## A fix that was live and still not there

**Symptom.** After the Reader fixes were deployed, the live page still showed
the old bugs.

**Cause.** GitHub Pages lets browsers cache files for ten minutes, and the
page fetched the disk image and its script under fixed names, so browsers
kept running the previous build.

**Fix.** The deploy workflow stamps the script's address with the commit, and
the page fetches the disk image with `cache: "no-cache"`, which revalidates it
on every visit. Lesson: "deployed" and "what the user runs" are different
things, and the check that matters is the second.

## Questions to expect

- *How would you track down a bug like the system call one?* The arguments
  were right in some builds and wrong in others, which points at code
  generation rather than logic, so the next step is the wrapper's
  disassembly, where an `xchg` with the same register on both sides gives it
  away.
- *How would you have caught the race on real hardware?* With a stress test
  that runs many times, which is what the demo is, and by reasoning about
  where preemption can land rather than trusting a run that passes.
