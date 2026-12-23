#!/usr/bin/env python3
"""crates/ の中で、時間の上限が無い子プロセスの待ちと、ファイルを開く呼び出しを数え、件数の上限と比べる。
使い方は `python3 scripts/deadline.py [--list]` である。エンジンが1つの待ちで止まると、ウィンドウ全体が操作できなくなる。"""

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
    # 利用者の操作が終わるまで待つ必要がある処理である。
    "crates/cian-tui/src/lib.rs:suspend_and_edit":
        "外部エディタ。利用者がエディタを閉じるまで待つ",
    "crates/cian-core/src/elevate.rs:run_elevated":
        "管理者権限での実行。UAC の同意を待つため、上限を置くと同意の途中で打ち切る",
    # cargo がビルド中に実行する処理である。cian の画面は止まらない。
    "crates/cian-tui/build.rs:main": "ビルド時だけ実行する",
    "crates/cian-server/build.rs:main": "ビルド時だけ実行する",
    # 時間の上限を実装している関数と、利用者が入力したコマンドを待つ関数である。
    "crates/cian-core/src/proc.rs:output_within": "時間の上限を実装している関数",
    "crates/cian-core/src/proc.rs:stop_tree":
        "上限を過ぎたコマンドを止める OS のツール（kill・taskkill）。すぐに終わる",
    "crates/cian-core/src/proc.rs:descendants": "プロセスの一覧を1回表示する ps。すぐに終わる",
    "crates/cian-core/src/proc.rs:shell_filter":
        "`:%!cmd` の実装。利用者が入力したコマンドが終わるまで待つ",
}

# 開く前に種類を確かめなくてよいソースである。cian の設定と付属のファイルだけを開き、利用者が選んだファイルは開かない。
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
WAIT_CEILING = 22
OPEN_CEILING = 50

# 数えた件数の下限である。対象を取りこぼした場合に、少ない件数のまま合格するのを防ぐ。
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
            skip_until = n + 3  # `#[cfg(test)]` の後の3行以内に mod か fn が来る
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
    print("  時間の上限が無い待ちと、ファイルを開く呼び出しの件数")
    print("=" * 72)
    print(f"  読んだファイル {scanned} 個（試験のコードは除く）")
    print()
    print(f"  ① 時間の上限が無い子プロセスの待ち   {len(waits)} 件"
          f"（件数の上限 {WAIT_CEILING}）。ほかに WAIT_OK で除いた待ち {allowed_waits} 件")
    print(f"  ② ファイルを開く呼び出し             {len(opens)} 件（件数の上限 {OPEN_CEILING}）")
    print()

    if show:
        print("  ① 時間の上限が無い待ち")
        for key, where, line in waits:
            print(f"    {where}")
            print(f"      {line}")
        print()
        print("  ② ファイルを開く呼び出し")
        for _, where, line in opens:
            print(f"    {where}")
            print(f"      {line}")
        print()

    bad = []
    if scanned < LEAST_FILES:
        bad.append(f"読んだファイルが {scanned} 個しかありません（件数の下限 {LEAST_FILES}）")
    if len(waits) + allowed_waits < LEAST_WAITS:
        bad.append(f"子プロセスの待ちが {len(waits) + allowed_waits} 件しか見つかりません"
                   f"（件数の下限 {LEAST_WAITS}）。WAITS の正規表現を確認してください")
    if len(opens) < LEAST_OPENS:
        bad.append(f"ファイルを開く呼び出しが {len(opens)} 件しか見つかりません（件数の下限 {LEAST_OPENS}）")
    if len(waits) > WAIT_CEILING:
        bad.append(f"時間の上限が無い待ちが {len(waits)} 件に増えました（件数の上限 {WAIT_CEILING}）")
    if len(opens) > OPEN_CEILING:
        bad.append(f"ファイルを開く呼び出しが {len(opens)} 件に増えました（件数の上限 {OPEN_CEILING}）")

    print("=" * 72)
    if bad:
        for b in bad:
            print(f"  ✗ {b}")
        print()
        print("  場所は `--list` で表示します。待ちには `output_within` で時間の上限を付け、"
              "ファイルは開く前に `attrs::special` で種類を確かめてください")
        return 1
    print("  件数は上限を超えていません。減らした場合は、"
          "WAIT_CEILING と OPEN_CEILING も同じ数まで下げてください")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
