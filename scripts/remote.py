#!/usr/bin/env python3
"""手元で一時的な sshd を起動し、リモートペイン（SFTP）の操作を確かめる。`--keep` を付けると、終了後もサーバーを残す。
sshd か sftp-server が無い環境（Windows など）では、何も確かめずに終わる。CI では実行しない。"""
import glob
import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def free_port():
    """空いているポートを OS に選ばせて返す。
    ポートを固定すると、前回の実行で残った sshd に接続し、鍵が合わずに失敗する場合があるためである。"""
    import socket
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


PORT = free_port()
SFTP_SERVER = "/usr/libexec/sftp-server"      # macOS の置き場所（Windows には無い）
SFTP_SERVER_LINUX = "/usr/lib/openssh/sftp-server"


def sftp_server_path():
    for p in (SFTP_SERVER, SFTP_SERVER_LINUX, "/usr/libexec/openssh/sftp-server"):
        if os.path.exists(p):
            return p
    return None


class Server:
    """利用者の権限で起動する sshd である。127.0.0.1 への接続だけを受け付ける。"""

    def __init__(self, home):
        self.home = home
        self.proc = None
        self.key = os.path.join(home, "id")

    def new_host_key(self):
        """ホスト鍵を作る。既にある場合は作り直す。"""
        at = os.path.join(self.home, "hostkey")
        for p in (at, at + ".pub"):
            if os.path.exists(p):
                os.remove(p)
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-f", at, "-N", "", "-C", "host"],
                       check=True, capture_output=True)
        os.chmod(at, 0o600)

    def start(self):
        run = lambda *a: subprocess.run(a, check=True, capture_output=True)
        self.new_host_key()
        run("ssh-keygen", "-q", "-t", "ed25519", "-f", self.key, "-N", "", "-C", "client")
        shutil.copy(self.key + ".pub", os.path.join(self.home, "authorized_keys"))
        for f in ("id", "authorized_keys"):
            os.chmod(os.path.join(self.home, f), 0o600)
        cfg = os.path.join(self.home, "sshd_config")
        with open(cfg, "w") as f:
            f.write(f"""Port {PORT}
ListenAddress 127.0.0.1
HostKey {self.home}/hostkey
PidFile {self.home}/sshd.pid
AuthorizedKeysFile {self.home}/authorized_keys
StrictModes no
UsePAM no
PasswordAuthentication no
KbdInteractiveAuthentication no
PubkeyAuthentication yes
Subsystem sftp {sftp_server_path()}
""")
        self.launch()

    def launch(self):
        """設定ファイルと鍵が既にある sshd を起動する。ホスト鍵を作り直した後の再起動にも使う。"""
        cfg = os.path.join(self.home, "sshd_config")
        log = open(os.path.join(self.home, "sshd.log"), "a")
        self.proc = subprocess.Popen(["/usr/sbin/sshd", "-f", cfg, "-D", "-e"], stdout=log, stderr=log)
        # sshd に接続できるまで、最大で約5秒待つ。
        for _ in range(50):
            time.sleep(0.1)
            with socket_try() as ok:
                if ok:
                    return
        raise SystemExit(f"sshd を起動できませんでした。{self.home}/sshd.log を確認してください")

    def stop(self):
        if self.proc:
            self.proc.terminate()
            self.proc.wait(timeout=5)


class socket_try:
    def __enter__(self):
        import socket
        s = socket.socket()
        s.settimeout(0.2)
        try:
            s.connect(("127.0.0.1", PORT))
            return True
        except OSError:
            return False
        finally:
            s.close()

    def __exit__(self, *a):
        return False


