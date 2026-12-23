#!/usr/bin/env python3
"""返事に時間のかかる要求をエンジンに1件ずつ送り、5秒以内に返るか・断る理由が正しいか・裏の処理が終わるかを確かめる。
使い方は `python3 scripts/inject.py [名前…] [--keep]` である。--keep を付けると、作業用ディレクトリを消さない。"""

from __future__ import annotations

import json
import os
import queue
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DEADLINE = 5.0
BUILT: list[Path] = []

# ファイルがあるのに「存在しない」と伝える、誤った断り文に一致する。
# 「読み終わりがありません」は、デバイスについての正しい断り文のため除く。
WRONG_GONE = r"\bnot found\b|(?<!読み終わり)がありません|not an ordinary file"


def engine() -> Path:
    """エンジンを release 版でビルドし、実行ファイルのパスを返す。ビルド済みの実行ファイルは編集前のコードの場合があり、
    debug 版は大きな返事を作るだけで5秒の上限を超える場合があるためである。"""
    out = ROOT / "target" / "release" / "cian-server"
    # エンジンは項目ごとに起動し直すが、ビルドは最初の1回だけにする。
    if not BUILT:
        print("  エンジンをビルドしています（release 版）", flush=True)
        done = subprocess.run(["cargo", "build", "--release", "-q", "-p", "cian-server"], cwd=ROOT)
        if done.returncode != 0 or not out.exists():
            sys.exit("エンジンのビルドに失敗しました。`cargo build --release -p cian-server` を実行して、エラーを確認してください")
        BUILT.append(out)
    return out


