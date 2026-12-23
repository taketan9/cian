#!/usr/bin/env python3
"""端末版の `:` コマンドを1つずつ実行し、反応・桁のずれ・unknown command・Esc での戻り・終了の有無の5点を調べる。
venv の python で `sweep.py [--list] [コマンド名…]` と実行する。`--keys`・`--names`・`--monkey` は別の試験である。"""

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


# 読み取れた数の下限である。ソースの書き方や置き場が変わって取りこぼした場合に、試験を失敗させる。
LEAST_VERBS = 170
LEAST_KEYS = 95


def verbs() -> list[str]:
    """`commands.rs` の match の分岐から、コマンド名を `parity.py` と同じ方法で読み取って返す。
    一覧を手で書くと、足したコマンドが試験から漏れるためである。"""
    text = (ROOT / "crates/cian-tui/src/commands.rs").read_text(encoding="utf-8")
    out: set[str] = set()
    for m in re.finditer(
        r'^\s{12}((?:"[a-zA-Z0-9_!-]+"\s*\|\s*)*"[a-zA-Z0-9_!-]+")\s*(?:if [^=]*)?=>', text, re.M
    ):
        out |= set(re.findall(r'"([^"]+)"', m.group(1)))
    if len(out) < LEAST_VERBS:
        raise SystemExit(f"commands.rs からコマンドを {len(out)} 個しか読み取れません（下限 {LEAST_VERBS}）。"
                         "verbs() の正規表現を直してください")
    return sorted(out)


# sweep.py では実行しないコマンドと、実行しない理由である。
SKIP = {
    # `-` は `:cd -` の引数だが、`verbs()` の読み取り方ではコマンドとして拾う。
    "-": "`:cd -` の引数で、コマンドではない",
    "q": "端末版が終了し、後のコマンドを試せない",
    "quit": "同上",
    # 外部エディタが動いている間は、pty の画面に cian の画面が出ない。
    # 端末版を手で起動して `:vim` を実行し、終了後の画面を見て確かめる。
    "vi": "外部エディタが端末の画面を使う",
    "vim": "同上",
    "nvim": "同上",
    "e": "外部エディタ（`edit_selected_file`）",
    "edit": "同上",
    "office": "OS の関連付けで別のアプリが開く",
    "officelink": "同上",
    # 接続は、127.0.0.1 に sshd を起動する `scripts/remote.py` で確かめる。
    "ssh": "接続先のサーバーが必要（無いと接続待ちで止まる）",
    "sftp": "同上",
    "remote": "同上",
}

# 実行するとモードに入り、Esc ではなく、同じコマンドをもう一度実行してモードを終えるコマンドである。
MODAL = {"key"}

# 実行した後に Esc を押下しても、起動直後の画面に戻らなくてよいコマンドと、理由である。
BACK_OK = {
    "shell": "シェルパネルは開いたまま残る。Esc は、キーの入力先を一覧へ戻す",
    "sync": "シェルパネルを開いてからシンクロ入力を切り替えるため、シェルパネルが残る",
    "broadcast": "同上",
    "preview": "表示の切り替え。もう一度 :preview を実行すると消える",
    "branch": "表示の切り替え（`toggle_branch_view`）。もう一度 :branch を実行すると戻る",
    "zoom": "表示の切り替え（`toggle_zoom`）。もう一度 :zoom を実行すると戻る",
    "touch": "ファイルの日時を更新するため、一覧に表示する日時が変わる",
    "paste": "貼り付けたファイルが一覧に増える",
    # 一括リネームの編集画面は vim の操作のため、Esc は挿入モードを終えるだけである。
    # 画面に `:q` で閉じる案内が無いことは、別の課題である。
    "renamelist": "編集画面で、`:q` を実行すると閉じる",
}

# ビューアの中だけで使えるため、一覧では `unknown command` と表示されてよいコマンドである。
# sweep.py はビューアを開かないため、ビューアの中での動作は確かめない。
UNKNOWN_OK = {
    "g": "ビューアの中だけで使う（一致する行の絞り込み）",
    "v": "ビューアの中だけで使う（一致する行を除く絞り込み）",
    "s": "ビューアの中だけで使う（置換の入力欄を開く）",
}

