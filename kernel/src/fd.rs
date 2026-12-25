//! File descriptors for user programs.
//!
//! Each process has a table of open files, numbered from 0. A file is one
//! of: the console (the terminal's pipe), a file on disk, or one end of a
//! pipe between processes. fork copies the table, so both processes share
//! the same open files, and exec keeps it, which is how a shell connects
//! programs: it sets up descriptors 0 and 1 in the child before exec.
use crate::sync::IrqLock;
use alloc::{collections::VecDeque, string::String, sync::Arc, vec::Vec};

pub type Table = Vec<Option<Arc<File>>>;

pub enum File {
    /// Reads the terminal's input, writes to what the terminal shows.
    Console,
    Disk(IrqLock<DiskFile>),
    PipeRead(Reader),
    PipeWrite(Writer),
    /// A TCP connection: read takes what has arrived, write sends.
    Socket(Socket),
}

pub struct Socket(u32);

impl Drop for Socket {
    fn drop(&mut self) {
        crate::net::tcp::close(self.0);
    }
}

/// Resolves `host`, connects to `port` and wraps the connection as a file.
pub fn connect(host: &str, port: u16) -> Result<Arc<File>, i32> {
    let ip = crate::net::dns::resolve(host).map_err(|_| -2)?; // ENOENT: no such host
    let id = crate::net::tcp::connect(ip, port).map_err(|_| -111)?; // ECONNREFUSED
    Ok(Arc::new(File::Socket(Socket(id))))
}

/// A disk file is read whole when opened and written back when closed.
/// That keeps file system calls, which can sleep, out of the paths that
/// run with interrupts off.
pub struct DiskFile {
    path: String,
    data: Vec<u8>,
    pos: usize,
    writable: bool,
    dirty: bool,
}

/// A pipe's buffer, with counts of the ends still open. A reader sees the
/// end of input once the buffer is empty and no writer is left.
pub struct Chan {
    state: IrqLock<ChanState>,
}

struct ChanState {
    buf: VecDeque<u8>,
    readers: usize,
    writers: usize,
    /// Tasks sleeping on this pipe: a reader waiting for data and a writer
    /// waiting for room. The other side wakes them, so a pipe doesn't wait
    /// a polling interval each time it empties.
    sleeping_reader: u32,
    sleeping_writer: u32,
}

impl ChanState {
    fn wake_reader(&mut self) {
        crate::task::wake(core::mem::take(&mut self.sleeping_reader));
    }

    fn wake_writer(&mut self) {
        crate::task::wake(core::mem::take(&mut self.sleeping_writer));
    }
}

/// Sleeps until woken, with interrupts already off since the caller's
/// check, so a wake that comes after the check can't be missed. The
/// timeout is only a backstop.
fn sleep_on(flags: u32) {
    crate::task::sleep_ms(10);
    crate::arch::irq_restore(flags);
}

pub struct Reader(Arc<Chan>);
pub struct Writer(Arc<Chan>);

impl Drop for Reader {
    fn drop(&mut self) {
        let mut s = self.0.state.lock();
        s.readers -= 1;
        s.wake_writer(); // a blocked writer now gets EPIPE
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let mut s = self.0.state.lock();
        s.writers -= 1;
        s.wake_reader(); // a blocked reader now sees the end
    }
}

const PIPE_MAX: usize = 64 << 10;
pub const EBADF: i32 = -9;
const EPIPE: i32 = -32;

pub fn console_table() -> Table {
    let c = Arc::new(File::Console);
    alloc::vec![Some(c.clone()), Some(c.clone()), Some(c)]
}

pub fn pipe() -> (Arc<File>, Arc<File>) {
    let chan = Arc::new(Chan { state: IrqLock::new(ChanState { buf: VecDeque::new(), readers: 1, writers: 1, sleeping_reader: 0, sleeping_writer: 0 }) });
    (Arc::new(File::PipeRead(Reader(chan.clone()))), Arc::new(File::PipeWrite(Writer(chan))))
}

/// Opens a disk file. Mode 0 reads, 1 creates or truncates for writing,
/// 2 appends.
pub fn open(path: &str, mode: u32) -> Result<Arc<File>, i32> {
    if crate::fs::is_dir(path) {
        return Err(-21); // EISDIR
    }
    let data = match (mode, crate::fs::read(path)) {
        (1, _) => Vec::new(),
        (_, Ok(d)) => d,
        (2, Err(_)) => Vec::new(),
        (_, Err(_)) => return Err(-2), // ENOENT
    };
    if mode == 1 && crate::fs::write(path, b"").is_err() {
        return Err(-2);
    }
    let pos = if mode == 2 { data.len() } else { 0 };
    let f = DiskFile { path: path.into(), data, pos, writable: mode != 0, dirty: false };
    Ok(Arc::new(File::Disk(IrqLock::new(f))))
}

