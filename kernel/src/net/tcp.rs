//! A TCP client, enough for HTTP: connect, send, receive until the other
//! side closes, close. Segments that arrive out of order are dropped and
//! recovered by the sender's retransmission; our own SYN and data are
//! retransmitted up to three times if not acknowledged.
use super::*;

const SYN: u8 = 0x02;
const ACK: u8 = 0x10;
const FIN: u8 = 0x01;
const RST: u8 = 0x04;
const PSH: u8 = 0x08;
const MSS: usize = 1200;
const WINDOW: u16 = 16384;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum State {
    SynSent,
    Established,
    Closed,
}

struct Conn {
    id: u32,
    lport: u16,
    rip: Ip,
    rport: u16,
    state: State,
    snd_una: u32,
    snd_nxt: u32,
    rcv_nxt: u32,
    rx: Vec<u8>,
    peer_fin: bool,
    reset: bool,
}

static CONNS: IrqLock<Vec<Conn>> = IrqLock::new(Vec::new());
static NEXT: IrqLock<(u32, u16)> = IrqLock::new((1, 49152)); // id, port

fn segment(c: &Conn, flags: u8, payload: &[u8], seq: u32) -> (Ip, Vec<u8>) {
    let mut s = Vec::with_capacity(24 + payload.len());
    s.extend_from_slice(&c.lport.to_be_bytes());
    s.extend_from_slice(&c.rport.to_be_bytes());
    s.extend_from_slice(&seq.to_be_bytes());
    s.extend_from_slice(&c.rcv_nxt.to_be_bytes());
    let hlen = if flags & SYN != 0 { 24 } else { 20 };
    s.push(((hlen / 4) << 4) as u8);
    s.push(flags);
    s.extend_from_slice(&WINDOW.to_be_bytes());
    s.extend_from_slice(&[0, 0, 0, 0]); // checksum, urgent pointer
    if flags & SYN != 0 {
        s.extend_from_slice(&[2, 4]); // maximum segment size option
        s.extend_from_slice(&(MSS as u16).to_be_bytes());
    }
    s.extend_from_slice(payload);
    let src = CONFIG.lock().ip;
    let sum = checksum(&s, pseudo_sum(src, c.rip, 6, s.len()));
    s[16..18].copy_from_slice(&sum.to_be_bytes());
    (c.rip, s)
}

fn transmit(id: u32, flags: u8, payload: &[u8], seq: Option<u32>) {
    let pkt = {
        let conns = CONNS.lock();
        conns.iter().find(|c| c.id == id).map(|c| segment(c, flags, payload, seq.unwrap_or(c.snd_nxt)))
    };
    if let Some((ip, s)) = pkt {
        let _ = send_ip(ip, 6, &s);
    }
}

fn with<R>(id: u32, f: impl FnOnce(&mut Conn) -> R) -> Option<R> {
    CONNS.lock().iter_mut().find(|c| c.id == id).map(f)
}

/// Opens a connection. Returns a handle for send/recv/close.
pub fn connect(ip: Ip, port: u16) -> Result<u32, &'static str> {
    let (id, lport) = {
        let mut n = NEXT.lock();
        let r = *n;
        n.0 += 1;
        n.1 = if n.1 >= 65000 { 49152 } else { n.1 + 1 };
        r
    };
    let iss = crate::arch::rdtsc() as u32;
    CONNS.lock().push(Conn {
        id, lport, rip: ip, rport: port, state: State::SynSent, snd_una: iss, snd_nxt: iss.wrapping_add(1),
        rcv_nxt: 0, rx: Vec::new(), peer_fin: false, reset: false,
    });
    for _ in 0..3 {
        transmit(id, SYN, &[], Some(iss));
        for _ in 0..100 {
            match with(id, |c| (c.state, c.reset)) {
                Some((State::Established, _)) => return Ok(id),
                Some((_, true)) => { close(id); return Err("connection refused") }
                _ => crate::task::sleep_ms(10),
            }
        }
    }
    close(id);
    Err("connection timed out")
}

