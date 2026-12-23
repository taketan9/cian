#!/usr/bin/env python3
"""ウィンドウ版と端末版の画面の文字列のうち、日本語しか無いものを数え、上限を超えたら失敗にする（`--list [件数]` で一覧を表示する）。
`tr()` の外に書いた文字列は、言語を切り替えても変わらず、句点の検査の対象にもならないためである。
"""

import re
import sys
from pathlib import Path

import guisrc

ROOT = Path(__file__).resolve().parent.parent
JA = re.compile(r"[぀-ヿ一-鿿]")
# `'…'` と `"…"` の文字列に一致する。改行をまたぐ引用符は、文字列とみなさない。
QUOTED = re.compile(r"'(?:[^'\\\n]|\\.)*'|\"(?:[^\"\\\n]|\\.)*\"")
# ウィンドウ版で日本語しか持たない文字列の件数の上限である。上限を超えたら失敗にする。
GUI_CEILING = 0
# ウィンドウ版の `tr()` の数の下限である。画面のソースを読み取れなくなった場合に、検査を失敗させる。
LEAST_TR = 1400


def source_without_comments(text):
    """行頭が `//` の行だけを空にする。行の途中の `//` まで消すと、文字列の `'http://'` が壊れるためである。"""
    out = []
    for line in text.splitlines():
        t = line.lstrip()
        out.append("" if t.startswith("//") else line)
    return "\n".join(out)


def spans_inside_tr(text):
    """`tr(` の丸括弧の中の範囲を返す。引数の中にも括弧があるため、括弧の対応を数えて終わりを求める。"""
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


# 訳さない文字列と理由である。
KEEP = {
    "白磁": "ウィンドウ版の配色の名前。dracula や nord と同じで、名前は訳さない",
    "陰翳": "同上",
    "端末譲り": "同上",
    "日本語": "言語の切り替えの値。言語の名前は、その言語で表示する",
    "日本語に切替": "切り替え先の言語で表示する（英語の表示のときだけ出る）",
    # IME がオンの状態で j を2回押下すると入力される文字である。キーの説明に使うため、訳さない。
    "っｊ": "キーの名前。IME がオンのときに j を2回押下すると入力される文字",
    "jj  /  ｊｊ  /  っｊ": "同上。ヘルプのキー列",
    # `faceIsHere` が文字の幅を測り、書体が入っているかを調べる文字列である。画面には出ない。
    # 日本語を除くと、欧文だけの書体を見分けられなくなる。
    "MMMMMWWWWWiiiii日本語0123": "書体の有無を測る文字列。表示しない",
}


def scan(text, i, out, inside=False):
    """位置 `i` から JS を読み、文字列を (位置, 中身) で `out` に足す。`${…}` の中のコードも読み、`}` の次の位置を返す。
    テンプレートの中身から `${…}` を除くのは、`${tr(en, ja)}` の日本語を、訳の無い文字列と数えないためである。"""
    depth = 0
    while i < len(text):
        c = text[i]
        if c in "'\"":
            m = QUOTED.match(text, i)
            if m:
                out.append((i, m.group(0)[1:-1]))
            i = m.end() if m else i + 1
        elif c == "`":
            start, plain, i = i, [], i + 1
            while i < len(text) and text[i] != "`":
                if text.startswith("${", i):
                    i = scan(text, i + 2, out, True)
                    continue
                step = 2 if text[i] == "\\" else 1
                plain.append(text[i : i + step])
                i += step
            out.append((start, "".join(plain)))
            i += 1
        elif c == "/" and text.startswith("//", i) and text[i - 1].isspace():
            end = text.find("\n", i)
            i = len(text) if end < 0 else end
        elif inside and c == "}" and depth == 0:
            return i + 1
        else:
            depth += (c == "{") - (c == "}")
            i += 1
    return i


def untranslated(path):
    text = source_without_comments((ROOT / path).read_text(encoding="utf-8"))
    inside = spans_inside_tr(text)

    def covered(at):
        return any(a <= at < b for a, b in inside)

    out = []
    found = []
    scan(text, 0, found)
    for at, v in sorted(found):
        if JA.search(v) and not covered(at) and v not in KEEP:
            out.append((text[:at].count("\n") + 1, v))
    return out


