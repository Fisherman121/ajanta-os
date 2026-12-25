//! A small BASIC interpreter. Write a program in Editor, then run
//! `basic file.bas`. Lines start with a number; statements are LET (or a
//! bare assignment), PRINT, INPUT, IF ... THEN, GOTO, GOSUB, RETURN,
//! FOR ... TO ... STEP, NEXT, REM and END. Variables are A to Z and hold
//! 32-bit integers; PRINT also takes "strings", with ; or , between items.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::string::String;
use alloc::vec::Vec;
use alloc::format;
use user::{print, println};

type Res<T> = Result<T, String>;

struct Machine {
    lines: Vec<(u32, String)>,
    vars: [i32; 26],
    gosub: Vec<usize>,
    /// Open FOR loops: variable, limit, step and the line after the FOR.
    fors: Vec<(usize, i32, i32, usize)>,
    stdin: user::Stdin,
    steps: u32,
}

/// A cursor over one statement's text.
struct Cur<'a> {
    s: &'a [u8],
    i: usize,
}

impl<'a> Cur<'a> {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i] == b' ' {
            self.i += 1;
        }
    }
    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.i).copied()
    }
    fn eat(&mut self, c: u8) -> bool {
        if self.peek() == Some(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    /// Takes `word` if it comes next, in any case.
    fn keyword(&mut self, word: &str) -> bool {
        self.ws();
        let w = word.as_bytes();
        let end = self.i + w.len();
        if end <= self.s.len() && self.s[self.i..end].eq_ignore_ascii_case(w) {
            self.i = end;
            true
        } else {
            false
        }
    }
    fn var(&mut self) -> Res<usize> {
        match self.peek() {
            Some(c) if c.is_ascii_alphabetic() => {
                self.i += 1;
                Ok((c.to_ascii_uppercase() - b'A') as usize)
            }
            _ => Err("expected a variable".into()),
        }
    }
    fn done(&mut self) -> bool {
        self.peek().is_none()
    }
}

impl Machine {
    fn expr(&self, c: &mut Cur) -> Res<i32> {
        let a = self.sum(c)?;
        let op = match (c.peek(), c.s.get(c.i + 1).copied()) {
            (Some(b'<'), Some(b'=')) => "<=",
            (Some(b'>'), Some(b'=')) => ">=",
            (Some(b'<'), Some(b'>')) => "<>",
            (Some(b'<'), _) => "<",
            (Some(b'>'), _) => ">",
            (Some(b'='), _) => "=",
            _ => return Ok(a),
        };
        c.i += op.len();
        let b = self.sum(c)?;
        let t = match op {
            "<=" => a <= b,
            ">=" => a >= b,
            "<>" => a != b,
            "<" => a < b,
            ">" => a > b,
            _ => a == b,
        };
        Ok(t as i32)
    }

    fn sum(&self, c: &mut Cur) -> Res<i32> {
        let mut v = self.term(c)?;
        loop {
            if c.eat(b'+') {
                v = v.wrapping_add(self.term(c)?);
            } else if c.eat(b'-') {
                v = v.wrapping_sub(self.term(c)?);
            } else {
                return Ok(v);
            }
        }
    }

    fn term(&self, c: &mut Cur) -> Res<i32> {
        let mut v = self.factor(c)?;
        loop {
            if c.eat(b'*') {
                v = v.wrapping_mul(self.factor(c)?);
            } else if c.eat(b'/') || c.keyword("MOD") {
                let div = c.s[c.i - 1] == b'/';
                let d = self.factor(c)?;
                if d == 0 {
                    return Err("division by zero".into());
                }
                v = if div { v.wrapping_div(d) } else { v.wrapping_rem(d) };
            } else {
                return Ok(v);
            }
        }
    }

    fn factor(&self, c: &mut Cur) -> Res<i32> {
        if c.eat(b'-') {
            return Ok(self.factor(c)?.wrapping_neg());
        }
        if c.eat(b'(') {
            let v = self.expr(c)?;
            return if c.eat(b')') { Ok(v) } else { Err("missing )".into()) };
        }
        if c.keyword("RND(") {
            let n = self.expr(c)?;
            if !c.eat(b')') || n <= 0 {
                return Err("RND needs a positive limit".into());
            }
            let seed = user::uptime_ms().wrapping_mul(2654435761) ^ self.steps.wrapping_mul(40503);
            return Ok((seed % n as u32) as i32);
        }
        match c.peek() {
            Some(d) if d.is_ascii_digit() => {
                let mut v: i32 = 0;
                while let Some(&d) = c.s.get(c.i).filter(|d| d.is_ascii_digit()) {
                    v = v.wrapping_mul(10).wrapping_add((d - b'0') as i32);
                    c.i += 1;
                }
                Ok(v)
            }
            Some(_) => Ok(self.vars[c.var()?]),
            None => Err("expected a value".into()),
        }
    }

    fn line_index(&self, n: i32) -> Res<usize> {
        self.lines.iter().position(|l| l.0 as i32 == n).ok_or_else(|| format!("no line {}", n))
    }

    /// Runs one statement. Returns the line to go to next, or None to stop.
    fn step(&mut self, pc: usize) -> Res<Option<usize>> {
        let text = self.lines[pc].1.clone();
        let mut c = Cur { s: text.as_bytes(), i: 0 };
        let next = Some(pc + 1);
        if c.keyword("REM") || c.done() {
            return Ok(next);
        }
        if c.keyword("END") {
            return Ok(None);
        }
        if c.keyword("PRINT") {
            let mut newline = true;
            while !c.done() {
                newline = true;
                if c.eat(b'"') {
                    let start = c.i;
                    while c.i < c.s.len() && c.s[c.i] != b'"' {
                        c.i += 1;
                    }
                    print!("{}", core::str::from_utf8(&c.s[start..c.i]).unwrap_or(""));
                    c.i += 1;
                } else {
                    print!("{}", self.expr(&mut c)?);
                }
                if c.eat(b';') {
                    newline = false;
                } else if c.eat(b',') {
                    print!(" ");
                    newline = false;
                } else if !c.done() {
                    return Err("expected ; or , in PRINT".into());
                }
            }
            if newline {
                println!("");
            }
            return Ok(next);
        }
        if c.keyword("INPUT") {
            let v = c.var()?;
            print!("? ");
            let line = self.stdin.line().ok_or("no more input")?;
            self.vars[v] = line.trim().parse().map_err(|_| format!("not a number: {}", line.trim()))?;
            return Ok(next);
        }
        if c.keyword("IF") {
            let cond = self.expr(&mut c)?;
            if !c.keyword("THEN") {
                return Err("IF needs THEN".into());
            }
            if cond == 0 {
                return Ok(next);
            }
            // THEN 100 jumps; anything else is a statement on this line.
            if c.peek().is_some_and(|d| d.is_ascii_digit()) {
                return self.line_index(self.expr(&mut c)?).map(Some);
            }
            let rest = String::from_utf8_lossy(&c.s[c.i..]).into_owned();
            let saved = core::mem::replace(&mut self.lines[pc].1, rest);
            let r = self.step(pc);
            self.lines[pc].1 = saved;
            return r;
        }
        if c.keyword("GOTO") {
            return self.line_index(self.expr(&mut c)?).map(Some);
        }
        if c.keyword("GOSUB") {
            let to = self.line_index(self.expr(&mut c)?)?;
            if self.gosub.len() > 200 {
                return Err("too many nested GOSUBs".into());
            }
            self.gosub.push(pc + 1);
            return Ok(Some(to));
        }
        if c.keyword("RETURN") {
            return self.gosub.pop().map(Some).ok_or_else(|| "RETURN without GOSUB".into());
        }
        if c.keyword("FOR") {
            let v = c.var()?;
            if !c.eat(b'=') {
                return Err("FOR needs =".into());
            }
            self.vars[v] = self.expr(&mut c)?;
            if !c.keyword("TO") {
                return Err("FOR needs TO".into());
            }
            let limit = self.expr(&mut c)?;
            let step = if c.keyword("STEP") { self.expr(&mut c)? } else { 1 };
            if step == 0 {
                return Err("STEP 0 never ends".into());
            }
            self.fors.retain(|f| f.0 != v);
            let start = self.vars[v];
            if (step > 0 && start > limit) || (step < 0 && start < limit) {
                // Nothing to do: skip past the matching NEXT.
                let name = (b'A' + v as u8) as char;
                for (k, l) in self.lines.iter().enumerate().skip(pc + 1) {
                    let t = l.1.trim_start().as_bytes();
                    if t.len() > 4 && t[..4].eq_ignore_ascii_case(b"NEXT") && t[4..].trim_ascii().eq_ignore_ascii_case(&[name as u8]) {
                        return Ok(Some(k + 1));
                    }
                }
                return Err("FOR without NEXT".into());
            }
            self.fors.push((v, limit, step, pc + 1));
            return Ok(next);
        }
        if c.keyword("NEXT") {
            let v = c.var()?;
            let Some(k) = self.fors.iter().rposition(|f| f.0 == v) else {
                return Err("NEXT without FOR".into());
            };
            let (_, limit, step, body) = self.fors[k];
            self.vars[v] = self.vars[v].wrapping_add(step);
            let more = if step > 0 { self.vars[v] <= limit } else { self.vars[v] >= limit };
            if more {
                return Ok(Some(body));
            }
            self.fors.truncate(k);
            return Ok(next);
        }
        c.keyword("LET");
        let v = c.var()?;
        if !c.eat(b'=') {
            return Err("unknown statement".into());
        }
        self.vars[v] = self.expr(&mut c)?;
        if !c.done() {
            return Err("unexpected text after the expression".into());
        }
        Ok(next)
    }
}

fn main() -> i32 {
    let Some(path) = user::args().into_iter().find(|a| !a.ends_with("basic")) else {
        println!("usage: basic file.bas");
        return 2;
    };
    let mut buf = alloc::vec![0u8; 64 << 10];
    let n = user::read_file(&path, &mut buf);
    if n < 0 {
        user::eprintln!("basic: cannot read {}", path);
        return 1;
    }
    let src = String::from_utf8_lossy(&buf[..n as usize]).into_owned();
    let mut lines = Vec::new();
    for raw in src.lines() {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let digits = raw.bytes().take_while(|b| b.is_ascii_digit()).count();
        let Ok(num) = raw[..digits].parse::<u32>() else {
            user::eprintln!("basic: line without a number: {}", raw);
            return 1;
        };
        lines.push((num, String::from(raw[digits..].trim())));
    }
    lines.sort_by_key(|l| l.0);
    let mut m = Machine { lines, vars: [0; 26], gosub: Vec::new(), fors: Vec::new(), stdin: user::Stdin::new(), steps: 0 };
    let mut pc = 0;
    while pc < m.lines.len() {
        m.steps = m.steps.wrapping_add(1);
        match m.step(pc) {
            Ok(Some(next)) => pc = next,
            Ok(None) => break,
            Err(e) => {
                user::eprintln!("basic: line {}: {}", m.lines[pc].0, e);
                return 1;
            }
        }
    }
    0
}
user::entry!(main);
