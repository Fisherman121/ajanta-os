# Ajanta

A small 32-bit operating system for x86, written from scratch in Rust and
assembly. It boots inside a web page through the v86 emulator, so anyone can
try it from a link, on a computer or a phone.

![Terminal running a pipeline](docs/images/term.png)

## What is in it

- **Bootloader** in assembly: a two-stage MBR loader that reads the kernel with BIOS disk calls, saves the memory map and the VGA ROM font, enables A20 and enters protected mode.
- **Kernel** in Rust (`no_std`, no third-party crates): GDT, IDT and interrupt dispatch, PIC and PIT, a physical frame allocator, paging with a null guard page, a kernel heap, and preemptive round-robin multitasking with the context switch in assembly.
- **Drivers**: PCI enumeration, Bochs VBE framebuffer, ATA PIO disk, NE2000 network card, CMOS clock, PS/2 keyboard, mouse through the VMware absolute pointer, serial port.
- **Networking**: an NE2000 driver and its own TCP/IP stack (ARP, IPv4, ICMP, UDP, DHCP, DNS, TCP). `wget` downloads real files through the browser.
- **AjFS**, its own file system with inodes, bitmaps, and indirect and double indirect blocks, and a write-ahead journal, so a reset in the middle of a write leaves all of it or none (`fsck --crash-test` resets mid-write to show the replay). Files saved in the browser survive a reload, `/proc` shows the kernel's state as files, and `fsck` checks the bitmaps against the tree.
- **User mode**: programs in `/bin` run in ring 3 with their own page directory and talk to the kernel through `int 0x80` system calls. One of them tries to read kernel memory and gets stopped while the OS keeps running. Programs get a heap whose pages are mapped on first touch, read typed input and pipelines, and can use floating point, since the FPU state is saved on every task switch (`calc` is an interactive calculator, and `basic` runs BASIC programs written in Editor). `fork` shares memory copy-on-write, threads share an address space and lock with futexes, processes can share named memory, programs can catch Ctrl+C with a signal handler, a TCP connection is a file descriptor (`http` is a ring 3 HTTP client), `mmap` maps a file and reads each page from disk on first touch, `top` builds its process list from `/proc`, `maze` is a first-person raycaster drawn from user mode, and `sh` is a shell in ring 3 that runs programs with fork, exec and wait and connects them with pipes and file descriptors.
- **A window system**: a compositor task, draggable windows, minimising, Alt+Tab, a taskbar with a clock, a start menu, and nine apps: Terminal (a shell with about 30 commands, pipes, redirection and Tab completion), Files, Editor (colours BASIC, Rust and Markdown, with find, undo and Run for BASIC), Reader (a small web browser that shows pictures), Paint (with a flood fill), Photos, Monitor, Mines and About.
- **Pictures**: its own PNG decoder and encoder (with a DEFLATE decompressor and compressor, so Paint saves PNG) and baseline JPEG decoder (Huffman decoding, fixed-point inverse DCT), checked in CI against reference pixels.

| | |
|---|---|
| ![Desktop](docs/images/desktop.png) | ![Monitor and Mines](docs/images/monitor.png) |
| ![Editor](docs/images/editor.png) | ![About](docs/images/about.png) |
| ![Reader showing a Wikipedia article](docs/images/reader.png) | ![Four threads with and without a lock](docs/images/threads.png) |
| ![top and the maze, both in user mode](docs/images/maze.png) | |

The Reader screenshot shows the Wikipedia article on the Ajanta Caves, whose
photo keeps the license given on Wikipedia.

About 13,600 lines of Rust and 360 lines of assembly. The only code that is not
part of Ajanta is the emulator that hosts it in the page (v86, vendored in
`web/vendor/v86` with its license) and Rust's own `core` and `alloc`.

`bench` times the basics from ring 3 in the browser: a system call takes about 0.9 µs, a page fault 7 µs, a pipe round trip between two processes 40 µs, and fork, exit and wait 0.75 ms ([how the pipe went from 10 ms to 40 µs](docs/13-measuring.md)).

## Design notes

[docs/](docs/README.md) explains every part: how it works, why it is built that
way, and the questions you would expect about it. The same notes are on the
OS's disk under `/docs`.

## Build and run

Needs Rust (stable), the `i586-unknown-linux-gnu` target, nasm and Node.js 22.

```sh
rustup target add i586-unknown-linux-gnu
./build.sh                         # writes build/ajanta.img and web/ajanta.img.gz
node test/boot.mjs                 # boots it headless and waits for the desktop
python3 -m http.server -d web      # then open http://localhost:8000
```

`test/boot.mjs` can also click, type and take screenshots, for example:

```sh
node test/boot.mjs --until "ACTIONS DONE" --do "click:55,40;;type:ps\n" --shot out.png
```

## Layout

```
boot/boot.asm          bootloader (MBR + stage 2)
kernel/src/arch/       GDT, IDT, PIC, interrupt stubs and context switch (isr.asm)
kernel/src/mm/         frames, paging, heap
kernel/src/task.rs     scheduler
kernel/src/drivers/    PCI, display, ATA, RTC, mouse
kernel/src/fs/         AjFS
kernel/src/gui/        canvas, window manager, compositor, desktop, boot screen
kernel/src/apps/       shell and the desktop apps
kernel/src/net/        NE2000 driver and the TCP/IP stack
kernel/src/image/      PNG, DEFLATE and JPEG decoders
kernel/src/process.rs  ELF loading, fork, exec, wait; syscall.rs and fd.rs beside it
user/                  the user-mode runtime and the programs in /bin
tools/mkimage/         host tool: flattens the kernel, writes AjFS, builds the disk
tools/imgcheck/        host tool: checks the image decoders against test/images
web/                   the page that boots it in v86
test/boot.mjs          headless boot test used by CI
```

## License

MIT, see [LICENSE](LICENSE). v86 and the BIOS images keep their own licenses.
