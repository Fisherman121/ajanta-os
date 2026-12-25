//! Counts primes for a few seconds, printing progress. Run it, then open
//! Monitor: the desktop stays responsive because the timer preempts it.
#![no_std]
#![no_main]
use user::println;

fn is_prime(n: u32) -> bool {
    if n < 2 { return false }
    let mut d = 2;
    while d * d <= n {
        if n % d == 0 { return false }
        d += 1;
    }
    true
}

fn main() -> i32 {
    let start = user::uptime_ms();
    let (mut n, mut count) = (2u32, 0u32);
    let mut next_report = start + 500;
    while user::uptime_ms() - start < 4000 {
        if is_prime(n) { count += 1 }
        n += 1;
        if user::uptime_ms() >= next_report {
            println!("{:>5} ms  checked up to {:>8}, {:>6} primes", user::uptime_ms() - start, n, count);
            next_report += 500;
        }
    }
    println!("done: {} primes below {}", count, n);
    0
}
user::entry!(main);
