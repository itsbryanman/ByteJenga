#!/usr/bin/env sh
# Ordinary PNGs written by mainstream encoders from generated test patterns.
# No third-party image content; every pixel is synthesized by the tool.
set -eu
cd "$(dirname "$0")/inputs"
rm -f ./*.png
ffmpeg -v error -f lavfi -i testsrc2=size=640x480:rate=1 -frames:v 1 ffmpeg-testsrc2.png
ffmpeg -v error -f lavfi -i mandelbrot=size=512x512:rate=1 -frames:v 1 ffmpeg-mandelbrot.png
magick -seed 7 -size 512x384 plasma:fractal magick-plasma.png
magick -size 400x300 gradient:navy-orange -font DejaVu-Sans -pointsize 40 -fill white -annotate +40+160 'ByteJenga' magick-gradient-text.png 2>/dev/null \
  || magick -size 400x300 gradient:navy-orange magick-gradient-text.png
python3 - <<'PY'
from PIL import Image
im = Image.new("RGBA", (300, 300))
px = im.load()
for y in range(300):
    for x in range(300):
        px[x, y] = (x * 255 // 299, y * 255 // 299, (x ^ y) & 255, 255 if (x - 150) ** 2 + (y - 150) ** 2 < 140 ** 2 else 0)
im.save("pillow-rgba-default.png")
im.convert("P", palette=Image.ADAPTIVE, colors=64).save("pillow-palette-optimized.png", optimize=True)
PY
ls -l
