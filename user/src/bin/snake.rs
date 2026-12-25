//! Snake in its own window, drawn from ring 3 like life. Arrow keys or
//! WASD steer; on a phone, tap the side of the board you want the snake
//! to turn towards. The game waits for the first key or tap. Space
//! pauses and R starts again.
#![no_std]
#![no_main]
use user::{Event, Window};

const GW: usize = 30;
const GH: usize = 20;
const CELL: usize = 16;
const BAR: usize = 24;
const W: usize = GW * CELL;
const H: usize = GH * CELL + BAR;

const PAPER: u32 = 0xFBFAF6;
const GRID: u32 = 0xEEE9DD;
const INK: u32 = 0x1E1C19;
const BODY: u32 = 0x4D6B3C;
const FOOD: u32 = 0xC4441D;

static mut PIXELS: [u32; W * H] = [0; W * H];

/// Digits 0 to 9 as 3 by 5 bitmaps, one row per three bits.
const DIGITS: [u16; 10] = [0x7B6F, 0x2C97, 0x73E7, 0x73CF, 0x5BC9, 0x79CF, 0x79EF, 0x7249, 0x7BEF, 0x7BCF];

struct Game {
    body: [(i32, i32); GW * GH],
    len: usize,
    dir: (i32, i32),
    next: (i32, i32),
    food: (i32, i32),
    rng: u32,
    score: u32,
    best: u32,
    over: bool,
    paused: bool,
}

impl Game {
    fn new(rng: u32, best: u32) -> Game {
        let mut g = Game { body: [(0, 0); GW * GH], len: 3, dir: (1, 0), next: (1, 0), food: (0, 0), rng: rng | 1, score: 0, best, over: false, paused: true };
        for i in 0..3 {
            g.body[i] = (8 - i as i32, GH as i32 / 2);
        }
        g.place_food();
        g
    }

    fn rand(&mut self) -> u32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng
    }

    fn occupied(&self, p: (i32, i32)) -> bool {
        self.body[..self.len].contains(&p)
    }

    fn place_food(&mut self) {
        loop {
            let p = ((self.rand() % GW as u32) as i32, (self.rand() % GH as u32) as i32);
            if !self.occupied(p) {
                self.food = p;
                return;
            }
        }
    }

    /// Turning back onto itself is ignored, so a quick double turn
    /// cannot kill the snake.
    fn steer(&mut self, d: (i32, i32)) {
        if (d.0 + self.dir.0, d.1 + self.dir.1) != (0, 0) {
            self.next = d;
        }
    }

    fn tick(&mut self) {
        if self.over || self.paused {
            return;
        }
        self.dir = self.next;
        let head = self.body[0];
        let new = (head.0 + self.dir.0, head.1 + self.dir.1);
        let eats = new == self.food;
        // The tail moves away this step unless the snake grows.
        let tail = if eats { self.len } else { self.len - 1 };
        let off = new.0 < 0 || new.1 < 0 || new.0 >= GW as i32 || new.1 >= GH as i32;
        if off || self.body[..tail].contains(&new) {
            self.over = true;
            self.best = self.best.max(self.score);
            return;
        }
        if eats {
            self.len += 1;
            self.score += 1;
        }
        for i in (1..self.len).rev() {
            self.body[i] = self.body[i - 1];
        }
        self.body[0] = new;
        if eats && self.len < GW * GH {
            self.place_food();
        }
    }
}

fn fill(px: &mut [u32], x: usize, y: usize, w: usize, h: usize, c: u32) {
    for row in y..(y + h).min(H) {
        for col in x..(x + w).min(W) {
            px[row * W + col] = c;
        }
    }
}

fn number(px: &mut [u32], mut x: usize, y: usize, n: u32) {
    let s = alloc_free_digits(n);
    for &d in &s.0[..s.1] {
        let bits = DIGITS[d as usize];
        for r in 0..5 {
            for c in 0..3 {
                if bits >> (14 - (r * 3 + c)) & 1 != 0 {
                    fill(px, x + c * 3, y + r * 3, 3, 3, INK);
                }
            }
        }
        x += 12;
    }
}

