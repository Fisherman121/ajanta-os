//! Window manager state and the API apps use.
//!
//! Each window owns a canvas shared between the app (which draws into it)
//! and the compositor (which copies it to the screen). Input reaches the
//! app as events in the window's queue; queuing an event wakes the app.
use super::canvas::Canvas;
use crate::keyboard::KeyEvent;
use crate::sync::IrqLock;
use alloc::{collections::VecDeque, string::String, sync::Arc, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug)]
pub enum Event {
    Key(KeyEvent),
    /// Mouse button pressed at client coordinates.
    Down { x: i32, y: i32, right: bool },
    Up { x: i32, y: i32 },
    /// Pointer moved while a button was held (a drag inside the window).
    Drag { x: i32, y: i32 },
    Wheel(i32),
    Close,
}

pub struct Window {
    pub id: u32,
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub canvas: Arc<IrqLock<Canvas>>,
    pub owner: u32,
    /// Minimised from the taskbar: not drawn and gets no input.
    pub hidden: bool,
    events: VecDeque<Event>,
}

pub struct Wm {
    /// Bottom to top.
    pub windows: Vec<Window>,
    next_id: u32,
    cascade: i32,
}

pub static WM: IrqLock<Wm> = IrqLock::new(Wm { windows: Vec::new(), next_id: 1, cascade: 0 });
pub static DIRTY: AtomicBool = AtomicBool::new(true);

pub fn mark_dirty() {
    DIRTY.store(true, Ordering::Release);
}

impl Wm {
    /// The window that has focus: the topmost one that is not minimised.
    pub fn top_id(&self) -> Option<u32> {
        self.windows.iter().rev().find(|w| !w.hidden).map(|w| w.id)
    }

    pub fn raise(&mut self, id: u32) {
        if let Some(i) = self.windows.iter().position(|w| w.id == id) {
            let mut w = self.windows.remove(i);
            w.hidden = false;
            self.windows.push(w);
        }
    }

    pub fn minimise(&mut self, id: u32) {
        if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) {
            w.hidden = true;
        }
    }

    /// Alt+Tab: sends the focused window to the back, focusing the next one.
    pub fn cycle(&mut self) {
        if let Some(id) = self.top_id() {
            if let Some(i) = self.windows.iter().position(|w| w.id == id) {
                let w = self.windows.remove(i);
                self.windows.insert(0, w);
                if let Some(next) = self.top_id() {
                    self.raise(next);
                }
            }
        }
    }

    pub fn send(&mut self, id: u32, ev: Event) {
        if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) {
            if w.events.len() < 256 {
                w.events.push_back(ev);
            }
            crate::task::wake(w.owner);
        }
    }

    /// Drops windows whose task has ended (for example, it was killed).
    pub fn reap(&mut self) -> bool {
        let before = self.windows.len();
        self.windows.retain(|w| crate::task::exists(w.owner));
        before != self.windows.len()
    }
}

/// An app's handle to its window. Dropping it closes the window.
pub struct Win {
    pub id: u32,
    canvas: Arc<IrqLock<Canvas>>,
}

impl Win {
    pub fn new(title: &str, w: i32, h: i32) -> Win {
        let canvas = Arc::new(IrqLock::new(Canvas::new(w, h, super::WHITE)));
        let mut wm = WM.lock();
        let id = wm.next_id;
        wm.next_id += 1;
        let step = wm.cascade;
        wm.cascade = (wm.cascade + 1) % 6;
        let x = ((super::W - w) / 2 + 60 + step * 24).clamp(4, (super::W - w - 4).max(4));
        let y = ((super::H - super::TASKBAR - h) / 2 - 40 + step * 24).clamp(super::TITLE + 4, (super::H - super::TASKBAR - h).max(super::TITLE + 4));
        wm.windows.push(Window {
            id, title: title.into(), x, y, canvas: canvas.clone(), owner: crate::task::current_id(),
            hidden: false, events: VecDeque::new(),
        });
        mark_dirty();
        Win { id, canvas }
    }

    pub fn size(&self) -> (i32, i32) {
        let c = self.canvas.lock();
        (c.w, c.h)
    }

    /// Runs `f` on the window's pixels and schedules a redraw.
    pub fn draw<R>(&self, f: impl FnOnce(&mut Canvas) -> R) -> R {
        let r = f(&mut self.canvas.lock());
        mark_dirty();
        r
    }

    pub fn set_title(&self, t: &str) {
        let mut wm = WM.lock();
        if let Some(w) = wm.windows.iter_mut().find(|w| w.id == self.id) {
            w.title = t.into();
        }
        mark_dirty();
    }

    pub fn poll(&self) -> Option<Event> {
        let mut wm = WM.lock();
        wm.windows.iter_mut().find(|w| w.id == self.id).and_then(|w| w.events.pop_front())
    }

    /// Waits up to `ms` for an event. Queuing an event wakes the task early.
    pub fn wait(&self, ms: u32) -> Option<Event> {
        if let Some(e) = self.poll() {
            return Some(e);
        }
        crate::task::sleep_ms(ms);
        self.poll()
    }
}

impl Drop for Win {
    fn drop(&mut self) {
        WM.lock().windows.retain(|w| w.id != self.id);
        mark_dirty();
    }
}
