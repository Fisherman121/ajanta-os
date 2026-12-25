// Boots the Ajanta disk image in v86 and keeps the file system part of the
// disk in IndexedDB, so files saved inside the OS survive a reload.
import { V86 } from "./vendor/v86/libv86.mjs";

const FS_OFFSET = 2048 * 512; // the file system starts at LBA 2048
const TZ_OFFSET = 0x1b8;      // where the kernel reads the UTC offset
const status = document.getElementById("status");

function db() {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open("ajanta", 1);
    req.onupgradeneeded = () => req.result.createObjectStore("disk");
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

async function idb(mode, fn) {
  const d = await db();
  return new Promise((resolve, reject) => {
    const tx = d.transaction("disk", mode);
    const req = fn(tx.objectStore("disk"));
    tx.oncomplete = () => resolve(req && req.result);
    tx.onerror = () => reject(tx.error);
  });
}

/// FNV-1a over the file system as shipped, to tell releases apart.
function fingerprint(bytes) {
  const words = new Uint32Array(bytes.buffer, bytes.byteOffset, bytes.byteLength >> 2);
  let h = 0x811c9dc5;
  for (let i = 0; i < words.length; i++) {
    h = Math.imul(h ^ words[i], 0x01000193);
  }
  return h >>> 0;
}

let base = 0;

async function loadImage() {
  // "no-cache" still uses the browser's copy, but only after asking the
  // server whether it changed, so a new release boots straight away.
  const res = await fetch("ajanta.img.gz", { cache: "no-cache" });
  const stream = res.body.pipeThrough(new DecompressionStream("gzip"));
  const image = new Uint8Array(await new Response(stream).arrayBuffer());
  // Bootloader and kernel always come from the fresh image; the file
  // system comes from the saved copy if there is one, and if it was saved
  // from this same release. A saved disk from an older release would hide
  // the programs and files the new one adds, so that one is dropped.
  base = fingerprint(image.subarray(FS_OFFSET));
  try {
    const saved = await idb("readonly", (s) => s.get("fs"));
    const from = await idb("readonly", (s) => s.get("base"));
    if (saved && saved.byteLength === image.length - FS_OFFSET && from === base) {
      image.set(new Uint8Array(saved), FS_OFFSET);
      status.textContent = "Restored your saved files";
    } else if (saved) {
      status.textContent = "Ajanta was updated, so this is a fresh disk";
    }
  } catch (e) {
    console.warn("no saved disk", e);
  }
  const minutesEast = -new Date().getTimezoneOffset();
  new DataView(image.buffer).setInt16(TZ_OFFSET, minutesEast, true);
  return image;
}

let saveTimer = null;
function scheduleSave(image) {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(async () => {
    try {
      await idb("readwrite", (s) => s.put(image.slice(FS_OFFSET).buffer, "fs"));
      await idb("readwrite", (s) => s.put(base, "base"));
      status.textContent = "Saved to this browser";
    } catch (e) {
      status.textContent = "Could not save files in this browser";
    }
  }, 1500);
}

const image = await loadImage();
status.textContent = "Booting";

const emulator = new V86({
  wasm_path: "vendor/v86/v86.wasm",
  bios: { url: "vendor/v86/seabios.bin" },
  vga_bios: { url: "vendor/v86/vgabios.bin" },
  hda: { buffer: image.buffer },
  memory_size: 64 << 20,
  vga_memory_size: 8 << 20,
  screen_container: document.getElementById("screen"),
  autostart: true,
  disable_speaker: true,
  // v86's "fetch" network: DHCP, DNS and ping are answered inside the
  // emulator, and HTTP on port 80 is carried out with the browser's fetch.
  net_device: { type: "ne2k", relay_url: "fetch" },
});

let line = "";
emulator.add_listener("serial0-output-byte", (b) => {
  const c = String.fromCharCode(b);
  if (c === "\n") {
    if (line.startsWith("[ ok ]") || line.startsWith("[fail]")) status.textContent = line;
    if (line.includes("AJANTA LOGIN")) status.textContent = "Press Enter or click Log in";
    if (line.includes("AJANTA READY")) status.textContent = "Running";
    line = "";
  } else if (c !== "\r") {
    line += c;
  }
});
emulator.add_listener("ide-write-end", () => scheduleSave(image));

// Clipboard both ways, through the VMware backdoor the kernel speaks.
document.addEventListener("paste", (e) => {
  const text = e.clipboardData && e.clipboardData.getData("text/plain");
  if (text) {
    emulator.bus.send("vmware-clipboard-host", new TextEncoder().encode(text));
    e.preventDefault();
  }
});
emulator.add_listener("vmware-clipboard-guest", (bytes) => {
  const text = new TextDecoder().decode(bytes);
  if (navigator.clipboard) navigator.clipboard.writeText(text).catch(() => {});
  status.textContent = `Copied ${bytes.length} bytes from Ajanta`;
});

// Touch: v86 only turns a tap into a click, so dragging a window or
// drawing in Paint would not work on a phone. One finger acts as the
// left mouse button here, at the point it touches. The handlers stop the
// events before v86's own listeners on the window see them.
const screen = document.getElementById("screen");
function touchAt(e) {
  const t = e.changedTouches[0];
  const r = screen.querySelector("canvas").getBoundingClientRect();
  emulator.bus.send("mouse-absolute", [t.clientX - r.left, t.clientY - r.top, r.width, r.height]);
}
for (const [type, down] of [["touchstart", true], ["touchmove", null], ["touchend", false], ["touchcancel", false]]) {
  screen.addEventListener(type, (e) => {
    if (e.touches.length > 1) return; // leave pinch zoom to the browser
    e.preventDefault();
    e.stopPropagation();
    touchAt(e);
    if (down !== null) emulator.bus.send("mouse-click", [down, false, false]);
  }, { passive: false });
}

// Full screen gives the 800x600 desktop the whole display, which matters
// most on a phone; turning the phone sideways then fills it.
document.getElementById("fullscreen").onclick = async () => {
  try {
    await screen.requestFullscreen();
    if (window.screen.orientation && window.screen.orientation.lock) {
      await window.screen.orientation.lock("landscape").catch(() => {});
    }
  } catch (e) {
    status.textContent = "This browser does not allow full screen here";
  }
};

document.getElementById("keyboard").onclick = () => document.querySelector(".phone_keyboard").focus();
document.getElementById("restart").onclick = () => emulator.restart();
document.getElementById("reset").onclick = async () => {
  if (!confirm("Erase the files you saved in Ajanta on this device?")) return;
  await idb("readwrite", (s) => s.delete("fs"));
  location.reload();
};
