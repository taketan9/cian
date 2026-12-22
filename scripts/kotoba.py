#!/usr/bin/env python3
"""画面に出る**言葉**の質。文言そのものを、毎回同じ基準で見る。

`i18n.py` は「両方の言葉で言えるか」を数え、`widths.py` は「桁で測っているか」
を数える。**どちらも中身は見ていない。** 両方の言葉で言えて、桁も合って
いて、それでも読んだ人が身構える文はある。利用者の指摘は
そこであった（「トグルの補足文の日本語が AI 的」）。

    python3 scripts/kotoba.py          # 項目ごとの件数
    python3 scripts/kotoba.py --list   # 一行ずつ

## 基準は `tr()` の doc コメントにある

規則は誰かの好みではなく、`crates/cian-tui/src/theme.rs` の `tr()` に
書いてある（英語は小文字始まり・日本語は敬体・末尾に句点を打たない・
**ダッシュでつながず2文にする**・「今のところ」と言わない）。**書いてあるのに
機械が見ていなかったのは、そのうち句点だけ**であった
（`nothing_cian_says_ends_in_a_full_stop`）。ここは残りを見る。

## 上限で見る（`i18n.py` の `TUI_CEILING` と同じ作法）

①と②は**いま多い**ので、0 を要求すると初日から落ちて読まれなくなる。
`audit.py` が一度「当てにならない指摘が7件」で読まれなくなった形である。だから
**いまの数を上限として書き、増えたら落とす**。減らすのは触った箇所から少しずつ。
③だけは 0 が上限の監視で、**入り込んだ日に失敗する**。

## 項目① 英語しか言えないメッセージ

**端末版の既定の言語は日本語である**（`Lang::from_opt`。設定が無ければ日本語）。
それなのに `self.message` と `Popup::Notice` の文字列には、`tr()` を通らず
英語だけのものが並んでいる。`copy failed: {}`、`backup failed, not saving`、
`no password or key set for {}@{}`。**失敗のメッセージほどここに多い**。

`i18n.py` は逆向き（日本語しか言えないもの）しか数えていないので、これは
**どの基準にも映っていなかった**。

数え方: `self.message = Some(…)` と `Popup::Notice { lines: […] }` の
**釣り合った括弧の中だけ**を見て、日本語も `tr(` も無く、英字2語以上の
リテラルがあるもの。前後数行の範囲で見ると近くの doc コメントを拾うので、
式の中だけを読む。

## 項目② ダッシュでつないだ一文

`tr()` の doc がいちばん長く説明している規則である:

> **Two sentences, not a dash.** State what happened, then what can be done
> about it. `unsaved changes — Ctrl+S saves` reads as one breathless thought;
> `unsaved changes. Ctrl+S saves` is two clear ones.

規則は書かれているが、**機械が見ていたのは句点だけだった**。ここは残りを見る。見て
いない**。doc が「悪い例」として挙げている
`unsaved changes — Ctrl+S saves` は、`mouse.rs` にその日本語版がそのまま
生きている（「未保存の変更があります — :w で保存、:q! で破棄」）。

**ダッシュが全部だめではない。** 題（「 コミットメッセージ生成 — 編集中 」）
のように、二つの文ではなく**一つの名前の中の区切り**として使うものがある。
それは `WAIVED` に理由つきで書く。消すのではなく、なぜ指摘しないのかを
残す（`audit.py` の `TERM_OK` と同じ）。

## 項目③ 型どおりの言い回し

「AI っぽい」の正体は、**書き手が一度も声に出していない言い回し**である。
いまは 0 件である。だからこの項目は**監視**で、上限は 0。増えた日に失敗する。

**辞書に足すときは変異テストを。** 「指摘が消えた」ではなく「検査が何も報告しなかった」を
cian では5回やっている（`keycover.py` が 72 → 2 種に落ちたまま百分率を
出し続けた件）。壊した版で失敗することを確かめてから戻すこと。
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

# hook が別の場所からこのファイルを読み込んでも、隣の guisrc.py を import できるようにする。
sys.path.insert(0, str(Path(__file__).resolve().parent))
import guisrc  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
TUI = ROOT / "crates" / "cian-tui" / "src"
# 設定画面が読み上げる表。**ここもユーザが読む画面である**。この
# 検査の外だった。設定画面の言葉がここに残っていて、④が
# 報告せずに通していた。拾うのは `*_ja:` の1行だけで、テストの文字列や
# Lua の見本は入らない。
LUA = ROOT / "crates" / "cian-lua" / "src"
LUA_FILES = ("settings_schema.rs", "settings_keymap.rs")
# ウィンドウ版が画面に出す断りの言葉の**半分はエンジンが書いている。** `say()` に
# そのまま流れるので、これもユーザが読む画面である。`zip へはコピー（追加）のみ`
# は端末版とウィンドウ版の両方で直したのに、ここに三つ目のコピーが残っていた
# **入口は `bail!` / `anyhow!` / `format!` の三つだけ**にして、
# 検査の中の文字列は入れない。
SRV = ROOT / "crates" / "cian-server" / "src"

JA = re.compile(r"[぀-ヿ一-鿿]")
WORD = re.compile(r"[A-Za-z]{2,}")
JA = re.compile(r"[ぁ-んァ-ヶ一-龠]")
RS_LIT = re.compile(r'"((?:[^"\\\n]|\\.)*)"')
JA_FIELD = re.compile(
    r'\b(?:default|category|label|help|what|how)_ja\s*:\s*"((?:[^"\\\n]|\\.)*)"')
JS_LIT = re.compile(r"'((?:[^'\\\n]|\\.)*)'|\"((?:[^\"\\\n]|\\.)*)\"|`((?:[^`\\]|\\.)*)`")

# 上限
#
# **増えたら落ちる。減らすのは別の日。** 直したら、その日の数まで下げること
# （下げ忘れると、直したぶんの余白でまた増やせてしまう）。
ENGLISH_ONLY_CEILING = 0  # 端末版。既定が日本語なのに英語しか言えないメッセージ
# 103 → 102（`:key` の案内を tr() に通した）。**直したら上限も
#   その日の数まで下げる。** 下げ忘れると、直したぶんの余白でまた増やせる
# 102 → 100（`:theme` の「覚えました／覚えられません」を
#   日本語でも言えるようにした。触った箇所から少しずつ）
# 38 → 2（同じ日の続き）。**残す2本には理由がある**:
#   `chmod {arg}` は操作の名前（コマンド名そのもの）で、文ではない。
#   `key={:?} mods={:?} alt_screen={}` は `:keys` の診断で、**そのまま貼って
#   もらうためのもの**。訳すと貼られた字が読めなくなる
# 100 → 38。**59 件をまとめて両方の言葉にした。** クリップ
#   ボード・コピー・書庫・閲覧・保存・git/svn・リモートペイン・`:tar` などの
#   使い方案内。**端末版を毎日使う人の言葉は日本語**なので、失敗のメッセージが
#   英語のままなのはウィンドウ版の裏返しの同じ不具合だった。残りは案内文と記録用
ENGLISH_ONLY_JS_CEILING = 0  # ウィンドウ版。片付いた（`:view` の使い方案内が最後の1本）
DASH_CEILING_RS = 0        # 端末版。`tr()` の両方の言葉ぶんを数えるので、報せの数のほぼ倍
# 124 → 125。**文章が増えたのではなく、見る場所が増えた。**
#   エンジン（`cian-server`）の断りの言葉を読むようにしたら、そこに1本あった
#   （`中身が違います — 手元 … ≠ 向こう …`）。数え上げの上限を上げるのは
#   これだけが理由で、書き手が増やしたぶんは**一つも入っていない**
DASH_CEILING_JS = 0        # ウィンドウ版
# 156 → 155。`vim（既定）／ メモ帳。…` を `notepad / vim` に
#   書き直したときにダッシュが1本減った。**直したら上限も下げる**
# 硬い言い方である。**ここは 0 を目指す。** 数が少なく、直し方が一つに決まる。
STIFF_CEILING = 0


def strip_line_comments(text: str) -> str:
    """行頭が `//` の行だけ落とす。**賢くしない。** 文字列の中の `//` を
    消そうとして `audit.py` が一度 `'http://'` を壊している。"""
    return "\n".join("" if l.lstrip().startswith("//") else l for l in text.splitlines())


def balanced(text: str, i: int, oc: str, cc: str) -> int:
    """`i` の括弧に釣り合う閉じ括弧の位置。文字列の中の括弧は数えない。"""
    depth, j = 0, i
    while j < len(text):
        c = text[j]
        if c in "\"'`":
            q, j = c, j + 1
            while j < len(text) and text[j] != q:
                if text[j] == "\\":
                    j += 1
                j += 1
        elif c == oc:
            depth += 1
        elif c == cc:
            depth -= 1
            if depth == 0:
                return j
        j += 1
    return len(text) - 1


# 画面に出る文字列
#
# **入口は1つにまとめる。** ②と③が「どこを見るか」で割れると、片方だけ直したときに
# もう片方が何も報告しない。定義はここ1つ:
#
#   * `tr(…)` の引数（両前端。端末版の固定文言はすべてここを通る）
#   * `entry(…)` の引数（`?` のキー一覧である。**ここは `tr()` を通らない。**
#     `tr()` を通らないので、ダッシュでつないだ一文が 21 行残っていた）
#   * `self.message = Some(…)` / `Popup::Notice { lines: […] }`（端末版）
#   * `say(…)`（ウィンドウ版）
#
# `cian-core` は画面を持たないので見ない。あそこの英文は `substitute.rs`
# の使い方案内のように、端末版が `tr()` に包み直して出すか、出ないかのどちらか。
def unescape_dashes(text: str) -> str:
    """`\\u2014` のようなエスケープを、その文字に戻す。

 **この検査には盲点があった。** 画面の文言のダッシュを 0 件に
    したあとも、`gui/renderer.js` には `\\u2014` と書かれたダッシュが 34 本
    残っていた。日本語側だけが直り、英語側はそのままだった。ソースの字面では
    `—` に見えないため、この検査が一度も指摘していなかった。
    """
    return re.sub(r"\\u(2014|2015|2500|2501)",
                  lambda m: chr(int(m.group(1), 16)), text)


def screen_strings():
    out = []
    for path in sorted(TUI.rglob("*.rs")):
        if path.name == "tests.rs" or path.parent.name == "tests":
            continue
        rel = path.relative_to(ROOT).as_posix()
        text = strip_line_comments(unescape_dashes(path.read_text(encoding="utf-8")))
        for start, end in _outermost(
                _call_spans(text, r"\btr\(")
                + _call_spans(text, r"\bentry\(")
                + _msg_spans(text)):
            for m in RS_LIT.finditer(text[start : end + 1]):
                out.append((rel, text[:start].count("\n") + 1, m.group(1)))
    for js in guisrc.renderer_files():
        text = strip_line_comments(unescape_dashes(js.read_text(encoding="utf-8")))
        for start, end in _outermost(_call_spans(text, r"\btr\(") + _call_spans(text, r"\bsay\(")):
            for m in JS_LIT.finditer(text[start : end + 1]):
                lit = next((g for g in m.groups() if g is not None), "")
                out.append((guisrc.rel(js), text[:start].count("\n") + 1, lit))
    for path in sorted(SRV.rglob("*.rs")):
        rel = path.relative_to(ROOT).as_posix()
        text = strip_line_comments(unescape_dashes(path.read_text(encoding="utf-8")))
        spans = _outermost(
            _call_spans(text, r"\bbail!\(")
            + _call_spans(text, r"\banyhow!\(")
            + _call_spans(text, r"\bformat!\(")
        )
        for start, end in spans:
            for m in RS_LIT.finditer(text[start : end + 1]):
                if JA.search(m.group(1)):
                    out.append((rel, text[:start].count("\n") + 1, m.group(1)))
    for name in LUA_FILES:
        rel = f"crates/cian-lua/src/{name}"
        text = strip_line_comments(unescape_dashes((LUA / name).read_text(encoding="utf-8")))
        for m in JA_FIELD.finditer(text):
            out.append((rel, text[: m.start()].count("\n") + 1, m.group(1)))
    return out


def _outermost(spans):
    """入れ子は外側だけ。`self.message = Some(tr(...))` は一つの報せで、
    `tr(` の span と `Some(` の span で**同じ文字列を二度数える**。
    数を数える検査で二度数えると、上限が実際の倍を許してしまう。"""
    spans = sorted(set(spans))
    return [s for s in spans if not any(a <= s[0] and s[1] <= b for a, b in spans if (a, b) != s)]


def _call_spans(text, pattern):
    spans = []
    for m in re.finditer(pattern, text):
        start = m.end() - 1
        spans.append((start, balanced(text, start, "(", ")")))
    return spans


def _msg_spans(text):
    spans = []
    for m in MSG_START.finditer(text):
        if m.group(0).rstrip().endswith("("):
            start = m.end() - 1
            spans.append((start, balanced(text, start, "(", ")")))
        else:
            # `lines:` の**すぐ次**が `[` のときだけである。離れた `[` を拾うと、
            # 無関係な行のリテラルまで一つの報せとして数える。`lines:` に
            # 関数の戻り値を渡す形（`crate::util::why(&e)`）に変えた日、
            # 3件そうやって増えた。
            rest = text[m.end():]
            lead = len(rest) - len(rest.lstrip())
            head = rest[lead:]
            offset = 4 if head.startswith("vec![") else 0
            if head[offset : offset + 1] == "[":
                start = m.end() + lead + offset
                spans.append((start, balanced(text, start, "[", "]")))
    return spans


# 項目① 英語しか言えないメッセージ
MSG_START = re.compile(r"\.message\s*=\s*Some\s*\(|Popup::Notice\s*\{\s*lines\s*:")


def english_only_rs():
    """報せの中に、日本語も `tr(` も無く、英字2語以上のリテラルがあるもの。

    span は `_msg_spans` から取る。**入口は1つにまとめる**。ここに同じ理屈の
    コピーを置いていた日、`Popup::Notice { lines: … }` の形を片方だけ直して、
    もう片方が離れた `[` を拾い、無関係な3件を数えた。
    """
    out = []
    for path in sorted(TUI.rglob("*.rs")):
        if path.name == "tests.rs" or path.parent.name == "tests":
            continue
        text = strip_line_comments(unescape_dashes(path.read_text(encoding="utf-8")))
        for start, end in _msg_spans(text):
            body = text[start : end + 1]
            # 日本語が一つでもあれば、両方の言葉を持つ形（`if ja {}` など）。
            if JA.search(body) or "tr(" in body:
                continue
            line = text[:start].count("\n") + 1
            for lit in sorted({x.group(1) for x in RS_LIT.finditer(body)}):
                if JA.search(lit) or "://" in lit or lit in WAIVED:
                    continue
                # 1語だけのものは値（`left` `custom` `view`）で、文ではない。
                if len(WORD.findall(lit)) >= 2:
                    out.append((path.relative_to(ROOT).as_posix(), line, lit))
    return out


def english_only_js():
    out = []
    for js in guisrc.renderer_files():
        text = strip_line_comments(unescape_dashes(js.read_text(encoding="utf-8")))
        for m in re.finditer(r"\bsay\(", text):
            start = m.end() - 1
            end = balanced(text, start, "(", ")")
            body = text[start : end + 1]
            if JA.search(body) or "tr(" in body:
                continue
            line = text[: m.start()].count("\n") + 1
            for x in JS_LIT.finditer(body):
                lit = x.group(1) or x.group(2) or x.group(3) or ""
                if JA.search(lit) or lit in WAIVED:
                    continue
                # 差し込みだけの行（`${a} → ${b}`）は文ではない。英字2語以上を、
                # **差し込みを外してから**数える。
                bare = re.sub(r"\$\{[^}]*\}", "", lit)
                if len(WORD.findall(bare)) >= 2:
                    out.append((guisrc.rel(js), line, lit))
    return out


# 項目② ダッシュでつないだ一文
#
# 前後に空白のあるダッシュだけを見る。`read-only` の `-` や `→` は別の話である。
DASH = re.compile(r"[ 　](?:──|—|―)[ 　]")

# **ダッシュが区切りとして正しいものである。理由が要る。**
WAIVED = {
    # コマンド名そのもの。`each_report` の第1引数で、画面には
    # 「chmod 755: 3 件」の形で出る。訳すと打つ名前と合わなくなる。
    "chmod {arg}",
    # `:keys` の診断。押されたキーの生の値をそのまま出す行で、
    # 読む相手は僕である（利用者には `:keys` を押したときだけ出る）。
    "key={:?} mods={:?} alt_screen={}",
    # タイトルの中の区切り。二つの文ではなく、一つの名前と、その状態。
    " コミットメッセージ生成 — 編集中 ",
    " commit message — editing ",
    # キーの表の左右。ダッシュは鍵と説明のあいだの罫線で、文ではない。
    "jj  /  ｊｊ  /  っｊ",
}


def dashes():
    """画面に出る文字列のうち、ダッシュで二つの文をつないだもの。"""
    return [
        (path, line, lit)
        for path, line, lit in screen_strings()
        if DASH.search(lit)
        and lit not in WAIVED
        and len(lit.strip()) >= 8
        and not set(lit.strip()) <= set("─—― ")
    ]


# 項目④ 硬い言い方
#
# 利用者の指摘は「AI 独特の表現 『題』『釦』『綱』『たったの2つです』
# みたいな違和感のある表現の洗い出しおよびリライト」。
#
# **日常語を、硬い一字の漢語で書く癖**だ。ボタンを「釦」、ページを「頁」、
# タイトルを「題」。読めるが、**その人が声に出して言わない言い方**で、それが
# 「機械が書いた」と感じさせる。
#
# 難しいのは、cian には**わざと一字の言葉がある**ことである。枠・桁・ペイン・
# パネルは別のものを指す言葉で、揃えて「きれいに」すると意味が死ぬ
# （`skills/massara-check` に書いてある）。だから見るのは
# **「ふつうの日本語アプリが別の言い方をするもの」だけ**にする。
STIFF = {
    "釦": "ボタン",
    "頁": "ページ",
    "卓": "テーブル",
    "匣": "箱",
    "燈": "明かり",
    "綱": "ロープ / 一覧",
    # **「面」は画面の一部を指す言葉として硬い。** cian が指しているのは
    # 「画面上の四角」で、それは `枠`。`面` は端末版にもウィンドウ版にも出ていた
    # （`F12` の説明）
    "面をズーム": "枠をズーム",
    "面を広げる": "枠を広げる",
    "この面": "この枠",
    # 「窓」は**ウィンドウ版の用語**としては正しいが、画面に出す言葉としては
    # ふつうのアプリが「ウィンドウ」と言う
    "窓に合わせ": "ウィンドウに合わせ",
    "窓ぜんたい": "アプリ全体",
    "窓のもの": "ウィンドウ版のもの",
    "窓では": "ウィンドウ版では",
    "上の窓": "上のウィンドウ版",
    "窓と見た目": "ウィンドウと見た目",
    "窓の見た目": "ウィンドウの見た目",
    "窓版": "ウィンドウ版",
 # ひと通り。**読めるが、その人が声に出して言わない言い方**が
    # 出どころで、上の一字漢語と同じ癖である。直した先を鍵にして、戻ったら失敗させる。
    "この機械": "このパソコン",
    "この端末を経由": "このパソコンを経由",   # 「端末」そのものは cian の言葉
    "見捨て": "強制終了",
    "縛ったキー": "割り当てたキー",
    "縛らなかった": "割り当てていない",
    "走らせ": "実行",
    "で走り": "で実行",
    "順に走り": "順に実行",
    "外で走る": "外で動く",
    "d 忘れる": "d 削除",
    "結果を言います": "結果を表示します",
 # 利用者が一つずつ名指しした直し（`打って絞る`→フィルタ、
    # `未適用`→まだ切り替えていない、`メモ帳`→notepad、`着せ替わります`→
    # その場で変わる）。**`半角ブロック` は「そのままでいい」**と言われたので
    # 辞書に入れない。入れると、残すと決めたものを毎回指摘することになる。
    "打って絞": "フィルタ",
    # **「打つ」は辞書に入れない。** 入力欄では `入力` に直したが、散文の
    # 「コマンドを打つ」「手で打つなら」「文字を打つ所」は書き手の声で、
    # 型ではない（`してしまいます` と同じ理由）。鍵にすると、残すと決めた
    # 3本を毎回指摘することになる
    "絞込": "フィルタ",        # 帯と足元。散文の「絞り込み」は別
    # **同じ機能に名前が3つあった**（入力同期／同時入力／同期入力）。
    # `parity.py` は端末版とウィンドウ版の**間**しか見ないので、両方に3つとも
    # あるこれは素通りする。呼び名は「シンクロ入力」とする。
    "入力同期": "シンクロ入力",
    "同時入力": "シンクロ入力",
    "同期入力": "シンクロ入力",
    # `T` の画面の呼び名も3つある。呼び名は「トグル」とする
    "各種スイッチ": "トグル",
    "UIトグルメニュー": "トグル",
    "未適用": "まだ切り替えていません",
    "メモ帳": "notepad",
    "着せ替わ": "その場で変わります",
    "着きます": "その場で変わります",
    "けた待ち": "あと1けた",
    "触らず": "触りませんでした",
    "握っています": "使っています",
    "立っている側": "カーソルのある側",
    "向こうの書いたもの": "外で書き換えられた内容",
    "場合の答え": "「〜のときは、こちらです」",
    "不可": "できません",
    "未対応": "できません",
    "未記憶": "まだ覚えていません",
    "据置": "そのまま",
 # 利用者が名指しした5語（題・網・鳴る・鳴らない・正しい）。画面に
    # 残っていたのは `名前が正しくありません` の2本だけで、どちらも**何が
    # 悪いのかを言っていない。** 空だったのか、区切り文字が入っていたのか。
    # どちらの言い方もこの前端に既にあったので、そちらへ寄せた。
    #
    # **`無題` と `鳴ります` は入れない**（残すと決まっている）。
    # `無題` はふつうの日本語アプリがそう書く（Word も macOS もそう）。
    # `鳴ります` は本物のベルの話で、鳴るのが仕事である。
    #
    # **註とコミット文は掃かない**（そう決まっている）。`形`・`黙`・
    # `基準` はユーザの目に触れないので、そのままでよい。揃えると
    # `枠`・`桁`・`ペイン` のような、わざと分けてある言葉まで死ぬ。
    "正しくありません": "何が悪いのかを言う（空なのか、使えない字が入っているのか）",
    "正しく設定": "設定のどこが足りないかを言う",
}


def doc_words(listing=False):
    """**画面の外の読み物も、同じ言葉で書く。**

    README・CHECK・GUI.txt は画面の字をそのまま引用する。そこが古いと、
 読んだ人は画面に無い言葉を探すことになる（`CHECK.ja.txt` が
    `「この端末を経由して」` を、`ROADMAP` が `この枠を広げる` を探させていた。
    どちらも、その字を画面から消した日に置き去りになっていた）。

    上限では見ない。辞書は「画面でこう言い換えた」の記録で、読み物の中には
    **その言い換えを説明している行**（この項目、`REQUESTS` の依頼 194、
    `massara-check`）が必ずあるから。数えると、説明が毎回指摘される。
    `--docs` で一覧を出し、直すかどうかは人が決める。
    """
    out = []
    for rel in DOC_FILES:
        path = ROOT / rel
        if not path.exists():
            continue
        for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            for w, better in STIFF.items():
                if w in line:
                    out.append((rel, n, line.strip(), better))
    return out


DOC_FILES = (
    "README.ja.md",
    "packaging/windows/GUI.txt",
    "packaging/windows/START.ja.txt",
    "packaging/windows/CHECK.ja.txt",
    "packaging/windows/DEPLOY.ja.txt",
    "packaging/macos/GUI.ja.txt",
)


def stiff_words():
    return [
        (path, line, lit, STIFF[w])
        for path, line, lit in screen_strings()
        for w in STIFF
        if w in lit
    ]


# 項目③ 型どおりの言い回し
#
# **書き手が一度も声に出していない言い回し。** どれも「間違い」ではなく、
# 「cian はこう言わない」というだけである。左が形、右がなぜ。
STOCK = {
    "ことができます": "「できます」で足りる",
    "ことが可能です": "同上",
    "が可能です": "「できます」",
    "必要があります": "「〜してください」か、何が起きるかを言う",
    "を行います": "その動詞で言う（「削除を行います」→「削除します」）",
    "以下のとおり": "画面に「以下」は無い。指すものを名で言う",
    "以下のように": "同上",
    "上記の": "同上",
    "エラーが発生しました": "何が起きたかを言っていない",
    "正常に": "成功は既定。わざわざ言わない",
    "適切に": "何をもって適切かを言っていない",
    "必要に応じて": "いつ必要かを言っていない",
    "〜する必要がある場合": "同上",
    "ご確認ください": "cian は敬語の階段を上らない。「確認してください」",
    "してしまいます": None,  # 自然な日本語。辞書には**入れない**（下の註）
    "please note": "英語も同じ。cian は `ls` の声で話す",
    "successfully": "成功は既定",
    "in order to": "`to` で足りる",
    "utilize": "`use`",
}
# `してしまいます` は**わざと外してある。** 「シェルが解釈してしまいます」
# （actions.rs:728）は書き手の声で、型ではない。辞書に入れると、この1件のために
# 免除を書くことになる。**辞書は「見た瞬間に機械が書いたと分かる形」だけ。**
STOCK = {k: v for k, v in STOCK.items() if v is not None}


def stock_phrases():
    out = []
    for path, line, lit in screen_strings():
        low = lit.lower()
        for phrase, why in STOCK.items():
            if phrase in lit or phrase in low:
                out.append((path, line, lit, why))
    return out


# 項目⑤ 作った言い回し（画面の外も含む）
#
# **言い換えの表はここ1つだけである。** 直す先を変えたいときは、この表の1行を
# 直して走らせ直す。表が2か所にあると、片方だけ直ったときにもう片方が検査を
# 通してしまう。
#
# 対象は git が追跡しているすべての文字列である。画面に出る文言・マニュアル・
# 設計書・ソースのコメント・検査が印字する文を区別しない。読む相手が利用者か
# 開発者かで言葉を変えない方針である（指示「ドキュメント、
# ソース、コメント、ログ、画面上に表示されるもの、表示されないもの、すべて」）。
#
# 出どころは crmaine の指示3件である。
#   * 作った言い回しを使わない（「AI 的な表現じゃなく、人間の自然言語で」）
#   * ソースのコメントは 5W2H を書き、である調で「やること＋理由」の順に書く
#     （たとえ・経験談・日付・擬人化した口語を使わない）
# * 呼び名の決定（R13）
#
# 左が探す形、右が直す先である。
COINED = {
    # crmaine R13 で本人が決めた呼び名
    "関門": "検査",
    "台帳": "記録ファイル",
    r"見張[るりっら]": "監視する",
    "道具": "ツール",
    "偽物": "模擬サーバー",
    r"のぞ[くきけい]": "参照する",
    # 普通の日本語の熟語は除く（画面・前面・字面・場面・側面・表面・斜面・水面・
    # 局面・全面・反面・一面・両面・他面・対面・書面・平面・方面）。
    r"(?<![画場側表斜平水方局全反一両他対書前字文正])面(?![白積談])": "パネル / 画面",
 # 名指しされた、たとえの言葉
    "旗": "設定の名前そのもの",
    r"(?<![表值])札(?!幌)": "カード / ボタン",
    "受け口": "ハンドラ / 受信処理",
    "殻": "その物の名前",
    "相乗り": "共用",
    "写し": "コピー",
    "合言葉": "パスワード",
    # cian が自分で作った言い回し
    "扉": "入口 / 経路",
    "皿": "担当",
    "砂場": "作業用ディレクトリ",
    "掃引": "全件検査",
    # 「帯域」は普通の日本語なので除く。
    r"(?<![携世])帯(?!域)": "進捗バー",
    # 「席を離れる」「席を外す」は机から離れる意味の普通の日本語なので除く。
    r"(?<![出欠座])席(?!を離|を外)": "実行枠",
    "物差し": "基準 / 測定方法",
    "知らせ": "通知 / メッセージ",
    # 「窓」は前端のことなら `ウィンドウ版`、OS のウィンドウなら `ウィンドウ`、
    # 出たり消えたりするものなら `ダイアログ` か `パネル` と書く。
    "窓": "ウィンドウ版 / ウィンドウ / ダイアログ",
    # 「ゴミ箱」「網羅」「連鎖」「壁打ち」は普通の日本語なので除く。
    "腕": "match の分岐",
    r"網(?!羅)": "ネットワーク",
    "水源": "発生源",
    "罠": "原因 / 危険",
    r"(?<!連)鎖": "原因の連なり",
    "宿主": "埋め込み先",
    r"壁(?!打)": "上限 / 制限",
    r"(?<!ゴミ)箱": "枠",
    # 件数の最大値は「上限」である。時間と件数の両方を言う検査
    # （`deadline.py`）では「時間の上限」「件数の上限」と書き分ける。
    "天井": "上限",
    # 「木曜」「木造」「木材」「根拠」「根本」は普通の日本語なので除く。
    r"(?<![樹])木(?![曜造材])": "階層 / ツリー",
    r"根(?![拠本])": "最上位",
    "満額": "元の大きさ",
    # 「使い道」「近道」「片道」「道具」「道連れ」「道路」は普通の日本語なので
    # 除く。「道具」は上の行が別に拾う。
    r"(?<!使い)(?<![近片])道(?![具連路])": "パス / 経路 / 手段",
    "芯": "中核",
    "尻尾": "残り",
    "束ね": "まとめ",
    "家の言葉": "この前端の用語",
 # 経験談と擬人化（指示で、コメントからも外す）
    # 端末のベルは本当に鳴るので、ベルの話は `COINED_OK_LINE` で除く。
    r"鳴[るりらっ]": "検知する / 失敗する",
    r"噛[むんめ]": "検知する",
    r"踏[むんめま]": "発生する / 再発する",
    r"転[ぶんび](?!送)": "失敗する",
    r"黙[るりっら]": "警告を出さない / 通知せずに",
    "騙": "誤った結果を返す",
    r"正解|答えです": "その動作を直接書く",
    "嘘": "実態と合わない / 誤った",
    # 「有効」「無効」は普通の語なので数えない。
    r"(?<![有無])効(?:く|か|き|い|け)": "適用される / 動作する / 止める / 速くなる（起きることを書く）",
    "鐘": "その物の名前",
    # 文書の構成は「章」、画面や報告の区切りは「項目」、DOM は「要素」とする。
    # 「関節」「季節」「音節」「文節」「節約」「節度」は普通の日本語なので除く。
    r"(?<![関骨季音章文])節(?![約度])": "章 / 項目 / 要素",
    # 口語の強調。判断の根拠にならない（crmaine の `docs/source-style.md`）。
    "原理的に": "仕組み上",
    "方がまし": "事実で理由を書く",
    # 何が起きるかを書かずに済ませる語である。「有効」「無効」は普通の日本語なので除く。
    r"(?<![有無])効[くかきいけ]": "適用される / 動作する / 止める / 速くなる（起きることを書く）",
}

# 指摘しないものである。**消すのではなく、なぜ指摘しないのかを残す。**
COINED_OK = {
    "docs/kotoba-rewrite.ja.md": "言い換えの記録である",
}

# **この検査自身の文も検査する。** 辞書を持つファイルを丸ごと免除していたため、
# `kotoba.py` の説明文だけが古い言葉のまま残っていた。免除するのは
# 辞書の範囲だけとし、下の2行の間だけを読み飛ばす。
# 免除するのは2つの辞書の範囲である。`STIFF` は画面の字を探す鍵なので、
# 古い言葉そのものを持っていなければならない。
# **目印は行頭で探す。** `DICT_SPANS` の中の文字列そのものに当たらないよう、
# 改行を付けて探す。付けずに書いていたとき、`PROSE_JOIN` の範囲がこの表の位置から
# 始まってしまい、検査が自分の正規表現を指摘し続けた。
DICT_SPANS = (
    ("COINED = {", "COINED_FILES = ("),
    ("STIFF = {", "def doc_words"),
    # ②と⑥が探す正規表現そのものである。ダッシュの字を持っていなければ探せない。
    ("DASH = re.compile", "WAIVED = {"),
    ("PROSE_JOIN = re.compile", "def prose_dashes"),
)


# **規則そのものを書いた行は、規則の対象外である。** 使わない言葉を挙げるには、
# その言葉を書くしかない。囲む目印は下の2つの値で、Markdown では HTML のコメント
# として書く。**この説明の中に目印の字を書いてはいけない。** 書くと、そこから
# 免除が始まってファイルの残りが読まれなくなる。
RULE_FROM = "規則の本文（この検査の対象外）"
RULE_TO = "規則の本文（ここまで）"


def without_rule_text(text: str) -> str:
    """目印で囲んだ範囲を落とす。行数は保つ。"""
    if RULE_FROM not in text:
        return text
    out, inside = [], False
    for line in text.splitlines():
        # **目印は行全体で見る。** 文の中で目印に触れただけの行から免除が
        # 始まると、そこから先が丸ごと読まれなくなる。記録ファイルの本文で
        # 目印を引用したときに実際にそうなった。
        bare = line.strip().strip("#").strip("<!->").strip()
        if bare == RULE_FROM:
            inside = True; out.append(""); continue
        if bare == RULE_TO:
            inside = False; out.append(""); continue
        out.append("" if inside else line)
    return "\n".join(out)


def without_dictionary(rel: str, text: str) -> str:
    """検査の対象から外す範囲を落とす。

    外すのは2つである。どのファイルでも、目印で囲んだ規則の本文を落とす。
    `kotoba.py` では、それに加えて辞書と正規表現の範囲を落とす。
    """
    text = without_rule_text(text)
    if not rel.endswith("scripts/kotoba.py"):
        return text
    for begin, end in DICT_SPANS:
        a, b = text.find("\n" + begin), text.find("\n" + end)
        if a < 0 or b < 0 or b < a:
            raise SystemExit(
                f"kotoba.py の辞書の範囲（{begin}）が読めない。免除の目印が"
                "変わると、この検査は自分の表を指摘し続ける")
        # 行数を保つため、落とす範囲は空行に置き換える。
        text = text[:a] + "\n" * text.count("\n", a, b) + text[b:]
    return text

# 本物のベルの話は残す。`語の引用` は、利用者の言葉をそのまま引いている行に
# 付ける印である（記録ファイルは頼まれた言葉をそのまま残す）。
# `COINED` は入れない。**その語に触れただけの行が丸ごと対象外になる。**
# 辞書の範囲は目印で囲んであるので、語での免除は要らない。
COINED_OK_LINE = ("ベル", "bell", "語の引用")

COINED_FILES = (".rs", ".py", ".js", ".md", ".txt", ".html", ".lua")

# いまの数を上限とし、直した分だけ下げる。下限は辞書が縮んだときに失敗する。
# **全部 0 である。** 初回は 839 箇所（doc 360・py 190・js 163・
# rs 102・その他 24）で、同じ日に 0 まで下げた。入り込んだ日に失敗する。
COINED_CEILING = {"rs": 0, "py": 0, "js": 0, "doc": 0, "other": 0}
# **いまの語数を下限にする。** 30 に据えていたあいだ、辞書から1語消しても
# 検査は緑のままだった。語を1つ外すだけで、その語は永久に通るようになる。
# 語を足したらこの数も上げる。
LEAST_COINED_WORDS = 53


def tracked_text_files() -> list[str]:
    """検査の対象になるファイルである。

    **まだ `git add` していないファイルも含める。** `git ls-files` は索引に
    在るものだけを並べるため、新しく書いたファイルは `git add` するまで
    この検査に出てこない。設計書3枚を書いた日、3枚とも上限 0 の検査を
    素通りし、コミットした直後に初めて 2 件を報告した。
    """
    args = ["git", "ls-files", "--cached", "--others", "--exclude-standard"]
    out = subprocess.run(args, cwd=ROOT, capture_output=True, text=True)
    seen = dict.fromkeys(f for f in out.stdout.split() if f.endswith(COINED_FILES))
    return list(seen)


def coined_group(rel: str) -> str:
    if rel.endswith(".rs"):
        return "rs"
    if rel.endswith(".py"):
        return "py"
    if rel.endswith(".js"):
        return "js"
    if rel.endswith((".md", ".txt")):
        return "doc"
    return "other"


def coined_words():
    """作った言い回しを、追跡しているすべての文字列から拾う。

    行ごとに見る。1行に2語あれば2件と数える。
    """
    if len(COINED) < LEAST_COINED_WORDS:
        raise SystemExit(
            f"⑤ の辞書が {len(COINED)} 語しかない（{LEAST_COINED_WORDS} 語のはず）。"
            "探す語が落ちると、この検査は何も見ずに緑を返す")
    out = []
    for rel in tracked_text_files():
        if rel in COINED_OK:
            continue
        try:
            text = (ROOT / rel).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue
        for n, line in enumerate(without_dictionary(rel, text).splitlines(), 1):
            if any(w in line for w in COINED_OK_LINE):
                continue
            for pat, better in COINED.items():
                for _ in re.finditer(pat, line):
                    out.append((rel, n, line.strip(), better))
    return out


# 項目⑥ コメントと文書のダッシュ
#
# **画面の字と同じ規則を、画面の外にも当てる。** 文の関係（理由・条件・言い換え）
# が読み取れないため、ダッシュでつながず文を分ける。出どころは crmaine の
# `docs/source-style.md` である。
#
# コメントの見出しの前後に罫線の記号を書いた行も数える（crmaine と同じ判定）。
# 数えないのは、コード（文字列）の中で cian が出力する区切りの線である。
PROSE_JOIN = re.compile(r"(?<![──])[──]{2}(?![──])")
PROSE_DECO = re.compile(r"[──]{7,}")
PROSE_COMMENT = re.compile(r"^\s*(?://+!?|///|#|--|\*|/\*|<!--)")
PROSE_DATA = re.compile(r'(?:format!\(|== )"[^"]*[──]{2}|"\s*[──]{2}')
# 文ではないものである。**理由を書いて外す。**
PROSE_OK = (
    "──▶",            # mermaid の矢印そのもの
    "──label",         # 同じ矢印の書式の説明
    "~ ──",            # 記録ファイルの検査の正規表現（文ではなく探す形）
    "command line in vim style",  # キー一覧の中の罫線
    "identical lines",  # 差分で省いた行の印
    "で文をつながない",  # 規則そのものを書いている行（字を挙げないと規則が読めない）
)

# 1,473 件を 0 にした。**増えた日に失敗する。** 文ではないものは `PROSE_OK` に
# 理由を書いて外してある。
PROSE_DASH_CEILING = {"rs": 0, "py": 0, "js": 0, "doc": 0, "other": 0}


def prose_dashes():
    """ダッシュで文をつないだコメントと文書。"""
    out = []
    for rel in tracked_text_files():
        try:
            text = (ROOT / rel).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue
        for n, line in enumerate(without_dictionary(rel, text).splitlines(), 1):
            if (PROSE_DECO.search(line) and not PROSE_COMMENT.match(line)) or PROSE_DATA.search(line):
                continue
            if any(w in line for w in PROSE_OK):
                continue
            for _ in PROSE_JOIN.finditer(line):
                out.append((rel, n, line.strip()))
    return out


# 項目⑦ コメントの日付
#
# **経緯と日付はコメントに書かない。** 履歴は git で辿り、頼まれたことは
# `gui/REQUESTS.ja.md` に、届かなかったところは `UNREACHED.ja.md` にある。
# 出どころは crmaine の `docs/source-style.md` である。
#
# 値の説明は数えない。タイムスタンプの定数・SVN のログの見本・`api_version` の
# ように、**日付そのものが仕様である**ものは残す。
DATE_IN_SRC = re.compile(r"20\d\d-\d\d-\d\d")
DATE_SRC_FILES = (".rs", ".py", ".js")
# 日付が値そのものである行である。**理由を書いて外す。**
#   * `2021-01-01`：UTC と JST の差を説明する定数
#   * `+0900`：SVN のログの書式の見本
#   * `api_version`：Azure OpenAI が受け取る版の名前
DATE_OK_LINE = re.compile(r"2021-01-01|\+0900|api_version")
# コメント行だけを見る。コードの中の日付（テストの期待値・設定の既定値）は
# 値であって経緯ではない。
DATE_COMMENT = re.compile(r"^\s*(?:///?!?|#|\*|/\*)")

# 322 件から 0 にした。残っている日付は値の説明だけで、理由を上に書いてある。
DATE_CEILING = 0


def comment_dates():
    """コメントに残っている日付。値の説明は数えない。"""
    out = []
    for rel in tracked_text_files():
        if not rel.endswith(DATE_SRC_FILES):
            continue
        try:
            text = (ROOT / rel).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue
        for n, line in enumerate(text.splitlines(), 1):
            if not DATE_COMMENT.match(line) or DATE_OK_LINE.search(line):
                continue
            for _ in DATE_IN_SRC.finditer(line):
                out.append((rel, n, line.strip()))
    return out


# 項目⑧ コメントの文体
#
# **コメントは である調 で書く。** 画面に出る文言は敬体で、コメントは である調
# である。出どころは crmaine の `docs/source-style.md` である。
#
# 引用の中は数えない。コメントに画面の文言をそのまま引いている箇所であり、
# そこは敬体が正しい。
POLITE = re.compile(r"(ました|ませんでした|ます|ません|です|でした|ください)(?=[。、）\]（\(」・]|が[、。]|ので|から|$|\*\*)")
POLITE_QUOTED = re.compile(r"「[^」]*」|『[^』]*』|`[^`]*`|\"[^\"]*\"|'[^']*'")
POLITE_COMMENT = re.compile(r"^\s*(?:///?!?|#|\*|/\*)")

# 396 件から 0 にした。引用符が行をまたぐ画面の文言が3件あるが、
# この検査の形では当たらない（どちらも英文コメントの中である）。
# **生文字列（`r#"…"#`）の中は数えない。** 自動生成する文書の下書きが
# そこに入っており、文書は敬体で書くためである。
POLITE_CEILING = 0


def polite_comments():
    """コメントに残っている敬体。引用の中は数えない。"""
    out = []
    for rel in tracked_text_files():
        if not rel.endswith((".rs", ".py", ".js")):
            continue
        try:
            text = (ROOT / rel).read_text(encoding="utf-8")
        except (OSError, UnicodeDecodeError):
            continue
        indoc = False
        inraw = False
        for n, line in enumerate(without_dictionary(rel, text).splitlines(), 1):
            if rel.endswith(".py") and len(re.findall(r'"""', line)) % 2 == 1:
                indoc = not indoc
            # Rust の生文字列（`r#"…"#`）はコメントではない。中は文書の下書きで、
            # 敬体で書く。**行頭が `**` の行は、ブロックコメントの続き
            # （`^\s*\*`）と同じ形になる**ため、ここで分けないと数に入る。
            if rel.endswith(".rs"):
                if not inraw and 'r#"' in line:
                    inraw = True
                    continue
                if inraw:
                    if '"#' in line:
                        inraw = False
                    continue
            if not (POLITE_COMMENT.match(line) or indoc):
                continue
            bare = POLITE_QUOTED.sub(lambda m: " " * len(m.group(0)), line)
            for _ in POLITE.finditer(bare):
                out.append((rel, n, line.strip()))
    return out


