"""コンパイラが検知しない未使用のコード・重複・名前の不統一・JS の誤りを、毎回同じ基準で候補として出し、件数が上限を超えたら失敗にする。
使い方は `python3 scripts/audit.py [dead|reach|dup|naming|js]` である。名前を指定しない場合は全部を実行する。"""
from __future__ import annotations

import collections
import difflib
import glob
import os
import re
import sys

import guisrc

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# 項目ごとの候補の件数の上限である。候補を減らしたら、上限も同じ数まで下げる。
CEILING = {'dead': 0, 'menu': 0, 'command': 3, 'dup': 1, 'naming': 2, 'js': 12}
# 読み取れた件数の下限である。書き方や置き場が変わって取りこぼした場合に、検査を失敗させる。
LEAST_MENU_ITEMS = 105
LEAST_ARMS = 115


def _members() -> list:
    """ワークスペースのクレートを、Cargo.toml の members から全部返す。
    手書きの一覧にすると、クレートを足した際に新しいクレートが検査から外れるためである。"""
    with open(os.path.join(ROOT, 'Cargo.toml'), encoding='utf-8') as fh:
        src = fh.read()
    block = re.search(r'members\s*=\s*\[(.*?)\]', src, re.S)
    names = re.findall(r'"crates/([^"]+)"', block.group(1) if block else '')
    if len(names) < 5:
        raise SystemExit('audit: Cargo.toml から members を読めませんでした')
    return sorted(names)


CRATES = _members()
#: 本体のソースである。試験（tests.rs と tests/）は TESTS に分け、指摘の対象にしない。
SRC = sorted(p for c in CRATES
             for p in glob.glob(os.path.join(ROOT, 'crates', c, 'src', '**', '*.rs'),
                                recursive=True)
             if os.path.basename(p) != 'tests.rs'
             and os.path.basename(os.path.dirname(p)) != 'tests')
TESTS = sorted(glob.glob(os.path.join(ROOT, 'crates', '*', 'src', 'tests.rs'))
               + glob.glob(os.path.join(ROOT, 'crates', '*', 'src', 'tests', '*.rs'))
               + glob.glob(os.path.join(ROOT, 'crates', '*', 'tests', '*.rs')))


def _read(p: str) -> str:
    with open(p, encoding='utf-8') as f:
        return f.read()


def _rel(p: str) -> str:
    return os.path.relpath(p, ROOT)


def _strip(src: str) -> str:
    """名前を数える前に、コメントと文字列を落とす。文字リテラルを先に落とす。
    先に落とさないと `'"'` の引用符が次の引用符と対になり、間のコードごと消えるためである。"""
    src = re.sub(r"'(?:[^'\\]|\\.)'", "'.'", src)
    src = re.sub(r'//[^\n]*', '', src)
    src = re.sub(r'/\*[\s\S]*?\*/', '', src)
    return re.sub(r'"(?:[^"\\\n]|\\.)*"', '""', src)


def _body(src: str, at: int) -> str:
    """`at` から始まる項目の本体を、波括弧の対応で取り出す。"""
    i = src.find('{', at)
    if i < 0:
        return ''
    depth, j = 0, i
    while j < len(src):
        if src[j] == '{':
            depth += 1
        elif src[j] == '}':
            depth -= 1
            if depth == 0:
                return src[i:j + 1]
        j += 1
    return src[i:]


FN = re.compile(r'^[ \t]*(?:pub(?:\([^)]*\))? )?(?:const |async |unsafe )*fn '
                r'([a-z_][a-z0-9_]*)', re.M)


def _functions(src: str):
    """(名前, 行, 本体) を返す。"""
    for m in FN.finditer(src):
        yield m.group(1), src[:m.start()].count('\n') + 1, _body(src, m.end())


