//! A shell that runs entirely in user mode, built the Unix way: for each
//! command it forks, the child execs the program, and the shell waits.
//! It can only start programs from /bin. Type `exit` or Ctrl+D to leave.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::format;
use user::{print, println};

fn main() -> i32 {
    println!("sh: a user-mode shell. It runs programs from /bin; exit leaves.");
    let mut stdin = user::Stdin::new();
    loop {
        print!("$ ");
        let Some(line) = stdin.line() else { break };
        let line = line.trim();
        let Some(cmd) = line.split_whitespace().next() else { continue };
        if cmd == "exit" {
            break;
        }
        let path = if cmd.starts_with('/') { cmd.into() } else { format!("/bin/{}", cmd) };
        let pid = user::fork();
        if pid == 0 {
            let err = user::exec(&path, line);
            println!("{}: not found ({})", cmd, err);
            user::exit(127);
        }
        if pid < 0 {
            println!("fork failed: {}", pid);
            continue;
        }
        let code = user::wait(pid as u32);
        if code != 0 {
            println!("[{} exited with {}]", cmd, code);
        }
    }
    0
}
user::entry!(main);
