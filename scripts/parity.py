#!/usr/bin/env python3
"""端末版とウィンドウ版（gui/）が、同じ機能を同じ言葉で画面に表示しているかを調べる。

使い方は `python3 scripts/parity.py [--list]` である。--list を付けると、調べる語の一覧を表示する。
"""
import re
import sys
from pathlib import Path

import guisrc

ROOT = Path(__file__).resolve().parent.parent
GUI = guisrc.renderer_text()


def region(start, end):
    """画面のソースから start と end の間の区画を返す。ファイル全体を探すと、
    ヘルプ画面に同じ語があるためにメニューから消えた語を見逃す。"""
    i = GUI.index(start)
    return GUI[i: GUI.index(end, i)]


def labels_in(text):
    """区画 text がメニュー行として出す文字列の集合を返す。
    `label:` の右は三項式の場合があるため、`label:` の行の文字列を全部拾う。"""
    out = set()
    for line in text.splitlines():
        if "label:" in line:
            out |= set(re.findall(r"'((?:[^'\\]|\\.)*)'", line.split("label:", 1)[1]))
    # `group(` の行も文字列を全部拾う。ラベルが `tr(en, ja)` の場合があるためである。
    for line in text.splitlines():
        if "group(" in line:
            out |= set(re.findall(r"'((?:[^'\\]|\\.)*)'", line.split("group(", 1)[1]))
    # `['key', 'label']` の形では、ラベルが `tr(en, ja)` の場合に日本語が2つ目の文字列になる。
    out |= {p for p in re.findall(
        r"\['[^']*',\s*(?:tr\([^,]*,\s*)?'((?:[^'\\]|\\.)*)'", text)}
    return {re.sub(r"\s+", " ", x).strip() for x in out}


# ウィンドウ版の語は、メニュー・トグル・並び替えの画面を作る関数の範囲だけから集める。
MENU_WORDS = labels_in(region("function viewerRows()", "const cfg = {"))
MENU_WORDS |= labels_in(region("function contextRows()", "/// A row that opens a submenu"))
MENU_WORDS |= labels_in(region("function aiRows()", "const CONTEXT = {"))
MENU_WORDS |= labels_in(region("function menuRows()", "function drawMenu()"))
TOGGLE_WORDS = labels_in(region("const TOGGLES = {", "const SORT_MENU = {"))
# 並び替えの語は `function sorts()` が返す。`tr()` を読み込み時に評価すると言語の
# 切り替えが反映されないため、定数ではなく関数にしてある（検査は scripts/i18n.py）。
SORT_WORDS = labels_in(region("function sorts()", "async function applySort"))

# 使わなくなった言い方と、代わりに使う語の表である。どちらの前端の画面の文字列にも残さない。
# メニューだけ直してヘルプを古いままにすると、同じ画面に二通りの呼び方が並ぶためである。
RETIRED = {
    "不要さがし": "ゴミファイル検出",
    "不要ファイル検出": "ゴミファイル検出",
    "畳み方の案": "ディレクトリ構成を提案",
    "自由に訊く": "チャット",
    "改名案": "指示でリネーム / AIリネーム",
    "意味検索": "セマンティック検索",
    "メモ帳流": "メモ帳",
    "名前を変える": "リネーム",
    "行き先を指定してコピー": "指定先へコピー",
    "まとめてリネーム": "エディタでリネーム",
    "差分をとる": "左右を比較",
    "重複を探す": "重複ファイルを検出",
}

# 使わなくなった言い方を探すファイルの一覧である。コメントの行は speech() が除く。
TEXTS = [guisrc.rel(f) for f in guisrc.renderer_files()] + ["crates/cian-tui/src/lib.rs", "crates/cian-tui/src/menu_item.rs",
         "crates/cian-tui/src/palette.rs", "crates/cian-tui/src/toggles.rs",
         "crates/cian-tui/src/commands.rs"] + sorted(
             f"crates/cian-tui/src/render/{p.name}" for p in (ROOT / "crates/cian-tui/src/render").glob("*.rs"))


# 端末版から読み取る語の数の下限である。`tr(` の書き方が変わって取りこぼした場合に、検査を失敗させる。
LEAST_WORDS = {"menu_labels": 105, "toggle_labels": 6, "sort_words": 3, "tui_verbs": 170}