# ① 使われていないコード
def dead() -> int:
    print('=' * 72)
    print('① 使われていないコード（コンパイラが警告しないもの）')
    print('=' * 72)
    found = 0
    all_src = {p: _read(p) for p in SRC}
    all_test = ''.join(_read(p) for p in TESTS)
    stripped = {p: _strip(s) for p, s in all_src.items()}
    everything = '\n'.join(stripped.values()) + '\n' + _strip(all_test)

    # (a) どこからも使われていない `pub` を探す。コンパイラの dead_code は pub を警告しないため、
    #     使われていない公開 API は (a) でしか見つからない。
    print('  ■ ワークスペースのどこからも使われていない pub')
    pub = re.compile(r'^[ \t]*pub (?:const |async |unsafe )*'
                     r'(fn|struct|enum|trait|const|type) ([A-Za-z_][A-Za-z0-9_]*)', re.M)
    for p, src in all_src.items():
        # バイナリのクレートの pub は、ほかのクレートから呼ばれないため数えない。
        if '/cian-bin/' in p or '/cian-gui/' in p:
            continue
        for m in pub.finditer(src):
            kind, name = m.group(1), m.group(2)
            if name.startswith('_') or name == 'main':
                continue
            # 名前の前のドットを除外しない。Rust のメソッド呼び出しは `p.target_paths()` の形のためである。
            uses = len(re.findall(r'(?<![\w])' + re.escape(name) + r'(?![\w])',
                                  everything))
            if uses <= 1:
                line = src[:m.start()].count('\n') + 1
                print(f'    ★ {_rel(p)}:{line} pub {kind} {name}')
                found += 1

    # (b) `#[allow(dead_code)]` で警告を止めた箇所を探す。残す場合は、理由を DEAD_OK に書く。
    print('  ■ #[allow(dead_code)]（残す場合は、理由を DEAD_OK に書く）')
    for p, src in all_src.items():
        for m in re.finditer(r'#\[allow\([^)]*dead_code[^)]*\)\]', src):
            line = src[:m.start()].count('\n') + 1
            nxt = src[m.end():m.end() + 120].strip().splitlines()
            what = nxt[0][:60] if nxt else ''
            if any(k in what for k in DEAD_OK):
                continue
            print(f'    ★ {_rel(p)}:{line} → {what}')
            found += 1

    print(f'  → {found} 件' if found else '  なし')
    return found


#: メニューの項目の並びを作る関数である。項目を実行する分岐は数えず、並びに入れる箇所だけを読む。
MENU_BUILDERS = ('open_viewer_menu', 'open_context_menu', 'submenu_children', 'context_submenu')


def _tui(name: str) -> str:
    return _read(os.path.join(ROOT, 'crates', 'cian-tui', 'src', name))


def menu() -> int:
    """どのメニューにも入っていない項目を探す。実行する処理が残っていても、利用者が選べないためである。"""
    print('  ■ メニューに無い項目')
    src = _strip(_tui('menu_item.rs'))
    at = src.find('enum MenuItem')
    items = re.findall(r'^\s*([A-Z][A-Za-z0-9]*)[,({]', _body(src, at), re.M) if at >= 0 else []
    if len(items) < LEAST_MENU_ITEMS:
        raise SystemExit(f'audit: menu_item.rs から項目を {len(items)} 個しか読めません（下限 {LEAST_MENU_ITEMS}）')
    built = _strip(_tui('menu.rs'))
    placed = set()
    for fn in MENU_BUILDERS:
        at = built.find(f'fn {fn}(')
        if at < 0:
            raise SystemExit(f'audit: menu.rs に関数 {fn} がありません。MENU_BUILDERS を直してください')
        # `MenuItem::GitMenu => …` のような match の分岐は、並びに入れる箇所ではないため除く。
        placed |= set(re.findall(r'MenuItem::(\w+)\b(?!\s*(?:=>|\|))', _body(built, at)))
    lost = [name for name in items if name not in placed]
    for name in lost:
        print(f'    ★ MenuItem::{name}（どのメニューにも入っていない）')
    print(f'  → {len(lost)} 件' if lost else f'  なし（{len(items)} 項目を調べた）')
    return len(lost)


