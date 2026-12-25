//! Two processes talk through shared memory. After fork each opens the
//! region "shmtest" on its own; the child writes five messages into it
//! and the parent reads them as they arrive. Fork would have made the
//! child's writes private (copy-on-write), so this only works because
//! the region's pages are mapped as shared in both.
#![no_std]
#![no_main]
use core::sync::atomic::{AtomicU32, Ordering::{Acquire, Release}};
use user::println;

const MESSAGES: u32 = 5;

/// The region's layout: a sequence number, then one 60-byte message.
fn parts(mem: &mut [u8]) -> (&AtomicU32, &mut [u8]) {
    let (head, rest) = mem.split_at_mut(4);
    (unsafe { &*(head.as_ptr() as *const AtomicU32) }, &mut rest[..60])
}

fn main() -> i32 {
    let pid = user::fork();
    if pid < 0 {
        println!("shmtest: fork failed");
        return 1;
    }
    let Some(mem) = user::shm_open("shmtest", 4096) else {
        println!("shmtest: shm_open failed");
        return 1;
    };
    let (seq, text) = parts(mem);
    if pid == 0 {
        for n in 1..=MESSAGES {
            // Wait until the parent has read the previous message.
            while seq.load(Acquire) != 2 * (n - 1) {
                user::sleep(5);
            }
            let msg = message(n, user::getpid());
            text[..msg.1].copy_from_slice(&msg.0[..msg.1]);
            text[msg.1] = 0;
            seq.store(2 * n - 1, Release);
        }
        return 0;
    }
    let mut got = 0;
    for n in 1..=MESSAGES {
        while seq.load(Acquire) != 2 * n - 1 {
            user::sleep(5);
        }
        let len = text.iter().position(|&b| b == 0).unwrap_or(text.len());
        println!("parent read: {}", core::str::from_utf8(&text[..len]).unwrap_or("?"));
        got += 1;
        seq.store(2 * n, Release);
    }
    user::wait(pid as u32);
    println!("shm ok: {} messages through shared memory", got);
    0
}

/// "message N from process P" without the heap.
fn message(n: u32, pid: u32) -> ([u8; 48], usize) {
    let mut out = [0u8; 48];
    let mut len = 0;
    let mut put = |s: &[u8]| {
        out[len..len + s.len()].copy_from_slice(s);
        len += s.len();
    };
    put(b"message ");
    put(&[b'0' + n as u8]);
    put(b" from child ");
    let mut digits = [0u8; 10];
    let (mut k, mut p) = (0, pid);
    loop {
        digits[k] = b'0' + (p % 10) as u8;
        k += 1;
        p /= 10;
        if p == 0 {
            break;
        }
    }
    digits[..k].reverse();
    put(&digits[..k]);
    (out, len)
}
user::entry!(main);
