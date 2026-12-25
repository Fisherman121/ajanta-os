//! Builds the Ajanta disk image on the host.
//!
//! usage: mkimage <boot.bin> <kernel.elf> <out.img> [rootfs-dir]
//!
//! The kernel ELF is flattened here (the bootloader cannot parse ELF), the
//! sector count is patched into the MBR, and the file system is written
//! from LBA 2048 onwards.
use std::{env, fs, process};

mod elf;
mod ajfs;

const SECTOR: usize = 512;
const KERNEL_LBA: usize = 4;
pub const FS_LBA: usize = 2048;
const IMAGE_MB: usize = 16;
const KERNEL_SECTORS_OFFSET: usize = 0x1B4;

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 4 {
        eprintln!("usage: mkimage <boot.bin> <kernel.elf> <out.img> [rootfs-dir]");
        process::exit(2);
    }
    let boot = fs::read(&args[1]).expect("read boot.bin");
    let kernel_elf = fs::read(&args[2]).expect("read kernel");
    assert_eq!(boot.len(), KERNEL_LBA * SECTOR, "boot.bin must be 4 sectors");

    let kernel = elf::flatten(&kernel_elf, 0x100000);
    let sectors = kernel.len().div_ceil(SECTOR);
    assert!(KERNEL_LBA + sectors < FS_LBA, "kernel too large: {sectors} sectors");
    assert!(sectors * SECTOR <= 0x9F000 - 0x10000, "kernel does not fit below 640 KiB");

    let mut img = vec![0u8; IMAGE_MB << 20];
    img[..boot.len()].copy_from_slice(&boot);
    img[KERNEL_SECTORS_OFFSET..KERNEL_SECTORS_OFFSET + 4]
        .copy_from_slice(&(sectors as u32).to_le_bytes());
    img[KERNEL_LBA * SECTOR..KERNEL_LBA * SECTOR + kernel.len()].copy_from_slice(&kernel);

    if let Some(root) = args.get(4) {
        let n = ajfs::build(&mut img[FS_LBA * SECTOR..], std::path::Path::new(root));
        println!("file system: {n} files from {root}");
    }
    fs::write(&args[3], &img).expect("write image");
    println!("{}: kernel {} KiB ({sectors} sectors), image {IMAGE_MB} MiB",
             args[3], kernel.len() / 1024);
}