def short_lists():
    """読み取った数が下限より少ない一覧の、名前・件数・下限を返す。"""
    got = {f.__name__: len(f()) for f in (menu_labels, toggle_labels, sort_words, tui_verbs)}
    return [(name, got[name], least) for name, least in LEAST_WORDS.items() if got[name] < least]


def speech(path):
    """path の行のうち、行頭が `//`・`*`・`#` ではない行を (行番号, 行) で返す。"""
    out = []
    for n, line in enumerate((ROOT / path).read_text(encoding="utf-8").splitlines(), 1):
        t = line.lstrip()
        if t.startswith("//") or t.startswith("*") or t.startswith("#"):
            continue
        out.append((n, line))
    return out


# ウィンドウ版にまだ無い機能の項目と、理由の表である。KNOWN に書いた項目は指摘しない。
KNOWN = {
}

# ウィンドウ版がエンジンの答えから組み立てるラベルと、組み立てる箇所の正規表現である。
# 端末版は OS ごとに3通り書き、ウィンドウ版は file_manager_name() の1語を差し込む。
BUILT = {
    "Finder で表示": r"osCan\.file_manager\} で表示",
    "エクスプローラーで表示": r"osCan\.file_manager\} で表示",
    "ファイルマネージャで表示": r"osCan\.file_manager\} で表示",
}

def menu_labels():
    lib = (ROOT / "crates/cian-tui/src/menu_item.rs").read_text(encoding="utf-8")
    # ラベルのある `fn label` から後を読む。`impl MenuItem` は2つあり、1つ目から読むと
    # 語をほとんど集められないまま合格になるためである。
    blk = lib[lib.index("fn label(self, lang: Lang)"):]
    blk = blk[: blk.index("\n    }\n")]
    out = []
    for m in re.finditer(r"MenuItem::(\w+) =>", blk):
        seg = blk[m.end(): m.end() + 500]
        ja = re.findall(r'tr\(\s*lang,\s*"(?:[^"\\]|\\.)*",\s*"((?:[^"\\]|\\.)*)"', seg)
        if ja:
            out.append((f"MenuItem::{m.group(1)}", ja[0]))
    return out


def toggle_labels():
    tg = (ROOT / "crates/cian-tui/src/toggles.rs").read_text(encoding="utf-8")
    blk = tg[tg.index("fn toggle_rows"): tg.index("fn toggles_move")]
    return [(f"ToggleId::{i}", ja) for i, ja in
            re.findall(r'ToggleId::(\w+),?\s*\n?\s*tr\(self\.lang,\s*"[^"]*",\s*"([^"]*)"', blk)]


def sort_words():
    rd = (ROOT / "crates/cian-tui/src/render/mod.rs").read_text(encoding="utf-8")
    blk = rd[rd.index("pub(crate) fn sort_label"):]
    blk = blk[: blk.index("\n}\n")]
    return [("sort_label", ja) for ja in re.findall(r'tr\(lang,\s*"[^"]*",\s*"([^"]*)"', blk)]


def tui_verbs():
    cm = (ROOT / "crates/cian-tui/src/commands.rs").read_text(encoding="utf-8")
    verbs = set()
    for m in re.finditer(r'^\s{12}((?:"[a-zA-Z0-9_!-]+"\s*\|\s*)*"[a-zA-Z0-9_!-]+")\s*(?:if [^=]*)?=>',
                         cm, re.M):
        verbs |= set(re.findall(r'"([^"]+)"', m.group(1)))
    return verbs


def gui_verbs():
    names = set()
    for m in re.finditer(r"\{\s*name:\s*'([^']+)'(.*?)\},?\n", GUI):
        names.add(m.group(1))
        al = re.search(r"alias:\s*\[([^\]]*)\]", m.group(2))
        if al:
            names |= set(re.findall(r"'([^']+)'", al.group(1)))
    return names


# AI に渡すプロンプトを探すクレートである。
AI_CRATES = {
    "cian-tui": ROOT / "crates/cian-tui/src",
    "cian-server": ROOT / "crates/cian-server/src",
}


