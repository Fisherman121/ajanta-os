//! A write-ahead journal for AjFS metadata.
//!
//! While a file system call runs, blocks it changes are staged in memory
//! instead of written. Blocks it allocates are new, so nothing on disk
//! points at them yet, and they are written straight away. When the call
//! succeeds, `commit`:
//!
//!   1. copies each staged block into a journal slot,
//!   2. writes the journal header: magic, count and where each block goes.
//!      This one write is the commit point.
//!   3. writes each block to its real place,
//!   4. clears the header.
//!
//! A reset before 2 leaves the old state (the new blocks are unreferenced
//! and still free in the bitmap). A reset after 2 is finished at the next
//! mount by `replay`, which does step 3 again: copying a block twice gives
//! the same result, so a replay that is itself cut off can simply run
//! again. If the call fails, the staged blocks are dropped, so a failed
//! call changes nothing.
use super::layout::*;
use super::{Fs, Result};
use crate::drivers::ata;
use alloc::{boxed::Box, vec::Vec};
use core::sync::atomic::{AtomicBool, Ordering};

pub struct Tx {
    staged: Vec<(u32, Box<[u8; BLOCK]>)>,
    fresh: Vec<u32>,
    frees: Vec<u32>,
}

impl Tx {
    pub fn staged(&self, b: u32) -> Option<&[u8; BLOCK]> {
        self.staged.iter().find(|e| e.0 == b).map(|e| &*e.1)
    }

    pub fn stage(&mut self, b: u32, data: &[u8; BLOCK]) {
        match self.staged.iter_mut().find(|e| e.0 == b) {
            Some(e) => *e.1 = *data,
            None => self.staged.push((b, Box::new(*data))),
        }
    }

    pub fn is_fresh(&self, b: u32) -> bool {
        self.fresh.contains(&b)
    }

    pub fn mark_fresh(&mut self, b: u32) {
        self.fresh.push(b);
    }

    pub fn free_later(&mut self, b: u32) {
        self.frees.push(b);
    }
}

/// Set by `fsck --crash-test`: the next commit stops right after its
/// commit point and resets the machine.
static CRASH: AtomicBool = AtomicBool::new(false);

fn raw_write(b: u32, data: &[u8; BLOCK]) -> Result<()> {
    ata::write(FS_LBA + b * 2, data).map_err(|_| super::Error::Io)
}

fn raw_read(b: u32) -> Result<[u8; BLOCK]> {
    let mut buf = [0u8; BLOCK];
    ata::read(FS_LBA + b * 2, &mut buf).map_err(|_| super::Error::Io)?;
    Ok(buf)
}

fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

impl Fs {
    pub(super) fn begin(&mut self) {
        if self.journal {
            self.tx = Some(Tx { staged: Vec::new(), fresh: Vec::new(), frees: Vec::new() });
        }
    }

    pub(super) fn commit(&mut self) -> Result<()> {
        let Some(frees) = self.tx.as_mut().map(|t| core::mem::take(&mut t.frees)) else { return Ok(()) };
        for b in frees {
            self.clear_bit_now(BLOCK_BITMAP, b)?; // staged, as the tx is still open
        }
        let tx = self.tx.take().unwrap();
        if tx.staged.is_empty() {
            return Ok(());
        }
        if tx.staged.len() > JOURNAL_SLOTS as usize {
            // More than the journal holds. No call does this today; write in
            // place rather than fail, and say so.
            kprintln!("[warn] fs: {} blocks is more than the journal holds", tx.staged.len());
            for (b, d) in &tx.staged {
                raw_write(*b, d)?;
            }
            return Ok(());
        }
        for (i, (_, d)) in tx.staged.iter().enumerate() {
            raw_write(JOURNAL + 1 + i as u32, d)?;
        }
        let mut head = [0u8; BLOCK];
        head[0..4].copy_from_slice(&JOURNAL_MAGIC.to_le_bytes());
        head[4..8].copy_from_slice(&(tx.staged.len() as u32).to_le_bytes());
        for (i, (b, _)) in tx.staged.iter().enumerate() {
            head[8 + i * 4..12 + i * 4].copy_from_slice(&b.to_le_bytes());
        }
        raw_write(JOURNAL, &head)?; // the commit point
        if CRASH.swap(false, Ordering::SeqCst) {
            kprintln!("[warn] fs: crash test, resetting after the commit point");
            crate::arch::reboot();
        }
        for (b, d) in &tx.staged {
            raw_write(*b, d)?;
        }
        raw_write(JOURNAL, &[0; BLOCK])
    }

    /// Drops a failed call's changes, including any cached copies of them.
    pub(super) fn abort(&mut self) {
        if let Some(tx) = self.tx.take() {
            self.cache.retain(|e| tx.staged(e.0).is_none());
        }
    }

    /// Finishes a transaction that was committed but not written in place.
    /// Returns how many blocks it copied.
    pub(super) fn replay(&mut self) -> Result<u32> {
        let head = raw_read(JOURNAL)?;
        let n = u32_at(&head, 4);
        if u32_at(&head, 0) != JOURNAL_MAGIC || n == 0 || n > JOURNAL_SLOTS {
            return Ok(0);
        }
        for i in 0..n {
            let target = u32_at(&head, 8 + i as usize * 4);
            if target >= self.blocks {
                continue; // a torn header; the rest is still safe to copy
            }
            raw_write(target, &raw_read(JOURNAL + 1 + i)?)?;
        }
        raw_write(JOURNAL, &[0; BLOCK])?;
        Ok(n)
    }
}

/// Creates `name` with `text` but resets the machine right after the
/// commit point, before anything is written in place. After the reboot the
/// mount replays the journal and the file is there.
pub fn crash_test(name: &str, text: &str) -> Result<()> {
    CRASH.store(true, Ordering::SeqCst);
    let r = super::write(name, text.as_bytes());
    CRASH.store(false, Ordering::SeqCst); // only reached if nothing was committed
    r
}
