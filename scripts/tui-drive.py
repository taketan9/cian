#!/usr/bin/env python3
"""端末版 cian-tui を pty で起動し、画面の描画・クリックの位置・シェルの選択・桁のずれなどを確かめる。
pyte を入れた venv の python で実行する。`--screen` は最後の画面も表示し、`-- j j Space` は指定したキーだけを送る。
"""

from __future__ import annotations

import fcntl
import os
import pty
import select
import shutil
import struct
import subprocess
import sys
import tempfile
import unicodedata
import termios
import time

try:
    import pyte
except ImportError:
    sys.stderr.write(
        "pyte（端末の画面を再現する Python のパッケージ）がありません。次の手順で入れてください:\n"
        "  python3 -m venv ~/.cache/cian-tui-env\n"
        "  ~/.cache/cian-tui-env/bin/pip install pyte\n"
        "  ~/.cache/cian-tui-env/bin/python scripts/tui-drive.py\n"
    )
    raise SystemExit(2)

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ESC = b"\x1b"

# cian が端末に送る問い合わせと、端末が返す答えの組である。答えを返さないと、cian は起動の途中で止まる。
ANSWERS = [
    (ESC + b"[c", ESC + b"[?62;1;2;6;9;15;22c"),
    (ESC + b"[5n", ESC + b"[0n"),
    # カーソルの位置の問い合わせ（DSR-CPR）である。答えを返さないと、`:redraw` の中の
    # `crossterm::cursor::position()` が 2 秒待ってから `Err` を返す。
    (ESC + b"[6n", ESC + b"[1;1R"),
    (ESC + b"[16t", ESC + b"[6;16;8t"),
    (ESC + b"[14t", ESC + b"[4;576;960t"),
    (ESC + b"[?u", ESC + b"[?0u"),
    (ESC + b"_G", ESC + b"_Gi=31;OK" + ESC + b"\\"),
]

# キーの名前と、端末がキーの入力として送るバイト列の組である。
KEYS = {
    "Esc": "\x1b", "Enter": "\r", "Tab": "\t", "Space": " ", "Backspace": "\x7f",
    "Up": "\x1b[A", "Down": "\x1b[B", "Right": "\x1b[C", "Left": "\x1b[D",
    "F1": "\x1b[11~", "F2": "\x1b[12~", "F3": "\x1b[13~", "F9": "\x1b[20~",
    "F10": "\x1b[21~",
    # 修飾キーと矢印の組み合わせである。番号は 1 + Shift(1) + Alt(2) + Ctrl(4) で決まる。
    "C-S-Left": "\x1b[1;6D", "C-S-Right": "\x1b[1;6C",
    "C-S-Up": "\x1b[1;6A", "C-S-Down": "\x1b[1;6B",
    "S-Left": "\x1b[1;2D", "S-Right": "\x1b[1;2C",
    "C-c": "\x03",
}

CORNERS = {"╭", "╮", "╰", "╯", "┌", "┐", "└", "┘", "╔", "╗", "╚", "╝"}

# cargo build を実行済みかを表す。`binary()` は端末版を起動するたびに呼ばれるため、ビルドを最初の1回だけにする。
_BUILT: list[bool] = []


def binary() -> str:
    """`cargo build` を1回実行してから、debug と release のうち新しい方の cian-tui のパスを返す。
    release を優先すると、前にビルドした古い実行ファイルを試すことになるためである。"""
    if not _BUILT:
        done = subprocess.run(["cargo", "build", "-q", "--bin", "cian-tui"], cwd=ROOT)
        if done.returncode != 0:
            raise SystemExit("cian-tui のビルドに失敗しました。`cargo build --bin cian-tui` を実行して、エラーを確認してください")
        _BUILT.append(True)
    found = []
    for profile in ("debug", "release"):
        at = os.path.join(ROOT, "target", profile, "cian-tui")
        if os.path.exists(at):
            found.append(at)
    if not found:
        raise SystemExit("target/ に cian-tui がありません。`cargo build --bin cian-tui` を実行してください")
    return max(found, key=lambda p: os.stat(p).st_mtime)