class Engine:
    """`cian-server` を1つ起動し、stdin/stdout で要求を送る。読み取りは専用スレッドで行い、`select` は使わない。
    `readline` が複数の行をまとめてバッファに読み込むと、`select` では残りの行が届いていることを検知できないためである。"""

    def __init__(self, config_dir=None):
        import queue
        import threading
        exe = os.path.join(HERE, "target", "debug", "cian-server")
        if not os.path.exists(exe):
            raise SystemExit("エンジンがありません。先に `cargo build -p cian-server` を実行してください")
        env = dict(os.environ)
        if config_dir:
            # 設定のフォルダは、通常の起動と同じ `CIAN_CONFIG_DIR` で渡す。
            # `init.lua` に書いた接続先を読み込む処理も、一緒に確かめるためである。
            env["CIAN_CONFIG_DIR"] = config_dir
        self.p = subprocess.Popen([exe], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  text=True, bufsize=1, cwd=HERE, env=env)
        self.n = 0
        self.events = []
        self.replies = {}
        self.q = queue.Queue()
        self.dead = False

        def pump():
            for line in self.p.stdout:
                try:
                    self.q.put(json.loads(line))
                except json.JSONDecodeError:
                    pass
            self.dead = True

        threading.Thread(target=pump, daemon=True).start()

    def _take(self, secs):
        import queue
        try:
            return self.q.get(timeout=secs)
        except queue.Empty:
            return None

    def call(self, method, **params):
        self.n += 1
        want = self.n
        self.p.stdin.write(json.dumps({"id": want, "method": method, "params": params}) + "\n")
        self.p.stdin.flush()
        if want in self.replies:
            return self.replies.pop(want)
        while True:
            d = self._take(20)
            if d is None:
                raise RuntimeError(f"{method}: 20秒以内に返事が来ません")
            if "event" in d:
                self.events.append(d)
            elif d.get("id") == want:
                if "error" in d:
                    raise RuntimeError(f"{method}: {d['error']}")
                return d.get("ok")
            else:
                self.replies[d["id"]] = d.get("ok")

    def wait_event(self, name, secs=30.0):
        """`name` の通知を待って返す。既に届いて `self.events` にある通知を先に調べる。"""
        for d in list(self.events):
            if d.get("event") == name:
                self.events.remove(d)
                return d
        end = time.time() + secs
        while time.time() < end:
            d = self._take(0.3)
            if d is None:
                continue
            if "event" in d:
                if d["event"] == name:
                    return d
                self.events.append(d)
            elif "id" in d:
                self.replies[d["id"]] = d.get("ok")
        return None

    def connect(self, **params):
        """`connect` で操作番号を受け取り、`connected` の通知を待ってから `connectdone` でペインに取り込む。
        エンジンは接続を裏で進める。要求の処理の中で接続すると、相手が応答しない場合にウィンドウが 20 秒止まる。"""
        pane = params.get("pane", "left")
        started = self.call("connect", **params)
        if not started.get("connecting"):
            return started
        ev = self.wait_event("connected")
        if ev is None:
            raise RuntimeError("connect: 接続の結果の通知（connected）が来ません")
        if ev.get("need_password") or ev.get("error"):
            return ev
        return self.call("connectdone", pane=pane, op=started["op"])

    def wait_done(self, secs=15.0):
        """裏で進む転送の、完了の通知（`done`）を待つ。速い転送の通知は `call` が先に受け取っている
        ことがあるため、`self.events` にある通知を先に調べる。"""
        for d in self.events:
            if d.get("event") == "done":
                self.events.remove(d)
                return d
        end = time.time() + secs
        while time.time() < end:
            d = self._take(0.3)
            if d is None:
                continue
            if "event" in d:
                self.events.append(d)
                if d["event"] == "done":
                    self.events.remove(d)
                    return d
            elif "id" in d:
                self.replies[d["id"]] = d.get("ok")
        return None

    def close(self):
        try:
            self.p.stdin.close()
        except Exception:
            pass


