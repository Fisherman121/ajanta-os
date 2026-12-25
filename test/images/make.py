"""Makes the test images for tools/imgcheck, with Pillow, and the expected
pixels next to each. Run once by hand: the outputs are committed, so the
check itself needs nothing but Rust."""
import struct
from PIL import Image, ImageDraw

def scene(w, h, mode="RGBA"):
    im = Image.new("RGBA", (w, h), (238, 233, 221, 255))
    d = ImageDraw.Draw(im)
    for y in range(h):
        d.line([(0, y), (w // 3, y)], fill=(y * 255 // h, 60, 200 - y * 150 // h, 255))
    d.ellipse([w // 3, h // 6, w * 5 // 6, h * 5 // 6], fill=(196, 68, 29, 255), outline=(30, 28, 25, 255), width=3)
    d.rectangle([w // 8, h // 2, w // 2, h - 4], fill=(30, 28, 25, 128))
    d.text((6, 6), "Ajanta", fill=(30, 28, 25, 255))
    return im

def save(im, name, **kw):
    im.save(name, **kw)
    ref = Image.open(name).convert("RGBA")
    with open(name.rsplit(".", 1)[0] + ".rgba", "wb") as f:
        f.write(struct.pack("<II", ref.width, ref.height) + ref.tobytes())

base = scene(97, 61)
save(base, "rgba8.png")
save(base.convert("RGB"), "rgb8.png")
save(base.convert("RGB"), "rgb8-interlaced.png", interlace=1)
save(base.convert("L"), "grey8.png")
save(base.convert("L").convert("1"), "grey1.png")
save(base.convert("RGB").quantize(16), "palette4.png", bits=4)
save(base.quantize(200), "palette8.png")
# 16-bit grey: Pillow reads these back clipped, so write the expected
# pixels (the high byte) directly.
grey = base.convert("L")
g16 = Image.new("I;16", grey.size)
g16.putdata([v * 257 for v in grey.tobytes()])
g16.save("grey16.png")
with open("grey16.rgba", "wb") as f:
    f.write(struct.pack("<II", *grey.size) + grey.convert("RGBA").tobytes())
save(base.convert("RGB"), "rgb-q90-444.jpg", quality=90, subsampling=0)
save(base.convert("RGB"), "rgb-q75-420.jpg", quality=75, subsampling=2)
save(base.convert("RGB"), "rgb-q85-422.jpg", quality=85, subsampling=1)
save(base.convert("L"), "grey.jpg", quality=85)
save(scene(160, 96).convert("RGB"), "restart.jpg", quality=80, restart_marker_blocks=3)