class Tui:
    def __init__(self, args, cols=120, rows=36, env=None):
        self.cols, self.rows = cols, rows
        self.screen = pyte.Screen(cols, rows)
        self.stream = pyte.ByteStream(self.screen)
        e = dict(os.environ)
        e.update({"TERM": "xterm-256color", "COLORTERM": "truecolor", "LANG": "en_US.UTF-8"})
        e.update(env or {})
        exe = binary()
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.environ.clear()
            os.environ.update(e)
            os.execv(exe, [exe] + args)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        self.dead = False

    def resize(self, cols, rows, wait=0.6):
        """端末版を動かしたまま端末の大きさを変え、`pyte` の画面も同じ大きさにする。
        一覧やポップアップの桁の位置が変わり、全角の文字が半分だけ残る不具合が起きやすいためである。"""
        self.cols, self.rows = cols, rows
        self.screen.resize(rows, cols)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
        os.kill(self.pid, __import__("signal").SIGWINCH)
        self.pump(wait)

    def pump(self, secs=0.6):
        end = time.time() + secs
        while time.time() < end:
            r, _, _ = select.select([self.fd], [], [], 0.05)
            if not r:
                continue
            try:
                data = os.read(self.fd, 65536)
            except OSError:
                self.dead = True
                break
            if not data:
                self.dead = True
                break
            self.stream.feed(data)
            out = b"".join(reply for probe, reply in ANSWERS if probe in data)
            if out:
                os.write(self.fd, out)
        return self

    def send(self, key, wait=0.4):
        os.write(self.fd, KEYS.get(key, key).encode())
        return self.pump(wait)

    def click(self, col, row, wait=0.6):
        """マウスの左ボタンのクリックを、SGR の形式で送る。桁と行は 1 から数える。"""
        os.write(self.fd, f"\x1b[<0;{col};{row}M".encode())
        self.pump(0.15)
        os.write(self.fd, f"\x1b[<0;{col};{row}m".encode())
        return self.pump(wait)

    def line(self, y) -> str:
        """y 行目の文字をつないで返す。全角の文字の2セル目は `data == ''` のため、空白は入らない。
        `pyte` の `Screen.display` は、全角の2セル目で例外になるため使わない。"""
        row = self.screen.buffer[y]
        return "".join(row[x].data for x in range(self.cols)).rstrip()

    def text(self) -> str:
        return "\n".join(self.line(y) for y in range(self.rows))

    def status(self) -> str:
        for y in range(self.rows - 1, -1, -1):
            s = self.line(y).strip()
            if s:
                return s
        return ""

    def highlighted(self, y) -> str:
        """y 行目のうち、背景色の付いた桁の文字を返す。選択中のタブは、背景色だけで表示されるためである。"""
        row = self.screen.buffer[y]
        cols = [x for x in range(self.cols) if row[x].bg != "default"]
        if not cols:
            return ""
        return "".join(row[x].data for x in cols).strip()

    def reversed_cells(self) -> int:
        """反転表示のセルの数を返す。シェルの選択範囲は、反転（`char.reverse`）だけで表示されるためである。"""
        n = 0
        for y in range(self.rows):
            row = self.screen.buffer[y]
            for x in range(self.cols):
                if row[x].reverse:
                    n += 1
        return n

    def alive_or_dead(self) -> bool:
        """cian-tui がまだ動いているかを返す。次のキーを送る前に、終了していないかを確かめるために使う。"""
        self.pump(0.1)
        return not self.dead

    def close(self):
        for fn in (lambda: os.close(self.fd),
                   lambda: os.kill(self.pid, 9),
                   lambda: os.waitpid(self.pid, 0)):
            try:
                fn()
            except Exception:
                pass


def sandbox():
    d = tempfile.mkdtemp(prefix="cian-tui-drive-")
    for sub in ("from", "to", "config", "from/深い階層"):
        os.makedirs(os.path.join(d, sub), exist_ok=True)
    open(os.path.join(d, "from/a.txt"), "w").write("one two three\nsecond line\n")
    open(os.path.join(d, "from/b.md"), "w").write("# 見出し\n\n- [ ] 牛乳\n- [x] 珈琲\n")
    open(os.path.join(d, "from/長い名前のファイル.txt"), "w").write("日本語の中身\n")
    open(os.path.join(d, "from/深い階層/inner.txt"), "w").write("inner\n")
    return d


def start(d, cols=120, rows=36):
    return Tui([f"{d}/from", f"{d}/to"], cols=cols, rows=rows,
               env={"CIAN_CONFIG_DIR": f"{d}/config"})


