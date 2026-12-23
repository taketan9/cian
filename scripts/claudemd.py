#!/usr/bin/env python3
"""CLAUDE.md の規則の表が名乗る検査が実在するかを確かめる。venv の置き場と cp1252 の規則は claudemd.py が直接確かめる。
使い方は `python3 scripts/claudemd.py [--list]` である。--list を付けると、規則ごとに見つけた検査を表示する。"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# 規則の行数と、検査の付いた規則の数の下限である。表を読み取れなくなった場合に、検査を失敗させる。
LEAST_RULES = 12
LEAST_GATES = 8

# 検査の欄が「（手順…」で始まる規則は、対応するファイルが無いため、実在を確かめない。
PROSE = ("（手順", "(手順")


HEADING = "## \u26d4 \u958b\u767a\u306e\u30eb\u30fc\u30eb"


def table_rows(text: str) -> list[tuple[str, str]]:
    """規則の章にある「ルール | 検査」の表だけを読む。
    CLAUDE.md の「手元で確かめられないこと」の2列の表を、検査の無い規則として数えないためである。"""
    lines = text.splitlines()
    start = next((i for i, l in enumerate(lines) if l.startswith(HEADING)), None)
    if start is None:
        return []
    rows = []
    seen_table = False
    for line in lines[start + 1:]:
        if line.startswith("## "):
            break
        if not line.startswith("|"):
            if seen_table and line.strip() == "":
                continue
            if seen_table and not line.startswith("|"):
                break
            continue
        seen_table = True
        cells = [c.strip() for c in line.strip().strip("|").split("|")]
        if len(cells) != 2:
            continue
        rule, gate = cells
        if rule == "ルール" or set(rule) <= set("- :"):
            continue
        rows.append((rule, gate))
    return rows


def rust_test_names() -> set[str]:
    names = set()
    for f in ROOT.joinpath("crates").rglob("*.rs"):
        for m in re.finditer(r"\bfn ([a-z_0-9]+)\(", f.read_text(encoding="utf-8")):
            names.add(m.group(1))
    return names


def workflows() -> str:
    """CI のワークフローの `run:` のうち、コメントを除いた行をつないで返す。"""
    return "\n".join(line for p in sorted((ROOT / ".github" / "workflows").glob("*.yml"))
                     for line in p.read_text(encoding="utf-8").splitlines()
                     if not line.lstrip().startswith("#"))


def gate_exists(gate: str, tests: set[str]) -> tuple[bool, str]:
    """検査の列から `scripts/x.py`（ファイル）と `` `name` ``（Rust の関数）を全部拾い、実在を確かめる。
    `cargo …` は、CI のワークフローが同じコマンドを実行するかを確かめる。名前が1つでも実在しなければ失敗にする。"""
    found = []
    for tok in re.findall(r"`([^`]+)`", gate):
        tok = tok.strip()
        if tok.startswith("cargo "):
            if tok not in workflows():
                return False, f"CI のワークフローが実行していません: {tok}"
            found.append(tok)
        elif " " in tok:
            continue  # 作り直しの手順など、検査の名前ではないコマンドである。
        elif "/" in tok or tok.endswith(".py"):
            # `buildstamp.py` のように、フォルダを省いた名前は scripts/ の中を探す。
            if not (ROOT / tok).exists() and not (ROOT / "scripts" / tok).exists():
                return False, f"ファイルがありません: {tok}"
            found.append(tok)
        elif re.fullmatch(r"[a-z_0-9]+", tok):
            if tok not in tests:
                return False, f"テストの関数がありません: {tok}"
            found.append(f"{tok}()")
    if found:
        return True, "・".join(found)
    if any(gate.startswith(p) for p in PROSE):
        return True, "手順（検査なし）"
    return False, "検査の欄に、ファイル名もテストの関数名も書かれていません"


# Windows のジョブが呼ぶスクリプトの数の下限である。
# ワークフローを読み取れなくなった場合に、0件のまま合格するのを防ぐ。
LEAST_WIN_SCRIPTS = 2


def cp1252_deaths() -> list[str]:
    """Windows のジョブが呼ぶ `scripts/*.py` が、標準出力を utf-8 に直しているかを確かめる。
    Windows の runner の標準出力は cp1252 で、日本語を1行出すと検査自身が UnicodeEncodeError で失敗するためである。"""
    import re

    found, bad = 0, []
    for wf in sorted((ROOT / ".github" / "workflows").glob("*.yml")):
        text = wf.read_text(encoding="utf-8")
        # ジョブごとに分けて、`windows-latest` で実行するものだけを見る。
        for chunk in re.split(r"\n  (?=[A-Za-z][\w-]*:\n)", text):
            if "windows-latest" not in chunk:
                continue
            for name in sorted(set(re.findall(r"scripts/([\w-]+)\.py", chunk))):
                at = ROOT / "scripts" / f"{name}.py"
                if not at.is_file():
                    bad.append(f"{wf.name} が呼ぶ scripts/{name}.py がありません")
                    continue
                found += 1
                body = at.read_text(encoding="utf-8")
                if "reconfigure(encoding=" not in body:
                    bad.append(
                        f"scripts/{name}.py は Windows のジョブが呼びますが、標準出力を UTF-8 に"
                        "切り替えていません。日本語を表示すると cp1252 の変換で失敗します"
                    )
    if found < LEAST_WIN_SCRIPTS:
        bad.append(
            f"Windows のジョブが呼ぶスクリプトが {found} 個しか見つかりません"
            f"（下限 {LEAST_WIN_SCRIPTS}）。cp1252_deaths() の読み取り方を確認してください"
        )
    return bad


def tmp_venvs() -> list[str]:
    """追跡ファイルと未追跡ファイルに、`/tmp` の下の venv のパスが書かれていないかを確かめる。
    `tempfile.mkdtemp` のように、その場で作って消す一時ディレクトリは対象外である。"""
    out = subprocess.run(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.split()
    bad = []
    for rel in out:
        p = ROOT / rel
        if not p.is_file() or p.suffix in (".png", ".ico", ".zip", ".ttf", ".woff2"):
            continue
        try:
            text = p.read_text(encoding="utf-8")
        except (UnicodeDecodeError, OSError):
            continue
        for m in re.finditer(r"/tmp/[A-Za-z0-9._-]*env[A-Za-z0-9._/-]*", text):
            bad.append(f"{rel}: {m.group(0)}")
    return bad


def main() -> int:
    listing = "--list" in sys.argv
    md = ROOT / "CLAUDE.md"
    print("=" * 72)
    print("  CLAUDE.md の規則の表に書いた検査が、実在するか")
    print("=" * 72)
    if not md.exists():
        print("  ✗ CLAUDE.md がありません")
        print("=" * 72)
        return 1

    rows = table_rows(md.read_text(encoding="utf-8"))
    tests = rust_test_names()
    bad: list[str] = []
    gated = 0

    for rule, gate in rows:
        ok, why = gate_exists(gate, tests)
        if ok and not why.startswith("手順"):
            gated += 1
        if not ok:
            bad.append(f"{rule[:52]}：{why}")
        if listing:
            mark = "✓" if ok else "✗"
            print(f"  {mark} {rule[:58]}")
            print(f"      {why}")

    if len(rows) < LEAST_RULES:
        bad.append(
            f"規則を {len(rows)} 行しか読み取れません（下限 {LEAST_RULES}）。"
            "表の形が変わった場合は、table_rows() を直してください"
        )
    if gated < LEAST_GATES:
        bad.append(
            f"検査の付いた規則が {gated} 行しかありません（下限 {LEAST_GATES}）"
        )

    for line in tmp_venvs():
        bad.append(f"venv の場所が `/tmp` の下です。OS が削除するため、~/.cache に変えてください: {line}")

    bad.extend(cp1252_deaths())

    if bad:
        print(f"\n  直す必要のある箇所が {len(bad)} 件あります\n")
        for b in bad:
            print(f"  ✗ {b}")
        print("\n  検査の名前を実在するものに直すか、CLAUDE.md の表から行を外してください")
        print("=" * 72)
        return 1
    print(f"  規則 {len(rows)} 行、うち {gated} 行に実在する検査が付いています")
    print("  `/tmp` の下の venv を書いたファイルはありません")
    print("  Windows のジョブが呼ぶスクリプトは、すべて標準出力を UTF-8 に切り替えています")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
