//! Desktop apps. Each runs as its own task with its own window.
pub mod about;
pub mod editor;
pub mod files;
pub mod highlight;
pub mod html;
pub mod mines;
pub mod monitor;
pub mod netcmds;
pub mod paint;
pub mod photos;
pub mod reader;
pub mod shell;
pub mod sysinfo;
pub mod terminal;

use crate::gui::icons::{self, Art};

pub struct App {
    pub name: &'static str,
    pub icon: &'static Art,
    /// The name its task runs under, to find a window it already has.
    pub task: &'static str,
    /// Whether a second launch opens another window rather than bringing
    /// the open one forward.
    pub many: bool,
    pub launch: fn(),
}

/// Opens app `i` from the desktop or the menu. Every app but Terminal has
/// one window: launching it again brings that window to the front, which
/// also keeps a double tap on a phone from opening it twice.
pub fn start(i: usize) {
    let app = &APPS[i];
    if !app.many {
        let tasks: alloc::vec::Vec<u32> =
            crate::task::list().into_iter().filter(|t| t.name == app.task).map(|t| t.id).collect();
        let mut wm = crate::gui::wm::WM.lock();
        let open = wm.windows.iter().rev().find(|w| tasks.contains(&w.owner)).map(|w| w.id);
        if let Some(id) = open {
            wm.raise(id);
            drop(wm);
            crate::gui::wm::mark_dirty();
            return;
        }
    }
    (app.launch)();
}

pub static APPS: &[App] = &[
    App { name: "Terminal", task: "terminal", many: true, icon: &icons::TERMINAL, launch: || { crate::task::spawn("terminal", terminal::run); } },
    App { name: "Files", task: "files", many: false, icon: &icons::FOLDER, launch: || { crate::task::spawn("files", files::run); } },
    App { name: "Editor", task: "editor", many: false, icon: &icons::EDITOR, launch: || editor::open(None) },
    App { name: "Reader", task: "reader", many: false, icon: &icons::READER, launch: || reader::open(None) },
    App { name: "Paint", task: "paint", many: false, icon: &icons::PAINT, launch: || paint::open(None) },
    App { name: "Photos", task: "photos", many: false, icon: &icons::PHOTOS, launch: || photos::open(None) },
    App { name: "Monitor", task: "monitor", many: false, icon: &icons::MONITOR, launch: || { crate::task::spawn("monitor", monitor::run); } },
    App { name: "Mines", task: "mines", many: false, icon: &icons::MINES, launch: || { crate::task::spawn("mines", mines::run); } },
    App { name: "About", task: "about", many: false, icon: &icons::INFO, launch: || { crate::task::spawn("about", about::run); } },
];
