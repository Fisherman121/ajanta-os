//! A shell that runs entirely in user mode, built the Unix way. For each
//! program in a command it forks; the child points its descriptors 0 and
//! 1 at the right pipe or file and execs the program; the shell waits for
//! all of them. It understands `|`, `<`, `>` and `>>`, and runs programs
//! from /bin only. `exit` or Ctrl+D leaves.
//!
//!   $ cat /docs/README.md | wc
//!   $ primes | uniq > primes.txt
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{format, string::String, vec::Vec};
use user::{eprintln, print, println, Mode};

/// Splits a line into words and the symbols | < > >>.
fn tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_whitespace() || "|<>".contains(c) {
            if !cur.is_empty() {
                out.push(core::mem::take(&mut cur));
            }
            if c == '>' && chars.peek() == Some(&'>') {
                chars.next();
                out.push(">>".into());
            } else if !c.is_whitespace() {
                out.push(c.into());
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

struct Stage {
    words: Vec<String>,
    input: Option<String>,
    output: Option<(String, Mode)>,
}

fn parse(line: &str) -> Result<Vec<Stage>, String> {
    let mut stages = Vec::new();
    let mut st = Stage { words: Vec::new(), input: None, output: None };
    let mut toks = tokens(line).into_iter();
    while let Some(t) = toks.next() {
        match t.as_str() {
            "|" => {
                if st.words.is_empty() {
                    return Err("nothing before |".into());
                }
                stages.push(core::mem::replace(&mut st, Stage { words: Vec::new(), input: None, output: None }));
            }
            "<" => st.input = Some(toks.next().ok_or("< needs a file")?),
            ">" => st.output = Some((toks.next().ok_or("> needs a file")?, Mode::Write)),
            ">>" => st.output = Some((toks.next().ok_or(">> needs a file")?, Mode::Append)),
            _ => st.words.push(t),
        }
    }
    if st.words.is_empty() {
        return if stages.is_empty() { Ok(stages) } else { Err("nothing after |".into()) };
    }
    stages.push(st);
    Ok(stages)
}

/// Runs in the child: sets up descriptors 0 and 1, then becomes the program.
fn child(st: &Stage, read_end: Option<u32>, write_end: Option<(u32, u32)>) -> ! {
    if let Some(r) = read_end {
        user::dup2(r, user::STDIN);
        user::close(r);
    }
    if let Some((r, w)) = write_end {
        user::dup2(w, user::STDOUT);
        user::close(w);
        user::close(r);
    }
    if let Some(path) = &st.input {
        let fd = user::open(path, Mode::Read);
        if fd < 0 {
            eprintln!("{}: no such file", path);
            user::exit(1);
        }
        user::dup2(fd as u32, user::STDIN);
        user::close(fd as u32);
    }
    if let Some((path, mode)) = &st.output {
        let fd = user::open(path, *mode);
        if fd < 0 {
            eprintln!("{}: cannot write", path);
            user::exit(1);
        }
        user::dup2(fd as u32, user::STDOUT);
        user::close(fd as u32);
    }
    let cmd = &st.words[0];
    let path = if cmd.starts_with('/') { cmd.clone() } else { format!("/bin/{}", cmd) };
    let line = st.words.join(" ");
    user::exec(&path, &line);
    eprintln!("{}: not found", cmd);
    user::exit(127)
}

fn run(stages: &[Stage]) {
    let mut pids = Vec::new();
    let mut read_end: Option<u32> = None;
    for (i, st) in stages.iter().enumerate() {
        let pipe = if i + 1 < stages.len() { user::pipe() } else { None };
        let pid = user::fork();
        if pid == 0 {
            child(st, read_end, pipe);
        }
        // The shell keeps none of the pipe ends: once the children have
        // them, a reader only sees the end when its writer exits.
        if let Some(r) = read_end.take() {
            user::close(r);
        }
        if let Some((r, w)) = pipe {
            user::close(w);
            read_end = Some(r);
        }
        if pid > 0 {
            pids.push((pid as u32, st.words[0].clone()));
        } else {
            println!("fork failed: {}", pid);
        }
    }
    for (pid, name) in pids {
        let code = user::wait(pid);
        if code != 0 {
            println!("[{} exited with {}]", name, code);
        }
    }
}

fn main() -> i32 {
    println!("sh: a user-mode shell with | < > >>. Runs programs from /bin; exit leaves.");
    let mut stdin = user::Stdin::new();
    loop {
        print!("$ ");
        let Some(line) = stdin.line() else { break };
        if line.trim() == "exit" {
            break;
        }
        match parse(&line) {
            Ok(stages) if stages.is_empty() => {}
            Ok(stages) => run(&stages),
            Err(e) => println!("sh: {}", e),
        }
    }
    0
}
user::entry!(main);