class Rig:
    """試験の環境である。一時的な sshd・手元とサーバーのフォルダ・エンジンを用意し、失敗した項目の名前を bad に集める。"""

    def __init__(self):
        # 一時フォルダのパスは realpath で1つに決める。シンボリックリンクを含むと、サーバーが返すパスと一致しない。
        home = os.path.realpath(tempfile.mkdtemp(prefix="cian-remote-"))
        root = os.path.join(home, "root")
        local = os.path.join(home, "local")
        os.makedirs(os.path.join(root, "sub"))
        os.makedirs(local)
        open(os.path.join(root, "one.txt"), "w").write("one\n")
        open(os.path.join(root, "sub", "deep.txt"), "w").write("deep\n")
        open(os.path.join(local, "up.txt"), "w").write("x" * 5000)

        server = Server(home)
        server.start()

        # 鍵を書いた接続先を init.lua に用意する。ウィンドウ版の `:remote` と同じ手順で接続するためである。
        who = os.environ.get("USER") or os.environ.get("LOGNAME")
        conf = os.path.join(home, "config")
        os.makedirs(conf)
        other = os.path.join(home, "notmine")
        subprocess.run(["ssh-keygen", "-q", "-t", "ed25519", "-f", other, "-N", "", "-C", "nope"],
                       check=True, capture_output=True)
        with open(os.path.join(conf, "init.lua"), "w") as f:
            f.write(f"""cian.ssh({{
      hosts = {{
        {{ name = "loop", host = "127.0.0.1", port = {PORT}, users = {{
            {{ name = "{who}", key = "{server.key}" }},
            {{ name = "{who}", key = "{other}" }},
            "{who}",
        }} }},
      }},
    }})
    """)
        self.home, self.root, self.local, self.other, self.server = home, root, local, other, server
        self.host_keys = os.path.join(conf, "known_hosts")
        self.e = Engine(config_dir=conf)
        self.bad = []

    def check(self, name, got, want):
        """got と want が等しいかを表示する。違う場合は、両方の値を表示して失敗に数える。"""
        ok = got == want
        print(f"  {'ok' if ok else '✗ '} {name}")
        if not ok:
            print(f"       期待 {want!r}")
            print(f"       実際 {got!r}")
            self.bad.append(name)

    def here(self, *parts):
        """フォルダの中のファイル名を、名前の順に返す。サーバーのフォルダも手元にあるため、直接読める。"""
        return sorted(os.listdir(os.path.join(*parts)))

    def connect(self, pane, path):
        """ペイン pane を、試験用の鍵で一時的な sshd に接続し、path を開く。"""
        return self.e.connect(pane=pane, host="127.0.0.1", port=PORT,
                              user=os.environ.get("USER") or os.environ.get("LOGNAME"),
                              key=self.server.key, path=path)


def check_connect(rig: "Rig") -> None:
    """鍵での接続、リモートペインの場所の表示、`..` の位置、init.lua に書いた鍵での接続を確かめる。"""
    e, root, local, check, here, connect = rig.e, rig.root, rig.local, rig.check, rig.here, rig.connect
    print("鍵で接続する")
    e.call("list", pane="left", path=local)
    r = connect("right", root)
    check("接続してディレクトリが読める",
          sorted(x["name"] for x in r["pane"]["entries"] if not x.get("parent")),
          ["one.txt", "sub"])

    # ウィンドウ版の上部のパスの表示は `pane.remote` と `pane.remote_path` を使う。空の場合は、手元のパスが表示される。
    print("リモートペインに、接続先とパスが入っている")
    check("接続先が入っている", r["pane"]["remote"],
          f"{os.environ.get('USER') or os.environ.get('LOGNAME')}@127.0.0.1")
    check("リモートのパスが入っている", r["pane"]["remote_path"], root)
    v = e.call("remotelist", pane="right", path=os.path.join(root, "sub"))
    check("下のフォルダへ移ると、パスも変わる", v["pane"]["remote_path"], os.path.join(root, "sub"))
    e.call("remotelist", pane="right", path=root)

    # `..` は上のフォルダへ移るための行のため、並び順と隠しファイルの設定に関わらず先頭に置く。`/` では出さない。
    print("`..` は常に先頭")
    check("接続した直後に `..` が先頭", r["pane"]["entries"][0].get("parent"), True)
    check("カーソルは `..` の次", r["pane"]["cursor"], 1)
    e.call("sort", pane="right", key="name", reverse=True)
    v = e.call("remotelist", pane="right", path=root)
    check("逆順でも先頭", v["pane"]["entries"][0].get("parent"), True)
    e.call("sort", pane="right", key="name", reverse=False)
    e.call("hidden", pane="right")
    v = e.call("remotelist", pane="right", path=root)
    check("隠しファイルを消しても残る", v["pane"]["entries"][0].get("parent"), True)
    e.call("hidden", pane="right")
    v = e.call("remotelist", pane="right", path="/")
    check("`/` には無い", any(x.get("parent") for x in v["pane"]["entries"]), False)
    e.call("remotelist", pane="right", path=root)

    print("init.lua に書いた鍵で接続する（ウィンドウ版の :remote と同じ手順）")
    hosts = e.call("sshhosts")["hosts"]
    users = hosts[0]["users"]
    check("鍵のあるユーザーは、認証情報がある（stored）", [u["stored"] for u in users], [True, True, False])
    check("鍵のあるユーザーは、鍵で接続する（keyed）", [u["keyed"] for u in users], [True, True, False])
    # ウィンドウ版と同じく、パスワードを渡さずに接続する。
    keyed = e.connect(pane="right", preset_host=0, preset_user=0, path=root)
    check("パスワード無しで接続できる", keyed.get("need_password"), None)
    check("接続先の一覧が読める",
          sorted(x["name"] for x in keyed["pane"]["entries"] if not x.get("parent")),
          ["one.txt", "sub"])

    print("鍵を拒否された場合だけ、パスワードを求める")
    nope = e.connect(pane="right", preset_host=0, preset_user=1, path=root)
    check("拒否されると need_password になる", nope.get("need_password"), True)
    check("拒否された鍵のパスが分かる", nope.get("key"), rig.other)
    check("接続した扱いにしない", nope.get("pane"), None)
    # 後の試験は、右ペインが接続済みであることを前提にするため、接続し直す。
    connect("right", root)


