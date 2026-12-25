//! Desktop apps. Each runs as its own task with its own window.
pub mod about;

use crate::gui::icons::{self, Art};

pub struct App {
    pub name: &'static str,
    pub icon: &'static Art,
    pub launch: fn(),
}

pub static APPS: &[App] = &[
    App { name: "About", icon: &icons::INFO, launch: || { crate::task::spawn("about", about::run); } },
];
