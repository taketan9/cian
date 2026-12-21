#!/usr/bin/env python3
"""git の差分で追加・変更したコメントを抜き出し、書き方の決まりに反する疑いを表示する。

    python3 comment_diff.py                 作業ツリーの未コミットの変更（git diff HEAD）
    python3 comment_diff.py <範囲>          例: HEAD~3..HEAD、origin/main..HEAD、abc123（そのコミット1つ）、
                                            abc123..（abc123 から作業ツリーまで。未コミットの変更も含む）
    python3 comment_diff.py --all <ファイル>  ファイルのコメントすべて
    python3 comment_diff.py --cached        コミットする予定の変更（git diff --cached）。pre-commit から使う
    python3 comment_diff.py --file <ファイル>  1つのファイルの未コミットの変更。編集の後の hook から使う
    --quiet を付けた場合は、疑いのある塊だけを表示する。疑いがあれば終了コード 1 を返す

表示する疑いは、機械で数えられるものだけである。読みやすさ（主語・目的語・理由があるか、1回読んで意味が取れるか）は、
表示されたコメントを人または Claude が読んで判断する。
作った言い回しの一覧は、リポジトリの検査（crmaine: scripts/check-wording.py、cian: scripts/kotoba.py）の COINED と、amber の scripts/plain-test.js の PLAIN を読む。
一覧を2か所に置くと片方が古くなるためである。
"""
from __future__ import annotations

import importlib.util
import os
import re
import subprocess
import sys

CODE_EXT = {'.py', '.js', '.ts', '.mjs', '.cjs', '.html', '.rs', '.sh', '.ps1', '.lua', '.css', '.swift'}
HASH_EXT = {'.py', '.sh', '.ps1'}

# 規則の本文（この検査の対象外）
# AI が書きがちな言い回し。左が使わない言い回し、右が理由または代わりの書き方である。
AI_PHRASES = [
    (r'することが(?:可能|できます|できる)', '「〜できます」と書く'),
    (r'となっております|となっています|となります', '「〜です」と書く'),
    (r'を踏まえ', '「〜をもとに」と書く'),
    (r'担保', '「保証」と書く'),
    (r'包括的', '「全体の」と書く'),
    (r'シームレス', '「途切れずに」と書く'),
    (r'堅牢|ロバスト', '何に強いのかを具体的に書く'),
    (r'適切に|適切な', '何をもって適切かを具体的に書く'),
    (r'確実に|必ず|しっかり', '強調の語。無くても意味が変わらないなら消す'),
    (r'することで', '「〜して」「〜ため」で因果を書く'),
    (r'(?<![有無])効(?:く|か|き|い|け)', '何が起きるかを書く（「適用される」「動作する」「止める」「速くなる」）'),
    (r'を実現(?:する|します|した)', '何ができるようになるかを直接書く'),
    (r'に対応(?:する|します|した|しています)', '何をどう扱うのかを具体的に書く'),
    (r'(?:重要|大切)(?:です|である|な)', '何が起きるかを書く'),
    (r'(?<!パワー)(?<!エンド)ポイント|肝(?:心|です)|鍵(?:です|となる)', '何が起きるかを書く'),
    (r'なり得', '「〜になる場合があります」と書く'),
    (r'覚え(?:る|て|ます|た)|捨て(?:る|て|ます|た)|諦め', '擬人化。「記録する」「削除する」「中止する」と書く'),
    (r'(?:気付|見つから)な(?:い|かった)まま|気付けない|気付かない', '人の話になっている。何が起きるか（表示されない・失敗する）を書く'),
    (r'(?:以下|下記)の(?:通り|とおり)', 'コードの説明に前置きは要らない'),
    (r'ため、.{0,40}ため', '「ため」が1文に2回ある。文を分ける'),
    (r'(?:注意|Note|NOTE|重要)[:：]', '見出しの語。何に注意するのかを文で書く'),
    (r'ensure|robust|leverage|seamless', '英語の決まり文句'),
]
DASH = re.compile(r'――|──|—')
BOLD = re.compile(r'\*\*[^*]+\*\*')
DATE = re.compile(r'20\d\d[-/年]\d{1,2}[-/月]\d{1,2}')
HISTORY = re.compile(r'以前は|もともと|これまで|実機で|に変えた|に直した|していました|でした(?:。|$)|た日に|直前まで|なかったため|ていたため')
# 指示語（この・その・ここ・それ）を数える。「そのため」「それぞれ」「あれば」などの接続の言葉は除く。
PRONOUN = re.compile(
    r'(?:(?<![ぁ-ゖ])|(?<=[はがをにでともへやかの]))(?:'
    r'これ(?!まで|から|以上|以外)'
    r'|それ(?!ぞれ|以外|でも|より|から|まで|なら|に|ほど)'
    r'|あれ(?!ば|こ)'
    r'|こちら|そちら|あちら|前者|後者|上記|下記|同上'
    r'|ここ(?!ろ|数)'
    r'|そこ(?!で|ま)'
    r'|この(?:(?![上下先後間度頃ほ]|まま|ため|よう))'
    r'|その(?!まま|ため|うち|もの|都度|後|他|場|ほか|分|ような|よう)'
    r'|あの(?!ね|う|よ))')
