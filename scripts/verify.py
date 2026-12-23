#!/usr/bin/env python3
"""必要なものを準備してから、scripts/ の検査と実際に動かす試験を順に実行し、失敗した段と実行できなかった段を最後に表示する。
使い方は `verify.py [--list|--prepare|--self-test|名前の一部]` である。分類していない scripts/*.py があると失敗する。
"""

from __future__ import annotations

import argparse
import os
import unicodedata
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VENV = Path.home() / ".cache" / "cian-tui-env"
MOCK = Path.home() / ".cache" / "cian-mock"
LOGS = Path.home() / ".cache" / "cian-verify"

# ソースと文書を読んで調べる検査である。②の段階で、引数を付けずに実行する。
GATES = {
    "audit.py": "使われていないコード・重複・名前の不統一の候補が増えていないか",
    "claudemd.py": "CLAUDE.md の規則の表に書いた検査が実在するか",
    "comments.py": "ソースのコメントの指摘が、ファイルごとの上限より増えていないか",
    "configcover.py": "エンジンが送る init.lua の設定を、ウィンドウ版が読んでいるか",
    "deadline.py": "時間の上限が無い待ちが増えていないか",
    "designdoc.py": "設計書に書いた関数・パス・リンクが実在するか",
    "i18n.py": "画面の文言に、日本語と英語の両方があるか",
    "keycover.py": "ヘルプに書いたキーを、drive.js が入力しているか",
    "kotoba.py": "画面の文言・文書・コメントが、言葉の決まりに従っているか",
    "names.py": "両前端が、同じ機能を同じコマンド名で受け付けるか",
    "parity.py": "両前端が、同じ機能を同じ言葉で表示しているか",
    "protocol.py": "エンジン・ウィンドウ版・設計書の、方法と通知の名前が一致するか",
    "requests.py": "記録ファイルに書いた依頼が、いまも満たされているか",
    "sizes.py": "3,000行を超えるファイル・100行を超える関数・10行以上の重複が増えていないか",
    "settingscover.py": "init.lua の設定を設定画面で変更できるか、変更する場所を表示しているか",
    "unreached.py": "手元で確かめられなかった項目が、版ごとに書いてあるか",
    "widths.py": "画面の幅を文字数で測っている箇所が無いか（日本語で桁がずれます）",
}

# 検査ではないスクリプトと、何をするものかの説明である。
NOT_A_CHECK = {
    "append_before_tests.py": "Rust のファイルの、テストモジュールの前にコードを足すツールです",
    "comment_review.py": "comments.py が読み込む、コメントの判定の部品です",
    "fetch-vim.py": "同梱する vim をダウンロードするツールです",
    "guisrc.py": "検査が読む、ウィンドウ版の画面のファイルの一覧を返す部品です",
    "release-asset.py": "公開済みの Release に資材を足すツールです",
    "verify.py": "このツールそのものです",
}

# 引数に資材を渡す必要があり、verify.py では実行しない検査である。
NEEDS_ARG = {
    "buildstamp.py": "資材の版と SHA を確かめる検査です。引数に資材を渡します。"
                     "CI が、資材を作った直後に実行します",
    "winstart.py": "Windows の exe が、再頒布可能パッケージ無しで起動するかを調べる検査です。"
                   "引数に exe を渡します。CI が、資材を上げる前に実行します",
}

# cian を実際に動かして確かめる試験である。③の段階で実行する。
HARNESS = {
    "tui-drive.py": "端末版を pty で起動し、キーとクリックを送って確かめます",
    "sweep.py": "端末版のコマンドを1つずつ実行します",
    "inject.py": "返事に時間のかかる要求を送り、エンジンが止まらないことを確かめます",
    "states.py": "状態を2つずつ組み合わせ、通知なしに消える状態を探します",
    "remote.py": "一時的な sshd を起動し、SFTP の操作を確かめます",
}

