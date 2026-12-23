#!/usr/bin/env python3
"""Windows の exe が、再頒布可能パッケージの DLL（VCRUNTIME140.dll など）を必要としないかを、exe を実行せずに調べる。
使い方は `python3 scripts/winstart.py [--list] <exe>...` である。--list を付けると、取り込み先の DLL を全部表示する。"""

from __future__ import annotations

import struct
import sys
from pathlib import Path

# 標準出力をスクリプトの中で UTF-8 にする。Windows の runner は cp1252 で、日本語を出すと検査自身が失敗するためである。
# Windows のジョブが呼ぶほかのスクリプトも UTF-8 にしているかは、`scripts/claudemd.py` が調べる。
for stream in (sys.stdout, sys.stderr):
    try:
        stream.reconfigure(encoding="utf-8", errors="replace")
    except (AttributeError, OSError):
        pass

# Windows に標準では入っていない DLL の名前の先頭である。再頒布可能パッケージを入れると追加される。
REDIST = ("vcruntime", "msvcp", "concrt", "vcomp", "vcamp", "mfc")

# 読み取った DLL の数の下限である。取り込み表を読めなかった場合に、0件のまま合格するのを防ぐ。
LEAST = 3


def imports(path: Path) -> list[str]:
    """exe（PE 形式）の取り込み表から DLL の名前を読んで返す。読み取れない場合は空の一覧を返す。"""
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
    # 取り込み表は data directory の2番目にある。PE32+ と PE32 では、手前のヘッダーの長さが違う。
    dirs = opt + (112 if magic == 0x20B else 96)
    imp_rva, = struct.unpack_from("<I", b, dirs + 8)
    if not imp_rva:
        return []

    # セクションの表を使って、RVA をファイルの中の位置に変換する。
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
    print("  配布する exe が、再頒布可能パッケージの無い Windows で起動するか")
    print("=" * 72)
    bad: list[str] = []
    for f in files:
        if not f.exists():
            print(f"  ✗ {f} がありません")
            bad.append(f"{f.name}: ファイルがありません")
            continue
        got = imports(f)
        if show:
            for one in got:
                print(f"  取り込み {f.name}: {one}")
        if len(got) < LEAST:
            print(f"  ✗ {f.name}  取り込み先の DLL を {len(got)} 件しか読み取れません（下限 {LEAST}）")
            bad.append(f"{f.name}: 取り込み表を読み取れません。exe が壊れていないかを確認してください")
            continue
        need = [d for d in got if d.lower().startswith(REDIST)]
        if need:
            print(f"  ✗ {f.name}  DLL {len(got)} 件のうち、再頒布可能パッケージのもの: {', '.join(need)}")
            bad.append(f"{f.name}: {', '.join(need)} が必要です")
        else:
            print(f"  ✓ {f.name}  DLL {len(got)} 件に、再頒布可能パッケージのものはありません")
    print("=" * 72)
    if bad:
        for one in bad:
            print(f"  ✗ {one}")
        print("\n  DLL が必要な exe は、再頒布可能パッケージの無い Windows で起動しません（終了コード 0xC0000135）")
        print("  `.cargo/config.toml` の `crt-static` が適用されているかを確認してください")
        return 1
    print("  すべての exe が、再頒布可能パッケージの無い Windows で起動できます")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
