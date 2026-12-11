"""Convert an r3 flicker-free RGB565 framebuffer dump to PNG.

usage: fb2png.py <raw> <out.png> [width] [height] [stride_px] [top_px]

Pure stdlib (zlib) so it runs anywhere.
"""
import sys
import struct
import zlib


def main():
    raw = sys.argv[1]
    out = sys.argv[2]
    w = int(sys.argv[3]) if len(sys.argv) > 3 else 480
    h = int(sys.argv[4]) if len(sys.argv) > 4 else 720
    stride = int(sys.argv[5]) if len(sys.argv) > 5 else w
    top = int(sys.argv[6]) if len(sys.argv) > 6 else 0
    data = open(raw, "rb").read()
    off = top * stride * 2
    need = off + h * stride * 2
    if len(data) < need:
        raise SystemExit("raw too short: %d < %d" % (len(data), need))
    rows = []
    for y in range(h):
        base = off + y * stride * 2
        row = bytearray(w * 3 + 1)
        row[0] = 0
        o = 1
        for x in range(w):
            v = data[base + x * 2] | (data[base + x * 2 + 1] << 8)
            r = (v >> 11) & 0x1F
            g = (v >> 5) & 0x3F
            b = v & 0x1F
            row[o] = (r * 255 + 15) // 31
            row[o + 1] = (g * 255 + 31) // 63
            row[o + 2] = (b * 255 + 15) // 31
            o += 3
        rows.append(bytes(row))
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
    open(out, "wb").write(png)


if __name__ == "__main__":
    main()
