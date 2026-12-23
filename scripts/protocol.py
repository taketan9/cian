#!/usr/bin/env python3
"""ウィンドウ版の `ask()`・エンジンの `METHODS` と通知・docs/engine-protocol.ja.md の名前が一致するかを調べる。
使い方は `python3 scripts/protocol.py [--list]` である。名前を片方だけ変えてもビルドは通り、操作しても何も起きなくなる。"""

from __future__ import annotations

import re
import sys
from pathlib import Path

import guisrc

ROOT = Path(__file__).resolve().parent.parent
# 通知は main.rs のほかに jobs.rs・shell.rs・find.rs も送るため、エンジンのソースを全部読む。
SERVER = ROOT / "crates/cian-server/src"
METHODS = SERVER / "methods"
DOC = ROOT / "docs/engine-protocol.ja.md"

# 読み取った件数の下限である。ソースの書き方が変わって名前を取りこぼした場合に、検査を失敗させる。
LEAST_METHODS = 150
LEAST_ASKS = 120
LEAST_EVENTS = 10

# ウィンドウ版の `onEvent` が処理しない通知と、文書の表に無い通知の、件数の上限である。減らしたら上限も下げる。
NO_CASE_CEILING = 1
DOC_EVENT_CEILING = 0

# ウィンドウ版が変数に入れて `ask(method, …)` で渡すため、`ask('x')` の形では見つからない方法の名前である。
# 値には、名前を変数に入れるウィンドウ版の関数を書く。
ASK_BY_VARIABLE = {
    "copy": "コピーと移動を1つの関数で要求する（`runOp`）",
    "move": "同上",
    "copyto": "行き先を選んでからのコピー（`runOpTo`）",
    "moveto": "同上",
    "back": "履歴の前後（`navHistory`）",
    "forward": "同上",
    "stage": "git の操作を1つの関数で要求する（`vcsAction`）",
    "unstage": "同上",
    "discard": "同上",
    "vcs": "同上",
    "markall": "マークの一括操作（`markOp`）",
    "substitute": "エディタの置換（`textOp`）",
    "textop": "同上",
    "office": "Office 文書の変換（`officeOpen`）",
    "officelink": "同上",
}


def engine_methods() -> set[str]:
    """エンジンが受け付ける要求の名前を、methods/ の各ファイルの METHODS の表から読む。"""
    return set().union(*(methods_in(path) for path in METHODS.glob("*.rs")))


def methods_in(path: Path) -> set[str]:
    """1つのファイルの METHODS にある、要求の名前を返す。"""
    src = path.read_text(encoding="utf-8")
    return set(re.findall(r'^\s*\("([a-z][a-z0-9_]*)",\s*Session::on_\w+\),', src, re.M))


def engine_events() -> set[str]:
    """エンジンが要求への返事とは別に送る通知の名前を、エンジンのソースの全部のファイルから読んで返す。"""
    src = "\n".join(p.read_text(encoding="utf-8") for p in sorted(SERVER.rglob("*.rs")))
    return set(re.findall(r'\.event\(\s*"([a-z][a-zA-Z0-9_]*)"', src))


def renderer_asks() -> set[str]:
    """ウィンドウ版が `ask('名前')` の形で要求している方法の名前を返す。"""
    r = guisrc.renderer_text()
    return set(re.findall(r"""\bask\(\s*['"]([a-z][a-z0-9_]*)['"]""", r))


def renderer_literals() -> set[str]:
    """ウィンドウ版のソースにある短い文字列を返す。変数に入れて渡す方法の名前を探すために使う。"""
    r = guisrc.renderer_text()
    return set(re.findall(r"""['"]([a-z][a-z0-9_]*)['"]""", r))


def renderer_event_cases() -> set[str]:
    """`onEvent` の switch が処理する通知の名前を返す。"""
    r = guisrc.renderer_text()
    k = r.index("onEvent(")
    return set(re.findall(r"case '([a-z][a-zA-Z0-9_]*)':", r[k : k + 9000]))


def misplaced() -> list[str]:
    """文書の方法の表のうち、書いてあるファイルの METHODS と、名前か件数が違うものを文で返す。
    文書だけを読んで、要求を処理するファイルを開けるようにするためである。"""
    text = DOC.read_text(encoding="utf-8") if DOC.exists() else ""
    found = re.findall(r"\*\*（(\d+) 件。`(\w+)\.rs`）\n(.*?)(?=\n\*\*|\n## )", text, re.S)
    out = [f"{p.name} の表が文書にありません" for p in sorted(METHODS.glob("*.rs"))
           if p.name != "mod.rs" and p.stem not in {f for _, f, _ in found}]
    for count, stem, table in found:
        path = METHODS / f"{stem}.rs"
        real = methods_in(path) if path.exists() else set()
        listed = set(re.findall(r"`([a-z][a-z0-9_]*)`", table))
        if listed != real or int(count) != len(real):
            out.append(f"{stem}.rs の表が、METHODS と違います: {' '.join(sorted(listed ^ real)) or '件数'}")
    return out


