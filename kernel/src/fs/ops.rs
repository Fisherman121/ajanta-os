//! Directory handling and the public file system calls.
use super::layout::*;
use super::{path, proc, Entry, Error, Fs, Result, FS};
use alloc::{string::String, vec::Vec};

fn name_of(e: &[u8]) -> &str {
    let raw = &e[4..DIRENT];
    let len = raw.iter().position(|&c| c == 0).unwrap_or(raw.len());
    core::str::from_utf8(&raw[..len]).unwrap_or("?")
}

fn ino_of(e: &[u8]) -> u32 {
    u32::from_le_bytes([e[0], e[1], e[2], e[3]])
}

impl Fs {
    fn lookup(&mut self, dir: u32, name: &str) -> Result<Option<u32>> {
        let ino = self.inode(dir)?;
        if ino.kind != KIND_DIR {
            return Err(Error::NotDir);
        }
        let data = self.read_inode_data(&ino)?;
        Ok(data.chunks(DIRENT).find(|e| ino_of(e) != 0 && name_of(e) == name).map(ino_of))
    }

    fn walk(&mut self, p: &str) -> Result<u32> {
        let mut cur = ROOT;
        for part in p.split('/').filter(|s| !s.is_empty()) {
            cur = self.lookup(cur, part)?.ok_or(Error::NotFound)?;
        }
        Ok(cur)
    }

    fn add_entry(&mut self, dir: u32, name: &str, child: u32) -> Result<()> {
        let ino = self.inode(dir)?;
        let mut data = self.read_inode_data(&ino)?;
        let mut ent = [0u8; DIRENT];
        ent[..4].copy_from_slice(&child.to_le_bytes());
        ent[4..4 + name.len()].copy_from_slice(name.as_bytes());
        match data.chunks(DIRENT).position(|e| ino_of(e) == 0) {
            Some(i) => data[i * DIRENT..(i + 1) * DIRENT].copy_from_slice(&ent),
            None => data.extend_from_slice(&ent),
        }
        self.write_inode_data(dir, &data)
    }

    fn remove_entry(&mut self, dir: u32, name: &str) -> Result<()> {
        let ino = self.inode(dir)?;
        let mut data = self.read_inode_data(&ino)?;
        let i = data.chunks(DIRENT).position(|e| ino_of(e) != 0 && name_of(e) == name)
            .ok_or(Error::NotFound)?;
        data[i * DIRENT..(i + 1) * DIRENT].fill(0);
        self.write_inode_data(dir, &data)
    }

    fn create(&mut self, p: &str, kind: u16) -> Result<u32> {
        let (parent, name) = path::split(p);
        if name.is_empty() || name.len() > NAME_MAX || name.contains('/') {
            return Err(Error::BadName);
        }
        let dir = self.walk(parent)?;
        if self.lookup(dir, name)?.is_some() {
            return Err(Error::Exists);
        }
        let n = self.take_bit(INODE_BITMAP, 1, INODES)?;
        let ino = Inode { kind, links: 1, mtime: crate::drivers::rtc::now().to_unix(), ..Default::default() };
        self.put_inode(n, &ino)?;
        self.add_entry(dir, name, n)?;
        Ok(n)
    }
}

pub(super) fn with<T>(f: impl FnOnce(&mut Fs) -> Result<T>) -> Result<T> {
    let mut g = FS.lock();
    let Some(fs) = g.as_mut() else { return Err(Error::Io) };
    // Each call is one transaction; see journal.rs.
    fs.begin();
    match f(fs) {
        Ok(v) => fs.commit().map(|_| v),
        Err(e) => {
            fs.abort();
            Err(e)
        }
    }
}

pub fn read(p: &str) -> Result<Vec<u8>> {
    if proc::handles(p) {
        return proc::read(p);
    }
    with(|fs| {
        let ino = { let n = fs.walk(p)?; fs.inode(n)? };
        if ino.kind == KIND_DIR {
            return Err(Error::IsDir);
        }
        fs.read_inode_data(&ino)
    })
}

/// Reads up to `len` bytes at `off`, touching only the blocks that hold
/// them. Returns the bytes and the file's whole size.
pub fn read_range(p: &str, off: usize, len: usize) -> Result<(Vec<u8>, usize)> {
    with(|fs| {
        let ino = { let n = fs.walk(p)?; fs.inode(n)? };
        if ino.kind == KIND_DIR {
            return Err(Error::IsDir);
        }
        let size = ino.size as usize;
        let end = (off + len).min(size);
        let mut out = Vec::new();
        if off < end {
            let blocks = fs.data_blocks(&ino)?;
            for bi in off / BLOCK..end.div_ceil(BLOCK) {
                let blk = fs.read_block(blocks[bi])?;
                let (a, b) = ((off.max(bi * BLOCK)) - bi * BLOCK, end.min((bi + 1) * BLOCK) - bi * BLOCK);
                out.extend_from_slice(&blk[a..b]);
            }
        }
        Ok((out, size))
    })
}

