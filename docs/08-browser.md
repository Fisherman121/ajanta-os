# 8. Running in the browser

Files: `web/`, `test/boot.mjs`, `.github/workflows/ci.yml`

## The emulator

[v86](https://github.com/copy/v86) emulates a 32-bit PC in WebAssembly: CPU, PIC, PIT, CMOS, PS/2, an IDE disk, a VGA card with Bochs VBE extensions, PCI and a serial port. Ajanta runs on it exactly as it would on that hardware; there is no special interface between the page and the OS except two bytes in the MBR (below). The emulator and its BIOS images are vendored, unmodified, in `web/vendor/v86` with their licenses.

## Loading

1. The page fetches `ajanta.img.gz`. The 16 MiB image is mostly empty and compresses to about 130 KB; `DecompressionStream` inflates it.
2. It writes the visitor's UTC offset into the MBR at `0x1B8`. The CMOS clock in v86 runs on UTC, and the kernel reads this value to show local time.
3. It starts v86 with the image as the primary IDE disk.

## Keeping files

v86 writes disk sectors straight into the `ArrayBuffer` it was given. After each write (the `ide-write-end` event) the page waits 1.5 seconds and stores the file system region (everything from LBA 2048) in IndexedDB. On the next visit it restores that region into a fresh image. The bootloader and kernel always come from the fresh image. The saved region is used only if it was saved from the same release: the page keeps an FNV-1a hash of the file system as shipped next to it, and when a new release changes that hash it boots the new disk and says so. Restoring an old disk under a new kernel would hide the programs and files the release added, and could hand the kernel an older disk format.

## Phones

The screen scales to the page width. Touches arrive at the OS as absolute pointer events through the VMware backdoor (see 5), so tapping works like clicking. A hidden `textarea` with v86's `phone_keyboard` class opens the on-screen keyboard; v86 turns its input into key presses.

## Testing without a browser

`test/boot.mjs` runs the same v86 build under Node.js. It watches the serial log, presses Enter at the login screen, waits for `AJANTA READY`, and can script clicks, typing and key codes (`--do`), save a PNG of the framebuffer (`--shot`) and check that text reached the disk image (`--disk-has`). CI builds the image and runs two of these checks on every push.