impl File {
    /// Reads up to `out.len()` bytes, waiting if a pipe or the console has
    /// nothing yet. Returns 0 at the end of the input.
    pub fn read(&self, out: &mut [u8]) -> i32 {
        loop {
            match self {
                File::Console => {
                    let Some(pipe) = crate::task::current_pipe() else { return 0 };
                    let mut q = pipe.lock();
                    if !q.input.is_empty() {
                        return take(&mut q.input, out);
                    }
                    if q.eof {
                        return 0;
                    }
                }
                File::PipeRead(Reader(chan)) => {
                    let flags = crate::arch::irq_save();
                    let mut s = chan.state.lock();
                    if !s.buf.is_empty() || s.writers == 0 {
                        let n = take(&mut s.buf, out);
                        s.wake_writer();
                        drop(s);
                        crate::arch::irq_restore(flags);
                        return n;
                    }
                    if crate::task::signal_pending() {
                        drop(s);
                        crate::arch::irq_restore(flags);
                        return -4; // EINTR: let the handler run
                    }
                    s.sleeping_reader = crate::task::current_id();
                    drop(s);
                    sleep_on(flags);
                    continue;
                }
                File::Disk(d) => {
                    let mut d = d.lock();
                    let n = out.len().min(d.data.len().saturating_sub(d.pos));
                    out[..n].copy_from_slice(&d.data[d.pos..d.pos + n]);
                    d.pos += n;
                    return n as i32;
                }
                File::Socket(Socket(id)) => {
                    if let Some(n) = crate::net::tcp::read_some(*id, out) {
                        return n as i32;
                    }
                }
                File::PipeWrite(_) => return EBADF,
            }
            if crate::task::signal_pending() {
                return -4; // EINTR: let the handler run
            }
            crate::task::sleep_ms(10);
        }
    }

    pub fn write(&self, data: &[u8]) -> i32 {
        match self {
            File::Console => match crate::task::current_pipe() {
                Some(pipe) => pipe.lock().text.push_str(&String::from_utf8_lossy(data)),
                None => crate::log::print(format_args!("{}", String::from_utf8_lossy(data))),
            },
            File::PipeWrite(Writer(chan)) => {
                // Wait while the pipe is full, so a fast writer cannot use
                // up memory ahead of a slow reader.
                loop {
                    let flags = crate::arch::irq_save();
                    let mut s = chan.state.lock();
                    if s.readers == 0 {
                        drop(s);
                        crate::arch::irq_restore(flags);
                        return EPIPE;
                    }
                    if s.buf.len() < PIPE_MAX {
                        s.buf.extend(data);
                        s.wake_reader();
                        drop(s);
                        crate::arch::irq_restore(flags);
                        break;
                    }
                    s.sleeping_writer = crate::task::current_id();
                    drop(s);
                    sleep_on(flags);
                }
            }
            File::Disk(d) => {
                let mut d = d.lock();
                if !d.writable {
                    return EBADF;
                }
                let pos = d.pos;
                let end = pos + data.len();
                if d.data.len() < end {
                    d.data.resize(end, 0);
                }
                d.data[pos..end].copy_from_slice(data);
                d.pos = end;
                d.dirty = true;
            }
            File::Socket(Socket(id)) => {
                if crate::net::tcp::send(*id, data).is_err() {
                    return EPIPE;
                }
            }
            File::PipeRead(_) => return EBADF,
        }
        data.len() as i32
    }

    /// Writes a changed disk file back. Called on close and at exit, from
    /// a system call, where file system calls may sleep.
    pub fn flush(&self) {
        if let File::Disk(d) = self {
            let (path, data) = {
                let mut d = d.lock();
                if !d.dirty {
                    return;
                }
                d.dirty = false;
                (d.path.clone(), d.data.clone())
            };
            let _ = crate::fs::write(&path, &data);
        }
    }
}

fn take(q: &mut VecDeque<u8>, out: &mut [u8]) -> i32 {
    let n = out.len().min(q.len());
    for (o, b) in out.iter_mut().zip(q.drain(..n)) {
        *o = b;
    }
    n as i32
}

/// The open file behind descriptor `fd` of the running process.
pub fn get(fd: u32) -> Option<Arc<File>> {
    crate::task::with_fds(|t| t.get(fd as usize).cloned().flatten()).flatten()
}

/// Puts `file` in the lowest free descriptor and returns its number.
pub fn install(file: Arc<File>) -> i32 {
    crate::task::with_fds(|t| {
        let i = t.iter().position(|f| f.is_none()).unwrap_or(t.len());
        if i == t.len() {
            t.push(None);
        }
        t[i] = Some(file);
        i as i32
    })
    .unwrap_or(EBADF)
}

pub fn close(fd: u32) -> i32 {
    let f = crate::task::with_fds(|t| t.get_mut(fd as usize).and_then(|f| f.take())).flatten();
    match f {
        Some(f) => {
            f.flush();
            0
        }
        None => EBADF,
    }
}

/// Makes `new` refer to the same open file as `old`.
pub fn dup2(old: u32, new: u32) -> i32 {
    let Some(f) = get(old) else { return EBADF };
    if new > 255 {
        return EBADF;
    }
    let prev = crate::task::with_fds(|t| {
        if t.len() <= new as usize {
            t.resize(new as usize + 1, None);
        }
        t[new as usize].replace(f)
    })
    .flatten();
    if let Some(p) = prev {
        p.flush();
    }
    new as i32
}

/// Closes every descriptor of the running process, writing files back.
pub fn close_all() {
    let table = crate::task::with_fds(core::mem::take).unwrap_or_default();
    for f in table.into_iter().flatten() {
        f.flush();
    }
}