def ai_prompts():
    """クレートごとに、`"You ` で始まる文字列リテラル（AI のシステムプロンプト）を集める。
    両前端が同じプロンプトを別々に持つと、片方だけ直した場合に食い違うためである。"""
    out = {}
    for crate, src in AI_CRATES.items():
        found = set()
        for path in sorted(src.rglob("*.rs")):
            text = path.read_text(encoding="utf-8")
            for m in re.finditer(r'"You [^"]{40,}"', text, re.S):
                # 行の継続（`\`・改行・行頭の空白）を1つの空白に直してから比べる。
                body = re.sub(r"\\\s*\n\s*", " ", m.group(0))
                found.add(re.sub(r"\s+", " ", body).strip())
        out[crate] = found
    return out


def shared_prompts():
    """cian-tui と cian-server の両方に書かれているプロンプトの一覧を返す。"""
    p = ai_prompts()
    return sorted(p["cian-tui"] & p["cian-server"])


def head(label):
    """`コピー  (Ctrl+C)` から、キーの表記を除いた名前を返す。ウィンドウ版はキーを別の列に表示するためである。"""
    label = re.sub(r"\s\s+\([^)]*\)$", "", label)
    return re.sub(r"\s+", " ", label).strip()


def main():
    words = menu_labels() + toggle_labels() + sort_words()
    if "--list" in sys.argv:
        for where, ja in words:
            print(f"  {where:28} {head(ja)}")
        print(f"\n  コマンド名 {len(tui_verbs())} 個（commands.rs から読み取ったもの）")
        print(f"  免除 {len(KNOWN)} 件")
        return 0

    short = short_lists()
    if short:
        print("=" * 72)
        for name, got, least in short:
            print(f"  ✗ {name}() が {got} 件しか読み取れません（下限 {least}）。"
                  "ソースの書き方が変わった場合は、正規表現を直してください")
        print("=" * 72)
        return 1

    missing = []
    for where, ja in words:
        h = head(ja)
        if not h or h in KNOWN:
            continue
        pool = (TOGGLE_WORDS if where.startswith("ToggleId")
                else SORT_WORDS if where == "sort_label"
                else MENU_WORDS)
        if h in BUILT:
            if not re.search(BUILT[h], GUI):
                missing.append((where, f"{h}（ラベルを組み立てる処理が見つかりません）"))
            continue
        if h not in pool:
            missing.append((where, h))

    lost = sorted(v for v in tui_verbs() - gui_verbs() if v not in {"-"})

    doubled = shared_prompts()

    retired = []
    for path in TEXTS:
        for n, line in speech(path):
            for bad, good in RETIRED.items():
                if bad in line:
                    retired.append((path, n, bad, good))

    print("=" * 72)
    if not missing and not lost and not retired and not doubled:
        shared = len(ai_prompts()["cian-tui"] | ai_prompts()["cian-server"])
        print(f"  語 {len(words)} 件・コマンド {len(tui_verbs())} 件・"
              f"使わない言い方 {len(RETIRED)} 件を調べ、"
              f"両方の前端で揃っています（免除 {len(KNOWN)} 件）")
        print(f"  片方のクレートにだけ書いた AI のプロンプトは {shared} 件です"
              f"（両方のクレートに重複しているものは 0 件）")
        print("=" * 72)
        return 0
    for where, h in missing:
        print(f"  ■ 端末版の「{h}」がウィンドウ版の画面にありません  ({where})")
    for v in lost:
        print(f"  ■ 端末版の :{v} がウィンドウ版のコマンドの一覧（buildCommands）にありません")
    for path, n, bad, good in retired:
        print(f"  ■ 使わない言い方「{bad}」が {path}:{n} にあります → 「{good}」に直してください")
    for text in doubled:
        print(f"  ■ 同じ AI のプロンプトが、両方のクレートに書かれています")
        print(f"    「{text[:70]}…」")
        print(f"    → cian_core::aiprompt に移して、両方から参照してください")
    print()
    print("  言葉は端末版に合わせます。ウィンドウ版の言葉を直してください。")
    print("  ウィンドウ版にまだ無い機能の場合は、scripts/parity.py の KNOWN に理由を書いてください")
    print("=" * 72)
    return 1


if __name__ == "__main__":
    sys.exit(main())
