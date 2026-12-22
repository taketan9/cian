#!/usr/bin/env python3
"""リモート（SFTP）を、**本物のサーバ相手に**通す。

## なぜこれがあるか

リモートペインは 2026-08 に入ったのに、**一度も動かして確かめて
いなかった**。理由はずっと同じである。「手元に SFTP サーバが無い」。その間に入った
コードは全部「書いたが通していない」で、ロードマップにもそう書いてあった。

無かったのはサーバではなく、**立て方の発想**だった。macOS にも Linux にも
`sshd` と `sftp-server` は最初から入っていて、**管理者権限なしで**自分専用の
ものを高いポートに立てられる。ここでやっているのはそれだけ:

  * 使い捨てのホスト鍵と client 鍵を作る
  * `127.0.0.1:2222` だけを listen する `sshd_config` を書く
  * `/usr/sbin/sshd` を自分の権限で起動する
  * `cian-server` を繋いで、実際にファイルが動いたかを**サーバ側の実体で**見る

これを立てた日に、**素通りしていた不具合が1つ出た。** ローカルペインから
リモートペインへの `c` が、ローカルにコピーして「1件コピーしました」と言って
いた。リモートペインの `cwd` は接続前のディレクトリのままなので、行き先が
手元の適当な場所になっていた。画面には何も出ない。

## 使い方

    python3 scripts/remote.py           # 立てて、通して、片付ける
    python3 scripts/remote.py --keep    # 終わってもサーバを残す（自分で叩く用）

Windows では動かない（`sftp-server` が無い）。**CI の3-OS には入れていない**。
Windows で必ず落ちる検査は、落ちても誰も見なくなる。
"""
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
    """A port nobody is on.

    **Fixed at 2222 first, and a leftover sshd from the previous run held it.**
    The check saw the port answer, decided the server was up, and then failed
    to authenticate — against *the old server*, with the new run's key. The
    error said "the key was refused", which was true and pointed nowhere near
    the cause.
    """
    import socket
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


PORT = free_port()
SFTP_SERVER = "/usr/libexec/sftp-server"      # macOS
SFTP_SERVER_LINUX = "/usr/lib/openssh/sftp-server"


def sftp_server_path():
    for p in (SFTP_SERVER, SFTP_SERVER_LINUX, "/usr/libexec/openssh/sftp-server"):
        if os.path.exists(p):
            return p
    return None


