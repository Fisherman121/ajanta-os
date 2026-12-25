//! Runs the kernel's image decoders on the host and compares them with
//! reference pixels: `imgcheck test/images`. Each `name.png` or
//! `name.jpg` there has a `name.rgba` of the expected pixels (8 bytes of
//! width and height, then RGBA). PNG must match exactly; JPEG within a
//! small error, since inverse DCTs round differently and Ajanta repeats
//! subsampled colour where libjpeg interpolates it.
extern crate alloc;

// The decoders are included straight from the kernel. They name their
// siblings through `super`, which here is this crate's root.
#[path = "../../../kernel/src/image/deflate.rs"]
mod deflate;
#[path = "../../../kernel/src/image/inflate.rs"]
mod inflate;
#[path = "../../../kernel/src/image/jpeg.rs"]
mod jpeg;
#[path = "../../../kernel/src/image/png.rs"]
mod png;

pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: alloc::vec::Vec<u32>,
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or("test/images".into());
    let mut failed = 0;
    let mut entries: Vec<_> = std::fs::read_dir(&dir).expect("no such directory").flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext != "png" && ext != "jpg" {
            continue;
        }
        let data = std::fs::read(&path).unwrap();
        let expect = std::fs::read(path.with_extension("rgba")).unwrap();
        let (ew, eh) = (u32::from_le_bytes(expect[0..4].try_into().unwrap()) as usize, u32::from_le_bytes(expect[4..8].try_into().unwrap()) as usize);
        let res = if ext == "png" { png::decode(&data) } else { jpeg::decode(&data) };
        let name = path.file_name().unwrap().to_string_lossy();
        let img = match res {
            Ok(i) => i,
            Err(e) => {
                println!("FAIL {name}: {e}");
                failed += 1;
                continue;
            }
        };
        if (img.w, img.h) != (ew, eh) {
            println!("FAIL {name}: size {}x{}, expected {ew}x{eh}", img.w, img.h);
            failed += 1;
            continue;
        }
        let mut total = 0u64;
        let mut worst = 0u32;
        for (i, p) in img.px.iter().enumerate() {
            let e = &expect[8 + i * 4..12 + i * 4];
            let got = [(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8];
            for c in 0..4 {
                // Colour under a fully transparent pixel does not matter.
                if c < 3 && e[3] == 0 {
                    continue;
                }
                let d = (got[c] as i32 - e[c] as i32).unsigned_abs();
                total += d as u64;
                worst = worst.max(d);
            }
        }
        let mean = total as f64 / (img.w * img.h * 4) as f64;
        let ok = if ext == "png" { worst == 0 } else { mean < 2.5 && worst < 64 };
        println!("{} {name}: {}x{}, mean error {mean:.2}, worst {worst}", if ok { "ok  " } else { "FAIL" }, img.w, img.h);
        if !ok {
            failed += 1;
        }
    }
    failed += roundtrip();
    if failed > 0 {
        std::process::exit(1);
    }
}

/// Encodes pictures with the kernel's PNG encoder and decodes them again,
/// so the compressor is checked against the decompressor; with an
/// argument, also writes the first one there for an outside decoder.
fn roundtrip() -> u32 {
    let (w, h) = (480, 300);
    let flat: Vec<u32> = (0..w * h).map(|i| if (i % w) / 40 % 2 == (i / w) / 40 % 2 { 0xFBFAF6 } else { 0xC4441D }).collect();
    let mut seed = 12345u32;
    let noise: Vec<u32> = (0..w * h).map(|_| { seed = seed.wrapping_mul(1103515245).wrapping_add(12345); seed >> 8 }).collect();
    let mut failed = 0;
    for (name, px) in [("drawing", &flat), ("noise", &noise)] {
        let file = png::encode(w, h, px);
        if let Some(out) = std::env::args().nth(2).filter(|_| name == "drawing") {
            std::fs::write(out, &file).unwrap();
        }
        let ok = png::decode(&file).map(|img| img.px.iter().zip(px.iter()).all(|(a, b)| a & 0xFFFFFF == *b)).unwrap_or(false);
        println!("{} encode {name}: {} bytes for {}x{} pixels", if ok { "ok  " } else { "FAIL" }, file.len(), w, h);
        failed += !ok as u32;
    }
    failed
}