/// The decimal digits of `n`, most significant first.
fn alloc_free_digits(mut n: u32) -> ([u8; 10], usize) {
    let mut d = [0u8; 10];
    let mut k = 0;
    loop {
        d[k] = (n % 10) as u8;
        k += 1;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    d[..k].reverse();
    (d, k)
}

fn draw(g: &Game, win: &Window) {
    let px = unsafe { &mut *core::ptr::addr_of_mut!(PIXELS) };
    fill(px, 0, 0, W, BAR, GRID);
    number(px, 8, 5, g.score);
    number(px, W - 8 - 12 * alloc_free_digits(g.best).1, 5, g.best);
    for y in 0..GH {
        for x in 0..GW {
            let c = if (x + y) % 2 == 0 { PAPER } else { 0xF5F2EA };
            fill(px, x * CELL, BAR + y * CELL, CELL, CELL, c);
        }
    }
    let (fx, fy) = (g.food.0 as usize, g.food.1 as usize);
    fill(px, fx * CELL + 3, BAR + fy * CELL + 3, CELL - 6, CELL - 6, FOOD);
    for (i, &(x, y)) in g.body[..g.len].iter().enumerate() {
        let c = if i == 0 { INK } else { BODY };
        fill(px, x as usize * CELL + 1, BAR + y as usize * CELL + 1, CELL - 2, CELL - 2, c);
    }
    if g.over || g.paused {
        // A bar across the middle; the game says nothing else.
        fill(px, 0, BAR + GH * CELL / 2 - 2, W, 4, if g.over { FOOD } else { INK });
    }
    win.draw(px);
}

fn main() -> i32 {
    let Some(win) = Window::open("Snake", W as u32, H as u32) else { return 1 };
    let mut g = Game::new(user::uptime_ms().wrapping_mul(2654435761), 0);
    let mut last = user::uptime_ms();
    loop {
        while let Some(ev) = win.event() {
            match ev {
                Event::Close => return 0,
                // Any key or tap starts a game that is waiting.
                Event::Key(k) if g.paused && !g.over && k != 32 => {
                    g.paused = false;
                    let d = match k { 0x100 | 119 => (0, -1), 0x101 | 115 => (0, 1), 0x103 | 100 => (1, 0), _ => (0, 0) };
                    if d != (0, 0) {
                        g.steer(d);
                    }
                }
                Event::Down { .. } if g.paused && !g.over => g.paused = false,
                Event::Key(0x100) | Event::Key(119) => g.steer((0, -1)),
                Event::Key(0x101) | Event::Key(115) => g.steer((0, 1)),
                Event::Key(0x102) | Event::Key(97) => g.steer((-1, 0)),
                Event::Key(0x103) | Event::Key(100) => g.steer((1, 0)),
                Event::Key(32) => g.paused = !g.paused && !g.over,
                Event::Key(114) => g = Game::new(g.rng, g.best),
                Event::Down { x, y, .. } => {
                    if g.over {
                        g = Game::new(g.rng, g.best);
                        continue;
                    }
                    // Turn towards the tap, along whichever axis it is
                    // further from the head.
                    let (hx, hy) = g.body[0];
                    let dx = x - (hx * CELL as i32 + CELL as i32 / 2);
                    let dy = y - BAR as i32 - (hy * CELL as i32 + CELL as i32 / 2);
                    let d = if g.dir.0 != 0 { (0, dy.signum()) } else { (dx.signum(), 0) };
                    if d != (0, 0) {
                        g.steer(d);
                    }
                }
                _ => {}
            }
        }
        let now = user::uptime_ms();
        // A little faster as the snake grows.
        let period = 140u32.saturating_sub(g.score * 3).max(60);
        if now.wrapping_sub(last) >= period {
            last = now;
            g.tick();
            draw(&g, &win);
        }

        user::sleep(10);
    }
}
user::entry!(main);
