//! The block the bootloader leaves at 0x4F00 (see boot/boot.asm).

#[repr(C)]
pub struct BootInfo {
    pub e820_count: u32,
    pub boot_drive: u32,
    pub kernel_sectors: u32,
    pub e820_ptr: u32,
    pub font_ptr: u32,
}

/// One entry of the BIOS E820 memory map. Type 1 is usable RAM.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct MemRegion {
    pub base: u64,
    pub len: u64,
    pub kind: u32,
    pub acpi: u32,
}

impl BootInfo {
    pub fn memory_map(&self) -> &'static [MemRegion] {
        let n = (self.e820_count & 0xFFFF) as usize;
        unsafe { core::slice::from_raw_parts(self.e820_ptr as *const MemRegion, n) }
    }

    /// The 8x16 VGA ROM font, 16 bytes per glyph, 256 glyphs.
    pub fn font(&self) -> &'static [u8; 4096] {
        unsafe { &*(self.font_ptr as *const [u8; 4096]) }
    }
}
