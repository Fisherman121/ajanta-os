//! Minimal ELF32 reader: lays the PT_LOAD segments out as one flat binary.

fn u16_at(b: &[u8], o: usize) -> usize {
    u16::from_le_bytes([b[o], b[o + 1]]) as usize
}
fn u32_at(b: &[u8], o: usize) -> usize {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) as usize
}

/// Returns the bytes from `base` up to the end of the last file-backed
/// segment. Zero-filled memory (.bss) is left out; the kernel clears it.
pub fn flatten(elf: &[u8], base: usize) -> Vec<u8> {
    assert_eq!(&elf[0..4], b"\x7fELF", "not an ELF file");
    assert_eq!(elf[4], 1, "kernel must be ELF32");
    let phoff = u32_at(elf, 28);
    let phentsize = u16_at(elf, 42);
    let phnum = u16_at(elf, 44);
    let mut out = Vec::new();
    for i in 0..phnum {
        let ph = phoff + i * phentsize;
        if u32_at(elf, ph) != 1 {
            continue; // not PT_LOAD
        }
        let (offset, vaddr, filesz) = (u32_at(elf, ph + 4), u32_at(elf, ph + 8), u32_at(elf, ph + 16));
        if filesz == 0 {
            continue;
        }
        assert!(vaddr >= base, "segment below load address");
        let start = vaddr - base;
        if out.len() < start + filesz {
            out.resize(start + filesz, 0);
        }
        out[start..start + filesz].copy_from_slice(&elf[offset..offset + filesz]);
    }
    out
}