# 実行しても画面が変わらなくてよいコマンドと、理由である。
QUIET_OK = {
    "pwd": "`prime` が直前に同じ :pwd を実行しているため、表示が変わらない",
    "deselect": "マークしたファイルが無いため、外す対象が無い",
    "unmark": "同上",
    "select": "マークしたファイルが無い状態で実行するため、変わらない",
    "back": "移動の履歴が無いため、戻る先が無い",
    "undo": "取り消す操作が無い",
    "redo": "やり直す操作が無い",
    "stage": "作業用ディレクトリが git の作業ツリーではないため、対象が無い",
    "svnadd": "作業用ディレクトリが svn の作業コピーではないため、対象が無い",
    "local": "リモートペインを開いていないため、戻る先が無い（`leave_remote_pane`）",
    "tabclose": "タブが1つだけの場合は閉じない（`close_active` が `len() > 1` を確かめる）",
    "refresh": "一覧の中身が変わっていないため、読み直しても画面は同じ",
    "refresh!": "同上",
    "rescan": "同上",
    "reload": "作業用ディレクトリに init.lua が無いため、読み直しても設定は変わらない",
    "source": "同上",
    "redraw": "同じ画面を描き直すため、変わらない",
    "ls": "一覧の中身が変わっていないため、読み直しても画面は同じ",
    "dir": "同上",
}


def sandbox() -> str:
    """試験で使う作業用ディレクトリを1つ作り、パスを返す。すべてのコマンドで同じディレクトリを使う。"""
    d = tempfile.mkdtemp(prefix="cian-sweep-")
    for sub in ("from", "to", "config", "from/深い階層"):
        os.makedirs(os.path.join(d, sub), exist_ok=True)
    open(os.path.join(d, "from/a.txt"), "w").write("one two three\nsecond line\n")
    open(os.path.join(d, "from/b.md"), "w").write("# 見出し\n\n- [ ] 牛乳\n")
    open(os.path.join(d, "from/長い名前のファイル.txt"), "w").write("日本語の中身\n")
    open(os.path.join(d, "from/深い階層/inner.txt"), "w").write("inner\n")
    return d


