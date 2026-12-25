//! The compositor task: reads the mouse and keyboard, routes input to
//! windows, moves windows, and redraws the screen when something changed.
//!
//! The scene (desktop, windows, taskbar) is composed into an off-screen
//! frame and copied to the framebuffer only when it changes. The pointer is
//! drawn straight onto the framebuffer, so moving it only repaints the rows
//! it covered.
use super::canvas::Canvas;
use super::wm::{mark_dirty, Event, DIRTY, WM};
use super::*;
use crate::drivers::{display, mouse};
use core::sync::atomic::Ordering;

struct State {
    mouse: mouse::MouseState,
    was_left: bool,
    was_right: bool,
    drag: Option<(u32, i32, i32)>, // window, grab offset
    capture: Option<u32>,          // window that got the button press
    menu: bool,
    menu_hover: Option<usize>,
}

fn frame_hit(w: &super::wm::Window, x: i32, y: i32) -> bool {
    let c = w.canvas.lock();
    x >= w.x - 1 && x <= w.x + c.w && y >= w.y - TITLE - 1 && y <= w.y + c.h
}

fn close_box(wx: i32, wy: i32, ww: i32) -> (i32, i32) {
    (wx + ww - 18, wy - TITLE + 4)
}

fn draw_window(scene: &mut Canvas, w: &super::wm::Window, active: bool) {
    let c = w.canvas.lock();
    let (x, y, ww, wh) = (w.x, w.y, c.w, c.h);
    scene.fill(x + 3, y - TITLE + 3, ww + 2, wh + TITLE + 1, SHADOW);
    scene.rect(x - 1, y - TITLE - 1, ww + 2, wh + TITLE + 2, INK);
    scene.fill(x, y - TITLE, ww, TITLE - 1, if active { INK } else { LIGHT });
    scene.hline(x, y - 1, ww, INK);
    let max_chars = ((ww - 40) / canvas::CW).max(0) as usize;
    let title: alloc::string::String = w.title.chars().take(max_chars).collect();
    if active {
        scene.bold(x + 10, y - TITLE + 3, &title, WHITE);
    } else {
        scene.text(x + 10, y - TITLE + 3, &title, GRAY);
    }
    let (bx, by) = close_box(x, y, ww);
    if active {
        scene.fill(bx, by, 14, 14, ACCENT);
        for i in 3..11 {
            scene.pixel(bx + i, by + i, WHITE);
            scene.pixel(bx + 13 - i, by + i, WHITE);
        }
    } else {
        scene.rect(bx, by, 14, 14, GRAY);
    }
    scene.blit(&c, x, y);
}

fn compose(scene: &mut Canvas, bg: &Canvas, st: &State) {
    scene.blit(bg, 0, 0);
    let wm = WM.lock();
    let top = wm.top_id();
    for w in wm.windows.iter().filter(|w| !w.hidden) {
        draw_window(scene, w, Some(w.id) == top);
    }
    desktop::draw_taskbar(scene, &wm, st.menu);
    drop(wm);
    if st.menu {
        desktop::draw_menu(scene, st.menu_hover);
    }
}

fn draw_pointer(x: i32, y: i32) {
    for (r, line) in icons::CURSOR.iter().enumerate() {
        for (c, ch) in line.bytes().enumerate() {
            let color = match ch { b'#' => INK, b'w' => WHITE, _ => continue };
            display::put(x + c as i32, y + r as i32, color);
        }
    }
}

fn press(st: &mut State, x: i32, y: i32, right: bool) {
    if st.menu {
        st.menu = false;
        mark_dirty();
        if let Some(i) = desktop::menu_item_at(x, y) {
            if i < crate::apps::APPS.len() {
                (crate::apps::APPS[i].launch)();
            } else {
                crate::arch::reboot();
            }
            return;
        }
        if y >= H - TASKBAR && x < desktop::MENU_BUTTON_W {
            return; // the button toggles the menu shut
        }
    }
    let mut wm = WM.lock();
    if y >= H - TASKBAR {
        if x < desktop::MENU_BUTTON_W {
            st.menu = true;
            st.menu_hover = None;
        } else if let Some((id, _, _)) = desktop::tabs(&wm).into_iter().find(|&(_, tx, tw)| x >= tx && x < tx + tw) {
            // Clicking the focused window's tab minimises it; any other tab
            // brings that window to the front.
            if wm.top_id() == Some(id) { wm.minimise(id) } else { wm.raise(id) }
        }
        mark_dirty();
        return;
    }
    if let Some(i) = wm.windows.iter().rposition(|w| !w.hidden && frame_hit(w, x, y)) {
        let id = wm.windows[i].id;
        let (wx, wy) = (wm.windows[i].x, wm.windows[i].y);
        let ww = wm.windows[i].canvas.lock().w;
        wm.raise(id);
        mark_dirty();
        if y < wy {
            let (bx, by) = close_box(wx, wy, ww);
            if x >= bx && x < bx + 14 && y >= by && y < by + 14 {
                wm.send(id, Event::Close);
            } else if !right {
                st.drag = Some((id, x - wx, y - wy));
            }
        } else {
            st.capture = Some(id);
            wm.send(id, Event::Down { x: x - wx, y: y - wy, right });
        }
        return;
    }
    drop(wm);
    if !right {
        if let Some(i) = desktop::icon_at(x, y) {
            (crate::apps::APPS[i].launch)();
        }
    }
}

