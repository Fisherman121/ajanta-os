//! /proc: files that are made when they are read, from the kernel's own
//! state, so `cat /proc/meminfo` or `ls /proc` work like on Linux. Nothing
//! here is on disk, and every file is read-only.
use super::{Entry, Error, Result};
use alloc::{format, string::String, vec::Vec};

pub fn handles(p: &str) -> bool {
    p == "/proc" || p.starts_with("/proc/")
}

fn parts(p: &str) -> Vec<&str> {
    p.split('/').filter(|s| !s.is_empty()).skip(1).collect()
}

/// A task by its id, or `self` for the one reading.
fn task(id: &str) -> Option<crate::task::Info> {
    let id: u32 = if id == "self" { crate::task::current_id() } else { id.parse().ok()? };
    crate::task::list().into_iter().find(|t| t.id == id && t.state != crate::task::State::Dead)
}

fn file(name: &str, size: usize) -> Entry {
    Entry { name: name.into(), is_dir: false, size: size as u32, mtime: 0 }
}

fn dir(name: &str) -> Entry {
    Entry { name: name.into(), is_dir: true, size: 0, mtime: 0 }
}

pub fn read(p: &str) -> Result<Vec<u8>> {
    let text = match parts(p).as_slice() {
        [] => return Err(Error::IsDir),
        ["meminfo"] => {
            let (free, total) = crate::mm::frame::stats();
            format!("MemTotal: {} kB\nMemFree:  {} kB\nMemUsed:  {} kB\n", total * 4, free * 4, (total - free) * 4)
        }
        ["uptime"] => {
            let ms = crate::time::uptime_ms();
            format!("{}.{:02}\n", ms / 1000, ms % 1000 / 10)
        }
        ["cpuinfo"] => {
            let v = crate::arch::cpu_vendor();
            format!("vendor_id: {}\nmodel: 32-bit x86, as v86 emulates it\n", core::str::from_utf8(&v).unwrap_or("?"))
        }
        ["version"] => String::from("Ajanta 0.1, a 32-bit kernel written in Rust\n"),
        [id] if task(id).is_some() => return Err(Error::IsDir),
        [id, "status"] => {
            let t = task(id).ok_or(Error::NotFound)?;
            let pages = crate::task::user_pages(t.id);
            let mut s = format!("Name:  {}\nPid:   {}\nState: {:?}\nNice:  {}\nCPU:   {} ms\n", t.name, t.id, t.state, t.nice, t.cpu_ticks * 10);
            s += &match pages {
                Some(n) => format!("Mode:  user, {} KiB mapped\nFile:  {} pages read in by mmap\n", n * 4, crate::task::file_pages(t.id)),
                None => String::from("Mode:  kernel\n"),
            };
            s
        }
        [id, "maps"] => {
            let t = task(id).ok_or(Error::NotFound)?;
            crate::process::maps(t.id).ok_or(Error::NotFound)?
        }
        _ => return Err(Error::NotFound),
    };
    Ok(text.into_bytes())
}

pub fn list(p: &str) -> Result<Vec<Entry>> {
    match parts(p).as_slice() {
        [] => {
            let mut out: Vec<Entry> = crate::task::list()
                .into_iter()
                .filter(|t| t.state != crate::task::State::Dead)
                .map(|t| dir(&format!("{}", t.id)))
                .collect();
            out.push(dir("self"));
            for f in ["cpuinfo", "meminfo", "uptime", "version"] {
                let n = read(&format!("/proc/{}", f)).map(|d| d.len()).unwrap_or(0);
                out.push(file(f, n));
            }
            Ok(out)
        }
        [id] if task(id).is_some() => {
            let size = |f: &str| read(&format!("/proc/{}/{}", id, f)).map(|d| d.len()).unwrap_or(0);
            let mut out = alloc::vec![file("status", size("status"))];
            if read(&format!("/proc/{}/maps", id)).is_ok() {
                out.push(file("maps", size("maps")));
            }
            Ok(out)
        }
        [_] => Err(if read(p).is_ok() { Error::NotDir } else { Error::NotFound }),
        _ => Err(Error::NotFound),
    }
}

pub fn is_dir(p: &str) -> bool {
    match parts(p).as_slice() {
        [] => true,
        [id] => task(id).is_some(),
        _ => false,
    }
}

pub fn exists(p: &str) -> bool {
    is_dir(p) || read(p).is_ok()
}
