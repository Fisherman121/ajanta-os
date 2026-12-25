//! Terminal: a text grid in a window, running the shell.
use super::shell::{Outcome, Shell};
use crate::gui::canvas::{CH, CW};
use crate::gui::wm::{Event, Win};
use crate::gui::*;
use crate::keyboard::Key;
use alloc::{string::String, vec::Vec};

const COLS: usize = 78;
const ROWS: usize = 24;
const PAD: i32 = 6;
const SCROLLBACK: usize = 400;

struct Term {
    lines: Vec<String>,
    input: String,
    scroll: usize, // lines scrolled back from the bottom
    hist_pos: usize,
}

impl Term {
    /// Appends text, wrapping long lines to the grid width.
    fn print(&mut self, text: &str) {
        for (i, part) in text.split('\n').enumerate() {
            if i > 0 {
                self.lines.push(String::new());
            }
            for ch in part.chars() {
                if ch == '\r' {
                    continue; // CRLF text from the network, or DOS files
                }
                if self.lines.last().map(|l| l.len() >= COLS).unwrap_or(true) {
                    self.lines.push(String::new());
                }
                let c = if ch.is_ascii() && !ch.is_ascii_control() { ch } else if ch == '\t' { ' ' } else { '?' };
                self.lines.last_mut().unwrap().push(c);
            }
        }
        if self.lines.len() > SCROLLBACK {
            let n = self.lines.len() - SCROLLBACK;
            self.lines.drain(..n);
        }
    }

    fn draw(&self, c: &mut crate::gui::canvas::Canvas, prompt: &str, cursor_on: bool) {
        c.clear(INK);
        // The last line holds the prompt and whatever is being typed.
        let mut view: Vec<String> = self.lines.clone();
        let mut cur = view.pop().unwrap_or_default();
        cur.push_str(prompt);
        cur.push_str(&self.input);
        let mut cursor = (0, 0);
        for (i, chunk) in cur.as_bytes().chunks(COLS).enumerate() {
            view.push(String::from_utf8_lossy(chunk).into());
            cursor = (chunk.len(), i);
        }
        if cur.is_empty() || cur.len() % COLS == 0 {
            view.push(String::new());
            cursor = (0, 0);
        }
        let end = view.len() - self.scroll.min(view.len().saturating_sub(ROWS));
        let start = end.saturating_sub(ROWS);
        for (row, line) in view[start..end].iter().enumerate() {
            let y = PAD + row as i32 * CH;
            let color = if line.starts_with("guest@ajanta") { LIGHT } else { WHITE };
            c.text(PAD, y, line, color);
        }
        if cursor_on && self.scroll == 0 {
            let row = (end - start - 1) as i32;
            let _ = cursor;
            let x = PAD + view[end - 1].len() as i32 * CW;
            c.fill(x, PAD + row * CH + 2, CW, CH - 3, ACCENT);
        }
        if self.scroll > 0 {
            c.fill(c.w - 6, 4, 2, c.h - 8, GRAY);
        }
    }
}

pub fn run() {
    run_with(None)
}

/// Opens a new Terminal that runs `cmd` as if it had been typed, as
/// Editor's Run button does for a BASIC program.
pub fn open_running(cmd: String) {
    crate::task::spawn("terminal", move || run_with(Some(cmd)));
}