def check_starts(d, bad):
    """① cian-tui を起動し、画面が10行以上描かれるかを確かめる。"""
    # 3回まで起動し直す。ビルドの直後は、実行ファイルの読み込みが遅く、3秒で描き終わらないことがあるためである。
    for attempt in range(3):
        t = start(d)
        t.pump(3.0)
        t.send("Esc", 0.6)
        drew = sum(1 for y in range(t.rows) if t.line(y).strip())
        if drew >= 10 or t.dead or attempt == 2:
            break
        t.close()
    print(f"① 起動          : 画面に {drew} 行を描いた")
    if drew < 10:
        bad.append(f"起動した画面が {drew} 行しか描かれません（10行以上のはず）。"
                   "cian が新しい問い合わせを端末に送るようになった場合は、ANSWERS に答えを足してください")
    if t.dead:
        bad.append("端末版が、起動した直後に終了しました")
    t.close()


def check_frame(d, bad):
    """② 端末の幅を 100・120・160 桁に変え、上端の枠の右上の角が残るかを確かめる。
    上端に右揃えで描くラベルの末尾の空白が、右上の角の `╮` を上書きする不具合を検知するためである。"""
    for cols in (100, 120, 160):
        t = start(d, cols=cols)
        t.pump(3.0)
        t.send("Esc", 0.6)
        top = t.line(0)
        corners = [c for c in top if c in CORNERS]
        right = t.screen.buffer[0][cols - 1].data
        ok = right in CORNERS
        print(f"② 枠 {cols:>3}桁      : 上端の角 {len(corners)} 個 / 右端 {right!r} {'✓' if ok else '✗'}")
        if not ok:
            bad.append(f"端末の幅が {cols} 桁のとき、右ペインの枠の右上の角が {right!r} になっています")
        t.close()


def check_click(d, bad):
    """③ 日本語のタブ名を、画面から読んだ桁でクリックし、クリックしたタブが選ばれるかを確かめる。
    クリックの位置を文字数で計算すると、全角1文字につき1桁ずつ左へずれ、隣のタブが選ばれるためである。"""
    t = start(d)
    t.pump(3.0)
    t.send("Esc", 0.6)
    t.send("J", 1.5)                       # シェルパネルを開く
    t.send("Esc", 0.5)                     # `:` を入力するため、ファイルの一覧へ戻る
    for k in (":", "shellname"):
        t.send(k, 0.4)
    t.send("Enter", 0.9)
    t.send("日本語", 0.5)
    t.send("Enter", 1.2)
    t.send("J", 0.8)
    t.send("F9", 1.6)                      # 2つ目のタブを作る

    y = next((y for y in range(t.rows) if "shell 2" in t.line(y)), None)
    if y is None:
        bad.append("シェルのタブの行に、2つ目のタブ（shell 2）が表示されません")
        print("③ タブの選択    : 2つ目のタブが見つからない")
        t.close()
        return
    row = t.line(y)
    left, right = row.find("日本語") + 1, row.find("shell 2") + 1
    hits = []
    for col in (left, left + 2, left + 4):      # 「日本語」の左・中・右端
        t.send("F2", 0.7)                       # 2つ目のタブへ移ってからクリックする
        t.click(col, y + 1)
        hits.append((col, t.highlighted(y)))
    ok = all("日本語" in h for _, h in hits)
    print(f"③ タブの選択    : 「日本語」のタブは {left} 桁から {left + 5} 桁 / "
          + "  ".join(f"{c}桁→{h or '(無)'}" for c, h in hits)
          + ("  ✓" if ok else "  ✗"))
    if not ok:
        bad.append("日本語の名前のタブをクリックすると、別のタブが選ばれます。"
                   "クリックの位置を、文字数ではなく桁数で計算してください")
    t.close()


ROUND = [
    ("j", "下へ"), ("j", "下へ"), ("Space", "マーク"), ("Tab", "右ペイン"),
    ("Tab", "左へ"), ("/", "フィルタ"), ("c", "入力"), ("Esc", "解除"),
    (",", "並替"), ("Esc", "閉じる"), ("?", "ヘルプ"), ("Esc", "閉じる"),
    ("T", "トグル"), ("Esc", "閉じる"), ("C-S-Right", "境界を右へ"),
    ("C-S-Left", "戻す"), ("C-S-Down", "境界を下へ"), ("C-S-Up", "戻す"),
    ("J", "シェルへ"), ("C-S-Right", "シェルから境界を右へ"),
    ("C-S-Left", "戻す"), ("Esc", "ファイルへ"), ("Esc", "マークを外す"),
]


