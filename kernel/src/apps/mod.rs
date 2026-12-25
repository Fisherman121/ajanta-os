//! Desktop apps. Each runs as its own task with its own window.
pub mod about;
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
    App { name: "About", icon: &icons::INFO, launch: || { crate::task::spawn("about", about::run); } },
];
