"""Single-page dumps from fb-read. The unused X byte is never a colour."""
import re
import struct

WIDTH, HEIGHT = 480, 720
STRIDE = WIDTH * 4
PAGE_BYTES = HEIGHT * STRIDE


def capture_ok(info):
    return bool(re.fullmatch(
        rf"FB_CAPTURE y=(0|{HEIGHT}) mono_us=\d+ bytes={PAGE_BYTES}", info.strip()))


def rgb_at(raw, x, y):
    i = y * STRIDE + x * 4
    return raw[i + 2], raw[i + 1], raw[i]


def visible_pixels(raw, y0, y1):
    """Iterate an entire band in row order, comparing only visible RGB."""
    if len(raw) != PAGE_BYTES:
        raise ValueError("unexpected XRGB8888 framebuffer size")
    rows = memoryview(raw)[y0 * STRIDE:y1 * STRIDE]
    return (pixel & 0xffffff for pixel, in struct.iter_unpack("<I", rows))