class Engine:
    """エンジンを1つ起動し、要求を1件ずつ送る。返事以外の行（進捗や完了の通知）は `events` に入れる。
    裏で実行する処理は、返事が速いだけでは、何もしていない場合と区別できないためである。"""

    def __init__(self, cwd: Path, env: dict | None = None):
        e = dict(os.environ)
        e.update(env or {})
        self.p = subprocess.Popen(
            [str(engine()), str(cwd)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            env=e, text=True, bufsize=1,
        )
        self.lines: queue.Queue = queue.Queue()
        self.events: list[dict] = []
        self.next_id = 1
        threading.Thread(target=self._pump, daemon=True).start()

    def _pump(self):
        """stdout の行を1つのキューに入れる。どの行を待つかは、取り出す側が決める。"""
        try:
            while True:
                line = self.p.stdout.readline()
                if not line:
                    return
                try:
                    self.lines.put(json.loads(line))
                except ValueError:
                    continue
        except Exception:
            return

    def point_at(self, name: str, at: str | None = None) -> int | None:
        """左のペインの一覧から `name` の行番号を返す。呼び出し側は、要求と一緒に送るカーソルの位置に使う。
        `hash` や `du` は `path` を見ず、カーソルの行のファイルを処理するためである。"""
        where = {"pane": "left"}
        if at:
            where["path"] = at
        _, r = self.ask("list", where)
        if not r or "ok" not in r:
            return None
        for i, e in enumerate(r["ok"].get("entries", [])):
            if e.get("name") == name:
                return i
        return None

    def ask(self, method: str, params: dict, deadline: float = DEADLINE):
        """要求を1件送って `deadline` 秒まで待ち、(経過秒数, 返事) を返す。返事が無い場合は None を返す。
        `id` が一致する行だけを返事とする。エンジンは進捗の行も送るため、最初の1行が返事とは限らない。"""
        want = self.next_id
        self.next_id += 1
        at = time.time()
        self.p.stdin.write(json.dumps({"id": want, "method": method, "params": params}) + "\n")
        self.p.stdin.flush()
        while True:
            left = deadline - (time.time() - at)
            if left <= 0:
                return time.time() - at, None
            try:
                obj = self.lines.get(timeout=left)
            except queue.Empty:
                return time.time() - at, None
            if obj.get("id") == want:
                return time.time() - at, obj
            self.events.append(obj)

    def wait_event(self, name: str, deadline: float, pred=None):
        """`name` の通知が届くまで待ち、(経過秒数, 通知) を返す。届かない場合は None を返す。`pred` は、待つ通知の条件である。
        進捗の通知は何度も届き、最初の1件は 0 バイトのため、中身を見て選べるようにしてある。"""
        want = pred or (lambda _: True)
        at = time.time()
        for i, obj in enumerate(self.events):
            if obj.get("event") == name and want(obj):
                return 0.0, self.events.pop(i)
        while True:
            left = deadline - (time.time() - at)
            if left <= 0:
                return time.time() - at, None
            try:
                obj = self.lines.get(timeout=left)
            except queue.Empty:
                return time.time() - at, None
            if obj.get("event") == name and want(obj):
                return time.time() - at, obj
            self.events.append(obj)

    def close(self):
        self.p.kill()
        self.p.wait(timeout=5)


def sandbox() -> Path:
    """読み取りが終わらないファイルや、断られるファイルを入れた作業用ディレクトリを作る。"""
    d = Path(tempfile.mkdtemp(prefix="cian-inject-"))
    (d / "ok.txt").write_text("ordinary\n", encoding="utf-8")

    # ① 名前付きパイプである。書き込む側が無いと、読み取りが終わらない。
    os.mkfifo(d / "fifo.txt")

    # ② 読み取りの権限が無いファイルである。
    (d / "denied.txt").write_text("secret\n", encoding="utf-8")
    os.chmod(d / "denied.txt", 0o000)

    # ③ 2GB の疎ファイルである。全体を読むと時間がかかる。
    with open(d / "huge.txt", "wb") as f:
        f.truncate(2 * 1024 * 1024 * 1024)

    # ④ 自分自身を指すシンボリックリンクである。たどると終わらない。
    os.symlink(d / "loop", d / "loop")

    # ⑤ UTF-8 として正しくない名前のファイルである。名前の表示と受け渡しを確かめる。
    try:
        os.rename(d / "ok.txt", os.fsdecode(bytes(d) + b"/broken-\xff\xfe.txt"))
        (d / "ok.txt").write_text("ordinary\n", encoding="utf-8")
    except OSError:
        pass

    # ⑥ /dev/zero へのリンクである。読み終わりの無いデバイスを、一覧から選べるようにする。
    try:
        os.symlink("/dev/zero", d / "zero-link")
    except OSError:
        pass

    # ⑦ 約 400 字のパスである。Windows の API は `MAX_PATH`（260 字）を超えるパスを断る。
    #    macOS では作れるため、cian の処理が長いパスで失敗しないことだけを確かめる。
    deep = d / ("a" * 40)
    for _ in range(7):
        deep = deep / ("a" * 40)
    deep.mkdir(parents=True, exist_ok=True)
    (deep / "deep.txt").write_text("deep\n", encoding="utf-8")

    # ⑧ 書き込めないディレクトリである。リネームが断られたときの理由を確かめる。
    #    Windows でほかのアプリが開いているファイルをリネームできない場合の代わりに使う。
    ro = d / "readonly"
    ro.mkdir()
    (ro / "stay.txt").write_text("stay\n", encoding="utf-8")
    os.chmod(ro, 0o500)

    # ⑨ 10分間終わらない `password_cmd` を書いた設定である。
    #    サーバーに接続する前の待ちを確かめるため、接続先は存在しなくてよい。
    conf = d / "slow-config"
    conf.mkdir()
    (conf / "init.lua").write_text(
        'cian.ssh({\n'
        '  hosts = {\n'
        '    { name = "nowhere", host = "127.0.0.1", port = 1, users = {\n'
        '        { name = "x", password_cmd = "sleep 600" },\n'
        '    } },\n'
        '  },\n'
        '})\n',
        encoding="utf-8",
    )

    # ⑩ 5万件のファイルを入れたディレクトリである。一覧と容量の計算が時間内に返るかを確かめる。
    many = d / "many"
    many.mkdir()
    for i in range(50_000):
        (many / f"f{i:05}.txt").touch()
    return d


def dead_port() -> int:
    """接続だけを受け付け、何も返事をしないサーバーを起動し、ポート番号を返す。SFTP の接続先に使う。"""
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    s.listen(8)
    threading.Thread(target=lambda: [s.accept() for _ in iter(int, 1)], daemon=True).start()
    return s.getsockname()[1]


def longest(d: Path) -> Path:
    """作業用ディレクトリの中の、パスが最も長いフォルダを返す。"""
    deep = d / ("a" * 40)
    for _ in range(7):
        deep = deep / ("a" * 40)
    return deep


def cases(d: Path, port: int) -> list[dict]:
    """エンジンに送る要求と、期待する結果の一覧を返す。`wrong` には、断る理由が誤りの場合に一致する正規表現を書く。
    `refuse` には断る理由が一致する正規表現を、`expect` には返事の中身が正しいかを返す関数を書く。"""
    return [
        {"name": "fifo", "what": "名前付きパイプを読む",
         "method": "viewpath", "params": {"path": str(d / "fifo.txt")},
         "wrong": WRONG_GONE},
        # `peek` も `path` を見ないため、カーソルの位置を `cursor_on` で指定する。
        # 指定しないと、別のファイルやフォルダを処理する。
        {"name": "fifo-peek", "what": "名前付きパイプの先頭だけ読む",
         "method": "peek", "params": {"arg": "-n 5"}, "cursor_on": "fifo.txt",
         "wrong": WRONG_GONE},
        # ウィンドウ版が画像の表示に使う、ファイル全体を読む要求である。
        # 大きさの上限はあるが、名前付きパイプの大きさは 0 のため、上限では止まらない。
        {"name": "fifo-bytes", "what": "名前付きパイプの全体を読む",
         "method": "bytes", "params": {"pane": "left"}, "cursor_on": "fifo.txt",
         "wrong": WRONG_GONE},
        {"name": "zero-bytes", "what": "/dev/zero の全体を読む",
         "method": "bytes", "params": {"pane": "left"}, "cursor_on": "zero-link",
         "wrong": WRONG_GONE},
        {"name": "fifo-hash", "what": "名前付きパイプのチェックサム",
         "method": "hash", "params": {"pane": "left"}, "cursor_on": "fifo.txt",
         "background": "hash", "want_row": r"名前付きパイプ"},
        {"name": "zero", "what": "/dev/zero を読む",
         "method": "viewpath", "params": {"path": "/dev/zero"},
         "refuse": r"デバイス"},
        {"name": "zero-hash", "what": "/dev/zero のチェックサム（リンク経由）",
         "method": "hash", "params": {"pane": "left"}, "cursor_on": "zero-link",
         "background": "hash", "want_row": r"デバイス"},
        {"name": "denied", "what": "権限の無いファイルを読む",
         "method": "viewpath", "params": {"path": str(d / "denied.txt")},
         "refuse": r"denied\.txt"},
        {"name": "huge", "what": "2GB の疎ファイルを読む",
         "method": "viewpath", "params": {"path": str(d / "huge.txt")},
         "expect": lambda ok: ok.get("truncated") is True and ok.get("bytes") == 2 * 1024 ** 3},
        # チェックサムは裏で計算し、要求の返事はすぐに届く。計算中にエンジンがほかの要求に
        # 答えるかと、計算が実際に進むかの2つを確かめる。
        {"name": "huge-hash", "what": "2GB の疎ファイルのチェックサム",
         "method": "hash", "params": {"pane": "left"}, "cursor_on": "huge.txt",
         "background": "hash", "stoppable": True},
        {"name": "loop", "what": "自分を指すリンクの容量",
         "method": "du", "params": {"pane": "left"}, "cursor_on": "loop",
         "expect": lambda ok: "loop" in names_in(ok, "rows")},
        # 会社の共有フォルダにあるような、長いパスを使う2件である。
        {"name": "long-path", "what": "約 400 字のパスの一覧",
         "method": "list", "params": {"pane": "left", "path": str(longest(d))},
         "expect": lambda ok: "deep.txt" in names_in(ok, "entries")},
        {"name": "long-view", "what": "約 400 字のパスのファイルを開く",
         "method": "viewpath", "params": {"path": str(longest(d) / "deep.txt")},
         "expect": lambda ok: ok.get("lines") == ["deep"]},
        # UNC の形のパスは Windows 以外では開けない。断る理由が実態と合うかを確かめる。
        {"name": "unc", "what": "UNC の形のパスを一覧",
         "method": "list", "params": {"pane": "left", "path": r"\\server\share\dir"},
         "refuse": r"ディレクトリではありません"},
        {"name": "readonly-rename", "what": "書けないフォルダでリネーム",
         "method": "rename", "params": {"pane": "left", "name": "moved.txt"},
         # 新しい名前のファイルは無いため、「既にあります」という理由は誤りである。
         # 正しい理由は権限である。会社の共有フォルダでは、ACL の権限で断られる場合が多い。
         "wrong": r"名前が空|対象がありません|既にあります|すでにあります",
         "refuse": r"Permission denied",
         "cursor_on": "stay.txt", "cd": "readonly"},
        {"name": "many-list", "what": "5万件の一覧",
         "method": "list", "params": {"pane": "left", "path": str(d / "many")},
         "expect": lambda ok: len(names_in(ok, "entries")) >= 50_000},
        {"name": "many-du", "what": "5万件の容量",
         "method": "du", "params": {"pane": "left"}, "cursor_on": "many",
         "expect": lambda ok: "many" in names_in(ok, "rows")},
        # 接続は裏で進め、結果は `connected` の通知で届く。サーバーの応答を待つ上限は、
        # `cian-scp` の `HANDSHAKE` の 20 秒で、待つ間もウィンドウは操作できる。
        {"name": "sftp-dead", "what": "応答しない相手へ SFTP で接続",
         "method": "connect", "background": "connected", "job": 40.0,
         "want_error": r"did not answer within 20s",
         "params": {"pane": "left", "user": "x", "host": "127.0.0.1", "port": port,
                    "path": ".", "password": "x"}},
        # init.lua に書いた接続先の `password_cmd` が終わらない場合の、時間の上限を確かめる。
        {"name": "slow-password", "what": "終わらない password_cmd で接続",
         "method": "connect", "background": "connected", "job": 90.0,
         "want_error": r"password_cmd が 60 秒以内に終わりませんでした",
         "params": {"pane": "left", "preset_host": 0, "preset_user": 0, "path": "."},
         "config": "slow"},
    ]


def names_in(ok: dict, key: str) -> list[str]:
    """返事の `key` の一覧から、名前だけを返す。"""
    return [e.get("name") for e in ok.get(key) or []]


def judge(c: dict, reply: dict) -> tuple[str, str, list[str]]:
    """返事の中身が期待どおりかを調べ、(印, 説明, 失敗の一覧) を返す。
    返事が来たことだけを見ると、断るべき要求に答えた場合や、結果が空の場合も合格になる。"""
    err = reply.get("error")
    if err and c.get("wrong") and re.search(c["wrong"], err):
        return "✗", f"断る理由が誤りです: {err}", [f"{c['name']}: 断る理由が実際と合いません: {err}"]
    if c.get("refuse"):
        if not err:
            return "✗", "断られませんでした", [f"{c['name']}: 断るべき要求に答えました"]
        if not re.search(c["refuse"], err):
            return "✗", f"理由が期待と違います: {err}", [
                f"{c['name']}: 断る理由が「{err}」です（{c['refuse']} を期待）"]
    if c.get("expect"):
        if err:
            return "✗", f"断られました: {err}", [f"{c['name']}: 答えるべき要求を断りました: {err}"]
        if not c["expect"](reply.get("ok") or {}):
            return "✗", "返事の中身が期待と違います", [f"{c['name']}: 返事の中身が期待と違います"]
    return "✓", f"断りました: {err}" if err else "返事が来ました", []


def in_the_background(eng: Engine, c: dict, reply: dict) -> tuple[str, str, list[str]]:
    """裏で実行する処理を、操作番号・計算中のほかの要求への返事・完了の通知の3点で確かめ、(印, 説明, 失敗の一覧) を返す。
    完了の通知まで待たないと、すぐ返事をするだけで何もしない実装も合格になる。"""
    bad: list[str] = []
    ok = reply.get("ok") or {}
    if "op" not in ok:
        return "✗", "裏で実行していません（返事に操作番号がありません）", [
            f"{c['name']}: 返事に操作番号（op）がないため、裏で実行していません"
        ]
    # 計算している間に、エンジンが別の要求に答えるかを確かめる。
    busy, answer = eng.ask("list", {"pane": "left"}, 1.0)
    if answer is None:
        return "✗", "計算中に、ほかの要求に答えません", [
            f"{c['name']}: 裏での計算中に、一覧の要求へ1秒以内に答えません"
        ]
    # 計算が実際に進んだかを確かめる。時間のかかる処理は、進捗が増えることと中止できることで判定する。
    # 完了までの秒数はパソコンの速さで変わり、遅いパソコンでは検査が失敗するためである。
    if c.get("stoppable"):
        return stopped_halfway(eng, c, int(ok["op"]), busy)
    job, ev = eng.wait_event(c["background"], c.get("job", DEADLINE * 2))
    if ev is None:
        return "✗", f"{job:.0f} 秒待っても完了の通知が来ません", [
            f"{c['name']}: 裏で実行した処理の、完了の通知（{c['background']}）が来ません"
        ]
    if c.get("want_error"):
        got = str(ev.get("error") or "")
        if not re.search(c["want_error"], got):
            return "✗", f"理由が期待と違います: {got[:40]}", [
                f"{c['name']}: 通知の理由が「{got[:60]}」です（{c['want_error']} を期待）"
            ]
        return "✓", f"裏で {job:.1f} 秒かけて断りました: {got[:40]}", []
    rows = ev.get("rows") or []
    if not rows:
        return "✗", "完了しましたが、結果が空です", [f"{c['name']}: 完了の通知に、結果の行がありません"]
    got = str(rows[0].get("sum", ""))
    want = c.get("want_row")
    if want and not re.search(want, got):
        return "✗", f"結果が期待と違います: {got[:40]}", [
            f"{c['name']}: 結果が「{got[:40]}」です（{want} を期待）"
        ]
    return "✓", f"裏で {job:.2f} 秒（計算中の一覧は {busy:.2f} 秒）: {got[:24]}", bad


def stopped_halfway(eng: Engine, c: dict, op: int, busy: float) -> tuple[str, str, list[str]]:
    """時間のかかる処理を、進捗のバイト数・`:queue` の「実行中」・`cancel` した後の `cancelled` の3点で確かめる。
    進捗は 1 バイト以上のものを待つ。読み始めた直後に止まる実装を、合格にしないためである。"""
    _, prog = eng.wait_event("progress", DEADLINE, lambda e: (e.get("bytes") or 0) > 0)
    if prog is None:
        return "✗", "計算が進んでいません（読んだバイト数が増えません）", [
            f"{c['name']}: 裏での計算が進まず、読んだバイト数が 0 のままです"
        ]
    _, q = eng.ask("queue", {})
    jobs = ((q or {}).get("ok") or {}).get("jobs") or []
    mine = [j for j in jobs if j.get("op") == op]
    if not mine or mine[0].get("state") != "running":
        return "✗", f":queue に出ていません（{jobs}）", [
            f"{c['name']}: 実行中の処理が :queue に出ないため、利用者が中止できません"
        ]
    _, stop = eng.ask("cancel", {"op": op})
    if not ((stop or {}).get("ok") or {}).get("stopping"):
        return "✗", "中止できません", [f"{c['name']}: cancel の要求で中止できません"]
    took, ev = eng.wait_event(c["background"], 15.0)
    if ev is None:
        return "✗", "中止した後に、完了の通知が来ません", [
            f"{c['name']}: 中止した後の、完了の通知が来ません"
        ]
    if not ev.get("cancelled"):
        return "✗", "完了の通知から、中止したことが分かりません", [
            f"{c['name']}: 中止した後の通知の cancelled が true になっていません"
        ]
    return "✓", (f"裏で {prog['bytes'] // (1024 * 1024)}MB 読んだ時点で中止（"
                 f"{took:.2f} 秒で通知・計算中の一覧は {busy:.2f} 秒）"), []


def main() -> int:
    pick = [a for a in sys.argv[1:] if not a.startswith("--")]
    keep = "--keep" in sys.argv
    unknown = sorted(set(pick) - {c["name"] for c in cases(Path("/"), 0)})
    if unknown:
        print(f"✗ {'・'.join(unknown)} という名前の項目はありません。名前は scripts/inject.py の cases() にあります")
        return 1
    print("=" * 72)
    print("  時間のかかる要求をエンジンに送り、5秒以内に返事が来るかを確かめます")
    print("=" * 72)
    d = sandbox()
    port = dead_port()
    bad: list[str] = []
    slowly: list[str] = []
    try:
        for c in cases(d, port):
            if pick and c["name"] not in pick:
                continue
            # `config` を書いた項目だけ、`init.lua` を置いた設定のフォルダをエンジンに渡す。
            eng = Engine(d, {"CIAN_CONFIG_DIR": str(d / "slow-config")} if c.get("config") else None)
            try:
                params = dict(c["params"])
                if c.get("cursor_on"):
                    where = str(d / c["cd"]) if c.get("cd") else None
                    at = eng.point_at(c["cursor_on"], where)
                    if at is None:
                        print(f"  ✗ {c['name']:<12} {c['what']:<28} "
                              f"{c['cursor_on']} が一覧に無いため、確かめられません")
                        bad.append(f"{c['name']}: 試験用の {c['cursor_on']} が一覧に出ていません")
                        continue
                    params["cursors"] = {"left": at, "right": 0}
                took, reply = eng.ask(c["method"], params, c.get("deadline", DEADLINE))
                if reply is None:
                    print(f"  ✗ {c['name']:<12} {c['what']:<28} 5秒以内に返事が来ません")
                    bad.append(f"{c['name']}: 要求 `{c['method']}` の返事が5秒以内に来ません。"
                               "待つ処理に時間の上限を付けるか、裏で実行してください")
                    continue
                err = reply.get("error")
                mark, note, more = judge(c, reply)
                bad.extend(more)
                # 返事が来ても、5秒を超えた要求は報告する。
                # エンジンは要求を1つずつ処理するため、待つ間はウィンドウ版を操作できない。
                if took > DEADLINE:
                    mark = "△" if mark == "✓" else mark
                    note = f"{note}（ウィンドウ版は {took:.0f} 秒止まります）"
                    slowly.append(f"{c['name']}: {took:.1f} 秒かかります（5秒を超えています）")
                # 裏で実行する処理は、返事の速さだけでは判定できない。
                if c.get("background") and not err and mark == "✓":
                    mark, note, more = in_the_background(eng, c, reply)
                    bad.extend(more)
            finally:
                eng.close()
            print(f"  {mark} {c['name']:<12} {c['what']:<28} {took:5.2f}s  {note[:60]}")
    finally:
        if keep:
            print(f"\n  作業用ディレクトリ: {d}")
        else:
            os.chmod(d / "denied.txt", 0o644)
            shutil.rmtree(d, ignore_errors=True)
    print("=" * 72)
    for one in slowly:
        print(f"  △ {one}")
    if bad:
        for b in bad:
            print(f"  ✗ {b}")
        return 1
    if slowly:
        print("  返事はすべて来ましたが、5秒を超えてウィンドウが止まる要求があります")
        return 0
    print("  どの要求も5秒以内に返事が来て、断る理由も実際と合っています")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