# 項目⑨ エンジンが返す断り文
#
# **エンジンの断り文は、そのまま画面に出る。** ウィンドウ版は返事の `error` を状態行に
# 出し、端末版も同じ文を出す。①は `tr()` と `self.message` だけを見ていたため、
# `anyhow::bail!` で書いた文は一度も数えていなかった。
#
# **`cian-core` の断り文も日本語で書く。** 境目の話（何が起きたかは core が
# 知っていて、どう言うかは画面が決める）は `cian_core::ops::Refused` が持って
# おり、文字列で返すものは利用者がそのまま読む文である。正本は crmaine で、
# あちらも例外の文を日本語で書く（指示「エンジンの断り文も crmaine に合わせる」）。
#
# `cian-core` 以外（エンジン・SFTP・pty・端末版）は、利用者が読む文なので
# 日本語で書く。上限は 0 である。
ENG_BAIL = re.compile(r'\b(?:anyhow::)?(?:bail!|anyhow!)\s*\(\s*"((?:[^"\\]|\\.)*)"')
ENG_WORDS = re.compile(r"[A-Za-z]{3,}\s+[A-Za-z]{2,}")

CORE_BAIL_CEILING = 0
OTHER_BAIL_CEILING = 0


def engine_refusals():
    """エンジンが返す断り文のうち、日本語で言えないもの。試験の中は見ない。"""
    import importlib.util

    spec = importlib.util.spec_from_file_location("deadline", ROOT / "scripts" / "deadline.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    core, other = [], []
    for rel in tracked_text_files():
        if not (rel.startswith("crates/") and rel.endswith(".rs")):
            continue
        text = (ROOT / rel).read_text(encoding="utf-8")
        for n, line in mod.alive(text):
            if line.lstrip().startswith(("//", "///", "//!")):
                continue
            for m in ENG_BAIL.finditer(line):
                lit = m.group(1)
                if len(lit) < 6 or JA.search(lit) or not ENG_WORDS.search(lit):
                    continue
                row = (rel, n, lit)
                (core if rel.startswith("crates/cian-core/") else other).append(row)
    return core, other


# 項目⑩ コメントの体言止め
#
# **コメントは述語で終わる。** 体言止めは表の中と見出しだけである。名詞で
# 終わる文は、誰が何をするのかを書かずに済ませてしまう（正本の決まり1と2）。
#
# **行ではなくブロックで見る。** コメントは行をまたぐので、行ごとに見ると文の
# 途中を文末と読む。同じ印の連続する行をつないでから「。」で切る。1行だけの
# 注記は見ない（設定名・画面名で書く注記は名詞で終わってよい）。
#
# **この数には測り方の癖が混じる。** 英語の文、行をまたいだままの文、括弧の
# 釣り合いが取れない文が入る。したがって**増えないことだけを見る**。減らすのは
# ファイルを読んで書き直したときである。
TAIGEN_MARK = re.compile(r"^(\s*)(///?!?|#|\*)\s?(.*)$")
TAIGEN_CODE = re.compile(r"`[^`]*`")
TAIGEN_PRED = re.compile(r"(?:る|た|い|う|く|ぐ|す|ず|つ|ぬ|ぶ|む|ない|だ|ます|ません"
                         r"|です|でした|こと|ため|から|ので|か|ね|よ|？|\?)$")

# **0 まで下げない。** 正本の crmaine も体言止めを残しており、割合は
# あちらが 18.6%（584 / 3,137）である。表の見出しやデータ行に添える1行の註は、
# 名詞で終わるのが読みやすい。見るのは**増えないこと**で、触った箇所から
# 少しずつ下げる。
TAIGEN_CEILING = 123


def taigen_comments():
    """述語で終わらないコメントの文。"""
    out = []
    for rel in tracked_text_files():
        if not rel.endswith((".rs", ".py", ".js")):
            continue
        try:
            lines = (ROOT / rel).read_text(encoding="utf-8").splitlines()
        except (OSError, UnicodeDecodeError):
            continue
        i = 0
        while i < len(lines):
            m = TAIGEN_MARK.match(lines[i])
            if not m:
                i += 1
                continue
            start, kind, buf = i, m.group(2), []
            while i < len(lines):
                m2 = TAIGEN_MARK.match(lines[i])
                if not m2 or m2.group(2) != kind:
                    break
                buf.append(m2.group(3).rstrip())
                i += 1
            if len(buf) < 2:
                continue
            # **データの行に付いた注記は、名詞で終わってよい**（正本の決まり3）。
            # 辞書や配列の要素のすぐ上に書く注記がそれで、「なぜこの要素を
            # 外すのか」を名詞で書く形が読みやすい。
            after = lines[i] if i < len(lines) else ""
            if re.match(r"\s*(?:['\"(\[{]|[A-Za-z_]+\s*[:=]|r['\"])", after) \
                    and after.rstrip().endswith((",", "{", "[", "(", ":")):
                continue
            text = " ".join(x for x in buf if x)
            if "|" in text or not JA.search(text):
                continue
            for sent in text.split("。"):
                said = TAIGEN_CODE.sub("X", sent).strip(" *　「」『』:：,、-")
                if len(said) < 14 or len(JA.findall(said)) < 5:
                    continue
                if said.count("（") + said.count("(") != said.count("）") + said.count(")"):
                    continue
                # **文末の括弧は、丸ごと落としてから判定する。** 落とさずに
                # 括弧だけを外すと、その前にある述語が見えなくなり、
                # 「〜ことがある（X の註）」が体言止めに見える。
                said = re.sub(r"[（(][^（()）]*[)）]\s*$", "", said).strip()
                # **括弧を落として短くなった文は、短い注記として見ない。**
                # 上と同じ線で測る。ここで長さを違反の側に数えていたため、
                # 「既定は切である（ウィンドウ版に揃えた）」のように述語を
                # 持つ文が、括弧を落とすと 14 字を切って1件に数えられた。
                if len(said) < 14:
                    continue
                if not TAIGEN_PRED.search(said):
                    out.append((rel, start + 1, said[:66]))
    return out


def show(rows, listing, limit=20):
    for r in rows if listing else rows[:limit]:
        print(f"    {r[0]}:{r[1]}")
        print(f"      {r[2][:88]}")
    if not listing and len(rows) > limit:
        print(f"    …ほか {len(rows) - limit} 件（--list で全部）")


def print_docs() -> None:
    """--docs の一覧（画面の外の読み物に残った、画面で言い換えた言葉）を表示する。"""
    rows = doc_words()
    print("=" * 72)
    print("  画面の外の読み物。画面で言い換えた言葉が残っていないか")
    print("=" * 72)
    for rel, n, line, better in rows:
        print(f"    {rel}:{n}")
        print(f"      {line[:88]}")
        print(f"      → {better}")
    print(f"\n  {len(rows)} 件。**上限は無い。** 言い換えを説明している行も混ざるので、")
    print("  直すかどうかは読んで決める（`kotoba.py` 本体は画面の字だけを見る）")


def check_english_and_dashes(listing: bool) -> list:
    """① 英語しか言えないメッセージと、② ダッシュでつないだ一文を数える。"""
    bad = []
    eng_rs = english_only_rs()
    eng_js = english_only_js()
    dash = dashes()
    dash_rs = [d for d in dash if d[0].startswith("crates")]
    dash_js = [d for d in dash if d[0].startswith("gui")]
    print(f"\n  ① 英語しか言えないメッセージ   端末版 {len(eng_rs):3} 件"
          f"（上限 {ENGLISH_ONLY_CEILING}）  ウィンドウ版 {len(eng_js)} 件"
          f"（上限 {ENGLISH_ONLY_JS_CEILING}）")
    print("     端末版の既定は日本語です。失敗のメッセージほどここに多い")
    if eng_rs or eng_js:
        show(eng_rs + eng_js, listing)
    if len(eng_rs) > ENGLISH_ONLY_CEILING:
        bad.append(f"① 端末版が {len(eng_rs)} 件に増えました（上限 {ENGLISH_ONLY_CEILING}）")
    if len(eng_js) > ENGLISH_ONLY_JS_CEILING:
        bad.append(f"① ウィンドウ版が {len(eng_js)} 件に増えました（上限 {ENGLISH_ONLY_JS_CEILING}）")

    print(f"\n  ② ダッシュでつないだ一文   端末版 {len(dash_rs):3} 件"
          f"（上限 {DASH_CEILING_RS}）  ウィンドウ版 {len(dash_js)} 件"
          f"（上限 {DASH_CEILING_JS}）")
    print("     「〜です。〜できます」の2文に。doc の悪い例がそのまま生きています")
    if dash_rs or dash_js:
        show(dash_rs + dash_js, listing)
    if len(dash_rs) > DASH_CEILING_RS:
        bad.append(f"② 端末版が {len(dash_rs)} 件に増えました（上限 {DASH_CEILING_RS}）")
    if len(dash_js) > DASH_CEILING_JS:
        bad.append(f"② ウィンドウ版が {len(dash_js)} 件に増えました（上限 {DASH_CEILING_JS}）")
    return bad


def check_stiff_and_stock(listing: bool) -> list:
    """④ 硬い言い方と、③ 型どおりの言い回しを数える。"""
    bad = []
    stock = stock_phrases()
    stiff = stiff_words()
    print(f"\n  ④ 硬い言い方               {len(stiff)} 件（上限 {STIFF_CEILING}）")
    print("     日常語を、その人が声に出して言わない一字の漢語で書いている")
    if stiff:
        for path, line, lit, better in (stiff if listing else stiff[:20]):
            print(f"    {path}:{line}")
            print(f"      {lit[:70]}")
            print(f"      → {better}")
        if not listing and len(stiff) > 20:
            print(f"    …ほか {len(stiff) - 20} 件（--list で全部）")
    if len(stiff) > STIFF_CEILING:
        bad.append(f"④ 硬い言い方が {len(stiff)} 件に増えました（上限 {STIFF_CEILING}）")

    print(f"\n  ③ 型どおりの言い回し       {len(stock)} 件（上限 0。監視）")
    if stock:
        for path, line, lit, why in stock if listing else stock[:20]:
            print(f"    {path}:{line}")
            print(f"      {lit[:70]}")
            print(f"      → {why}")
        bad.append(f"③ 型どおりの言い回しが {len(stock)} 件入りました")
    else:
        print("     入っていません")
    return bad


def check_coined_and_prose_dashes(listing: bool) -> list:
    """⑤ 作った言い回しと、⑥ コメントと文書のダッシュを、ファイルの種類ごとに数える。"""
    bad = []
    coined = coined_words()
    by = {}
    for rel, *_ in coined:
        g = coined_group(rel)
        by[g] = by.get(g, 0) + 1
    print(f"\n  ⑤ 作った言い回し           " + "  ".join(
        f"{g} {by.get(g, 0)} 件（上限 {COINED_CEILING[g]}）" for g in ("rs", "py", "js", "doc")))
    print("     たとえの言葉・擬人化・経験談。画面の外も同じ言葉で書く")
    if coined:
        for rel, n, line, better in (coined if listing else coined[:20]):
            print(f"    {rel}:{n}")
            print(f"      {line[:80]}")
            print(f"      → {better}")
        if not listing and len(coined) > 20:
            print(f"    …ほか {len(coined) - 20} 件（--list で全部）")
    for g, top in COINED_CEILING.items():
        if by.get(g, 0) > top:
            bad.append(f"⑤ {g} が {by[g]} 件に増えました（上限 {top}）")

    prose = prose_dashes()
    pby = {}
    for rel, *_ in prose:
        g = coined_group(rel)
        pby[g] = pby.get(g, 0) + 1
    print("\n  ⑥ コメントと文書のダッシュ " + "  ".join(
        f"{g} {pby.get(g, 0)} 件（上限 {PROSE_DASH_CEILING[g]}）" for g in ("rs", "py", "js", "doc")))
    print("     画面の字と同じ規則。見出しの罫線も数え、出力される区切りは数えない")
    if prose and listing:
        for rel, n, line in prose:
            print(f"    {rel}:{n}")
            print(f"      {line[:80]}")
    for g, top in PROSE_DASH_CEILING.items():
        if pby.get(g, 0) > top:
            bad.append(f"⑥ {g} が {pby[g]} 件に増えました（上限 {top}）")
    return bad


def check_dates_and_politeness(listing: bool) -> list:
    """⑦ コメントの日付と、⑧ コメントの敬体を数える。"""
    bad = []
    cdates = comment_dates()
    print(f"\n  ⑦ コメントの日付           {len(cdates)} 件（上限 {DATE_CEILING}）")
    print("     経緯は git と記録ファイルで辿る。値の説明は数えない")
    if cdates and listing:
        for rel, n, line in cdates:
            print(f"    {rel}:{n}")
            print(f"      {line[:80]}")
    if len(cdates) > DATE_CEILING:
        bad.append(f"⑦ コメントの日付が {len(cdates)} 件に増えました（上限 {DATE_CEILING}）")

    polite = polite_comments()
    print(f"\n  ⑧ コメントの文体           敬体 {len(polite)} 件（上限 {POLITE_CEILING}）")
    print("     画面の文言は敬体、コメントは である調。引用の中は数えない")
    if polite and listing:
        for rel, n, line in polite:
            print(f"    {rel}:{n}")
            print(f"      {line[:80]}")
    if len(polite) > POLITE_CEILING:
        bad.append(f"⑧ コメントの敬体が {len(polite)} 件に増えました（上限 {POLITE_CEILING}）")
    return bad


def check_refusals_and_taigen(listing: bool) -> list:
    """⑨ エンジンが返す断り文と、⑩ コメントの体言止めを数える。"""
    bad = []
    core_bail, other_bail = engine_refusals()
    print(f"\n  ⑨ エンジンが返す断り文     cian-core {len(core_bail)} 件"
          f"（上限 {CORE_BAIL_CEILING}）  それ以外 {len(other_bail)} 件"
          f"（上限 {OTHER_BAIL_CEILING}）")
    print("     返事の error は状態行にそのまま出る。どの層でも日本語で書く")
    if other_bail:
        for rel, n, lit in other_bail:
            print(f"    {rel}:{n}")
            print(f"      {lit[:80]}")
    if listing:
        for rel, n, lit in core_bail:
            print(f"    （core）{rel}:{n}  {lit[:70]}")
    if len(core_bail) > CORE_BAIL_CEILING:
        bad.append(f"⑨ cian-core が {len(core_bail)} 件に増えました（上限 {CORE_BAIL_CEILING}）")
    if len(other_bail) > OTHER_BAIL_CEILING:
        bad.append(f"⑨ core 以外が {len(other_bail)} 件あります（上限 {OTHER_BAIL_CEILING}）")

    taigen = taigen_comments()
    print(f"\n  ⑩ コメントの体言止め       {len(taigen)} 件（上限 {TAIGEN_CEILING}）")
    print("     コメントは述語で終わる。測り方に癖があるので、増えないことを見る")
    if taigen and listing:
        for rel, n, said in taigen[:40]:
            print(f"    {rel}:{n}  {said}")
    if len(taigen) > TAIGEN_CEILING:
        bad.append(f"⑩ 体言止めが {len(taigen)} 件に増えました（上限 {TAIGEN_CEILING}）")
    return bad


def main() -> int:
    listing = "--list" in sys.argv
    if "--docs" in sys.argv:
        print_docs()
        return 0
    print("=" * 72)
    print("  画面に出る言葉。規則は theme.rs の tr() の doc コメント")
    print("=" * 72)
    bad = []
    for check in (check_english_and_dashes, check_stiff_and_stock, check_coined_and_prose_dashes,
                  check_dates_and_politeness, check_refusals_and_taigen):
        bad += check(listing)

    print()
    print("=" * 72)
    if bad:
        for b in bad:
            print(f"  ✗ {b}")
        print("=" * 72)
        return 1
    print("  上限の中です。触った箇所から少しずつ下げて、上限も一緒に下げること")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
