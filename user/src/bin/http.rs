//! A small HTTP client in ring 3: `http [-i] <url>` prints the body,
//! `-i` the headers too. It talks to the network through a socket file
//! descriptor from the connect system call, with plain read and write, so
//! output can go through a pipe: `http example.com | wc`.
#![no_std]
#![no_main]
extern crate alloc;
use alloc::{format, string::String, vec::Vec};
use user::println;

fn main() -> i32 {
    let args = user::args();
    let headers = args.iter().any(|a| a == "-i");
    let Some(url) = args.iter().skip(1).find(|a| !a.starts_with('-')) else {
        println!("usage: http [-i] <url>");
        return 2;
    };
    if url.starts_with("https://") {
        println!("http: https needs TLS, which Ajanta doesn't have; try http://");
        return 2;
    }
    let rest = url.strip_prefix("http://").unwrap_or(url);
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match hostport.split_once(':') {
        Some((h, p)) => (h, p.parse().unwrap_or(80)),
        None => (hostport, 80),
    };
    let fd = user::connect(host, port);
    if fd < 0 {
        println!("http: {}: {}", host, if fd == -2 { "no such host" } else { "could not connect" });
        return 1;
    }
    let fd = fd as u32;
    let req = format!("GET {} HTTP/1.0\r\nHost: {}\r\nUser-Agent: ajanta-http\r\nConnection: close\r\n\r\n", path, host);
    if user::write_fd(fd, req.as_bytes()) < 0 {
        println!("http: the connection closed while sending");
        return 1;
    }
    // Read until the server closes. Headers end at the first blank line;
    // keep them back unless -i was given.
    let mut head = Vec::new();
    let mut in_body = false;
    let mut buf = [0u8; 1024];
    loop {
        let n = user::read_fd(fd, &mut buf);
        if n <= 0 {
            break;
        }
        let chunk = &buf[..n as usize];
        if in_body {
            user::write_fd(user::STDOUT, chunk);
            continue;
        }
        head.extend_from_slice(chunk);
        if let Some(i) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            if headers {
                user::write_fd(user::STDOUT, &head[..i + 4]);
            } else {
                let status = String::from_utf8_lossy(&head[..head.iter().position(|&b| b == b'\r').unwrap_or(0)]).into_owned();
                if !status.contains(" 200") {
                    println!("({})", status);
                }
            }
            user::write_fd(user::STDOUT, &head[i + 4..]);
            in_body = true;
        }
    }
    if !in_body {
        user::write_fd(user::STDOUT, &head);
    }
    user::close(fd);
    0
}
user::entry!(main);
