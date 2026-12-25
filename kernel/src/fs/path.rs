//! Path helpers. Paths in the kernel are absolute and normalised.
use alloc::{string::String, vec::Vec};

/// Joins `p` onto `cwd` (unless `p` is absolute) and resolves "." and "..".
pub fn resolve(cwd: &str, p: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let full = if p.starts_with('/') { p } else { cwd };
    let iter = full.split('/').chain(if p.starts_with('/') { "" } else { p }.split('/'));
    for part in iter {
        match part {
            "" | "." => {}
            ".." => { parts.pop(); }
            x => parts.push(x),
        }
    }
    let mut out = String::from("/");
    out.push_str(&parts.join("/"));
    out
}

/// Splits "/a/b/c" into ("/a/b", "c").
pub fn split(p: &str) -> (&str, &str) {
    match p.rfind('/') {
        Some(0) => ("/", &p[1..]),
        Some(i) => (&p[..i], &p[i + 1..]),
        None => ("/", p),
    }
}
