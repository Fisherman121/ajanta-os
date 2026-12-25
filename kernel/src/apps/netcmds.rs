//! Network commands for the shell: ifconfig, ping, host and wget.
use crate::net::{self, dns, tcp};
use alloc::{format, string::String, vec::Vec};
use core::fmt::Write;

/// Undoes HTTP "Transfer-Encoding: chunked".
fn unchunk(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < body.len() {
        let Some(eol) = body[i..].windows(2).position(|w| w == b"\r\n") else { break };
        let size_str = core::str::from_utf8(&body[i..i + eol]).unwrap_or("0");
        let size = usize::from_str_radix(size_str.split(';').next().unwrap_or("0").trim(), 16).unwrap_or(0);
        i += eol + 2;
        if size == 0 || i + size > body.len() {
            break;
        }
        out.extend_from_slice(&body[i..i + size]);
        i += size + 2;
    }
    out
}

/// HTTP/1.1 GET over our own TCP. Returns (status line, body).
pub fn http_get(url: &str) -> Result<(String, Vec<u8>), String> {
    let rest = url.strip_prefix("http://").or_else(|| url.strip_prefix("https://")).unwrap_or(url);
    let (host, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    // The request line must be ASCII: percent-encode anything else, such
    // as the accented letters in many Wikipedia titles.
    let mut path_enc = String::new();
    let path = &path[..path.find('#').unwrap_or(path.len())]; // fragments stay in the browser
    for b in path.bytes() {
        if b > 0x20 && b < 0x7F {
            path_enc.push(b as char);
        } else {
            let _ = write!(path_enc, "%{:02X}", b);
        }
    }
    let path = path_enc.as_str();
    let ip = dns::resolve(host).map_err(|e| format!("{}: {}", host, e))?;
    let conn = tcp::connect(ip, 80).map_err(|e| format!("{}: {}", host, e))?;
    let req = format!("GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Ajanta/0.1\r\nAccept: */*\r\nConnection: close\r\n\r\n", path, host);
    if let Err(e) = tcp::send(conn, req.as_bytes()) {
        tcp::close(conn);
        return Err(String::from(e));
    }
    let resp = tcp::recv_all(conn, 8000, 4 << 20);
    tcp::close(conn);
    let resp = resp.map_err(String::from)?;
    let split = resp.windows(4).position(|w| w == b"\r\n\r\n").ok_or("no HTTP response")?;
    let head = String::from_utf8_lossy(&resp[..split]).into_owned();
    let mut body = resp[split + 4..].to_vec();
    if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        body = unchunk(&body);
    }
    Ok((head.lines().next().unwrap_or("").into(), body))
}

pub fn command(w: &[String], o: &mut String, cwd: &str) -> Option<Result<(), String>> {
    let arg = |i: usize| w.get(i).map(|s| s.as_str());
    let r = match w[0].as_str() {
        "ifconfig" => {
            let c = *net::CONFIG.lock();
            let (rx, tx) = *net::STATS.lock();
            let m = c.mac;
            let _ = writeln!(o, "eth0  {}  MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}", if c.up { "up" } else { "waiting for DHCP" },
                             m[0], m[1], m[2], m[3], m[4], m[5]);
            let _ = writeln!(o, "      address {}  mask {}", net::fmt_ip(c.ip), net::fmt_ip(c.mask));
            let _ = writeln!(o, "      gateway {}  DNS {}", net::fmt_ip(c.gateway), net::fmt_ip(c.dns));
            let _ = writeln!(o, "      {} frames received, {} sent, {} TCP connections open", rx, tx, tcp::count());
            Ok(())
        }
        "ping" => (|| {
            let host = arg(1).ok_or("usage: ping <host>")?;
            let ip = dns::resolve(host).map_err(String::from)?;
            let _ = writeln!(o, "PING {} ({})", host, net::fmt_ip(ip));
            for seq in 1..=4 {
                match net::ping(ip, seq) {
                    Ok(ms) => { let _ = writeln!(o, "reply from {}: seq={} time={} ms", net::fmt_ip(ip), seq, ms); }
                    Err(e) => { let _ = writeln!(o, "seq={}: {}", seq, e); }
                }
            }
            Ok(())
        })(),
        "host" => (|| {
            let name = arg(1).ok_or("usage: host <name>")?;
            let ip = dns::resolve(name).map_err(String::from)?;
            let _ = writeln!(o, "{} has address {}", name, net::fmt_ip(ip));
            Ok(())
        })(),
        "wget" => (|| {
            let (save, url) = match (arg(1), arg(2), arg(3)) {
                (Some("-O"), Some(file), Some(url)) => (Some(file), url),
                (Some(url), None, None) => (None, url),
                _ => return Err(String::from("usage: wget [-O file] <url>")),
            };
            let (status, body) = http_get(url)?;
            match save {
                Some(file) => {
                    let p = crate::fs::path::resolve(cwd, file);
                    crate::fs::write(&p, &body).map_err(|e| format!("{}: {}", p, e))?;
                    let _ = writeln!(o, "{}\nsaved {} bytes to {}", status, body.len(), p);
                }
                None => {
                    let _ = writeln!(o, "{}", status);
                    o.push_str(&String::from_utf8_lossy(&body[..body.len().min(16 * 1024)]));
                    if !o.ends_with('\n') { o.push('\n'); }
                }
            }
            Ok(())
        })(),
        _ => return None,
    };
    Some(r)
}
