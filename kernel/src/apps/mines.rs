//! Mines: clear a 9x9 field without opening one of the 10 mines.
//! A right click, or Flag mode on touch screens, marks a cell.
use crate::gui::ui::{self, Button, BAR};
use crate::gui::wm::{Event, Win};
use crate::gui::*;
use alloc::{format, vec, vec::Vec};

const N: i32 = 9;
const MINES: usize = 10;
const CELL: i32 = 28;

#[derive(Clone, Copy, PartialEq)]
enum Cell { Hidden, Open, Flag }

struct Game {
    mine: Vec<bool>,
    cell: Vec<Cell>,
    over: bool,
    won: bool,
    started: bool,
    start_tick: u32,
    end_tick: u32,
    seed: u32,
}

impl Game {
    fn new(seed: u32) -> Game {
        let n = (N * N) as usize;
        Game { mine: vec![false; n], cell: vec![Cell::Hidden; n], over: false, won: false, started: false,
               start_tick: 0, end_tick: 0, seed: seed | 1 }
    }

    fn rand(&mut self) -> u32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed
    }

    fn near(i: usize) -> impl Iterator<Item = usize> {
        let (x, y) = ((i as i32) % N, (i as i32) / N);
        (-1..=1).flat_map(move |dy| (-1..=1).map(move |dx| (x + dx, y + dy)))
            .filter(move |&(nx, ny)| (nx, ny) != (x, y) && nx >= 0 && ny >= 0 && nx < N && ny < N)
            .map(|(nx, ny)| (ny * N + nx) as usize)
    }

    fn count(&self, i: usize) -> usize {
        Self::near(i).filter(|&j| self.mine[j]).count()
    }

    /// Mines are placed on the first click, never under or next to it.
    fn place(&mut self, safe: usize) {
        let mut placed = 0;
        while placed < MINES {
            let i = (self.rand() % (N * N) as u32) as usize;
            if self.mine[i] || i == safe || Self::near(safe).any(|j| j == i) { continue }
            self.mine[i] = true;
            placed += 1;
        }
        self.started = true;
        self.start_tick = crate::time::ticks();
    }

    fn open(&mut self, i: usize) {
        if self.over || self.cell[i] != Cell::Hidden { return }
        if !self.started { self.place(i) }
        if self.mine[i] {
            self.over = true;
            self.end_tick = crate::time::ticks();
            return;
        }
        let mut stack = vec![i];
        while let Some(j) = stack.pop() {
            if self.cell[j] != Cell::Hidden { continue }
            self.cell[j] = Cell::Open;
            if self.count(j) == 0 {
                stack.extend(Self::near(j).filter(|&k| self.cell[k] == Cell::Hidden));
            }
        }
        if self.cell.iter().zip(&self.mine).all(|(c, m)| *m || *c == Cell::Open) {
            self.over = true;
            self.won = true;
            self.end_tick = crate::time::ticks();
        }
    }

    fn flag(&mut self, i: usize) {
        if self.over { return }
        self.cell[i] = match self.cell[i] { Cell::Hidden => Cell::Flag, Cell::Flag => Cell::Hidden, c => c };
    }
}

pub fn run() {
    let board = N * CELL;
    let win = Win::new("Mines", board + 24, board + BAR + 44);
    let [new, mode] = Button::row(8, 4, ["New game", "Flag mode"]);
    let mut g = Game::new(crate::arch::rdtsc() as u32);
    let mut flag_mode = false;
    let (ox, oy) = (12, BAR + 10);
    loop {
        win.draw(|c| {
            c.clear(WHITE);
            ui::toolbar(c);
            new.draw(c, true);
            mode.draw(c, true);
            if flag_mode { c.fill(mode.x + 1, mode.y + 1, mode.w - 2, 21, ACCENT_SOFT); c.text(mode.x + 8, mode.y + 3, mode.label, INK); }
            for i in 0..(N * N) as usize {
                let (x, y) = (ox + (i as i32 % N) * CELL, oy + (i as i32 / N) * CELL);
                let cell = g.cell[i];
                let show_mine = g.over && g.mine[i];
                if cell == Cell::Open || show_mine {
                    c.fill(x, y, CELL, CELL, if show_mine && !g.won { ACCENT_SOFT } else { WHITE });
                    if show_mine {
                        c.fill(x + 9, y + 9, 10, 10, INK);
                        c.fill(x + 12, y + 6, 4, 16, INK);
                        c.fill(x + 6, y + 12, 16, 4, INK);
                    } else {
                        let n = g.count(i);
                        if n > 0 { c.bold(x + 10, y + 6, &format!("{}", n), if n == 1 { GRAY } else if n == 2 { INK } else { ACCENT }); }
                    }
                } else {
                    c.fill(x, y, CELL, CELL, LIGHT);
                    c.hline(x, y, CELL, WHITE);
                    c.vline(x, y, CELL, WHITE);
                    if cell == Cell::Flag {
                        c.fill(x + 12, y + 6, 2, 16, INK);
                        c.fill(x + 14, y + 6, 8, 6, ACCENT);
                    }
                }
                c.rect(x, y, CELL + 1, CELL + 1, GRAY);
            }
            let flags = g.cell.iter().filter(|c| **c == Cell::Flag).count();
            let secs = if !g.started { 0 } else { ((if g.over { g.end_tick } else { crate::time::ticks() }) - g.start_tick) / crate::time::HZ };
            let msg = if g.won { format!("Cleared in {} s. Well played.", secs) }
                else if g.over { String::from("A mine. Press New game to try again.") }
                else { format!("Mines left {}    Time {} s", MINES as i32 - flags as i32, secs) };
            ui::status(c, &msg);
        });
        let Some(ev) = win.wait(500) else { continue };
        match ev {
            Event::Close => return,
            Event::Down { x, y, right } => {
                if new.hit(x, y) {
                    g = Game::new(crate::arch::rdtsc() as u32);
                } else if mode.hit(x, y) {
                    flag_mode = !flag_mode;
                } else if x >= ox && y >= oy && x < ox + N * CELL && y < oy + N * CELL {
                    let i = (((y - oy) / CELL) * N + (x - ox) / CELL) as usize;
                    if right || flag_mode { g.flag(i) } else { g.open(i) }
                }
            }
            _ => {}
        }
    }
}

use alloc::string::String;
