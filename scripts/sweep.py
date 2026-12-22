#!/usr/bin/env python3
"""端末版の verb を `commands.rs` から読み、1つずつ実行して反応・桁・unknown command・生存の4点を見る。
venv の python で `scripts/sweep.py [--list] [verb...]` と実行する。✗ は調べる価値がある印として扱う。"""

from __future__ import annotations

import importlib.util
import os
import re
import shutil
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
_spec = importlib.util.spec_from_file_location("td", ROOT / "scripts" / "tui-drive.py")
td = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(td)


def verbs() -> list[str]:
    """`commands.rs` が答える verb を `parity.py` と同じ方法で読む。
    一覧を手で書くと、コマンドが増えたときに新しい経路を実行せずに通すためである。"""
    text = (ROOT / "crates/cian-tui/src/commands.rs").read_text(encoding="utf-8")
    out: set[str] = set()
    for m in re.finditer(
        r'^\s{12}((?:"[a-zA-Z0-9_!-]+"\s*\|\s*)*"[a-zA-Z0-9_!-]+")\s*(?:if [^=]*)?=>', text, re.M
    ):
        out |= set(re.findall(r'"([^"]+)"', m.group(1)))
    return sorted(out)


# sweep.py では確かめられない verb と、確かめない理由を書く。
SKIP = {
    # `-` は `:cd -` の引数だが、`parity.py` の読み方（12桁インデントの match の分岐）が verb として拾う。
    "-": "`:cd -` の引数であって、コマンドではない",
    "q": "終わる。叩いたら以降が測れない",
    "quit": "同上",
    # 外部エディタが端末を使う間、pty の画面は cian の画面ではなくなる。
    # 確かめるには、端末版を手で起動して `:vim` を実行し、戻った画面を見る。
    "vi": "外部エディタに端末を渡す",
    "vim": "同上",
    "nvim": "同上",
    "e": "外部エディタ（`edit_selected_file`）",
    "edit": "同上",
    "office": "OS の関連付けで別のアプリが開く",
    "officelink": "同上",
    # 接続先のサーバーが要るため、sweep.py では接続の失敗しか見られない。
    # 接続は `scripts/remote.py` が 127.0.0.1 に sshd を立てて確かめる。
    "ssh": "相手が要る（接続待ちで止まる）",
    "sftp": "同上",
    "remote": "同上",
}

# 入ると Esc では出られず、同じ verb をもう一度実行して出るモードの verb である。
MODAL = {"key"}

# Esc を押しても素の一覧に戻らないことが正しい verb と、正しい理由を書く。
BACK_OK = {
    "shell": "シェル枠は開いたまま残る。Esc は焦点をファイルへ戻すだけ",
    "sync": "同上（シェル枠を開いてから同時入力を切り替える）",
    "broadcast": "同上",
    "preview": "トグル。もう一度 :preview で消える",
    "branch": "トグル（`toggle_branch_view`）。もう一度 :branch で戻る",
    "zoom": "トグル（`toggle_zoom`）。もう一度 :zoom で戻る",
    # `:touch` はマークしたものの日時を更新するため、一覧の日時が変わり起動時の画面に戻らない。
    "touch": "日時を更新する。一覧の日時が変わるので、起動時の画面には戻らない",
    "paste": "貼り付け。一覧が増えるのが仕事（`Ctrl+V` と同じ）",
    # 一括リネームの編集画面は vim の文法のため、Esc は挿入を終えるだけで、閉じるのは `:q` である。
    # 画面に `:q` の案内が無いことは別の課題で、直す対象は挙動ではなく案内である。
    "renamelist": "編集画面。vim 文法なので閉じるのは :q（案内が無いのは別途）",
}

# 閲覧パネルの中でだけ答えるため、一覧の上では `unknown command` が正しい verb である。
# sweep.py は閲覧パネルを開かないため、閲覧パネルの中での動作は確かめない。
UNKNOWN_OK = {
    "g": "閲覧パネルの中だけ（行の絞り込み）。`Popup::Viewer` のときだけ答える",
    "v": "同上（除外する側の絞り込み）",
    "s": "同上（置換の入力欄を開く）",
}