# 規則の本文（ここまで）
MAC_ONLY = re.compile(r'macOS|Mac では|Macでは')
ENDING_DESU = re.compile(r'(?:です|ます|ません|でした|ください)[。）)]?\s*$')
ENDING_DEARU = re.compile(r'(?:である|ため|[るすくぐつぬぶむういだたと])[。）)]?\s*$')


def load_coined(root: str) -> list[str]:
    """リポジトリの検査から作った言い回しの一覧を読む。読めない場合は空の一覧を返す。"""
    for rel in ('scripts/check-wording.py', 'scripts/kotoba.py'):
        path = os.path.join(root, rel)
        if not os.path.exists(path):
            continue
        try:
            spec = importlib.util.spec_from_file_location('_wording', path)
            mod = importlib.util.module_from_spec(spec)
            spec.loader.exec_module(mod)
            # cian は一覧を正規表現で持つ（「黙[るりっら]」のように活用を書く）。
            # 文字列として照合すると、活用した語に当たらない。
            return getattr(mod, 'COINED', [])
        except Exception as e:  # noqa: BLE001  記録しない: 一覧が読めない場合も、他の項目の点検は続けられるためである
            print(f'（{rel} から作った言い回しの一覧を読めませんでした: {e}）', file=sys.stderr)
    return load_plain_js(root)


def load_plain_js(root: str) -> list[str]:
    """amber の scripts/plain-test.js の PLAIN 表から、使わない語を読む。amber は一覧を Python ではなく JavaScript で持つためである。"""
    path = os.path.join(root, 'scripts', 'plain-test.js')
    if not os.path.exists(path):
        return []
    src = open(path, encoding='utf-8').read()
    m = re.search(r'const PLAIN = \[(.*?)\n\];', src, re.S)
    if not m:
        print('（scripts/plain-test.js から PLAIN の表を読めませんでした）', file=sys.stderr)
        return []
    return re.findall(r"\['([^']+)',\s*'", m.group(1))


def _comment_of(line: str, ext: str, state: dict) -> str | None:
    """1行からコメントの部分を返す。コメントが無ければ None を返す。state は複数行のコメントの中にいるかを持つ。"""
    s = line.strip()
    if ext == '.py':
        if state.get('str'):
            if '"""' in s or "'''" in s:
                state['str'] = False
            return None
        if state.get('doc'):
            if '"""' in s or "'''" in s:
                state['doc'] = False
                s = s.replace('"""', '').replace("'''", '')
            return s
        m = re.match(r'(?:[rRbBuU]?)("""|\'\'\')(.*)', s)
        # 直前のコードの行が「:」で終わらない三重引用符は、代入や引数の文字列（X = (\n"""…）で、説明の文ではない
        prev = state.get('prev', '')
        if m and prev and not prev.endswith(':'):
            if m.group(1) not in m.group(2):
                state['str'] = True
            return None
        if m:
            rest = m.group(2)
            if m.group(1) not in rest:
                state['doc'] = True
            return rest.replace(m.group(1), '')
        # 行の途中で始まる複数行の文字列（X = """…）の中身は、コメントとして扱わない
        if any(s.count(q) % 2 == 1 for q in ('"""', "'''")):
            state['str'] = True
            return None
    if ext not in HASH_EXT:
        # 「//@include parts/…」は画面の部品を埋め込む指定（webview/assemble.js）で、コメントではない
        if re.match(r'(?://|/\*)@include ', s):
            return None
        if state.get('block'):
            if '*/' in s:
                state['block'] = False
                s = s.split('*/')[0]
            return re.sub(r'^\*\s?', '', s)
        if s.startswith('/*'):
            if '*/' not in s[2:]:
                state['block'] = True
            return re.sub(r'^/\*+\s?|\*/.*$', '', s)
        if s.startswith('//'):
            return s.lstrip('/').strip()
        m = re.search(r'\s//\s(.*)$', line)
        if m and not re.search(r'https?:$', line[:m.start() + 1]):
            return m.group(1)
        if ext == '.html' and s.startswith('<!--'):
            return re.sub(r'^<!--|-->$', '', s).strip()
        return None
    if s.startswith('#') and not s.startswith('#!'):
        return s.lstrip('#').strip()
    m = re.search(r'\s#\s(.*)$', line)
    if m and line.count('"', 0, m.start()) % 2 == 0 and line.count("'", 0, m.start()) % 2 == 0:
        return m.group(1)
    return None