def nested(path):
    """`tr(en, tr(en, ja))` の入れ子を挙げる。英語が2か所にあり、片方だけを直す誤りが起きるためである。"""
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
        # `=>` より前の `tr(` は、読み込み時に1回だけ評価される。`=>` の右側は呼ぶたびに評価される。
        head = body.split("=>")[0] if "=>" in body else body
        if "tr(" in head:
            out.append((i + 1, m.group(2)))
        i = j + 1
    return out


# 端末版は `entry(…, en, ja)` や `Lang::Ja =>` など書き方が複数あるため、前後6行に英語の文字列があれば対の英語とみなす。
# 訳した文字列の6行以内に、訳していない文字列が1つだけある場合は検知できない。
TUI_DIR = ROOT / "crates" / "cian-tui" / "src"
# 端末版で日本語しか持たない文字列の件数の上限である。上限を超えたら失敗にする。
TUI_CEILING = 0
RS_LIT = re.compile(r'"((?:[^"\\\n]|\\.)*)"')


def _english_ish(s):
    return bool(re.search(r"[A-Za-z]{2}", s)) and not JA.search(s)


def tui_japanese_only():
    """端末版の文字列のうち、対になる英語が見つからない日本語を挙げる。

    テストの日本語は画面に出ないため、テストは見ない。
    """
    out = []
    for path in sorted(TUI_DIR.rglob("*.rs")):
        if path.name == "tests.rs" or path.parent.name == "tests":
            continue
        text = path.read_text(encoding="utf-8")
        # `#[cfg(test)] mod tests { … }` から後も除く。`mod x;` の形では切らない。
        # 宣言だけの行で切ると、後ろにある本体のソースを読まなくなるためである。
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
            # `Lang::Ja =>` と `Lang::En =>` の分岐は、同じ match に対の文字列があるため数えない。
            if "Lang::Ja" in lines[n] or "Lang::En" in lines[n]:
                continue
            # `if lang == Lang::Ja { … } else { … }` は、コメントを挟むと英語が4〜5行離れるため、前後6行を見る。
            # 範囲を広げると、訳していない文字列を、離れた英語と対になっているとみなす。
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
        print(f"  ■ tr が入れ子になっています  {f}:{n}  {t}  外側の tr だけを残してください")
    for f, n, t in stuck:
        print(f"  ■ tr を読み込み時に1回だけ評価しています  {f}:{n}  {t}"
              "  言語の切り替えが反映されないため、関数に変えて表示のたびに呼んでください")
    if bad or stuck:
        print()
    print(f"  ウィンドウ版: 日本語と英語の両方がある文字列 {done} / {total}（{pct}%）"
          f"（日本語だけ {len(left)} 件、上限 {GUI_CEILING}）"
          + (f"（訳さないと決めたもの {len(KEEP)} 件は除く）" if not left else ""))
    if done < LEAST_TR:
        print(f"  ✗ ウィンドウ版の tr() が {done} 件しか見つかりません（下限 {LEAST_TR}）")
    gui_over = len(left) > GUI_CEILING
    if gui_over:
        print(f"  ✗ ウィンドウ版の日本語だけの文字列が、上限 {GUI_CEILING} 件を超えています")
        for f, n, v in [] if "--list" in sys.argv else left[:20]:
            print(f"    {f}:{n}  {v[:88]}")
    over = len(tui) > TUI_CEILING
    print(f"  端末版: 日本語だけの文字列 {len(tui)} 件"
          + ("（上限 %d を超えています）" % TUI_CEILING if over else f"（上限 {TUI_CEILING}）"))
    if over or "--list" in sys.argv:
        for name, n, line in tui:
            print(f"    {name}:{n}  {line[:88]}")
    print("=" * 72)
    return 1 if (bad or stuck or over or gui_over or done < LEAST_TR) else 0


if __name__ == "__main__":
    sys.exit(main())