# 実行しても画面が何も変わらないことが正しい verb と、正しい理由を書く。
QUIET_OK = {
    "pwd": "目印そのもの。`prime` が毎回これを打つので、変わらなくて当たり前",
    "deselect": "マークが無ければ外すものが無い",
    "unmark": "同上",
    "select": "既に全部マークされていなければ動くが、一巡の順で無マーク",
    "back": "履歴が空なら戻り先が無い",
    "undo": "取り消すものが無い",
    "redo": "やり直すものが無い",
    "stage": "git の作業ツリーではない作業用ディレクトリなので、足すものが無い",
    "svnadd": "同上（svn でもない）",
    "local": "リモートペインでなければ、戻る先が無い（`leave_remote_pane`）",
    "tabclose": "タブが1つだけなら閉じない（`close_active` が `len() > 1` で守っている）",
    "refresh": "同じ中身を読み直すので、画面は同じ",
    "refresh!": "同上",
    "rescan": "同上",
    "reload": "設定を読み直す。作業用ディレクトリに init.lua が無いので変わらない",
    "source": "同上",
    "redraw": "同じ画面を描き直す。変わったら逆におかしい",
    "ls": "同上（読み直し）",
    "dir": "同上",
}


def sandbox() -> str:
    """全部の verb で使い回す作業用ディレクトリを1つ作る。
    verb ごとに作り直すと 10 分を超えるため、1つ実行するたびに Esc を3回送って素の一覧から始める。"""
    d = tempfile.mkdtemp(prefix="cian-sweep-")
    for sub in ("from", "to", "config", "from/深い階層"):
        os.makedirs(os.path.join(d, sub), exist_ok=True)
    open(os.path.join(d, "from/a.txt"), "w").write("one two three\nsecond line\n")
    open(os.path.join(d, "from/b.md"), "w").write("# 見出し\n\n- [ ] 牛乳\n")
    open(os.path.join(d, "from/長い名前のファイル.txt"), "w").write("日本語の中身\n")
    open(os.path.join(d, "from/深い階層/inner.txt"), "w").write("inner\n")
    return d


class Bench:
    """端末版を起動し、Esc を3回送ったあとに起動直後の画面と比べる。戻らなければ起動し直し、「Esc で戻らない」に数える。
    起動し直さないと、開いたパネルが次の verb の結果に混ざり、どの verb が原因かが分からなくなるためである。"""

    def __init__(self, d, fresh_each=True):
        self.d = d
        self.t = None
        self.baseline = ""
        # 戻らなかったときの、起動直後の画面との違い（✗ の理由）を入れる。
        self.why = ""
        # 初期設定では verb を1つ実行するたびに起動し直し、前の verb の状態が結果に混ざるのを防ぐ。
        # 速さが要るときは `--fast` で使い回す。
        self.fresh_each = fresh_each
        self.start()

    def start(self):
        """端末版を起動し直し、描き終わってから起動直後の画面を `self.baseline` に入れる。
        描き終わったかは秒数ではなく `drawn()` で画面から判断する。壊れた画面を比べる相手にしないためである。"""
        for attempt in range(3):
            if self.t is not None:
                self.t.close()
            self.t = td.Tui([f"{self.d}/from", f"{self.d}/to"], cols=120, rows=36,
                            env={"CIAN_CONFIG_DIR": f"{self.d}/config"})
            self.t.pump(3.0)
            self.t.send("Esc", 0.3)
            if self.drawn():
                self.baseline = self.body()
                return
        raise SystemExit(
            "起動直後の画面が描き終わりません。比べる相手が壊れたままでは、"
            "どの verb の結果も当てになりません")

    def drawn(self, secs: float = 10.0) -> bool:
        """0行目に枠の角があり、生の escape（`^[`）が無く、3行以上描かれていれば一覧が描けたと判断する。
        見出しの文字は言語の設定で変わるため、文字では探さない。"""
        end = time.time() + secs
        while True:
            rows = self.body().splitlines()
            head = rows[0] if rows else ""
            if head[:1] in td.CORNERS and "^[" not in self.body() \
                    and sum(1 for r in rows if r.strip()) >= 3:
                return True
            if time.time() >= end:
                return False
            self.t.pump(0.3)

    def body(self) -> str:
        """画面のうち、下の2行（キーの案内と状態行）を除いた部分を返す。
        状態行の返事を比べると、正しく動いた verb を「戻っていない」と判断するためである。"""
        return "\n".join(
            l.rstrip() for l in self.t.text().splitlines()[: self.t.rows - 2])  # 行末の空白は比べない

    def reset(self) -> bool:
        """素の一覧に戻し、戻せたら True、起動し直したら False を返す。
        戻らなかった場合は、起動直後の画面との違いを `self.why` に入れて ✗ の理由として表示する。"""
        self.why = ""
        if self.t.dead:
            self.start()
            return False
        for _ in range(3):
            self.t.send("Esc", 0.15)
        back = self.body() == self.baseline
        if not back:
            self.why = self.diff_from_baseline()
        if back and not self.fresh_each:
            return True
        self.start()
        return back

    def diff_from_baseline(self) -> str:
        """いまの画面と起動直後の画面の違い。行番号つきで、最初の3行だけ。"""
        now, was = self.body().splitlines(), self.baseline.splitlines()
        out = []
        for y in range(max(len(now), len(was))):
            a = was[y] if y < len(was) else ""
            b = now[y] if y < len(now) else ""
            if a != b:
                out.append(f"{y}行目 起動直後 {a.strip()[:40]!r} → いま {b.strip()[:40]!r}")
            if len(out) == 3:
                break
        return " / ".join(out) if out else "字は同じで、行数だけ違います"

    def close(self):
        if self.t is not None:
            self.t.close()