def comment_of(line: str, ext: str, state: dict) -> str | None:
    """1行からコメントの部分を返し、Python では直前のコードの行を state['prev'] に記録する。"""
    inside = state.get('doc') or state.get('str')
    c = _comment_of(line, ext, state)
    code = line.split(' #')[0].strip()
    if ext == '.py' and not inside and code and not code.startswith('#'):
        state['prev'] = code
    return c


def trailing(line: str, state: dict) -> bool:
    """コードの行末に付けた注記かを返す。行末の注記は行ごとの説明のため、続く行と1つの塊にしない。"""
    if state.get('doc') or state.get('block') or state.get('str'):
        return False
    return not line.strip().startswith(('#', '//', '/*', '*', '<!--', '"""', "'''", 'r"""', "r'''"))


def added_blocks(rng: str | None, files: list[str], only: str = '') -> list[tuple[str, int, list[str]]]:
    """差分で追加した行のうち、続いているコメントの行を1つの塊にまとめて返す。"""
    if files:
        blocks = []
        for path in files:
            ext = os.path.splitext(path)[1]
            state: dict = {}
            cur: list[str] = []
            start = 0
            with open(path, encoding='utf-8', errors='replace') as f:
                for no, line in enumerate(f, 1):
                    tr = trailing(line, state)
                    c = comment_of(line.rstrip('\n'), ext, state)
                    if c is not None and tr:
                        if cur:
                            blocks.append((path, start, cur))
                        blocks.append((path, no, [c]))
                        cur = []
                    elif c is not None:
                        if not cur:
                            start = no
                        cur.append(c)
                    elif cur:
                        blocks.append((path, start, cur))
                        cur = []
            if cur:
                blocks.append((path, start, cur))
        return blocks
    if rng is None:
        args = ['git', 'diff', 'HEAD']
    elif rng == '--cached':
        args = ['git', 'diff', '--cached']
    elif rng.endswith('..'):
        args = ['git', 'diff', rng[:-2]]
    elif '..' in rng:
        args = ['git', 'diff', rng]
    else:
        args = ['git', 'show', '--format=', rng]
    out = subprocess.run(args + ['-U0', '--no-color'] + (['--', only] if only else []), capture_output=True, text=True,
                         encoding='utf-8', errors='replace').stdout
    blocks = []
    path, ext, no = '', '', 0
    state: dict = {}
    cur: list[str] = []
    start = 0

    def flush():
        nonlocal cur
        if cur and any(x.strip() for x in cur):
            blocks.append((path, start, cur))
        cur = []

    for line in out.split('\n'):
        if line.startswith('+++ '):
            flush()
            path = line[6:] if line.startswith('+++ b/') else ''
            ext = os.path.splitext(path)[1]
            state = {}
            continue
        m = re.match(r'@@ -\S+ \+(\d+)', line)
        if m:
            flush()
            no = int(m.group(1))
            state = {}
            continue
        if not path or ext not in CODE_EXT or path.endswith(('.json', '.md')):
            continue
        if line.startswith('+'):
            tr = trailing(line[1:], state)
            c = comment_of(line[1:], ext, state)
            if c is not None and tr:
                flush()
                cur = [c]; start = no
                flush()
            elif c is not None:
                if not cur:
                    start = no
                cur.append(c)
            else:
                flush()
            no += 1
        elif line.startswith('-'):
            continue
        else:
            flush()
    flush()
    return blocks