class Server:
    """自分の権限で立てた sshd。127.0.0.1 だけを聴く。"""

    def __init__(self, home):
        self.home = home
        self.proc = None
        self.key = os.path.join(home, "id")

    def start(self):
        run = lambda *a: subprocess.run(a, check=True, capture_output=True)
        run("ssh-keygen", "-q", "-t", "ed25519", "-f", os.path.join(self.home, "hostkey"), "-N", "", "-C", "host")
        run("ssh-keygen", "-q", "-t", "ed25519", "-f", self.key, "-N", "", "-C", "client")
        shutil.copy(self.key + ".pub", os.path.join(self.home, "authorized_keys"))
        for f in ("hostkey", "id", "authorized_keys"):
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
        log = open(os.path.join(self.home, "sshd.log"), "w")
        self.proc = subprocess.Popen(["/usr/sbin/sshd", "-f", cfg, "-D", "-e"], stdout=log, stderr=log)
        # 立ち上がるまで待つ。固定の sleep ではなく、実際に繋がるまで。
        for _ in range(50):
            time.sleep(0.1)
            with socket_try() as ok:
                if ok:
                    return
        raise SystemExit(f"sshd が立ちませんでした: {self.home}/sshd.log")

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
    """`cian-server` を1本、stdin/stdout で叩く。

    **読み取りは専用スレッドで、`select` は使わない。** select で待つと
    いて、転送は成功しているのに `done` が来ない。と3回報告した。届いていた。
    Python の `readline` はバッファで読むので、`call` が返事を読んだときに次の
    行まで一緒に取り込んでいて、その行はもうカーネルには無い。`select` は
    「読むものは無い」と答え、こちらは「エンジンが何も返さない」と読んだ。

    **ツールの報告が観測を隠した。** エンジンを直しにいくところだった。
    """

    def __init__(self, config_dir=None):
        import queue
        import threading
        exe = os.path.join(HERE, "target", "debug", "cian-server")
        if not os.path.exists(exe):
            raise SystemExit("先に `cargo build -p cian-server` を")
        env = dict(os.environ)
        if config_dir:
            # `init.lua` のパスは本物と同じもの（`CIAN_CONFIG_DIR`）。設定から
            # 引いた接続を確かめるのに、設定を読まない経路を作ってはいけない。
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
                raise RuntimeError(f"{method}: 返事がありません")
            if "event" in d:
                self.events.append(d)
            elif d.get("id") == want:
                if "error" in d:
                    raise RuntimeError(f"{method}: {d['error']}")
                return d.get("ok")
            else:
                self.replies[d["id"]] = d.get("ok")

    def wait_event(self, name, secs=30.0):
        """`name` の通知を待つ。貯まっている分を先に見る。"""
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
        """接続は裏で進む（所見 S4）。通知を待ってから取り込む。

        **エンジンは要求を1本ずつ処理する。** 握手を要求の処理の中でやると、
        応答しない相手に当たったときウィンドウ全体が 20 秒止まる。要求は操作番号を
        すぐ返し、繋がったら `connected` の通知が来て、`connectdone` が
        ペインに入れる。ウィンドウ版も同じ順で呼ぶ。
        """
        pane = params.get("pane", "left")
        started = self.call("connect", **params)
        if not started.get("connecting"):
            return started
        ev = self.wait_event("connected")
        if ev is None:
            raise RuntimeError("connect: 接続の通知が来ません")
        if ev.get("need_password") or ev.get("error"):
            return ev
        return self.call("connectdone", pane=pane, op=started["op"])

    def wait_done(self, secs=15.0):
        """転送は worker で走る。`done` が来るまで待つ。

        先に貯まっている分を見てから待つ。速い転送は、次の要求の返事を待って
        いる間に終わっていて、`call` がもう拾っている。
        """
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
    """検査の足場である。自分専用の sshd・手元とサーバのフォルダ・エンジン・失敗した検査の名前を持つ。"""

    def __init__(self):
        # 一時フォルダは realpath で解決する。同じ場所に2つの書き方があると、サーバが返すパスとマークが合わないためである。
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

        # init.lua に鍵を書いた接続を足場に用意する。ウィンドウ版の `:remote` が使う経路を通すためである。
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
        self.e = Engine(config_dir=conf)
        self.bad = []

    def check(self, name, got, want):
        """got と want が等しいかを表示する。違う場合は、期待と実際を表示して失敗に数える。"""
        ok = got == want
        print(f"  {'ok' if ok else '✗ '} {name}")
        if not ok:
            print(f"       期待 {want!r}")
            print(f"       実際 {got!r}")
            self.bad.append(name)

    def here(self, *parts):
        """手元から見たフォルダの中身を、名前の順に返す。"""
        return sorted(os.listdir(os.path.join(*parts)))

    def connect(self, pane, path):
        """ペイン pane を、足場の鍵で自分専用の sshd に繋ぎ、path を開く。"""
        return self.e.connect(pane=pane, host="127.0.0.1", port=PORT,
                              user=os.environ.get("USER") or os.environ.get("LOGNAME"),
                              key=self.server.key, path=path)


