//! Writes an AjFS file system (format in kernel/src/fs/layout.rs) from a
//! host directory.
use std::{fs, path::Path, time::SystemTime};

const BLOCK: usize = 1024;
const MAGIC: u32 = 0x534A_4641;
const INODES: usize = 1024;
const INODE_BITMAP: usize = 1;
const BLOCK_BITMAP: usize = 2;
const INODE_TABLE: usize = 4;
/// The inode table, then the journal (a header block and 64 slots), then data.
const DATA_START: usize = INODE_TABLE + INODES * 64 / BLOCK + 1 + 64;
const DIRECT: usize = 11;
const PER: usize = BLOCK / 4;
const KIND_FILE: u16 = 1;
const KIND_DIR: u16 = 2;

struct Builder<'a> {
    img: &'a mut [u8],
    next_inode: usize,
    next_block: usize,
    mtime: u32,
}

fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}

impl Builder<'_> {
    fn set_bit(&mut self, first_block: usize, n: usize) {
        self.img[first_block * BLOCK + n / 8] |= 1 << (n % 8);
    }

    fn alloc_inode(&mut self) -> usize {
        let n = self.next_inode;
        assert!(n < INODES, "too many files");
        self.next_inode += 1;
        self.set_bit(INODE_BITMAP, n);
        n
    }

    fn alloc_block(&mut self) -> usize {
        let b = self.next_block;
        assert!((b + 1) * BLOCK <= self.img.len(), "file system full");
        self.next_block += 1;
        self.set_bit(BLOCK_BITMAP, b);
        b
    }

    fn write_inode(&mut self, n: usize, kind: u16, data: &[u8]) {
        let nblocks = data.len().div_ceil(BLOCK);
        assert!(nblocks <= DIRECT + PER + PER * PER, "file too large");
        let mut blocks = Vec::new();
        for i in 0..nblocks {
            let b = self.alloc_block();
            let chunk = &data[i * BLOCK..data.len().min((i + 1) * BLOCK)];
            self.img[b * BLOCK..b * BLOCK + chunk.len()].copy_from_slice(chunk);
            blocks.push(b as u32);
        }
        let mut ino = [0u8; 64];
        ino[0..2].copy_from_slice(&kind.to_le_bytes());
        ino[2..4].copy_from_slice(&1u16.to_le_bytes());
        put32(&mut ino, 4, data.len() as u32);
        put32(&mut ino, 8, self.mtime);
        for (i, b) in blocks.iter().take(DIRECT).enumerate() {
            put32(&mut ino, 12 + i * 4, *b);
        }
        if nblocks > DIRECT {
            let end = nblocks.min(DIRECT + PER);
            let ind = self.table(&blocks[DIRECT..end]);
            put32(&mut ino, 56, ind);
        }
        if nblocks > DIRECT + PER {
            let tables: Vec<u32> = blocks[DIRECT + PER..].chunks(PER).map(|c| self.table(c)).collect();
            let dbl = self.table(&tables);
            put32(&mut ino, 60, dbl);
        }
        let off = INODE_TABLE * BLOCK + n * 64;
        self.img[off..off + 64].copy_from_slice(&ino);
    }

    /// Writes a block of block numbers and returns its number.
    fn table(&mut self, entries: &[u32]) -> u32 {
        let b = self.alloc_block();
        for (i, e) in entries.iter().enumerate() {
            put32(self.img, b * BLOCK + i * 4, *e);
        }
        b as u32
    }

    fn add_dir(&mut self, n: usize, dir: &Path) -> usize {
        let mut entries: Vec<_> = fs::read_dir(dir).expect("read rootfs").map(|e| e.unwrap().path()).collect();
        entries.sort();
        let mut data = Vec::new();
        let mut count = 0;
        for p in entries {
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            assert!(name.len() <= 27, "name too long: {name}");
            let child = self.alloc_inode();
            if p.is_dir() {
                count += self.add_dir(child, &p);
            } else {
                let bytes = fs::read(&p).unwrap();
                self.write_inode(child, KIND_FILE, &bytes);
                count += 1;
            }
            let mut ent = [0u8; 32];
            put32(&mut ent, 0, child as u32);
            ent[4..4 + name.len()].copy_from_slice(name.as_bytes());
            data.extend_from_slice(&ent);
        }
        self.write_inode(n, KIND_DIR, &data);
        count
    }
}

/// Fills `region` (the bytes from LBA 2048 to the end of the disk).
pub fn build(region: &mut [u8], root: &Path) -> usize {
    let mtime = std::env::var("SOURCE_DATE_EPOCH").ok().and_then(|s| s.parse().ok()).unwrap_or_else(|| {
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() as u32
    });
    let blocks = region.len() / BLOCK;
    let mut b = Builder { img: region, next_inode: 0, next_block: 0, mtime };
    for _ in 0..DATA_START {
        b.alloc_block();
    }
    b.alloc_inode(); // inode 0 is never used
    let root_ino = b.alloc_inode();
    let files = b.add_dir(root_ino, root);
    let sb = &mut b.img[0..32];
    put32(sb, 0, MAGIC);
    put32(sb, 4, 3); // version
    put32(sb, 8, blocks as u32);
    put32(sb, 12, INODES as u32);
    files
}
