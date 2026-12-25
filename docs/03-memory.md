# 3. Memory

Files: `kernel/src/mm/frame.rs`, `mm/paging.rs`, `mm/heap.rs`

## Physical frames

A bitmap with one bit per 4 KiB frame covers up to 256 MiB. At boot every bit is "used"; then each usable (`type 1`) E820 region above the end of the kernel image is cleared. `alloc` scans from a hint (the last frame handed out), so it rarely rescans the start. `free` panics on a double free.

## Paging

Paging is two-level 32-bit x86 paging with PSE (4 MiB pages) turned on in `CR4`.

- **All RAM is identity mapped**, so the kernel can reach any physical frame at the same address. Page tables are just frames, written through their physical address.
- **The first 4 MiB use a real page table with page 0 left out.** A null pointer dereference therefore page-faults instead of silently reading the real-mode interrupt table.
- **Above that, 4 MiB pages.** 16 directory entries map 64 MiB without allocating any page tables.
- **The framebuffer** at `0xE0000000` is mapped with 4 MiB pages and caching disabled.
- **`CR0.WP` is set**, so even the kernel cannot write to read-only pages.

Two virtual regions use 4 KiB pages mapped on demand through `paging::map`:

| Region | Use |
|---|---|
| `0xC0000000` | task stacks: 64 KiB slots, the lowest page of each left unmapped as a guard |
| `0xD0000000` | kernel heap, grows as needed up to 240 MiB |

## Heap

`#[global_allocator]` is a first-fit allocator over a singly linked free list **kept sorted by address**:

- A free block stores its size and the next pointer inside itself, so the list costs no extra memory.
- `alloc` walks the list for a block that fits the size after aligning the start. The space before the aligned start and after the end goes back on the list if it is big enough to hold a header; otherwise it is handed out with the allocation.
- `dealloc` inserts the block in address order and merges it with the block before and after if they touch. Sorting is what makes merging O(1) once the position is found.
- When nothing fits, the heap maps fresh frames at its end and adds them as a free block.

Because `GlobalAlloc::dealloc` receives the `Layout`, blocks need no header to remember their size.

## Questions to expect

- *Why identity-map everything instead of a higher-half kernel?* Simpler page-table management and the bootloader can jump straight to the linked address. A higher-half kernel matters once user processes need the low addresses; here apps are kernel tasks.
- *What happens on a stack overflow?* The task runs into its guard page and page-faults. See 4 for what the fault handler does.
- *How would you find a leak?* `mem` in the terminal and the Monitor app show bytes in use and bytes mapped.
- *Fragmentation?* First fit with merging keeps it low for this workload; a size-class allocator would be the next step for many small allocations.

## Mapping files

`mmap(path)` gives a program a file as memory without reading it. The
kernel only records the range (from `0x6000_0000` up) and the path in the
address space. The first touch of a page there faults; the handler sees
the address is in a mapped file, reads just the disk blocks behind that
page (`fs::read_range`), copies them into a fresh frame and maps it. Pages
nobody touches are never read.

The `mmap` program shows it on one of the docs: after reading the first
line, `/proc/self/status` says one page was read in, and only after it
counts every line have all of them been. The mapping is private, so a
write changes the process's copy and not the file, and `fork` copies the
list of mappings so a child can fault in pages the parent never touched.

The fault handler turns interrupts on before the disk read, since a read
can take a while and the timer should keep preempting. Only faults from
ring 3 go this way, never kernel code.

Question: why read on fault and not at `mmap`? A program that maps a
large file to look at a small part of it pays only for that part, and
the mapping costs nothing until it is used. The price is a fault, and a
disk read, the first time each page is touched.
