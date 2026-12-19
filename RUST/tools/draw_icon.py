"""Draw Keyloom's original vector mark and antialiased Windows icons; stdlib only."""
from pathlib import Path
import math
import struct
import zlib

ROOT = Path(__file__).resolve().parents[1] / "assets"
SVG = '''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
<defs><linearGradient id="bg" x2="1" y2="1"><stop stop-color="#172c30"/><stop offset="1" stop-color="#0d151e"/></linearGradient>
<linearGradient id="mint" x2="0.8" y2="1"><stop stop-color="#8ff8df"/><stop offset="1" stop-color="#3ac8b1"/></linearGradient></defs>
<rect x="8" y="8" width="240" height="240" rx="60" fill="url(#bg)"/>
<rect x="9" y="9" width="238" height="238" rx="59" fill="none" stroke="#35525a" stroke-width="2"/>
<rect x="52" y="53" width="29" height="150" rx="13" fill="url(#mint)"/>
<path d="M100 128 164 61Q173 52 183 61L185 63Q194 72 185 82L139 128 187 176Q196 186 186 195L183 198Q174 207 164 197Z" fill="url(#mint)"/>
<rect x="178" y="108" width="26" height="13" rx="6.5" fill="#a590ff"/>
<rect x="163" y="132" width="41" height="13" rx="6.5" fill="#a590ff"/>
</svg>'''

def rounded(x, y, box, radius):
    x0, y0, x1, y1 = box
    if not (x0 <= x <= x1 and y0 <= y <= y1):
        return False
    cx = max(x0 + radius, min(x, x1 - radius))
    cy = max(y0 + radius, min(y, y1 - radius))
    return (x - cx) ** 2 + (y - cy) ** 2 <= radius ** 2

def polygon(x, y, points):
    inside = False
    j = len(points) - 1
    for i, (xi, yi) in enumerate(points):
        xj, yj = points[j]
        if (yi > y) != (yj > y) and x < (xj - xi) * (y - yi) / (yj - yi) + xi:
            inside = not inside
        j = i
    return inside

def color_at(x, y):
    if not rounded(x, y, (8, 8, 248, 248), 60):
        return (0, 0, 0, 0)
    t = (x + y) / 512
    bg = tuple(round(a * (1 - t) + b * t) for a, b in zip((23, 44, 48), (13, 21, 30)))
    if not rounded(x, y, (10, 10, 246, 246), 58):
        bg = (53, 82, 90)
    k = [(100, 128), (172, 54), (195, 73), (139, 128), (196, 185), (176, 205)]
    if rounded(x, y, (52, 53, 81, 203), 13) or polygon(x, y, k):
        bg = tuple(round(a * (1 - t) + b * t) for a, b in zip((143, 248, 223), (58, 200, 177)))
    if rounded(x, y, (178, 108, 204, 121), 6.5) or rounded(x, y, (163, 132, 204, 145), 6.5):
        bg = (165, 144, 255)
    return (*bg, 255)

def png(size):
    samples = 3
    data = bytearray()
    for py in range(size):
        data.append(0)
        for px in range(size):
            values = [color_at((px + (sx + .5) / samples) * 256 / size,
                               (py + (sy + .5) / samples) * 256 / size)
                      for sy in range(samples) for sx in range(samples)]
            alpha = sum(v[3] for v in values)
            rgb = [round(sum(v[i] * v[3] for v in values) / alpha) if alpha else 0 for i in range(3)]
            data.extend((*rgb, round(alpha / samples ** 2)))
    def chunk(kind, raw):
        return struct.pack('>I', len(raw)) + kind + raw + struct.pack('>I', zlib.crc32(kind + raw))
    return b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', size, size, 8, 6, 0, 0, 0)) + chunk(b'IDAT', zlib.compress(data, 9)) + chunk(b'IEND', b'')

if __name__ == '__main__':
    ROOT.mkdir(exist_ok=True)
    (ROOT / 'keyloom.svg').write_text(SVG, encoding='utf-8')
    sizes = (16, 24, 32, 48, 64, 128, 256)
    images = [png(size) for size in sizes]
    offset = 6 + 16 * len(sizes)
    entries = bytearray()
    for size, blob in zip(sizes, images):
        entries.extend(struct.pack('<BBBBHHII', size % 256, size % 256, 0, 0, 1, 32, len(blob), offset))
        offset += len(blob)
    (ROOT / 'keyloom.ico').write_bytes(struct.pack('<HHH', 0, 1, len(sizes)) + entries + b''.join(images))
    (ROOT / 'keyloom.png').write_bytes(images[-1])
    print('Drawn: assets/keyloom.svg, keyloom.png, keyloom.ico')
