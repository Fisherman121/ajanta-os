//! Small widgets shared by the apps.
use super::canvas::{Canvas, CW};
use super::*;

pub const BAR: i32 = 30; // toolbar height

pub struct Button {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub label: &'static str,
}

impl Button {
    pub const H: i32 = 22;

    /// Lays out buttons left to right from `x`.
    pub fn row<const N: usize>(mut x: i32, y: i32, labels: [&'static str; N]) -> [Button; N] {
        labels.map(|label| {
            let w = label.len() as i32 * CW + 16;
            let b = Button { x, y, w, label };
            x += w + 6;
            b
        })
    }

    pub fn draw(&self, c: &mut Canvas, enabled: bool) {
        c.fill(self.x, self.y, self.w, Self::H, WHITE);
        c.rect(self.x, self.y, self.w, Self::H, if enabled { INK } else { LIGHT });
        c.hline(self.x + 1, self.y + Self::H, self.w, if enabled { INK } else { LIGHT });
        c.text(self.x + 8, self.y + 3, self.label, if enabled { INK } else { GRAY });
    }

    pub fn hit(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + Self::H + 1
    }
}

/// Toolbar background with a rule under it.
pub fn toolbar(c: &mut Canvas) {
    c.fill(0, 0, c.w, BAR, PAPER);
    c.hline(0, BAR - 1, c.w, LIGHT);
}

/// Status line along the bottom edge.
pub fn status(c: &mut Canvas, text: &str) {
    let y = c.h - 20;
    c.fill(0, y, c.w, 20, PAPER);
    c.hline(0, y, c.w, LIGHT);
    c.text(8, y + 2, text, GRAY);
}
