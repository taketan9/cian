#!/usr/bin/env python3
"""かぎ括弧を描いた cian のアイコンを、7つの大きさの PNG と cian.ico・cian.png に書き出す。
Python の標準ライブラリだけで動く。大きな絵を縮めず、大きさごとに描き直す。"""

import struct
import zlib
from pathlib import Path

OUT = Path(__file__).resolve().parent
SIZES = [16, 24, 32, 48, 64, 128, 256]
SS = 4  # 1画素を縦横それぞれ何分割して色を平均するか

# 背景のグラデーションの、左上と右下の色である。利用者が選んだ配色のため、変える前に確認する。
G0 = (0x1E, 0x8F, 0x9B)
G1 = (0x16, 0xCB, 0xE1)
INK = (0xEA, 0xFC, 0xFF)      # 括弧と、括弧の間の行の色
BAR = (0x17, 0x83, 0x8F)      # 使っていない


def rounded(x, y, w, h, r, px, py):
    """点 (px, py) が角丸の長方形の中にあるかを返す。座標は、アイコンの1辺を 128 とした値で渡す。"""
    if px < x or py < y or px > x + w or py > y + h:
        return False
    r = min(r, w / 2, h / 2)
    cx = min(max(px, x + r), x + w - r)
    cy = min(max(py, y + r), y + h - r)
    dx, dy = px - cx, py - cy
    return dx * dx + dy * dy <= r * r


def shapes_for(size):
    """大きさ `size` で描く図形を、重ねる順に返す。2つの括弧は、中心の (64, 64) に対して点対称に置く。
    括弧の間の行は 64px 以上だけに描く。48px 以下では、右の括弧とつながって見えるためである。"""
    big = size >= 64
    small = size <= 24

    # 括弧の線の太さと長さである。小さなアイコンでは、線が消えないよう太くする。
    t, arm = (12, 40) if big else ((15, 38) if not small else (18, 40))
    r = 2 if big else 0
    lo = 26 if not small else 22
    hi = 128 - lo

    out = [
        # 左上の括弧の、上の横線と左の縦線である。
        (lo, lo, arm, t, r, INK, 1.0),
        (lo, lo, t, arm, r, INK, 1.0),
        # 右下の括弧の、右の縦線と下の横線である。
        (hi - t, hi - arm, t, arm, r, INK, 1.0),
        (hi - arm, hi - t, arm, t, r, INK, 1.0),
    ]
    if big:
        # 括弧の間の行は、左右の縦線から 13 ずつ離し、括弧より薄く描く。
        # 幅を 32 にすると、右の縦線に触れて見えるため、26 にする。
        out.append((51, 59, 26, 10, 5, INK, 0.75))
    return out


def render(size):
    """1辺 size 画素のアイコンを描き、RGBA のバイト列で返す。"""
    n = size * SS
    step = 128.0 / n
    layers = shapes_for(size)
    px = bytearray(size * size * 4)

    for iy in range(size):
        for ix in range(size):
            r = g = b = a = 0.0
            for sy in range(SS):
                for sx in range(SS):
                    # 分割した点の中心を、1辺 128 の座標に直す。
                    u = (ix * SS + sx + 0.5) * step
                    v = (iy * SS + sy + 0.5) * step
                    if not rounded(4, 4, 120, 120, 26, u, v):
                        continue
                    # 背景の色を、左上から右下へのグラデーションで決める。
                    t = max(0.0, min(1.0, (u + v) / 256.0))
                    cr = G0[0] + (G1[0] - G0[0]) * t
                    cg = G0[1] + (G1[1] - G0[1]) * t
                    cb = G0[2] + (G1[2] - G0[2]) * t
                    ca = 1.0
                    for (lx, ly, lw, lh, lr, col, op) in layers:
                        if rounded(lx, ly, lw, lh, lr, u, v):
                            cr = cr + (col[0] - cr) * op
                            cg = cg + (col[1] - cg) * op
                            cb = cb + (col[2] - cb) * op
                    r += cr * ca
                    g += cg * ca
                    b += cb * ca
                    a += ca
            k = SS * SS
            o = (iy * size + ix) * 4
            if a > 0:
                # 色は図形に入った点だけの平均、不透明度は図形に入った点の割合にする。
                px[o + 0] = int(round(r / a))
                px[o + 1] = int(round(g / a))
                px[o + 2] = int(round(b / a))
                px[o + 3] = int(round(255 * a / k))
            else:
                px[o + 3] = 0
    return bytes(px)


def png(size, rgba):
    raw = bytearray()
    for y in range(size):
        raw.append(0)  # PNG の行ごとのフィルタを使わない
        raw += rgba[y * size * 4:(y + 1) * size * 4]

    def chunk(tag, data):
        c = struct.pack('>I', len(data)) + tag + data
        return c + struct.pack('>I', zlib.crc32(tag + data) & 0xFFFFFFFF)

    return (b'\x89PNG\r\n\x1a\n'
            + chunk(b'IHDR', struct.pack('>IIBBBBB', size, size, 8, 6, 0, 0, 0))
            + chunk(b'IDAT', zlib.compress(bytes(raw), 9))
            + chunk(b'IEND', b''))


def ico(pngs):
    """(大きさ, PNG) の一覧から .ico のバイト列を作って返す。どの大きさも 32bpp の PNG で入れる。"""
    n = len(pngs)
    head = struct.pack('<HHH', 0, 1, n)
    off = 6 + 16 * n
    dirs, body = b'', b''
    for size, data in pngs:
        dirs += struct.pack('<BBBBHHII',
                            0 if size == 256 else size,
                            0 if size == 256 else size,
                            0, 0, 1, 32, len(data), off)
        off += len(data)
        body += data
    return head + dirs + body


if __name__ == '__main__':
    made = []
    for s in SIZES:
        data = png(s, render(s))
        (OUT / f'b-{s}.png').write_bytes(data)
        made.append((s, data))
        print(f'  {s:>3}x{s:<3} {len(data):>7} B')
    blob = ico(made)
    (OUT / 'cian.ico').write_bytes(blob)
    print(f'\ncian.ico  {len(blob)} B  （画像 {len(made)} 個）')
    # 256px の画像を cian.png にも書く。Mac の Dock は .ico を使えないためである。
    (OUT / 'cian.png').write_bytes(dict(made)[256])
    print(f"cian.png  {len(dict(made)[256])} B  （256px、Mac の Dock 用）")
