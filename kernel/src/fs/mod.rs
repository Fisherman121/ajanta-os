//! AjFS: the Ajanta file system. See layout.rs for the on-disk format.
//!
//! Every change is written through to the disk when its call returns, so
//! nothing is lost if the page is closed. Recently used blocks stay in a
//! small cache. On a version 3 disk each call is one transaction: the
//! blocks it changes are logged to the journal and committed together
//! (see journal.rs), so a reset leaves either all of a change or none.
pub mod layout;
pub mod path;
mod proc;

use crate::drivers::ata;
use crate::sync::Mutex;
use alloc::{boxed::Box, string::String, vec, vec::Vec};
use layout::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Error {
    NotFound,
    NotDir,
    IsDir,
    Exists,
    NotEmpty,
    NoSpace,
    TooBig,
    BadName,
    Io,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter) -> core::fmt::Result {
        f.write_str(match self {
            Error::NotFound => "no such file or directory",
            Error::NotDir => "not a directory",
            Error::IsDir => "is a directory",
            Error::Exists => "already exists",
            Error::NotEmpty => "directory not empty",
            Error::NoSpace => "disk full",
            Error::TooBig => "file too large",
            Error::BadName => "invalid name",
            Error::Io => "disk error",
        })
    }
}

pub type Result<T> = core::result::Result<T, Error>;

pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u32,
    pub mtime: u32,
}

struct Fs {
    blocks: u32,
    cache: Vec<(u32, u32, Box<[u8; BLOCK]>)>, // (block, last use, data)
    clock: u32,
    /// False on a version 2 disk, which has no journal.
    journal: bool,
    /// The first block that holds file data, for fsck.
    data_start: u32,
    tx: Option<journal::Tx>,
}

static FS: Mutex<Option<Fs>> = Mutex::new(None);
const CACHE: usize = 64;

impl Fs {
    fn read_block(&mut self, b: u32) -> Result<[u8; BLOCK]> {
        // A block changed in the open transaction is only in memory until
        // commit, and the cache may have dropped it, so look there first.
        if let Some(d) = self.tx.as_ref().and_then(|t| t.staged(b)) {
            return Ok(*d);
        }
        self.clock += 1;
        let now = self.clock;
        if let Some(e) = self.cache.iter_mut().find(|e| e.0 == b) {
            e.1 = now;
            return Ok(*e.2);
        }
        let mut buf = [0u8; BLOCK];
        ata::read(FS_LBA + b * 2, &mut buf).map_err(|_| Error::Io)?;
        self.remember(b, &buf);
        Ok(buf)
    }

    fn write_block(&mut self, b: u32, data: &[u8; BLOCK]) -> Result<()> {
        if let Some(tx) = self.tx.as_mut() {
            if !tx.is_fresh(b) {
                tx.stage(b, data);
                self.remember(b, data);
                return Ok(());
            }
            // A block allocated in this transaction is reachable only once
            // the transaction commits, so it can go straight to its place:
            // ext3 calls this ordered mode.
        }
        ata::write(FS_LBA + b * 2, data).map_err(|_| Error::Io)?;
        self.remember(b, data);
        Ok(())
    }

    fn remember(&mut self, b: u32, data: &[u8; BLOCK]) {
        self.clock += 1;
        let now = self.clock;
        if let Some(e) = self.cache.iter_mut().find(|e| e.0 == b) {
            *e.2 = *data;
            e.1 = now;
        } else if self.cache.len() < CACHE {
            self.cache.push((b, now, Box::new(*data)));
        } else {
            let lru = self.cache.iter_mut().min_by_key(|e| e.1).unwrap();
            *lru = (b, now, Box::new(*data));
        }
    }

    fn inode(&mut self, n: u32) -> Result<Inode> {
        let per = (BLOCK / INODE_SIZE) as u32;
        let blk = self.read_block(INODE_TABLE + n / per)?;
        let off = (n % per) as usize * INODE_SIZE;
        Ok(Inode::from_bytes(&blk[off..off + INODE_SIZE]))
    }

