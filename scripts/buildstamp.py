#!/usr/bin/env python3
"""資材の `cian <版> (<SHA>)` が Cargo.toml と HEAD に一致し、`-dirty` も `unknown` も無いかを調べる。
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
        raise SystemExit("Cargo.toml の [workspace.package] に version が無い")
    return m.group(1)


def want_sha() -> str:
    out = subprocess.run(
        ["git", "rev-parse", "--short", "HEAD"],
        cwd=ROOT,
        capture_output=True,
        text=True,
    )
    if out.returncode != 0:
        raise SystemExit("git rev-parse が通りません。git の中で走らせること")
    return out.stdout.strip()


BAKED = re.compile(rb"cian \d+\.\d+\.\d+ \([0-9a-f]{7,}(?:-dirty)?\)")


def baked(path: str) -> list[str]:
    """実行ファイルの中に焼かれている `cian <版> (<SHA>)` を、走らせずに読んで重複なく返す。
    走らせずに読むため、Windows の exe も Mac から調べられる。"""
    blob = Path(path).read_bytes()
    out: list[str] = []
    for m in BAKED.finditer(blob):
        s = m.group(0).decode("ascii")
        if s not in out:
            out.append(s)
    return out


def said(exe: str) -> str | None:
    """`--version` の1行目を返し、持たない場合と読めない場合は None を返す。
    読めなくても失敗にしない。中の文字列は `baked()` が別に読むためである。"""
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
        bad.append(f"版が {got_ver}、`Cargo.toml` は {ver}")
    if got_sha.endswith("-dirty"):
        bad.append(
            f"`-dirty` と名乗っています（{got_sha}）。ビルドの前に"
            "作業ツリーへ書いたものがあります。CI なら `$RUNNER_TEMP` へ逃がす"
        )
    elif got_sha == "unknown":
        bad.append("SHA が `unknown`：git の無いところで建てた資材です")
    elif got_sha != sha:
        bad.append(f"SHA が {got_sha}、いまの HEAD は {sha}")
    return bad


def main() -> int:
    exes = [a for a in sys.argv[1:] if not a.startswith("-")]
    print("=" * 72)
    print("  資材は、自分がどのビルドかを正しく名乗るか")
    print("=" * 72)
    if not exes:
        print("  実行ファイルを1つ以上渡してください")
        print("=" * 72)
        return 1

    ver, sha = want_version(), want_sha()
    print(f"  名乗ってほしいもの: cian {ver} ({sha})\n")
    bad: list[str] = []
    for exe in exes:
        if not Path(exe).exists():
            bad.append(f"{exe}: ありません")
            print(f"  ✗ {exe}  ありません")
            continue
        stamps = baked(exe)
        line = said(exe)
        if line and line not in stamps:
            # 焼かれた文字列と、走らせて聞いた答えが違うことはない。違ったら
            # どちらかの読み方を間違えているので、報告せずに通さない。
            stamps.append(line)
        if not stamps:
            bad.append(f"{exe}: `cian <版> (<SHA>)` がどこにもありません")
            print(f"  ✗ {exe}  版を名乗っていません")
            continue
        for stamp in stamps:
            here = judge(stamp, ver, sha)
            how = "--version" if stamp == line else "中の文字列"
            print(f"  {'✓' if not here else '✗'} {exe}  {stamp}  ({how})")
            bad += [f"{exe}: {b}" for b in here]

    if bad:
        print(f"\n  {len(bad)} 件あります。\n")
        for b in bad:
            print(f"  ✗ {b}")
        print("\n  どのビルドか答えられない資材は、「直っていない」に答えられません。")
        print("=" * 72)
        return 1
    print(f"\n  {len(exes)} 本すべて、素の HEAD を名乗っています")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
