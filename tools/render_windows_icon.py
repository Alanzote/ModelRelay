"""Run python tools/render_windows_icon.py to regenerate the checked-in ICO."""
from math import hypot
from pathlib import Path
from struct import pack

SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)


def sample(x, y):
    # Draw on a 16-unit grid. Round the tile with a narrow inset bevel.
    edge = 3.35 - hypot(max(abs(x - 8) - 4, 0), max(abs(y - 8) - 4, 0))
    if edge < 0:
        return None

    # Square stems, folded diagonals and a cyan return stroke.
    if 3 <= x < 13 and 4 <= y < 12:
        if x < 5 or x >= 11:
            return (255, 255, 255)
        distance = abs(x - 8)
        if 7.9 - 1.3 * distance <= y < 11.3 - 1.3 * distance:
            return (79, 242, 255) if x >= 8 else (255, 255, 255)

    t = (x + 1.5 * y) / 40
    light = max(0, 1 - edge * 3) * (32 - 3 * y)
    return (53 - 34 * t + light, 34 + 78 * t + light, 146 + 90 * t + light)


def bitmap(size):
    # ICO DIBs use bottom-up BGRA with a separate DWORD-aligned AND mask.
    pixels = bytearray()
    stride = ((size + 31) // 32) * 4
    mask = bytearray(stride * size)
    n = 8 if size <= 64 else 4
    scale = 16 / (size * n)
    offsets = [(i + 0.5) * scale for i in range(size * n)]
    for row in range(size):
        y = (size - row - 1) * n
        for col in range(size):
            x = col * n
            colors = [rgb for v in offsets[y:y+n] for u in offsets[x:x+n]
                      if (rgb := sample(u, v))]
            if colors:
                pixels.extend(round(sum(channel) / len(colors))
                              for channel in reversed(list(zip(*colors))))
                pixels.append(round(255 * len(colors) / (n * n)))
            else:
                pixels.extend(bytes(4))
                mask[row * stride + col // 8] |= 128 >> (col % 8)
    header = pack("<IiiHH6I", 40, size, size * 2, 1, 32, 0, len(pixels), 0, 0, 0, 0)
    return header + pixels + mask


def render():
    directory = bytearray(pack("<3H", 0, 1, len(SIZES)))
    data = bytearray()
    for size in SIZES:
        frame = bitmap(size)
        offset = 6 + 16 * len(SIZES) + len(data)
        directory.extend(pack("<4B2H2I", size % 256, size % 256, 0, 0,
                              1, 32, len(frame), offset))
        data.extend(frame)
    return directory + data


if __name__ == "__main__":
    root = Path(__file__).resolve().parents[1]
    (root / "resources/windows/modelrelay.ico").write_bytes(render())
