#!/usr/bin/env python3
"""エンジンとウィンドウ版の契約を検査する。

**ウィンドウ版（`gui/renderer.js`）はエンジンの中身を知らない。** 知っているのは
名前だけである。ウィンドウ版は `ask('list', …)` のように方法の名前で頼み、エンジン
（`crates/cian-server/src/main.rs` の `handle_inner`）がその名前で分岐する。
名前は両方のソースに別々に書いてあるので、**片方だけ変えても両方ビルドは
通り、症状は「ボタンを押しても何も起きない」になる**。

この検査は、その食い違いを機械で見つける。文書は
[docs/engine-protocol.ja.md](../docs/engine-protocol.ja.md) である。

    python3 scripts/protocol.py           数える
    python3 scripts/protocol.py --list    名前を全部出す

## 見るのは4つである

1. **ウィンドウ版が頼む名前は、エンジンに在るか**（`ask('x')` に対する分岐）
2. **エンジンが持つ名前は、ウィンドウ版に在るか**（押す手段の無い方法を残さない）
3. **エンジンが送る通知は、ウィンドウ版が受けるか**（`out.event("x")` に対する `case`）
4. **文書が挙げる名前は、ソースと一致するか**（過不足のどちらも失敗とする）

## 数の決まり

- **下限**（`LEAST_*`）。探し方が壊れて「所見なし」と報告する故障を防ぐ。
  `keycover.py` が 72 種から2種に落ちたまま百分率を出し続けた型である
- 上限は置かない。方法の数は機能が増えれば増えるものであり、上に線を引く
  意味がない。代わりに**文書との一致**を見る

**端末版はここに出てこない。** `cian-tui` はエンジンを通さず `cian-core` を
直接呼ぶ。両前端で名前が揃っているかは `scripts/names.py` が見る。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ENGINE = ROOT / "crates/cian-server/src/main.rs"
RENDERER = ROOT / "gui/renderer.js"
DOC = ROOT / "docs/engine-protocol.ja.md"

# 探し方が壊れたときに落とすための下限である。
LEAST_METHODS = 150
LEAST_ASKS = 120
LEAST_EVENTS = 3

# ウィンドウ版が literal で書かない名前である。**理由を書く。** どれも変数に入れて
# `ask(method, …)` の形で渡すため、`ask('x')` では拾えない。
# キーは方法の名前で、値はその名前を組み立てているウィンドウ版の場所である。
ASK_BY_VARIABLE = {
    "copy": "コピーと移動を1つの関数で頼む（`runOp`）",
    "move": "同上",
    "copyto": "行き先を選んでからのコピー（`runOpTo`）",
    "moveto": "同上",
    "back": "履歴の前後（`navHistory`）",
    "forward": "同上",
    "stage": "git の操作を1つの関数で頼む（`vcsAction`）",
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
    """`handle_inner` が分岐する方法の名前である。

    **12字下げの arm だけを読む。** 入れ子の `match`（並べ替えのキー・画像の
    拡張子）も同じ形の文字列を持つため、深さで区別しないと 40 件ほど多く
    数える。
    """
    src = ENGINE.read_text(encoding="utf-8")
    i = src.index("fn handle_inner")
    j = src.index("\n    fn ", i + 10)
    arms = re.findall(
        r'^ {12}((?:"[a-z][a-z0-9_]*"\s*\|\s*)*"[a-z][a-z0-9_]*")\s*=>',
        src[i:j],
        re.M,
    )
    out: set[str] = set()
    for a in arms:
        out |= set(re.findall(r'"([a-z][a-z0-9_]*)"', a))
    return out


def engine_events() -> set[str]:
    """エンジンが頼まれずに送る通知の名前である。"""
    src = ENGINE.read_text(encoding="utf-8")
    return set(re.findall(r'\.event\(\s*"([a-z][a-zA-Z0-9_]*)"', src))


def renderer_asks() -> set[str]:
    """ウィンドウ版が名前を直接書いて頼んでいるものである。"""
    r = RENDERER.read_text(encoding="utf-8")
    return set(re.findall(r"""\bask\(\s*['"]([a-z][a-z0-9_]*)['"]""", r))