# 手元では確かめられない項目の一覧で、verify.py が毎回最後に表示する。
# 詳しい説明は `docs/verify-plan.ja.md` にある。
UNREACHED = [
    ("会社の環境", "社内の経路・共有フォルダ・権限。仮想環境の Windows では再現できません"),
    ("配布する資材の版の表示", "CI の成果物に `scripts/buildstamp.py <資材>` を実行します"),
    ("見た目の良し悪し", "利用者が画像を見て判断します。改修した後は、画面を撮って渡します"),
]


def w(s: str) -> int:
    """文字列 s が端末で占める桁数を返す。字数で測ると日本語の行で列がずれるためである。"""
    return sum(2 if unicodedata.east_asian_width(c) in "WF" else 1 for c in s)


def pad(s: str, n: int) -> str:
    """文字列 s の右に空白を足して n 桁に揃える。n 桁より長い場合は、切らずにそのまま返す。"""
    return s + " " * max(0, n - w(s))


class Step:
    def __init__(self, name, what, cmd, timeout=600, env=None, note="", when=None):
        self.name, self.what, self.cmd = name, what, cmd
        self.timeout, self.env, self.note = timeout, env or {}, note
        # `when` は、実行できない場合に理由の文字列を返す関数である。
        # 理由が返った段は実行せず、「飛ばす」と理由を表示する。
        self.when = when
        self.rc = None
        self.took = 0.0
        self.log: Path | None = None


def unclassified() -> list[str]:
    """GATES・NOT_A_CHECK・NEEDS_ARG・HARNESS のどれにも書いていない `scripts/*.py` を返す。"""
    known = set(GATES) | set(NOT_A_CHECK) | set(NEEDS_ARG) | set(HARNESS)
    return [p.name for p in sorted((ROOT / "scripts").glob("*.py")) if p.name not in known]


def run(step: Step) -> bool:
    """1段を実行し、成功したかを返す。出力は ~/.cache/cian-verify の記録ファイルに書く。"""
    LOGS.mkdir(parents=True, exist_ok=True)
    step.log = LOGS / (step.name.replace("/", "_").replace(" ", "_") + ".log")
    env = dict(os.environ)
    env.update(step.env)
    at = time.time()
    with open(step.log, "w", encoding="utf-8") as f:
        f.write(f"$ {' '.join(step.cmd)}\n\n")
        f.flush()
        try:
            step.rc = subprocess.call(step.cmd, cwd=ROOT, stdout=f, stderr=subprocess.STDOUT,
                                      env=env, timeout=step.timeout)
        except subprocess.TimeoutExpired:
            step.rc = None  # 時間切れ
            sweep_leftovers()
    step.took = time.time() - at
    return step.rc == 0


def sweep_leftovers() -> None:
    """時間切れの後に残った、ROOT の作業ツリーの Electron・エンジン・端末版を終了させる。
    試験のスクリプトが起動した孫プロセスは、`subprocess` の時間切れでは終了しないためである。"""
    for one in (f"{ROOT}/gui/node_modules/[e]lectron",
                f"{ROOT}/target/debug/[c]ian-server",
                f"{ROOT}/target/debug/[c]ian-tui"):
        subprocess.call(f'pkill -f "{one}"', shell=True)


def mark(step: Step) -> str:
    if step.rc == 0:
        return "ok"
    if step.rc is None:
        return "時間切れ"
    return "✗ "


def ollama_here() -> str | None:
    """Ollama に接続できれば None を、できなければ理由の文字列を返す。"""
    import urllib.error
    import urllib.request

    try:
        urllib.request.urlopen("http://localhost:11434/api/tags", timeout=3).read(1)
        return None
    except (OSError, urllib.error.URLError):
        return "Ollama が応答しません。`ollama serve` を実行してください"


def script(name: str):
    """scripts/ のファイルをモジュールとして読み込んで返す。"""
    import importlib.util

    spec = importlib.util.spec_from_file_location(name, ROOT / "scripts" / f"{name}.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def git_head() -> str:
    out = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT,
                         capture_output=True, text=True)
    return out.stdout.strip() if out.returncode == 0 else "?"