def doc_names() -> tuple[set[str], set[str]]:
    """文書に書いた名前を (方法, 通知) で返す。方法は「## 方法の一覧」の表から読む。
    通知は「## 通知の一覧」の表から読む。"""
    if not DOC.exists():
        return set(), set()
    text = DOC.read_text(encoding="utf-8")
    a = text.index("## 方法の一覧")
    b = text.index("## 通知の一覧")
    c = text.index("## 端末版はここに出てこない")
    pick = lambda s: set(re.findall(r"`([a-z][a-z0-9_]*)`", s))
    return pick(text[a:b]), pick(text[b:c])


def main(show: bool) -> int:
    methods = engine_methods()
    events = engine_events()
    asks = renderer_asks()
    lits = renderer_literals()
    cases = renderer_event_cases()
    doc_m, doc_e = doc_names()

    missing_arm = sorted(asks - methods)
    unreachable = sorted(
        m for m in methods - asks if m not in ASK_BY_VARIABLE and m not in lits
    )
    stale_waiver = sorted(k for k in ASK_BY_VARIABLE if k not in methods)
    no_case = sorted(events - cases)
    doc_extra_m = sorted(doc_m - methods)
    doc_missing_m = sorted(methods - doc_m)
    doc_extra_e = sorted(doc_e - events)
    doc_missing_e = sorted(events - doc_e)

    print("=" * 72)
    print("  エンジン・ウィンドウ版・設計書の、方法と通知の名前が一致するか")
    print("=" * 72)
    print(f"\n  方法 {len(methods)} 件   通知 {len(events)} 件"
          f"   ウィンドウ版が `ask('名前')` で要求する方法 {len(asks)} 件")
    print(f"  変数に入れて要求する方法 {len(ASK_BY_VARIABLE)} 件（ASK_BY_VARIABLE に書いたもの）")
    if show:
        print("\n  ① 方法")
        for m in sorted(methods):
            mark = " " if m in asks else ("v" if m in ASK_BY_VARIABLE else "?")
            print(f"    {mark} {m}")
        print("\n  ② 通知")
        for e in sorted(events):
            print(f"    {' ' if e in cases else '✗'} {e}")
    for what, names, top in (("`onEvent` が処理しない通知", no_case, NO_CASE_CEILING),
                             ("文書の表に無い通知", doc_missing_e, DOC_EVENT_CEILING)):
        print(f"  {what} {len(names)} 件（上限 {top}）" + (f": {' '.join(names)}" if names else ""))

    bad = []
    if len(methods) < LEAST_METHODS:
        bad.append(f"エンジンの方法が {len(methods)} 件しか見つかりません"
                   f"（下限 {LEAST_METHODS}）。engine_methods() の正規表現を確認してください")
    if len(asks) < LEAST_ASKS:
        bad.append(f"`ask('…')` が {len(asks)} 件しか見つかりません"
                   f"（下限 {LEAST_ASKS}）。renderer_asks() の正規表現を確認してください")
    if len(events) < LEAST_EVENTS:
        bad.append(f"通知が {len(events)} 件しか見つかりません"
                   f"（下限 {LEAST_EVENTS}）。engine_events() の正規表現を確認してください")
    for m in missing_arm:
        bad.append(f"ウィンドウ版が要求する方法 `{m}` が、エンジンの METHODS の表にありません")
    for m in unreachable:
        bad.append(f"エンジンの方法 `{m}` を、ウィンドウ版が使っていません"
                   f"（変数に入れて渡している場合は、`ASK_BY_VARIABLE` に関数の名前を書いてください）")
    for k in stale_waiver:
        bad.append(f"`ASK_BY_VARIABLE` の `{k}` が、エンジンの METHODS の表にありません")
    if len(no_case) > NO_CASE_CEILING:
        bad.append(f"ウィンドウ版の `onEvent` が処理しない通知が {len(no_case)} 件に増えました"
                   f"（上限 {NO_CASE_CEILING}）: {' '.join(no_case)}")
    for m in doc_extra_m:
        bad.append(f"文書に書いた方法 `{m}` が、エンジンにありません")
    for m in doc_missing_m:
        bad.append(f"エンジンの方法 `{m}` が、文書の表にありません")
    bad.extend(misplaced())
    for e in doc_extra_e:
        bad.append(f"文書に書いた通知 `{e}` が、エンジンにありません")
    if len(doc_missing_e) > DOC_EVENT_CEILING:
        bad.append(f"文書の表に無い通知が {len(doc_missing_e)} 件に増えました"
                   f"（上限 {DOC_EVENT_CEILING}）: {' '.join(doc_missing_e)}")

    print()
    print("=" * 72)
    if bad:
        for b in bad[:40]:
            print(f"  ✗ {b}")
        if len(bad) > 40:
            print(f"  ✗ ほか {len(bad) - 40} 件")
        print()
        print("  エンジンとウィンドウ版の名前を揃え、docs/engine-protocol.ja.md の表も直してください。"
              "`--list` で一覧を表示します")
        print("=" * 72)
        return 1
    if no_case or doc_missing_e:
        print("  方法の名前は一致し、通知の過不足は上限を超えていません")
    else:
        print("  エンジン・ウィンドウ版・設計書の名前は、すべて一致しています")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    sys.exit(main("--list" in sys.argv))
