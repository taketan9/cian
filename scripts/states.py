#!/usr/bin/env python3
"""端末版の状態を2つずつ組み合わせ、2つ目の状態を開いたときに、1つ目の状態が通知なしに消えないかを調べる。
実行は `~/.cache/cian-tui-env/bin/python scripts/states.py` である。`--list` を付けると、消えた組を全部表示する。"""

from __future__ import annotations

import importlib.util
import os
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
_spec = importlib.util.spec_from_file_location("td", ROOT / "scripts" / "tui-drive.py")
td = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(td)


def sandbox() -> str:
    d = tempfile.mkdtemp(prefix="cian-states-")
    for sub in ("from", "to", "config"):
        os.makedirs(os.path.join(d, sub), exist_ok=True)
    open(os.path.join(d, "from/a.txt"), "w").write("one two three\nsecond line\nthird\n")
    open(os.path.join(d, "from/b.md"), "w").write("# 見出し\n\n- [ ] 牛乳\n")
    # 「書庫の中」の軸で開く書庫を置く。`G` で一覧の末尾へ移ると、カーソルが box.zip の行に来る。
    with zipfile.ZipFile(os.path.join(d, "from/box.zip"), "w") as z:
        z.writestr("inside.txt", "in the zip\n")
        z.writestr("dir/deep.txt", "deeper\n")
    return d


def right_head(t) -> str:
    """右ペインの見出し（上3行の 58 桁から先）を返す。ビューアが開いていると、見出しに U+2014 の記号が出る。
    文字コードの表示は Markdown のプレビューでは出ないため、ファイルの種類で変わらない記号で判定する。"""
    return "\n".join(t.line(y)[58:] for y in range(3))


def left_side(t) -> str:
    """左ペインの文字だけを返す。状態行はアクティブなペインの内容を表示するため、
    右ペインへ移った後に左ペインのマークやフィルタが残っているかは、左ペインの桁で判定する。"""
    return "\n".join(t.line(y)[:58] for y in range(t.rows))


class Axis:
    """状態1つ分の定義である。keys は状態を作るキーの並び、mark は状態が残っているかを画面から判定する関数である。
    hurt には、状態が消えたときに利用者が失うものを書き、失敗したときに表示する。"""

    def __init__(self, name, keys, mark, hurt):
        self.name = name
        self.keys = keys
        self.mark = mark
        self.hurt = hurt


def axes() -> list[Axis]:
    return [
        # マークの丸で判定する。ビューアの見出しにも「変更あり」の丸（`a.txt ●`）が出るため、左ペインの桁だけを見る。
        Axis("マーク", [("Space", 0.5)],
             lambda t: "●" in left_side(t),
             "マークが外れます。次の操作の対象が、別のファイルに変わります"),
        # フィルタが適用されていれば、`/a` に一致しない `box.zip` は左ペインに出ない。
        # 状態行の「フィルタ /a」は、右ペインへ移ると表示が変わるため、判定に使わない。
        Axis("フィルタ", [("/", 0.6), ("a", 0.4), ("Enter", 0.8)],
             lambda t: "box.zip" not in left_side(t),
             "フィルタが外れます。一覧に出る件数が変わります"),
        Axis("Visual", [("v", 0.6)],
             lambda t: "VISUAL" in t.status(),
             "選択中の範囲が消えます"),
        # ビューアの見出しで判定する。見出しは、ビューアの中で Visual や編集に入っても残る。
        # `gg` `j` で最初のファイルへ移るのは、Space のマークがカーソルを1行下げた後も、同じファイルを開くためである。
        Axis("閲覧", [("gg", 0.5), ("j", 0.4), ("F3", 1.8)],
             lambda t: "—" in right_head(t),
             "開いていたファイルと、読んでいた位置が失われます"),
        # 見出しの「変更あり」の丸と、入力した文字 X で判定する。
        # 本文の1行では判定しない。別の状態を開くキーも文字として入り、本文の形が変わるためである。
        Axis("未保存の編集", [("gg", 0.5), ("j", 0.4), ("F3", 1.8), ("i", 0.7), ("X", 0.7)],
             lambda t: "●" in right_head(t) and "X" in right_head(t),
             "保存していない入力が失われます"),
        Axis("シェルに焦点", [("J", 2.0)],
             lambda t: t.status().startswith("S "),
             "入力途中の行を残したまま、キーの入力先がシェルから外れます"),
        Axis("ヘルプ", [("?", 1.0)],
             lambda t: "キー一覧" in t.text(),
             "ヘルプが閉じます。失われる内容はありません"),
        Axis("書庫の中", [("G", 0.6), ("Enter", 1.8)],
             lambda t: "⊞ box.zip/" in t.text(),
             "書庫の中の表示が終わり、書庫のあるフォルダへ戻ります"),
    ]


# 1つ目の状態が消えてよい組と、消えてよい理由である。FINE に無い組が消えた場合、検査は失敗する。
# キーの (A, B) は、A の状態で B を開くと A が消えることを表す。
FINE = {
    ("Visual", "マーク"): "Space は、選択した範囲をマークして Visual を終えます",
    ("Visual", "フィルタ"): "Visual の Enter は、選択した範囲をマークして Visual を終えます",
    ("Visual", "書庫の中"): "Visual の Enter は、選択した範囲をマークして Visual を終えます",
    ("ヘルプ", "書庫の中"): "ヘルプの Enter は、Esc と同じくヘルプを閉じます",
    ("マーク", "書庫の中"):
        "書庫へ入ると一覧の中身が変わるため、外のファイルのマークを外します"
        "（フォルダを移動したときと同じ動作です）",
}

