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
// --do "click:55,40;;type:ls\n;;wait:500;;rclick:10,10;;key:0x1c" runs after boot.
const actions = opt("--do", null);
const shot = opt("--shot", null);

const diskExpect = opt("--disk-has", null);
const buf = (p) => { const b = readFileSync(p); return b.buffer.slice(b.byteOffset, b.byteOffset + b.length); };
let disk;
const emu = new V86({
    wasm_path: join(vendor, "v86.wasm"),
    bios: { buffer: buf(join(vendor, "seabios.bin")) },
    vga_bios: { buffer: buf(join(vendor, "vgabios.bin")) },
    hda: { buffer: (disk = buf(image)) },
    memory_size: 64 << 20,
    vga_memory_size: 8 << 20,
    autostart: true,
    disable_speaker: true,
    net_device: { type: "ne2k", relay_url: "fetch" },
});

let log = "";
let done = false;
let ready = false;
let loggedIn = false;
emu.add_listener("vmware-clipboard-guest", (b) => console.log(`\n[test] guest clipboard: ${new TextDecoder().decode(b).slice(0, 40)}`));
emu.add_listener("serial0-output-byte", (b) => {
    const c = String.fromCharCode(b);
    if (c !== "\r") process.stdout.write(c);
    log += c;
    if (!loggedIn && log.includes("AJANTA LOGIN")) {
        loggedIn = true;
        setTimeout(() => emu.keyboard_send_text("\n"), 300);
    }
    if (!ready && log.includes("AJANTA READY")) {
        ready = true;
        if (keys) sendKeys();
        if (actions) runActions();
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

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function runActions() {
    await sleep(800);
    for (const a of actions.split(";;")) {
        const [op, arg = ""] = [a.slice(0, a.indexOf(":")), a.slice(a.indexOf(":") + 1)];
        if (op === "click" || op === "rclick" || op === "move") {
            const [x, y] = arg.split(",").map(Number);
            emu.bus.send("mouse-absolute", [x, y, 800, 600]);
            await sleep(100);
            if (op !== "move") {
                const r = op === "rclick";
                emu.bus.send("mouse-click", [!r, false, r]);
                await sleep(120);
                emu.bus.send("mouse-click", [false, false, false]);
            }
        } else if (op === "down" || op === "drag") {
            const [x, y] = arg.split(",").map(Number);
            emu.bus.send("mouse-absolute", [x, y, 800, 600]);
            if (op === "down") emu.bus.send("mouse-click", [true, false, false]);
            await sleep(40);
            continue;
        } else if (op === "up") {
            emu.bus.send("mouse-click", [false, false, false]);
        } else if (op === "paste") {
            emu.bus.send("vmware-clipboard-host", new TextEncoder().encode(arg.replace(/\\n/g, "\n")));
        } else if (op === "type") {
            emu.keyboard_send_text(arg.replace(/\\n/g, "\n"));
        } else if (op === "key") {
            emu.keyboard_send_scancodes(arg.split(",").map(Number));
        }
        await sleep(op === "wait" ? Number(arg) : 700);
    }
    if (until === "ACTIONS DONE") { done = true; finish(0); }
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
    if (diskExpect) {
        const found = Buffer.from(disk).includes(diskExpect);
        console.log(`\n[test] disk buffer ${found ? "contains" : "does not contain"} "${diskExpect}"`);
        if (!found) code = 1;
    }
    emu.destroy();
    console.log(code ? "\n[test] FAILED" : `\n[test] saw "${until}"`);
    process.exit(code);
}

setTimeout(() => { if (!done) { console.log(`\n[test] timeout after ${timeout}s`); finish(1); } }, timeout * 1000);
