"""Écrit assets/aeria.ico : même dessin et mêmes nombres que src/logo.rs, dont un test compare les deux.
Usage : python tools/logo.py [aperçu.png]"""
import struct, sys, zlib
from math import hypot
from pathlib import Path

root = Path(__file__).resolve().parent.parent
CORNER, ORB = 22.5, 27.0
BACK = (29, 32, 48), (15, 17, 25)
COLORS = (255, 143, 208), (155, 107, 255), (79, 211, 250)
HALO = 46.0, 0.55, 0.6
SHINE = 45.0, 35.0, 14.0, 8.0, 0.85


def clamp(v, top=1.0):
    return min(top, max(0.0, v))


def mix(a, b, t):
    return tuple(p + (q - p) * t for p, q in zip(a, b))


def rgba(n):
    k, px = n / 100, []
    cover = lambda d: clamp(0.5 - d * k)
    for i in range(n * n):
        x, y = (i % n + 0.5) / k, (i // n + 0.5) / k
        far = hypot(x - 50, y - 50)
        c = mix(*BACK, (x + y) / 200)
        c = mix(c, COLORS[1], HALO[2] * clamp((1 - far / HALO[0]) / (1 - HALO[1])))
        t = clamp((x + y - 100 + 2 * ORB) / (2 * ORB), 2.0)
        c = mix(c, mix(COLORS[0], COLORS[1], t) if t < 1 else mix(COLORS[1], COLORS[2], t - 1), cover(far - ORB))
        sx, sy, rx, ry, top = SHINE
        dx, dy = x - sx, y - sy
        h, slope = hypot(dx / rx, dy / ry), max(hypot(dx / rx**2, dy / ry**2), 1e-9)
        c = mix(c, (255, 255, 255), cover(h * (h - 1) / slope) * top * clamp((ry - dy) / (2 * ry)))
        qx, qy = (abs(v - 50) - (50 - CORNER) for v in (x, y))
        edge = hypot(max(qx, 0), max(qy, 0)) + min(max(qx, qy), 0) - CORNER
        px.append(bytes(int(v + 0.5) for v in (*c, cover(edge) * 255)))
    return px


def png(n, px):
    part = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    rows = b"".join(b"\0" + b"".join(px[y * n:(y + 1) * n]) for y in range(n))
    return b"\x89PNG\r\n\x1a\n" + part(b"IHDR", struct.pack(">IIBBBBB", n, n, 8, 6, 0, 0, 0)) + part(b"IDAT", zlib.compress(rows, 9)) + part(b"IEND", b"")


def bmp(n, px):
    rows = b"".join(bytes((p[2], p[1], p[0], p[3])) for y in reversed(range(n)) for p in px[y * n:(y + 1) * n])
    mask = b"\0" * ((n + 31) // 32 * 4 * n)
    return struct.pack("<IiiHHIIiiII", 40, n, 2 * n, 1, 32, 0, len(rows) + len(mask), 0, 0, 0, 0) + rows + mask


sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256]
images = [(png if n == 256 else bmp)(n, rgba(n)) for n in sizes]
head, at = struct.pack("<HHH", 0, 1, len(sizes)), 6 + 16 * len(sizes)
for n, b in zip(sizes, images):
    head += struct.pack("<BBBBHHII", n % 256, n % 256, 0, 0, 1, 32, len(b), at)
    at += len(b)
(root / "assets/aeria.ico").write_bytes(head + b"".join(images))
if len(sys.argv) > 1:
    Path(sys.argv[1]).write_bytes(images[-1])