# 作れるはずの状態の数である。作れない状態は組み合わせを調べられないため、少ない場合は検査を失敗させる。
LEAST_AXES = 8


def raise_axis(t, axis: Axis) -> bool:
    for key, wait in axis.keys:
        t.send(key, wait)
    return axis.mark(t)


def measure_pair(d, a, b):
    """起動直後の画面で状態 A を作ってから B を開き、(lost・blocked・inside・hidden・kept のどれか, 状態行) を返す。
    起動直後の画面で A を作れない場合は None を返す。"""
    t = td.start(d)
    t.pump(3.0)
    t.send("Esc", 0.3)
    if not raise_axis(t, a):
        t.close()
        return None
    # A を作った時点で B の判定が真になる組は調べない。B を開いた結果かどうかを区別できないためである。
    if b.mark(t):
        t.close()
        return ("inside", "")
    b_on = raise_axis(t, b)
    a_on = a.mark(t)
    status = t.status()[:70]
    # A が見えなくなった場合は、B を閉じて A が戻るかを見る。戻れば、B に覆われただけで、消えてはいない。
    # B を開けなかった場合も同じように見る。開こうとしたキーが、A を消していることがあるためである。
    covered = False
    if not a_on:
        for _ in range(2):
            t.send("Esc", 0.6)
        covered = a.mark(t)
    t.close()
    return (verdict(a_on, b_on, covered), status)


def verdict(a_on: bool, b_on: bool, covered: bool) -> str:
    """A と B が残っているかと、B を閉じて A が戻ったかから、組の分類を返す。
    A が消えた組は、B を開けなかった場合も lost にする。blocked にすると、失われたものを検知できない。"""
    if not a_on and not covered:
        return "lost"
    if not b_on:
        return "blocked"
    return "kept" if a_on else "hidden"


def print_pairs(show: bool, lost: list, blocked: list, inside: list, hidden: list) -> None:
    """1つ目の状態が消えた組の数を表示する。--list の場合は、組の種類ごとの一覧も表示する。"""
    known = [x for x in lost if (x[0], x[1]) in FINE]
    print(f"  1つ目の状態が消えた組 {len(lost)}（FINE に理由を書いてあるもの {len(known)}）")
    if not show:
        return
    for a, b, status in lost:
        why = FINE.get((a, b), "FINE に理由が書かれていません")
        print(f"    「{a}」の状態で「{b}」を開くと、「{a}」が消えます")
        print(f"      {why}")
        print(f"      そのときの状態行: {status}")
    for title, rows, line in (
        ("2つ目の状態を開けなかった組", blocked, "    「{a}」の状態では「{b}」を開けません"),
        ("1つ目の状態だけで、2つ目の判定が真になる組（調べられません）", inside,
         "    「{a}」だけで「{b}」の判定が真になります"),
        ("覆われただけの組（2つ目を閉じると、1つ目が戻りました）", hidden, "    「{b}」が「{a}」を覆います"),
    ):
        if rows:
            print()
            print(f"  {title}")
            for a, b in rows:
                print(line.format(a=a, b=b))


def main() -> int:
    show = "--list" in sys.argv
    d = sandbox()
    all_axes = axes()
    print("=" * 72)
    print("  状態を2つずつ組み合わせ、1つ目の状態が消えないかを調べます")
    print("=" * 72)

    # ① それぞれの状態を、起動直後の画面から作れるかを確かめる。
    standing = []
    for a in all_axes:
        t = td.start(d)
        t.pump(3.0)
        t.send("Esc", 0.3)
        ok = raise_axis(t, a)
        t.close()
        print(f"  {'✓' if ok else '✗'} 状態「{a.name}」を作る")
        if ok:
            standing.append(a)
    print()
    if len(standing) < LEAST_AXES:
        print(f"  ✗ 作れた状態が {len(standing)} 個しかありません（下限 {LEAST_AXES} 個）")
        print("    ✗ の付いた状態は、組み合わせを調べられません。axes() のキーの並びか判定を直してください")
        return 1

    # ② 作れた状態を2つずつ組み合わせる。
    found: dict[str, list] = {"lost": [], "blocked": [], "inside": [], "hidden": [], "kept": []}
    pairs = 0
    for a in standing:
        for b in standing:
            if a.name == b.name:
                continue
            pairs += 1
            got = measure_pair(d, a, b)
            if got is None:
                print(f"  ✗ 起動直後の画面から、状態「{a.name}」を作れません")
                return 1
            kind, status = got
            found[kind].append((a.name, b.name, status) if kind == "lost" else (a.name, b.name))
    lost, blocked, inside, hidden = found["lost"], found["blocked"], found["inside"], found["hidden"]

    print(f"  {pairs} 組を調べました（2つ目を開けなかった組 {len(blocked)}"
          f"／1つ目だけで2つ目の判定が真になる組 {len(inside)}"
          f"／2つ目が1つ目を覆っただけの組 {len(hidden)}）")
    print()
    news = [x for x in lost if (x[0], x[1]) not in FINE]
    print_pairs(show, lost, blocked, inside, hidden)
    print()
    print("=" * 72)
    if news:
        for a, b, status in news:
            hurt = next(x.hurt for x in standing if x.name == a)
            print(f"  ✗ 「{a}」の状態で「{b}」を開くと、「{a}」が消えます")
            print(f"     失われるもの: {hurt}")
            print(f"     そのときの状態行: {status}")
        print()
        print("  状態が消えないように直すか、消えてよい場合は scripts/states.py の `FINE` に理由を書いてください")
        return 1
    print("  理由を書いていない組で、1つ目の状態が消えたものはありません")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