def command() -> int:
    """どの名前も文書に載っていないコマンドを、match の分岐ごとに探す。
    別名（`:cp | :copy` の `:copy`）は文書に載らなくてよいため、名前が1つでも載っていれば数えない。"""
    print('  ■ 文書に無いコマンド')
    found = 0
    pal = set(re.findall(r'^\s*\("([a-z][a-z0-9]*)",', _tui('palette.rs'), re.M))
    manual = _tui('manual.rs')
    readme = _read(os.path.join(ROOT, 'README.md')) + _read(
        os.path.join(ROOT, 'README.ja.md'))
    arms = _arms()
    if len(arms) < LEAST_ARMS:
        raise SystemExit(f'audit: コマンドを {len(arms)} 個しか読めません（下限 {LEAST_ARMS}）')
    for arm in arms:
        if any(v in pal or f':{v}' in readme
               or re.search(r'[:`]' + re.escape(v) + r'\b', manual) for v in arm):
            continue
        print(f'    ★ :{" / :".join(sorted(arm))}（どの名前も文書に載っていない）')
        found += 1

    print(f'  → {found} 件' if found else '  なし')
    return found


def _arms() -> list[set[str]]:
    """`:` コマンドを、一番外側の match の分岐ごとに返す。同じ分岐の名前は互いの別名である。
    最小の字下げの分岐だけを読み、`:editstyle vim|notepad` のような引数の分岐を数えない。"""
    out: list[set[str]] = []
    arm = re.compile(r'^([ \t]*)((?:"[a-z][a-z0-9.]*"(?: \| )?)+) =>', re.M)
    tui = os.path.join(ROOT, 'crates', 'cian-tui', 'src')
    viewer = os.path.join(tui, 'viewer')
    # ビューアはファイルを分けてあるので、フォルダの中を1つの文書として読む。
    sources = [_read(os.path.join(tui, 'commands.rs')),
               ''.join(_read(os.path.join(viewer, f)) for f in sorted(os.listdir(viewer)))]
    for src in sources:
        hits = [(len(m.group(1)), m.group(2)) for m in arm.finditer(src)]
        if not hits:
            continue
        top = min(i for i, _ in hits)
        out += [set(re.findall(r'"([a-z][a-z0-9.]*)"', names))
                for i, names in hits if i == top]
    return out


def _verbs() -> set[str]:
    """`:` コマンドの名前を全部返す。"""
    return {v for arm in _arms() for v in arm}


#: 似ているが、分けたままでよい関数の組と、まとめない理由である。
DUP_OK = {
    # 戻ると進むの組である。1つにまとめると、メソッド・矢印・メッセージの3か所に `if back` が入り、
    # 読む人が毎回どちらの方向かを追うことになる。
    ('pane_go_back', 'pane_go_forward'),
    # 共通の処理は `json_array` にある。残りは別々の構造体を組み立てる部分で、
    # 1つの型にまとめると、移動先と理由のどちらかの欄が常に空になるためである。
    ('parse_junk_reply', 'parse_structure_reply'),
}


#: 4回以上出てもよい行と理由である。
# 同じ言い回しを同じ意味で使っているだけの行は、まとめると読めなくなる。
LINE_OK = {
    # 画面に出る文言である。関数にまとめると、何と表示されるかがその場で読めなくなる。
    # 文言はコードより頻繁に直すため、直す人が探す場所に置く。
    'self.message = Some(tr(',
    # 別々のポップアップが、同じキーに同じ動作を割り当てている行である。
    # 1つのハンドラにまとめるには、中身の違うリストを1つの型にする必要がある。
    "KeyCode::Char('k') | KeyCode::Up",
    'let base = if sel {',
    # 転送ごとに違うクロージャを渡す構造体である。共通なのは型の名前だけである。
    'cian_scp::Ctl {',
    # エラーに文脈を付ける定型である。付け忘れた箇所は「No such file」とだけ表示するためである。
    '.with_context(|| format!(',
    # 選択範囲の矩形を作る行である。オペレータごとに anchor が違う。
    'cian_core::textops::Block::between(',
    # 4つの操作が、SFTP を開くために同じ文を書いている。
    'open_sftp(&handle)',
    # パスから表示名を取る定型である。
    'path.file_name().map(|s| s.to_string_lossy()',
    # レビューの行のチェックボックスの色を決める行である。4つのレビューの見た目が同じである。
    'let box_c = if it.selected {',
    # リモートペインの現在のパスを取る行である。左右のペインの前後で読むため、4回出る。
    '.remote_view().map(|(_, p)|',
}