def check_round(d, bad, show_screen):
    """④ ROUND のキーを順に送り、どのキーでも画面が変わるかと、端末版が終了しないかを確かめる。
    最後の `Esc` も、マークを外すため画面が変わる。"""
    t = start(d)
    t.pump(3.0)
    t.send("Esc", 0.6)
    quiet = []
    for key, what in ROUND:
        before = t.text()
        t.send(key, 0.55)
        # 描画が遅れた場合に備えて、変わっていなければ1秒だけ待って見直す。
        if t.text() == before and t.pump(1.0).text() == before:
            quiet.append(f"{key}（{what}）" if what else key)
    print(f"④ 一巡          : キー {len(ROUND)} 回のうち、画面が変わらなかったもの {len(quiet)} 件"
          + (f"  {quiet}" if quiet else ""))
    if quiet:
        bad.append(f"④ で、入力しても画面が変わらないキーがあります: {' '.join(quiet)}")
    if t.dead:
        bad.append("④ のキーを送っている途中で、端末版が終了しました")
    if show_screen:
        print("\n----- 最後の画面 -----")
        print(t.text())
    t.close()


def check_shell_selection(d, bad):
    """⑤ シェルパネルで Shift+← を入力すると選択範囲が広がることを、反転したセルの数で確かめる。
    Esc の1回目は選択だけを解除してシェルに留まり、2回目で一覧へ戻ることも確かめる。"""
    t = start(d)
    t.pump(3.0)
    t.send("Esc", 0.5)
    t.send("J", 1.2)          # シェルパネルを開く
    t.send("Enter", 0.8)      # プロンプトを1行進め、選択できる文字を上の行に出す
    base = t.reversed_cells()

    t.send("S-Left", 0.6)
    one = t.reversed_cells()
    t.send("S-Left", 0.6)
    t.send("S-Left", 0.6)
    three = t.reversed_cells()

    print(f"⑤ シェルの選択  : Shift+← ×1 → {one - base} セル / ×3 → {three - base} セル"
          + ("  ✓" if one > base and three > one else "  ✗"))
    if not (one > base and three > one):
        bad.append("シェルパネルで Shift+← を入力しても、選択範囲が広がりません")

    t.send("Esc", 0.6)
    after_esc = t.reversed_cells()
    # 状態行の先頭の文字は、キーの入力先を表す。シェルは S、左の一覧は L である。
    still_shell = t.status().startswith("S ")
    t.send("Esc", 0.6)
    back = t.status().startswith("L ")
    ok_esc = after_esc <= base and still_shell and back
    print(f"⑤ Esc で解除    : 反転 {three - base} → {after_esc - base} セル / "
          f"1回目でシェルに{'留まる' if still_shell else '留まらない'} / 2回目で一覧へ{'戻る' if back else '戻らない'}"
          + ("  ✓" if ok_esc else "  ✗"))
    if after_esc > base:
        bad.append("シェルパネルの選択が、Esc で解除されません")
    if not still_shell:
        bad.append("シェルパネルの選択を解除する Esc で、キーの入力先がシェルから外れます")
    if not back:
        bad.append("シェルパネルで Esc を2回入力しても、キーの入力先が一覧へ戻りません")
    t.close()


def check_pending_line(d, bad):
    """⑨ シェルのプロンプトに入力途中の文字がある状態でコマンドを実行し、`run_in_shell` が先に文字を消すかを確かめる。
    消さないと、残った `clear` と次のコマンドがつながり、`clearecho` として実行される。"""
    t = start(d)
    t.pump(3.0)
    t.send("J", 1.2)              # シェルパネルを開く
    t.send("clear", 1.0)          # Enter は送らず、入力途中のまま残す
    pending = "clear" in t.text()
    t.click(10, 3, 0.8)           # ファイルの一覧をクリックして移る
    t.send("j", 0.4)
    t.send("j", 0.4)
    t.send(":", 0.5)
    t.send("each echo HELLO", 0.5)
    t.send("Enter", 2.5)
    after = t.text()
    glued = "clearecho" in after
    ran = "echo HELLO" in after
    ok = pending and ran and not glued
    print(f"⑨ 入力途中の行  : 残した `clear` は、次のコマンドと"
          + ("つながらない" if not glued else "つながった（clearecho）")
          + ("  ✓" if ok else "  ✗"))
    if not pending:
        bad.append("シェルに `clear` を入力途中のまま残せず、⑨ を確かめられません")
    elif glued:
        bad.append("入力途中の `clear` に次のコマンドがつながり、`clearecho` として実行されました")
    elif not ran:
        bad.append("`:each echo HELLO` で実行したコマンドが、シェルに表示されません")
    t.close()


