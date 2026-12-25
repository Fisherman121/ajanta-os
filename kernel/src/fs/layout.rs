//! On-disk format of AjFS. tools/mkimage/src/fs.rs writes the same format.
//!
//! The file system starts at LBA 2048 and is made of 1 KiB blocks:
//!
//!   block 0        superblock
//!   block 1        inode bitmap (1 bit per inode)
//!   blocks 2-3     block bitmap (1 bit per block)
//!   blocks 4-67    inode table, 1024 inodes of 64 bytes
//!   blocks 68-132  journal: a header block and 64 slots (version 3)
//!   blocks 133..   file and directory data
//!
//! Version 2 disks have no journal and data starts at block 68. The kernel
//! still mounts them, without journaling.
//!
//! An inode has 11 direct block numbers, one indirect block (256 more) and
//! one double indirect block (256 indirect blocks). Inode 1 is the root
//! directory. A directory's data is an array of 32 byte
//! entries: a little endian inode number (0 = unused) and a 28 byte name.

pub const FS_LBA: u32 = 2048;
pub const BLOCK: usize = 1024;
pub const MAGIC: u32 = 0x534A_4641; // "AFJS" little endian
pub const VERSION: u32 = 3;
pub const INODES: u32 = 1024;
pub const INODE_BITMAP: u32 = 1;
pub const BLOCK_BITMAP: u32 = 2;
pub const BLOCK_BITMAP_BLOCKS: u32 = 2;
pub const INODE_TABLE: u32 = 4;
pub const INODE_SIZE: usize = 64;
pub const JOURNAL: u32 = INODE_TABLE + INODES * INODE_SIZE as u32 / BLOCK as u32;
/// Slots for logged blocks, after the journal's header block.
pub const JOURNAL_SLOTS: u32 = 64;
pub const JOURNAL_MAGIC: u32 = 0x4C4E_4A41; // "AJNL" little endian
/// First data block on a version 3 disk.
pub const DATA_START: u32 = JOURNAL + 1 + JOURNAL_SLOTS;
pub const ROOT: u32 = 1;
pub const DIRECT: usize = 11;
pub const PER_INDIRECT: usize = BLOCK / 4;
/// 11 KiB direct + 256 KiB indirect + 64 MiB double indirect, capped at 8 MiB
/// because a whole file is read into memory at once.
pub const MAX_FILE: usize = 8 << 20;
pub const DIRENT: usize = 32;
pub const NAME_MAX: usize = 27;

pub const KIND_FILE: u16 = 1;
pub const KIND_DIR: u16 = 2;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Inode {
    pub kind: u16,
    pub links: u16,
    pub size: u32,
    pub mtime: u32,
    pub direct: [u32; DIRECT],
    pub indirect: u32,
    pub double: u32,
}

impl Inode {
    pub fn from_bytes(b: &[u8]) -> Inode {
        let u = |o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        let mut direct = [0; DIRECT];
        for (i, d) in direct.iter_mut().enumerate() {
            *d = u(12 + i * 4);
        }
        Inode {
            kind: u16::from_le_bytes([b[0], b[1]]),
            links: u16::from_le_bytes([b[2], b[3]]),
            size: u(4),
            mtime: u(8),
            direct,
            indirect: u(56),
            double: u(60),
        }
    }

    pub fn to_bytes(&self, b: &mut [u8]) {
        b[0..2].copy_from_slice(&self.kind.to_le_bytes());
        b[2..4].copy_from_slice(&self.links.to_le_bytes());
        b[4..8].copy_from_slice(&self.size.to_le_bytes());
        b[8..12].copy_from_slice(&self.mtime.to_le_bytes());
        for (i, d) in self.direct.iter().enumerate() {
            b[12 + i * 4..16 + i * 4].copy_from_slice(&d.to_le_bytes());
        }
        b[56..60].copy_from_slice(&self.indirect.to_le_bytes());
        b[60..64].copy_from_slice(&self.double.to_le_bytes());
    }
}
