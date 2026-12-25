//! The command shell behind the Terminal app.
//!
//! A line is split on `|` into stages. Each command reads the previous
//! stage's output as its input and returns text. The last stage may send
//! its output to a file with `>` or `>>`.
use crate::fs::{self, path};
use alloc::{format, string::{String, ToString}, vec::Vec};
use core::fmt::Write;

pub enum Outcome {
    Text(String),
    /// A user program was started. The terminal shows its output, or
    /// writes it to the file given (appending if the flag is set).
    Program(u32, crate::task::PipeRef, Option<(String, bool)>),
    Clear,
    Exit,
}

pub struct Shell {
    pub cwd: String,
    pub history: Vec<String>,
}

type Res = Result<String, String>;

/// Splits a command into words, keeping quoted parts together.
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut any = false;
    for ch in s.chars() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '"') | (None, '\'') => { quote = Some(ch); any = true; }
            (None, ' ') | (None, '\t') => {
                if any || !cur.is_empty() {
                    out.push(core::mem::take(&mut cur));
                    any = false;
                }
            }
            (None, c) => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn size_str(n: u32) -> String {
    if n >= 1024 { format!("{}.{}K", n / 1024, n % 1024 * 10 / 1024) } else { format!("{}", n) }
}

const BUILTINS: &[&str] = &[
    "help", "pwd", "cd", "ls", "cat", "echo", "touch", "mkdir", "rm", "mv", "cp", "hexdump", "head", "wc",
    "grep", "sort", "edit", "history", "ps", "kill", "renice", "spin", "mem", "df", "fsck", "uptime", "date", "uname", "lspci",
    "dmesg", "open", "reboot", "crash", "clear", "exit", "ifconfig", "ping", "host", "wget", "read", "copy",
];

const HELP: &str = "\
Files:    ls [-l] [dir]  cd [dir]  pwd  cat <file>  touch <file>  mkdir <dir>
          rm <path>  mv <from> <to>  cp <from> <to>  hexdump <file>
          df  fsck [-f]  copy <file>
Text:     echo <text>  head [-n N]  wc  grep <word>  sort
System:   ps  kill [-INT] <id>  renice <0-3> <id>  mem  uptime  date  uname
          lspci  dmesg  spin  crash
Network:  ifconfig  ping <host>  host <name>  wget [-O file] <url>
Desktop:  open <app>  edit <file>  read <url>  clear  history  reboot  exit
Pipes:    ls | grep txt | wc        Redirect:  echo hi > note.txt   >> appends
          programs work in pipes too: http example.com | wc
Programs: ls /bin, then run one by name: hello  primes  motd  fault
          calc  memtest  top  bench  mmap  http <url>  uniq (sort | uniq -c)
          games: life  snake  maze
          tests: forktest  threads  sigtest  shmtest
          sh: a user-mode shell with | < > >>, e.g. cat /docs/README.md | wc
          basic: runs BASIC programs, e.g. cd basic, then basic primes.bas
          They run in ring 3 with their own memory. Ctrl+C stops one.
";

impl Shell {
    pub fn new() -> Shell {
        Shell { cwd: "/home/guest".into(), history: Vec::new() }
    }

    fn path(&self, p: &str) -> String {
        path::resolve(&self.cwd, p)
    }

    /// Tab completion for the last word of `input`: commands and programs
    /// for the first word, paths after that. Returns the new input and,
    /// when several names fit, the list to show.
    pub fn complete(&self, input: &str) -> (String, Option<String>) {
        let start = input.rfind(' ').map(|i| i + 1).unwrap_or(0);
        let word = &input[start..];
        let mut names: Vec<String> = Vec::new();
        let (dir_part, prefix) = match word.rfind('/') {
            Some(i) => (&word[..=i], &word[i + 1..]),
            None => ("", word),
        };
        if start == 0 && dir_part.is_empty() {
            names.extend(BUILTINS.iter().map(|s| String::from(*s)));
            if let Ok(bin) = fs::list("/bin") {
                names.extend(bin.into_iter().map(|e| e.name));
            }
        } else if let Ok(entries) = fs::list(&self.path(if dir_part.is_empty() { "." } else { dir_part })) {
            names.extend(entries.into_iter().map(|e| if e.is_dir { e.name + "/" } else { e.name }));
        }
        let mut hits: Vec<String> = names.into_iter().filter(|n| n.starts_with(prefix)).collect();
        hits.sort();
        hits.dedup();
        if hits.is_empty() {
            return (input.into(), None);
        }
        // Extend to the longest prefix all matches share.
        let mut common = hits[0].clone();
        for h in &hits[1..] {
            while !h.starts_with(&common) {
                common.pop();
            }
        }
        let mut out = String::from(&input[..start]);
        out.push_str(dir_part);
        out.push_str(&common);
        if hits.len() == 1 && !common.ends_with('/') {
            out.push(' ');
        }
        let list = (hits.len() > 1).then(|| hits.join("  ") + "\n");
        (out, list)
    }

