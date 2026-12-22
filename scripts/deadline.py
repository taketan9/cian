#!/usr/bin/env python3
"""crates/ の中で、時間の上限が無い子プロセスの待ちと、種類を確かめずに開くファイルを数える。
使い方は `python3 scripts/deadline.py [--list]` で、エンジンが1つの待ちで止まるとウィンドウ全体が止まるためにある。"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CRATES = ROOT / "crates"

# 子プロセスの終わりを待つ呼び出しである。`output_within` は WAITS の形を取らないため、
# WAITS に当たる呼び出しはすべて時間の上限を持たない。
WAITS = re.compile(r"\.(output|status|wait|wait_with_output)\(\)")

# ファイルを開く呼び出しである。名前付きパイプは書く側を待ち、デバイスには
# 読み終わりがないため、開く前に `attrs::special` で種類を確かめる必要がある。
OPENS = re.compile(r"(fs::read_to_string\(|fs::read\(|File::open\()")

# 時間の上限が無くてよい待ちを、理由つきで「ファイル:関数名」の形で書く。
# 行番号をキーにしないのは、1行足すたびに一覧が実態と合わなくなるためである。
WAIT_OK = {
    # 利用者がその場にいて、終わるまで待つのが仕事のものである。
    "crates/cian-tui/src/lib.rs:suspend_and_edit":
        "外部エディタ。利用者がそれを閉じるまで待つのが正しい動き",
    "crates/cian-core/src/elevate.rs:run_elevated":
        "昇格した実行。UAC の同意を待つので、上限を置くと同意の途中で切れる",
    # ビルドの中。走るのは cargo の中で、ウィンドウはまだ無い。
    "crates/cian-tui/build.rs:main": "ビルド時。ウィンドウ版はまだ存在しない",
    "crates/cian-server/build.rs:main": "ビルド時。ウィンドウ版はまだ存在しない",
    # 自分で上限を持っているものである。
    "crates/cian-core/src/proc.rs:output_within": "これが上限そのもの",
    "crates/cian-core/src/proc.rs:shell_filter":
        "`:%!cmd` の実装。利用者が自分で打った1本で、終わるまでが仕事",
}

# 開く前の種類の判定が要らないファイルである。設定や cian 自身の資材を読み、利用者が指定したファイルは開かない。
OPEN_OK_FILES = {
    "crates/cian-lua/src/lib.rs",
    "crates/cian-lua/src/settings_edit.rs",
    "crates/cian-lua/src/settings_ssh.rs",
    "crates/cian-lua/src/macros.rs",
    "crates/cian-lua/src/macro_script.rs",
    "crates/cian-tui/build.rs",
    "crates/cian-server/build.rs",
}

# 件数の上限である。時間の上限が無い待ちを増やさないために置く。
WAIT_CEILING = 23
OPEN_CEILING = 49

# 取りこぼし防止の下限である。
LEAST_FILES = 80
LEAST_WAITS = 25
LEAST_OPENS = 40


def alive(text: str) -> list[tuple[int, str]]:
    """`#[cfg(test)]` の次の `mod ... {` から対応する `}` までを落とし、(行番号, 行) を返す。
    文字列の中の波括弧で数え違えた場合も、飛ばす範囲が狭くなり誤検出の側に寄るだけである。"""
    out: list[tuple[int, str]] = []
    skip_until = -1
    depth = 0
    in_test = False
    for n, line in enumerate(text.splitlines(), 1):
        if in_test:
            depth += line.count("{") - line.count("}")
            if depth <= 0:
                in_test = False
            continue
        if "#[cfg(test)]" in line:
            skip_until = n + 3  # 次の数行のうちに mod か fn が来ます
            continue
        if 0 < skip_until and n <= skip_until and ("mod " in line or "fn " in line):
            if "{" in line:
                depth = line.count("{") - line.count("}")
                in_test = depth > 0
            else:
                in_test = True
                depth = 0
            skip_until = -1
            continue
        out.append((n, line))
    return out


def enclosing(lines: list[tuple[int, str]], at: int) -> str:
    """行 `at` を含む関数の名前を返す。見つからなければ `?` を返す。"""
    for n, line in reversed(lines):
        if n > at:
            continue
        m = re.search(r"\bfn\s+([a-z_0-9]+)", line)
        if m:
            return m.group(1)
    return "?"


def files() -> list[Path]:
    got = [p for p in CRATES.rglob("*.rs") if p.name != "tests.rs" and p.parent.name != "tests"]
    return sorted(got)


def main() -> int:
    show = "--list" in sys.argv
    waits: list[tuple[str, str, str]] = []   # (キー, 場所, 行)
    opens: list[tuple[str, str, str]] = []
    allowed_waits = 0
    scanned = 0

    for path in files():
        rel = str(path.relative_to(ROOT))
        text = path.read_text(encoding="utf-8", errors="replace")
        lines = alive(text)
        scanned += 1
        for n, line in lines:
            if WAITS.search(line):
                key = f"{rel}:{enclosing(lines, n)}"
                if key in WAIT_OK:
                    allowed_waits += 1
                    continue
                waits.append((key, f"{rel}:{n}", line.strip()[:70]))
            if OPENS.search(line) and rel not in OPEN_OK_FILES:
                opens.append((rel, f"{rel}:{n}", line.strip()[:70]))

    print("=" * 72)
    print("  上限の無い待ちを数えます。総ざらいの第2段")
    print("=" * 72)
    print(f"  読んだファイル {scanned} 枚（試験の中は見ていません）")
    print()
    print(f"  ① 子プロセスを待つところ     上限なし {len(waits)} 件"
          f"（件数の上限 {WAIT_CEILING}）／理由つきで許したもの {allowed_waits} 件")
    print(f"  ② ファイルを開いているところ   {len(opens)} 件（件数の上限 {OPEN_CEILING}）")
    print()

    if show:
        print("  ① 上限の無い待ち")
        for key, where, line in waits:
            print(f"    {where}")
            print(f"      {line}")
        print()
        print("  ② ファイルを開いている箇所")
        for _, where, line in opens:
            print(f"    {where}")
            print(f"      {line}")
        print()

    bad = []
    if scanned < LEAST_FILES:
        bad.append(f"読んだファイルが {scanned} 枚しかありません（{LEAST_FILES} 枚以上のはず）")
    if len(waits) + allowed_waits < LEAST_WAITS:
        bad.append(f"待つところが {len(waits) + allowed_waits} 件しか見つかりません"
                   f"（{LEAST_WAITS} 件以上のはず）。探し方が壊れています")
    if len(opens) < LEAST_OPENS:
        bad.append(f"読み込みが {len(opens)} 件しか見つかりません（{LEAST_OPENS} 件以上のはず）")
    if len(waits) > WAIT_CEILING:
        bad.append(f"上限の無い待ちが {len(waits)} 件に増えました（件数の上限 {WAIT_CEILING}）")
    if len(opens) > OPEN_CEILING:
        bad.append(f"読み込みが {len(opens)} 件に増えました（件数の上限 {OPEN_CEILING}）")

    print("=" * 72)
    if bad:
        for b in bad:
            print(f"  ✗ {b}")
        print()
        print("  待ちに時間の上限を入れてから、件数の上限を下げてください。`--list` で場所が出ます")
        return 1
    print("  件数の上限の中です。触った箇所から少しずつ時間の上限を入れて、"
          "件数の上限も一緒に下げること")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