def check_transfers(rig: "Rig") -> None:
    """手元とサーバーの間のアップロードとダウンロード、サーバーの中の移動を確かめる。"""
    e, root, local, check, here, connect = rig.e, rig.root, rig.local, rig.check, rig.here, rig.connect
    print("手元 → サーバー")
    e.call("copy", pane="left", paths=[os.path.join(local, "up.txt")])
    done = e.wait_done()
    check("転送の完了が通知される", (done or {}).get("ok"), 1)
    check("サーバーにファイルがある", "up.txt" in here(root), True)
    check("大きさも元と同じ", os.path.getsize(os.path.join(root, "up.txt")), 5000)

    print("サーバー → 手元")
    e.call("copy", pane="right", paths=[os.path.join(root, "one.txt")])
    e.wait_done()
    check("手元にファイルがある", "one.txt" in here(local), True)

    print("chmod")
    e.call("setmarks", pane="right", paths=[os.path.join(root, "one.txt")])
    e.call("chmod", pane="right", spec="600")
    check("権限が変わっている",
          oct(stat.S_IMODE(os.stat(os.path.join(root, "one.txt")).st_mode)), "0o600")

    print("サーバーの中での移動")
    e.call("setmarks", pane="right", paths=[os.path.join(root, "one.txt")])
    e.call("remoteop", pane="right", what="move", to=os.path.join(root, "sub"))
    check("移動先にファイルがある", "one.txt" in here(root, "sub"), True)
    check("元の場所からは消えている", "one.txt" not in here(root), True)

    print("サーバー → サーバー（同じホストのため、転送せずに rename する）")
    connect("left", os.path.join(root, "sub"))
    connect("right", root)
    r = e.call("move", pane="left", paths=[os.path.join(root, "sub", "one.txt")])
    check("rename で移動した", r.get("renamed"), 1)
    check("元の場所に戻っている", "one.txt" in here(root), True)

    print("フォルダごとアップロードする")
    tree = os.path.join(local, "proj")
    os.makedirs(os.path.join(tree, "src", "deep"))
    open(os.path.join(tree, "README.md"), "w").write("r")
    open(os.path.join(tree, "src", "main.rs"), "w").write("m")
    open(os.path.join(tree, "src", "deep", "x.rs"), "w").write("x")
    e.call("list", pane="left", path=local)
    e.call("setmarks", pane="left", paths=[tree])
    e.call("copy", pane="left")
    done = e.wait_done()
    check("3ファイルと数えている", (done or {}).get("ok"), 3)
    check("中のフォルダもサーバーにある",
          sorted(os.listdir(os.path.join(root, "proj", "src"))), ["deep", "main.rs"])
    check("最も深いフォルダのファイルもある", os.path.exists(os.path.join(root, "proj", "src", "deep", "x.rs")), True)

    print("転送前に中身を数える")
    plan = e.call("transferplan", paths=[tree])
    check("フォルダのファイル数", plan["files"], 3)
    check("バイト数も数えている", plan["bytes"] > 0, True)
    check("1行目がフォルダと分かる", plan["rows"][0]["is_dir"], True)

    print("フォルダごとダウンロードする")
    shutil.rmtree(tree)
    e.call("list", pane="left", path=local)
    # 右ペインの一覧は proj を作る前のものなので、読み直してからマークする。
    e.call("remotelist", pane="right", path=root)
    e.call("setmarks", pane="right", paths=[os.path.join(root, "proj")])
    e.call("copy", pane="right")
    e.wait_done()
    check("最も深いフォルダのファイルも手元にある",
          os.path.exists(os.path.join(local, "proj", "src", "deep", "x.rs")), True)


