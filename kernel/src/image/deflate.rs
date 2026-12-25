//! DEFLATE compression (RFC 1951) with LZ77 matching and the fixed
//! Huffman code, wrapped in zlib (RFC 1950) for PNG.
//!
//! Matches are found with a hash of the next three bytes and a chain of
//! earlier positions with the same hash, searched a limited depth. Fixed
//! codes avoid building and sending a Huffman table; for the flat colours
//! of a Paint drawing the long matches matter far more than the code.
use alloc::vec::Vec;

const WINDOW: usize = 32 * 1024;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const HASH_BITS: usize = 14;
const CHAIN: usize = 32;

const LEN_BASE: [u16; 29] = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
const LEN_EXTRA: [u8; 29] = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
const DIST_BASE: [u16; 30] = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
const DIST_EXTRA: [u8; 30] = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];

/// Writes bits least significant first, as DEFLATE packs them.
struct Bits {
    out: Vec<u8>,
    acc: u32,
    n: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        self.acc |= value << self.n;
        self.n += count;
        while self.n >= 8 {
            self.out.push(self.acc as u8);
            self.acc >>= 8;
            self.n -= 8;
        }
    }

    /// Huffman codes are defined most significant bit first.
    fn code(&mut self, code: u32, len: u32) {
        self.put(code.reverse_bits() >> (32 - len), len);
    }

    fn finish(mut self) -> Vec<u8> {
        if self.n > 0 {
            self.out.push(self.acc as u8);
        }
        self.out
    }
}

/// The fixed literal/length code from RFC 1951, section 3.2.6.
fn literal(b: &mut Bits, sym: u32) {
    match sym {
        0..=143 => b.code(0x30 + sym, 8),
        144..=255 => b.code(0x190 + sym - 144, 9),
        256..=279 => b.code(sym - 256, 7),
        _ => b.code(0xC0 + sym - 280, 8),
    }
}

fn length(b: &mut Bits, len: usize) {
    let i = LEN_BASE.iter().rposition(|&base| base as usize <= len).unwrap();
    literal(b, 257 + i as u32);
    b.put((len - LEN_BASE[i] as usize) as u32, LEN_EXTRA[i] as u32);
}

fn distance(b: &mut Bits, dist: usize) {
    let i = DIST_BASE.iter().rposition(|&base| base as usize <= dist).unwrap();
    b.code(i as u32, 5);
    b.put((dist - DIST_BASE[i] as usize) as u32, DIST_EXTRA[i] as u32);
}

fn hash(d: &[u8], i: usize) -> usize {
    let v = (d[i] as u32) << 16 | (d[i + 1] as u32) << 8 | d[i + 2] as u32;
    (v.wrapping_mul(2654435761) >> (32 - HASH_BITS)) as usize
}

/// Raw DEFLATE: one final block with the fixed code.
pub fn deflate(data: &[u8]) -> Vec<u8> {
    let mut b = Bits { out: Vec::with_capacity(data.len() / 4 + 16), acc: 0, n: 0 };
    b.put(1, 1); // last block
    b.put(1, 2); // fixed Huffman
    // head[h]: the latest position with hash h; prev[i % WINDOW]: the one before i.
    let mut head = alloc::vec![usize::MAX; 1 << HASH_BITS];
    let mut prev = alloc::vec![usize::MAX; WINDOW];
    let insert = |head: &mut Vec<usize>, prev: &mut Vec<usize>, i: usize| {
        if i + MIN_MATCH <= data.len() {
            let h = hash(data, i);
            prev[i % WINDOW] = head[h];
            head[h] = i;
        }
    };
    let mut i = 0;
    while i < data.len() {
        let (mut best_len, mut best_dist) = (0, 0);
        if i + MIN_MATCH <= data.len() {
            let mut cand = head[hash(data, i)];
            let max = (data.len() - i).min(MAX_MATCH);
            for _ in 0..CHAIN {
                if cand == usize::MAX || i - cand > WINDOW {
                    break;
                }
                let n = (0..max).take_while(|&k| data[cand + k] == data[i + k]).count();
                if n > best_len {
                    (best_len, best_dist) = (n, i - cand);
                    if n == max {
                        break;
                    }
                }
                let p = prev[cand % WINDOW];
                if p == usize::MAX || p >= cand {
                    break;
                }
                cand = p;
            }
        }
        if best_len >= MIN_MATCH {
            length(&mut b, best_len);
            distance(&mut b, best_dist);
            for k in i..i + best_len {
                insert(&mut head, &mut prev, k);
            }
            i += best_len;
        } else {
            literal(&mut b, data[i] as u32);
            insert(&mut head, &mut prev, i);
            i += 1;
        }
    }
    literal(&mut b, 256); // end of block
    let out = b.finish();
    // Data with no repeats (noise, photos) grows under the fixed code;
    // stored blocks cost five bytes per 64 KiB instead.
    if out.len() > data.len() + data.len() / 65535 * 5 + 5 { stored(data) } else { out }
}

/// Uncompressed blocks: a header byte, the length and its complement.
fn stored(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 5);
    let mut blocks = data.chunks(65535).peekable();
    if blocks.peek().is_none() {
        return alloc::vec![1, 0, 0, 0xFF, 0xFF];
    }
    while let Some(block) = blocks.next() {
        out.push(blocks.peek().is_none() as u8);
        let n = block.len() as u16;
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&(!n).to_le_bytes());
        out.extend_from_slice(block);
    }
    out
}

pub fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut s) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += x as u32;
            s += a;
        }
        a %= 65521;
        s %= 65521;
    }
    s << 16 | a
}

/// zlib: a two-byte header, the DEFLATE stream and an Adler-32 checksum.
pub fn zlib(data: &[u8]) -> Vec<u8> {
    let mut out = alloc::vec![0x78, 0x01];
    out.extend(deflate(data));
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}