def renderer_literals() -> set[str]:
    """ウィンドウ版のソースに在る文字列である。変数で渡す名前を見つけるのに使う。"""
    r = RENDERER.read_text(encoding="utf-8")
    return set(re.findall(r"""['"]([a-z][a-z0-9_]*)['"]""", r))


def renderer_event_cases() -> set[str]:
    """`onEvent` の switch が受ける通知の名前である。"""
    r = RENDERER.read_text(encoding="utf-8")
    k = r.index("onEvent(")
    return set(re.findall(r"case '([a-z][a-zA-Z0-9_]*)':", r[k : k + 9000]))


def doc_names() -> tuple[set[str], set[str]]:
    """文書が挙げる名前である。返り値は (方法, 通知)。

    方法は「## 方法の一覧」から「## 通知」までの表の中の `` `名前` `` を、
    通知はその後ろの表から拾う。
    """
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
    print("  エンジンとウィンドウ版の契約")
    print("=" * 72)
    print(f"\n  方法 {len(methods)} 件   通知 {len(events)} 件"
          f"   ウィンドウ版が名前を直接書いて頼むもの {len(asks)} 件")
    print(f"  変数で渡す名前 {len(ASK_BY_VARIABLE)} 件（理由つきで免除）")
    if show:
        print("\n  ① 方法")
        for m in sorted(methods):
            mark = " " if m in asks else ("v" if m in ASK_BY_VARIABLE else "?")
            print(f"    {mark} {m}")
        print("\n  ② 通知")
        for e in sorted(events):
            print(f"    {'' if e in cases else '✗'} {e}")

    bad = []
    if len(methods) < LEAST_METHODS:
        bad.append(f"方法が {len(methods)} 件しか見つかりません"
                   f"（{LEAST_METHODS} 件以上のはず）。探し方が壊れています")
    if len(asks) < LEAST_ASKS:
        bad.append(f"`ask('…')` が {len(asks)} 件しか見つかりません"
                   f"（{LEAST_ASKS} 件以上のはず）。探し方が壊れています")
    if len(events) < LEAST_EVENTS:
        bad.append(f"通知が {len(events)} 件しか見つかりません"
                   f"（{LEAST_EVENTS} 件以上のはず）。探し方が壊れています")
    for m in missing_arm:
        bad.append(f"ウィンドウ版が `{m}` を頼みますが、エンジンに分岐がありません")
    for m in unreachable:
        bad.append(f"エンジンの `{m}` をウィンドウ版が一度も名乗りません"
                   f"（変数で渡しているなら `ASK_BY_VARIABLE` に理由を書く）")
    for k in stale_waiver:
        bad.append(f"`ASK_BY_VARIABLE` の `{k}` はエンジンにもうありません")
    for e in no_case:
        bad.append(f"エンジンが送る `{e}` をウィンドウ版の `onEvent` が受けません")
    for m in doc_extra_m:
        bad.append(f"文書が挙げる方法 `{m}` はエンジンにありません")
    for m in doc_missing_m:
        bad.append(f"エンジンの方法 `{m}` を文書が挙げていません")
    for e in doc_extra_e:
        bad.append(f"文書が挙げる通知 `{e}` はエンジンにありません")
    for e in doc_missing_e:
        bad.append(f"エンジンの通知 `{e}` を文書が挙げていません")

    print()
    print("=" * 72)
    if bad:
        for b in bad[:40]:
            print(f"  ✗ {b}")
        if len(bad) > 40:
            print(f"  ✗ ほか {len(bad) - 40} 件")
        print()
        print("  名前を揃えてから、文書の表も直してください。`--list` で一覧が出ます")
        print("=" * 72)
        return 1
    print("  名前は揃っています。文書もソースと一致しています")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    sys.exit(main("--list" in sys.argv))