    fn put_inode(&mut self, n: u32, ino: &Inode) -> Result<()> {
        let per = (BLOCK / INODE_SIZE) as u32;
        let mut blk = self.read_block(INODE_TABLE + n / per)?;
        let off = (n % per) as usize * INODE_SIZE;
        ino.to_bytes(&mut blk[off..off + INODE_SIZE]);
        self.write_block(INODE_TABLE + n / per, &blk)
    }

    /// Finds a clear bit in a bitmap that spans `nblocks` blocks, sets it.
    fn take_bit(&mut self, first: u32, nblocks: u32, limit: u32) -> Result<u32> {
        for bi in 0..nblocks {
            let mut blk = self.read_block(first + bi)?;
            for (i, byte) in blk.iter_mut().enumerate() {
                if *byte != 0xFF {
                    let bit = (!*byte).trailing_zeros();
                    let n = bi * BLOCK as u32 * 8 + i as u32 * 8 + bit;
                    if n >= limit {
                        return Err(Error::NoSpace);
                    }
                    *byte |= 1 << bit;
                    self.write_block(first + bi, &blk)?;
                    return Ok(n);
                }
            }
        }
        Err(Error::NoSpace)
    }

    fn clear_bit(&mut self, first: u32, n: u32) -> Result<()> {
        // Blocks freed in a transaction are released at commit, so the same
        // call can't hand one out again while the old inode on disk still
        // points to it.
        if let Some(tx) = self.tx.as_mut().filter(|_| first == BLOCK_BITMAP) {
            tx.free_later(n);
            return Ok(());
        }
        self.clear_bit_now(first, n)
    }

    fn clear_bit_now(&mut self, first: u32, n: u32) -> Result<()> {
        let per = BLOCK as u32 * 8;
        let mut blk = self.read_block(first + n / per)?;
        let i = (n % per) as usize;
        blk[i / 8] &= !(1 << (i % 8));
        self.write_block(first + n / per, &blk)
    }

    fn alloc_block(&mut self) -> Result<u32> {
        let b = self.take_bit(BLOCK_BITMAP, BLOCK_BITMAP_BLOCKS, self.blocks)?;
        if let Some(tx) = self.tx.as_mut() {
            tx.mark_fresh(b);
        }
        self.write_block(b, &[0; BLOCK])?;
        Ok(b)
    }

    fn table(&mut self, b: u32) -> Result<Vec<u32>> {
        let blk = self.read_block(b)?;
        Ok(blk.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect())
    }

    /// Block numbers holding the file's data, in order.
    fn data_blocks(&mut self, ino: &Inode) -> Result<Vec<u32>> {
        let n = (ino.size as usize).div_ceil(BLOCK);
        let mut out: Vec<u32> = ino.direct.iter().copied().take(n.min(DIRECT)).collect();
        if n > DIRECT {
            out.extend(self.table(ino.indirect)?.into_iter().take(n - DIRECT));
        }
        if n > DIRECT + PER_INDIRECT {
            let mut left = n - DIRECT - PER_INDIRECT;
            for t in self.table(ino.double)? {
                if left == 0 { break }
                let take = left.min(PER_INDIRECT);
                out.extend(self.table(t)?.into_iter().take(take));
                left -= take;
            }
        }
        Ok(out)
    }

    /// The indirect blocks themselves (not data), so they can be freed.
    fn meta_blocks(&mut self, ino: &Inode) -> Result<Vec<u32>> {
        let n = (ino.size as usize).div_ceil(BLOCK);
        let mut out = Vec::new();
        if n > DIRECT {
            out.push(ino.indirect);
        }
        if n > DIRECT + PER_INDIRECT {
            out.push(ino.double);
            let tables = (n - DIRECT - PER_INDIRECT).div_ceil(PER_INDIRECT);
            out.extend(self.table(ino.double)?.into_iter().take(tables));
        }
        Ok(out)
    }

