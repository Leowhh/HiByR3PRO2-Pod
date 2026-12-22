"""Convert a little-endian XRGB8888 framebuffer dump for the RGB666 panel.

usage: fb2png.py <raw> <out.png> [width] [height] [stride_px] [top_row] [32]
The optional final 32 is accepted for existing capture scripts.
"""
import sys
import struct
import zlib


def main():
    if not 3 <= len(sys.argv) <= 8 or (len(sys.argv) == 8 and sys.argv[7] != "32"):
        raise SystemExit(__doc__)
    raw = sys.argv[1]
    out = sys.argv[2]
    w = int(sys.argv[3]) if len(sys.argv) > 3 else 480
    h = int(sys.argv[4]) if len(sys.argv) > 4 else 720
    stride = int(sys.argv[5]) if len(sys.argv) > 5 else w
    top = int(sys.argv[6]) if len(sys.argv) > 6 else 0
    if min(w, h) < 1 or stride < w or top < 0:
        raise SystemExit("invalid framebuffer geometry")
    with open(raw, "rb") as src:
        src.seek(top * stride * 4)
        data = src.read(h * stride * 4)
    if len(data) != h * stride * 4:
        raise SystemExit("raw too short for XRGB8888 framebuffer")
    rows = []
    for y in range(h):
        base = y * stride * 4
        bgrx = data[base:base + w * 4]
        row = bytearray(1 + w * 3)  # PNG filter 0, followed by RGB triples
        row[1::3], row[2::3], row[3::3] = bgrx[2::4], bgrx[1::4], bgrx[0::4]
        rows.append(row)
    rawimg = b"".join(rows)

    def chunk(tag, payload):
        return (
            struct.pack(">I", len(payload))
            + tag
            + payload
            + struct.pack(">I", zlib.crc32(tag + payload) & 0xFFFFFFFF)
        )

    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(rawimg, 6))
    png += chunk(b"IEND", b"")
    with open(out, "wb") as dst:
        dst.write(png)


if __name__ == "__main__":
    main()
