//! PS/2 keyboard driver (scan code set 1).
use crate::arch::{idt::Frame, inb};
use crate::sync::{IrqLock, Ring};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Char(u8),
    Enter, Backspace, Tab, Escape, Delete,
    Up, Down, Left, Right, Home, End, PageUp, PageDown,
    F(u8),
}

#[derive(Clone, Copy, Debug)]
pub struct KeyEvent {
    pub key: Key,
    pub ctrl: bool,
    pub alt: bool,
}

const NORMAL: &[u8; 58] = b"\0\x1b1234567890-=\x08\tqwertyuiop[]\n\0asdfghjkl;'`\0\\zxcvbnm,./\0*\0 ";
const SHIFTED: &[u8; 58] = b"\0\x1b!@#$%^&*()_+\x08\tQWERTYUIOP{}\n\0ASDFGHJKL:\"~\0|ZXCVBNM<>?\0*\0 ";

struct State {
    shift: bool,
    ctrl: bool,
    alt: bool,
    caps: bool,
    extended: bool,
    queue: Ring<KeyEvent, 512>,
}

static KBD: IrqLock<State> = IrqLock::new(State {
    shift: false, ctrl: false, alt: false, caps: false, extended: false, queue: Ring::new(),
});

pub fn init() {
    unsafe {
        while inb(0x64) & 1 != 0 {
            inb(0x60); // drain anything the BIOS left behind
        }
    }
    crate::arch::idt::set_irq_handler(1, on_irq);
}

fn on_irq(_f: &mut Frame) {
    let code = unsafe { inb(0x60) };
    let mut s = KBD.lock();
    if code == 0xE0 {
        s.extended = true;
        return;
    }
    let released = code & 0x80 != 0;
    let make = code & 0x7F;
    let ext = core::mem::replace(&mut s.extended, false);
    match make {
        0x2A | 0x36 => { s.shift = !released; return; }
        0x1D => { s.ctrl = !released; return; }
        0x38 => { s.alt = !released; return; }
        0x3A if !released => { s.caps = !s.caps; return; }
        _ => {}
    }
    if released {
        return;
    }
    let key = if ext {
        match make {
            0x48 => Key::Up, 0x50 => Key::Down, 0x4B => Key::Left, 0x4D => Key::Right,
            0x47 => Key::Home, 0x4F => Key::End, 0x49 => Key::PageUp, 0x51 => Key::PageDown,
            0x53 => Key::Delete, 0x1C => Key::Enter,
            _ => return,
        }
    } else {
        match make {
            0x01 => Key::Escape, 0x0E => Key::Backspace, 0x0F => Key::Tab, 0x1C => Key::Enter,
            0x3B..=0x44 => Key::F(make - 0x3A),
            m if (m as usize) < NORMAL.len() => {
                let mut c = if s.shift { SHIFTED[m as usize] } else { NORMAL[m as usize] };
                if s.caps && c.is_ascii_alphabetic() {
                    c ^= 0x20;
                }
                if c == 0 {
                    return;
                }
                Key::Char(c)
            }
            _ => return,
        }
    };
    let ev = KeyEvent { key, ctrl: s.ctrl, alt: s.alt };
    s.queue.push(ev);
}

pub fn poll() -> Option<KeyEvent> {
    KBD.lock().queue.pop()
}
