//! A small TCP/IP stack: Ethernet, ARP, IPv4, ICMP, UDP (with DHCP and
//! DNS clients) and a TCP client. One task, "net", polls the card and
//! hands each frame to the protocol that owns it. Callers (shell commands)
//! send directly and wait for replies with short sleeps.
pub mod dhcp;
pub mod dns;
pub mod ne2k;
pub mod tcp;

use crate::sync::IrqLock;
use alloc::{collections::VecDeque, vec, vec::Vec};

pub type Ip = [u8; 4];
pub type Mac = [u8; 6];

pub const BROADCAST_MAC: Mac = [0xFF; 6];
pub const BROADCAST_IP: Ip = [255; 4];

#[derive(Clone, Copy, Default)]
pub struct Config {
    pub mac: Mac,
    pub ip: Ip,
    pub mask: Ip,
    pub gateway: Ip,
    pub dns: Ip,
    pub up: bool,
}

pub static CONFIG: IrqLock<Config> = IrqLock::new(Config {
    mac: [0; 6], ip: [0; 4], mask: [0; 4], gateway: [0; 4], dns: [0; 4], up: false,
});
static ARP: IrqLock<Vec<(Ip, Mac)>> = IrqLock::new(Vec::new());
static PINGS: IrqLock<Vec<(u16, u16, u32)>> = IrqLock::new(Vec::new()); // (id, seq, tick)
static UDP: IrqLock<Vec<(u16, VecDeque<(Ip, u16, Vec<u8>)>)>> = IrqLock::new(Vec::new());
static IP_ID: IrqLock<u16> = IrqLock::new(1);
pub static STATS: IrqLock<(u32, u32)> = IrqLock::new((0, 0)); // frames in, out