class Bench:
    """端末版を起動し、コマンドを1つ試すたびに、Esc を3回送って起動直後の画面に戻るかを調べる。戻らない場合は起動し直す。
    起動し直さないと、開いたままのパネルが次のコマンドの結果に影響し、原因のコマンドが分からなくなる。"""

    def __init__(self, d, fresh_each=True):
        self.d = d
        self.t = None
        self.baseline = ""
        # Esc で戻らなかった場合の、起動直後の画面との違いを入れる。
        self.why = ""
        # 初期設定では、前のコマンドの状態が残らないよう、1つ試すたびに起動し直す。
        # `--fast` を付けると、画面が戻った場合は起動し直さずに続ける。
        self.fresh_each = fresh_each
        self.start()

    def start(self):
        """端末版を起動し直し、描き終わった画面を `self.baseline` に入れる。
        描画の途中の画面を基準にしないよう、描き終わったかは、待った秒数ではなく `drawn()` で画面から判断する。"""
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
            "端末版を3回起動しましたが、起動直後の画面が10秒以内に描き終わりません。"
            "`cian-tui` を手で起動して、画面が出るかを確認してください")

    def drawn(self, secs: float = 10.0) -> bool:
        """一覧を描き終わったかを返す。0行目が枠の角で始まり、`^[` の文字が無く、3行以上描かれていれば描き終わったとみなす。
        見出しの文字は言語の設定で変わるため、判断に使わない。"""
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
        状態行のメッセージは Esc を押下しても残るため、比べると「戻っていない」と誤って判断する。"""
        return "\n".join(
            l.rstrip() for l in self.t.text().splitlines()[: self.t.rows - 2])  # 行末の空白は比べない

    def reset(self) -> bool:
        """Esc を3回送り、起動直後の画面に戻ったかを返す。
        戻らなかった場合は、起動直後の画面との違いを `self.why` に入れる。"""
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
        """いまの画面と起動直後の画面の違いを、行番号を付けて最初の3行だけ返す。"""
        now, was = self.body().splitlines(), self.baseline.splitlines()
        out = []
        for y in range(max(len(now), len(was))):
            a = was[y] if y < len(was) else ""
            b = now[y] if y < len(now) else ""
            if a != b:
                out.append(f"{y}行目 起動直後 {a.strip()[:40]!r} → いま {b.strip()[:40]!r}")
            if len(out) == 3:
                break
        return " / ".join(out) if out else "文字は同じで、行数だけが違います"

    def close(self):
        if self.t is not None:
            self.t.close()


def typed(t, verb: str) -> bool:
    """`:` のプロンプトが開いたことを確かめてから、コマンドを入力して実行する。プロンプトが開かなければ False を返す。
    開く前に入力すると、`r` がリネームのキーとして働き、残りの文字が新しい名前の入力欄に入るためである。"""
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
    """コマンドを試す前に `:pwd` を実行し、状態行にパスを表示しておく。
    前のコマンドのメッセージが残っていると、同じメッセージを出すコマンドを「反応なし」と誤って判定する。"""
    typed(t, "pwd")


def run(bench, verb: str) -> dict:
    """`:verb` を1つ実行し、5点の結果を辞書で返す。"""
    t = bench.t
    prime(t)
    before = t.text()
    opened = typed(t, verb)
    after = t.text()
    alive = not t.dead
    short = td.half_cells(t) if alive else []
    unknown = "unknown command" in after or "そんなコマンドはありません" in after
    # `:key` は、入力したキーを状態行に表示し続けるモードに入る。Esc では終わらないため、もう一度実行して終える。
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
        # 起動直後の画面に戻らなかった場合だけ、画面の違いが入る。
        "why": bench.why,
    }


# `--keys` の試験：マニュアルに書いたキーを1つずつ入力し、コマンドと同じ項目を調べる。

MOUSE = {
    "drag in from Finder", "right-click", "wheel", "click a tab", "drag a border",
    "double-click", "drag an entry", "drag",
}

# キー1つとして送れない表記と、理由である。入力しなかったキーは、合格に数えずに一覧で表示する。
UNTYPEABLE = {
    "F1-F8": "キーの範囲を表す表記で、キー1つではない",
    "Ctrl+Shift+←→↑↓": "4つの矢印キーをまとめた表記で、キー1つではない",
    "Ctrl+": "`Ctrl+Shift+P` の表記が、マニュアルの改行で分かれたもの",
    "Ctrl+ C": "同上",
    "Ctrl+Shift+": "同上",
}

# 入力すると後のキーを試せなくなるため、入力しないキーと理由である。
KEY_SKIP = {
    "q": "端末版が終了する",
    "Z": "`ZZ` の1文字目で、次のキーを待つ状態になる",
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
        # tui-drive.py は拡張の問い合わせ（`ESC[?u`）に「使えない」と答えるため、cian も拡張のキーを受け取らない。
        return None
    return None


def manual_keys() -> list[str]:
    """マニュアル（manual.rs）の `entry("…")` の1列目に書いたキーを、書いた順に返す。"""
    text = (ROOT / "crates/cian-tui/src/manual.rs").read_text(encoding="utf-8")
    out: list[str] = []
    for k in re.findall(r'entry\(\s*"([^"]+)"', text):
        if k != k.lstrip() or k.startswith(":"):
            continue
        for alt in re.split(r"\s*(?:,|/)\s*", k):
            alt = alt.strip()
            if alt and not alt.startswith(":") and alt not in out:
                out.append(alt)
    if len(out) < LEAST_KEYS:
        raise SystemExit(f"マニュアルからキーを {len(out)} 個しか読み取れません（下限 {LEAST_KEYS}）。"
                         "manual_keys() の読み取り方を直してください")
    return out


def sig(t) -> str:
    """画面の文字と、背景色や反転の付いた桁の位置を、比較用の1つの文字列にして返す。
    `j` や `k` で動くカーソルの行は色だけで表示され、文字を比べても違いが出ないためである。"""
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
    print(f"  マニュアルに書いたキー {len(todo)} 個を、1つずつ入力します"
          f"（除くもの：マウスの操作 {len(mouse)} 個 / 送れない表記 {len(unreadable) + len(untypeable)} 個"
          f" / 入力しないキー {len(skipped)} 個）")
    print("=" * 72)

    d = sandbox()
    bench = Bench(d, fresh_each=fresh)
    quiet, short, died, stuck = [], [], [], []
    try:
        for k in todo:
            t = bench.t
            # キーの試験では `prime` を使わない。`:pwd` のメッセージが状態行のファイル名を隠し、カーソルの移動を検知できなくなる。
            if k in KEY_CONTEXT:
                t.send(KEY_CONTEXT[k], 0.8)
            before = sig(t)
            t.send(encode(k), 0.55)
            moved = sig(t) != before
            alive = not t.dead
            cells = td.half_cells(t) if alive else []
            # KEY_CONTEXT のキーは、先にシェルパネルを開くため、起動直後の画面に戻らない。㋔ の判定から除く。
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
                    flags.append("端末版が終了した")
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
    print(f"  ㋕ 端末版が終了した : {len(died)} 個" + (f"  {' '.join(died)}" if died else ""))
    print()
    print("  入力しなかったもの:")
    print(f"      マウスの操作 {len(mouse)} 個：{' / '.join(mouse)}")
    print("          → `tui-drive.py` の③と、ウィンドウ版の `drive.js` で確かめます")
    for k in untypeable:
        print(f"      {k:<22} {UNTYPEABLE[k]}")
    for k in unreadable:
        print(f"      {k:<22} kitty のキーボード拡張が無い端末では送れない組み合わせ")
    for k in skipped:
        print(f"      {k:<22} {KEY_SKIP[k]}")
    print("=" * 72)
    if short or died or stuck or quiet:
        print("  ✗ 上の㋐から㋕に出たキーを確認してください。正しい動作の場合は、")
        print("    scripts/sweep.py の KEY_QUIET_OK か KEY_BACK_OK に理由を書いてください")
        print("=" * 72)
        return 1
    print("  入力したキーはすべて画面が変わり、桁のずれもありません")
    print("=" * 72)
    return 0


# シェルパネルの中だけで使うキーと、先に入力するキーである。
# 一覧のままで入力すると「反応なし」になり、動作しないキーと区別できない。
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
    "Shift+PgUp": "J",    # シェルの前の出力を表示する
    "Shift+←": "J",       # シェルの範囲選択
    "Shift+→": "J",
    "Shift+↑": "J",
}

# 入力しても画面が変わらなくてよいキーと、理由である。
KEY_QUIET_OK = {
    "Esc": "起動直後の画面では、閉じるものが無い",
    "Left": "左ペインへ移るキーで、起動直後は左ペインがアクティブなため、変わらない",
    "F1": "前のタブへ移るキーで、タブが1つのため、移る先が無い",
    "F2": "次のタブへ移るキーで、タブが1つのため、移る先が無い",
    "Shift+F1": "シェルの分割の間を移るキーで、分割していないため、移る先が無い",
    # 分割していないときに Shift+F12 が何もしなくてよいかは、まだ決まっていない。
    "Shift+F12": "シェルの分割の1つを広げるキーで、分割していないため、変わらない",
    # Ctrl+H は、kitty のキーボード拡張が無い端末では 0x08 として届く。
    # WezTerm では `enable_kitty_keyboard = true` を設定すると、Ctrl+H として届く。
    "Ctrl+H": "kitty のキーボード拡張が必要で、sweep.py からは送れない",
}

# 入力した後に Esc を押下しても、起動直後の画面に戻らなくてよいキーと、理由である。
KEY_BACK_OK = {
    "Ctrl+V": "貼り付けたファイルが一覧に増える",
    "Enter": "ディレクトリの中へ移動する",
    "b": "ブランチの表示の切り替え。もう一度 b を押下すると戻る",
    "Backspace": "親ディレクトリへ移動する",
    "Bksp": "同上",
    "o": "アクティブなペインを、反対のペインと同じ場所にする",
    "O": "反対のペインを、アクティブなペインと同じ場所にする",
    "J": "シェルパネルを開く。Esc を押下しても開いたまま残る",
    "F12": "アクティブな枠を画面全体に広げる。もう一度 F12 を押下すると戻る",
}


# `--monkey` の試験：乱数で選んだキーを続けて送り、端末版が終了しないかと、桁がずれないかを調べる。
# 同じ `--seed` を渡すと、同じ順でキーを送り直せる。

MONKEY_POOL = [
    "j", "k", "h", "l", "g", "G", "Enter", "Esc", "Tab", "Space", "v", "V",
    "y", "p", "d", "r", "a", "A", "o", "O", "m", "s", "t", "b", "n", "N",
    "f", "c", "z", "C", "T", "M", "J", "K", "L", "F3", "F5", "F9", "F10",
    "F12", "Up", "Down", "Left", "Right", "Backspace", "Ctrl+A", "Ctrl+C",
    "Ctrl+X", "Ctrl+V", "Ctrl+F", "Ctrl+G", "Ctrl+P", "Ctrl+H", "Shift+D",
    "Shift+U", "Shift+F", "Shift+S", "Shift+P", "Shift+H", "Shift+F8",
    "Shift+F9", "Shift+F10", "Alt+h", "Alt+l", "?", "=", "@", ":",
    # 入力欄が開いていれば文字として入り、開いていなければキーとして働く。どちらになってもよい。
    "x", "1", "-", ".", "/", "*", "あ", "漢", " ",
]


def monkey(steps: int, seed: int, listing: bool) -> int:
    import random

    rng = random.Random(seed)
    print("=" * 72)
    print(f"  乱数で選んだキーを {steps} 回送り、終了しないかと桁のずれを調べます（--seed {seed}）")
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
                trouble.append(f"{i + 1} 回目のキー {k!r} で、端末版が終了しました")
                break
            # 桁のずれは 20 回に1回だけ調べる。毎回調べると、時間がかかりすぎるためである。
            if (i + 1) % 20 == 0:
                cells = td.half_cells(t)
                if cells:
                    trouble.append(f"{i + 1} 回目のキーまでに、半分だけ残った全角の文字が {len(cells)} 個あります: {cells[:3]}")
                if listing:
                    print(f"  {i + 1:4} 回 …{' '.join(history[-6:])}")
        # 最後に Esc を8回送り、起動直後の画面に戻るかを表示する。
        if not t.dead:
            for _ in range(8):
                t.send("Esc", 0.12)
            if bench.body() == bench.baseline:
                print("  Esc を8回送ると、起動直後の画面に戻りました")
            else:
                # 失敗には数えない。フォルダの移動やタブの追加など、Esc では戻らない操作も送るためである。
                print("  Esc を8回送っても、起動直後の画面に戻りません（フォルダの移動やタブの追加では戻りません）")
                print(f"      最後の状態行: {t.status()[-70:]}")
    finally:
        bench.close()
        shutil.rmtree(d, ignore_errors=True)

    print("=" * 72)
    if trouble:
        for x in trouble:
            print(f"  ✗ {x}")
        print(f"  送ったキーの順:")
        print("      " + " ".join(history))
        print(f"  再現するコマンド: ~/.cache/cian-tui-env/bin/python scripts/sweep.py --monkey {steps} --seed {seed}")
        print("=" * 72)
        return 1
    print(f"  キーを {len(history)} 回送り、端末版は終了せず、桁のずれもありません")
    print("=" * 72)
    return 0


# `--names` の試験：ファイル名として問題の起きやすい文字列で新規ファイルを作り、作れない場合に理由が画面に出るかを調べる。

NASTY_NAMES = [
    ("引用符", 'a"b.txt'),
    ("空白", "a b.txt"),
    ("日本語", "日本語のファイル.txt"),
    ("先頭のダッシュ", "-rf.txt"),
    ("長い名前", "x" * 300),
    ("斜線", "a/b.txt"),
    ("点2つ", ".."),
    ("点1つ", "."),
]


def check_names(listing: bool) -> int:
    """「新規ファイル」の入力欄に NASTY_NAMES の名前を入れ、作成されるか、断る理由が表示されるかを調べる。"""
    print("=" * 72)
    print(f"  問題の起きやすい名前 {len(NASTY_NAMES)} 通りで、新規ファイルを作ります")
    print("=" * 72)
    d = sandbox()
    bench = Bench(d, fresh_each=True)
    bad = []
    try:
        for what, name in NASTY_NAMES:
            t = bench.t
            t.send("a", 0.5)
            # 名前は途中で切らずに全部入力する。切ると、255 バイトの上限を試せないためである。
            for ch in name:
                t.send(ch, 0.01)
            t.send("Enter", 0.9)
            st = t.status()
            # 作成できたかは、一覧ではなく状態行で判断する。長い名前は、一覧では省略して表示されるためである。
            made = "created" in st or "作成" in st
            told = "メッセージ" in t.text() or any(
                w in st
                for w in ("できません", "ありません", "失敗", "denied", "使えません",
                          "長すぎ", "too long", "エラー", "不正")
            )
            mark = "作成した" if made else ("断った" if told else "何も表示しない")
            if listing:
                print(f"  {what:<14} {mark:<10} {st[-64:]}")
            if not made and not told:
                bad.append(f"{what}（{name[:20]}…）を作成できず、断る理由も表示されません")
            if not t.alive_or_dead():
                bad.append(f"{what} の名前で、端末版が終了しました")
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
    print("  どの名前も、ファイルを作成するか、断る理由を表示しました")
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
    print(f"  端末版のコマンド {len(names)} 個を、1つずつ実行します"
          f"（実行しないもの {len(skipped)} 個）")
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
                    flags.append("unknown command")
                if not r["opened"]:
                    flags.append("プロンプトが開かない")
                if not r["alive"]:
                    flags.append("端末版が終了した")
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
          f"（画面が変わらなくてよいもの {len(QUIET_OK)} 個は除く）")
    if quiet:
        print(f"      {' '.join(quiet)}")
    print(f"  ㋒ 桁くずれ : {len(short)} 個")
    for v, s in short:
        print(f"      :{v}  {s}")
    print(f"  ㋓ unknown command : {len(unknown)} 個"
          f"（ビューアの中だけで使うもの {len(UNKNOWN_OK)} 個は除く）"
          + (f"  {' '.join(unknown)}" if unknown else ""))
    print(f"  ㋔ Esc で戻らない : {len(stuck)} 個"
          f"（戻らなくてよいもの {len(BACK_OK)} 個は除く）"
          + (f"  {' '.join(stuck)}" if stuck else ""))
    # 画面の違いも表示する。パネルが開いたままの場合と、1桁だけ違う場合を区別するためである。
    for r in rows:
        if r["verb"] in stuck and r.get("why"):
            print(f"      :{r['verb']}  {r['why']}")
    if unopened:
        print(f"  ！ `:` のプロンプトが開かず、実行できなかった : {' '.join(unopened)}")
    print(f"  ㋕ 端末版が終了した : {len(died)} 個" + (f"  {' '.join(died)}" if died else ""))
    if skipped:
        print()
        print("  実行しなかったコマンド:")
        for v in skipped:
            print(f"      :{v:<12} {SKIP[v]}")

    print("=" * 72)
    bad = (short + [(v, "") for v in unknown] + [(v, "") for v in died]
           + [(v, "") for v in stuck] + [(v, "") for v in unopened])
    if bad:
        print("  ✗ 上の㋒から㋕に出たコマンドを確認してください。Esc で戻らなくてよいコマンドは、")
        print("    scripts/sweep.py の BACK_OK に理由を書いてください")
        print("=" * 72)
        return 1
    if quiet:
        print("  ✗ ㋐の「反応なし」に出たコマンドを確認してください。画面が変わらなくてよいコマンドは、")
        print("    scripts/sweep.py の QUIET_OK に理由を書いてください")
        print("=" * 72)
        return 1
    print(f"  {len(names)} 個のコマンドをすべて実行し、直す必要のあるものはありません")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