#: `#[allow(dead_code)]` を残してよい行と、残す理由である。
DEAD_OK = {
    # Lua ランタイムを app の生存期間だけ保持する欄で、読まずに持つことが役目である。
    # 欄を消すと、Lua ランタイムと一緒に ext_open のハンドルも解放されるためである。
    '_lua: Option<Lua>',
}


# ② 重複・冗長
def dup() -> int:
    print()
    print('=' * 72)
    print('② 重複（中身が似ている関数 / 同じ行の繰り返し）')
    print('=' * 72)
    found = 0
    for p in SRC:
        src = _read(p)
        # テストは互いに似ているため、列0の `#[cfg(test)]` から後を落とす。字下げした
        # `#[cfg(test)]` で切ると、テスト専用ヘルパの位置から後の本体まで検査から外れる。

        m = re.search(r'^#\[cfg\(test\)\]', src, re.M)
        if m:
            src = src[:m.start()]
        funcs = {}
        for name, line, body in _functions(src):
            # テスト専用のヘルパは、本体の関数に似せて作るため比べない。
            head = src.splitlines()[max(0, line - 3):line - 1]
            if any('#[cfg(test)]' in h for h in head):
                continue
            norm = re.sub(r'//[^\n]*', '', body)
            norm = re.sub(r'\s+', ' ', norm).strip()
            if len(norm) > 300:
                funcs[name] = (norm, line, body.count('\n') + 1)
        names = sorted(funcs)
        for i, a in enumerate(names):
            for b in names[i + 1:]:
                # 入れ子の関数は、外側の関数の本体に含まれるため比べない。
                if (funcs[a][1] <= funcs[b][1] <= funcs[a][1] + funcs[a][2]
                        or funcs[b][1] <= funcs[a][1] <= funcs[b][1] + funcs[b][2]):
                    continue
                s = difflib.SequenceMatcher(None, funcs[a][0], funcs[b][0])
                if s.quick_ratio() < 0.80:
                    continue
                r = s.ratio()
                if r >= 0.80 and (a, b) not in DUP_OK and (b, a) not in DUP_OK:
                    print(f'  ★ {r:.2f} {_rel(p)}: {a}:{funcs[a][1]} ↔ {b}:{funcs[b][1]}')
                    found += 1

    # 同じ行が4回以上出てくる箇所を探す。
    c = collections.Counter(
        l.strip() for p in SRC for l in _read(p).splitlines()
        if len(l.strip()) > 70 and not l.strip().startswith(('//', '///', '*')))
    # 上位10件だけを表示し、省いた種類の数も表示して総数を数える。
    # 省いた数が無いと、読む人は表示した分がすべてだと受け取るためである。
    over = [(n, l) for l, n in c.items()
            if n >= 4 and not any(k in l for k in LINE_OK)]
    over.sort(reverse=True)
    for n, line in over[:10]:
        print(f'  ★ 同じ行が {n} 回  {line[:78]}')
    if len(over) > 10:
        print(f'    …ほか {len(over) - 10} 種類')
    found += len(over)
    print(f'  → {found} 件' if found else '  なし')
    return found