def check_connect(rig: "Rig") -> None:
    """鍵で入り、リモートペインが場所を名乗ること、`..` が先頭にあること、設定の鍵で入れることを確かめる。"""
    e, root, local, check, here, connect = rig.e, rig.root, rig.local, rig.check, rig.here, rig.connect
    print("鍵で入る")
    e.call("list", pane="left", path=local)
    r = connect("right", root)
    check("接続してディレクトリが読める",
          sorted(x["name"] for x in r["pane"]["entries"] if not x.get("parent")),
          ["one.txt", "sub"])

    # ウィンドウ版のパンくずは `pane.remote` と `pane.remote_path` を読む。空の場合は、リモートペインに手元のパスが出る。
    print("リモートペインは、自分が今どこを見ているかを言う")
    check("接続先を名乗る", r["pane"]["remote"],
          f"{os.environ.get('USER') or os.environ.get('LOGNAME')}@127.0.0.1")
    check("リモートのパスを名乗る", r["pane"]["remote_path"], root)
    v = e.call("remotelist", pane="right", path=os.path.join(root, "sub"))
    check("降りたらパスも付いてくる", v["pane"]["remote_path"], os.path.join(root, "sub"))
    e.call("remotelist", pane="right", path=root)

    # `..` は行ではなく移動の手段のため、並び順と隠しファイルの設定に関わらず先頭に置く。`/` では出さない。
    print("`..` は常に先頭")
    check("繋いだ直後に `..` が先頭", r["pane"]["entries"][0].get("parent"), True)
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

    print("設定に書いた鍵で入る（ウィンドウ版の :remote の経路）")
    hosts = e.call("sshhosts")["hosts"]
    users = hosts[0]["users"]
    check("鍵のユーザは「入る物がある」", [u["stored"] for u in users], [True, True, False])
    check("鍵と保存パスワードを取り違えない", [u["keyed"] for u in users], [True, True, False])
    # ウィンドウ版と同じく、パスワードを渡さずに繋ぐ。変数 r は後の検査が読むため、別の変数に受ける。
    keyed = e.connect(pane="right", preset_host=0, preset_user=0, path=root)
    check("パスワード無しで繋がる", keyed.get("need_password"), None)
    check("繋いだ先が読める",
          sorted(x["name"] for x in keyed["pane"]["entries"] if not x.get("parent")),
          ["one.txt", "sub"])

    print("鍵が断られたときだけパスワードを聞く")
    nope = e.connect(pane="right", preset_host=0, preset_user=1, path=root)
    check("断られたら need_password", nope.get("need_password"), True)
    check("どの鍵かを言う", nope.get("key"), rig.other)
    check("繋いだことにはしない", nope.get("pane"), None)
    # 後の検査は右ペインが繋がっている前提のため、繋ぎ直す。
    connect("right", root)


def check_transfers(rig: "Rig") -> None:
    """手元とサーバの間で、ファイルとフォルダを送り、降ろし、サーバの中で移す。"""
    e, root, local, check, here, connect = rig.e, rig.root, rig.local, rig.check, rig.here, rig.connect
    print("ローカル → サーバ")
    e.call("copy", pane="left", paths=[os.path.join(local, "up.txt")])
    done = e.wait_done()
    check("転送が done を出す", (done or {}).get("ok"), 1)
    check("サーバ側に届いている", "up.txt" in here(root), True)
    check("中身も届いている", os.path.getsize(os.path.join(root, "up.txt")), 5000)

    print("サーバ → ローカル")
    e.call("copy", pane="right", paths=[os.path.join(root, "one.txt")])
    e.wait_done()
    check("手元に降りている", "one.txt" in here(local), True)

    print("chmod")
    e.call("setmarks", pane="right", paths=[os.path.join(root, "one.txt")])
    e.call("chmod", pane="right", spec="600")
    check("モードが変わっている",
          oct(stat.S_IMODE(os.stat(os.path.join(root, "one.txt")).st_mode)), "0o600")

    print("サーバ内の移動")
    e.call("setmarks", pane="right", paths=[os.path.join(root, "one.txt")])
    e.call("remoteop", pane="right", what="move", to=os.path.join(root, "sub"))
    check("移った", "one.txt" in here(root, "sub"), True)
    check("元から消えた", "one.txt" not in here(root), True)

    print("サーバ → サーバ（同一ホスト = rename）")
    connect("left", os.path.join(root, "sub"))
    connect("right", root)
    r = e.call("move", pane="left", paths=[os.path.join(root, "sub", "one.txt")])
    check("rename で済ませた", r.get("renamed"), 1)
    check("戻ってきた", "one.txt" in here(root), True)

    print("ディレクトリごと送る")
    tree = os.path.join(local, "proj")
    os.makedirs(os.path.join(tree, "src", "deep"))
    open(os.path.join(tree, "README.md"), "w").write("r")
    open(os.path.join(tree, "src", "main.rs"), "w").write("m")
    open(os.path.join(tree, "src", "deep", "x.rs"), "w").write("x")
    e.call("list", pane="left", path=local)
    e.call("setmarks", pane="left", paths=[tree])
    e.call("copy", pane="left")
    done = e.wait_done()
    check("3ファイルとして数えた", (done or {}).get("ok"), 3)
    check("階層ごと届いている",
          sorted(os.listdir(os.path.join(root, "proj", "src"))), ["deep", "main.rs"])
    check("一番深いところも", os.path.exists(os.path.join(root, "proj", "src", "deep", "x.rs")), True)

    print("転送前に中身を数える")
    plan = e.call("transferplan", paths=[tree])
    check("フォルダのファイル数", plan["files"], 3)
    check("バイト数も出る", plan["bytes"] > 0, True)
    check("行ごとにも出る", plan["rows"][0]["is_dir"], True)

    print("ディレクトリごと降ろす")
    shutil.rmtree(tree)
    e.call("list", pane="left", path=local)
    # 右ペインは proj を作る前の一覧を持つため、読み直してからマークする。
    e.call("remotelist", pane="right", path=root)
    e.call("setmarks", pane="right", paths=[os.path.join(root, "proj")])
    e.call("copy", pane="right")
    e.wait_done()
    check("階層ごと降りている",
          os.path.exists(os.path.join(local, "proj", "src", "deep", "x.rs")), True)