pub fn be16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}
pub fn be32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// The Internet checksum: one's complement sum of 16-bit words.
pub fn checksum(data: &[u8], mut sum: u32) -> u16 {
    for c in data.chunks(2) {
        sum += (c[0] as u32) << 8 | c.get(1).copied().unwrap_or(0) as u32;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    !(sum as u16)
}

/// Sum of the IPv4 pseudo header that TCP and UDP checksums include.
pub fn pseudo_sum(src: Ip, dst: Ip, proto: u8, len: usize) -> u32 {
    be16(&src[0..2]) as u32 + be16(&src[2..4]) as u32 + be16(&dst[0..2]) as u32 + be16(&dst[2..4]) as u32
        + proto as u32 + len as u32
}

pub fn fmt_ip(ip: Ip) -> alloc::string::String {
    alloc::format!("{}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3])
}

pub fn parse_ip(s: &str) -> Option<Ip> {
    let mut ip = [0u8; 4];
    let mut parts = s.split('.');
    for b in ip.iter_mut() {
        *b = parts.next()?.parse().ok()?;
    }
    parts.next().is_none().then_some(ip)
}

fn send_eth(dst: Mac, ethertype: u16, payload: &[u8]) {
    let mac = CONFIG.lock().mac;
    let mut f = Vec::with_capacity(14 + payload.len());
    f.extend_from_slice(&dst);
    f.extend_from_slice(&mac);
    f.extend_from_slice(&ethertype.to_be_bytes());
    f.extend_from_slice(payload);
    ne2k::send(&f);
    STATS.lock().1 += 1;
}

fn arp_packet(op: u16, target_mac: Mac, target_ip: Ip) -> Vec<u8> {
    let c = *CONFIG.lock();
    let mut p = vec![0, 1, 0x08, 0, 6, 4];
    p.extend_from_slice(&op.to_be_bytes());
    p.extend_from_slice(&c.mac);
    p.extend_from_slice(&c.ip);
    p.extend_from_slice(&target_mac);
    p.extend_from_slice(&target_ip);
    p
}

/// Finds the MAC for an IP on the local network, asking with ARP if needed.
fn resolve(ip: Ip) -> Option<Mac> {
    if ip == BROADCAST_IP {
        return Some(BROADCAST_MAC);
    }
    for attempt in 0..30 {
        if let Some(&(_, mac)) = ARP.lock().iter().find(|(i, _)| *i == ip) {
            return Some(mac);
        }
        if attempt % 10 == 0 {
            send_eth(BROADCAST_MAC, 0x0806, &arp_packet(1, [0; 6], ip));
        }
        crate::task::sleep_ms(20);
    }
    None
}

/// Sends an IPv4 packet, routing through the gateway when `dst` is not on
/// the local network.
pub fn send_ip(dst: Ip, proto: u8, payload: &[u8]) -> Result<(), &'static str> {
    let c = *CONFIG.lock();
    let local = (0..4).all(|i| dst[i] & c.mask[i] == c.ip[i] & c.mask[i]);
    let hop = if dst == BROADCAST_IP || local { dst } else { c.gateway };
    let mac = resolve(hop).ok_or("no route to host (ARP got no answer)")?;
    let id = { let mut g = IP_ID.lock(); *g = g.wrapping_add(1); *g };
    let total = 20 + payload.len();
    let mut p = vec![0x45, 0];
    p.extend_from_slice(&(total as u16).to_be_bytes());
    p.extend_from_slice(&id.to_be_bytes());
    p.extend_from_slice(&[0x40, 0, 64, proto, 0, 0]); // don't fragment, TTL 64
    p.extend_from_slice(&c.ip);
    p.extend_from_slice(&dst);
    let sum = checksum(&p, 0);
    p[10..12].copy_from_slice(&sum.to_be_bytes());
    p.extend_from_slice(payload);
    send_eth(mac, 0x0800, &p);
    Ok(())
}

pub fn udp_send(dst: Ip, sport: u16, dport: u16, data: &[u8]) -> Result<(), &'static str> {
    let mut p = Vec::with_capacity(8 + data.len());
    p.extend_from_slice(&sport.to_be_bytes());
    p.extend_from_slice(&dport.to_be_bytes());
    p.extend_from_slice(&((8 + data.len()) as u16).to_be_bytes());
    p.extend_from_slice(&[0, 0]);
    p.extend_from_slice(data);
    let src = CONFIG.lock().ip;
    let sum = checksum(&p, pseudo_sum(src, dst, 17, p.len()));
    p[6..8].copy_from_slice(&(if sum == 0 { 0xFFFF } else { sum }).to_be_bytes());
    send_ip(dst, 17, &p)
}

/// Starts queuing datagrams that arrive on `port`.
pub fn udp_bind(port: u16) {
    let mut u = UDP.lock();
    if !u.iter().any(|(p, _)| *p == port) {
        u.push((port, VecDeque::new()));
    }
}

pub fn udp_unbind(port: u16) {
    UDP.lock().retain(|(p, _)| *p != port);
}

/// Waits up to `ms` for a datagram on a bound port.
pub fn udp_recv(port: u16, ms: u32) -> Option<(Ip, u16, Vec<u8>)> {
    let end = crate::time::ticks() + ms / 10;
    loop {
        if let Some(d) = UDP.lock().iter_mut().find(|(p, _)| *p == port).and_then(|(_, q)| q.pop_front()) {
            return Some(d);
        }
        if crate::time::ticks() >= end {
            return None;
        }
        crate::task::sleep_ms(10);
    }
}

/// Sends an ICMP echo request and returns the round trip in milliseconds.
pub fn ping(dst: Ip, seq: u16) -> Result<u32, &'static str> {
    let id: u16 = 0xA1A1;
    let mut p = vec![8, 0, 0, 0];
    p.extend_from_slice(&id.to_be_bytes());
    p.extend_from_slice(&seq.to_be_bytes());
    p.extend_from_slice(b"ajanta ping payload 0123456789");
    let sum = checksum(&p, 0);
    p[2..4].copy_from_slice(&sum.to_be_bytes());
    let start = crate::time::ticks();
    send_ip(dst, 1, &p)?;
    while crate::time::ticks() - start < 200 {
        let mut pings = PINGS.lock();
        if let Some(i) = pings.iter().position(|&(i, s, _)| i == id && s == seq) {
            let (_, _, t) = pings.remove(i);
            return Ok((t - start) * 10);
        }
        drop(pings);
        crate::task::sleep_ms(10);
    }
    Err("timed out")
}