fn moved(st: &mut State, x: i32, y: i32) {
    let mut wm = WM.lock();
    if let Some((id, dx, dy)) = st.drag {
        if let Some(w) = wm.windows.iter_mut().find(|w| w.id == id) {
            w.x = (x - dx).clamp(-200, W - 60);
            w.y = (y - dy).clamp(TITLE + 1, H - TASKBAR - 8);
            mark_dirty();
        }
    } else if let Some(id) = st.capture {
        if let Some(w) = wm.windows.iter().find(|w| w.id == id) {
            let (wx, wy) = (w.x, w.y);
            wm.send(id, Event::Drag { x: x - wx, y: y - wy });
        }
    } else if st.menu {
        let h = desktop::menu_item_at(x, y);
        if h != st.menu_hover {
            st.menu_hover = h;
            mark_dirty();
        }
    }
}

fn release(st: &mut State, x: i32, y: i32) {
    st.drag = None;
    if let Some(id) = st.capture.take() {
        let mut wm = WM.lock();
        if let Some(w) = wm.windows.iter().find(|w| w.id == id) {
            let (wx, wy) = (w.x, w.y);
            wm.send(id, Event::Up { x: x - wx, y: y - wy });
        }
    }
}

pub fn run() {
    let bg = desktop::background();
    let mut scene = Canvas::new(W, H, PAPER);
    let mut st = State {
        mouse: mouse::MouseState { x: W / 2, y: H / 2, ..Default::default() },
        was_left: false, was_right: false, drag: None, capture: None, menu: false, menu_hover: None,
    };
    let (mut px, mut py) = (st.mouse.x, st.mouse.y);
    let mut minute = 255;
    let mut first = true;
    loop {
        if WM.lock().reap() {
            mark_dirty();
        }
        while let Some(k) = crate::keyboard::poll() {
            use crate::keyboard::Key;
            // Ctrl+Esc opens the start menu, as on other desktops, and the
            // menu works from the keyboard: arrows to choose, Enter to open.
            if k.ctrl && k.key == Key::Escape {
                st.menu = !st.menu;
                st.menu_hover = st.menu.then_some(0);
                mark_dirty();
                continue;
            }
            if st.menu {
                let n = desktop::menu_items();
                let cur = st.menu_hover.unwrap_or(0);
                match k.key {
                    Key::Escape => st.menu = false,
                    Key::Up => st.menu_hover = Some((cur + n - 1) % n),
                    Key::Down => st.menu_hover = Some((cur + 1) % n),
                    Key::Enter => {
                        st.menu = false;
                        if cur < crate::apps::APPS.len() {
                            (crate::apps::APPS[cur].launch)();
                        } else {
                            crate::arch::reboot();
                        }
                    }
                    _ => {}
                }
                mark_dirty();
                continue;
            }
            let mut wm = WM.lock();
            if k.alt && k.key == crate::keyboard::Key::Tab {
                wm.cycle();
                mark_dirty();
                continue;
            }
            if let Some(id) = wm.top_id() {
                wm.send(id, Event::Key(k));
            }
        }
        if mouse::poll(&mut st.mouse, W, H) {
            let (x, y) = (st.mouse.x, st.mouse.y);
            if st.mouse.left && !st.was_left {
                press(&mut st, x, y, false);
            } else if st.mouse.right && !st.was_right {
                press(&mut st, x, y, true);
            } else if !st.mouse.left && st.was_left {
                release(&mut st, x, y);
            } else if x != px || y != py {
                moved(&mut st, x, y);
            }
            if st.mouse.wheel != 0 {
                let mut wm = WM.lock();
                if let Some(id) = wm.top_id() {
                    wm.send(id, Event::Wheel(st.mouse.wheel as i32));
                }
            }
            st.was_left = st.mouse.left;
            st.was_right = st.mouse.right;
        }
        // Text pasted into the web page arrives as typed keys in the focused window.
        if crate::time::ticks() % 25 == 0 {
            if let Some(text) = mouse::host_clipboard() {
                let mut wm = WM.lock();
                if let Some(id) = wm.top_id() {
                    for &b in text.iter().filter(|b| b.is_ascii() && (**b >= 32 || **b == b'\n')) {
                        let key = if b == b'\n' { crate::keyboard::Key::Enter } else { crate::keyboard::Key::Char(b) };
                        wm.send(id, Event::Key(crate::keyboard::KeyEvent { key, ctrl: false, alt: false }));
                    }
                }
            }
        }
        let m = crate::drivers::rtc::now().minute;
        if m != minute {
            minute = m;
            mark_dirty();
        }
        let (mx, my) = (st.mouse.x, st.mouse.y);
        if DIRTY.swap(false, Ordering::AcqRel) {
            compose(&mut scene, &bg, &st);
            display::present(&scene.px);
            draw_pointer(mx, my);
            if first {
                first = false;
                kprintln!("AJANTA READY");
            }
        } else if mx != px || my != py {
            let y0 = py.clamp(0, H) as usize;
            display::present_rows(&scene.px, y0, (y0 + 16).min(H as usize));
            draw_pointer(mx, my);
        }
        (px, py) = (mx, my);
        crate::task::sleep_ms(16);
    }
}
