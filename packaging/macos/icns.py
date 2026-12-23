#!/usr/bin/env python3
"""icon.py で描いたアイコンの周りに透明の余白を付け、Mac 用の .icns にまとめる。使い方は `icns.py <出力先.icns>` である。
余白が無いと、Dock でほかのアプリのアイコンより大きく見えるためである。
"""

import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import icon  # noqa: E402

INSET = 80          # アイコンの1辺のうち、絵を描く割合（%）
SIZES = [16, 32, 128, 256, 512]     # それぞれ 1x と 2x を作る

_drawn = {}         # 1辺の長さと、描いた PNG の組。16@2x と 32 のように同じ大きさの絵は、1回だけ描く。


def tile(side):
    """1辺 `side` 画素の PNG を、周りに透明の余白を付けて描いて返す。"""
    if side in _drawn:
        return _drawn[side]
    art = side * INSET // 100
    rgba = icon.render(art)
    pad = (side - art) // 2
    canvas = bytearray(side * side * 4)
    for y in range(art):
        src = y * art * 4
        dst = ((y + pad) * side + pad) * 4
        canvas[dst:dst + art * 4] = rgba[src:src + art * 4]
    _drawn[side] = icon.png(side, bytes(canvas))
    return _drawn[side]


def main(out):
    work = Path(tempfile.mkdtemp(suffix='.iconset'))   # iconutil は、名前が .iconset で終わるフォルダだけを受け付ける
    for size in SIZES:
        for scale, side in ((1, size), (2, size * 2)):
            name = f'icon_{size}x{size}{"@2x" if scale == 2 else ""}.png'
            (work / name).write_bytes(tile(side))
            print(f'  {name}', flush=True)
    subprocess.run(['iconutil', '-c', 'icns', str(work), '-o', out], check=True)
    for f in work.iterdir():
        f.unlink()
    work.rmdir()
    print(f'{out}  {Path(out).stat().st_size} B')


if __name__ == '__main__':
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1])
