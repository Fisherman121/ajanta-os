# 7. The window system

Files: `kernel/src/gui/`, `kernel/src/apps/`

## Pieces

- **Canvas**: a `Vec<u32>` of pixels with clipped `fill`, `rect`, `blit`, text and pixel-art drawing. Text uses the 8x16 font the bootloader copied out of the VGA BIOS.
- **Window manager** (`wm.rs`): the list of windows in stacking order. Each window has a position, a title, an owner task, an event queue and a canvas behind an `Arc<IrqLock<Canvas>>` shared by the app and the compositor.
- **Compositor** (`compositor.rs`): one task that owns the screen. It reads input, routes it, moves windows and repaints.
- **Apps**: each app is a task that creates a `Win`, draws into it and loops on `win.wait()` for events.

## Input routing

- Keys go to the focused window (the topmost one that is not minimised). Alt+Tab sends it to the back.
- A press on a title bar starts a drag; on the close box it sends `Close`; inside a window it raises the window, sends `Down` with window-relative coordinates and **captures** the pointer, so the drag and release go to the same window even if the pointer leaves it.
- Presses on the desktop open apps. On the taskbar, a press on the focused window's tab minimises it and a press on any other tab brings that window back; the Ajanta button opens the start menu.

Queuing an event wakes the owner task, so an idle app costs nothing until something happens.

## Repainting

The compositor keeps a full off-screen frame (the scene). It rebuilds the scene only when something is dirty: an app drew, a window moved or closed, or the clock minute changed. Then it copies the scene to the framebuffer in one `memcpy`.

The pointer is **not** part of the scene. It is drawn straight onto the framebuffer, and when it moves, only the 16 rows it covered are copied back from the scene. So moving the mouse costs about 50 KB of copying instead of 1.9 MB.

The desktop picture (paper, dot grid, icons, labels) is drawn once at start and blitted as the first layer of every frame.

## Robustness

If an app's task dies (it exits, crashes or is killed from Monitor or the terminal), its `Win` is dropped or the compositor's reap step notices that the owner no longer exists, and the window disappears. The rest of the desktop keeps running.

## Look

One fixed nine-colour palette (in `gui/mod.rs`): paper, a darker paper for the dot grid and shadows, white, light and mid gray, ink, and one vermilion accent. Active title bars are ink with white text and a vermilion close box. Shadows are solid, offset by three pixels; there is no transparency, gradient or rounding anywhere. Icons are 16x16 pixel art written as text in `icons.rs` and drawn at 2x.

## The apps

| App | What it shows off |
|---|---|
| Terminal | Shell with ~30 commands, pipes, redirection, history and Tab completion; runs ring 3 programs from `/bin` (`apps/shell.rs`, `apps/sysinfo.rs`) |
| Files | Directory listing, create, delete, open in the editor |
| Editor | Cursor movement, line numbers, Ctrl+S save to AjFS, unsaved-changes guard, Ctrl+F find (search as you type, matches marked), Ctrl+Z undo (a run of typed letters is one step, 64 steps kept), colours for BASIC, Rust and Markdown (one line at a time, in `apps/highlight.rs`), Run for `.bas` files |
| Reader | A small web browser: HTTP over Ajanta's TCP, an HTML-to-text pass (blocks, headings, links, entities, UTF-8 mapped to the VGA font), word wrap, clickable links, history |
| Paint | Mouse or touch strokes (Bresenham lines), eight colours, a scanline flood fill, opens PNG and JPEG, saves PNG with its own DEFLATE encoder (or PPM for a `.ppm` name) |
| Monitor | CPU graph from idle ticks, memory, heap and disk use, per-task CPU, end task |
| Mines | 9x9 game, first click always safe, flag mode for touch screens |
| About | CPU vendor from CPUID, memory, uptime |

## Questions to expect

- *Why one compositor task instead of apps drawing to the screen?* Only one place decides stacking and clipping, and a misbehaving app cannot draw over another window.
- *What is the cost of full-frame recomposition?* About 0.5 M pixel writes per frame; fine at the rate apps change. Dirty rectangles would be the next optimisation.

**Photos** shows the PNG, JPEG and PPM files in a folder one at a time; the decoders are described in 11.
