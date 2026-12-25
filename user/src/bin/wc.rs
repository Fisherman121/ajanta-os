//! Counts lines, words and bytes of its input.
#![no_std]
#![no_main]
use user::println;

fn main() -> i32 {
    let mut buf = [0u8; 1024];
    let (mut lines, mut words, mut bytes) = (0u32, 0u32, 0u32);
    let mut in_word = false;
    loop {
        let n = user::read_fd(user::STDIN, &mut buf);
        if n <= 0 {
            break;
        }
        for &b in &buf[..n as usize] {
            bytes += 1;
            if b == b'\n' {
                lines += 1;
            }
            let space = b.is_ascii_whitespace();
            if !space && !in_word {
                words += 1;
            }
            in_word = !space;
        }
    }
    println!("{:>7} {:>7} {:>7}", lines, words, bytes);
    0
}
user::entry!(main);