/// Sends all of `data`, waiting for each segment to be acknowledged.
pub fn send(id: u32, data: &[u8]) -> Result<(), &'static str> {
    for chunk in data.chunks(MSS) {
        let seq = with(id, |c| c.snd_nxt).ok_or("closed")?;
        let end = seq.wrapping_add(chunk.len() as u32);
        with(id, |c| c.snd_nxt = end);
        let mut acked = false;
        'retry: for _ in 0..3 {
            transmit(id, ACK | PSH, chunk, Some(seq));
            for _ in 0..100 {
                let (una, reset) = with(id, |c| (c.snd_una, c.reset)).ok_or("closed")?;
                if reset {
                    return Err("connection reset");
                }
                if una.wrapping_sub(end) as i32 >= 0 {
                    acked = true;
                    break 'retry;
                }
                crate::task::sleep_ms(10);
            }
        }
        if !acked {
            return Err("no acknowledgement");
        }
    }
    Ok(())
}

/// Collects data until the peer closes or `ms` pass with nothing new.
pub fn recv_all(id: u32, ms: u32, limit: usize) -> Result<Vec<u8>, &'static str> {
    let mut idle = 0;
    let mut last_len = 0;
    loop {
        let (len, fin, reset) = with(id, |c| (c.rx.len(), c.peer_fin, c.reset)).ok_or("closed")?;
        if fin || reset || len >= limit {
            break;
        }
        if len != last_len {
            last_len = len;
            idle = 0;
        }
        idle += 10;
        if idle >= ms {
            break;
        }
        crate::task::sleep_ms(10);
    }
    with(id, |c| core::mem::take(&mut c.rx)).ok_or("closed")
}

/// Takes what has arrived, up to `out.len()` bytes. `None` means nothing
/// yet; `Some(0)` means the peer has closed and nothing is left.
pub fn read_some(id: u32, out: &mut [u8]) -> Option<usize> {
    with(id, |c| {
        if c.rx.is_empty() {
            return if c.peer_fin || c.reset { Some(0) } else { None };
        }
        let n = out.len().min(c.rx.len());
        out[..n].copy_from_slice(&c.rx[..n]);
        c.rx.drain(..n);
        Some(n)
    })
    .unwrap_or(Some(0))
}

/// Sends FIN (if the connection is open) and forgets the connection.
pub fn close(id: u32) {
    if with(id, |c| c.state == State::Established).unwrap_or(false) {
        transmit(id, FIN | ACK, &[], None);
    }
    CONNS.lock().retain(|c| c.id != id);
}

/// Called by the receive task for every TCP segment addressed to us.
pub fn handle(src: Ip, s: &[u8]) {
    if s.len() < 20 {
        return;
    }
    let (sport, dport) = (be16(&s[0..2]), be16(&s[2..4]));
    let (seq, ack) = (be32(&s[4..8]), be32(&s[8..12]));
    let flags = s[13];
    let payload = &s[((s[12] >> 4) as usize * 4).min(s.len())..];
    let mut reply = None;
    {
        let mut conns = CONNS.lock();
        let Some(c) = conns.iter_mut().find(|c| c.lport == dport && c.rport == sport && c.rip == src) else { return };
        if flags & RST != 0 {
            c.reset = true;
            c.state = State::Closed;
            return;
        }
        if flags & ACK != 0 && ack.wrapping_sub(c.snd_una) as i32 > 0 {
            c.snd_una = ack;
        }
        match c.state {
            State::SynSent if flags & SYN != 0 && flags & ACK != 0 => {
                c.rcv_nxt = seq.wrapping_add(1);
                c.state = State::Established;
                reply = Some(c.id);
            }
            State::Established => {
                if !payload.is_empty() || flags & FIN != 0 {
                    if seq == c.rcv_nxt {
                        c.rx.extend_from_slice(payload);
                        c.rcv_nxt = c.rcv_nxt.wrapping_add(payload.len() as u32);
                        if flags & FIN != 0 {
                            c.rcv_nxt = c.rcv_nxt.wrapping_add(1);
                            c.peer_fin = true;
                        }
                    }
                    reply = Some(c.id); // ACK what we have, even for duplicates
                }
            }
            _ => {}
        }
    }
    if let Some(id) = reply {
        transmit(id, ACK, &[], None);
    }
}

pub fn count() -> usize {
    CONNS.lock().len()
}
