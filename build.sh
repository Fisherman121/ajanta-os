#!/bin/sh
# Builds build/ajanta.img: bootloader + kernel + file system.
set -e
cd "$(dirname "$0")"
mkdir -p build
nasm -f bin boot/boot.asm -o build/boot.bin
(cd kernel && cargo build --release)
cargo run --quiet --release --manifest-path tools/mkimage/Cargo.toml -- \
    build/boot.bin kernel/target/i586-unknown-linux-gnu/release/kernel build/ajanta.img rootfs
gzip -9 -n -c build/ajanta.img > web/ajanta.img.gz