def findings(lines: list[str], coined: list[str]) -> list[str]:
    """機械で数えられる疑いを返す。"""
    text = '\n'.join(lines)
    joined = ''.join(x.strip() for x in lines)
    out = []
    body = [x for x in lines if x.strip()]
    if len(body) > 2:
        out.append(f'長い: {len(body)}行（1〜2行にする。長い説明が要るなら設計書へ）')
    for x in body:
        if len(x) > 90:
            out.append(f'1行が長い: {len(x)}字（文を分ける）')
            break
    sentences = [s for s in re.split(r'(?<=[。．])', joined) if s.strip()]
    for s in sentences:
        # 著作権の表示は原文のまま載せる決まりのため、長さを数えない
        if len(s) > 80 and 'Copyright' not in s:
            out.append(f'1文が長い: {len(s)}字「{s[:24]}…」')
            break
    for pat, why in AI_PHRASES:
        m = re.search(pat, text)
        if m:
            out.append(f'AI的な言い回し「{m.group(0)}」: {why}')
    for w in coined:
        try:
            m = re.search(w, text)
        except re.error:
            m = re.search(re.escape(w), text)
        if m:
            how = coined[w] if isinstance(coined, dict) else ''
            out.append(f'作った言い回し「{m.group(0)}」' + (f'（{how}）' if how else ''))
    if DASH.search(text):
        out.append('ダッシュで文をつないでいる')
    if BOLD.search(text):
        out.append('太字（**）を使っている')
    if DATE.search(text):
        out.append('日付を書いている（経緯は CHANGELOG と handoff へ）')
    m = HISTORY.search(text)
    if m:
        out.append(f'経緯を書いている疑い「{m.group(0)}」（何が起きる仕組みかを書く）')
    # 「」で囲んだ画面の文言（「⏪ ここまで戻す」など）の中の指示語は数えない
    m = PRONOUN.search(re.sub(r'「[^」]*」', '', text))
    if m:
        out.append(f'指示語「{m.group(0)}」: 指す物の名前を書く')
    if MAC_ONLY.search(text) and 'Windows' not in text:
        out.append('macOS の事情を書いている（配布先は Windows）')
    return out


def ending(lines: list[str]) -> str:
    last = next((x for x in reversed(lines) if x.strip()), '')
    if ENDING_DESU.search(last):
        return 'です・ます'
    if ENDING_DEARU.search(last):
        return 'である'
    return ''


def main() -> int:
    argv = sys.argv[1:]
    quiet = '--quiet' in argv
    argv = [a for a in argv if a != '--quiet']
    files: list[str] = []
    rng = None
    only = ''
    if argv and argv[0] == '--all':
        files = argv[1:]
    elif argv and argv[0] == '--file':
        only = argv[1]
    elif argv:
        rng = argv[0]
    root = subprocess.run(['git', 'rev-parse', '--show-toplevel'], capture_output=True, text=True).stdout.strip() or '.'
    coined = load_coined(root)
    blocks = added_blocks(rng, files, only)
    # ファイルごとの文末の調子（多い方）を求める。足したコメントは、そのファイルの調子にそろえるためである
    majority: dict[str, str] = {}
    for path in {p for p, _, _ in blocks}:
        full = os.path.join(root, path) if not os.path.isabs(path) else path
        if not os.path.exists(full):
            continue
        count: dict[str, int] = {}
        for _, _, ls in added_blocks(None, [full]):
            e = ending(ls)
            if e:
                count[e] = count.get(e, 0) + 1
        if count and max(count.values()) >= 5:
            majority[path] = max(count, key=count.get)
    flagged = 0
    endings: dict[str, int] = {}
    for path, start, lines in blocks:
        f = findings(lines, coined)
        e = ending(lines)
        if e and majority.get(path) and e != majority[path]:
            f.append(f'文末が「{e}」で、このファイルの多数（{majority[path]}）とそろっていない')
        if e:
            endings[e] = endings.get(e, 0) + 1
        mark = '⚠' if f else '・'
        flagged += bool(f)
        if quiet and not f:
            continue
        print(f'{mark} {path}:{start}' + (f'（{e}）' if e else ''))
        for x in lines:
            if x.strip():
                print(f'    | {x}')
        for x in f:
            print(f'    → {x}')
    if quiet:
        return 1 if flagged else 0
    print(f'\nコメントの塊 {len(blocks)} 個 / 疑いのある塊 {flagged} 個 / 文末: '
          + ('、'.join(f'{k} {v}' for k, v in endings.items()) or 'なし'))
    return 0


if __name__ == '__main__':
    sys.exit(main())