    pub fn prompt(&self) -> String {
        let shown = self.cwd.strip_prefix("/home/guest").map(|r| format!("~{}", r)).unwrap_or(self.cwd.clone());
        format!("guest@ajanta {}$ ", shown)
    }

    pub fn run(&mut self, line: &str) -> Outcome {
        let line = line.trim();
        if line.is_empty() {
            return Outcome::Text(String::new());
        }
        self.history.push(line.into());
        match line {
            "clear" => return Outcome::Clear,
            "exit" => return Outcome::Exit,
            _ => {}
        }
        let (cmdline, redirect) = match (line.find(">>"), line.find('>')) {
            (Some(i), _) => (&line[..i], Some((line[i + 2..].trim(), true))),
            (None, Some(i)) => (&line[..i], Some((line[i + 1..].trim(), false))),
            _ => (line, None),
        };
        // A program from /bin (or a path) runs as its own user process. As
        // the last stage it runs in the foreground and can read the keyboard;
        // earlier stages run to the end first (see `run_to_end`).
        let (head, last) = match cmdline.rfind('|') {
            Some(i) => (Some(&cmdline[..i]), cmdline[i + 1..].trim()),
            None => (None, cmdline.trim()),
        };
        if let Some(prog) = self.program(last) {
            let input = match head {
                Some(h) => match self.pipeline(h) {
                    Ok(out) => Some(out),
                    Err(e) => return Outcome::Text(e),
                },
                None => None,
            };
            let to = redirect.map(|(f, append)| (self.path(f), append));
            return match crate::process::spawn(&prog, last, input.as_deref(), &self.cwd) {
                Ok((id, pipe)) => Outcome::Program(id, pipe, to),
                Err(e) => Outcome::Text(format!("{}: {}\n", last, e)),
            };
        }
        let out = match self.pipeline(cmdline) {
            Ok(out) => out,
            Err(e) => return Outcome::Text(e),
        };
        if let Some((file, append)) = redirect {
            let p = self.path(file);
            let r = if append { fs::append(&p, out.as_bytes()) } else { fs::write(&p, out.as_bytes()) };
            return Outcome::Text(match r { Ok(()) => String::new(), Err(e) => format!("{}: {}\n", file, e) });
        }
        Outcome::Text(out)
    }

    /// The path of the program a command names, if it is one.
    fn program(&self, cmd: &str) -> Option<String> {
        let first = words(cmd).into_iter().next()?;
        let candidate = if first.contains('/') { self.path(&first) } else { format!("/bin/{}", first) };
        (!BUILTINS.contains(&first.as_str()) && fs::exists(&candidate) && !fs::is_dir(&candidate)).then_some(candidate)
    }

    /// Runs built-in stages joined by `|`, each reading the one before.
    fn pipeline(&mut self, cmdline: &str) -> Result<String, String> {
        let mut input: Option<String> = None;
        for stage in cmdline.split('|') {
            let w = words(stage);
            if w.is_empty() {
                return Err("syntax error near |\n".into());
            }
            if let Some(prog) = self.program(stage) {
                input = Some(self.run_to_end(&prog, stage.trim(), input.as_deref().unwrap_or(""))?);
                continue;
            }
            match self.command(&w, input.as_deref()) {
                Ok(out) => input = Some(out),
                Err(e) => return Err(format!("{}: {}\n", w[0], e)),
            }
        }
        Ok(input.unwrap_or_default())
    }

    /// Runs a program that isn't the last stage: it reads `input` to its
    /// end, and what it writes becomes the next stage's input. The terminal
    /// waits for it, so this suits programs that finish on their own.
    fn run_to_end(&self, prog: &str, cmd: &str, input: &str) -> Result<String, String> {
        let (id, pipe) = crate::process::spawn(prog, cmd, Some(input), &self.cwd).map_err(|e| format!("{}: {}\n", cmd, e))?;
        crate::process::wait(id);
        let out = core::mem::take(&mut pipe.lock().text);
        Ok(out)
    }