    fn write_table(&mut self, entries: &[u32]) -> Result<u32> {
        let mut buf = [0u8; BLOCK];
        for (i, e) in entries.iter().enumerate() {
            buf[i * 4..i * 4 + 4].copy_from_slice(&e.to_le_bytes());
        }
        let b = self.alloc_block()?;
        self.write_block(b, &buf)?;
        Ok(b)
    }

    fn read_inode_data(&mut self, ino: &Inode) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(ino.size as usize);
        for b in self.data_blocks(ino)? {
            out.extend_from_slice(&self.read_block(b)?);
        }
        out.truncate(ino.size as usize);
        Ok(out)
    }

    /// Replaces the contents of inode `n` with `data`.
    fn write_inode_data(&mut self, n: u32, data: &[u8]) -> Result<()> {
        if data.len() > MAX_FILE {
            return Err(Error::TooBig);
        }
        let mut ino = self.inode(n)?;
        self.free_data(&mut ino)?;
        let nblocks = data.len().div_ceil(BLOCK);
        let mut blocks = Vec::with_capacity(nblocks);
        for i in 0..nblocks {
            let b = self.alloc_block()?;
            let mut buf = [0u8; BLOCK];
            let chunk = &data[i * BLOCK..data.len().min((i + 1) * BLOCK)];
            buf[..chunk.len()].copy_from_slice(chunk);
            self.write_block(b, &buf)?;
            blocks.push(b);
        }
        for (i, b) in blocks.iter().take(DIRECT).enumerate() {
            ino.direct[i] = *b;
        }
        if nblocks > DIRECT {
            let end = nblocks.min(DIRECT + PER_INDIRECT);
            ino.indirect = self.write_table(&blocks[DIRECT..end])?;
        }
        if nblocks > DIRECT + PER_INDIRECT {
            let mut tables = Vec::new();
            for chunk in blocks[DIRECT + PER_INDIRECT..].chunks(PER_INDIRECT) {
                tables.push(self.write_table(chunk)?);
            }
            ino.double = self.write_table(&tables)?;
        }
        ino.size = data.len() as u32;
        ino.mtime = crate::drivers::rtc::now().to_unix();
        self.put_inode(n, &ino)
    }

    fn free_data(&mut self, ino: &mut Inode) -> Result<()> {
        let mut all = self.data_blocks(ino)?;
        all.extend(self.meta_blocks(ino)?);
        for b in all {
            self.clear_bit(BLOCK_BITMAP, b)?;
        }
        ino.size = 0;
        ino.direct = [0; DIRECT];
        ino.indirect = 0;
        ino.double = 0;
        Ok(())
    }
}

mod check;
mod journal;
mod ops;
pub use check::{fsck, half_create};
pub use journal::crash_test;
pub use ops::*;

/// Reads the superblock and makes the file system available.
pub fn mount() -> Result<()> {
    let mut sb = [0u8; BLOCK];
    ata::read(FS_LBA, &mut sb).map_err(|_| Error::Io)?;
    let u = |o: usize| u32::from_le_bytes(sb[o..o + 4].try_into().unwrap());
    if u(0) != MAGIC || !(2..=VERSION).contains(&u(4)) {
        return Err(Error::NotFound);
    }
    let journal = u(4) >= 3;
    let mut fs = Fs { blocks: u(8), cache: vec![], clock: 0, journal, data_start: if journal { DATA_START } else { JOURNAL }, tx: None };
    if journal {
        match fs.replay()? {
            0 => {}
            n => kprintln!("[ ok ] fs: replayed {} blocks from the journal", n),
        }
    } else {
        kprintln!("[warn] fs: version 2 disk, mounted without a journal");
    }
    *FS.lock() = Some(fs);
    let (used, total) = usage();
    kprintln!("[ ok ] fs: AjFS mounted, {} of {} KiB used", used, total);
    Ok(())
}
