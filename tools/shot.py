"""Convertit en PNG les captures de `aeria <dossier>` (compilé avec --features shot), sur un fond uni.

    python tools/shot.py <dossier> [fond RRGGBB]
"""
import pathlib
import re
import struct
import sys
import zlib


def png(path, w, h, rgb):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    rows = b"".join(b"\0" + rgb[y * w * 3:(y + 1) * w * 3] for y in range(h))
    head = struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def main():
    folder = pathlib.Path(sys.argv[1])
    bg = bytes.fromhex(sys.argv[2] if len(sys.argv) > 2 else "3a4a5c")
    for raw in folder.glob("*.raw"):
        w, h = map(int, re.search(r"_(\d+)x(\d+)$", raw.stem).groups())
        px = raw.read_bytes()
        out = bytearray(w * h * 3)
        left = [255 - a for a in px[3::4]]
        for c in range(3):  # BGRA prémultiplié -> RVB
            back = [bg[c] * a // 255 for a in range(256)]
            out[c::3] = bytes(min(255, v + back[a]) for v, a in zip(px[2 - c::4], left))
        png(raw.with_name(raw.stem.rsplit("_", 1)[0] + ".png"), w, h, bytes(out))
        raw.unlink()


main()
