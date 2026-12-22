#!/usr/bin/env python3
"""ウィンドウ版と端末版の画面の文字列のうち、日本語しか持たないものを数える（`--list [件数]` で一覧を表示する）。
`tr()` の外の文字列は、言語を切り替えても変わらず、句点の検査にも掛からないためである。
"""

import re
import sys
from pathlib import Path

import guisrc

ROOT = Path(__file__).resolve().parent.parent
JA = re.compile(r"[぀-ヿ一-鿿]")
# `'…'` `"…"` `` `…` ``、ただし改行をまたぐ単引用符は文字列ではない。
LIT = re.compile(r"'((?:[^'\\\n]|\\.)*)'|\"((?:[^\"\\\n]|\\.)*)\"|`((?:[^`\\]|\\.)*)`")


def source_without_comments(text):
    """行頭が `//` の行だけを空にする。行の途中の `//` まで消すと、文字列の `'http://'` が壊れるためである。"""
    out = []
    for line in text.splitlines():
        t = line.lstrip()
        out.append("" if t.startswith("//") else line)
    return "\n".join(out)


def spans_inside_tr(text):
    """`tr(` の丸括弧の中。入れ子とテンプレート文字列があるので、括弧を数える。"""
    spans = []
    for m in re.finditer(r"\btr\(", text):
        depth = 0
        i = m.end() - 1
        while i < len(text):
            c = text[i]
            if c == "(":
                depth += 1
            elif c == ")":
                depth -= 1
                if depth == 0:
                    spans.append((m.end(), i))
                    break
            i += 1
    return spans


# 訳さない文字列と理由である。配色の名前と切替のラベルは、書かれた言語自体に意味がある。
KEEP = {
    "白磁": "ウィンドウ版の配色の名前。dracula や nord と同じで、名前は訳さない",
    "陰翳": "同上",
    "端末譲り": "同上",
    "日本語": "スイッチの値。いまの言語の名を、その言語で言う",
    "日本語に切替": "切り替わる先の言葉で書く（英語のときだけ出る）",
    # キーの名前である。IME オンで j を2回押すと出る文字そのもので、
    # 「訳した ｊｊ」は存在しない。配色の名前と同じ理由である。
    "っｊ": "キーの名前。IME が j×2 から作る文字そのもの",
    "jj  /  ｊｊ  /  っｊ": "同上。ヘルプのキー列",
    # 書体が入っているかを `faceIsHere` が幅で測る文字列で、画面に出ない。
    # 和欧を混ぜてあるため、訳すと欧文専用の書体を見分けられなくなる。
    "MMMMMWWWWWiiiii日本語0123": "書体の有無を測る文字列。表示しない",
}


def untranslated(path):
    text = source_without_comments((ROOT / path).read_text(encoding="utf-8"))
    inside = spans_inside_tr(text)

    def covered(at):
        return any(a <= at < b for a, b in inside)

    out = []
    for m in LIT.finditer(text):
        v = m.group(1) or m.group(2) or m.group(3) or ""
        if JA.search(v) and not covered(m.start()) and v not in KEEP:
            out.append((text[: m.start()].count("\n") + 1, v))
    return out


def nested(path):
    """`tr(en, tr(en, ja))` の入れ子を挙げる。英語を直すときに片方しか直らなくなるためである。"""
    text = source_without_comments((ROOT / path).read_text(encoding="utf-8"))
    return [
        (text[: m.start()].count("\n") + 1, m.group(0)[:80])
        for m in re.finditer(r"\btr\([^,()]*,\s*tr\(", text)
    ]


def frozen(rel):
    """最上位で `tr()` を評価する `const`/`let` を挙げる。言語を切り替えても読み込み時の言語のまま変わらないためである。
    桁 0 の宣言を括弧の釣り合いが取れるまで読み、`=>` より前に `tr(` があれば挙げる。"""
    text = source_without_comments((ROOT / rel).read_text(encoding="utf-8"))
    lines = text.split("\n")
    out, i = [], 0
    while i < len(lines):
        m = re.match(r"^(const|let)\s+(\w+)\s*=", lines[i])
        if not m:
            i += 1
            continue
        buf, j, depth = [], i, 0
        while j < len(lines):
            buf.append(lines[j])
            depth += sum(lines[j].count(c) for c in "([{")
            depth -= sum(lines[j].count(c) for c in ")]}")
            if depth <= 0 and lines[j].rstrip().endswith(";"):
                break
            if j - i > 60:
                break
            j += 1
        body = "\n".join(buf)
        # `=>` より前に出る `tr(` だけが凍る。矢印の右側は毎回評価される。
        head = body.split("=>")[0] if "=>" in body else body
        if "tr(" in head:
            out.append((i + 1, m.group(2)))
        i = j + 1
    return out


