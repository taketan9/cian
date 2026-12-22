#!/usr/bin/env python3
"""状態を掛け合わせて、通知なしに消えるものを探す（総ざらいの第4段）。

**`self.popup` は1枠しか無かった。** 何かを開くと、ドッキング中の
パネルが未保存ごと消えていた（`open_popup` / `stash_viewer` に集約済み）。
この型のバグは、**一つずつ触っている限り出ない。** どちらも単体では正しく
動くからである。出るのは掛け合わせたときだけである。

    ~/.cache/cian-tui-env/bin/python scripts/states.py
    ~/.cache/cian-tui-env/bin/python scripts/states.py --list   消えた組を全部出す

## やること

軸を2つ選び、**A を立ててから B を立てて、A がまだ立っているか**を見る。
8軸の順序つき 56 通りである。

- **立っていることは、画面の印で見る。** 内部の状態を訊くと、「開いている
  と言っているのに画面には出ていない」を見逃す（`report.on === true` で
  状態を見て「直った」と判断する形）
- **B が立たなかった組は、損失として数えない。** シェルに焦点があるときの
  `/` はシェルへ行く。これは A が消えたのではなく B が立たなかった
  だけで、別の話である
- **消えてよい組は理由つきで書く**（`FINE`）。書いていない組が出たら
  落ちる

## 数の決まり

- `LEAST_AXES`：立たない軸があれば落ちる。**立たない軸は、測っていない
  軸である**
- `FINE` に無い損失は赤。消えてよいと判断したら、理由を書いて足す
"""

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
    # 書庫の中に入るための一つ。`G` で末尾へ行くとこれに当たる。
    with zipfile.ZipFile(os.path.join(d, "from/box.zip"), "w") as z:
        z.writestr("inside.txt", "in the zip\n")
        z.writestr("dir/deep.txt", "deeper\n")
    return d


def right_head(t) -> str:
    """右ペインの見出し（上3行の、58 桁から先）。

    閲覧が開いているかは**ここに `—` が出ているか**で見る。素の見出しは
    `◀ ▶  1 /path…` で、長音符ではなく三点リーダである。`— UTF-8` で測って
    いたときは、`b.md` に F3 が開く **Markdown プレビュー**を「閲覧が立たない」
    と読んだ。印は、中身の種類で変わらないところに置く。
    """
    return "\n".join(t.line(y)[58:] for y in range(3))


def left_side(t) -> str:
    """左ペインの字だけ。

    **状態行は「焦点のあるペイン」を映す。** マークもフィルタも
    状態行で数えていて、閲覧やシェルへ焦点が移った瞬間に「マーク 0」に
    なるのを「マークが消えた」と読んだ。10 件の偽の所見を出してから
    気づいた。左ペインに残っているものは、左ペインの桁で見る。
    """
    return "\n".join(t.line(y)[:58] for y in range(t.rows))


class Axis:
    """一つの状態。立て方と、立っていることの印。

    `hurt` は**消えたときに何が失われるか**である。順位をつけるために書く。
    「ヘルプが閉じた」と「編集が消えた」は同じ損失ではない。
    """

    def __init__(self, name, keys, mark, hurt):
        self.name = name
        self.keys = keys
        self.mark = mark
        self.hurt = hurt


def axes() -> list[Axis]:
    return [
        # 印はマークの丸そのものである。**左ペインの桁だけを見る。** 閲覧の
        # 見出しに出る「変更あり」の丸（`a.txt ●`）は右ペインにある。
        Axis("マーク", [("Space", 0.5)],
             lambda t: "●" in left_side(t),
             "選んだものが消えます。次の操作が別のものに当たります"),
        # 絞り込みが適用されていれば、`/a` に当たらない `box.zip` は左に出ない。
        # 状態行の「フィルタ /a」は焦点が移ると消えるので使えない。
        Axis("フィルタ", [("/", 0.6), ("a", 0.4), ("Enter", 0.8)],
             lambda t: "box.zip" not in left_side(t),
             "絞り込みが消えます。画面の件数が変わります"),
        Axis("Visual", [("v", 0.6)],
             lambda t: "VISUAL" in t.status(),
             "選択の途中が消えます"),
        # 閲覧の見出しは、中で何をしていても出ている。`R READ` で測ると
        # 中で Visual や編集に入った瞬間に「閲覧が消えた」と読む。
        # `gg` `j` で `..` の次（最初のファイル）へ。**どの軸の上でも同じ
        # ものを開くため**である。マークは Space でカーソルが1つ下がるので、
        # 置かずに F3 を押すと軸ごとに違うファイルを見ることになる。
        Axis("閲覧", [("gg", 0.5), ("j", 0.4), ("F3", 1.8)],
             lambda t: "—" in right_head(t),
             "読んでいた場所を失います"),
        # 印は**打った字そのもの**。状態行でも見出しの丸でもなく、
        # 「X が画面に在るか」が、編集が残っているかの唯一の証拠である。
        Axis("未保存の編集", [("gg", 0.5), ("j", 0.4), ("F3", 1.8), ("i", 0.7), ("X", 0.7)],
             lambda t: "Xone two three" in t.text(),
             "**打った字が消えます。** この表でいちばん重い損失です"),
        Axis("シェルに焦点", [("J", 2.0)],
             lambda t: t.status().startswith("S "),
             "打ちかけの行が残ったまま焦点だけ外れます"),
        Axis("ヘルプ", [("?", 1.0)],
             lambda t: "キー一覧" in t.text(),
             "開いたパネルが閉じるだけです。軽い損失です"),
        Axis("書庫の中", [("G", 0.6), ("Enter", 1.8)],
             lambda t: "⊞ box.zip/" in t.text(),
             "見ていた場所を失い、外のフォルダへ戻されます"),
    ]


