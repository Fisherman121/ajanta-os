//! Text editor. Ctrl+S saves to the AjFS disk, Ctrl+F finds text and
//! Ctrl+Z undoes.
use crate::fs;
use crate::gui::canvas::{CH, CW};
use crate::gui::ui::{self, Button, BAR};
use crate::gui::wm::{Event, Win};
use crate::gui::*;
use crate::keyboard::Key;
use alloc::{format, string::String, vec, vec::Vec};

const GUTTER: i32 = 40;

pub fn open(path: Option<String>) {
    crate::task::spawn("editor", move || run(path));
}

struct Doc {
    lines: Vec<String>,
    row: usize,
    col: usize,
    top: usize,
    left: usize,
    modified: bool,
    path: Option<String>,
    note: String,
    /// The text being searched for while Ctrl+F is active.
    find: Option<String>,
    /// Earlier states for Ctrl+Z: the text and cursor before each edit.
    /// A run of typed letters is one step, as in most editors.
    undo: Vec<(Vec<String>, usize, usize)>,
    /// Whether the last edit was typing a letter, so the next can join it.
    typing: bool,
}

const UNDO_STEPS: usize = 64;

impl Doc {
    fn line(&mut self) -> &mut String {
        &mut self.lines[self.row]
    }

    fn clamp_col(&mut self) {
        self.col = self.col.min(self.lines[self.row].len());
    }

    /// Records the state before an edit. `letter` joins runs of typing.
    fn remember(&mut self, letter: bool) {
        if !(letter && self.typing) {
            if self.undo.len() == UNDO_STEPS {
                self.undo.remove(0);
            }
            self.undo.push((self.lines.clone(), self.row, self.col));
        }
        self.typing = letter;
    }

    fn undo(&mut self) {
        match self.undo.pop() {
            Some((lines, row, col)) => {
                self.lines = lines;
                self.row = row.min(self.lines.len() - 1);
                self.col = col;
                self.clamp_col();
                self.modified = true;
                self.note = format!("Undone ({} more)", self.undo.len());
            }
            None => self.note = "Nothing to undo".into(),
        }
        self.typing = false;
    }

    fn key(&mut self, k: crate::keyboard::KeyEvent) {
        let edits = match k.key {
            Key::Char(_) => !k.ctrl,
            Key::Tab | Key::Enter => true,
            Key::Backspace => self.col > 0 || self.row > 0,
            Key::Delete => self.col < self.lines[self.row].len() || self.row + 1 < self.lines.len(),
            _ => false,
        };
        if edits {
            self.remember(matches!(k.key, Key::Char(c) if c != b' '));
        } else {
            self.typing = false;
        }
        match k.key {
            Key::Char(c) if !k.ctrl => {
                let col = self.col;
                self.line().insert(col, c as char);
                self.col += 1;
                self.modified = true;
            }
            Key::Tab => {
                let col = self.col;
                self.line().insert_str(col, "    ");
                self.col += 4;
                self.modified = true;
            }
            Key::Enter => {
                let col = self.col;
                let rest = self.line().split_off(col);
                self.lines.insert(self.row + 1, rest);
                self.row += 1;
                self.col = 0;
                self.modified = true;
            }
            Key::Backspace => {
                if self.col > 0 {
                    self.col -= 1;
                    let col = self.col;
                    self.line().remove(col);
                    self.modified = true;
                } else if self.row > 0 {
                    let cur = self.lines.remove(self.row);
                    self.row -= 1;
                    self.col = self.lines[self.row].len();
                    self.line().push_str(&cur);
                    self.modified = true;
                }
            }
            Key::Delete => {
                if self.col < self.lines[self.row].len() {
                    let col = self.col;
                    self.line().remove(col);
                    self.modified = true;
                } else if self.row + 1 < self.lines.len() {
                    let next = self.lines.remove(self.row + 1);
                    self.line().push_str(&next);
                    self.modified = true;
                }
            }
            Key::Left => {
                if self.col > 0 { self.col -= 1 } else if self.row > 0 { self.row -= 1; self.col = self.lines[self.row].len() }
            }
            Key::Right => {
                if self.col < self.lines[self.row].len() { self.col += 1 }
                else if self.row + 1 < self.lines.len() { self.row += 1; self.col = 0 }
            }
            Key::Up => { self.row = self.row.saturating_sub(1); self.clamp_col() }
            Key::Down => { self.row = (self.row + 1).min(self.lines.len() - 1); self.clamp_col() }
            Key::PageUp => { self.row = self.row.saturating_sub(20); self.clamp_col() }
            Key::PageDown => { self.row = (self.row + 20).min(self.lines.len() - 1); self.clamp_col() }
            Key::Home => self.col = 0,
            Key::End => self.col = self.lines[self.row].len(),
            _ => {}
        }
    }

