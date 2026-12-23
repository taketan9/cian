#!/usr/bin/env python3
"""ウィンドウ版のヘルプに書いたキーのうち、`gui/drive.js` が一度も入力していないキーを数え、上限を超えたら失敗にする。
使い方は `python3 scripts/keycover.py [--list]` である。--list を付けると、入力していないキーを全部表示する。"""

from __future__ import annotations

import re
import sys
from pathlib import Path

import guisrc

ROOT = Path(__file__).resolve().parent.parent
DRIVER = ROOT / "gui" / "drive.js"

# drive.js では確かめられず、数える対象から除くキーである。名前を1つずつ書く。
# パターンで除くと、意図しないキーまで対象から外れるためである。
NOT_DRIVEN = {
    # OS かブラウザーが先に受け取るキーと、マウスの操作である。CDP で送っても cian の動作を確かめられない。
    "Ctrl+Shift+矢印",  # macOS では Mission Control が受け取り、Windows では cian に届く
    "ドラッグで選択",
    "ドラッグ選択",
    "右クリック",
    "Ctrl+クリック",
    # キー1つではなく、キーの範囲や組を表す表記である。
    "F1〜F8",
    "F1-F8",
    "j/k",
    "gg/G",
    # キー1つではなく、回数や向きを表す表記である。
    # 1回入力しても、ヘルプの説明が正しいことは確かめられない。
    "Esc×3",
    "Backspace×3",
    "←→",
    "Shift+←→",
    "+/−",
    # 修飾キーだけかを判定する配列（`['Shift', 'Control', …]`）を、ヘルプの行として読み取ったものである。
    "Shift",
}

# 一度も入力していないキーの種類の上限である。
MISSING_CEILING = 0


# ヘルプから読み取るキーの種類の下限である。ヘルプの行の書き方が変わって正規表現が
# 取りこぼした場合に、残りのキーだけで割合を計算せず、検査を失敗させるためである。
FLOOR = 70


def documented() -> set[str]:
    """ウィンドウ版のヘルプの1列目に書いたキーを、全部返す。"""
    src = guisrc.renderer_text()
    keys: set[str] = set()
    # 2列目の説明は、文字列でも `tr(...)` でも一致する。
    pattern = r"\['([^']*(?:Ctrl|Shift|Alt|F\d|Enter|Esc|Space)[^']*)',\s*(?:'|\"|`|tr\()"
    for m in re.finditer(pattern, src):
        # `/` と `、` の両方で分ける。ヘルプは「C 、Ctrl+Shift+P 、Ctrl+,」のように
        # 読点でもキーを並べるため、分けないと drive.js のキーと一致しない。
        for part in re.split(r"\s*/\s*|\s*、\s*", m.group(1)):
            part = part.strip()
            # `:theme` などはコマンドで、名前は別の検査が確かめる。
            if part and not part.startswith(":"):
                keys.add(part)
    if len(keys) < FLOOR:
        raise SystemExit(
            f"ヘルプからキーを {len(keys)} 種しか読み取れません（下限 {FLOOR}）。\n"
            "ヘルプの行の書き方が変わった場合は、documented() の正規表現を直してください"
        )
    return keys


def driven() -> set[str]:
    """gui/drive.js が入力するキーを、ヘルプと同じ綴りにして全部返す。"""
    src = DRIVER.read_text(encoding="utf-8")
    sent: set[str] = set()
    # 英字とF数字に加えて記号も拾う。拾わないと、入力している `Ctrl+]` や `Ctrl+,` を
    # 「入力していない」と数えるためである。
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


# 同じキーの別の綴りを1つに揃える表である。綴りが違うだけのキーを、
# 「入力していない」と数えないためである。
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
    # 除外の表も綴りを揃えてから比べる。揃えないと `Esc ×3` と `Esc×3` が別のキーになり、
    # 除外したはずのキーが「入力していない」に入る。
    skip = {normalise(k) for k in NOT_DRIVEN}
    want = {k for k in documented() if normalise(k) not in skip}
    have = {normalise(k) for k in driven()}
    # 大文字と小文字を区別せずに比べる。ヘルプは `Ctrl+E`、drive.js は `Ctrl+e` と書くためである。
    missing = sorted(k for k in want if normalise(k).lower() not in {h.lower() for h in have})

    covered = len(want) - len(missing)
    pct = 100 * covered / len(want) if want else 100
    print("=" * 72)
    print(f"ヘルプに書いたキー               : {len(want)} 種")
    print(f"うち drive.js が入力するキー     : {covered} 種  ({pct:.0f}%)")
    print(f"うち一度も入力していないキー     : {len(missing)} 種")
    print("=" * 72)

    if "--list" in sys.argv and missing:
        print("\n一度も入力していないキー:")
        for k in missing:
            print(f"  {k}")
        print(
            "\n入力していないキーは、動作を確かめていません。gui/drive.js に、\n"
            "キーを入力して結果を確かめる手順を足してください"
        )
    elif missing:
        print("\n--list を付けると、一覧を表示します")
    if len(missing) > MISSING_CEILING:
        print(f"\n  ✗ 一度も入力していないキーが {len(missing)} 種に増えました（上限 {MISSING_CEILING}）")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
