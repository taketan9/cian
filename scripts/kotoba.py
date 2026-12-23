#!/usr/bin/env python3
"""画面の文言・文書・コメントが言葉の決まりに従っているかを項目ごとに数え、上限を超えたら失敗にする。
`--list` は全件を表示する。`--docs` は、画面で使うのをやめた言葉が README などに残っている箇所を表示する。
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

# hook が別のフォルダから kotoba.py を読み込んでも、同じフォルダの guisrc.py を import できるようにする。
sys.path.insert(0, str(Path(__file__).resolve().parent))
import guisrc  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
TUI = ROOT / "crates" / "cian-tui" / "src"
# 設定画面の文言を書いたファイルである。`*_ja:` の行だけを読み、テストの文字列や Lua の見本は読まない。
LUA = ROOT / "crates" / "cian-lua" / "src"
LUA_FILES = ("settings_schema.rs", "settings_keymap.rs")
# エンジンのエラーの文は `say()` でそのまま画面に出るため、検査の対象にする。
# 読むのは `bail!`・`anyhow!`・`format!` の引数だけである。
SRV = ROOT / "crates" / "cian-server" / "src"

JA = re.compile(r"[぀-ヿ一-鿿]")
WORD = re.compile(r"[A-Za-z]{2,}")
JA = re.compile(r"[ぁ-んァ-ヶ一-龠]")
RS_LIT = re.compile(r'"((?:[^"\\\n]|\\.)*)"')
JA_FIELD = re.compile(
    r'\b(?:default|category|label|help|what|how)_ja\s*:\s*"((?:[^"\\\n]|\\.)*)"')
JS_LIT = re.compile(r"'((?:[^'\\\n]|\\.)*)'|\"((?:[^\"\\\n]|\\.)*)\"|`((?:[^`\\]|\\.)*)`")

# 上限である。直して数が減ったら上限も同じ数まで下げる。下げないと、減った分だけまた増やせるためである。
ENGLISH_ONLY_CEILING = 0  # 端末版の、英語しか無いメッセージ
# WAIVED に載せた `chmod {arg}` と `:key` の診断の行は数えない。
ENGLISH_ONLY_JS_CEILING = 0  # ウィンドウ版の、英語しか無いメッセージ
DASH_CEILING_RS = 0        # 端末版。`tr()` の英語と日本語を別々に数える
DASH_CEILING_JS = 0        # ウィンドウ版
# 硬い言い方の件数の上限である。
STIFF_CEILING = 0


def strip_line_comments(text: str) -> str:
    """行頭が `//` の行だけを空にする。行の途中の `//` まで消すと、文字列の `'http://'` が壊れるためである。"""
    return "\n".join("" if l.lstrip().startswith("//") else l for l in text.splitlines())


def balanced(text: str, i: int, oc: str, cc: str) -> int:
    """位置 `i` の開き括弧と対になる、閉じ括弧の位置を返す。文字列の中の括弧は数えない。"""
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


# 画面に出る文字列は、screen_strings だけで集める。項目ごとに別々に集めると、調べる範囲が項目によって変わるためである。
# 対象は `tr`・`entry`・`self.message`・`Popup::Notice`・`say` の引数である。
def unescape_dashes(text: str) -> str:
    """`\\u2014` のようなエスケープをダッシュの文字に戻す。ソースの字面のままでは、エスケープで書いたダッシュを検知できないためである。"""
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
    """入れ子の範囲は、外側だけを残す。`Some(tr(…))` の文字列を2回数えないためである。"""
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
            # `lines:` のすぐ次が `[` の場合だけ数える。離れた `[` から数えると、関係の無い行の文字列まで入る。
            rest = text[m.end():]
            lead = len(rest) - len(rest.lstrip())
            head = rest[lead:]
            offset = 4 if head.startswith("vec![") else 0
            if head[offset : offset + 1] == "[":
                start = m.end() + lead + offset
                spans.append((start, balanced(text, start, "[", "]")))
    return spans


# 項目① 英語しか無いメッセージ
MSG_START = re.compile(r"\.message\s*=\s*Some\s*\(|Popup::Notice\s*\{\s*lines\s*:")


def english_only_rs():
    """端末版のメッセージのうち、日本語も `tr(` も無く、英単語が2語以上ある文字列を挙げる。"""
    out = []
    for path in sorted(TUI.rglob("*.rs")):
        if path.name == "tests.rs" or path.parent.name == "tests":
            continue
        text = strip_line_comments(unescape_dashes(path.read_text(encoding="utf-8")))
        for start, end in _msg_spans(text):
            body = text[start : end + 1]
            # 日本語が1つでもあれば、言語で表示を分けている（`if ja {}` など）とみなす。
            if JA.search(body) or "tr(" in body:
                continue
            line = text[:start].count("\n") + 1
            for lit in sorted({x.group(1) for x in RS_LIT.finditer(body)}):
                if JA.search(lit) or "://" in lit or lit in WAIVED:
                    continue
                # 1語だけの文字列は、値（`left`・`custom`・`view`）で文ではないため数えない。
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
                # `${a} → ${b}` のように変数だけの文字列は文ではないため、変数を除いてから英単語を数える。
                bare = re.sub(r"\$\{[^}]*\}", "", lit)
                if len(WORD.findall(bare)) >= 2:
                    out.append((guisrc.rel(js), line, lit))
    return out


# 項目② ダッシュでつないだ一文
#
# 前後に空白のあるダッシュだけを数える。`read-only` の `-` や `→` は対象にしない。
DASH = re.compile(r"[ 　](?:──|—|―)[ 　]")

# ①と②で指摘しない文字列と、理由である。
WAIVED = {
    # コマンドの名前である。`each_report` が「chmod 755: 3 件」の形で表示する。
    # 訳すと、利用者が入力する名前と合わなくなる。
    "chmod {arg}",
    # `:key` の診断の行である。受け取ったキーの値を、開発者が調べるためにそのまま表示する。
    "key={:?} mods={:?} alt_screen={}",
    # 画面のタイトルである。ダッシュは2つの文ではなく、名前と状態を区切っている。
    " commit message — editing ",
    # キー一覧の、キーの列に表示する文字列である。
    "jj  /  ｊｊ  /  っｊ",
}


def dashes():
    """画面に出る文字列のうち、ダッシュで文をつないだものを返す。"""
    return [
        (path, line, lit)
        for path, line, lit in screen_strings()
        if DASH.search(lit)
        and lit not in WAIVED
        and len(lit.strip()) >= 8
        and not set(lit.strip()) <= set("─—― ")
    ]


# 項目④ 硬い言い方
# 日常語を一字の漢語で書く形を数える。辞書には、ふつうのアプリが別の言い方をするものだけを載せる。
STIFF = {
    "釦": "ボタン",
    "頁": "ページ",
    "卓": "テーブル",
    "匣": "箱",
    "燈": "明かり",
    "綱": "ロープ / 一覧",
    # 画面の一部を一字で呼ぶ語は硬いため、`枠` と書く（`F12` の説明が対象である）。
    "面をズーム": "枠をズーム",
    "面を広げる": "枠を広げる",
    "この面": "この枠",
    # ウィンドウ版の内部の呼び名の一字ではなく、画面ではふつうのアプリと同じく「ウィンドウ」と書く。
    "窓に合わせ": "ウィンドウに合わせ",
    "窓ぜんたい": "アプリ全体",
    "窓のもの": "ウィンドウ版のもの",
    "窓では": "ウィンドウ版では",
    "上の窓": "上のウィンドウ版",
    "窓と見た目": "ウィンドウと見た目",
    "窓の見た目": "ウィンドウの見た目",
    "窓版": "ウィンドウ版",
    # 利用者が声に出さない言い方である。直した先を鍵にして、元に戻ったら失敗させる。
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
    # 利用者が1つずつ名指しした直しである。`半角ブロック` は利用者が残すと決めたため、辞書に入れない。
    "打って絞": "フィルタ",
    # 「打つ」は散文の「コマンドを打つ」で利用者が使う語のため、辞書に入れない。
    "絞込": "フィルタ",        # 状態行と足元の短い表示が対象である。散文の「絞り込み」は数えない
    # 同じ機能の3つの呼び名を「シンクロ入力」に揃える。
    # parity.py は両前端の間の違いしか見ないため、両方にある呼び名は検知できない。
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
    # 利用者が名指しした語のうち画面に残っていた `名前が正しくありません` を、何が悪いのかを言う文に直す。
    # `無題` と本物のベルの音の話は、利用者が残すと決めたため辞書に入れない。
    "正しくありません": "何が悪いのかを言う（空なのか、使えない字が入っているのか）",
    "正しく設定": "設定のどこが足りないかを言う",
}


def doc_words(listing=False):
    """利用者向けの文書（README・CHECK・GUI.txt など）に、画面で使うのをやめた言葉が残っている行を挙げる。
    言い換えを説明する行も混ざるため、件数の上限は決めない。直すかどうかは、`--docs` の一覧を見て人が決める。"""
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


# 項目③ 型どおりの言い回し：書き手が声に出さない言い回しを数える。左が形、右が理由である。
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
    "してしまいます": None,  # 自然な日本語のため、辞書に入れない（下の註）
    "please note": "英語も同じ。cian は `ls` の声で話す",
    "successfully": "成功は既定",
    "in order to": "`to` で足りる",
    "utilize": "`use`",
}
# `してしまいます` は書き手の声であり型ではないため、辞書から外す。
# 辞書には、一目で機械が書いたと分かる形だけを載せる。
STOCK = {k: v for k, v in STOCK.items() if v is not None}


def stock_phrases():
    out = []
    for path, line, lit in screen_strings():
        low = lit.lower()
        for phrase, why in STOCK.items():
            if phrase in lit or phrase in low:
                out.append((path, line, lit, why))
    return out


# 項目⑤ 作った言い回し：言い換えの表は COINED だけに置く。2か所に置くと、片方が古くなっても検査が合格する。
# 対象は COINED_FILES の種類のファイルの全部の行で、画面・文書・コメント・ログを区別しない。左が探す形、右が言い換えである。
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

# 指摘しないファイルと理由である。
COINED_OK = {
    "docs/kotoba-rewrite.ja.md": "言い換えの記録である",
}

# kotoba.py 自身も検査の対象にし、使わない言葉を並べた DICT_SPANS の範囲だけを読み飛ばす。
# 範囲の始まりと終わりは行頭の文字列で探す。行の途中に同じ文字列があると、範囲がずれるためである。
DICT_SPANS = (
    ("COINED = {", "COINED_FILES = ("),
    ("STIFF = {", "def doc_words"),
    # ②と⑥の正規表現を書いた範囲である。探すダッシュの文字を含んでいる。
    ("DASH = re.compile", "WAIVED = {"),
    ("PROSE_JOIN = re.compile", "def prose_dashes"),
)


# 使わない言葉の一覧を文書に書く場合は、下の2つの目印の行で囲み、検査の対象から外す。
# 目印の文字列は RULE_FROM と RULE_TO の値だけに書く。コメントに書くと、コメントの行から対象外が始まるためである。
RULE_FROM = "規則の本文（この検査の対象外）"
RULE_TO = "規則の本文（ここまで）"


def without_rule_text(text: str) -> str:
    """目印で囲んだ範囲を空行に置き換える。行番号を変えないため、行は消さない。"""
    if RULE_FROM not in text:
        return text
    out, inside = [], False
    for line in text.splitlines():
        # 目印は行全体で見る。文の途中にある目印の文字列から対象外が始まると、後ろの行を検査しなくなる。
        bare = line.strip().strip("#").strip("<!->").strip()
        if bare == RULE_FROM:
            inside = True; out.append(""); continue
        if bare == RULE_TO:
            inside = False; out.append(""); continue
        out.append("" if inside else line)
    return "\n".join(out)


def without_dictionary(rel: str, text: str) -> str:
    """目印で囲んだ範囲を空行にする。kotoba.py では、DICT_SPANS の辞書と正規表現の範囲も空行にする。"""
    text = without_rule_text(text)
    if not rel.endswith("scripts/kotoba.py"):
        return text
    for begin, end in DICT_SPANS:
        a, b = text.find("\n" + begin), text.find("\n" + end)
        if a < 0 or b < 0 or b < a:
            raise SystemExit(
                f"kotoba.py の辞書の範囲（{begin}）を見つけられません。"
                "DICT_SPANS の文字列を、ソースの行頭の文字列に合わせてください")
        # 行番号を変えないよう、同じ数の空行に置き換える。
        text = text[:a] + "\n" * text.count("\n", a, b) + text[b:]
    return text

# 行に含まれていれば、⑤の対象から外す語である。端末のベルの説明と、利用者の言葉を引用した行（`語の引用`）を外す。
# COINED の語は入れない。入れると、同じ語を使った行がすべて対象外になる。
COINED_OK_LINE = ("ベル", "bell", "語の引用")

COINED_FILES = (".rs", ".py", ".js", ".md", ".txt", ".html", ".lua", ".yml", ".sh")
# 検査の対象のファイルの数の下限である。git の一覧を取りこぼした場合に、検査を失敗させる。
LEAST_TEXT_FILES = 270

# ファイルの種類ごとの、件数の上限である。
COINED_CEILING = {"rs": 0, "py": 0, "js": 0, "doc": 0, "other": 0}
# 辞書の語数の下限である。語を誤って消した場合に失敗させるため、語を足したらこの数も上げる。
LEAST_COINED_WORDS = 53


def tracked_text_files() -> list[str]:
    """検査の対象になるファイルを返す。

    `git add` する前の新しいファイルも含める。`git ls-files` は、初期設定では追跡中のファイルだけを返す。
    """
    args = ["git", "ls-files", "--cached", "--others", "--exclude-standard"]
    out = subprocess.run(args, cwd=ROOT, capture_output=True, text=True)
    if out.returncode != 0:
        raise SystemExit(f"git ls-files が失敗し、検査の対象を読み取れません: {out.stderr.strip()}")
    seen = dict.fromkeys(f for f in out.stdout.split() if f.endswith(COINED_FILES))
    if len(seen) < LEAST_TEXT_FILES:
        raise SystemExit(f"検査の対象のファイルが {len(seen)} 個しかありません（下限 {LEAST_TEXT_FILES}）。"
                         "tracked_text_files() の読み取り方を確認してください")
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
    """対象のファイルの全部の行から、COINED の言い回しを集める。1行に2語あれば2件と数える。"""
    if len(COINED) < LEAST_COINED_WORDS:
        raise SystemExit(
            f"⑤ の辞書 COINED が {len(COINED)} 語しかありません（下限 {LEAST_COINED_WORDS} 語）。"
            "語を意図して減らした場合は、LEAST_COINED_WORDS も下げてください")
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


# 項目⑥ コメントと文書のダッシュ：文をつなぐダッシュと、コメントの見出しに使う長い罫線を数える。
# cian が出力する区切りの線（コードの中の文字列）は数えない。
PROSE_JOIN = re.compile(r"(?<![──])[──]{2}(?![──])")
PROSE_DECO = re.compile(r"[──]{7,}")
PROSE_COMMENT = re.compile(r"^\s*(?://+!?|///|#|--|\*|/\*|<!--)")
PROSE_DATA = re.compile(r'(?:format!\(|== )"[^"]*[──]{2}|"\s*[──]{2}')
# 文ではないため数えない形と、理由である。
PROSE_OK = (
    "──▶",            # mermaid の矢印
    "──label",         # 同じ矢印の書式の説明
    "~ ──",            # 記録ファイルの、検査の欄の正規表現
    "command line in vim style",  # キー一覧の中の罫線
    "identical lines",  # 差分で省いた行の印
    "で文をつながない",  # 規則を説明する行（使わない文字を示すために書いている）
)

# 上限は全部 0 である。文ではない形は PROSE_OK に理由を書いて外す。
PROSE_DASH_CEILING = {"rs": 0, "py": 0, "js": 0, "doc": 0, "other": 0}


def prose_dashes():
    """ダッシュで文をつないだ箇所を、コメントと文書から集める。"""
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


# 項目⑦ コメントの日付：経緯と日付はコメントに書かない。履歴は git と `gui/REQUESTS.ja.md` で辿るためである。
# タイムスタンプの定数や SVN のログの見本のように、日付そのものが仕様の値は残す。
DATE_IN_SRC = re.compile(r"20\d\d-\d\d-\d\d")
DATE_SRC_FILES = (".rs", ".py", ".js")
# 日付が値そのものである行で、UTC と JST の差を説明する定数・SVN のログの書式・Azure OpenAI の `api_version` である。
DATE_OK_LINE = re.compile(r"2021-01-01|\+0900|api_version")
# コメントの行だけを見る。コードの中の日付は、テストの期待値や設定の初期値のためである。
DATE_COMMENT = re.compile(r"^\s*(?:///?!?|#|\*|/\*)")

# 上限は 0 である。残っている日付は値の説明だけで、理由は DATE_OK_LINE の上に書いてある。
DATE_CEILING = 0


def comment_dates():
    """コメントに書かれた日付を集める。DATE_OK_LINE に一致する行は、値の説明のため数えない。"""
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


# 項目⑧ コメントの文体：コメントは である調 で書き、画面の文言は敬体で書く。
# かぎ括弧や引用符の中は、画面の文言の引用のため数えない。
POLITE = re.compile(r"(ました|ませんでした|ます|ません|です|でした|ください)(?=[。、）\]（\(」・]|が[、。]|ので|から|$|\*\*)")
POLITE_QUOTED = re.compile(r"「[^」]*」|『[^』]*』|`[^`]*`|\"[^\"]*\"|'[^']*'")
POLITE_COMMENT = re.compile(r"^\s*(?:///?!?|#|\*|/\*)")

# 上限は 0 である。Rust の生文字列（`r#"…"#`）の中は自動生成する文書の下書きで、敬体で書くため数えない。
POLITE_CEILING = 0


def polite_comments():
    """コメントと docstring に書かれた敬体を集める。引用の中は数えない。"""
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
            # Rust の生文字列（`r#"…"#`）の中は、自動生成する文書の文で、敬体で書くため数えない。
            # 行頭が `*` の行は、除かないとコメントの続きとして数えてしまう。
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


# 項目⑨ `bail!` と `anyhow!` のエラーの文：前端が状態行にそのまま表示するため、どのクレートでも日本語で書く。
# ①は `tr()` と `self.message` だけを調べるため、`bail!` の文は⑨で数える。
ENG_BAIL = re.compile(r'\b(?:anyhow::)?(?:bail!|anyhow!)\s*\(\s*"((?:[^"\\]|\\.)*)"')
ENG_WORDS = re.compile(r"[A-Za-z]{3,}\s+[A-Za-z]{2,}")

CORE_BAIL_CEILING = 0
OTHER_BAIL_CEILING = 0


def engine_refusals():
    """`bail!` と `anyhow!` の文のうち、英語しか無いものを、cian-core とほかのクレートに分けて返す。試験の中は調べない。"""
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


# 項目⑩ コメントの体言止め：行ではなくブロックで見る。続いたコメントの行をつなぎ、「。」で分けて文末を調べる。
# 英語の文なども誤って数えるため、0件を目標にせず、上限を超えないことだけを確かめる。
TAIGEN_MARK = re.compile(r"^(\s*)(///?!?|#|\*)\s?(.*)$")
TAIGEN_CODE = re.compile(r"`[^`]*`")
TAIGEN_PRED = re.compile(r"(?:る|た|い|う|く|ぐ|す|ず|つ|ぬ|ぶ|む|ない|だ|ます|ません"
                         r"|です|でした|こと|ため|から|ので|か|ね|よ|？|\?)$")

# 上限は 0 まで下げない。表の見出しやデータの行に添える短い説明は、名詞で終わる方が読みやすいためである。
TAIGEN_CEILING = 123


def taigen_comments():
    """述語で終わらないコメントの文を集める。"""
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
            # データの行のすぐ上に書く説明は、名詞で終わってよい。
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
                # 文末の括弧は、中身ごと除いて判定する。残すと「〜ことがある（理由）」が体言止めに見えるためである。
                said = re.sub(r"[（(][^（()）]*[)）]\s*$", "", said).strip()
                # 括弧を除いて 14 字より短くなった文も、上の判定と同じく数えない。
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
    """--docs の一覧（画面で使うのをやめた言葉が残っている、利用者向けの文書の行）を表示する。"""
    rows = doc_words()
    print("=" * 72)
    print("  画面で使うのをやめた言葉が、利用者向けの文書に残っている行")
    print("=" * 72)
    for rel, n, line, better in rows:
        print(f"    {rel}:{n}")
        print(f"      {line[:88]}")
        print(f"      → {better}")
    print(f"\n  {len(rows)} 件あります。言い換えを説明する行も混ざるため、上限は決めていません。")
    print("  行を読んで、直すかどうかを決めてください")


def check_english_and_dashes(listing: bool) -> list:
    """① 英語しか無いメッセージと、② ダッシュでつないだ文を数える。"""
    bad = []
    eng_rs = english_only_rs()
    eng_js = english_only_js()
    dash = dashes()
    dash_rs = [d for d in dash if d[0].startswith("crates")]
    dash_js = [d for d in dash if d[0].startswith("gui")]
    print(f"\n  ① 英語しか無いメッセージ   端末版 {len(eng_rs)} 件"
          f"（上限 {ENGLISH_ONLY_CEILING}）  ウィンドウ版 {len(eng_js)} 件"
          f"（上限 {ENGLISH_ONLY_JS_CEILING}）")
    print("     `tr()` で、日本語と英語の両方を書いてください")
    if eng_rs or eng_js:
        show(eng_rs + eng_js, listing)
    if len(eng_rs) > ENGLISH_ONLY_CEILING:
        bad.append(f"① 端末版が {len(eng_rs)} 件に増えました（上限 {ENGLISH_ONLY_CEILING}）")
    if len(eng_js) > ENGLISH_ONLY_JS_CEILING:
        bad.append(f"① ウィンドウ版が {len(eng_js)} 件に増えました（上限 {ENGLISH_ONLY_JS_CEILING}）")

    print(f"\n  ② ダッシュでつないだ文     端末版 {len(dash_rs)} 件"
          f"（上限 {DASH_CEILING_RS}）  ウィンドウ版 {len(dash_js)} 件"
          f"（上限 {DASH_CEILING_JS}）")
    print("     ダッシュを使わず、2つの文に分けてください")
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
    print("     辞書 STIFF の語です。`→` の右の言葉に直してください")
    if stiff:
        for path, line, lit, better in (stiff if listing else stiff[:20]):
            print(f"    {path}:{line}")
            print(f"      {lit[:70]}")
            print(f"      → {better}")
        if not listing and len(stiff) > 20:
            print(f"    …ほか {len(stiff) - 20} 件（--list で全部）")
    if len(stiff) > STIFF_CEILING:
        bad.append(f"④ 硬い言い方が {len(stiff)} 件に増えました（上限 {STIFF_CEILING}）")

    print(f"\n  ③ 型どおりの言い回し       {len(stock)} 件（上限 0）")
    if stock:
        for path, line, lit, why in stock if listing else stock[:20]:
            print(f"    {path}:{line}")
            print(f"      {lit[:70]}")
            print(f"      → {why}")
        bad.append(f"③ 型どおりの言い回しが {len(stock)} 件あります（上限 0）")
    else:
        print("     辞書 STOCK の言い回しはありません")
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
        f"{g} {by.get(g, 0)} 件（上限 {COINED_CEILING[g]}）" for g in ("rs", "py", "js", "doc", "other")))
    print("     辞書 COINED の語（たとえ・擬人化・経験談）です。`→` の右の言葉に直してください")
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
        f"{g} {pby.get(g, 0)} 件（上限 {PROSE_DASH_CEILING[g]}）" for g in ("rs", "py", "js", "doc", "other")))
    print("     文を分けるか、「〜ため」「つまり」で関係を書いてください。見出しの長い罫線も数えます")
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
    print("     経緯と日付は、コメントではなく CHANGELOG.md か gui/REQUESTS.ja.md に書いてください")
    if cdates and listing:
        for rel, n, line in cdates:
            print(f"    {rel}:{n}")
            print(f"      {line[:80]}")
    if len(cdates) > DATE_CEILING:
        bad.append(f"⑦ コメントの日付が {len(cdates)} 件に増えました（上限 {DATE_CEILING}）")

    polite = polite_comments()
    print(f"\n  ⑧ コメントの文体           敬体 {len(polite)} 件（上限 {POLITE_CEILING}）")
    print("     コメントは である調 で書いてください。引用の中は数えません")
    if polite and listing:
        for rel, n, line in polite:
            print(f"    {rel}:{n}")
            print(f"      {line[:80]}")
    if len(polite) > POLITE_CEILING:
        bad.append(f"⑧ コメントの敬体が {len(polite)} 件に増えました（上限 {POLITE_CEILING}）")
    return bad


def check_refusals_and_taigen(listing: bool) -> list:
    """⑨ `bail!` と `anyhow!` の英語の文と、⑩ コメントの体言止めを数える。"""
    bad = []
    core_bail, other_bail = engine_refusals()
    print(f"\n  ⑨ 英語のエラーの文         cian-core {len(core_bail)} 件"
          f"（上限 {CORE_BAIL_CEILING}）  それ以外 {len(other_bail)} 件"
          f"（上限 {OTHER_BAIL_CEILING}）")
    print("     `bail!` と `anyhow!` の文は状態行にそのまま出ます。日本語で書いてください")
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
    print("     コメントの文は述語で終えてください。誤って数える文もあるため、上限を超えた場合だけ失敗にします")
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
    print("  画面の文言・文書・コメントが、言葉の決まりに従っているか")
    print("  決まりは CLAUDE.md の「言葉の決まり」と、theme.rs の tr() の doc コメントにあります")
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
        print("  --list を付けると、該当する行を全部表示します")
        print("=" * 72)
        return 1
    print("  すべての項目が上限を超えていません。件数を減らした場合は、上限も同じ数まで下げてください")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