def check_relay_and_limit(rig: "Rig") -> None:
    """サーバからサーバへの中継と、転送の速度の上限を確かめる。"""
    e, root, local, check, here, connect = rig.e, rig.root, rig.local, rig.check, rig.here, rig.connect
    print("サーバ → サーバ（コピーは中継）")
    # 両ペインを繋ぎ直す。前の検査が残した状態に頼ると、検査の結果が実行のたびに変わるためである。
    connect("left", os.path.join(root, "sub"))
    connect("right", root)
    r = e.call("copy", pane="right", paths=[os.path.join(root, "one.txt")])
    e.wait_done()
    check("中継で届いた", "one.txt" in here(root, "sub"), True)
    check("一時ファイルを残していない",
          [f for f in os.listdir(tempfile.gettempdir()) if f.startswith("cian-relay")], [])
    print("転送レートの上限")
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
    # 400KB を 200KB/s で送ると約2秒かかる。上限が無い場合は、ループバックのため一瞬で終わる。
    check("上限が実際に適用されている", slow > 1.4 and slow > fast * 2,
          True)
    print(f"       上限あり {slow:.2f}s / なし {fast:.2f}s")


def check_edit(rig: "Rig") -> None:
    """サーバのファイルを開いて書き戻し、サーバの上で作成・削除する。"""
    e, root, local, check, here, connect = rig.e, rig.root, rig.local, rig.check, rig.here, rig.connect
    print("リモートのファイルを開いて書き戻す")
    # `remoteview` はカーソルの行を開くため、ウィンドウ版の `ask()` と同じ形でカーソルを送る。
    v = e.call("remotelist", pane="right", path=root)
    rows = [x["name"] for x in v["pane"]["entries"]]
    at = rows.index("one.txt")
    v = e.call("remoteview", pane="right", cursors={"left": 0, "right": at})
    local_copy = v.get("path")
    check("落として開けた", bool(local_copy) and os.path.exists(local_copy), True)
    with open(local_copy, "w") as f:
        f.write("changed\n")
    e.call("remotesave", pane="right", path=local_copy)
    check("サーバに書き戻った", open(os.path.join(root, "one.txt")).read(), "changed\n")

    print("リモートの作成・改名・削除")
    e.call("remoteop", pane="right", what="mkdir", name="made")
    os.makedirs(os.path.join(root, "made", "inner"), exist_ok=True)
    open(os.path.join(root, "made", "inner", "f.txt"), "w").write("f")
    e.call("remotelist", pane="right", path=root)
    e.call("setmarks", pane="right", paths=[os.path.join(root, "made")])
    e.call("remoteop", pane="right", what="delete")
    check("中身ごと消えた", os.path.exists(os.path.join(root, "made")), False)