def typed(t, verb: str) -> bool:
    """`:` のプロンプトが開いたことを確かめてから verb を打つ。開いたら True を返す。
    プロンプトより先に打つと `r` がリネームとして実行され、残りの字が新しい名前になるためである。"""
    for _ in range(6):
        t.send(":", 0.25)
        if any(l.startswith(":") for l in t.text().splitlines()):
            break
    else:
        return False
    for ch in verb:
        t.send(ch, 0.05)
    t.send("Enter", 0.8)
    return True


def prime(t):
    """`:pwd` で状態行に目印（パス）を出してから測る。状態行は次の verb でも消えない。
    目印が無いと、同じ返事を返す verb が続いたときに「反応なし」に見えるためである。"""
    typed(t, "pwd")


def run(bench, verb: str) -> dict:
    """`:verb` を実行し、反応・桁・unknown command・生存・Esc で戻るかを読む。"""
    t = bench.t
    prime(t)
    before = t.text()
    opened = typed(t, verb)
    after = t.text()
    alive = not t.dead
    short = td.half_cells(t) if alive else []
    unknown = "unknown command" in after or "そんなコマンドはありません" in after
    # モードに入る verb は、同じ verb をもう一度実行して出る。`:key` は以降の打鍵を状態行に映すだけになり、
    # 端末版では Esc で出られないためである。
    if alive and verb in MODAL:
        typed(t, verb)
    came_back = bench.reset() if alive else False
    return {
        "verb": verb,
        "moved": after != before,
        "short": short,
        "unknown": unknown,
        "alive": alive,
        "back": came_back,
        "opened": opened,
        # ✗ の理由を入れる。`came_back` が False のときだけ中身が入る。
        "why": bench.why,
    }



# ══ キー ══
# マニュアル（`lib.rs` の `entry("…")`）が名前を挙げるキーを端末版で押し、コマンドと同じ4点を見る。

MOUSE = {
    "drag in from Finder", "right-click", "wheel", "click a tab", "drag a border",
    "double-click", "drag an entry", "drag",
}

# 打鍵に直せない綴りと理由を書く。飛ばした数は表示し、実行していないキーを「通った」と数えない。
UNTYPEABLE = {
    "F1-F8": "範囲の書き方であって、キー1つではない",
    "Ctrl+Shift+←→↑↓": "同上（四方向をまとめた書き方）",
    "Ctrl+": "`Ctrl+Shift+P` がマニュアルの改行で割れたもの",
    "Ctrl+ C": "同上",
    "Ctrl+Shift+": "同上",
}

