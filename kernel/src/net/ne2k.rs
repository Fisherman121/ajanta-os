//! NE2000 network card driver (the RTL8029 that v86 emulates on PCI).
//!
//! The card has 16 KiB of its own buffer memory, addressed in 256-byte
//! pages. Pages 0x40-0x45 hold the frame being sent; pages 0x46-0x7F are a
//! ring that the card fills with received frames. The CPU reaches card
//! memory through "remote DMA": set an address and a count, then read or
//! write the data port that many times.
use crate::arch::{inb, outb};
use crate::sync::IrqLock;
use alloc::vec::Vec;

const CR: u16 = 0x00;
const PSTART: u16 = 0x01;
const PSTOP: u16 = 0x02;
const BNRY: u16 = 0x03;
const TPSR: u16 = 0x04;
const TBCR0: u16 = 0x05;
const TBCR1: u16 = 0x06;
const ISR: u16 = 0x07;
const RSAR0: u16 = 0x08;
const RSAR1: u16 = 0x09;
const RBCR0: u16 = 0x0A;
const RBCR1: u16 = 0x0B;
const RCR: u16 = 0x0C;
const TCR: u16 = 0x0D;
const DCR: u16 = 0x0E;
const IMR: u16 = 0x0F;
const DATA: u16 = 0x10;
const RESET: u16 = 0x1F;
const CURR: u16 = 0x07; // page 1

const TX_PAGE: u8 = 0x40;
const RX_START: u8 = 0x46;
const RX_STOP: u8 = 0x80;

struct Nic {
    io: u16,
    mac: [u8; 6],
}

static NIC: IrqLock<Option<Nic>> = IrqLock::new(None);

impl Nic {
    fn w(&self, reg: u16, v: u8) {
        unsafe { outb(self.io + reg, v) }
    }
    fn r(&self, reg: u16) -> u8 {
        unsafe { inb(self.io + reg) }
    }

    fn dma_setup(&self, addr: u16, len: u16, cmd: u8) {
        self.w(RBCR0, len as u8);
        self.w(RBCR1, (len >> 8) as u8);
        self.w(RSAR0, addr as u8);
        self.w(RSAR1, (addr >> 8) as u8);
        self.w(CR, cmd);
    }

    fn read_mem(&self, addr: u16, out: &mut [u8]) {
        self.dma_setup(addr, out.len() as u16, 0x0A); // remote read, start
        for b in out.iter_mut() {
            *b = self.r(DATA);
        }
        self.w(ISR, 0x40); // clear remote-DMA-complete
    }
}

/// Resets and starts the card. Returns its MAC address.
pub fn init(io: u16) -> [u8; 6] {
    let mut nic = Nic { io, mac: [0; 6] };
    nic.w(RESET, nic.r(RESET));
    for _ in 0..100_000 {
        if nic.r(ISR) & 0x80 != 0 { break }
    }
    nic.w(ISR, 0xFF);
    nic.w(CR, 0x21); // page 0, stop, no DMA
    nic.w(DCR, 0x48); // byte transfers, normal operation
    nic.w(RBCR0, 0);
    nic.w(RBCR1, 0);
    nic.w(RCR, 0x20); // monitor mode while setting up
    nic.w(TCR, 0x02); // loopback while setting up
    nic.w(PSTART, RX_START);
    nic.w(PSTOP, RX_STOP);
    nic.w(BNRY, RX_START);
    nic.w(IMR, 0x00); // no interrupts: the network task polls
    nic.w(ISR, 0xFF);

    // The address PROM stores each MAC byte twice.
    let mut prom = [0u8; 12];
    nic.read_mem(0, &mut prom);
    for i in 0..6 {
        nic.mac[i] = prom[i * 2];
    }

    nic.w(CR, 0x61); // page 1, stop
    for i in 0..6 {
        nic.w(0x01 + i as u16, nic.mac[i]);
    }
    nic.w(CURR, RX_START + 1);
    for i in 0..8 {
        nic.w(0x08 + i, 0xFF); // accept all multicast
    }
    nic.w(CR, 0x22); // page 0, start
    nic.w(TCR, 0x00); // normal transmit
    nic.w(RCR, 0x04); // accept broadcast and frames for our MAC
    let mac = nic.mac;
    *NIC.lock() = Some(nic);
    mac
}

/// Sends one Ethernet frame (padded to the 60-byte minimum).
pub fn send(frame: &[u8]) {
    let g = NIC.lock();
    let Some(nic) = g.as_ref() else { return };
    let len = frame.len().clamp(60, 1514);
    for _ in 0..100_000 {
        if nic.r(CR) & 0x04 == 0 { break } // previous transmit finished
    }
    nic.dma_setup((TX_PAGE as u16) << 8, len as u16, 0x12); // remote write, start
    for i in 0..len {
        nic.w(DATA, frame.get(i).copied().unwrap_or(0));
    }
    for _ in 0..100_000 {
        if nic.r(ISR) & 0x40 != 0 { break }
    }
    nic.w(ISR, 0x40);
    nic.w(TPSR, TX_PAGE);
    nic.w(TBCR0, len as u8);
    nic.w(TBCR1, (len >> 8) as u8);
    nic.w(CR, 0x26); // transmit, start
}

/// Takes the next received frame out of the ring, if there is one.
pub fn recv() -> Option<Vec<u8>> {
    let g = NIC.lock();
    let nic = g.as_ref()?;
    nic.w(CR, 0x62); // page 1 to read CURR
    let curr = nic.r(CURR);
    nic.w(CR, 0x22);
    let mut next = nic.r(BNRY) + 1;
    if next >= RX_STOP {
        next = RX_START;
    }
    if next == curr {
        return None;
    }
    // Each frame starts with a 4-byte header: status, next page, length.
    let mut hdr = [0u8; 4];
    nic.read_mem((next as u16) << 8, &mut hdr);
    let len = (hdr[2] as usize | (hdr[3] as usize) << 8).saturating_sub(4);
    let mut frame = alloc::vec![0u8; len.min(1514)];
    nic.read_mem(((next as u16) << 8) + 4, &mut frame);
    let bnry = if hdr[1] == RX_START { RX_STOP - 1 } else { hdr[1].wrapping_sub(1) };
    nic.w(BNRY, bnry.clamp(RX_START, RX_STOP - 1));
    nic.w(ISR, 0x01); // clear packet-received
    Some(frame)
}

pub fn mac() -> Option<[u8; 6]> {
    NIC.lock().as_ref().map(|n| n.mac)
}
