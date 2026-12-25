//! Desktop apps. Each runs as its own task with its own window.
pub mod about;
pub mod editor;
pub mod files;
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
    pub launch: fn(),
}

pub static APPS: &[App] = &[
    App { name: "Terminal", icon: &icons::TERMINAL, launch: || { crate::task::spawn("terminal", terminal::run); } },
    App { name: "Files", icon: &icons::FOLDER, launch: || { crate::task::spawn("files", files::run); } },
    App { name: "Editor", icon: &icons::EDITOR, launch: || editor::open(None) },
    App { name: "Reader", icon: &icons::READER, launch: || reader::open(None) },
    App { name: "Paint", icon: &icons::PAINT, launch: || paint::open(None) },
    App { name: "Photos", icon: &icons::PHOTOS, launch: || photos::open(None) },
    App { name: "Monitor", icon: &icons::MONITOR, launch: || { crate::task::spawn("monitor", monitor::run); } },
    App { name: "Mines", icon: &icons::MINES, launch: || { crate::task::spawn("mines", mines::run); } },
    App { name: "About", icon: &icons::INFO, launch: || { crate::task::spawn("about", about::run); } },
];
