#!/bin/sh
# Builds build/ajanta.img: bootloader + kernel + file system.
set -e
cd "$(dirname "$0")"
mkdir -p build
nasm -f bin boot/boot.asm -o build/boot.bin
(cd kernel && cargo build --release)
(cd user && cargo build --release)
# The design notes are copied onto the OS's own disk under /docs.
rm -rf build/rootfs && mkdir -p build/rootfs/docs
cp -r rootfs/. build/rootfs/
cp docs/*.md build/rootfs/docs/
# Screenshots of Ajanta itself, for the Photos app.
mkdir -p build/rootfs/home/guest/pictures
# reader.png shows a Wikipedia photo with its own license, so it stays off the disk.
for f in docs/images/*.png; do [ "$(basename "$f")" = reader.png ] || cp "$f" build/rootfs/home/guest/pictures/; done
mkdir -p build/rootfs/bin
for p in user/src/bin/*.rs; do
    n=$(basename "$p" .rs)
    cp "user/target/i586-unknown-linux-gnu/release/$n" "build/rootfs/bin/$n"
done
cargo run --quiet --release --manifest-path tools/mkimage/Cargo.toml -- \
    build/boot.bin kernel/target/i586-unknown-linux-gnu/release/kernel build/ajanta.img build/rootfs
gzip -9 -n -c build/ajanta.img > web/ajanta.img.gz
