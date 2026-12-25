//! Reads /etc/motd through the read_file system call and prints it.
#![no_std]
#![no_main]
use user::{print, println};

fn main() -> i32 {
    let mut buf = [0u8; 2048];
    let n = user::read_file("/etc/motd", &mut buf);
    if n < 0 {
        println!("motd: cannot read /etc/motd (error {})", n);
        return 1;
    }
    print!("{}", core::str::from_utf8(&buf[..n as usize]).unwrap_or("(not text)\n"));
    println!("({} bytes, read with a system call)", n);
    0
}
user::entry!(main);
