#!/usr/bin/env python3
"""UNREACHED.ja.md に、今の版の章があり、届かなかったものの表か「無し」の1行が書いてあるかを調べる。
使い方は `python3 scripts/unreached.py [--list]` である。何も書かない版は「届かないものは無い」と区別できない。"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOC = ROOT / "UNREACHED.ja.md"

# 下限：章がまるごと読めなくなったら、通さずに失敗する
LEAST_SECTIONS = 2

NONE_MARKS = ("無し", "なし")


def version() -> str:
    """`Cargo.toml` の `[workspace.package]` の版を返す。版の出どころは Cargo.toml だけである。"""
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    block = text.split("[workspace.package]", 1)[1]
    m = re.search(r'^version\s*=\s*"([^"]+)"', block, re.M)
    if not m:
        raise SystemExit("Cargo.toml の [workspace.package] に version が無い")
    return m.group(1)


def sections(text: str) -> dict[str, str]:
    """`## v3.4.14` から次の `## ` までを、版ごとの辞書にして返す。"""
    out: dict[str, str] = {}
    cur: str | None = None
    body: list[str] = []
    for line in text.splitlines():
        m = re.match(r"^## v(\d+\.\d+\.\d+)\s*$", line)
        if m:
            if cur:
                out[cur] = "\n".join(body)
            cur, body = m.group(1), []
            continue
        if cur:
            body.append(line)
    if cur:
        out[cur] = "\n".join(body)
    return out


def judge(body: str) -> tuple[bool, str]:
    """版の章に、表の行か「無し」の宣言のどちらか1つだけがあるかを判定する。
    空の章は「届かなかったものは無い」と読めるが、実際は誰も確かめていないためである。"""
    rows = [
        l
        for l in body.splitlines()
        if l.startswith("|") and not set(l) <= set("| -:") and not l.startswith("| 何が")
    ]
    # 「無し」の宣言は、強調と記号を外すと「無し」で始まる1行だけとする。
    # 本文の「通知なしに壊れる」のような文を宣言と読むと、表の行と宣言の両方があると誤って判定するためである。
    said_none = any(
        l.strip().lstrip("*#- 　").startswith(NONE_MARKS)
        for l in body.splitlines()
        if l.strip()
    )
    if rows and said_none:
        return False, "行が並んでいるのに「無し」とも書いてある（どちらか）"
    if rows:
        return True, f"{len(rows)} 件"
    if said_none:
        return True, "無し"
    return False, "空。「無し」と書くか、届かなかったものを書くこと"


def main() -> int:
    listing = "--list" in sys.argv
    print("=" * 72)
    print("  この版が、手元から届かなかったところを言っているか")
    print("=" * 72)
    if not DOC.exists():
        print(f"  ✗ {DOC.name} が無い")
        print("=" * 72)
        return 1

    ver = version()
    secs = sections(DOC.read_text(encoding="utf-8"))
    bad: list[str] = []

    for v, body in secs.items():
        ok, why = judge(body)
        if not ok:
            bad.append(f"v{v}: {why}")
        if listing:
            print(f"  {'✓' if ok else '✗'} v{v}  {why}")

    if ver not in secs:
        bad.append(
            f"いまの版 v{ver} の章が無い。届かなかったものを書くか、"
            "`## v{v}` に `**無し**` の1行を書くこと".replace("{v}", ver)
        )
    if len(secs) < LEAST_SECTIONS:
        bad.append(
            f"章が {len(secs)} しか読めていない（下限 {LEAST_SECTIONS}）"
            "。見出しの形が変わって、この検査が何も報告しない"
        )

    if bad:
        print(f"\n  {len(bad)} 件あります。\n")
        for b in bad:
            print(f"  ✗ {b}")
        print("\n  「確かめた」と言える範囲は、基準が届く範囲だけです。")
        print("=" * 72)
        return 1
    print(f"  版 {len(secs)} 章、いまの v{ver} も答えています")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
