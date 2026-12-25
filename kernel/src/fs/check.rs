//! fsck for AjFS: walks the tree from the root, works out which inodes and
//! blocks are really in use, and compares that with the two bitmaps.
//!
//! AjFS writes each change straight to disk but in several steps (bitmap,
//! data, inode, directory entry), so a reset between steps can leave a
//! block or inode marked used that nothing points to (a leak), or worse,
//! one in use but marked free, which a later write would hand out twice.
//! With `fix`, the bitmaps are rewritten from what the walk found.
use super::layout::*;
use super::ops::with;
use super::{Fs, Result};
use alloc::{format, string::String, vec, vec::Vec};

pub struct Report {
    pub files: u32,
    pub dirs: u32,
    pub blocks: u32,
    pub problems: Vec<String>,
    pub fixed: bool,
}

struct Walk {
    inodes: Vec<bool>,
    blocks: Vec<bool>,
    files: u32,
    dirs: u32,
    problems: Vec<String>,
}

impl Walk {
    fn claim(&mut self, b: u32, owner: u32) {
        match self.blocks.get_mut(b as usize) {
            None => self.problems.push(format!("inode {} points past the end of the disk (block {})", owner, b)),
            Some(true) => self.problems.push(format!("block {} is used twice (again by inode {})", b, owner)),
            Some(used) => *used = true,
        }
    }
}

impl Fs {
    fn check_tree(&mut self, w: &mut Walk, n: u32, depth: u32) -> Result<()> {
        if depth > 64 {
            w.problems.push(format!("directories nested too deep at inode {}", n));
            return Ok(());
        }
        w.inodes[n as usize] = true;
        let ino = self.inode(n)?;
        for b in self.data_blocks(&ino)?.into_iter().chain(self.meta_blocks(&ino)?) {
            w.claim(b, n);
        }
        match ino.kind {
            KIND_FILE => w.files += 1,
            KIND_DIR => {
                w.dirs += 1;
                for e in self.read_inode_data(&ino)?.chunks(DIRENT) {
                    let child = u32::from_le_bytes([e[0], e[1], e[2], e[3]]);
                    if child == 0 {
                        continue;
                    }
                    if child >= INODES || self.inode(child)?.kind == 0 {
                        w.problems.push(format!("inode {} has an entry for missing inode {}", n, child));
                    } else if w.inodes[child as usize] {
                        w.problems.push(format!("inode {} is linked from more than one place", child));
                    } else {
                        self.check_tree(w, child, depth + 1)?;
                    }
                }
            }
            k => w.problems.push(format!("inode {} has unknown kind {}", n, k)),
        }
        Ok(())
    }

    /// Compares one bitmap with what the walk found. Returns the corrected
    /// bitmap blocks if anything differed.
    fn compare(&mut self, first: u32, nblocks: u32, want: &[bool], what: &str, out: &mut Vec<String>) -> Result<Option<Vec<[u8; BLOCK]>>> {
        let mut fixed = Vec::new();
        let (mut leaked, mut lost) = (0, 0);
        for bi in 0..nblocks {
            let blk = self.read_block(first + bi)?;
            let mut new = blk;
            for (i, byte) in new.iter_mut().enumerate() {
                for bit in 0..8 {
                    let n = (bi as usize * BLOCK + i) * 8 + bit;
                    let Some(&used) = want.get(n) else { continue };
                    let marked = *byte & (1 << bit) != 0;
                    match (marked, used) {
                        (true, false) => leaked += 1,
                        (false, true) => lost += 1,
                        _ => continue,
                    }
                    *byte ^= 1 << bit;
                }
            }
            fixed.push(new);
        }
        let noun = |n: u32| if n == 1 { &what[..what.len() - 1] } else { what };
        if leaked > 0 {
            out.push(format!("{} {} marked used but unreachable (leaked)", leaked, noun(leaked)));
        }
        if lost > 0 {
            out.push(format!("{} {} in use but marked free", lost, noun(lost)));
        }
        Ok((leaked + lost > 0).then_some(fixed))
    }
}

pub fn fsck(fix: bool) -> Result<Report> {
    with(|fs| {
        let mut w = Walk {
            inodes: vec![false; INODES as usize],
            blocks: vec![false; fs.blocks as usize],
            files: 0,
            dirs: 0,
            problems: Vec::new(),
        };
        // The superblock, bitmaps and inode table are always in use, and
        // inode 0 is never handed out.
        let meta = INODE_TABLE + INODES * INODE_SIZE as u32 / BLOCK as u32;
        w.blocks[..meta as usize].fill(true);
        w.inodes[0] = true;
        fs.check_tree(&mut w, ROOT, 0)?;
        let mut problems = core::mem::take(&mut w.problems);
        let inodes = fs.compare(INODE_BITMAP, 1, &w.inodes, "inodes", &mut problems)?;
        let blocks = fs.compare(BLOCK_BITMAP, BLOCK_BITMAP_BLOCKS, &w.blocks, "blocks", &mut problems)?;
        let mut fixed = false;
        if fix {
            for (first, new) in [(INODE_BITMAP, inodes), (BLOCK_BITMAP, blocks)] {
                for (i, blk) in new.into_iter().flatten().enumerate() {
                    fs.write_block(first + i as u32, &blk)?;
                    fixed = true;
                }
            }
        }
        let used = w.blocks.iter().filter(|&&b| b).count() as u32;
        Ok(Report { files: w.files, dirs: w.dirs, blocks: used, problems, fixed })
    })
}

/// Does the first step of creating a file, taking an inode and a block in
/// the bitmaps, and stops there, as a create would if the machine reset
/// after its first disk write. fsck then finds both leaked.
pub fn half_create() -> Result<(u32, u32)> {
    with(|fs| {
        let n = fs.take_bit(INODE_BITMAP, 1, INODES)?;
        let b = fs.take_bit(BLOCK_BITMAP, BLOCK_BITMAP_BLOCKS, fs.blocks)?;
        Ok((n, b))
    })
}
