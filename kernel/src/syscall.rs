//! System call entry (int 0x80). Filled in later.
use crate::arch::idt::Frame;

pub fn dispatch(f: &mut Frame) {
    f.eax = u32::MAX;
}