fn handle_arp(p: &[u8]) {
    if p.len() < 28 {
        return;
    }
    let (op, smac, sip, tip) = (be16(&p[6..8]), &p[8..14], &p[14..18], &p[24..28]);
    let mut entry = ([0u8; 4], [0u8; 6]);
    entry.0.copy_from_slice(sip);
    entry.1.copy_from_slice(smac);
    {
        let mut arp = ARP.lock();
        arp.retain(|(i, _)| *i != entry.0);
        arp.push(entry);
    }
    let me = CONFIG.lock().ip;
    if op == 1 && tip == me && me != [0; 4] {
        send_eth(entry.1, 0x0806, &arp_packet(2, entry.1, entry.0));
    }
}

fn handle_ip(p: &[u8]) {
    if p.len() < 20 || p[0] >> 4 != 4 {
        return;
    }
    let ihl = (p[0] & 0x0F) as usize * 4;
    let total = (be16(&p[2..4]) as usize).min(p.len());
    if total < ihl {
        return;
    }
    let (proto, mut src) = (p[9], [0u8; 4]);
    src.copy_from_slice(&p[12..16]);
    let body = &p[ihl..total];
    match proto {
        1 if body.len() >= 8 => {
            if body[0] == 0 {
                PINGS.lock().push((be16(&body[4..6]), be16(&body[6..8]), crate::time::ticks()));
            } else if body[0] == 8 {
                let mut r = body.to_vec();
                r[0] = 0;
                r[2..4].fill(0);
                let sum = checksum(&r, 0);
                r[2..4].copy_from_slice(&sum.to_be_bytes());
                let _ = send_ip(src, 1, &r);
            }
        }
        6 => tcp::handle(src, body),
        17 if body.len() >= 8 => {
            let (sport, dport) = (be16(&body[0..2]), be16(&body[2..4]));
            let len = (be16(&body[4..6]) as usize).clamp(8, body.len());
            if let Some((_, q)) = UDP.lock().iter_mut().find(|(p, _)| *p == dport) {
                if q.len() < 32 {
                    q.push_back((src, sport, body[8..len].to_vec()));
                }
            }
        }
        _ => {}
    }
}

fn handle_frame(f: &[u8]) {
    if f.len() < 14 {
        return;
    }
    STATS.lock().0 += 1;
    match be16(&f[12..14]) {
        0x0806 => handle_arp(&f[14..]),
        0x0800 => handle_ip(&f[14..]),
        _ => {}
    }
}

/// Finds the card, starts the receive task and asks DHCP for an address.
pub fn init(devices: &[crate::drivers::pci::Device]) {
    let Some(dev) = devices.iter().find(|d| d.vendor == 0x10EC && d.device == 0x8029) else {
        kprintln!("[fail] net: no NE2000 card");
        return;
    };
    let io = (dev.bar0 & !3) as u16;
    let mac = ne2k::init(io);
    CONFIG.lock().mac = mac;
    kprintln!("[ ok ] net: NE2000 at port {:#x}, MAC {:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
              io, mac[0], mac[1], mac[2], mac[3], mac[4], mac[5]);
    crate::task::spawn("net", || loop {
        let mut any = false;
        while let Some(f) = ne2k::recv() {
            handle_frame(&f);
            any = true;
        }
        if !any {
            crate::task::sleep_ms(10);
        }
    });
    crate::task::spawn("dhcp", || match dhcp::run() {
        Ok(()) => {
            let c = *CONFIG.lock();
            kprintln!("net: DHCP gave {} (gateway {}, DNS {})", fmt_ip(c.ip), fmt_ip(c.gateway), fmt_ip(c.dns));
        }
        Err(e) => kprintln!("net: DHCP failed: {}", e),
    });
}
