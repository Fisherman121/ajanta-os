// Headless boot test: runs the disk image in v86 under Node and watches the
// kernel log on the serial port.
//
// usage: node test/boot.mjs [image] [--until TEXT] [--timeout SECONDS]
//        [--keys TEXT] [--shot FILE.png]
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { deflateSync } from "node:zlib";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const vendor = join(root, "web/vendor/v86");
const { V86 } = await import(join(vendor, "libv86.mjs"));

const args = process.argv.slice(2);
const opt = (name, dflt) => {
    const i = args.indexOf(name);
    return i >= 0 ? args[i + 1] : dflt;
};
const image = args[0] && !args[0].startsWith("--") ? args[0] : join(root, "build/ajanta.img");
const until = opt("--until", "AJANTA READY");
const timeout = Number(opt("--timeout", "60"));
const keys = opt("--keys", null);
const shot = opt("--shot", null);

const buf = (p) => { const b = readFileSync(p); return b.buffer.slice(b.byteOffset, b.byteOffset + b.length); };
const emu = new V86({
    wasm_path: join(vendor, "v86.wasm"),
    bios: { buffer: buf(join(vendor, "seabios.bin")) },
    vga_bios: { buffer: buf(join(vendor, "vgabios.bin")) },
    hda: { buffer: buf(image) },
    memory_size: 64 << 20,
    vga_memory_size: 8 << 20,
    autostart: true,
    disable_speaker: true,
});

let log = "";
let done = false;
let ready = false;
emu.add_listener("serial0-output-byte", (b) => {
    const c = String.fromCharCode(b);
    if (c !== "\r") process.stdout.write(c);
    log += c;
    if (!ready && log.includes("AJANTA READY")) {
        ready = true;
        if (keys) sendKeys();
    }
    if (!done && ready && log.includes(until)) {
        done = true;
        finish(0);
    }
    if (log.includes("KERNEL PANIC")) setTimeout(() => finish(1), 200);
});

function png(w, h, rgba) {
    const crc = (b) => { let c = ~0; for (const x of b) { c ^= x; for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xEDB88320 & -(c & 1)); } return ~c >>> 0; };
    const chunk = (t, d) => { const l = Buffer.alloc(4); l.writeUInt32BE(d.length); const td = Buffer.concat([Buffer.from(t), d]); const c = Buffer.alloc(4); c.writeUInt32BE(crc(td)); return Buffer.concat([l, td, c]); };
    const raw = Buffer.alloc((w * 3 + 1) * h);
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) {
        const s = (y * w + x) * 4, d = y * (w * 3 + 1) + 1 + x * 3;
        raw[d] = rgba[s + 2]; raw[d + 1] = rgba[s + 1]; raw[d + 2] = rgba[s]; // BGRX -> RGB
    }
    const ihdr = Buffer.alloc(13); ihdr.writeUInt32BE(w); ihdr.writeUInt32BE(h, 4); ihdr[8] = 8; ihdr[9] = 2;
    return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

// Parts separated by | are typed 1.5 s apart.
async function sendKeys() {
    for (const part of keys.split("|")) {
        await new Promise((r) => setTimeout(r, 1500));
        emu.keyboard_send_text(part.replace(/\\n/g, "\n"));
    }
}

async function finish(code) {
    if (shot) {
        await new Promise((r) => setTimeout(r, 1500));
        const vga = emu.v86.cpu.devices.vga;
        const w = vga.svga_width || 800, h = vga.svga_height || 600;
        mkdirSync(dirname(shot), { recursive: true });
        writeFileSync(shot, png(w, h, vga.svga_memory.subarray(0, w * h * 4)));
        console.log(`\n[test] screenshot ${w}x${h} -> ${shot}`);
    }
    emu.destroy();
    console.log(code ? "\n[test] FAILED" : `\n[test] saw "${until}"`);
    process.exit(code);
}

setTimeout(() => { if (!done) { console.log(`\n[test] timeout after ${timeout}s`); finish(1); } }, timeout * 1000);