# 押すと以降を測れなくなるキーと理由を書く。
KEY_SKIP = {
    "q": "終わる",
    "Z": "`ZZ` の片割れ。単体では待ちに入る",
}

_NAMED = {
    "Esc": "\x1b", "Enter": "\r", "Tab": "\t", "Space": " ",
    "Backspace": "\x7f", "Bksp": "\x7f",
    "Up": "\x1b[A", "Down": "\x1b[B", "Right": "\x1b[C", "Left": "\x1b[D",
    "↑": "\x1b[A", "↓": "\x1b[B", "→": "\x1b[C", "←": "\x1b[D",
    "PgUp": "\x1b[5~", "PgDn": "\x1b[6~", "Home": "\x1b[H", "End": "\x1b[F",
    "F1": "\x1b[11~", "F2": "\x1b[12~", "F3": "\x1b[13~", "F4": "\x1b[14~",
    "F5": "\x1b[15~", "F6": "\x1b[17~", "F7": "\x1b[18~", "F8": "\x1b[19~",
    "F9": "\x1b[20~", "F10": "\x1b[21~", "F11": "\x1b[23~", "F12": "\x1b[24~",
}
_ARROW_CSI = {"Up": "A", "Down": "B", "Right": "C", "Left": "D",
              "↑": "A", "↓": "B", "→": "C", "←": "D"}
_FKEY_NUM = {"F1": 11, "F2": 12, "F3": 13, "F4": 14, "F5": 15, "F6": 17,
             "F7": 18, "F8": 19, "F9": 20, "F10": 21, "F11": 23, "F12": 24}


def encode(spec: str):
    """マニュアルの綴りを、端末が送るバイト列に変換する。変換できなければ None を返す。
    修飾は 1 + Shift(1) + Alt(2) + Ctrl(4) で数え、大文字にならない Shift+文字は端末が区別できないため None を返す。"""
    if spec in _NAMED:
        return _NAMED[spec]
    if len(spec) == 1 or (len(spec) == 2 and spec[0] == spec[1] and spec.isalpha()):
        return spec
    parts = spec.split("+")
    base = parts[-1]
    mods = {p.lower() for p in parts[:-1]}
    if not mods:
        return None
    code = 1 + (1 if "shift" in mods else 0) + (2 if "alt" in mods else 0) \
             + (4 if "ctrl" in mods else 0)
    if base in _ARROW_CSI:
        return f"\x1b[1;{code}{_ARROW_CSI[base]}"
    if base in _FKEY_NUM:
        return f"\x1b[{_FKEY_NUM[base]};{code}~"
    if base in ("PgUp", "PgDn"):
        return f"\x1b[{5 if base == 'PgUp' else 6};{code}~"
    if len(base) == 1 and base.isalpha():
        if mods == {"shift"}:
            return base.upper()
        if mods == {"ctrl"}:
            return chr(ord(base.upper()) - 64)
        if mods == {"alt"}:
            return "\x1b" + base
        # Ctrl+Shift+文字 などは kitty の拡張が要るため送れない。
        # tui-drive.py は `ESC[?u` に「使えない」と答えるため、cian も素の綴りしか受け取らない。
        return None
    return None


def manual_keys() -> list[str]:
    text = (ROOT / "crates/cian-tui/src/lib.rs").read_text(encoding="utf-8")
    out: list[str] = []
    for k in re.findall(r'entry\(\s*"([^"]+)"', text):
        if k != k.lstrip() or k.startswith(":"):
            continue
        for alt in re.split(r"\s*(?:,|/)\s*", k):
            alt = alt.strip()
            if alt and not alt.startswith(":") and alt not in out:
                out.append(alt)
    return out


def sig(t) -> str:
    """画面の文字と、色や反転で塗られている桁の位置を合わせた指紋を返す。
    `j` や `k` は文字を変えず、選ばれている行は色でしか表示されないためである。"""
    marks = []
    for y in range(t.rows):
        row = t.screen.buffer[y]
        for x in range(t.cols):
            c = row[x]
            if c.bg != "default" or c.reverse:
                marks.append((y, x))
    return t.text() + "\n#" + repr(marks)


