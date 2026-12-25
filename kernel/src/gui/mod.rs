//! The graphical interface: a compositing window manager, the desktop and
//! the boot screen. Apps live in src/apps and talk to it through `wm::Win`.
pub mod boot;
pub mod canvas;
pub mod compositor;
pub mod desktop;
pub mod icons;
pub mod ui;
pub mod wm;

// The palette. Every colour on screen is one of these.
pub const PAPER: u32 = 0xEEE9DD;
pub const PAPER_DOT: u32 = 0xD6CEBC;
pub const SHADOW: u32 = 0xC7BEAA;
pub const WHITE: u32 = 0xFBFAF6;
pub const LIGHT: u32 = 0xDCD5C6;
pub const GRAY: u32 = 0x8A8477;
pub const INK: u32 = 0x1E1C19;
pub const ACCENT: u32 = 0xC4441D;
pub const ACCENT_SOFT: u32 = 0xF2DACD;

pub const W: i32 = crate::drivers::display::WIDTH as i32;
pub const H: i32 = crate::drivers::display::HEIGHT as i32;
pub const TASKBAR: i32 = 28;
pub const TITLE: i32 = 22;
