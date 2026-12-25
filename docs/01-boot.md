# 1. Booting

Files: `boot/boot.asm`, `kernel/src/arch/entry.asm`, `kernel/linker.ld`, `tools/mkimage/`

## What happens

1. The BIOS loads sector 0 of the disk (the MBR, 512 bytes) to `0x7C00` and jumps to it in 16-bit real mode.
2. The MBR is too small for everything, so it loads three more sectors (stage 2) to `0x7E00` with `INT 13h, AH=42h` (extended read, LBA addressing) and jumps there.
3. Stage 2 does everything that still needs the BIOS, because the BIOS is gone once we leave real mode:
   - loads the kernel image from LBA 4 to `0x10000`, 64 sectors per call;
   - asks for the memory map with `INT 15h, EAX=E820h` and stores the entries at `0x5000`;
   - asks the VGA BIOS for its 8x16 font (`INT 10h, AX=1130h`) and copies it to `0x6000`. This is the font the whole desktop uses.
4. It enables the A20 line (port `0x92`), loads a three-entry GDT (null, code, data, all flat 4 GiB), sets `CR0.PE` and far-jumps into 32-bit code.
5. In protected mode it copies the kernel from `0x10000` to `0x100000` (1 MiB) and jumps there with `EBX` pointing at a small boot info block at `0x4F00`.
6. `_start` in `entry.asm` sets up a 64 KiB stack, clears `.bss`, runs `fninit` and calls `kmain`.

## Why it is built this way

- **Why load to 0x10000 and copy?** Real mode can only address the first 1 MiB, but the kernel is linked at 1 MiB. Loading low and copying after the switch avoids "unreal mode" tricks.
- **Why a flat binary?** The bootloader has no room for an ELF parser. `tools/mkimage` reads the ELF on the host, lays the `PT_LOAD` segments out from `0x100000`, and patches the sector count into the MBR at offset `0x1B4`.
- **Why i586 and not x86_64?** The emulator that runs well in a phone browser (v86) only emulates 32-bit x86. Stable Rust has no bare-metal i586 target, so the kernel is built for `i586-unknown-linux-gnu` as `no_std`, linked by `rust-lld` with its own linker script. i586 means no SSE, which keeps the task switch small (see 4).
- **Two symbols the precompiled `core` and `alloc` expect** (`rust_eh_personality`, `_Unwind_Resume`) are stubbed in `libc.rs`. They are never called because the kernel is built with `panic = "abort"`.

## Disk layout

| LBA | Contents |
|---|---|
| 0 | MBR (offset `0x1B4`: kernel sector count, `0x1B8`: UTC offset written by the web page) |
| 1-3 | stage 2 |
| 4.. | kernel image |
| 2048.. | AjFS file system (see 6) |

## Questions to expect

- *What does the CPU look like when the BIOS hands over?* Real mode, CS:IP = 0:7C00, DL = boot drive, interrupts on, no guarantees about other registers.
- *Why do you need A20?* For 8086 compatibility the 21st address line can be held low, which wraps addresses above 1 MiB. It has to be enabled before touching the kernel's load address.
- *What would break if the kernel grew past ~570 KiB?* It is staged below 640 KiB (`0x10000` to `0x9F000`). `mkimage` refuses to build an image that does not fit.