fn run_with(mut startup: Option<String>) {
    let w = COLS as i32 * CW + PAD * 2;
    let h = ROWS as i32 * CH + PAD * 2;
    let win = Win::new("Terminal", w, h);
    let mut sh = Shell::new();
    let mut t = Term { lines: Vec::new(), input: String::new(), scroll: 0, hist_pos: 0 };
    let motd = crate::fs::read_to_string("/etc/motd").unwrap_or_default();
    t.print(&motd);
    t.print("\n");
    let mut blink = 0u32;
    // A running user program: its task id, output pipe, how much of the
    // output has been shown, and the file its output goes to, if any.
    let mut running: Option<(u32, crate::task::PipeRef, usize, Option<(String, bool)>)> = None;
    loop {
        if let Some((id, pipe, shown, to)) = running.as_mut() {
            // Check for exit before reading, so the last output is not lost.
            let alive = crate::task::exists(*id);
            let new = String::from(&pipe.lock().text[*shown..]);
            if to.is_none() {
                *shown += new.len();
                t.print(&new);
            }
            if !alive {
                if let Some((file, append)) = to.take() {
                    let out = core::mem::take(&mut pipe.lock().text);
                    let r = if append { crate::fs::append(&file, out.as_bytes()) } else { crate::fs::write(&file, out.as_bytes()) };
                    if let Err(e) = r {
                        t.print(&alloc::format!("{}: {}\n", file, e));
                    }
                }
                if !t.lines.last().map(|l| l.is_empty()).unwrap_or(true) {
                    t.print("\n");
                }
                match crate::process::take_exit(*id) {
                    Some(0) => {}
                    Some(code) => t.print(&alloc::format!("[exit status {}]\n", code)),
                    None => t.print("[stopped]\n"),
                }
                t.input.clear();
                running = None;
            } else {
                // Typed text is shown on the last line and handed to the
                // program a line at a time, as a terminal in cooked mode does.
                win.draw(|c| t.draw(c, "", true));
                if let Some(Event::Key(k)) = win.wait(50) {
                    match k.key {
                        Key::Char(b'c') if k.ctrl => {
                            // Stop the program in the foreground: a child
                            // the program started, if there is one.
                            crate::task::interrupt(crate::task::newest_on_pipe(pipe).unwrap_or(*id));
                            t.input.clear();
                            t.print("^C\n");
                        }
                        Key::Char(b'd') if k.ctrl => {
                            let line = core::mem::take(&mut t.input);
                            t.print(&line);
                            let mut p = pipe.lock();
                            p.input.extend(line.bytes());
                            p.eof = true;
                        }
                        Key::Char(ch) if !k.ctrl && t.input.len() < 256 => t.input.push(ch as char),
                        Key::Backspace => { t.input.pop(); }
                        Key::Enter => {
                            let line = core::mem::take(&mut t.input);
                            t.print(&line);
                            t.print("\n");
                            pipe.lock().input.extend(line.bytes().chain(Some(b'\n')));
                        }
                        _ => {}
                    }
                }
                continue;
            }
        }
        let prompt = sh.prompt();
        win.draw(|c| t.draw(c, &prompt, blink % 2 == 0));
        let ev = match startup.take() {
            Some(cmd) => {
                t.input = cmd;
                Event::Key(crate::keyboard::KeyEvent { key: Key::Enter, ctrl: false, alt: false })
            }
            None => match win.wait(500) {
                Some(ev) => ev,
                None => { blink += 1; continue }
            },
        };
        blink = 0;
        match ev {
            Event::Close => return,
            Event::Wheel(d) => t.scroll = (t.scroll as i32 - d * 3).clamp(0, SCROLLBACK as i32) as usize,
            Event::Key(k) => {
                t.scroll = 0;
                match k.key {
                    Key::Char(b'l') if k.ctrl => t.lines.clear(),
                    Key::Char(b'c') if k.ctrl => {
                        let line = core::mem::take(&mut t.input);
                        t.print(&prompt);
                        t.print(&line);
                        t.print("^C\n");
                    }
                    Key::Char(ch) => {
                        if t.input.len() < 256 {
                            t.input.push(ch as char);
                        }
                    }
                    Key::Backspace => { t.input.pop(); }
                    Key::Tab => {
                        let (completed, list) = sh.complete(&t.input);
                        if let Some(list) = list {
                            t.print(&prompt);
                            t.print(&t.input.clone());
                            t.print("\n");
                            t.print(&list);
                        }
                        t.input = completed;
                    }
                    Key::Up | Key::Down => {
                        let n = sh.history.len();
                        if n > 0 {
                            t.hist_pos = if k.key == Key::Up { t.hist_pos.saturating_sub(1) } else { (t.hist_pos + 1).min(n) };
                            t.input = sh.history.get(t.hist_pos).cloned().unwrap_or_default();
                        }
                    }
                    Key::PageUp => t.scroll += ROWS / 2,
                    Key::PageDown => t.scroll = t.scroll.saturating_sub(ROWS / 2),
                    Key::Enter => {
                        let line = core::mem::take(&mut t.input);
                        t.print(&prompt);
                        t.print(&line);
                        t.print("\n");
                        win.draw(|c| t.draw(c, "", false));
                        match sh.run(&line) {
                            Outcome::Text(s) => t.print(&s),
                            Outcome::Program(id, pipe, to) => running = Some((id, pipe, 0, to)),
                            Outcome::Clear => t.lines.clear(),
                            Outcome::Exit => return,
                        }
                        t.hist_pos = sh.history.len();
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}
