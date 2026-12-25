//! Drops repeated adjacent lines of its input; with -c, prefixes each
//! line with how many times it appeared. `cat log | sort | uniq -c`
#![no_std]
#![no_main]
extern crate alloc;
use alloc::string::String;
use user::println;

fn main() -> i32 {
    let count = user::args().iter().any(|a| a == "-c");
    let mut stdin = user::Stdin::new();
    let mut last: Option<(String, u32)> = None;
    let emit = |l: &(String, u32)| if count { println!("{:>6} {}", l.1, l.0) } else { println!("{}", l.0) };
    while let Some(line) = stdin.line() {
        match last.as_mut() {
            Some((prev, n)) if *prev == line => *n += 1,
            _ => {
                if let Some(l) = last.take() {
                    emit(&l);
                }
                last = Some((line, 1));
            }
        }
    }
    if let Some(l) = last {
        emit(&l);
    }
    0
}
user::entry!(main);