def sweep_keys(listing: bool, fresh: bool = True) -> int:
    names = manual_keys()
    mouse = [k for k in names if k in MOUSE]
    untypeable = [k for k in names if k in UNTYPEABLE]
    skipped = [k for k in names if k in KEY_SKIP]
    todo = [k for k in names
            if k not in MOUSE and k not in UNTYPEABLE and k not in KEY_SKIP]
    unreadable = [k for k in todo if encode(k) is None]
    todo = [k for k in todo if encode(k) is not None]

    print("=" * 72)
    print(f"  マニュアルが名前を挙げるキーを全部押す。{len(todo)} 個"
          f"（マウス {len(mouse)} / 綴りが読めない {len(unreadable) + len(untypeable)}"
          f" / 押さない {len(skipped)}）")
    print("=" * 72)

    d = sandbox()
    bench = Bench(d, fresh_each=fresh)
    quiet, short, died, stuck = [], [], [], []
    try:
        for k in todo:
            t = bench.t
            # キーでは `:pwd` の目印を置かない。`:pwd` の返事が状態行のファイル名を隠し、カーソル移動が見えなくなるためである。
            if k in KEY_CONTEXT:
                t.send(KEY_CONTEXT[k], 0.8)
            before = sig(t)
            t.send(encode(k), 0.55)
            moved = sig(t) != before
            alive = not t.dead
            cells = td.half_cells(t) if alive else []
            # KEY_CONTEXT で文脈を作ってから押したキーは、素の一覧に戻らないため ㋔ を測らない。
            back = bench.reset() if alive else False
            if k in KEY_CONTEXT:
                back = True
            if listing:
                flags = []
                if not moved:
                    flags.append("反応なし")
                if cells:
                    flags.append(f"桁 {cells[:2]}")
                if not alive:
                    flags.append("死んだ")
                elif not back:
                    flags.append("Esc で戻らない")
                print(f"  {k:<16} {'  '.join(flags) if flags else 'ok'}")
            if not moved and k not in KEY_QUIET_OK:
                quiet.append(k)
            if cells:
                short.append((k, cells[:2]))
            if not alive:
                died.append(k)
                break
            if not back and k not in KEY_BACK_OK:
                stuck.append(k)
    finally:
        bench.close()
        shutil.rmtree(d, ignore_errors=True)

    print()
    print(f"  ㋐ 反応なし : {len(quiet)} 個" + (f"  {' '.join(quiet)}" if quiet else ""))
    print(f"  ㋒ 桁くずれ : {len(short)} 個")
    for k, c in short:
        print(f"      {k}  {c}")
    print(f"  ㋔ Esc で戻らない : {len(stuck)} 個"
          + (f"  {' '.join(stuck)}" if stuck else ""))
    print(f"  ㋕ 死んだ   : {len(died)} 個" + (f"  {' '.join(died)}" if died else ""))
    print()
    print("  このツールでは押せないもの（数に入れて、別の見方を書く）:")
    print(f"      マウス {len(mouse)} 個：{' / '.join(mouse)}")
    print("          → `tui-drive.py` の③（叩いた桁が当たるか）と `drive.js` が見る")
    for k in untypeable:
        print(f"      {k:<22} {UNTYPEABLE[k]}")
    for k in unreadable:
        print(f"      {k:<22} 素の端末では送れない綴り（kitty の拡張が要る）")
    for k in skipped:
        print(f"      {k:<22} {KEY_SKIP[k]}")
    print("=" * 72)
    if short or died or stuck or quiet:
        print("  ✗ 上を見ること")
        print("=" * 72)
        return 1
    print("  マニュアルのキーは、押せば何かが起きて、桁は揃っています")
    print("=" * 72)
    return 0


# 先に文脈（右側のキー）を作ってから押すキーである。「シェル」の章のキーはファイル一覧で押しても反応しない。
# 「反応なし」に数えると、本当に届いていないキーが埋もれるためである。
KEY_CONTEXT = {
    "Shift+H": "J",       # ペイン間のフォーカス移動
    "K": "J",
    "w": "J",             # タブを閉じる
    "F1": "J",            # 前/次のタブ
    "F2": "J",
    "Shift+F1": "J",      # 分割ペインのフォーカス
    "Shift+F8": "J",      # 左右分割
    "Shift+F9": "J",
    "Shift+F10": "J",
    "Shift+F12": "J",     # 分割ペインのズーム
    "Shift+PgUp": "J",    # シェルの出力を遡る
    "Shift+←": "J",       # シェルの範囲選択
    "Shift+→": "J",
    "Shift+↑": "J",
}