    fn save(&mut self) {
        let path = self.path.clone().unwrap_or_else(|| {
            (1..).map(|i| format!("/home/guest/untitled-{}.txt", i)).find(|p| !fs::exists(p)).unwrap()
        });
        let text = self.lines.join("\n");
        match fs::write(&path, text.as_bytes()) {
            Ok(()) => {
                self.modified = false;
                self.note = format!("Saved {} bytes to {}", text.len(), path);
                self.path = Some(path);
            }
            Err(e) => self.note = format!("Could not save: {}", e),
        }
    }

    fn help(&self) -> String {
        if self.is_basic() { "Ctrl+S saves, Ctrl+F finds, Ctrl+Z undoes, Ctrl+R runs".into() } else { "Ctrl+S saves, Ctrl+F finds, Ctrl+Z undoes".into() }
    }

    fn is_basic(&self) -> bool {
        self.path.as_deref().is_some_and(|p| p.ends_with(".bas"))
    }

    /// Saves the program and runs it with `basic` in a new Terminal.
    fn run(&mut self) {
        self.save();
        if self.modified {
            return; // the save failed and its note says why
        }
        if let Some(p) = &self.path {
            super::terminal::open_running(format!("basic {}", p));
            self.note = "Running in Terminal. Ctrl+R runs it again".into();
        }
    }

    /// Moves the cursor to the next match of the search after the cursor,
    /// wrapping round to the top. Case is ignored.
    fn find_next(&mut self) {
        let Some(q) = self.find.as_ref().map(|q| q.to_ascii_lowercase()) else { return };
        if q.is_empty() {
            return;
        }
        let n = self.lines.len();
        for step in 0..=n {
            let row = (self.row + step) % n;
            let line = self.lines[row].to_ascii_lowercase();
            // On the cursor's own line, look past the cursor first; the
            // last step comes back to it and looks from the start.
            let from = if step == 0 { (self.col + 1).min(line.len()) } else { 0 };
            if let Some(i) = line.get(from..).and_then(|l| l.find(&q)) {
                self.row = row;
                self.col = from + i;
                self.note = format!("Find: {}    Enter for next, Esc to stop", self.find.as_deref().unwrap_or(""));
                return;
            }
        }
        self.note = format!("Find: {}    not found", self.find.as_deref().unwrap_or(""));
    }

    /// Handles a key while finding: typing narrows the search, Enter goes
    /// to the next match and Esc stops.
    fn find_key(&mut self, k: crate::keyboard::KeyEvent) {
        let Some(q) = self.find.as_mut() else { return };
        match k.key {
            Key::Escape => {
                self.find = None;
                self.note = self.help();
                return;
            }
            Key::Enter => {}
            Key::Backspace => { q.pop(); }
            Key::Char(c) if !k.ctrl => q.push(c as char),
            _ => return,
        }
        if k.key == Key::Enter {
            self.find_next();
        } else {
            // Search as you type, starting from the current match.
            self.col = self.col.saturating_sub(1);
            self.find_next();
        }
    }

    fn title(&self) -> String {
        let name = self.path.as_deref().map(|p| fs::path::split(p).1).unwrap_or("untitled");
        format!("{}{} - Editor", name, if self.modified { " *" } else { "" })
    }
}