# ③ 名前の不統一を探す。同じものを2つの名前で呼ぶと、読む人が別のものだと受け取るためである。
TERM_FAMILIES = {
    'ペイン':     ['ペイン', '枠'],
    'フォルダ':   ['フォルダー', 'フォルダ', 'ディレクトリ', 'ノートブック'],
    'マーク':     ['マーク', '選択'],
    'ビューア':   ['ビューア', 'エディタ', 'パネル'],
    'シェル':     ['シェル', '端末', 'ターミナル'],
    '書庫':       ['書庫', 'アーカイブ'],
    '取り消し':   ['取り消し', '元に戻す', 'アンドゥ'],
    '一覧':       ['一覧', 'リスト'],
    '設定':       ['設定', 'コンフィグ'],
    # 同じ画面の見出しとボタンで、保存場所を別の語で呼ぶ揺れを検知する組である。
    '保存場所':   ['保存場所', '置き場所', '保存先'],
    'タイトル':   ['タイトル', '題名'],
    '貼り付け':   ['貼り付け', '貼付'],
    '削除':       ['削除', '消去'],
    '作る':       ['新しい', '新規', '作成', '作る'],
}

#: 意図して使い分けている語と、使い分ける理由である。
TERM_OK = {
    # 粒度が違う。「枠」は画面上の四角（ビューアやポップアップの枠）で、
    # 「ペイン」はファイル一覧を持つ左右の単位である。
    'ペイン': {'ペイン', '枠'},
    # 「マーク」は Space で付ける印（操作の対象）、「選択」はビューアの範囲選択とメニューの行の選択である。
    # 1つの語に揃えると、何が操作の対象かが分からなくなる。
    'マーク': {'マーク', '選択'},
    # 指すものが違う。ビューアは読む状態、エディタは書く状態（同じ枠の2つの状態）で、
    # パネルは、ペインの場所に収めて表示している状態を指す。
    'ビューア': {'ビューア', 'エディタ', 'パネル'},
    # 「シェル」は cian の中のシェルパネル、「端末」は cian を起動しているターミナルのアプリである。
    # 混ぜると、IME やキーの説明がどちらの話か読めなくなる。
    'シェル': {'シェル', '端末', 'ターミナル'},
    # 画面に出る「リスト」は :renamelist の名前の一覧で、ファイルの一覧のことではない。
    '一覧': {'一覧', 'リスト'},
    # ファイラは「ディレクトリ」、cian モードは「フォルダ」と書き分けている。
    # `フォルダー` と `ノートブック` は使わない表記のため、1つでも出たら指摘する。
    'フォルダ': {'フォルダ', 'ディレクトリ'},
    # 「元に戻す」は undo のボタンの名前（macOS と Windows の両方の呼び方）で、「取り消し」は中止の報告である。
    # 混ぜると、報告の文がボタンに見える。
    '取り消し': {'取り消し', '元に戻す'},
    # ファイラは `新規タブ`、cian モードは `新しいノート` と書く。
    # `作成` と `作る` は、利用者が指定した組である。
    '作る': {'新しい', '新規', '作成', '作る'},
}

#: コマンド名は単数形にする。PLURAL_OK には、複数形のまま残す名前と理由を書く。
PLURAL_OK = {
    # init.lua が `view = "details"` と書き、エクスプローラも同じ名前で呼ぶため、複数形を正名とする。
    'details', 'icons',
    # vim にある同じ名前のコマンドに合わせる。
    'oldfiles', 'files',
    # 複数形で1つの名詞として使う語である。
    'toggles', 'keys', 'vimkeys', 'colors', 'always',
    # 置き場所が自分専用と共用の2つある。単数の `:note` は1つのノートを指すように読め、`:newnote` と紛らわしい。
    'notes',
    # 語尾の s は複数形ではない。unix のコマンド名と "save as" などである。
    'ls', 'saveas', 'less', 'ps', 'gitstatus', 'status',
    # ウィンドウ版の名前で、両前端の綴りを揃える `names.py` の規則を単数形の規則より優先する。
    # `prefs` は `settings` の別名、`revealos` は「reveal + OS」で複数形ではない。
    'settings', 'prefs', 'revealos',
}