def half_cells(t) -> list:
    """全角の文字が半分だけ残っているセルを、`(y, x, 説明)` の一覧で返す。
    全角の右半分に別の文字が入った場合と、左半分が消えて右半分だけが残った場合の2種類を調べる。"""
    out = []
    for y in range(t.rows):
        row = t.screen.buffer[y]
        cells = [row[x].data for x in range(t.cols)]
        for x, data in enumerate(cells):
            if data and unicodedata.east_asian_width(data[0]) in "WF":
                if x + 1 < t.cols and cells[x + 1] != "":
                    out.append((y, x, f"{data!r} の右半分が {cells[x + 1]!r} に置き換わっている"))
            elif data == "" and (x == 0 or not (
                cells[x - 1] and unicodedata.east_asian_width(cells[x - 1][0]) in "WF"
            )):
                out.append((y, x, "全角の文字の右半分だけが残っている"))
    return out


def check_splash_goes(d, bad):
    """⑩ 起動中の表示が、キーを入力しなくても 6 秒で消えるかを確かめる。
    cian が画面を描き直すのは入力・大きさの変化・シェルの出力のときのため、時間の経過だけでは消えない場合がある。"""
    t = start(d)
    t.pump(9.0)  # 表示が消えるはずの 6 秒より長く待つ
    text = t.text()
    gone = "starting up" not in text and "checking AI helper" not in text
    print(f"⑩ 起動中の表示  : 入力せずに 9 秒待つ → {'消えた ✓' if gone else '残っている ✗'}")
    if not gone:
        bad.append("起動中の表示が、キーを入力するまで消えません")
    t.close()


def check_columns(d, bad):
    """⑥ 画面を開いて、全角の文字が半分だけ残っていないかを確かめる。残ると、後ろの文字の桁がずれる。
    端末の画面でしか起きないため、`cargo test` では見つからない。描画の側は `clear_popup` で防いでいる。"""
    t = start(d)
    t.pump(3.0)
    t.send("Esc", 0.5)
    worst = []
    for keys, what in [([], "起動直後"), (["T"], "トグル"), (["Esc", "?"], "ヘルプ"),
                       (["Esc", ","], "ソート"), (["Esc", "F3"], "ビューア")]:
        for k in keys:
            t.send(k, 0.7)
        rows = half_cells(t)
        mark = "✓" if not rows else "✗"
        print(f"⑥ 桁がそろう    : {what:<8} {mark}"
              + (f"  {rows[:4]}" if rows else ""))
        if rows:
            worst.append(f"「{what}」の画面で、全角の文字の片側だけが残った箇所が {len(rows)} 個あります: {rows[:4]}")
    for w in worst:
        bad.append(w)
    t.close()


def notice_body(t):
    """メッセージのポップアップ（`Popup::Notice`）の本文の行を、枠の縦線を除いて返す。表示されていなければ None を返す。"""
    lines = t.text().splitlines()
    top = next((i for i, l in enumerate(lines) if "メッセージ" in l or " Notice " in l), None)
    if top is None:
        return None
    out = []
    for l in lines[top + 1:]:
        if "[ コピー ]" in l or "[ Copy ]" in l:
            break
        inner = l.strip().strip("│").strip()
        if inner:
            out.append(inner)
    return out


