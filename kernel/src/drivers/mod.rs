//! Device drivers. All of them talk to the hardware through I/O ports or
//! memory-mapped registers directly.
pub mod ata;
pub mod display;
pub mod mouse;
pub mod pci;
pub mod rtc;
