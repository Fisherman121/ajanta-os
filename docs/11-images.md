# 11. Pictures: PNG and JPEG from scratch

Files: `kernel/src/image/` (`inflate.rs`, `png.rs`, `jpeg.rs`, `mod.rs`), `kernel/src/apps/photos.rs`, `tools/imgcheck/`, `test/images/`

The Photos app and the Reader show PNG and JPEG pictures. Both formats are decoded by code written for Ajanta, with no libraries.

## PNG

A PNG file is a list of chunks. `IHDR` gives the size and pixel format, `PLTE` and `tRNS` give a palette and transparency, and the `IDAT` chunks together hold one zlib stream of the pixel rows.

**Inflate.** zlib is a two-byte header, a DEFLATE stream and an Adler-32 checksum. DEFLATE is a series of blocks, each stored as is or compressed with Huffman codes, either the fixed ones from the RFC or ones sent at the start of the block (those code lengths are themselves Huffman coded). A decoded symbol is a literal byte, the end of the block, or a length; a length is followed by a distance, and the decoder copies that many bytes from that far back in its own output (LZ77). The copy goes byte by byte because it may overlap what it is writing: distance 1, length 100 repeats one byte 100 times.

Huffman codes are canonical: only the length of each symbol's code is sent, and codes of one length are consecutive numbers. So decoding needs no tree. Reading one bit at a time, the decoder knows how many codes of each length exist and whether the bits so far fall inside that length's range (the method in zlib's `puff.c`).

**Filters.** Each row starts with a filter byte. The encoder stored each byte as the difference from a prediction: the byte to the left, the one above, their average, or the Paeth predictor (whichever of left, above and upper-left is closest to left + above - upper-left). Undoing it adds the prediction back, using bytes already decoded.

**Formats.** Greyscale, RGB, palette, grey with alpha and RGBA, at 1 to 16 bits per sample; samples below 8 bits are unpacked from each byte, 16-bit ones keep their high byte. Adam7 interlaced files are seven smaller images, each a regular grid of the pixels, decoded and filtered separately.

## JPEG

A baseline JPEG stores the picture as 8x8 blocks of frequencies instead of pixels.

1. **Tables.** `DQT` gives quantisation tables, `DHT` Huffman tables, `SOF0` the size and the components (Y, Cb, Cr) with their sampling factors, `DRI` the restart interval.
2. **Entropy decoding.** For each block, the DC coefficient is coded as the difference from the previous block's, and the 63 AC coefficients as (run of zeros, size) pairs followed by the value's bits, in zig-zag order from low to high frequency. A 0xFF byte in the data is followed by a stuffed zero; any other byte after 0xFF is a marker.
3. **Dequantise** by multiplying each coefficient by its table entry.
4. **Inverse DCT.** Each pixel is a sum of 64 cosines weighted by the coefficients. Done as two passes of the 1-D transform (rows, then columns), 1,024 multiplications per block instead of 4,096, in fixed point with a table of cos(k pi / 16) times 8192, since the kernel avoids floating point.
5. **Colour.** Cb and Cr are often stored at half resolution (4:2:0) and are repeated to full size, then YCbCr is converted to RGB with the BT.601 coefficients in 16.16 fixed point.

Progressive JPEGs send all blocks several times with more detail each pass. They are refused with a message rather than decoded wrongly.

## Showing them

`Image::draw` scales a picture into a canvas. When shrinking, each screen pixel averages up to a 4x4 grid of the source pixels under it, weighted by alpha, which is much less blocky than picking one pixel. Transparent pixels are blended over what is already drawn.

The Reader fetches a page's first six pictures after its text is on screen, one at a time over Ajanta's own TCP/IP stack, and relays the page out as each arrives.

## Testing

`tools/imgcheck` compiles the kernel's decoder files for the host (they only use `core` and `alloc`) and compares their output with pixels Pillow produced, for every PNG colour type and depth, interlacing, and JPEG with 4:4:4, 4:2:2, 4:2:0, greyscale and restart markers. PNG must match exactly. JPEG must be within a mean error of 2.5 per channel, since inverse DCTs round differently and libjpeg interpolates subsampled colour where Ajanta repeats it. CI runs it on every push.

## Saving PNG files

Paint saves its drawings as PNG, through an encoder in `image/png.rs` and a DEFLATE compressor in `image/deflate.rs`. Each row is filtered with Sub, which turns a run of one colour into a run of zero bytes. The compressor finds repeats with a hash of the next three bytes and a chain of earlier positions with the same hash, searched up to 32 deep, and writes them with the fixed Huffman code, which needs no table in the file. A 480 by 300 drawing that is 432 KB as raw pixels comes to about 5 KB. Data with no repeats would grow under the fixed code, so the compressor then falls back to stored blocks. `imgcheck` encodes test pictures and decodes them again with Ajanta's own decoder, and the files also open in other programs.

## Questions to expect

- *Why does DEFLATE need both Huffman coding and LZ77?* LZ77 removes repeated strings; Huffman coding then gives short codes to the literals, lengths and distances that are common.
- *Why is JPEG lossy and PNG not?* Quantisation throws away precision in high frequencies, which the eye notices least. Everything else in both formats is exact.
- *How fast is it?* An 800x600 PNG decodes in 150 to 750 ms inside the emulator, and the editor screenshot as a JPEG in about 300 ms.
- *Why the fixed Huffman code and not a custom one?* A custom code saves a little on varied data but needs code-length tables and their own encoding. For drawings, almost all the gain comes from long matches, which the fixed code handles as well.
