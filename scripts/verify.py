#!/usr/bin/env python3
"""既にある検査とツールを、準備つきで順に実行し、実行できなかった検査を最後に名前で出す。
使い方は verify.py [--list|--prepare|--self-test|名前の一部] である。段階に分類していない検査があると失敗する。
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

# 機械による検査（②で走らせる。引数は要らない）
GATES = {
    "audit.py": "死にコード・重複・名前の割れ（辿り着けない項目を含みます）",
    "claudemd.py": "CLAUDE.md が名乗る検査が実在するか",
    "comments.py": "ソースのコメントの指摘が、ファイルごとの上限より増えていないか",
    "configcover.py": "init.lua の設定を、ウィンドウ版がいくつ読んでいるか",
    "deadline.py": "上限の無い待ちが増えていないか",
    "designdoc.py": "設計書が名乗る関数・パス・リンクが実在するか",
    "i18n.py": "ウィンドウ版の文言が、両方の言葉で言えるか",
    "keycover.py": "マニュアルが挙げるキーが、一度は押されているか",
    "kotoba.py": "画面に出る言葉がハウススタイルに従っているか",
    "names.py": "両前端が、同じ機能を同じ名前で打たせているか",
    "parity.py": "両前端が、同じものを同じ言葉で呼んでいるか",
    "protocol.py": "エンジンとウィンドウ版が、同じ名前で話しているか",
    "requests.py": "依頼の記録ファイルの約束が、いまも守られているか",
    "sizes.py": "3,000行を超えるファイル・100行を超える関数・10行以上の重複が増えていないか",
    "settingscover.py": "設定画面が init.lua のどこまでを触れているか",
    "unreached.py": "いまの版が、届かなかったところを言っているか",
    "widths.py": "画面の幅を字数で測っているところ（日本語でずれます）",
}

# 検査でないもの（理由つきで外す）
NOT_A_CHECK = {
    "append_before_tests.py": "テストの手前に書き足すツールです",
    "comment_review.py": "comments.py が読み込む、コメントの判定の部品です",
    "fetch-vim.py": "同梱する vim を落としてくるツールです",
    "guisrc.py": "検査が読む、ウィンドウ版の画面のファイルの一覧を返す部品です",
    "release-asset.py": "公開済みの Release に資材を足すツールです",
    "verify.py": "このツールそのものです",
}

# 引数が要るもの（別に扱う）
NEEDS_ARG = {
    "buildstamp.py": "資材の版名乗りを見る検査です。配る資材を引数に取るため、"
                     "CI が staging の直後に当てます",
    "winstart.py": "配る Windows の exe が素の Windows で起動するかを見る検査です。"
                   "exe を引数に取るため、CI が資材を上げる前に当てます",
}

# 本物で動かすもの（③で走らせる）
HARNESS = {
    "tui-drive.py": "端末版を本物の pty で動かします",
    "sweep.py": "端末版の verb を一つずつ叩きます",
    "inject.py": "わざと詰まらせて、固まらないことを見ます",
    "states.py": "状態を2つ掛け合わせ、通知なしに消えるものを探します",
    "remote.py": "自分専用の sshd を立て、本物の SFTP で通します",
}

# 手元の検証が届かないものの一覧で、verify.py が毎回最後に出す。
# 一覧の正本は UNREACHED であり、説明は `docs/verify-plan.ja.md` にある。
UNREACHED = [
    ("会社の環境そのもの", "社内の経路・共有フォルダ・権限。仮想環境は素の Windows です"),
    ("配る資材の版名乗り", "`scripts/buildstamp.py <資材>`。CI の成果物に当てます"),
    ("見た目の良し悪し", "**利用者が画像で判断します。** 改修のあとは画面を撮って出します"),
]


def w(s: str) -> int:
    """文字列 s が端末で占める桁数を返す。字数で測ると日本語の行で列がずれるためである。"""
    return sum(2 if unicodedata.east_asian_width(c) in "WF" else 1 for c in s)


def pad(s: str, n: int) -> str:
    """桁で左詰めします。桁が足りない場合は詰めません（切りません）。"""
    return s + " " * max(0, n - w(s))


class Step:
    def __init__(self, name, what, cmd, timeout=600, env=None, note="", when=None):
        self.name, self.what, self.cmd = name, what, cmd
        self.timeout, self.env, self.note = timeout, env or {}, note
        # `when` は実行できない理由を文字列で返す関数である。理由が返った段は、
        # 実行したかどうかを後から読めるよう、理由つきで飛ばしたと表示する。
        self.when = when
        self.rc = None
        self.took = 0.0
        self.log: Path | None = None


def unclassified() -> list[str]:
    """どの段階にも分類されていない `scripts/*.py` を返します。"""
    known = set(GATES) | set(NOT_A_CHECK) | set(NEEDS_ARG) | set(HARNESS)
    return [p.name for p in sorted((ROOT / "scripts").glob("*.py")) if p.name not in known]


def run(step: Step) -> bool:
    """1段を実行する。出力はファイルに書き、終了コードは出力と別に受け取る。"""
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
    """時間切れのあとに残った、ROOT の作業ツリーの Electron とエンジンを終了させる。
    Electron と注入で立てたエンジンは孫プロセスであり、`subprocess` は終了させない。"""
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


# 準備

def ollama_here() -> str | None:
    """Ollama が答えるか。答えないなら理由を返します。"""
    import urllib.error
    import urllib.request

    try:
        urllib.request.urlopen("http://localhost:11434/api/tags", timeout=3).read(1)
        return None
    except (OSError, urllib.error.URLError):
        return "Ollama が応答しません（`ollama serve` が要ります）"


def git_head() -> str:
    out = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT,
                         capture_output=True, text=True)
    return out.stdout.strip() if out.returncode == 0 else "?"


def stale_stamps() -> list[str]:
    """検証に使う実行ファイルが、いまの HEAD から建てたものかを調べる。`-dirty` は許す。
    古い実行ファイルを測ると、全部の段が緑のまま変更を検証しないためである。"""
    import importlib.util

    spec = importlib.util.spec_from_file_location("buildstamp", ROOT / "scripts" / "buildstamp.py")
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    head, out = git_head(), []
    for name in ("cian-tui", "cian-server"):
        at = ROOT / "target" / "debug" / name
        if not at.exists():
            out.append(f"{name} が建っていません")
            continue
        stamps = mod.baked(str(at))
        shas = {s.rstrip(")").rsplit("(", 1)[-1].removesuffix("-dirty") for s in stamps if "(" in s}
        if head not in shas:
            out.append(f"{name} は {'/'.join(sorted(shas)) or '不明'}（HEAD は {head}）")
    return out



def prepare(quiet=False) -> list[str]:
    """走らせるために要るものを揃えます。戻り値は揃えられなかったものです。"""
    missing = []

    def say(ok, what, how=""):
        if not quiet:
            print(f"  {'ok' if ok else '✗ '} {pad(what, 34)} {how}")

    # ① pty の venv と pyte：端末版を本物の pty で動かすために要る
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
        missing.append("pty の venv（端末版の検査が走りません）")

    # ② ウィンドウ版の依存：electron が無いとウィンドウ版は1行も動かない
    ok = (ROOT / "gui" / "node_modules" / "electron" / "package.json").exists()
    if not ok:
        subprocess.call(["npm", "install", "--silent"], cwd=ROOT / "gui")
        ok = (ROOT / "gui" / "node_modules" / "electron" / "package.json").exists()
    say(ok, "ウィンドウ版の依存（electron）", "gui/node_modules")
    if not ok:
        missing.append("ウィンドウ版の依存（ウィンドウ版の検査が走りません）")

    # ③ AI の mock 設定：ネットワークも SSH 鍵も要らずに、AI の経路を端まで通せる
    MOCK.mkdir(parents=True, exist_ok=True)
    (MOCK / "init.lua").write_text(
        'cian.ai {\n'
        '  endpoint = "https://example.invalid/llmaoai",\n'
        '  model = "gpt-5-mini",\n'
        '  auth_mode = "mock",\n'
        '  python = "python3",\n'
        '}\n', encoding="utf-8")
    say(True, "AI の mock 設定", str(MOCK / "init.lua"))

    # ④ エンジンと端末版をビルドする。端末版の実行ファイルはパッケージ `cian` が作るため、
    # `-p cian-tui`（ライブラリ）を指定すると古い実行ファイルを測ることになる。
    at = time.time()
    rc = subprocess.call(["cargo", "build", "-q", "-p", "cian-server"], cwd=ROOT)
    rc += subprocess.call(["cargo", "build", "-q", "-p", "cian", "--bin", "cian-tui"], cwd=ROOT)
    say(rc == 0, "エンジンと端末版のビルド", f"{time.time() - at:.0f}s")
    if rc != 0:
        missing.append("ビルド（これが通らないうちは何も測れません）")

    # ⑤ 建った実体が、いまの HEAD のものか
    stale = stale_stamps()
    say(not stale, "実体がいまの HEAD のものか", "；".join(stale) if stale else git_head())
    if stale:
        missing.append("古い実行ファイルを測っています（" + "；".join(stale) + "）")

    # ⑥ 残った Electron は次の実行の Electron を終了させるため、ROOT の作業ツリーの
    #    Electron だけを終了させる。ほかのアプリの Electron は終了させない。
    subprocess.call(f'pkill -f "{ROOT}/gui/node_modules/[e]lectron"', shell=True)
    say(True, "居残りの Electron を落とす", "この作業ツリーのものだけ")
    return missing


# 段取り

def plan() -> list[tuple[str, list[Step]]]:
    py = str(VENV / "bin" / "python")
    mock = {"CIAN_CONFIG_DIR": str(MOCK)}
    build = [
        Step("cargo test", "ロジックが合っているか",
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
        Step("端末版 一巡", "本物の pty で、起動・枠・当たり・一巡・桁",
             [py, "scripts/tui-drive.py"], timeout=900),
        Step("端末版 総ざらい", "verb を一つずつ（反応・桁・迷子・生存）",
             [py, "scripts/sweep.py"], timeout=1800),
        Step("状態の掛け合わせ", "開いているものが、別のものを開いて消えないか",
             [py, "scripts/states.py"], timeout=1800),
        Step("詰まらせる", "固まらないか・断る理由が本当か",
             [sys.executable, "scripts/inject.py"], timeout=900),
        Step("リモート", "自分専用の sshd を立てて本物の SFTP で通す",
             [sys.executable, "scripts/remote.py"], timeout=900),
        Step("ウィンドウ版 一巡", "本物のキーとクリック（例外 0 件が基準）",
             ["node", "gui/drive.js"], timeout=900),
        Step("ウィンドウ版 コマンド", "パレットのコマンドを一つずつ",
             ["node", "gui/drive.js", "--commands"], timeout=900),
        Step("ウィンドウ版 値", "設定の値が画面に戻ってくるか",
             ["node", "gui/drive.js", "--values"], timeout=900),
        # 裏に回した仕事は、返事ではなく通知で返る。ハンドラが無ければ
        # パネルが空のまま開くので、ウィンドウ版の側でも一度通す。
        Step("ウィンドウ版 チェックサム", "裏の仕事から結果がパネルに表示されるまで",
             ["node", "gui/drive.js", "--hash"], timeout=900),
        Step("ウィンドウ版 AI", "説明からコマンド生成を、答えが返る側まで",
             ["node", "gui/drive.js", "--ai"], timeout=900, env=mock,
             note="mock の設定で走ります（本物の接続先ではありません）"),
        # 次の2段は本物のモデルに質問する。mock は質問をそのまま返すため、答えを測れない。
        Step("ウィンドウ版 AI（CLI）", "本物の答えが返り、プロンプトに載るまで",
             ["node", "gui/drive.js", "--ai-real"], timeout=900,
             env={"CIAN_CONFIG_DIR": str(Path.home() / ".cache" / "cian-cli")},
             when=lambda: None if shutil.which("claude") else "claude が PATH にありません"),
        Step("ウィンドウ版 AI（Ollama）", "手元のモデルで、同じところまで",
             ["node", "gui/drive.js", "--ai-real"], timeout=900,
             env={"CIAN_CONFIG_DIR": str(Path.home() / ".cache" / "cian-ollama")},
             when=ollama_here),
    ]
    return [("① 建つか・通るか", build),
            ("② 機械による検査", machine),
            ("③ 本物で動かす", real)]


def main() -> int:
    ap = argparse.ArgumentParser(add_help=True)
    ap.add_argument("pick", nargs="*", help="名前の一部")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--prepare", action="store_true")
    ap.add_argument("--self-test", action="store_true")
    a = ap.parse_args()

    print("=" * 72)
    print("  動作検証：走らせられるもの全部")
    print("=" * 72)

    unknown = unclassified()
    if unknown:
        print("\n分類していない scripts/*.py があります。走らせる前に止めます:")
        for u in unknown:
            print(f"  ✗ {u}")
        print("  検査なら GATES に1行、ツールなら NOT_A_CHECK に理由を書いてください")
        return 1

    groups = plan()
    if a.self_test:
        # わざと失敗する段を足し、verify.py が失敗を失敗と報告するかを確かめる。
        groups.append(("わざと落とす（自己検査）", [
            Step("わざと失敗", "この段は必ず失敗します", [sys.executable, "-c", "raise SystemExit(3)"]),
            Step("わざと時間切れ", "この段は必ず時間切れです",
                 [sys.executable, "-c", "import time; time.sleep(30)"], timeout=2),
        ]))

    if a.list:
        for title, steps in groups:
            print(f"\n{title}")
            for s in steps:
                print(f"  ・{pad(s.name, 20)} {s.what}")
        print("\nここから届かないもの")
        for what, how in UNREACHED:
            print(f"  ・{pad(what, 24)} {how}")
        return 0

    print("\n準備")
    missing = prepare()
    if a.prepare:
        return 1 if missing else 0

    bad, late, skipped, ran = [], [], [], 0
    for title, steps in groups:
        shown = [s for s in steps if not a.pick or any(k in s.name or k in s.what for k in a.pick)]
        if not shown:
            continue
        print(f"\n{title}")
        for s in shown:
            why = s.when() if s.when else None
            if why:
                # 飛ばした段も表示する。実行しなかった段が一覧から消えると、全部緑に見えるためである。
                print(f"  {pad('飛ばす', 8)} {pad(s.name, 20)} {'':>6}   "
                      f"{pad(s.what[:34], 36)} {why}")
                skipped.append(f"{s.name}: {why}")
                continue
            run(s)
            ran += 1
            tail = ""
            if s.rc != 0 and s.log:
                # 先頭の `$ コマンド` は飛ばす。落ちた理由が読みたいためである。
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
    print(f"  {ran} 段のうち、落ちたもの {len(bad)} 件、時間切れ {len(late)} 件"
          + (f"、飛ばしたもの {len(skipped)} 件" if skipped else ""))
    for one in skipped:
        print(f"  飛ばす {one}")
    for s in bad + late:
        print(f"  {mark(s)} {s.name}（記録: {s.log}）")
    if missing:
        print("\n揃えられなかったもの（走らせていません）")
        for m in missing:
            print(f"  ✗ {m}")
    print("\nここから届かないものである。実機で見てもらうしかないもの")
    for what, how in UNREACHED:
        print(f"  ・{pad(what, 24)} {how}")
    print("=" * 72)
    return 1 if (bad or late or missing) else 0


if __name__ == "__main__":
    raise SystemExit(main())