pub fn read_to_string(p: &str) -> Result<String> {
    read(p).map(|b| String::from_utf8_lossy(&b).into_owned())
}

/// Creates the file if needed and replaces its contents.
pub fn write(p: &str, data: &[u8]) -> Result<()> {
    if proc::handles(p) {
        return Err(Error::BadName); // read-only
    }
    with(|fs| {
        let n = match fs.walk(p) {
            Ok(n) => n,
            Err(Error::NotFound) => fs.create(p, KIND_FILE)?,
            Err(e) => return Err(e),
        };
        if fs.inode(n)?.kind == KIND_DIR {
            return Err(Error::IsDir);
        }
        fs.write_inode_data(n, data)
    })
}

pub fn append(p: &str, data: &[u8]) -> Result<()> {
    let mut old = match read(p) {
        Ok(v) => v,
        Err(Error::NotFound) => Vec::new(),
        Err(e) => return Err(e),
    };
    old.extend_from_slice(data);
    write(p, &old)
}

pub fn mkdir(p: &str) -> Result<()> {
    if proc::handles(p) {
        return Err(Error::BadName);
    }
    with(|fs| fs.create(p, KIND_DIR).map(|_| ()))
}

pub fn is_dir(p: &str) -> bool {
    if proc::handles(p) {
        return proc::is_dir(p);
    }
    with(|fs| Ok({ let n = fs.walk(p)?; fs.inode(n)? }.kind == KIND_DIR)).unwrap_or(false)
}

pub fn exists(p: &str) -> bool {
    if proc::handles(p) {
        return proc::exists(p);
    }
    with(|fs| fs.walk(p)).is_ok()
}

pub fn list(p: &str) -> Result<Vec<Entry>> {
    if proc::handles(p) {
        return proc::list(p);
    }
    let mut extra = Vec::new();
    if p == "/" {
        extra.push(Entry { name: "proc".into(), is_dir: true, size: 0, mtime: 0 });
    }
    with(|fs| {
        let ino = { let n = fs.walk(p)?; fs.inode(n)? };
        if ino.kind != KIND_DIR {
            return Err(Error::NotDir);
        }
        let data = fs.read_inode_data(&ino)?;
        let mut out = Vec::new();
        for e in data.chunks(DIRENT).filter(|e| ino_of(e) != 0) {
            let child = fs.inode(ino_of(e))?;
            out.push(Entry { name: name_of(e).into(), is_dir: child.kind == KIND_DIR, size: child.size, mtime: child.mtime });
        }
        out.append(&mut extra);
        out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
        Ok(out)
    })
}

/// Removes a file or an empty directory.
pub fn remove(p: &str) -> Result<()> {
    if proc::handles(p) {
        return Err(Error::BadName);
    }
    with(|fs| {
        let n = fs.walk(p)?;
        if n == ROOT {
            return Err(Error::BadName);
        }
        let mut ino = fs.inode(n)?;
        if ino.kind == KIND_DIR && fs.read_inode_data(&ino)?.chunks(DIRENT).any(|e| ino_of(e) != 0) {
            return Err(Error::NotEmpty);
        }
        let (parent, name) = path::split(p);
        let dir = fs.walk(parent)?;
        fs.remove_entry(dir, name)?;
        fs.free_data(&mut ino)?;
        fs.put_inode(n, &Inode::default())?;
        fs.clear_bit(INODE_BITMAP, n)
    })
}

/// Moves or renames a file or directory.
pub fn rename(from: &str, to: &str) -> Result<()> {
    if proc::handles(from) || proc::handles(to) {
        return Err(Error::BadName);
    }
    if to.starts_with(from) && to.as_bytes().get(from.len()) == Some(&b'/') {
        return Err(Error::BadName); // into itself
    }
    with(|fs| {
        let n = fs.walk(from)?;
        let (tp, tn) = path::split(to);
        if tn.is_empty() || tn.len() > NAME_MAX {
            return Err(Error::BadName);
        }
        let tdir = fs.walk(tp)?;
        if fs.lookup(tdir, tn)?.is_some() {
            return Err(Error::Exists);
        }
        let (fp, fname) = path::split(from);
        let fdir = fs.walk(fp)?;
        fs.remove_entry(fdir, fname)?;
        fs.add_entry(tdir, tn, n)
    })
}

/// (used, total) data blocks of 1 KiB.
pub fn usage() -> (u32, u32) {
    with(|fs| {
        let mut used = 0;
        for i in 0..BLOCK_BITMAP_BLOCKS {
            used += fs.read_block(BLOCK_BITMAP + i)?.iter().map(|b| b.count_ones()).sum::<u32>();
        }
        Ok((used, fs.blocks))
    })
    .unwrap_or((0, 0))
}
