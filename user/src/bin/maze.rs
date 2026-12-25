//! A first-person maze in its own window, drawn from ring 3. It casts one
//! ray per screen column through a grid (the DDA method that Wolfenstein
//! 3D made famous) and draws each wall slice in a flat shade picked by
//! distance. The maze is carved fresh each round by a depth-first search.
//!
//! Arrow keys or WASD turn and walk; on a phone, tap the left or right
//! third to turn, the middle to walk on and the bottom strip to step back.
//! The red wall is the way out. M shows the map.
#![no_std]
#![no_main]
use user::{println, Event, Window};

const N: usize = 15; // cells across, odd so walls sit on even rows
const W: usize = 400;
const H: usize = 300;

const SKY: u32 = 0xEEE9DD;
const FLOOR: u32 = 0xD9D2C3;
const INK: u32 = 0x1E1C19;
const EXIT: u32 = 0xC4441D;
/// Wall shades, near to far, for the two sides a ray can hit. Flat steps
/// rather than a smooth fade, to match the rest of the desktop.
const WALL_X: [u32; 4] = [0x6B6458, 0x7C756A, 0x8E887D, 0xA19B91];
const WALL_Y: [u32; 4] = [0x524C42, 0x645E54, 0x777166, 0x8A847A];

static mut PIXELS: [u32; W * H] = [0; W * H];

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }
}

/// 1 is wall, 0 is open, 2 is the exit.
fn carve(rng: &mut Rng) -> [[u8; N]; N] {
    let mut g = [[1u8; N]; N];
    let mut stack = [(1usize, 1usize); N * N];
    let mut top = 1;
    g[1][1] = 0;
    while top > 0 {
        let (x, y) = stack[top - 1];
        let mut options = [(0i32, 0i32); 4];
        let mut k = 0;
        for (dx, dy) in [(2, 0), (-2, 0), (0, 2), (0, -2)] {
            let (nx, ny) = (x as i32 + dx, y as i32 + dy);
            if nx > 0 && ny > 0 && (nx as usize) < N - 1 && (ny as usize) < N - 1 && g[ny as usize][nx as usize] == 1 {
                options[k] = (dx, dy);
                k += 1;
            }
        }
        if k == 0 {
            top -= 1;
            continue;
        }
        let (dx, dy) = options[rng.next() as usize % k];
        let (nx, ny) = ((x as i32 + dx) as usize, (y as i32 + dy) as usize);
        g[(y as i32 + dy / 2) as usize][(x as i32 + dx / 2) as usize] = 0;
        g[ny][nx] = 0;
        stack[top] = (nx, ny);
        top += 1;
    }
    g[N - 2][N - 1] = 2; // a door in the outer wall, far corner
    g
}

struct Player {
    x: f32,
    y: f32,
    dx: f32,
    dy: f32,
    /// The camera plane, at right angles to the direction; its length sets
    /// the field of view (0.66 gives about 66 degrees).
    px: f32,
    py: f32,
}

impl Player {
    fn turn(&mut self, left: bool) {
        // 7.5 degrees per step. no_std has no sin or cos, and a fixed step
        // only needs the two constants.
        let (c, s) = (0.991_444_9f32, if left { -0.130_526_2f32 } else { 0.130_526_2 });
        let (dx, px) = (self.dx, self.px);
        self.dx = dx * c - self.dy * s;
        self.dy = dx * s + self.dy * c;
        self.px = px * c - self.py * s;
        self.py = px * s + self.py * c;
    }

    /// Walks if the cell ahead is open. Returns true on reaching the exit.
    fn walk(&mut self, g: &[[u8; N]; N], dir: f32) -> bool {
        let step = 0.25 * dir;
        let (nx, ny) = (self.x + self.dx * step, self.y + self.dy * step);
        let cell = |x: f32, y: f32| g.get(y as usize).and_then(|r| r.get(x as usize)).copied().unwrap_or(1);
        if cell(nx, ny) == 2 {
            return true;
        }
        // Slide along walls: try each axis on its own.
        if cell(nx, self.y) == 0 {
            self.x = nx;
        }
        if cell(self.x, ny) == 0 {
            self.y = ny;
        }
        false
    }
}

