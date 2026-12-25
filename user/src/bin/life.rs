//! Conway's Game of Life in its own window, drawn entirely from ring 3
//! through three window system calls. Click or drag to add cells, Space
//! pauses, R reseeds, C clears.
#![no_std]
#![no_main]
use user::{println, Event, Window};

const CW: usize = 96;
const CH: usize = 64;
const CELL: usize = 5;
const W: usize = CW * CELL;
const H: usize = CH * CELL;

const PAPER: u32 = 0xFBFAF6;
const INK: u32 = 0x1E1C19;
const GRID: u32 = 0xEEE9DD;
const NEW: u32 = 0xC4441D;

static mut PIXELS: [u32; W * H] = [0; W * H];
static mut CELLS: [[u8; CW]; CH] = [[0; CW]; CH];
static mut NEXT: [[u8; CW]; CH] = [[0; CW]; CH];

fn seed(s: &mut u32) {
    for row in unsafe { (*core::ptr::addr_of_mut!(CELLS)).iter_mut() } {
        for c in row.iter_mut() {
            *s ^= *s << 13; *s ^= *s >> 17; *s ^= *s << 5;
            *c = (*s % 5 == 0) as u8 * 2;
        }
    }
}

fn step() -> u32 {
    let cells = unsafe { &mut *core::ptr::addr_of_mut!(CELLS) };
    let next = unsafe { &mut *core::ptr::addr_of_mut!(NEXT) };
    let mut alive = 0;
    for y in 0..CH {
        for x in 0..CW {
            let mut n = 0;
            for dy in [CH - 1, 0, 1] {
                for dx in [CW - 1, 0, 1] {
                    if (dx, dy) != (0, 0) && cells[(y + dy) % CH][(x + dx) % CW] != 0 { n += 1 }
                }
            }
            let was = cells[y][x] != 0;
            next[y][x] = match (was, n) { (true, 2) | (true, 3) => 1, (false, 3) => 2, _ => 0 };
            alive += (next[y][x] != 0) as u32;
        }
    }
    *cells = *next;
    alive
}

fn render(win: &Window) {
    let px = unsafe { &mut *core::ptr::addr_of_mut!(PIXELS) };
    let cells = unsafe { &*core::ptr::addr_of!(CELLS) };
    for y in 0..H {
        for x in 0..W {
            let c = cells[y / CELL][x / CELL];
            px[y * W + x] = if x % CELL == 0 || y % CELL == 0 { if c != 0 { INK } else { GRID } }
                else if c == 2 { NEW } else if c == 1 { INK } else { PAPER };
        }
    }
    win.draw(px);
}

fn main() -> i32 {
    let Some(win) = Window::open("Life (user mode)", W as u32, H as u32) else {
        println!("life: could not open a window");
        return 1;
    };
    println!("life: running in its own window. Space pauses, R reseeds, C clears.");
    let mut s = user::uptime_ms() | 1;
    seed(&mut s);
    let (mut paused, mut gens) = (false, 0u32);
    let mut paint = |x: i32, y: i32| {
        let (cx, cy) = (x as usize / CELL, y as usize / CELL);
        if cx < CW && cy < CH { unsafe { (*core::ptr::addr_of_mut!(CELLS))[cy][cx] = 2 } }
    };
    loop {
        while let Some(ev) = win.event() {
            match ev {
                Event::Close => { println!("life: {} generations", gens); return 0 }
                Event::Key(32) => paused = !paused,
                Event::Key(114) => seed(&mut s),
                Event::Key(99) => unsafe { *core::ptr::addr_of_mut!(CELLS) = [[0; CW]; CH] },
                Event::Down { x, y, .. } | Event::Drag { x, y } => paint(x, y),
                _ => {}
            }
        }
        if !paused { step(); gens += 1; }
        render(&win);
        user::sleep(80);
    }
}
user::entry!(main);
