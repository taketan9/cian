#!/usr/bin/env python3
"""ウィンドウ版のヘルプが名前を挙げるキーのうち、`gui/drive.js` が一度も押していないキーを数える。
使い方は `python3 scripts/keycover.py [--list]` である。--list を付けると、押されていないキーを全部表示する。"""

from __future__ import annotations

import re
import sys
from pathlib import Path

import guisrc

ROOT = Path(__file__).resolve().parent.parent
DRIVER = ROOT / "gui" / "drive.js"

# OS や端末が持ち、drive.js が押さないキーである。足すには名前を1つずつ書く。
# パターンで除外しないのは、除外を意図して決めたものだけにするためである。
NOT_DRIVEN = {
    # OS かブラウザーが受け取るキーである。CDP で押しても cian の動作を確かめられない。
    "Ctrl+Shift+矢印",  # macOS では Mission Control が受け取り、Windows では cian に届く
    "ドラッグで選択",
    "ドラッグ選択",
    "右クリック",
    "Ctrl+クリック",
    # 1つの打鍵ではなく、キーの範囲や種類を言っているものである。
    "F1〜F8",
    "F1-F8",
    "j/k",
    "gg/G",
    # 1つの打鍵ではなく、回数や向きを言っているものである。
    # 1回押しても、ヘルプの説明が正しいことは確かめられない。
    "Esc×3",
    "Backspace×3",
    "←→",
    "Shift+←→",
    "+/−",
}


# ヘルプから拾うキーの種類の下限である。ヘルプ行の書き方が変わって正規表現が
# 取りこぼした場合に、百分率を出したまま合格せず、検査を失敗させるためである。
FLOOR = 40


def documented() -> set[str]:
    """ウィンドウ版のヘルプの1列目が名前を挙げるキーを、全部返す。"""
    src = guisrc.renderer_text()
    keys: set[str] = set()
    # 説明は素の文字列でも `tr(...)` でもよい。
    pattern = r"\['([^']*(?:Ctrl|Shift|Alt|F\d|Enter|Esc|Space)[^']*)',\s*(?:'|\"|`|tr\()"
    for m in re.finditer(pattern, src):
        # `/` と `、` の両方で分ける。ヘルプは「C 、Ctrl+Shift+P 、Ctrl+,」のように
        # 読点でキーを並べるため、分けないと並べたキーは押しても一致しない。
        for part in re.split(r"\s*/\s*|\s*、\s*", m.group(1)):
            part = part.strip()
            # `:theme` などはコマンドで、名前は別の検査が確かめる。
            if part and not part.startswith(":"):
                keys.add(part)
    if len(keys) < FLOOR:
        raise SystemExit(
            f"ヘルプから拾えたキーが {len(keys)} 種しかありません（下限 {FLOOR}）。\n"
            "検査が壊れています。ヘルプ行の書き方が変わったなら、"
            "この正規表現を直してから数えてください。"
        )
    return keys


def driven() -> set[str]:
    """gui/drive.js が押すキーを、ヘルプと同じ綴りにして全部返す。"""
    src = DRIVER.read_text(encoding="utf-8")
    sent: set[str] = set()
    # 英字とF数字に加えて記号も拾う。拾わないと、押している `Ctrl+]` や `Ctrl+,` を
    # 「押していない」と数えるためである。
    token = (
        r"'((?:Ctrl\+|Shift\+|Alt\+|Mod\+)*"
        r"(?:F\d{1,2}|Enter|Escape|Esc|Tab|Space|Arrow\w+|Left|Right|Up|Down"
        r"|Page\w+|PgUp|PgDn|Home|End|Bksp|Del"
        r"|[A-Za-z0-9]|[\[\],.;=+\-/?]))'"
    )
    for k in re.findall(token, src):
        sent.add(k)
        # ヘルプの綴りに揃える。ヘルプは Esc、drive.js は Escape と書く。
        # drive.js の `Mod` は Windows の Ctrl で、ヘルプは Ctrl と書く。
        sent.add(k.replace("Escape", "Esc").replace("Mod+", "Ctrl+"))
    return sent


# 同じキーの別の綴りを1つに揃える表である。綴りの違いで、押したキーを
# 押していないと数えないためである。
ALIAS = {
    "←": "ArrowLeft", "→": "ArrowRight", "↑": "ArrowUp", "↓": "ArrowDown",
    "+Left": "+ArrowLeft", "+Right": "+ArrowRight", "+Up": "+ArrowUp", "+Down": "+ArrowDown",
    "Backspace": "Bksp", "PageUp": "PgUp", "PageDown": "PgDn",
    "Escape": "Esc", "Delete": "Del",
}


def normalise(k: str) -> str:
    k = k.replace("Escape", "Esc").replace(" ", "")
    for a, b in ALIAS.items():
        k = k.replace(a, b)
    return k


def main() -> int:
    # 除外の表も綴りを揃えてから当てる。揃えないと `Esc ×3` と `Esc×3` が別物になり、
    # 除外したキーが未達に残るためである。
    skip = {normalise(k) for k in NOT_DRIVEN}
    want = {k for k in documented() if normalise(k) not in skip}
    have = {normalise(k) for k in driven()}
    # 大文字と小文字を区別せずに比べる。ヘルプは `Ctrl+E`、drive.js は `Ctrl+e` と書くためである。
    missing = sorted(k for k in want if normalise(k).lower() not in {h.lower() for h in have})

    covered = len(want) - len(missing)
    pct = 100 * covered / len(want) if want else 100
    print("=" * 72)
    print(f"ヘルプが名前を挙げるキー : {len(want)} 種")
    print(f"drive.js が押すキー      : {covered} 種  ({pct:.0f}%)")
    print(f"一度も押されていないキー : {len(missing)} 種")
    print("=" * 72)

    if "--list" in sys.argv and missing:
        print("\n一度も押されていないもの:")
        for k in missing:
            print(f"  {k}")
        print(
            "\n押していないキーは「動く証拠が無いキー」です。Ctrl+E と vim 流の\n"
            "Ctrl+C/X/V はどちらもこの集合にいて、実機で見つかりました。"
        )
    elif missing:
        print("\n--list で一覧が出ます。")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