def check_relay_and_limit(rig: "Rig") -> None:
    """サーバーからサーバーへのコピーと、転送の速度の上限を確かめる。"""
    e, root, local, check, here, connect = rig.e, rig.root, rig.local, rig.check, rig.here, rig.connect
    print("サーバー → サーバー（コピーは、手元の一時ファイルを経由する）")
    # 両方のペインを接続し直す。前の試験が残した状態に結果が左右されないようにするためである。
    connect("left", os.path.join(root, "sub"))
    connect("right", root)
    r = e.call("copy", pane="right", paths=[os.path.join(root, "one.txt")])
    e.wait_done()
    check("コピー先にファイルがある", "one.txt" in here(root, "sub"), True)
    check("手元に一時ファイルが残っていない",
          [f for f in os.listdir(tempfile.gettempdir()) if f.startswith("cian-relay")], [])
    print("転送の速度の上限")
    big = os.path.join(local, "big.bin")
    open(big, "wb").write(b"x" * 400_000)
    e.call("list", pane="left", path=local)
    connect("right", root)
    e.call("limit", spec="200k")
    e.call("setmarks", pane="left", paths=[big])
    t0 = time.time()
    e.call("copy", pane="left")
    e.wait_done(30)
    slow = time.time() - t0
    e.call("limit", spec="off")
    os.remove(os.path.join(root, "big.bin"))
    e.call("setmarks", pane="left", paths=[big])
    t0 = time.time()
    e.call("copy", pane="left")
    e.wait_done(30)
    fast = time.time() - t0
    # 400KB を 200KB/s で送ると約2秒かかる。上限が無い場合は、同じパソコンの中の通信のため1秒もかからない。
    check("上限を付けると遅くなる", slow > 1.4 and slow > fast * 2,
          True)
    print(f"       上限あり {slow:.2f}s / なし {fast:.2f}s")


def check_edit(rig: "Rig") -> None:
    """サーバーのファイルを開いて保存し、サーバーの上でフォルダを作成・削除する。"""
    e, root, local, check, here, connect = rig.e, rig.root, rig.local, rig.check, rig.here, rig.connect
    print("サーバーのファイルを開いて保存する")
    # `remoteview` はカーソルの行を開くため、ウィンドウ版の `ask()` と同じ形でカーソルを送る。
    v = e.call("remotelist", pane="right", path=root)
    rows = [x["name"] for x in v["pane"]["entries"]]
    at = rows.index("one.txt")
    v = e.call("remoteview", pane="right", cursors={"left": 0, "right": at})
    local_copy = v.get("path")
    check("ダウンロードして開ける", bool(local_copy) and os.path.exists(local_copy), True)
    with open(local_copy, "w") as f:
        f.write("changed\n")
    e.call("remotesave", pane="right", path=local_copy)
    check("サーバーのファイルが変わっている", open(os.path.join(root, "one.txt")).read(), "changed\n")

    print("サーバーの上でフォルダを作成・削除する")
    e.call("remoteop", pane="right", what="mkdir", name="made")
    os.makedirs(os.path.join(root, "made", "inner"), exist_ok=True)
    open(os.path.join(root, "made", "inner", "f.txt"), "w").write("f")
    e.call("remotelist", pane="right", path=root)
    e.call("setmarks", pane="right", paths=[os.path.join(root, "made")])
    e.call("remoteop", pane="right", what="delete")
    check("フォルダが中身ごと消えている", os.path.exists(os.path.join(root, "made")), False)