def check_resize(d, bad):
    """⑧ 一覧・トグル・ヘルプを開いたまま、端末の幅を 41 桁から 200 桁の間で変え、終了しないかと桁のずれを確かめる。"""
    sizes = [(120, 36), (72, 20), (160, 48), (41, 12), (100, 30), (200, 60), (120, 36)]
    for keys, what in [([], "一覧"), (["T"], "トグル"), (["Esc", "?"], "ヘルプ")]:
        t = start(d)
        t.pump(3.0)
        t.send("Esc", 0.4)
        for k in keys:
            t.send(k, 0.7)
        trouble = []
        for c, r in sizes:
            t.resize(c, r, 0.6)
            if t.dead:
                trouble.append(f"{c}×{r} にすると、端末版が終了しました")
                break
            cells = half_cells(t)
            if cells:
                trouble.append(f"{c}×{r} にすると、全角の文字の片側だけが残った箇所が {len(cells)} 個あります {cells[:2]}")
        print(f"⑧ 大きさ変更    : {what:<8} "
              + ("  ".join(trouble) if trouble else f"✓（{len(sizes)} 通り）"))
        for x in trouble:
            bad.append(f"「{what}」を開いたまま、端末の大きさを {x}")
        t.close()


def check_denied(d, bad):
    """⑦ 書き込めないディレクトリで新規作成とリネームを試し、メッセージと理由（Permission denied）が出るかを確かめる。
    `anyhow` のエラーを `Display` で表示すると、外側の説明だけになり、理由が抜けるためである。"""
    tmp = tempfile.mkdtemp(prefix="cian-tui-readonly-")  # 名前に denied を入れると、理由が無くても ✓ になる
    os.makedirs(os.path.join(tmp, "from"))
    os.makedirs(os.path.join(tmp, "to"))
    os.makedirs(os.path.join(tmp, "config"))
    open(os.path.join(tmp, "from", "a.txt"), "w").write("hello\n")
    os.chmod(os.path.join(tmp, "from"), 0o555)
    t = Tui([f"{tmp}/from", f"{tmp}/to"], env={"CIAN_CONFIG_DIR": f"{tmp}/config"})
    try:
        t.pump(3.0)
        t.send("Esc", 0.5)
        for keys, what in [(["a", "n", "e", "w", "Enter"], "新規ファイル"),
                           (["Esc", "r", "x", "Enter"], "リネーム")]:
            for k in keys:
                t.send(k, 0.45)
            # メッセージの中だけを読む。画面全体を読むと、後ろのペインのパスや見出しの文字も判定に入る。
            box = notice_body(t)
            said = box is not None
            why = bool(box) and any(
                w in "\n".join(box) for w in ("denied", "Permission", "権限", "許可")
            )
            print(f"⑦ 権限が無い場合: {what:<12} メッセージが出る {'✓' if said else '✗'}"
                  f"   理由が出る {'✓' if why else '✗'}")
            if not said:
                bad.append(f"権限が無くて{what}に失敗しても、メッセージが表示されません")
            elif not why:
                bad.append(f"権限が無くて{what}に失敗したメッセージに、理由（Permission denied など）がありません")
            t.send("Esc", 0.5)
    finally:
        os.chmod(os.path.join(tmp, "from"), 0o755)
        t.close()
        shutil.rmtree(tmp, ignore_errors=True)


def main() -> int:
    args = sys.argv[1:]
    show_screen = "--screen" in args
    if "--" in args:
        keys = args[args.index("--") + 1:]
        d = sandbox()
        t = start(d)
        t.pump(3.0)
        for k in keys:
            before = t.status()
            t.send(k, 0.6)
            mark = " " if t.status() != before else "×"
            print(f" {mark} {k:<12} {t.status()[:90]}")
        print("\n" + t.text())
        t.close()
        shutil.rmtree(d, ignore_errors=True)
        return 0

    print("=" * 72)
    print(f"  端末版を pty で起動して確かめます（{os.path.relpath(binary(), ROOT)}）")
    print("=" * 72)
    bad: list[str] = []
    d = sandbox()
    try:
        check_starts(d, bad)
        check_frame(d, bad)
        check_click(d, bad)
        check_round(d, bad, show_screen)
        check_shell_selection(d, bad)
        check_columns(d, bad)
        check_resize(d, bad)
        check_denied(d, bad)
        check_pending_line(d, bad)
        check_splash_goes(d, bad)
    finally:
        shutil.rmtree(d, ignore_errors=True)
    print("=" * 72)
    if bad:
        for b in bad:
            print(f"  ✗ {b}")
        print("=" * 72)
        return 1
    print("  ①から⑩まで、すべて合格しました")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