    fn command(&mut self, w: &[String], input: Option<&str>) -> Res {
        let arg = |i: usize| w.get(i).map(|s| s.as_str());
        let need = |i: usize| arg(i).ok_or_else(|| String::from("missing argument"));
        let mut o = String::new();
        match w[0].as_str() {
            "help" => o.push_str(HELP),
            "pwd" => { o.push_str(&self.cwd); o.push('\n'); }
            "cd" => {
                let p = self.path(arg(1).unwrap_or("/home/guest"));
                if !fs::is_dir(&p) {
                    return Err(format!("{}: not a directory", p));
                }
                self.cwd = p;
            }
            "ls" => {
                let long = arg(1) == Some("-l");
                let target = self.path(arg(if long { 2 } else { 1 }).unwrap_or("."));
                for e in fs::list(&target).map_err(|e| e.to_string())? {
                    if long {
                        let t = crate::drivers::rtc::DateTime::from_unix(e.mtime);
                        let _ = writeln!(o, "{} {:>7}  {}-{:02}-{:02} {:02}:{:02}  {}{}",
                            if e.is_dir { "d" } else { "-" }, if e.is_dir { "-".into() } else { size_str(e.size) },
                            t.year, t.month, t.day, t.hour, t.minute, e.name, if e.is_dir { "/" } else { "" });
                    } else {
                        let _ = writeln!(o, "{}{}", e.name, if e.is_dir { "/" } else { "" });
                    }
                }
            }
            "cat" => {
                if w.len() == 1 {
                    o.push_str(input.unwrap_or(""));
                }
                for f in &w[1..] {
                    o.push_str(&fs::read_to_string(&self.path(f)).map_err(|e| format!("{}: {}", f, e))?);
                }
            }
            "echo" => { o.push_str(&w[1..].join(" ")); o.push('\n'); }
            "touch" => {
                let p = self.path(need(1)?);
                if !fs::exists(&p) {
                    fs::write(&p, b"").map_err(|e| e.to_string())?;
                }
            }
            "mkdir" => fs::mkdir(&self.path(need(1)?)).map_err(|e| e.to_string())?,
            "rm" => fs::remove(&self.path(need(1)?)).map_err(|e| e.to_string())?,
            "mv" => fs::rename(&self.path(need(1)?), &self.path(need(2)?)).map_err(|e| e.to_string())?,
            "cp" => {
                let data = fs::read(&self.path(need(1)?)).map_err(|e| e.to_string())?;
                fs::write(&self.path(need(2)?), &data).map_err(|e| e.to_string())?;
            }
            "hexdump" => {
                let data = fs::read(&self.path(need(1)?)).map_err(|e| e.to_string())?;
                for (i, chunk) in data.chunks(16).take(64).enumerate() {
                    let _ = write!(o, "{:06x}  ", i * 16);
                    for b in chunk { let _ = write!(o, "{:02x} ", b); }
                    for _ in chunk.len()..16 { o.push_str("   "); }
                    for &b in chunk { o.push(if (32..127).contains(&b) { b as char } else { '.' }); }
                    o.push('\n');
                }
            }
            "head" => {
                let n = if arg(1) == Some("-n") { arg(2).and_then(|s| s.parse().ok()).unwrap_or(10) } else { 10 };
                for l in input.unwrap_or("").lines().take(n) { o.push_str(l); o.push('\n'); }
            }
            "wc" => {
                let t = input.unwrap_or("");
                let _ = writeln!(o, "{} lines, {} words, {} bytes", t.lines().count(), t.split_whitespace().count(), t.len());
            }
            "grep" => {
                let pat = need(1)?;
                for l in input.unwrap_or("").lines().filter(|l| l.contains(pat)) { o.push_str(l); o.push('\n'); }
            }
            "sort" => {
                let mut v: Vec<&str> = input.unwrap_or("").lines().collect();
                v.sort();
                for l in v { o.push_str(l); o.push('\n'); }
            }
            "edit" => super::editor::open(arg(1).map(|f| self.path(f))),
            "history" => for (i, h) in self.history.iter().enumerate() { let _ = writeln!(o, "{:4}  {}", i + 1, h); },
            _ => return super::sysinfo::command(w, &mut o, &self.cwd.clone()).map(|_| o),
        }
        Ok(o)
    }
}
