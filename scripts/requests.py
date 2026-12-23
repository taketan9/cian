#!/usr/bin/env python3
"""gui/REQUESTS.ja.md の依頼が今も満たされているかを調べる。使い方は `python3 scripts/requests.py [--list]` である。
依頼で入れた機能かどうかは、コードを読んでも分からない。後の作り直しで消した場合に、requests.py が検知する。"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TABLE = ROOT / "gui" / "REQUESTS.ja.md"


def rows() -> list[dict]:
    """記録ファイルの表から、データの行をすべて返す。"""
    out: list[dict] = []
    for line in TABLE.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line.startswith("|"):
            continue
        cells = [c.strip() for c in line.strip("|").split("|")]
        # 最初のセルが数の行をデータの行とし、見出しと区切りの行は飛ばす。
        if not cells or not cells[0].isdigit():
            continue
        # セルの数が5でない行は、飛ばさずに壊れた行として報告する。
        # 検査の欄に `|` を書くと列が増える。飛ばすと、調べていない依頼を合格に数えることになる。
        if len(cells) != 5:
            out.append({
                "n": cells[0],
                "asked": cells[2] if len(cells) > 2 else "",
                "error": f"表の列が {len(cells)} 列あります（正しくは5列）。検査の欄に `|` があれば、別の書き方に直してください",
            })
            continue
        num, date, asked, what, check = cells
        m = re.match(r"`([^\s~!]+)\s*(!?~)\s*(.+)`$", check)
        if not m:
            out.append({"n": num, "asked": asked,
                        "error": f"検査の欄を読み取れません。`パス ~ 正規表現` の形で書いてください: {check}"})
            continue
        out.append({
            "n": num, "date": date, "asked": asked, "what": what,
            "path": m.group(1), "negate": m.group(2) == "!~", "pattern": m.group(3),
        })
    return out


# `(?s)(?=.*A)(?=.*B)…` の形は、先読みを1つずつに分けて探す。大きなソースにまとめて当てると、一致しない場合に
# `.*` の組み合わせを試し続けて終わらず、満たされていない依頼を報告できないためである。
LOOKAHEADS = re.compile(r"^\(\?s\)((?:\(\?=\.\*.*?\))+)$", re.DOTALL)


def matches(pattern: str, text: str) -> int | None:
    """`pattern` が text に一致した位置を返す。一致しない場合は `None` を返す。"""
    m = LOOKAHEADS.match(pattern)
    if m:
        # `(?=.*X)` を括弧の深さで1つずつに分ける。`\(` と `[...]` の内側の括弧は深さに数えない。
        # 数えると分ける位置がずれ、別の正規表現で調べたまま合格になるためである。
        parts, depth, start = [], 0, None
        body = m.group(1)
        esc = in_class = False
        for i, c in enumerate(body):
            if esc:
                esc = False
                continue
            if c == "\\":
                esc = True
                continue
            if in_class:
                if c == "]":
                    in_class = False
                continue
            if c == "[":
                in_class = True
            elif c == "(":
                if depth == 0:
                    start = i
                depth += 1
            elif c == ")":
                depth -= 1
                if depth == 0:
                    parts.append(body[start + len("(?=.*") : i])
        first = None
        for part in parts:
            hit = re.search(part, text, re.DOTALL | re.MULTILINE)
            if not hit:
                return None
            if first is None:
                first = hit.start()
        return first if first is not None else 0
    hit = re.search(pattern, text, re.MULTILINE)
    return hit.start() if hit else None


def read_target(f: Path) -> str:
    """検査の対象の文字列を返す。フォルダの場合は、下のフォルダも含めた中のファイルを名前の順につなげて返す。

    1つの依頼に関わるコードが複数のファイルに分かれていても、記録ファイルの1行で検査できるようにするためである。
    """
    if f.is_dir():
        return "\n".join(p.read_text(encoding="utf-8")
                         for p in sorted(f.rglob("*")) if p.is_file())
    return f.read_text(encoding="utf-8")


def locate(texts: list[tuple[str, str]], offset: int) -> tuple[str, int]:
    """つなげた文字列の位置 offset が、どの対象の何行目にあたるかを返す。対象の間には改行が1つある。"""
    for name, s in texts:
        if offset <= len(s):
            return name, s[:offset].count("\n") + 1
        offset -= len(s) + 1
    return texts[-1][0], 0


def main() -> int:
    listing = "--list" in sys.argv
    entries = rows()
    if not entries:
        print(f"！ {TABLE} の表から、依頼の行を読み取れません")
        return 1

    bad: list[tuple[dict, str]] = []
    for e in entries:
        if "error" in e:
            bad.append((e, e["error"]))
            continue
        parts = e["path"].split("+")
        missing = [p for p in parts if not (ROOT / p).exists()]
        if missing:
            bad.append((e, f"検査の対象の {'、'.join(missing)} がありません"))
            continue
        texts = [(p, read_target(ROOT / p)) for p in parts]
        text = "\n".join(s for _, s in texts)
        if not text:
            bad.append((e, f"検査の対象の {e['path']} の中身が空です"))
            continue
        try:
            hit = matches(e["pattern"], text)
        except re.error as err:
            bad.append((e, f"検査の欄の正規表現に誤りがあります: {err}"))
            continue
        if e["negate"] and hit is not None:
            where, line = locate(texts, hit)
            bad.append((e, f"{where}:{line} が、あってはならない文字列の正規表現に一致しました"))
        elif not e["negate"] and hit is None:
            bad.append((e, f"{e['path']} に、検査の正規表現に一致する箇所がありません"))
        elif listing:
            op = "!~" if e["negate"] else "~"
            print(f"  ok  {e['n']:>2}. {e['asked'][:44]}")
            print(f"          {e['path']}  {op}  {e['pattern'][:60]}")

    print("=" * 72)
    if bad:
        print(f"満たされていない依頼が {len(bad)} 件あります\n")
        for e, why in bad:
            print(f"  ✗ {e['n']}. {e.get('date', '')}  {e['asked']}")
            print(f"      依頼を満たす実装: {e.get('what', '(未記入)')}")
            print(f"      {why}\n")
        print("依頼されて入れた機能です。直す前に、依頼者に確認してください")
        print("=" * 72)
        return 1
    print(f"依頼 {len(entries)} 件を調べ、すべて満たされています")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
