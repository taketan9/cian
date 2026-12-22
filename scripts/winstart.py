#!/usr/bin/env python3
"""使い方は `python3 scripts/winstart.py [--list] <exe>...` で、exe を走らせずに取り込み先の DLL を読む。
DLL を1つ以上読み取れて、素の Windows に無い再頒布可能パッケージ（VCRUNTIME140.dll など）を取り込んでいなければ合格である。"""

from __future__ import annotations

import struct
import sys
from pathlib import Path

# 標準出力をスクリプトの中で UTF-8 にする。Windows の runner は cp1252 で、日本語を出すと検査自身が失敗するためである。
# Windows のジョブが呼ぶスクリプトに UTF-8 にする直しがあるかは、`scripts/claudemd.py` が監視する。
for stream in (sys.stdout, sys.stderr):
    try:
        stream.reconfigure(encoding="utf-8", errors="replace")
    except (AttributeError, OSError):
        pass

# 素の Windows に無いもの：入れるには再頒布可能パッケージが要る。
REDIST = ("vcruntime", "msvcp", "concrt", "vcomp", "vcamp", "mfc")

# 読み取れた取り込み先の下限である。0 件を「きれい」と読まないためである。
LEAST = 3


def imports(path: Path) -> list[str]:
    """PE の取り込み表にある DLL の名前。読めなければ空。"""
    b = path.read_bytes()
    if b[:2] != b"MZ":
        return []
    pe = struct.unpack_from("<I", b, 0x3C)[0]
    if b[pe:pe + 4] != b"PE\0\0":
        return []
    sections, = struct.unpack_from("<H", b, pe + 6)
    opt_size, = struct.unpack_from("<H", b, pe + 20)
    opt = pe + 24
    magic, = struct.unpack_from("<H", b, opt)
    # 取り込み表は data directory の2番目。PE32+ と PE32 で頭の長さが違う。
    dirs = opt + (112 if magic == 0x20B else 96)
    imp_rva, = struct.unpack_from("<I", b, dirs + 8)
    if not imp_rva:
        return []

    # section をたどって RVA をファイルの位置に直す。
    table = []
    at = opt + opt_size
    for i in range(sections):
        s = at + i * 40
        va, = struct.unpack_from("<I", b, s + 12)
        size, = struct.unpack_from("<I", b, s + 16)
        off, = struct.unpack_from("<I", b, s + 20)
        table.append((va, size, off))

    def here(rva: int) -> int | None:
        for va, size, off in table:
            if va <= rva < va + max(size, 1):
                return off + (rva - va)
        return None

    out, at = [], here(imp_rva)
    if at is None:
        return []
    while True:
        chunk = b[at:at + 20]
        if len(chunk) < 20 or chunk == b"\0" * 20:
            break
        name_rva, = struct.unpack_from("<I", chunk, 12)
        where = here(name_rva)
        if where is not None:
            end = b.index(b"\0", where)
            out.append(b[where:end].decode("ascii", "replace"))
        at += 20
    return out


def main() -> int:
    show = "--list" in sys.argv
    files = [Path(a) for a in sys.argv[1:] if not a.startswith("--")]
    if not files:
        print(__doc__)
        return 1

    print("=" * 72)
    print("  配る exe は、素の Windows で起動するか")
    print("=" * 72)
    bad: list[str] = []
    for f in files:
        if not f.exists():
            print(f"  ✗ {f} がありません")
            bad.append(f"{f.name}: ありません")
            continue
        got = imports(f)
        if show:
            for one in got:
                print(f"  取り込み {f.name}: {one}")
        if len(got) < LEAST:
            print(f"  ✗ {f.name}  取り込み先を {len(got)} 件しか読めませんでした（読み落としです）")
            bad.append(f"{f.name}: 取り込み表を読めていません")
            continue
        need = [d for d in got if d.lower().startswith(REDIST)]
        if need:
            print(f"  ✗ {f.name}  {len(got)} 件中、再頒布が要るもの: {', '.join(need)}")
            bad.append(f"{f.name}: {', '.join(need)} が要ります")
        else:
            print(f"  ✓ {f.name}  取り込み先 {len(got)} 件、どれも Windows に在るものです")
    print("=" * 72)
    if bad:
        for one in bad:
            print(f"  ✗ {one}")
        print("\n  素の Windows では起動しません（終了コード 0xC0000135）。")
        print("  `.cargo/config.toml` の `crt-static` が適用されているか確かめてください。")
        return 1
    print("  素の Windows で起動します")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
