//! Memory management: physical frames, paging and the kernel heap.
pub mod frame;
pub mod heap;
pub mod paging;

pub const PAGE: usize = 4096;

/// Virtual address layout above the identity-mapped RAM.
pub const STACKS_BASE: usize = 0xC000_0000; // task stacks, each with a guard page
pub const HEAP_BASE: usize = 0xD000_0000; // kernel heap, grows on demand
pub const HEAP_LIMIT: usize = 0xDF00_0000;
