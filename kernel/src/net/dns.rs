//! DNS client: one A-record question over UDP.
use super::*;

pub fn resolve(name: &str) -> Result<Ip, &'static str> {
    if let Some(ip) = parse_ip(name) {
        return Ok(ip);
    }
    let server = CONFIG.lock().dns;
    if server == [0; 4] {
        return Err("network not configured yet");
    }
    let id = crate::arch::rdtsc() as u16;
    let mut q = Vec::new();
    q.extend_from_slice(&id.to_be_bytes());
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]); // recursion desired, 1 question
    for label in name.trim_end_matches('.').split('.') {
        if label.is_empty() || label.len() > 63 {
            return Err("bad host name");
        }
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 1, 0, 1]); // type A, class IN
    let port = 40000 + (id % 20000);
    udp_bind(port);
    let mut result = Err("no answer");
    for _ in 0..3 {
        if udp_send(server, port, 53, &q).is_err() {
            break;
        }
        if let Some((_, _, r)) = udp_recv(port, 1500) {
            result = parse(&r, id);
            break;
        }
    }
    udp_unbind(port);
    result
}

fn skip_name(r: &[u8], mut i: usize) -> Option<usize> {
    loop {
        let len = *r.get(i)? as usize;
        if len == 0 {
            return Some(i + 1);
        }
        if len & 0xC0 == 0xC0 {
            return Some(i + 2); // compressed pointer
        }
        i += 1 + len;
    }
}

fn parse(r: &[u8], id: u16) -> Result<Ip, &'static str> {
    if r.len() < 12 || be16(&r[0..2]) != id {
        return Err("bad reply");
    }
    if r[3] & 0x0F == 3 {
        return Err("no such host");
    }
    let (qd, an) = (be16(&r[4..6]), be16(&r[6..8]));
    let mut i = 12;
    for _ in 0..qd {
        i = skip_name(r, i).ok_or("bad reply")? + 4;
    }
    for _ in 0..an {
        i = skip_name(r, i).ok_or("bad reply")?;
        let rec = r.get(i..i + 10).ok_or("bad reply")?;
        let (ty, len) = (be16(&rec[0..2]), be16(&rec[8..10]) as usize);
        let data = r.get(i + 10..i + 10 + len).ok_or("bad reply")?;
        if ty == 1 && len == 4 {
            return Ok([data[0], data[1], data[2], data[3]]);
        }
        i += 10 + len;
    }
    Err("no address in reply")
}