def check_compare(rig: "Rig") -> None:
    """サーバのファイルを一時ファイルに落として比べ、比べ終えたら一時ファイルを消すことを確かめる。"""
    e, root, local, check, here, connect = rig.e, rig.root, rig.local, rig.check, rig.here, rig.connect
    print("サーバのファイルを落として比べる")
    # サーバのファイルは一時ファイルに落としてから比べる。手元のサーバではパスが両側に在るため、落とした複製が在るかで確かめる。
    lv = e.call("list", pane="left", path=local)
    lrows = [x["name"] for x in (lv.get("pane") or lv)["entries"]]
    v = e.call("remotelist", pane="right", path=root)
    rrows = [x["name"] for x in (v.get("pane") or v)["entries"]]
    at = {"left": lrows.index("up.txt"), "right": rrows.index("one.txt")}
    r = e.call("twofiles", cursors=at)
    check("サーバ側の中身が読めた", r["right"]["lines"], ["changed"])
    # remote.py が起動したエンジンの一時フォルダだけを見る。別の cian の一時フォルダを数えないためである。
    copies = glob.glob(os.path.join(tempfile.gettempdir(), f"cian-compare-{e.p.pid}", "*"))
    check("落とした複製が在る", len(copies) >= 1, True)

    # エディタの上限（8MB）を超えるファイルは、落とさずに断る。落としても開けないためである。
    big = os.path.join(root, "big.bin")
    with open(big, "wb") as f:
        f.write(b"x" * (9 * 1024 * 1024))
    v = e.call("remotelist", pane="right", path=root)
    rrows = [x["name"] for x in (v.get("pane") or v)["entries"]]
    before = len(glob.glob(os.path.join(tempfile.gettempdir(), f"cian-compare-{e.p.pid}", "*")))
    try:
        e.call("twofiles", cursors={"left": lrows.index("up.txt"),
                                    "right": rrows.index("big.bin")})
        check("8MB を超えるものは断る", "通ってしまった", "断る")
    except Exception as err:  # noqa: BLE001 — 断り文句そのものを見る
        check("8MB を超えるものは断る", "8MB" in str(err), True)
    after = len(glob.glob(os.path.join(tempfile.gettempdir(), f"cian-compare-{e.p.pid}", "*")))
    check("断ったなら落としていない", after, before)

    # 次の比較を始めた時点で、前の比較の複製が消えることを確かめる。同じ名前で落ち直さないよう、別のファイルで比べる。
    open(os.path.join(root, "two.txt"), "w").write("two\n")
    v = e.call("remotelist", pane="right", path=root)
    rrows = [x["name"] for x in (v.get("pane") or v)["entries"]]
    e.call("twofiles", cursors={"left": lrows.index("up.txt"),
                                "right": rrows.index("one.txt")})
    first = set(glob.glob(os.path.join(tempfile.gettempdir(), f"cian-compare-{e.p.pid}", "*")))
    check("一つ目の複製が在る", any("one.txt" in p for p in first), True)
    e.call("compare", cursors={"left": lrows.index("up.txt"),
                               "right": rrows.index("two.txt")})
    after = set(glob.glob(os.path.join(tempfile.gettempdir(), f"cian-compare-{e.p.pid}", "*")))
    check("次の比較で前の複製が消えている", any("one.txt" in p for p in after), False)

    # 比較を閉じたら、大きさに関わらず複製を消す。
    e.call("dropfetched")
    check("閉じたら複製が消える",
          glob.glob(os.path.join(tempfile.gettempdir(), f"cian-compare-{e.p.pid}", "*")), [])


def main():
    if sftp_server_path() is None or not os.path.exists("/usr/sbin/sshd"):
        print("sshd / sftp-server がありません（Windows ではこの検査は動きません）")
        return 0
    keep = "--keep" in sys.argv
    rig = Rig()
    try:
        for step in (check_connect, check_transfers, check_relay_and_limit, check_edit, check_compare):
            step(rig)
    finally:
        rig.e.close()
        if keep:
            print(f"\nサーバは残してあります: {rig.home}（鍵 {rig.server.key}、ポート {PORT}）")
        else:
            rig.server.stop()
            shutil.rmtree(rig.home, ignore_errors=True)

    bad = rig.bad
    print("=" * 72)
    if bad:
        print(f"  リモートで {len(bad)} 件落ちています: {', '.join(bad)}")
        print("=" * 72)
        return 1
    print("  リモートは本物のサーバ相手に通っています")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    sys.exit(main())