# 押しても何も起きないことが正しいキーと、正しい理由を書く。
KEY_QUIET_OK = {
    "Esc": "閉じるものが無い。一巡の測定方法でも同じ（`tui-drive.py` の④）",
    "Left": "左ペインへ焦点を移す。起動時から左にいるので、動く先が無い",
    "F1": "前のタブへ。タブが1枚なら行き先が無い",
    "F2": "次のタブへ。同上",
    "Shift+F1": "分割ペインの間を移る。分割が1枚なら行き先が無い",
    # Shift+F12 は候補として残す。分割が1枚のときのズームで何もしないことの是非は、まだ決まっていない。
    "Shift+F12": "分割ペインのズーム。分割が1枚のとき何もしない（是非は未決）",
    # Ctrl+H は kitty キーボードが要る。sweep.py は `ESC[?u` に「使えない」と答えるため、届くのは素の 0x08 である。
    # WezTerm では `enable_kitty_keyboard = true` にすると届く。
    "Ctrl+H": "kitty キーボードが要る。素の端末には届かない（マニュアルにも書いてある）",
}

# 押すと素の一覧に戻らないことが正しいキーと、正しい理由を書く。
KEY_BACK_OK = {
    "Ctrl+V": "貼り付け。一覧が増えるのが仕事",
    "Enter": "ディレクトリに入る。戻ったら逆におかしい",
    "b": "ブランチ表示のトグル。もう一度 b で戻る",
    "Backspace": "親ディレクトリへ上がる。戻ったら逆におかしい",
    "Bksp": "同上",
    "o": "反対ペインを同じ場所へ",
    "O": "同上（向きが逆）",
    "J": "シェル枠へ。枠は開いたまま残る",
    "F12": "焦点を画面いっぱいに。もう一度で戻る",
}


# ══ 猿 ══
# 乱数でキーを送り、落ちないか（㋕）・桁が崩れないか（㋒）・Esc で戻れるか（㋖）を見る。`--seed` で同じ順を送り直せる。

MONKEY_POOL = [
    "j", "k", "h", "l", "g", "G", "Enter", "Esc", "Tab", "Space", "v", "V",
    "y", "p", "d", "r", "a", "A", "o", "O", "m", "s", "t", "b", "n", "N",
    "f", "c", "z", "C", "T", "M", "J", "K", "L", "F3", "F5", "F9", "F10",
    "F12", "Up", "Down", "Left", "Right", "Backspace", "Ctrl+A", "Ctrl+C",
    "Ctrl+X", "Ctrl+V", "Ctrl+F", "Ctrl+G", "Ctrl+P", "Ctrl+H", "Shift+D",
    "Shift+U", "Shift+F", "Shift+S", "Shift+P", "Shift+H", "Shift+F8",
    "Shift+F9", "Shift+F10", "Alt+h", "Alt+l", "?", "=", "@", ":",
    # 打ち込む文字である。プロンプトが開いていれば入力に、開いていなければキーになり、どちらも起きてよい。
    "x", "1", "-", ".", "/", "*", "あ", "漢", " ",
]