def stale_stamps() -> list[str]:
    """target/debug の実行ファイルが、いまの HEAD からビルドしたものかを調べ、違うものの説明を返す。`-dirty` は許す。
    古い実行ファイルを使うと、変更した部分を確かめないまま全部の段が合格するためである。"""
    mod = script("buildstamp")
    head, out = git_head(), []
    for name in ("cian-tui", "cian-server"):
        at = ROOT / "target" / "debug" / name
        if not at.exists():
            out.append(f"{name} がビルドされていません")
            continue
        stamps = mod.baked(str(at))
        shas = {s.rstrip(")").rsplit("(", 1)[-1].removesuffix("-dirty") for s in stamps if "(" in s}
        if head not in shas:
            out.append(f"{name} の SHA が {'/'.join(sorted(shas)) or '不明'} です（HEAD は {head}）")
    return out


def prepare(quiet=False) -> list[str]:
    """検査と試験に必要なものを準備し、準備できなかったものの説明を返す。"""
    missing = []

    def say(ok, what, how=""):
        if not quiet:
            print(f"  {'ok' if ok else '✗ '} {pad(what, 34)} {how}")

    # ① pyte を入れた venv を用意する。端末版の画面を読み取るために使う。
    py = VENV / "bin" / "python"
    if not py.exists():
        subprocess.call([sys.executable, "-m", "venv", str(VENV)])
    ok = py.exists()
    if ok and subprocess.call([str(py), "-c", "import pyte"],
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) != 0:
        subprocess.call([str(py), "-m", "pip", "install", "-q", "pyte"],
                        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    ok = ok and subprocess.call([str(py), "-c", "import pyte"],
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL) == 0
    say(ok, "pty の venv と pyte", str(VENV))
    if not ok:
        missing.append("pyte を入れた venv（端末版の試験を実行できません）")

    # ② Electron を入れる。無いとウィンドウ版を起動できない。
    ok = (ROOT / "gui" / "node_modules" / "electron" / "package.json").exists()
    if not ok:
        subprocess.call(["npm", "install", "--silent"], cwd=ROOT / "gui")
        ok = (ROOT / "gui" / "node_modules" / "electron" / "package.json").exists()
    say(ok, "ウィンドウ版の依存（electron）", "gui/node_modules")
    if not ok:
        missing.append("Electron（ウィンドウ版の試験を実行できません）")

    # ③ AI の mock の設定を書く。ネットワークの接続先が無くても、AI の機能を質問から答えの表示まで試せる。
    MOCK.mkdir(parents=True, exist_ok=True)
    (MOCK / "init.lua").write_text(
        'cian.ai {\n'
        '  endpoint = "https://example.invalid/llmaoai",\n'
        '  model = "gpt-5-mini",\n'
        '  auth_mode = "mock",\n'
        '  python = "python3",\n'
        '}\n', encoding="utf-8")
    say(True, "AI の mock 設定", str(MOCK / "init.lua"))

    # ④ エンジンと端末版をビルドする。端末版の実行ファイルはパッケージ `cian` が作る。
    # `-p cian-tui` はライブラリだけをビルドし、実行ファイルが古いまま残る。
    at = time.time()
    rc = subprocess.call(["cargo", "build", "-q", "-p", "cian-server"], cwd=ROOT)
    rc += subprocess.call(["cargo", "build", "-q", "-p", "cian", "--bin", "cian-tui"], cwd=ROOT)
    say(rc == 0, "エンジンと端末版のビルド", f"{time.time() - at:.0f}s")
    if rc != 0:
        missing.append("エンジンと端末版のビルド（失敗すると、ほかの段の結果を信用できません）")

    # ⑤ ビルドした実行ファイルが、いまの HEAD のものかを確かめる。
    stale = stale_stamps()
    say(not stale, "実行ファイルが HEAD のものか", "；".join(stale) if stale else git_head())
    if stale:
        missing.append("HEAD と同じ版の実行ファイル（" + "；".join(stale) + "）")

    # ⑥ 前の実行で残った Electron を終了させる。残っていると、次の実行の Electron が起動できない。
    #    対象は ROOT の作業ツリーのものだけで、ほかのアプリの Electron は終了させない。
    subprocess.call(f'pkill -f "{ROOT}/gui/node_modules/[e]lectron"', shell=True)
    say(True, "残った Electron の終了", "このリポジトリの Electron だけ")
    return missing


def plan() -> list[tuple[str, list[Step]]]:
    py = str(VENV / "bin" / "python")
    mock = {"CIAN_CONFIG_DIR": str(MOCK)}
    build = [
        Step("cargo test", "Rust の試験がすべて合格するか",
             ["cargo", "test", "-q", "--workspace"], timeout=1800),
        Step("clippy", "警告が1つも無いか（CI と同じ基準）",
             ["cargo", "clippy", "-q", "--workspace", "--all-targets", "--", "-D", "warnings"],
             timeout=1800),
    ]
    machine = [
        Step(g.removesuffix(".py"), what, [sys.executable, f"scripts/{g}"], timeout=600)
        for g, what in GATES.items()
    ]
    real = [
        Step("端末版 一巡", "起動・枠・クリックの位置・桁のずれ",
             [py, "scripts/tui-drive.py"], timeout=900),
        Step("端末版 総ざらい", "コマンドを1つずつ実行",
             [py, "scripts/sweep.py"], timeout=1800),
        Step("状態の掛け合わせ", "別の状態を開いて内容が消えないか",
             [py, "scripts/states.py"], timeout=1800),
        Step("詰まらせる", "エンジンが止まらず、理由が正しいか",
             [sys.executable, "scripts/inject.py"], timeout=900),
        Step("リモート", "一時的な sshd と SFTP で通信",
             [sys.executable, "scripts/remote.py"], timeout=900,
             when=lambda: script("remote").cannot_run()),
        Step("ウィンドウ版 一巡", "キーとクリックを送る（例外 0 件）",
             ["node", "gui/drive.js"], timeout=900),
        Step("ウィンドウ版 コマンド", "パレットのコマンドを1つずつ実行",
             ["node", "gui/drive.js", "--commands"], timeout=900),
        Step("ウィンドウ版 値", "保存した設定の値を読み直して比べる",
             ["node", "gui/drive.js", "--values"], timeout=900),
        # チェックサムの結果は、要求への返事ではなく通知で届く。ウィンドウ版に通知の処理が無いと、
        # パネルが空のまま開く。
        Step("ウィンドウ版 チェックサム", "計算の結果がパネルに出るか",
             ["node", "gui/drive.js", "--hash"], timeout=900),
        Step("ウィンドウ版 AI", "説明からのコマンド生成",
             ["node", "gui/drive.js", "--ai"], timeout=900, env=mock,
             note="mock の設定で実行します（AI のサーバーには接続しません）"),
        # 次の2段は実際の AI のモデルに質問する。mock は質問をそのまま返すため、答えの内容を確かめられない。
        Step("ウィンドウ版 AI（CLI）", "Claude CLI の答えがプロンプトに入るか",
             ["node", "gui/drive.js", "--ai-real"], timeout=900,
             env={"CIAN_CONFIG_DIR": str(Path.home() / ".cache" / "cian-cli")},
             when=lambda: None if shutil.which("claude") else "claude が PATH にありません"),
        Step("ウィンドウ版 AI（Ollama）", "Ollama の答えがプロンプトに入るか",
             ["node", "gui/drive.js", "--ai-real"], timeout=900,
             env={"CIAN_CONFIG_DIR": str(Path.home() / ".cache" / "cian-ollama")},
             when=ollama_here),
    ]
    return [("① ビルドと試験", build),
            ("② ソースと文書の検査", machine),
            ("③ 実際に動かす試験", real)]


def picked(step: Step, words: list[str]) -> bool:
    """段の名前か説明に、words のどれかが含まれるかを返す。"""
    return any(k in step.name or k in step.what for k in words)


def main() -> int:
    ap = argparse.ArgumentParser(add_help=True)
    ap.add_argument("pick", nargs="*", help="実行する段の、名前か説明の一部")
    ap.add_argument("--list", action="store_true", help="実行せずに、段の一覧を表示する")
    ap.add_argument("--prepare", action="store_true", help="準備だけを実行する")
    ap.add_argument("--self-test", action="store_true",
                    help="必ず失敗する段を足し、verify.py が失敗を報告するかを確かめる")
    a = ap.parse_args()

    print("=" * 72)
    print("  動作検証")
    print("=" * 72)

    unknown = unclassified()
    if unknown:
        print("\n分類していない scripts/*.py があるため、実行せずに終わります:")
        for u in unknown:
            print(f"  ✗ {u}")
        print("  検査は scripts/verify.py の GATES に、検査でないものは NOT_A_CHECK に、説明を1行足してください")
        return 1

    groups = plan()
    if a.self_test:
        # 失敗する段と時間切れになる段を足し、verify.py が両方を報告するかを確かめる。
        groups.append(("自己検査（必ず失敗する段）", [
            Step("わざと失敗", "必ず失敗する段", [sys.executable, "-c", "raise SystemExit(3)"]),
            Step("わざと時間切れ", "必ず時間切れになる段",
                 [sys.executable, "-c", "import time; time.sleep(30)"], timeout=2),
        ]))

    if a.list:
        for title, steps in groups:
            print(f"\n{title}")
            for s in steps:
                print(f"  ・{pad(s.name, 20)} {s.what}")
        print("\n手元では確かめられないもの")
        for what, how in UNREACHED:
            print(f"  ・{pad(what, 24)} {how}")
        return 0

    if a.pick and not any(picked(s, a.pick) for _, steps in groups for s in steps):
        print(f"\n✗ {'・'.join(a.pick)} に一致する段がありません。段の名前は --list で表示します")
        return 1

    print("\n準備")
    missing = prepare()
    if a.prepare:
        return 1 if missing else 0

    bad, late, skipped, ran = [], [], [], 0
    for title, steps in groups:
        shown = [s for s in steps if not a.pick or picked(s, a.pick)]
        if not shown:
            continue
        print(f"\n{title}")
        for s in shown:
            why = s.when() if s.when else None
            if why:
                # 飛ばした段も表示する。表示しないと、すべての段が合格したように見えるためである。
                print(f"  {pad('飛ばす', 8)} {pad(s.name, 20)} {'':>6}   "
                      f"{pad(s.what[:34], 36)} {why}")
                skipped.append(f"{s.name}: {why}")
                continue
            run(s)
            ran += 1
            tail = ""
            if s.rc != 0 and s.log:
                # 記録ファイルの最後の行を、失敗の理由として表示する。1行目は実行したコマンドのため除く。
                lines = [x for x in s.log.read_text(encoding="utf-8", errors="replace")
                         .splitlines()[1:] if x.strip()]
                tail = lines[-1][:48] if lines else ""
            print(f"  {pad(mark(s), 8)} {pad(s.name, 20)} {s.took:6.1f}s  "
                  f"{pad(s.what[:34], 36)} {tail}")
            if s.note:
                print(f"           {s.note}")
            if s.rc is None:
                late.append(s)
            elif s.rc != 0:
                bad.append(s)

    print("\n" + "=" * 72)
    print(f"  {ran} 段を実行し、失敗 {len(bad)} 件、時間切れ {len(late)} 件です"
          + (f"（ほかに飛ばした段 {len(skipped)} 件）" if skipped else ""))
    for one in skipped:
        print(f"  飛ばす {one}")
    for s in bad + late:
        print(f"  {mark(s)} {s.name}（記録: {s.log}）")
    if missing:
        print("\n準備できなかったもの")
        for m in missing:
            print(f"  ✗ {m}")
    print("\n手元では確かめられないもの（実機で確認してください）")
    for what, how in UNREACHED:
        print(f"  ・{pad(what, 24)} {how}")
    print("=" * 72)
    return 1 if (bad or late or missing) else 0


if __name__ == "__main__":
    raise SystemExit(main())