def check_compare(rig: "Rig") -> None:
    """サーバーのファイルを一時ファイルにダウンロードして比較し、比較を閉じると一時ファイルを消すことを確かめる。"""
    e, root, local, check, here, connect = rig.e, rig.root, rig.local, rig.check, rig.here, rig.connect
    print("サーバーのファイルをダウンロードして比較する")
    # 試験用のサーバーのファイルは手元からも直接読めるため、一時ファイルがあるかを見て、ダウンロードしたことを確かめる。
    lv = e.call("list", pane="left", path=local)
    lrows = [x["name"] for x in (lv.get("pane") or lv)["entries"]]
    v = e.call("remotelist", pane="right", path=root)
    rrows = [x["name"] for x in (v.get("pane") or v)["entries"]]
    at = {"left": lrows.index("up.txt"), "right": rrows.index("one.txt")}
    r = e.call("twofiles", cursors=at)
    check("サーバーのファイルの中身が読める", r["right"]["lines"], ["changed"])
    # 一時フォルダの名前にはエンジンの pid が入る。別の cian の一時フォルダを数えないよう、pid で絞る。
    copies = glob.glob(os.path.join(tempfile.gettempdir(), f"cian-compare-{e.p.pid}", "*"))
    check("一時ファイルがある", len(copies) >= 1, True)

    # ビューアの上限（8MB）を超えるファイルは、ダウンロードしても開けないため、ダウンロードせずに断る。
    big = os.path.join(root, "big.bin")
    with open(big, "wb") as f:
        f.write(b"x" * (9 * 1024 * 1024))
    v = e.call("remotelist", pane="right", path=root)
    rrows = [x["name"] for x in (v.get("pane") or v)["entries"]]
    before = len(glob.glob(os.path.join(tempfile.gettempdir(), f"cian-compare-{e.p.pid}", "*")))
    try:
        e.call("twofiles", cursors={"left": lrows.index("up.txt"),
                                    "right": rrows.index("big.bin")})
        check("8MB を超えるファイルは断る", "断られませんでした", "断る")
    except Exception as err:  # noqa: BLE001 — 断り文句そのものを見る
        check("8MB を超えるファイルは断る", "8MB" in str(err), True)
    after = len(glob.glob(os.path.join(tempfile.gettempdir(), f"cian-compare-{e.p.pid}", "*")))
    check("断った場合は、一時ファイルを作らない", after, before)

    # 次の比較を始めると、前の比較の一時ファイルが消えることを確かめる。
    # 同じファイルでは、作り直した一時ファイルと区別できないため、別のファイルで比較する。
    open(os.path.join(root, "two.txt"), "w").write("two\n")
    v = e.call("remotelist", pane="right", path=root)
    rrows = [x["name"] for x in (v.get("pane") or v)["entries"]]
    e.call("twofiles", cursors={"left": lrows.index("up.txt"),
                                "right": rrows.index("one.txt")})
    first = set(glob.glob(os.path.join(tempfile.gettempdir(), f"cian-compare-{e.p.pid}", "*")))
    check("1回目の比較の一時ファイルがある", any("one.txt" in p for p in first), True)
    e.call("compare", cursors={"left": lrows.index("up.txt"),
                               "right": rrows.index("two.txt")})
    after = set(glob.glob(os.path.join(tempfile.gettempdir(), f"cian-compare-{e.p.pid}", "*")))
    check("2回目の比較で、1回目の一時ファイルが消える", any("one.txt" in p for p in after), False)

    # 比較を閉じると、一時ファイルをすべて消すことを確かめる。
    e.call("dropfetched")
    check("比較を閉じると、一時ファイルが消える",
          glob.glob(os.path.join(tempfile.gettempdir(), f"cian-compare-{e.p.pid}", "*")), [])