def monkey(steps: int, seed: int, listing: bool) -> int:
    import random

    rng = random.Random(seed)
    print("=" * 72)
    print(f"  乱数で {steps} 手（種 {seed}）。落ちないか・桁が崩れないか・戻れるか")
    print("=" * 72)
    d = sandbox()
    bench = Bench(d, fresh_each=False)
    t = bench.t
    history: list[str] = []
    trouble: list[str] = []
    try:
        for i in range(steps):
            k = rng.choice(MONKEY_POOL)
            history.append(k)
            bytes_ = encode(k) or k
            t.send(bytes_, 0.08)
            if t.dead:
                trouble.append(f"{i + 1} 手目 {k!r} で落ちた")
                break
            # 桁は 20 手に一度だけ見る。毎手見ると時間がかかり、検査が実行されなくなるためである。
            if (i + 1) % 20 == 0:
                cells = td.half_cells(t)
                if cells:
                    trouble.append(f"{i + 1} 手目までに全角の片割れ {len(cells)} 個: {cells[:3]}")
                if listing:
                    print(f"  {i + 1:4} 手 …{' '.join(history[-6:])}")
        # 最後に Esc を8回送り、素の一覧へ戻れるかを見る。
        if not t.dead:
            for _ in range(8):
                t.send("Esc", 0.12)
            if bench.body() == bench.baseline:
                print("  Esc ×8 で素の一覧へ戻れました")
            else:
                # 戻らないことは不具合ではなく候補として表示する。猿はディレクトリの移動やタブの追加など、戻らない操作も送るためである。
                print("  Esc ×8 で素の一覧には戻りませんでした（移動やタブは戻らなくて当然）")
                print(f"      最後の状態行: {t.status()[-70:]}")
    finally:
        bench.close()
        shutil.rmtree(d, ignore_errors=True)

    print("=" * 72)
    if trouble:
        for x in trouble:
            print(f"  ✗ {x}")
        print(f"  打った順（そのまま再現できます）:")
        print("      " + " ".join(history))
        print(f"  もう一度: ~/.cache/cian-tui-env/bin/python scripts/sweep.py --monkey {steps} --seed {seed}")
        print("=" * 72)
        return 1
    print(f"  {len(history)} 手、落ちず、桁も崩れませんでした")
    print("=" * 72)
    return 0


# ══ 意地の悪い名前 ══
# 端末版の入力欄に意地の悪い名前を入れ、作れなかったときに理由が画面に出るかを見る。

NASTY_NAMES = [
    ("引用符", 'a"b.txt'),
    ("空白", "a b.txt"),
    ("日本語", "日本語のファイル.txt"),
    ("先頭のダッシュ", "-rf.txt"),
    ("長い名前", "x" * 300),
    ("斜線", "a/b.txt"),
    ("点二つ", ".."),
    ("点一つ", "."),
]


def check_names(listing: bool) -> int:
    """端末版の「新規ファイル」に、意地の悪い名前を入れる。"""
    print("=" * 72)
    print(f"  端末版の入力欄に、意地の悪い名前を {len(NASTY_NAMES)} 通り")
    print("=" * 72)
    d = sandbox()
    bench = Bench(d, fresh_each=True)
    bad = []
    try:
        for what, name in NASTY_NAMES:
            t = bench.t
            t.send("a", 0.5)
            # 名前を切らずに全部打つ。切ると 255 バイトの上限を試さないためである。
            for ch in name:
                t.send(ch, 0.01)
            t.send("Enter", 0.9)
            st = t.status()
            # 作れたかは一覧ではなく状態行で判断する。長い名前は一覧で詰めて表示されるためである。
            made = "created" in st or "作成" in st
            told = "メッセージ" in t.text() or any(
                w in st
                for w in ("できません", "ありません", "失敗", "denied", "使えません",
                          "長すぎ", "too long", "エラー", "不正")
            )
            mark = "作れた" if made else ("断った" if told else "**何も報告しなかった**")
            if listing:
                print(f"  {what:<14} {mark:<10} {st[-64:]}")
            if not made and not told:
                bad.append(f"{what}（{name[:20]}…）が、作られも断られもしない")
            if not t.alive_or_dead():
                bad.append(f"{what} で端末版が死んだ")
                break
            bench.reset()
    finally:
        bench.close()
        shutil.rmtree(d, ignore_errors=True)
    print("=" * 72)
    if bad:
        for b in bad:
            print(f"  ✗ {b}")
        print("=" * 72)
        return 1
    print("  どれも、作れるか、理由を言って断るかのどちらかです")
    print("=" * 72)
    return 0


