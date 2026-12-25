//! Tasks. For now only the hooks the interrupt code calls.

pub fn tick() {}

pub fn fault(name: &str, eip: u32, addr: u32) -> ! {
    panic!("{} at {:#010x} (address {:#010x})", name, eip, addr);
}
