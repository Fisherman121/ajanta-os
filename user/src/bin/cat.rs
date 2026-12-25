//! Copies files, or its input if none are named, to its output.
#![no_std]
#![no_main]
use user::eprintln;

fn copy(fd: u32) {
    let mut buf = [0u8; 1024];
    loop {
        let n = user::read_fd(fd, &mut buf);
        if n <= 0 {
            break;
        }
        user::write_fd(user::STDOUT, &buf[..n as usize]);
    }
}

fn main() -> i32 {
    let args = user::args();
    if args.len() < 2 {
        copy(user::STDIN);
        return 0;
    }
    let mut status = 0;
    for path in &args[1..] {
        let fd = user::open(path, user::Mode::Read);
        if fd < 0 {
            eprintln!("cat: {}: no such file", path);
            status = 1;
            continue;
        }
        copy(fd as u32);
        user::close(fd as u32);
    }
    status
}
user::entry!(main);
