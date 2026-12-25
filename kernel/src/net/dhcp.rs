//! DHCP client: DISCOVER, OFFER, REQUEST, ACK.
use super::*;

const CLIENT: u16 = 68;
const SERVER: u16 = 67;

fn message(kind: u8, xid: u32, requested: Option<(Ip, Ip)>) -> Vec<u8> {
    let mac = CONFIG.lock().mac;
    let mut m = vec![0u8; 236];
    m[0] = 1; // request
    m[1] = 1; // Ethernet
    m[2] = 6;
    m[4..8].copy_from_slice(&xid.to_be_bytes());
    m[10] = 0x80; // ask for broadcast replies: we have no address yet
    m[28..34].copy_from_slice(&mac);
    m.extend_from_slice(&[99, 130, 83, 99]); // magic cookie
    m.extend_from_slice(&[53, 1, kind]);
    if let Some((ip, server)) = requested {
        m.extend_from_slice(&[50, 4]);
        m.extend_from_slice(&ip);
        m.extend_from_slice(&[54, 4]);
        m.extend_from_slice(&server);
    }
    m.extend_from_slice(&[55, 3, 1, 3, 6, 255]); // want mask, router, DNS
    m
}

struct Reply {
    kind: u8,
    ip: Ip,
    server: Ip,
    mask: Ip,
    router: Ip,
    dns: Ip,
}

fn parse(d: &[u8], xid: u32) -> Option<Reply> {
    if d.len() < 240 || be32(&d[4..8]) != xid || d[236..240] != [99, 130, 83, 99] {
        return None;
    }
    let mut r = Reply { kind: 0, ip: [0; 4], server: [0; 4], mask: [255, 255, 255, 0], router: [0; 4], dns: [0; 4] };
    r.ip.copy_from_slice(&d[16..20]);
    let mut i = 240;
    while i + 1 < d.len() && d[i] != 255 {
        let (code, len) = (d[i], d[i + 1] as usize);
        let v = d.get(i + 2..i + 2 + len)?;
        let ip4 = || { let mut a = [0u8; 4]; if v.len() >= 4 { a.copy_from_slice(&v[..4]) } a };
        match code {
            53 => r.kind = v[0],
            54 => r.server = ip4(),
            1 => r.mask = ip4(),
            3 => r.router = ip4(),
            6 => r.dns = ip4(),
            _ => {}
        }
        i += 2 + len;
    }
    Some(r)
}

fn exchange(kind: u8, xid: u32, requested: Option<(Ip, Ip)>, want: u8) -> Option<Reply> {
    for _ in 0..3 {
        udp_send(BROADCAST_IP, CLIENT, SERVER, &message(kind, xid, requested)).ok()?;
        while let Some((_, _, d)) = udp_recv(CLIENT, 1000) {
            if let Some(r) = parse(&d, xid).filter(|r| r.kind == want) {
                return Some(r);
            }
        }
    }
    None
}

pub fn run() -> Result<(), &'static str> {
    let xid = crate::arch::rdtsc() as u32;
    udp_bind(CLIENT);
    let offer = exchange(1, xid, None, 2);
    let ack = offer.and_then(|o| exchange(3, xid, Some((o.ip, o.server)), 5));
    udp_unbind(CLIENT);
    let ack = ack.ok_or("no answer from a DHCP server")?;
    let mut c = CONFIG.lock();
    c.ip = ack.ip;
    c.mask = ack.mask;
    c.gateway = ack.router;
    c.dns = if ack.dns == [0; 4] { ack.router } else { ack.dns };
    c.up = true;
    Ok(())
}
