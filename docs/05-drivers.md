# 5. Drivers

Files: `kernel/src/drivers/`, `serial.rs`, `keyboard.rs`

| Device | How it is reached | Notes |
|---|---|---|
| Serial (16550 UART, COM1) | ports `0x3F8`-`0x3FF` | 115200 8N1. The kernel log goes here; the boot test and the web page read it. |
| PCI | ports `0xCF8`/`0xCFC` (configuration mechanism #1) | Scans 8 buses, follows multi-function devices, records vendor, class and BAR 0. `lspci` prints the result. |
| Display | Bochs VBE registers on ports `0x1CE`/`0x1CF`, framebuffer from the display controller's PCI BAR 0 | 800x600, 32 bits per pixel. The framebuffer is mapped uncached. |
| Disk | ATA PIO, primary channel master, ports `0x1F0`-`0x1F7` | IDENTIFY for the size, 28-bit LBA, `rep insw`/`rep outsw` per sector, cache flush after writes. Polls status instead of waiting for IRQ 14. |
| Clock | CMOS ports `0x70`/`0x71` | Waits out the update-in-progress flag and handles BCD and 12-hour modes. Converts to and from Unix seconds. |
| Keyboard | PS/2 port `0x60`, IRQ 1 | Scan code set 1, see 2. |
| Mouse | PS/2 aux port + VMware backdoor (port `0x5658`) | See below. |
| Network | NE2000 (RTL8029) on PCI, I/O ports from BAR 0 | Remote DMA in and out of the card's 16 KiB buffer, polled by a task. See 10. |

## Why the mouse uses two interfaces

A PS/2 mouse reports **relative** movement. In a browser the host pointer is **absolute**; relative deltas drift away from it as soon as the pointer leaves the canvas or the page scrolls. v86 implements the VMware "absolute pointer" backdoor: an `in eax, dx` on port `0x5658` with a magic value in `EAX` and a command in `ECX` returns a queue of packets with absolute x and y from 0 to 65535 and the button state. The driver enables it with command 41, then polls with commands 40 (queue length) and 39 (read packet).

The PS/2 aux port is still enabled, because that is how the emulator learns the guest wants mouse input at all. Its packets are drained and ignored.

The same backdoor carries the **clipboard**. Commands 6 and 7 read text the host has offered (the web page passes on whatever is pasted into it), four bytes per call; the compositor checks a few times a second and types the text into the focused window. Commands 8 and 9 send text the other way, which the page puts on the system clipboard; the shell's `copy <file>` uses it.

LLVM reserves `EBX` and `ESI` on x86, so the inline assembly swaps the value in and out of those registers around the instruction (`xchg`) instead of naming them as operands. The same trick is used for `rep movsb` in `memcpy` and `rep outsw` in the ATA driver.

## Why polling for the disk

The disk is a file in browser memory, so a PIO transfer finishes almost at once. Polling keeps the driver short and avoids a wait queue for IRQ 14. A real machine with spinning disks would want the interrupt, or DMA.

## Questions to expect

- *What is a BAR?* A Base Address Register in PCI config space that says where a device's memory or I/O ports are mapped.
- *Why is the framebuffer uncached?* Writes must reach the device, and caching it would only waste cache.
- *Why flush the disk cache after each write?* So data is in the disk image when the browser saves it, not in the drive's write cache.