def refused(e, method, **params):
    """要求 method が断られた理由の文を返す。断られずに返事が来た場合は、返事を文字列にして返す。"""
    try:
        return str(e.call(method, **params))
    except RuntimeError as why:
        return str(why)


def check_host_key(rig: "Rig") -> None:
    """ホスト鍵の記録と照合を確かめる。鍵を作り直した sshd に、転送・一覧・接続のどれも通らず、認めた後だけ接続できる。"""
    e, root, check = rig.e, rig.root, rig.check
    own = os.path.expanduser("~/.ssh/known_hosts")
    before = os.stat(own).st_mtime_ns if os.path.exists(own) else None
    print("ホスト鍵を記録して照合する")
    first = open(rig.host_keys, encoding="utf-8").read()
    check("何度接続しても、記録は1行である", len(first.splitlines()), 1)

    rig.server.stop()
    rig.server.new_host_key()
    rig.server.launch()
    said = refused(e, "remotelist", pane="right", path=root)
    check("接続中のペインの一覧も、鍵が変わると止まる", "ホスト鍵が記録と違う" in said, True)
    e.call("list", pane="left", path=rig.local)
    said = refused(e, "remoteop", pane="right", what="mkdir", name="never")
    check("サーバーを変える操作も止まる", "ホスト鍵が記録と違う" in said, True)
    check("止まった操作は、サーバーに何も作らない", "never" in rig.here(root), False)

    nope = rig.connect("right", root)
    k = nope.get("host_key") or {}
    check("接続先と、2つの鍵の指紋が届く",
          [k.get("host"), k.get("port"), len(k.get("recorded", [])), "SHA256:" in k.get("now", "")],
          ["127.0.0.1", PORT, 1, True])
    check("画面を持たない前端のために、理由の文も届く", bool(nope.get("error")), True)
    check("認めるまで、記録は変わらない", open(rig.host_keys, encoding="utf-8").read(), first)
    e.call("hostkeyaccept", host=k["host"], port=k["port"], key=k["key"])
    check("認めた後は接続できる", "pane" in rig.connect("right", root), True)
    second = open(rig.host_keys, encoding="utf-8").read()
    check("記録が新しい鍵に置き換わる", [len(second.splitlines()), second != first], [1, True])

    with open(rig.host_keys, "a", encoding="utf-8") as f:
        f.write("壊れた行\n")
    why = rig.connect("right", root).get("error") or ""
    check("記録が壊れていると、照合を省かずに理由を言って止まる", "2 行目" in why, True)
    after = os.stat(own).st_mtime_ns if os.path.exists(own) else None
    check("~/.ssh/known_hosts は変わらない", after, before)


def cannot_run():
    """試験を実行できない場合は理由の文字列を、実行できる場合は None を返す。verify.py が「飛ばす」の表示に使う。"""
    if sftp_server_path() is None or not os.path.exists("/usr/sbin/sshd"):
        return "sshd か sftp-server がありません（Windows では実行できません）"
    return None


def main():
    why = cannot_run()
    if why:
        print(f"リモートの試験を実行せずに終わります。{why}")
        return 0
    keep = "--keep" in sys.argv
    rig = Rig()
    try:
        for step in (check_connect, check_transfers, check_relay_and_limit, check_edit, check_compare,
                     check_host_key):
            step(rig)
    finally:
        rig.e.close()
        if keep:
            print(f"\nサーバーを残しました: {rig.home}（鍵 {rig.server.key}、ポート {PORT}）")
        else:
            rig.server.stop()
            shutil.rmtree(rig.home, ignore_errors=True)

    bad = rig.bad
    print("=" * 72)
    if bad:
        print(f"  リモートの試験が {len(bad)} 件失敗しました: {', '.join(bad)}")
        print("=" * 72)
        return 1
    print("  リモートの試験は、すべて合格しました")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    sys.exit(main())