def _ui_text() -> str:
    """Rust の文字列とウィンドウ版の `tr()` の日本語から、画面に出る文言だけを取り出す。
    コメントと変数名まで数えると、画面に出ない語を指摘することになるためである。"""
    out = []
    for p in SRC:
        src = _read(p)
        src = re.sub(r'^\s*//[^\n]*', '', src, flags=re.M)
        out += [m.group(1) for m in re.finditer(r'"((?:[^"\\\n]|\\.)*)"', src)]

    # ウィンドウ版は `tr(英語, 日本語)` の日本語だけを読む。TERM_FAMILIES の語はすべて日本語である。
    src = guisrc.renderer_text()
    q = r"'(?:[^'\\]|\\.)*'|\"(?:[^\"\\]|\\.)*\"|`(?:[^`\\]|\\.)*`"
    for m in re.finditer(rf'tr\(\s*(?:{q})\s*,\s*({q})', src):
        out.append(m.group(1)[1:-1])

    # 3つの前端すべてからは読まない。スマートフォン用の Swift のソースは別のリポジトリ（amber）にある。
    # 存在しないフォルダを飛ばす処理を足すと、対象を取りこぼしても気づけない。

    return '\n'.join(x for x in out if re.search(r'[ぁ-んァ-ヶ一-龯]', x))


def naming() -> int:
    print()
    print('=' * 72)
    print('③ 名前・用語の不統一')
    print('=' * 72)
    found = 0
    ui = _ui_text()

    print('  ■ 画面に出る用語（同じものを別の言葉で呼んでいないか）')
    for label, words in TERM_FAMILIES.items():
        hit = {w: len(re.findall(re.escape(w), ui)) for w in words}
        hit = {w: n for w, n in hit.items() if n}
        ok = TERM_OK.get(label, set())
        if len(hit) > 1 and set(hit) - ok:
            print(f'    ★ {label}: ' + ' / '.join(f'{w} {n}回' for w, n in hit.items()))
            found += 1

    print('  ■ コマンド名（単数形にする。複数形を残す場合は、理由を PLURAL_OK に書く）')
    for v in sorted(_verbs()):
        if v in PLURAL_OK or not v.endswith('s') or v.endswith('ss'):
            continue
        if v[:-1] in _verbs():
            print(f'    ★ :{v} と :{v[:-1]} が両方ある')
        else:
            print(f'    ★ :{v} は複数形')
        found += 1

    # メニューにあってコマンドが無い機能は調べない。`MenuItem::Copy` が `clip_targets()` を呼ぶように、
    # メニュー項目と関数の名前に対応が無いためである。

    print(f'  → {found} 件' if found else '  揃っています')
    return found


#: ブラウザと Electron に組み込みの名前である。JS_GLOBALS にも定義にも無い名前の呼び出しは、
#: 書き間違いか消し忘れの候補として出す。
JS_GLOBALS = {
    'window', 'document', 'navigator', 'console', 'setTimeout', 'clearTimeout',
    'setInterval', 'clearInterval', 'requestAnimationFrame', 'fetch', 'alert',
    'Promise', 'Array', 'Object', 'String', 'Number', 'Boolean', 'Math', 'JSON',
    'Date', 'Map', 'Set', 'Error', 'RegExp', 'Intl', 'parseInt', 'parseFloat',
    'isNaN', 'encodeURIComponent', 'decodeURIComponent', 'structuredClone',
    # 似た組み込みの名前は、まとめて全部書く。漏れた名前の呼び出しは、誤って候補に出る。
    'decodeURI', 'encodeURI', 'Symbol', 'CSS',
    'require', 'module', 'process', 'Buffer', '__dirname', 'queueMicrotask',
    'getComputedStyle', 'URL', 'Blob', 'TextDecoder', 'TextEncoder',
    'if', 'for', 'while', 'switch', 'catch', 'return', 'typeof', 'function',
    'await', 'new', 'else', 'do', 'of', 'in', 'delete', 'void', 'throw', 'yield',
    'async', 'class', 'super', 'this',
}


