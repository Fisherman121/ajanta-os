//! Backtraces for user programs that crash. User programs are built with
//! frame pointers, so each frame starts with the caller's EBP and the
//! return address, and the ELF file on disk still has its symbol table:
//! walking the chain and looking each address up gives function names.
use alloc::{format, string::String, vec::Vec};

struct Sym {
    start: u32,
    size: u32,
    name: String,
}

fn u16_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u16::from_le_bytes(d.get(o..o + 2)?.try_into().ok()?) as u32)
}

fn u32_at(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(d.get(o..o + 4)?.try_into().ok()?))
}

/// The function symbols of an ELF32 file, from its .symtab section.
fn symbols(elf: &[u8]) -> Option<Vec<Sym>> {
    let shoff = u32_at(elf, 0x20)? as usize;
    let shentsize = u16_at(elf, 0x2E)? as usize;
    let shnum = u16_at(elf, 0x30)? as usize;
    let section = |i: usize| -> Option<(u32, usize, usize, usize)> {
        let h = shoff + i * shentsize;
        Some((u32_at(elf, h + 4)?, u32_at(elf, h + 16)? as usize, u32_at(elf, h + 20)? as usize, u32_at(elf, h + 24)? as usize))
    };
    let (_, symoff, symsize, link) = (0..shnum).filter_map(section).find(|s| s.0 == 2)?; // SHT_SYMTAB
    let (_, stroff, strsize, _) = section(link)?;
    let strtab = elf.get(stroff..stroff + strsize)?;
    let mut out = Vec::new();
    for e in elf.get(symoff..symoff + symsize)?.chunks_exact(16) {
        if e[12] & 0xF != 2 {
            continue; // not a function
        }
        let name_at = u32_at(e, 0)? as usize;
        let raw = strtab.get(name_at..)?;
        let raw = &raw[..raw.iter().position(|&b| b == 0).unwrap_or(raw.len())];
        out.push(Sym { start: u32_at(e, 4)?, size: u32_at(e, 8)?, name: demangle(core::str::from_utf8(raw).unwrap_or("?")) });
    }
    Some(out)
}

/// Turns a legacy Rust symbol (`_ZN4user4main17h0123456789abcdefE`) into
/// `user::main`; anything else is returned as it is.
fn demangle(s: &str) -> String {
    if let Some(v0) = s.strip_prefix("_R").and_then(demangle_v0) {
        return v0;
    }
    let Some(mut rest) = s.strip_prefix("_ZN").and_then(|r| r.strip_suffix('E')) else { return s.into() };
    let mut parts: Vec<&str> = Vec::new();
    while !rest.is_empty() {
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        let Ok(n) = rest[..digits].parse::<usize>() else { return s.into() };
        let Some(part) = rest.get(digits..digits + n) else { return s.into() };
        parts.push(part);
        rest = &rest[digits + n..];
    }
    if parts.last().is_some_and(|p| p.len() == 17 && p.starts_with('h')) {
        parts.pop(); // the hash
    }
    parts.join("::").replace("$LT$", "<").replace("$GT$", ">").replace("$u20$", " ").replace("..", "::")
}

/// The simple cases of Rust's v0 mangling: a path of nested names inside
/// a crate, such as `_RNvCs4A20ngNwe3y_5fault4peek` for `fault::peek`.
/// Generic arguments and the rest return None, so the raw name is shown.
fn demangle_v0(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut nested = 0;
    while b.get(i) == Some(&b'N') {
        i += 2; // N and its namespace letter
        nested += 1;
    }
    if b.get(i) != Some(&b'C') {
        return None;
    }
    i += 1;
    let ident = |i: &mut usize| -> Option<String> {
        if b.get(*i) == Some(&b's') {
            *i += b[*i..].iter().position(|&c| c == b'_')? + 1; // disambiguator
        }
        let digits = b[*i..].iter().take_while(|c| c.is_ascii_digit()).count();
        let n: usize = core::str::from_utf8(&b[*i..*i + digits]).ok()?.parse().ok()?;
        *i += digits;
        if b.get(*i) == Some(&b'_') {
            *i += 1;
        }
        let name = core::str::from_utf8(b.get(*i..*i + n)?).ok()?;
        *i += n;
        Some(name.into())
    };
    let mut parts = alloc::vec![ident(&mut i)?];
    for _ in 0..nested {
        parts.push(ident(&mut i)?);
    }
    (i == b.len()).then(|| parts.join("::"))
}

fn describe(syms: &[Sym], addr: u32) -> String {
    match syms.iter().find(|s| addr >= s.start && addr < s.start + s.size.max(1)) {
        Some(s) => format!("{}+{:#x}", s.name, addr - s.start),
        None => format!("{:#010x}", addr),
    }
}

/// The current user program's call chain, starting at `eip` with frame
/// pointer `ebp`, as lines ready to print. Empty if there are no symbols.
pub fn user_backtrace(eip: u32, mut ebp: u32) -> String {
    let name = crate::task::current_name();
    let Ok(elf) = crate::fs::read(&format!("/bin/{}", name)) else { return String::new() };
    let Some(syms) = symbols(&elf) else { return String::new() };
    let mut out = format!("  in {}\n", describe(&syms, eip));
    let readable = |a: u32| {
        (crate::mm::paging::USER_BASE..crate::mm::paging::USER_END - 8).contains(&(a as usize))
            && a & 3 == 0
            && crate::task::with_space(|s| s.is_mapped(a as usize) && s.is_mapped(a as usize + 7)).unwrap_or(false)
    };
    for _ in 0..8 {
        if !readable(ebp) {
            break;
        }
        let (next, ret) = unsafe { (*(ebp as *const u32), *((ebp + 4) as *const u32)) };
        if ret == 0 {
            break;
        }
        out += &format!("  called from {}\n", describe(&syms, ret.wrapping_sub(1)));
        if next <= ebp {
            break; // the chain must go up the stack
        }
        ebp = next;
    }
    out
}
