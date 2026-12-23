#!/usr/bin/env python3
"""資材の中の `cian <版> (<SHA>)` が Cargo.toml と HEAD に一致し、`-dirty` も `unknown` も無いかを調べる。
使い方は `python3 scripts/buildstamp.py <実行ファイル>...` で、CI が資材を staging した直後に実行する。"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

# 標準出力をスクリプトの中で UTF-8 にし、どのジョブから呼んでも同じにする。
# Windows の runner は cp1252 で、日本語を出すと検査自身が失敗するためである。
for stream in (sys.stdout, sys.stderr):
    try:
        stream.reconfigure(encoding="utf-8", errors="replace")
    except (AttributeError, OSError):
        pass

ROOT = Path(__file__).resolve().parent.parent

STAMP = re.compile(r"^cian (\S+) \(([^)]+)\)$")


def want_version() -> str:
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    block = text.split("[workspace.package]", 1)[1]
    m = re.search(r'^version\s*=\s*"([^"]+)"', block, re.M)
    if not m:
        raise SystemExit("Cargo.toml の [workspace.package] に version がありません")
    return m.group(1)


def want_sha() -> str:
    out = subprocess.run(
        ["git", "rev-parse", "--short", "HEAD"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if out.returncode != 0:
        raise SystemExit("git rev-parse が失敗しました。git のリポジトリの中で実行してください")
    return out.stdout.strip()


BAKED = re.compile(rb"cian \d+\.\d+\.\d+ \([0-9a-f]{7,}(?:-dirty)?\)")


def baked(path: str) -> list[str]:
    """実行ファイルに埋め込まれた `cian <版> (<SHA>)` を、重複を除いて返す。
    ファイルを読むだけで実行しないため、Windows の exe も Mac で調べられる。"""
    blob = Path(path).read_bytes()
    out: list[str] = []
    for m in BAKED.finditer(blob):
        s = m.group(0).decode("ascii")
        if s not in out:
            out.append(s)
    return out


def said(exe: str) -> str | None:
    """`--version` を付けて実行し、出力の1行目を返す。実行できない場合と出力が無い場合は None を返す。
    None でも検査は失敗にしない。埋め込まれた文字列は `baked()` が別に読むためである。"""
    try:
        at = str(Path(exe).resolve())  # 裸の名前は PATH から探されるため、絶対パスにする
        out = subprocess.run([at, "--version"], capture_output=True, text=True, timeout=60)
    except (OSError, subprocess.SubprocessError):
        return None
    if out.returncode != 0:
        return None
    line = (out.stdout or out.stderr).strip().splitlines()
    return line[0].strip() if line else None


def judge(line: str, ver: str, sha: str) -> list[str]:
    bad: list[str] = []
    m = STAMP.match(line)
    if not m:
        return [f"形が `cian <版> (<SHA>)` ではありません: {line!r}"]
    got_ver, got_sha = m.group(1), m.group(2)
    if got_ver != ver:
        bad.append(f"版が {got_ver} です。`Cargo.toml` の版は {ver} です")
    if got_sha.endswith("-dirty"):
        bad.append(
            f"SHA に `-dirty` が付いています（{got_sha}）。ビルドの前に、作業ツリーのファイルが"
            "変わっています。CI で取得したファイルは `$RUNNER_TEMP` に置いてください"
        )
    elif got_sha == "unknown":
        bad.append("SHA が `unknown` です。git のリポジトリの外でビルドした資材です")
    elif got_sha != sha:
        bad.append(f"SHA が {got_sha} です。いまの HEAD は {sha} です")
    return bad


def main() -> int:
    exes = [a for a in sys.argv[1:] if not a.startswith("-")]
    print("=" * 72)
    print("  資材の版と SHA が、Cargo.toml と HEAD に一致するか")
    print("=" * 72)
    if not exes:
        print("  実行ファイルを1つ以上渡してください")
        print("=" * 72)
        return 1

    ver, sha = want_version(), want_sha()
    print(f"  期待する表示: cian {ver} ({sha})\n")
    bad: list[str] = []
    for exe in exes:
        if not Path(exe).exists():
            bad.append(f"{exe}: ファイルがありません")
            print(f"  ✗ {exe}  ファイルがありません")
            continue
        stamps = baked(exe)
        line = said(exe)
        if line and line not in stamps:
            # 埋め込まれた文字列と `--version` の出力は、通常は同じである。違う場合は、
            # 読み取り方が誤っている可能性があるため、`--version` の出力も判定に加える。
            stamps.append(line)
        if not stamps:
            bad.append(f"{exe}: `cian <版> (<SHA>)` の文字列が見つかりません")
            print(f"  ✗ {exe}  版の表示が見つかりません")
            continue
        for stamp in stamps:
            here = judge(stamp, ver, sha)
            how = "--version" if stamp == line else "埋め込まれた文字列"
            print(f"  {'✓' if not here else '✗'} {exe}  {stamp}  ({how})")
            bad += [f"{exe}: {b}" for b in here]

    if bad:
        print(f"\n  版か SHA の合わないものが {len(bad)} 件あります\n")
        for b in bad:
            print(f"  ✗ {b}")
        print("\n  どのビルドか分からない資材では、不具合の報告を受けても調べられません。")
        print("  作業ツリーに変更が無い状態で、ビルドし直してください")
        print("=" * 72)
        return 1
    print(f"\n  {len(exes)} 個すべて、版と SHA が HEAD に一致しています")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