def _strip_js(src: str) -> str:
    """JS からコメントと文字列を、1文字ずつの一度の走査で落とす。正規表現を順番に当てると、
    どちらを先にしても文字列の中の `//` やコメントの中の ` で囲みがずれるためである。"""
    out = []
    i, n = 0, len(src)
    while i < n:
        c = src[i]
        if c == '/' and i + 1 < n and src[i + 1] == '/':
            while i < n and src[i] != '\n':
                i += 1
            continue
        if c == '/' and i + 1 < n and src[i + 1] == '*':
            end = src.find('*/', i + 2)
            i = n if end < 0 else end + 2
            continue
        if c in '\'"`':
            quote = c
            i += 1
            while i < n:
                if src[i] == '\\':
                    i += 2
                    continue
                if src[i] == quote:
                    i += 1
                    break
                # テンプレートの `${…}` の中身はコードのため、空にせず残す。
                if quote == '`' and src[i] == '$' and i + 1 < n and src[i + 1] == '{':
                    depth = 1
                    i += 2
                    start = i
                    while i < n and depth:
                        if src[i] == '{':
                            depth += 1
                        elif src[i] == '}':
                            depth -= 1
                        i += 1
                    # 前後に空白を置く。`${…}` の間の文字は落とすため、空白が無いと
                    # `${md} ${p(x)}` が `mdp` の呼び出しとして1語につながる。
                    out.append(' ')
                    out.append(src[start:i - 1])
                    out.append(' ')
                    continue
                i += 1
            out.append('""')
            continue
        out.append(c)
        i += 1
    return ''.join(out)


def js() -> int:
    """ウィンドウ版の JS から、二度定義した関数・定義の無い呼び出し・似た関数を字面で探す。
    `node --check` はどれも検知せず、該当の行を実行するまで失敗しないためである。"""
    print()
    print('=' * 72)
    print('④ ウィンドウ版の JS（重複した定義・定義の無い呼び出し）')
    print('=' * 72)
    n = 0
    # 画面のファイルは名前を共有するので、つなげて1つとして調べる。
    # ファイルごとに調べると、別のファイルの関数がすべて「定義がない」に入るためである。
    screen = {str(f) for f in guisrc.renderer_files()}
    units = [(p, _read(p)) for p in sorted(glob.glob(os.path.join(ROOT, 'gui', '*.js')))
             if p not in screen]
    units.append((os.path.join(ROOT, 'gui', 'renderer.js と gui/renderer/*.js'), guisrc.renderer_text()))
    for path, src in units:
        defs = re.findall(r'^\s*(?:async\s+)?function\s+([A-Za-z_$][\w$]*)', src, re.M)
        dupes = [name for name, c in collections.Counter(defs).items() if c > 1]
        if dupes:
            n += len(dupes)
            print(f'  ■ {_rel(path)}: 2回定義している関数')
            for name in sorted(dupes):
                print(f'      {name}()（後ろの定義が、警告なしに前の定義を置き換える）')

        # 定義されている名前を、関数宣言・const/let/var・引数の形から集める。
        known = set(defs) | set(JS_GLOBALS)
        known |= set(re.findall(r'\b(?:const|let|var)\s+([A-Za-z_$][\w$]*)', src))
        known |= set(re.findall(r'\b([A-Za-z_$][\w$]*)\s*=>', src))
        # クラスの中のメソッドを集める。`name(args) {` が行頭に来る形だけを見る。
        known |= set(re.findall(r'^\s{2,}(?:async\s+|static\s+)*([A-Za-z_$][\w$]*)\s*\([^()]*\)\s*\{',
                                src, re.M))
        # 分割代入で受けた名前を集める。`const { app, BrowserWindow } = require(...)` の形である。
        for names in re.findall(r'\b(?:const|let|var)\s*\{([^}]*)\}', src):
            known |= {x.strip().split(':')[-1].strip() for x in names.split(',') if x.strip()}
        for args in re.findall(r'\(([^()]*)\)\s*=>', src):
            known |= {a.strip().split('=')[0].strip() for a in args.split(',') if a.strip()}
        for args in re.findall(r'function[^(]*\(([^()]*)\)', src):
            known |= {a.strip().split('=')[0].strip() for a in args.split(',') if a.strip()}

        # 呼び出しを集める。`.foo(` の形は、どのオブジェクトのメソッドか分からないため除く。
        missing = collections.Counter()
        bare = _strip_js(src)
        for m in re.finditer(r'(?<![.\w$])([A-Za-z_$][\w$]*)\s*\(', bare):
            if bare[max(0, m.start() - 4):m.start()].rstrip().endswith('new'):
                continue
            if m.group(1) not in known:
                missing[m.group(1)] += 1
        # 呼ばずに値として渡す形（`run: cmdJobs`）も探す。「名前(」では見つからず、
        # 存在しない関数を渡した行は、利用者が操作するまで失敗しないためである。
        for m in re.finditer(r'(?<![.\w$])(?:run|pick|move|leave|act|group|then|catch)\s*:\s*'
                             r'([A-Za-z_$][\w$]*)\s*[,}\n)]', bare):
            if m.group(1) not in known and m.group(1) not in ('null', 'true', 'false', 'undefined'):
                missing[m.group(1)] += 1
        if missing:
            n += len(missing)
            print(f'  ■ {_rel(path)}: 定義が見つからない呼び出し')
            for name, c in missing.most_common():
                print(f'      {name}()  × {c}')
        # 中身が似た関数の組を、Rust と同じ基準の数値で探す。
        # 印象で決めると、動作の違う2つの関数を1つにまとめる誤りが起きるためである。

        funcs = {}
        for m in re.finditer(r'^\s*(?:async\s+)?function\s+([A-Za-z_$][\w$]*)', src, re.M):
            body = _body(src, src.index('{', m.end()))
            norm = re.sub(r'//[^\n]*', '', body)
            norm = re.sub(r'\s+', ' ', norm).strip()
            if len(norm) > 300:
                funcs[m.group(1)] = (norm, src[:m.start()].count('\n') + 1)
        names = sorted(funcs)
        for i, a2 in enumerate(names):
            for b2 in names[i + 1:]:
                sm = difflib.SequenceMatcher(None, funcs[a2][0], funcs[b2][0])
                if sm.quick_ratio() < 0.80:
                    continue
                r = sm.ratio()
                if r >= 0.80 and (a2, b2) not in DUP_OK and (b2, a2) not in DUP_OK:
                    print(f'  ★ {r:.2f} {_rel(path)}: {a2}:{funcs[a2][1]} ↔ {b2}:{funcs[b2][1]}')
                    n += 1

        # 同じ行の繰り返し。Rust 側と同じ基準である。
        c = collections.Counter(
            l.strip() for l in src.splitlines()
            if len(l.strip()) > 70 and not l.strip().startswith(('//', '///', '*')))
        for line, k in sorted(((l, k) for l, k in c.items() if k >= 4), key=lambda x: -x[1])[:5]:
            print(f'  ★ 同じ行が {k} 回  {line[:78]}')
            n += 1
    if not n:
        print('  なし')
    return n