def main() -> int:
    listing = "--list" in sys.argv
    if "--keys" in sys.argv:
        return sweep_keys(listing, "--fast" not in sys.argv)
    if "--names" in sys.argv:
        return check_names(listing)
    if "--monkey" in sys.argv:
        argv = sys.argv
        steps = int(argv[argv.index("--monkey") + 1]) if len(argv) > argv.index("--monkey") + 1 \
            and argv[argv.index("--monkey") + 1].isdigit() else 400
        seed = int(argv[argv.index("--seed") + 1]) if "--seed" in argv else 1
        return monkey(steps, seed, listing)
    want = [a for a in sys.argv[1:] if not a.startswith("-")]
    fresh = "--fast" not in sys.argv
    names = want or [v for v in verbs() if v not in SKIP]
    skipped = [v for v in verbs() if v in SKIP] if not want else []

    print("=" * 72)
    print(f"  端末版のコマンドを全部叩く。{len(names)} 個"
          f"（触らないもの {len(skipped)} 個）")
    print("=" * 72)

    d = sandbox()
    bench = Bench(d, fresh_each=fresh)
    rows = []
    try:
        for v in names:
            r = run(bench, v)
            rows.append(r)
            if listing:
                flags = []
                if not r["moved"]:
                    flags.append("反応なし")
                if r["short"]:
                    flags.append(f"桁 {r['short']}")
                if r["unknown"]:
                    flags.append("迷子")
                if not r["opened"]:
                    flags.append("プロンプトが開かない")
                if not r["alive"]:
                    flags.append("死んだ")
                elif not r["back"]:
                    flags.append("Esc で戻らない")
                print(f"  :{v:<14} {'  '.join(flags) if flags else 'ok'}")
    finally:
        bench.close()
        shutil.rmtree(d, ignore_errors=True)

    quiet = [r["verb"] for r in rows if not r["moved"] and r["verb"] not in QUIET_OK]
    short = [(r["verb"], r["short"]) for r in rows if r["short"]]
    unknown = [r["verb"] for r in rows if r["unknown"] and r["verb"] not in UNKNOWN_OK]
    died = [r["verb"] for r in rows if not r["alive"]]
    stuck = [r["verb"] for r in rows if r["alive"] and not r["back"] and r["verb"] not in BACK_OK]
    unopened = [r["verb"] for r in rows if not r["opened"]]

    print()
    print(f"  ㋐ 反応なし : {len(quiet)} 個"
          f"（何も起きないのが正しいもの {len(QUIET_OK)} 個は除く）")
    if quiet:
        print(f"      {' '.join(quiet)}")
    print(f"  ㋒ 桁くずれ : {len(short)} 個")
    for v, s in short:
        print(f"      :{v}  {s}")
    print(f"  ㋓ 迷子     : {len(unknown)} 個"
          f"（パネルを開いていないと答えないもの {len(UNKNOWN_OK)} 個は除く）"
          + (f"  {' '.join(unknown)}" if unknown else ""))
    print(f"  ㋔ Esc で戻らない : {len(stuck)} 個"
          f"（戻らないのが正しいもの {len(BACK_OK)} 個は除く）"
          + (f"  {' '.join(stuck)}" if stuck else ""))
    # ✗ に理由を付ける。パネルが開いたままか、画面の1桁が違うだけかを区別するためである。
    for r in rows:
        if r["verb"] in stuck and r.get("why"):
            print(f"      :{r['verb']}  {r['why']}")
    if unopened:
        print(f"  ！ プロンプトが開かなかった : {' '.join(unopened)}"
              "（その回の結果は当てにならない）")
    print(f"  ㋕ 死んだ   : {len(died)} 個" + (f"  {' '.join(died)}" if died else ""))
    if skipped:
        print()
        print("  触らなかったもの（このツールでは見られない）:")
        for v in skipped:
            print(f"      :{v:<12} {SKIP[v]}")

    print("=" * 72)
    bad = (short + [(v, "") for v in unknown] + [(v, "") for v in died]
           + [(v, "") for v in stuck] + [(v, "") for v in unopened])
    if bad:
        print("  ✗ 上の桁くずれ・迷子・死んだ を見ること")
        print("=" * 72)
        return 1
    if quiet:
        print("  反応の無いものは**候補**です。正しいなら QUIET_OK に理由を書くこと")
        print("=" * 72)
        return 1
    print(f"  {len(names)} 個ぜんぶ、叩けば何かが起きて、桁は揃っていて、迷子はいません")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
