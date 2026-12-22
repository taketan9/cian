#!/usr/bin/env python3
"""エンジンに詰まる要求を1件ずつ流して5秒で切り、返るか・断る理由が正しいか・裏の仕事が終わるかを確かめる。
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

# 「存在しない」と誤って伝えている断り方を探す。「読み終わりがありません」は
# デバイスについての正しい断りのため、直前の「読み終わり」で除外する。
WRONG_GONE = r"\bnot found\b|(?<!読み終わり)がありません|not an ordinary file"


def engine() -> Path:
    """測るエンジンを release 版で建ててから返す。既存の実行ファイルは編集前のコードの場合があり、
    debug 版は大きな返事の組み立てだけで5秒の上限を使い切るためである。"""
    out = ROOT / "target" / "release" / "cian-server"
    # 1回の走行で建てるのは1度だけである（項目ごとにエンジンを立て直す）。
    if not BUILT:
        print("  エンジンを建てています（release 版）", flush=True)
        done = subprocess.run(["cargo", "build", "--release", "-q", "-p", "cian-server"], cwd=ROOT)
        if done.returncode != 0 or not out.exists():
            sys.exit("エンジンを建てられませんでした。`cargo build --release -p cian-server` を見てください")
        BUILT.append(out)
    return out


class Engine:
    """エンジンを1つ立てて、要求を1件ずつ流す。返事以外の行（進捗や完了の通知）も `events` に取っておく。
    裏に回した仕事は、返事の速さだけでは何もしない実装と区別できないためである。"""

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
        """stdout の行を1本の列に入れます。読む側がどれを待つかを決めます。"""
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
        """左のペインを一覧し、`name` の行番号を返す。注入する前に、呼び出し側がカーソルを置くために使う。
        `hash` や `du` は `path` を見ず、カーソルが指すものを処理するためである。"""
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
        """要求を1件流して `deadline` 秒だけ待ち、(経過, 返事 or None) を返す。返事は `id` が一致する行だけである。
        エンジンは進捗の行も送るため、最初の1行を返事とみなすと終わっていない要求を「返った」と数える。"""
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
        """`name` の通知が届くまで待ち、(経過, 通知 or None) を返す。`pred` を渡すと、中身が当たる通知だけを待つ。
        進捗の通知は何度も届き、最初の1件は 0 バイトのため、中身で選ぶ必要がある。"""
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
    """詰まりそうなものを並べた作業用ディレクトリを作ります。"""
    d = Path(tempfile.mkdtemp(prefix="cian-inject-"))
    (d / "ok.txt").write_text("ordinary\n", encoding="utf-8")

    # ① 名前付きパイプ：読むと、書く側が現れるまで返らない
    os.mkfifo(d / "fifo.txt")

    # ② 読めないファイル：権限で断られる
    (d / "denied.txt").write_text("secret\n", encoding="utf-8")
    os.chmod(d / "denied.txt", 0o000)

    # ③ 2GB の疎ファイル：丸ごと読むと終わらない
    with open(d / "huge.txt", "wb") as f:
        f.truncate(2 * 1024 * 1024 * 1024)

    # ④ 輪になったリンク：辿ると終わらない
    os.symlink(d / "loop", d / "loop")

    # ⑤ 壊れた UTF-8 の名前：表示と受け渡しで落ちやすいところである
    try:
        os.rename(d / "ok.txt", os.fsdecode(bytes(d) + b"/broken-\xff\xfe.txt"))
        (d / "ok.txt").write_text("ordinary\n", encoding="utf-8")
    except OSError:
        pass

    # ⑥ /dev/zero へのリンク：一覧に出すためである。際限なく読めるものが
    #    ペインの中にある状態を作る
    try:
        os.symlink("/dev/zero", d / "zero-link")
    except OSError:
        pass

    # ⑦ 400 字を超えるパス。Windows では `MAX_PATH`（260 字）を超えると API が断る。
    #    手元で作れる OS では、cian 自身が長いパスをどう扱うかだけを確かめる。
    deep = d / ("a" * 40)
    for _ in range(7):
        deep = deep / ("a" * 40)
    deep.mkdir(parents=True, exist_ok=True)
    (deep / "deep.txt").write_text("deep\n", encoding="utf-8")

    # ⑧ 書き込めないディレクトリ。Windows の共有違反（開いているファイルは改名できない）の代わりに、
    #    書けない場所での改名を断らせ、断る理由が読めるかを確かめる。
    ro = d / "readonly"
    ro.mkdir()
    (ro / "stay.txt").write_text("stay\n", encoding="utf-8")
    os.chmod(ro, 0o500)

    # ⑨ 返らない `password_cmd` を書いた設定。接続の握手より手前の待ちを作る。
    #    握手の前で止まるため、接続先は応答しなくてよい。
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

    # ⑧ たくさんの項目：一覧と容量が返るかどうかである
    many = d / "many"
    many.mkdir()
    for i in range(50_000):
        (many / f"f{i:05}.txt").touch()
    return d


def dead_port() -> int:
    """接続は受けるが、何も言わないポート。SFTP の相手役です。"""
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    s.listen(8)
    threading.Thread(target=lambda: [s.accept() for _ in iter(int, 1)], daemon=True).start()
    return s.getsockname()[1]


def longest(d: Path) -> Path:
    """作業用ディレクトリの中で、いちばん深いところを返す。"""
    deep = d / ("a" * 40)
    for _ in range(7):
        deep = deep / ("a" * 40)
    return deep


def cases(d: Path, port: int) -> list[dict]:
    """名前・要求・期待。`wrong` に当たる返事は、理由が誤りだという所見です。"""
    return [
        {"name": "fifo", "what": "名前付きパイプを読む",
         "method": "viewpath", "params": {"path": str(d / "fifo.txt")},
         "wrong": WRONG_GONE},
        # カーソルを置いてから流す。`peek` も `path` を見ないため、置かずに流すと
        # カーソルの下にある別のもの（`many` ディレクトリなど）を測る。
        {"name": "fifo-peek", "what": "名前付きパイプの先頭だけ読む",
         "method": "peek", "params": {"arg": "-n 5"}, "cursor_on": "fifo.txt",
         "wrong": WRONG_GONE},
        # ウィンドウ版が画像を表示するために、ファイルを丸ごと読む経路である。
        # 大きさの上限はあるが、名前付きパイプは大きさを 0 と答えるため上限で止まらない。
        {"name": "fifo-bytes", "what": "名前付きパイプを丸ごと読む",
         "method": "bytes", "params": {"pane": "left"}, "cursor_on": "fifo.txt",
         "wrong": WRONG_GONE},
        {"name": "zero-bytes", "what": "/dev/zero を丸ごと読む",
         "method": "bytes", "params": {"pane": "left"}, "cursor_on": "zero-link",
         "wrong": WRONG_GONE},
        {"name": "fifo-hash", "what": "名前付きパイプのチェックサム",
         "method": "hash", "params": {"pane": "left"}, "cursor_on": "fifo.txt",
         "background": "hash", "want_row": r"名前付きパイプ"},
        {"name": "zero", "what": "/dev/zero を読む",
         "method": "viewpath", "params": {"path": "/dev/zero"}},
        {"name": "zero-hash", "what": "/dev/zero のチェックサム（リンク経由）",
         "method": "hash", "params": {"pane": "left"}, "cursor_on": "zero-link",
         "background": "hash", "want_row": r"デバイス"},
        {"name": "denied", "what": "読めないファイルを読む",
         "method": "viewpath", "params": {"path": str(d / "denied.txt")}},
        {"name": "huge", "what": "2GB の疎ファイルを読む",
         "method": "viewpath", "params": {"path": str(d / "huge.txt")}},
        # チェックサムは裏で計算するため、要求はすぐ返る。計算中にエンジンが
        # 他の要求に答えるかと、本当に計算されたかの2つを確かめる。
        {"name": "huge-hash", "what": "2GB の疎ファイルのチェックサム",
         "method": "hash", "params": {"pane": "left"}, "cursor_on": "huge.txt",
         "background": "hash", "stoppable": True},
        {"name": "loop", "what": "輪になったリンクの容量",
         "method": "du", "params": {"pane": "left"}, "cursor_on": "loop"},
        # 会社の長いパスを手元で再現した2件である。
        {"name": "long-path", "what": "400 字を超えるパスの一覧",
         "method": "list", "params": {"pane": "left", "path": str(longest(d))}},
        {"name": "long-view", "what": "400 字を超えるパスのファイルを閲覧",
         "method": "viewpath", "params": {"path": str(longest(d) / "deep.txt")}},
        # UNC の形のパスは Windows 以外では開けない。断る理由が実態と合うかを確かめる。
        {"name": "unc", "what": "UNC の形のパスを一覧",
         "method": "list", "params": {"pane": "left", "path": r"\\server\share\dir"}},
        {"name": "readonly-rename", "what": "書けないディレクトリで改名",
         "method": "rename", "params": {"pane": "left", "name": "moved.txt"},
         # 行き先は存在しないため、「すでにあります」は実態と合わない。原因は権限で、
         # 会社の共有フォルダと ACL では権限で断られる場合が多い。
         "wrong": r"名前が空|対象がありません|すでにあります",
         "cursor_on": "stay.txt", "cd": "readonly"},
        {"name": "many-list", "what": "5万件の一覧",
         "method": "list", "params": {"pane": "left", "path": str(d / "many")}},
        {"name": "many-du", "what": "5万件の容量",
         "method": "du", "params": {"pane": "left"}, "cursor_on": "many"},
        # 接続は裏で行うため、要求はすぐ返り、結果は `connected` の通知で届く。
        # 握手の上限は `cian-scp` の `HANDSHAKE` の 20 秒で、待つ間もウィンドウは止まらない。
        {"name": "sftp-dead", "what": "応答しない相手へ SFTP で接続",
         "method": "connect", "background": "connected", "job": 40.0,
         "want_error": r"did not answer within 20s",
         "params": {"pane": "left", "user": "x", "host": "127.0.0.1", "port": port,
                    "path": ".", "password": "x"}},
        # 返らない `password_cmd` である。設定から引いた接続の、握手より手前の待ちを確かめる。
        {"name": "slow-password", "what": "返らない password_cmd で接続",
         "method": "connect", "background": "connected", "job": 90.0,
         "want_error": r"password_cmd が 60 秒で返りませんでした",
         "params": {"pane": "left", "preset_host": 0, "preset_user": 0, "path": "."},
         "config": "slow"},
    ]


def in_the_background(eng: Engine, c: dict, reply: dict) -> tuple[str, str, list[str]]:
    """裏に回した仕事を、操作番号・計算中の応答・完了の通知の3点で確かめ、(印, 言葉, 所見) を返す。
    完了の通知を見ないと、要求をすぐ返すだけで何もしない実装に ok を返すためである。"""
    bad: list[str] = []
    ok = reply.get("ok") or {}
    if "op" not in ok:
        return "✗", "裏に回っていません（操作番号がありません）", [
            f"{c['name']}: 返事に op がありません（仕事として受け付けていません）"
        ]
    # ② 計算している間に、別の要求へ答えるか。
    busy, answer = eng.ask("list", {"pane": "left"}, 1.0)
    if answer is None:
        return "✗", "計算中、他の要求に答えません", [
            f"{c['name']}: 裏に回したのに、計算中のエンジンが一覧に答えません"
        ]
    # ③ 本当に計算されたか。重い仕事は完了を待たず、進んでいることと止められることで測る。
    #    完了までの秒数は機械の速さで変わり、遅い機械で検査が失敗するためである。
    if c.get("stoppable"):
        return stopped_halfway(eng, c, int(ok["op"]), busy)
    job, ev = eng.wait_event(c["background"], c.get("job", DEADLINE * 2))
    if ev is None:
        return "✗", f"{job:.0f} 秒待っても完了の通知が来ません", [
            f"{c['name']}: 裏に回した仕事が完了を通知しません"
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
        return "✗", "終わりましたが、結果が空です", [f"{c['name']}: 結果の行がありません"]
    got = str(rows[0].get("sum", ""))
    want = c.get("want_row")
    if want and not re.search(want, got):
        return "✗", f"結果が期待と違います: {got[:40]}", [
            f"{c['name']}: 行が「{got[:40]}」です（{want} を期待）"
        ]
    return "✓", f"裏で {job:.2f} 秒（計算中の一覧は {busy:.2f} 秒）: {got[:24]}", bad


def stopped_halfway(eng: Engine, c: dict, op: int, busy: float) -> tuple[str, str, list[str]]:
    """重い仕事を、進捗のバイト・`:queue` の「実行中」・`cancel` 後の `cancelled` の3点で測る。
    進捗は 0 バイトの最初の1件を除いて待つ。読み始めてすぐ止まる実装を通さないためである。"""
    _, prog = eng.wait_event("progress", DEADLINE, lambda e: (e.get("bytes") or 0) > 0)
    if prog is None:
        return "✗", "計算が進んでいません（バイトが動きません）", [
            f"{c['name']}: 裏に回したのに、読んだバイトが増えません"
        ]
    _, q = eng.ask("queue", {})
    jobs = ((q or {}).get("ok") or {}).get("jobs") or []
    mine = [j for j in jobs if j.get("op") == op]
    if not mine or mine[0].get("state") != "running":
        return "✗", f":queue に出ていません（{jobs}）", [
            f"{c['name']}: 実行中の仕事が :queue に出ません（止める手段がありません）"
        ]
    _, stop = eng.ask("cancel", {"op": op})
    if not ((stop or {}).get("ok") or {}).get("stopping"):
        return "✗", "止められません", [f"{c['name']}: cancel で止められません"]
    took, ev = eng.wait_event(c["background"], 15.0)
    if ev is None:
        return "✗", "止めたあと、完了の通知が来ません", [
            f"{c['name']}: 中止しても完了を通知しません"
        ]
    if not ev.get("cancelled"):
        return "✗", "中止したのに、中止と言いません", [
            f"{c['name']}: 中止の通知が cancelled を立てていません"
        ]
    return "✓", (f"裏で {prog['bytes'] // (1024 * 1024)}MB 読んだところで中止（"
                 f"{took:.2f} 秒で返事・計算中の一覧は {busy:.2f} 秒）"), []


def main() -> int:
    pick = [a for a in sys.argv[1:] if not a.startswith("--")]
    keep = "--keep" in sys.argv
    print("=" * 72)
    print("  わざと詰まらせる。5秒で切ります")
    print("=" * 72)
    d = sandbox()
    port = dead_port()
    bad: list[str] = []
    slowly: list[str] = []
    try:
        for c in cases(d, port):
            if pick and c["name"] not in pick:
                continue
            # 設定から引く項目だけ、`init.lua` のある作業用ディレクトリを見せる。
            eng = Engine(d, {"CIAN_CONFIG_DIR": str(d / "slow-config")} if c.get("config") else None)
            try:
                params = dict(c["params"])
                if c.get("cursor_on"):
                    where = str(d / c["cd"]) if c.get("cd") else None
                    at = eng.point_at(c["cursor_on"], where)
                    if at is None:
                        print(f"  ✗ {c['name']:<12} {c['what']:<28} "
                              f"{c['cursor_on']} が一覧にありません（測れていません）")
                        bad.append(f"{c['name']}: 仕掛けが一覧に出ていません")
                        continue
                    params["cursors"] = {"left": at, "right": 0}
                took, reply = eng.ask(c["method"], params, c.get("deadline", DEADLINE))
                if reply is None:
                    print(f"  ✗ {c['name']:<12} {c['what']:<28} 5秒で返りませんでした")
                    bad.append(f"{c['name']}: 固まりました（{c['method']}）")
                    continue
                err = reply.get("error")
                mark = "✓"
                note = f"断りました: {err}" if err else "返りました"
                # 5秒を超えた要求は、返っても固まっていた時間として数える。
                # エンジンは要求を1本ずつ処理するため、待つ間はウィンドウ版が止まる。
                if took > DEADLINE:
                    mark = "△"
                    note = f"{note}（ウィンドウ版は {took:.0f} 秒止まります）"
                    slowly.append(f"{c['name']}: {took:.1f} 秒かかります（5秒を超えています）")
                if err and c.get("wrong") and re.search(c["wrong"], err):
                    mark = "✗"
                    note = f"理由が誤りです: {err}"
                    bad.append(f"{c['name']}: 存在するものを「ありません」と断っています")
                # 裏に回した仕事は、返事の速さでは測れない。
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
        print("  固まりはありませんが、5秒を超えてウィンドウが止まるものがあります")
        return 0
    print("  どの要求も5秒以内に返り、断る理由も本当のことを言っています")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