def main() -> int:
    which = sys.argv[1] if len(sys.argv) > 1 else 'all'
    groups = {'dead': [('dead', dead)], 'reach': [('menu', menu), ('command', command)],
              'dup': [('dup', dup)], 'naming': [('naming', naming)], 'js': [('js', js)]}
    if which != 'all' and which not in groups:
        print(f'項目 {which} はありません。{"・".join(groups)} のどれかを指定してください')
        return 1
    counts = {name: check() for key, checks in groups.items() if which in ('all', key)
              for name, check in checks}
    n = sum(counts.values())
    print()
    print('=' * 72)
    print(f'候補は合計 {n} 件です' if n else '候補はありません')
    print('候補は、必ず直す誤りとは限りません。意図して残す場合は、scripts/audit.py の')
    print('DUP_OK・LINE_OK・DEAD_OK・TERM_OK・PLURAL_OK のどれかに、理由と一緒に書いてください')
    over = [f'{name} が {got} 件に増えました（上限 {CEILING[name]}）'
            for name, got in counts.items() if got > CEILING[name]]
    for one in over:
        print(f'  ✗ {one}')
    if not over and n < sum(CEILING[name] for name in counts):
        print('  候補が減っています。scripts/audit.py の CEILING も同じ数まで下げてください')
    print('=' * 72)
    return 1 if over else 0


if __name__ == '__main__':
    sys.exit(main())