fn render(px: &mut [u32], g: &[[u8; N]; N], p: &Player, map: bool) {
    for y in 0..H {
        let c = if y < H / 2 { SKY } else { FLOOR };
        px[y * W..(y + 1) * W].fill(c);
    }
    for col in 0..W {
        let cam = 2.0 * col as f32 / W as f32 - 1.0;
        let (rx, ry) = (p.dx + p.px * cam, p.dy + p.py * cam);
        let (mut mx, mut my) = (p.x as i32, p.y as i32);
        let ddx = if rx == 0.0 { 1e30 } else { (1.0 / rx).abs() };
        let ddy = if ry == 0.0 { 1e30 } else { (1.0 / ry).abs() };
        let (sx, mut side_x) = if rx < 0.0 { (-1, (p.x - mx as f32) * ddx) } else { (1, (mx as f32 + 1.0 - p.x) * ddx) };
        let (sy, mut side_y) = if ry < 0.0 { (-1, (p.y - my as f32) * ddy) } else { (1, (my as f32 + 1.0 - p.y) * ddy) };
        let mut hit_y = false;
        let mut cell = 1;
        for _ in 0..64 {
            if side_x < side_y {
                side_x += ddx;
                mx += sx;
                hit_y = false;
            } else {
                side_y += ddy;
                my += sy;
                hit_y = true;
            }
            cell = g.get(my as usize).and_then(|r| r.get(mx as usize)).copied().unwrap_or(1);
            if cell != 0 {
                break;
            }
        }
        // Distance to the camera plane, not to the eye, so walls don't bow.
        let dist = if hit_y { side_y - ddy } else { side_x - ddx }.max(0.05);
        let tall = ((H as f32 / dist) as i32).min(H as i32);
        let top = (H as i32 - tall) / 2;
        let band = ((dist / 2.5) as usize).min(3);
        let colour = if cell == 2 { EXIT } else if hit_y { WALL_Y[band] } else { WALL_X[band] };
        for y in top..top + tall {
            px[y as usize * W + col] = colour;
        }
        // A dark line where one block meets the next helps the eye.
        if top > 0 {
            px[top as usize * W + col] = INK;
            px[(top + tall - 1) as usize * W + col] = INK;
        }
    }
    if map {
        let s = 6;
        for (y, row) in g.iter().enumerate() {
            for (x, &c) in row.iter().enumerate() {
                let colour = match c { 1 => INK, 2 => EXIT, _ => 0xFBFAF6 };
                for yy in 0..s {
                    px[(8 + y * s + yy) * W + 8 + x * s..(8 + y * s + yy) * W + 8 + (x + 1) * s].fill(colour);
                }
            }
        }
        let (ux, uy) = (8 + (p.x * s as f32) as usize, 8 + (p.y * s as f32) as usize);
        for yy in uy.saturating_sub(1)..uy + 2 {
            px[yy * W + ux - 1..yy * W + ux + 2].fill(EXIT);
        }
    }
}

fn start(rng: &mut Rng) -> ([[u8; N]; N], Player) {
    let g = carve(rng);
    // Face down the corridor that leaves the first cell.
    let p = if g[1][2] == 0 {
        Player { x: 1.5, y: 1.5, dx: 1.0, dy: 0.0, px: 0.0, py: 0.66 }
    } else {
        Player { x: 1.5, y: 1.5, dx: 0.0, dy: 1.0, px: -0.66, py: 0.0 }
    };
    (g, p)
}

fn main() -> i32 {
    let Some(win) = Window::open("Maze", W as u32, H as u32) else { return 1 };
    let mut rng = Rng(user::uptime_ms() | 1);
    let (mut g, mut p) = start(&mut rng);
    let (mut map, mut steps, mut dirty) = (false, 0u32, true);
    let px = unsafe { &mut *core::ptr::addr_of_mut!(PIXELS) };
    loop {
        if dirty {
            render(px, &g, &p, map);
            win.draw(px);
            dirty = false;
        }
        let Some(ev) = win.event() else {
            user::sleep(15);
            continue;
        };
        let mut won = false;
        match ev {
            Event::Close => return 0,
            Event::Key(k) => match k {
                0x102 | 97 => p.turn(true),
                0x103 | 100 => p.turn(false),
                0x100 | 119 => { won = p.walk(&g, 1.0); steps += 1 }
                0x101 | 115 => { won = p.walk(&g, -1.0); steps += 1 }
                109 => map = !map,
                _ => continue,
            },
            Event::Down { x, y, .. } => {
                if y > H as i32 * 4 / 5 {
                    won = p.walk(&g, -1.0);
                } else if x < W as i32 / 3 {
                    p.turn(true);
                } else if x > W as i32 * 2 / 3 {
                    p.turn(false);
                } else {
                    won = p.walk(&g, 1.0);
                }
                steps += 1;
            }
            _ => continue,
        }
        if won {
            println!("maze: out in {} moves. Here's a new one.", steps);
            (g, p) = start(&mut rng);
            steps = 0;
        }
        dirty = true;
    }
}
user::entry!(main);