# 消えてよい組。**理由を書く。**
#
# 鍵は「A を立てたあとで B を立てたら A が消えた」の (A, B)。
FINE = {
    ("Visual", "マーク"): "Space は選択を確定して Visual を抜けます（vim と同じ）",
    ("マーク", "書庫の中"):
        "書庫へ入ると一覧が入れ替わり、外のファイルを指していたマークは"
        "指すものを失います（フォルダを移るのと同じ扱いです）",
}

LEAST_AXES = 8


def raise_axis(t, axis: Axis) -> bool:
    for key, wait in axis.keys:
        t.send(key, wait)
    return axis.mark(t)


def measure_pair(d, a, b):
    """素の画面で A を立ててから B を立て、(lost・blocked・inside・hidden・kept のどれか, 状態行) を返す。
    A が素の画面から立たない場合は None を返す。"""
    t = td.start(d)
    t.pump(3.0)
    t.send("Esc", 0.3)
    if not raise_axis(t, a):
        t.close()
        return None
    # B の印が最初から立っている組は測らない。B が A の中に在るか、A が B の印を覆って成り立たせているためである。
    if b.mark(t):
        t.close()
        return ("inside", "")
    b_on = raise_axis(t, b)
    a_on = a.mark(t)
    status = t.status()[:70]
    # A が見えなくなった場合は、B を閉じて A が戻るかを見る。戻れば、消えたのではなく覆われただけである。
    covered = False
    if b_on and not a_on:
        for _ in range(2):
            t.send("Esc", 0.6)
        covered = a.mark(t)
    t.close()
    if not b_on:
        return ("blocked", "")
    if a_on:
        return ("kept", "")
    if covered:
        return ("hidden", "")
    return ("lost", status)


def print_pairs(show: bool, lost: list, blocked: list, inside: list, hidden: list) -> None:
    """消えた組の数を表示し、--list の場合は、組の種類ごとに一覧を表示する。"""
    known = [x for x in lost if (x[0], x[1]) in FINE]
    print(f"  消えた組 {len(lost)}（理由を書いてあるもの {len(known)}）")
    if not show:
        return
    for a, b, status in lost:
        why = FINE.get((a, b), "**理由が書かれていません**")
        print(f"    {a} → {b} を立てると {a} が消えます")
        print(f"      {why}")
        print(f"      そのときの状態行: {status}")
    for title, rows, line in (
        ("立たなかった組（A の上では B を立てられません）", blocked, "    {a} の上で {b}"),
        ("B の印が先に立っていた組（測れません）", inside, "    {a} の上では {b} の印が最初から立っています"),
        ("覆われただけの組（B を閉じたら A が戻りました）", hidden, "    {b} が {a} を覆います"),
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
    print("  状態を掛け合わせる。総ざらいの第4段")
    print("=" * 72)

    # ① 軸が立つか。立たない軸は、測っていない軸である。
    standing = []
    for a in all_axes:
        t = td.start(d)
        t.pump(3.0)
        t.send("Esc", 0.3)
        ok = raise_axis(t, a)
        t.close()
        print(f"  {'✓' if ok else '✗'} 軸 {a.name}")
        if ok:
            standing.append(a)
    print()
    if len(standing) < LEAST_AXES:
        print(f"  ✗ 立った軸が {len(standing)} 本しかありません（{LEAST_AXES} 本のはず）")
        print("    立たない軸は測っていない軸です。立て方か印が古くなっています")
        return 1

    # ② 掛け合わせ。
    found: dict[str, list] = {"lost": [], "blocked": [], "inside": [], "hidden": [], "kept": []}
    pairs = 0
    for a in standing:
        for b in standing:
            if a.name == b.name:
                continue
            pairs += 1
            got = measure_pair(d, a, b)
            if got is None:
                print(f"  ✗ {a.name} が立ちません（素の画面から）")
                return 1
            kind, status = got
            found[kind].append((a.name, b.name, status) if kind == "lost" else (a.name, b.name))
    lost, blocked, inside, hidden = found["lost"], found["blocked"], found["inside"], found["hidden"]

    print(f"  組 {pairs} 通りを見ました（立たなかった組 {len(blocked)}"
          f"／B の印が先に立っていた組 {len(inside)}"
          f"／B が A を覆っただけの組 {len(hidden)}）")
    print()
    news = [x for x in lost if (x[0], x[1]) not in FINE]
    print_pairs(show, lost, blocked, inside, hidden)
    print()
    print("=" * 72)
    if news:
        for a, b, status in news:
            hurt = next(x.hurt for x in standing if x.name == a)
            print(f"  ✗ {a} → {b} で {a} が消えます")
            print(f"     失われるもの: {hurt}")
            print(f"     そのときの状態行: {status}")
        print()
        print("  消えてよいなら理由を `FINE` に書いてください。通知なしに消えるのは駄目です")
        return 1
    print("  掛け合わせても、理由の無い消え方はありません")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