# 端末版は `entry(…, en, ja)` や `Lang::Ja =>` など書き方が複数あるため、前後6行に英語のリテラルがあれば相方とみなす。
# 訳した行の隣に未訳が1行だけある場合は、相方が6行以内にいるため `tui_japanese_only` は検知できない。
TUI_DIR = ROOT / "crates" / "cian-tui" / "src"
# 端末版で日本語しか持たない文字列の件数の上限である。上限を超えたら失敗にする。
TUI_CEILING = 0
RS_LIT = re.compile(r'"((?:[^"\\\n]|\\.)*)"')


def _english_ish(s):
    return bool(re.search(r"[A-Za-z]{2}", s)) and not JA.search(s)


def tui_japanese_only():
    """端末版のうち、英語の相方が見当たらない日本語の文字列を挙げる。

    テストの日本語は画面に出ないため、テストは見ない。
    """
    out = []
    for path in sorted(TUI_DIR.rglob("*.rs")):
        if path.name == "tests.rs" or path.parent.name == "tests":
            continue
        text = path.read_text(encoding="utf-8")
        # `#[cfg(test)] mod tests { … }` から先も落とす（同じ理由）。
        # 中身を持つ試験のモジュール（`mod x {`）だけで切る。`mod x;` で切ると、それより後ろを読まない。
        m = re.search(r"#\[cfg\(test\)\]\s*mod \w+ \{", text)
        if m:
            text = text[:m.start()]
        text = source_without_comments(text)
        lines = text.split("\n")
        for m in RS_LIT.finditer(text):
            v = m.group(1) or ""
            if not JA.search(v):
                continue
            n = text[: m.start()].count("\n")
            # `Lang::Ja =>` と `Lang::En =>` の分岐は、同じ match に相方があるため数えない。
            if "Lang::Ja" in lines[n] or "Lang::En" in lines[n]:
                continue
            # `if lang == Lang::Ja { … } else { … }` の分岐は註を挟むと4〜5行離れるため、±6行を見る。
            # 範囲を広げすぎると、本当に未訳の文字列を相方つきとみなしてしまう。
            near = "\n".join(lines[max(0, n - 6) : n + 7])
            if any(_english_ish(x.group(1) or "") for x in RS_LIT.finditer(near)):
                continue
            out.append((path.name, n + 1, lines[n].strip()))
    return out


def main():
    files = [guisrc.rel(f) for f in guisrc.renderer_files()]
    left = [(f, n, v) for f in files for n, v in untranslated(f)]
    bad = [(f, n, v) for f in files for n, v in nested(f)]
    stuck = [(f, n, v) for f in files for n, v in frozen(f)]
    done = sum(len(spans_inside_tr(source_without_comments(
        (ROOT / f).read_text(encoding="utf-8")))) for f in files)
    total = done + len(left)
    if "--list" in sys.argv:
        after = sys.argv[sys.argv.index("--list") + 1:]
        cap = int(after[0]) if after and after[0].isdigit() else 60
        for f, n, v in left[:cap]:
            print(f"  {f}:{n}  {v[:90]}")
        if len(left) > cap:
            print(f"  …ほか {len(left) - cap} 件")
        print()
    tui = tui_japanese_only()
    pct = 100 * done // total if total else 100
    print("=" * 72)
    for f, n, t in bad:
        print(f"  ■ tr が入れ子になっています  {f}:{n}  {t}")
    for f, n, t in stuck:
        print(f"  ■ tr が読み込み時に凍っています  {f}:{n}  {t}"
              "  関数にして、描くたびに訊いてください")
    if bad or stuck:
        print()
    print(f"  ウィンドウ版: 両方の言葉で言えるもの {done} / {total}（{pct}%）"
          f"（まだ日本語だけ {len(left)} 件）"
          + (f"（訳さないと決めたもの {len(KEEP)} 件は除く）" if not left else ""))
    over = len(tui) > TUI_CEILING
    print(f"  端末版: 日本語しか言えないもの {len(tui)} 件"
          + ("（上限 %d を超えています）" % TUI_CEILING if over else f"（上限 {TUI_CEILING}）"))
    if over or "--list" in sys.argv:
        for name, n, line in tui:
            print(f"    {name}:{n}  {line[:88]}")
    print("=" * 72)
    return 1 if (bad or stuck or over) else 0


if __name__ == "__main__":
    sys.exit(main())
