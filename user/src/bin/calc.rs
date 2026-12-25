//! A calculator. Type an expression, or `name = expression` to keep a
//! value; `ans` is the last result. Ctrl+D or `quit` ends it.
//!
//!   > r = 2.5
//!   > pi * r ^ 2
//!   19.634954084936208
//!
//! There is no maths library in a `no_std` program, so the functions
//! below are written out: square root by Newton's method, sine and cosine
//! by their Taylor series after reducing the angle.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{collections::BTreeMap, string::String, vec::Vec};
use user::{print, println};

const PI: f64 = 3.141592653589793;
const E: f64 = 2.718281828459045;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Name(String),
    Op(char),
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_whitespace() {
            i += 1;
        } else if c.is_ascii_digit() || c == '.' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            let n = s[start..i].parse().map_err(|_| alloc::format!("bad number {}", &s[start..i]))?;
            out.push(Tok::Num(n));
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            out.push(Tok::Name(s[start..i].into()));
        } else if "+-*/%^()=,".contains(c) {
            out.push(Tok::Op(c));
            i += 1;
        } else {
            return Err(alloc::format!("unexpected '{}'", c));
        }
    }
    Ok(out)
}

/// A recursive-descent parser that evaluates as it goes.
struct Parser<'a> {
    toks: &'a [Tok],
    pos: usize,
    vars: &'a BTreeMap<String, f64>,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }

    fn eat(&mut self, op: char) -> bool {
        if self.peek() == Some(&Tok::Op(op)) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    // expr := term (('+' | '-') term)*
    fn expr(&mut self) -> Result<f64, String> {
        let mut v = self.term()?;
        loop {
            if self.eat('+') {
                v += self.term()?;
            } else if self.eat('-') {
                v -= self.term()?;
            } else {
                return Ok(v);
            }
        }
    }

    // term := unary (('*' | '/' | '%') unary)*
    fn term(&mut self) -> Result<f64, String> {
        let mut v = self.unary()?;
        loop {
            if self.eat('*') {
                v *= self.unary()?;
            } else if self.eat('/') {
                let d = self.unary()?;
                if d == 0.0 {
                    return Err("division by zero".into());
                }
                v /= d;
            } else if self.eat('%') {
                let d = self.unary()?;
                if d == 0.0 {
                    return Err("division by zero".into());
                }
                v -= d * trunc(v / d);
            } else {
                return Ok(v);
            }
        }
    }

    // unary := '-' unary | power
    fn unary(&mut self) -> Result<f64, String> {
        if self.eat('-') {
            return Ok(-self.unary()?);
        }
        self.power()
    }

    // power := atom ('^' unary)?   (right-associative)
    fn power(&mut self) -> Result<f64, String> {
        let base = self.atom()?;
        if self.eat('^') {
            let e = self.unary()?;
            return pow(base, e);
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<f64, String> {
        match self.toks.get(self.pos).cloned() {
            Some(Tok::Num(n)) => {
                self.pos += 1;
                Ok(n)
            }
            Some(Tok::Op('(')) => {
                self.pos += 1;
                let v = self.expr()?;
                if !self.eat(')') {
                    return Err("missing )".into());
                }
                Ok(v)
            }
            Some(Tok::Name(name)) => {
                self.pos += 1;
                if self.eat('(') {
                    let x = self.expr()?;
                    if !self.eat(')') {
                        return Err("missing )".into());
                    }
                    return call(&name, x);
                }
                match name.as_str() {
                    "pi" => Ok(PI),
                    "e" => Ok(E),
                    _ => self.vars.get(&name).copied().ok_or_else(|| alloc::format!("{} is not set", name)),
                }
            }
            Some(t) => Err(alloc::format!("unexpected {:?}", t)),
            None => Err("expression ends too soon".into()),
        }
    }
}

fn trunc(x: f64) -> f64 {
    if fabs(x) < 9.0e15 { (x as i64) as f64 } else { x }
}

fn fabs(x: f64) -> f64 {
    if x < 0.0 { -x } else { x }
}

fn floor(x: f64) -> f64 {
    let t = trunc(x);
    if t > x { t - 1.0 } else { t }
}

fn sqrt(x: f64) -> Result<f64, String> {
    if x < 0.0 {
        return Err("square root of a negative number".into());
    }
    if x == 0.0 {
        return Ok(0.0);
    }
    let mut g = if x > 1.0 { x / 2.0 } else { 1.0 };
    for _ in 0..60 {
        let next = 0.5 * (g + x / g);
        if next == g {
            break;
        }
        g = next;
    }
    Ok(g)
}

/// Sine by its Taylor series, after bringing x into [-pi, pi].
fn sin(x: f64) -> f64 {
    let x = x - 2.0 * PI * floor((x + PI) / (2.0 * PI));
    let (mut term, mut sum) = (x, x);
    for n in 1..20 {
        term *= -x * x / ((2 * n) as f64 * (2 * n + 1) as f64);
        sum += term;
    }
    sum
}

fn pow(b: f64, e: f64) -> Result<f64, String> {
    if trunc(e) != e || fabs(e) > 1024.0 {
        return Err("only whole powers up to 1024".into());
    }
    let (mut r, mut base, mut n) = (1.0, b, fabs(e) as u32);
    while n > 0 {
        if n & 1 == 1 {
            r *= base;
        }
        base *= base;
        n >>= 1;
    }
    Ok(if e < 0.0 { 1.0 / r } else { r })
}

fn call(f: &str, x: f64) -> Result<f64, String> {
    match f {
        "sqrt" => sqrt(x),
        "abs" => Ok(fabs(x)),
        "floor" => Ok(floor(x)),
        "sin" => Ok(sin(x)),
        "cos" => Ok(sin(x + PI / 2.0)),
        _ => Err(alloc::format!("no function {}", f)),
    }
}

/// Prints a result to 12 significant digits, so 0.1 + 0.2 shows as 0.3.
fn show(v: f64) {
    if trunc(v) == v && fabs(v) < 1.0e15 {
        println!("{}", v as i64);
        return;
    }
    let mut digits = 11i32;
    let mut m = fabs(v);
    while m >= 10.0 && digits > 0 {
        m /= 10.0;
        digits -= 1;
    }
    let s = alloc::format!("{:.*}", digits.max(0) as usize, v);
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { &s };
    println!("{}", s);
}

fn main() -> i32 {
    println!("calc: + - * / % ^, sqrt abs floor sin cos, pi e, name = value. Ctrl+D quits.");
    let mut vars: BTreeMap<String, f64> = BTreeMap::new();
    let mut stdin = user::Stdin::new();
    loop {
        print!("> ");
        let Some(line) = stdin.line() else { break };
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line == "quit" || line == "exit" {
            break;
        }
        let toks = match lex(line) {
            Ok(t) => t,
            Err(e) => {
                println!("error: {}", e);
                continue;
            }
        };
        // `name = expr` keeps the value under that name.
        let (target, body) = match (&toks.first(), toks.get(1)) {
            (Some(Tok::Name(n)), Some(Tok::Op('='))) => (Some(n.clone()), &toks[2..]),
            _ => (None, &toks[..]),
        };
        let mut p = Parser { toks: body, pos: 0, vars: &vars };
        let result = p.expr().and_then(|v| if p.pos == body.len() { Ok(v) } else { Err("unexpected text after the expression".into()) });
        match result {
            Ok(v) => {
                show(v);
                vars.insert("ans".into(), v);
                if let Some(n) = target {
                    vars.insert(n, v);
                }
            }
            Err(e) => println!("error: {}", e),
        }
    }
    println!("");
    0
}
user::entry!(main);