pub fn run(path: Option<String>) {
    let win = Win::new("Editor", 600, 420);
    let (w, h) = win.size();
    let text = path.as_deref().map(|p| fs::read_to_string(p).unwrap_or_default()).unwrap_or_default();
    let mut d = Doc {
        lines: text.split('\n').map(|s| s.replace('\t', "    ")).collect(),
        row: 0, col: 0, top: 0, left: 0, modified: false, path,
        note: String::new(),
        find: None,
        undo: Vec::new(),
        typing: false,
    };
    if d.lines.is_empty() {
        d.lines = vec![String::new()];
    }
    d.note = d.help();
    let [save, run] = Button::row(8, 4, ["Save", "Run"]);
    let rows = ((h - BAR - 20 - 8) / CH) as usize;
    let cols = ((w - GUTTER - 12) / CW) as usize;
    let mut closing = false;
    loop {
        if d.row < d.top { d.top = d.row }
        if d.row >= d.top + rows { d.top = d.row + 1 - rows }
        if d.col < d.left { d.left = d.col }
        if d.col >= d.left + cols { d.left = d.col + 1 - cols }
        win.set_title(&d.title());
        let lang = super::highlight::lang_for(d.path.as_deref());
        win.draw(|c| {
            c.clear(WHITE);
            ui::toolbar(c);
            save.draw(c, d.modified || d.path.is_none());
            let mut x = save.x + save.w + 12;
            if d.is_basic() {
                run.draw(c, true);
                x = run.x + run.w + 12;
            }
            let name = d.path.clone().unwrap_or_else(|| "not saved yet".into());
            c.text(x, 7, &name, GRAY);
            c.fill(0, BAR, GUTTER - 6, h - BAR - 20, PAPER);
            for i in 0..rows {
                let n = d.top + i;
                if n >= d.lines.len() { break }
                let y = BAR + 4 + i as i32 * CH;
                let num = format!("{:>3}", n + 1);
                c.text(4, y, &num, if n == d.row { INK } else { GRAY });
                let line = &d.lines[n];
                // Draw runs of one colour; the colours are worked out for
                // the whole line so a word cut by scrolling keeps its own.
                let colours = super::highlight::colours(line, lang);
                // Mark matches of the search under the text.
                if let Some(q) = d.find.as_ref().filter(|q| !q.is_empty()) {
                    let (low, q) = (line.to_ascii_lowercase(), q.to_ascii_lowercase());
                    let mut at = 0;
                    while let Some(i) = low[at..].find(&q) {
                        let s = at + i;
                        let (a, b) = (s.max(d.left), (s + q.len()).min(d.left + cols));
                        if a < b {
                            c.fill(GUTTER + (a - d.left) as i32 * CW, y, (b - a) as i32 * CW, CH, ACCENT_SOFT);
                        }
                        at = s + q.len();
                    }
                }
                let chars: Vec<char> = line.chars().collect();
                let (from, to) = (d.left.min(chars.len()), (d.left + cols).min(chars.len()));
                let mut k = from;
                while k < to {
                    let mut e = k + 1;
                    while e < to && colours[e] == colours[k] {
                        e += 1;
                    }
                    let run: String = chars[k..e].iter().collect();
                    c.text(GUTTER + (k - d.left) as i32 * CW, y, &run, colours[k]);
                    k = e;
                }
                if n == d.row {
                    let x = GUTTER + (d.col - d.left) as i32 * CW;
                    c.fill(x, y + 1, 2, CH - 2, ACCENT);
                }
            }
            ui::status(c, &format!("Ln {}, Col {}    {}", d.row + 1, d.col + 1, d.note));
        });
        let Some(ev) = win.wait(1000) else { continue };
        match ev {
            Event::Close => {
                if !d.modified || closing { return }
                closing = true;
                d.note = "Unsaved changes. Close again to discard them.".into();
            }
            Event::Key(k) if k.ctrl && k.key == Key::Char(b's') => d.save(),
            Event::Key(k) if k.ctrl && k.key == Key::Char(b'z') => d.undo(),
            Event::Key(k) if k.ctrl && k.key == Key::Char(b'f') => {
                d.find = Some(String::new());
                d.note = "Find: type text, Enter for next, Esc to stop".into();
            }
            Event::Key(k) if d.find.is_some() => d.find_key(k),
            Event::Key(k) if k.ctrl && k.key == Key::Char(b'r') && d.is_basic() => d.run(),
            Event::Key(k) => { d.key(k); closing = false; }
            Event::Down { x, y, .. } => {
                d.typing = false;
                if save.hit(x, y) {
                    d.save();
                } else if run.hit(x, y) && d.is_basic() {
                    d.run();
                } else if y > BAR && y < h - 20 {
                    d.row = (d.top + ((y - BAR - 4) / CH).max(0) as usize).min(d.lines.len() - 1);
                    d.col = (d.left + ((x - GUTTER + CW / 2) / CW).max(0) as usize).min(d.lines[d.row].len());
                }
            }
            Event::Wheel(n) => {
                d.row = (d.row as i32 + n * 3).clamp(0, d.lines.len() as i32 - 1) as usize;
                d.clamp_col();
            }
            _ => {}
        }
    }
}
