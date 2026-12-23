#!/usr/bin/env python3
"""`docs/*.ja.md` が書く関数・パス・リンクが実在し、数えた件数が下限を下回らないかを調べる。
使い方は `python3 scripts/designdoc.py [--list]` である。設計書は手で書くため、ソースの名前を変えると古い名前が残る。"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
DOCS = ROOT / "docs"

# 数えた件数の下限である。設計書を読み取れなくなった場合に、0件のまま合格するのを防ぐ。
LEAST_FUNCS = 20
LEAST_PATHS = 12

# 関数として数えない表記である。Lua の設定の書き方で、関数の定義は無い。
NOT_FUNCS = {
    "cian.ssh{}",
    "cian.font{}",
}

# 関数の名前を探すフォルダである。
HAYSTACK = ["crates", "gui", "scripts"]


def docs() -> list[Path]:
    if not DOCS.is_dir():
        return []
    return sorted(p for p in DOCS.glob("*.ja.md"))


def inline(text: str) -> list[str]:
    """バックティックの中身を全部返す。"""
    return re.findall(r"`([^`\n]+)`", text)


# 手元に無くてよいパスと、無い理由である。`absent_by_design` が各パスの `.gitignore` への記載を確かめる。
# 理由だけで通すと、綴りを間違えたパスが検査を通り続けるためである。
ABSENT_BY_DESIGN = {
    "vim/": "同梱する vim。`python3 scripts/fetch-vim.py` が取得する",
    "dist/": "`node gui/pack.js --out dist` が作る",
    "__pycache__/": "Python が実行時に作る",
    "あふ/": "あふの同梱ドキュメント。手元にしかない",
    "gui/electron.txt": "パソコンごとの Electron の場所を書いた1行",
}


def absent_by_design(tok: str, ignored: set[str]) -> bool:
    """tok が、手元に無くてよいパスかを返す。`.gitignore` に書いてあるパスだけを認める。"""
    if tok not in ABSENT_BY_DESIGN:
        return False
    return tok.strip("/") in ignored


def gitignored() -> set[str]:
    """`.gitignore` に書いてあるパスの集合を、先頭と末尾の `/` を外して返す。"""
    out = set()
    for line in (ROOT / ".gitignore").read_text(encoding="utf-8").splitlines():
        t = line.strip()
        if t and not t.startswith("#"):
            out.add(t.strip("/").removeprefix("**/"))
    return out


def looks_like_func(tok: str) -> bool:
    return bool(re.fullmatch(r"[A-Za-z_][A-Za-z0-9_:.]*\(\)", tok)) and tok not in NOT_FUNCS


def looks_like_path(tok: str) -> bool:
    """tok がパスの表記かを返す。`/` を含むものだけをパスとし、`keys.rs` のようなファイル名だけの表記は確かめない。
    設計書では、場所を示す場合に `crates/cian-tui/src/keys.rs` の形で書く。"""
    if tok.startswith(("http://", "https://")) or "/" not in tok:
        return False
    return bool(re.fullmatch(r"[\w./-]+", tok))


def func_exists(name: str, cache: dict[str, bool]) -> bool:
    """name の関数が、`fn 名前`・`function 名前`・`名前(` のどれかの形でソースにあるかを返す。"""
    bare = name[:-2].rsplit(":", 1)[-1].rsplit(".", 1)[-1]
    if bare in cache:
        return cache[bare]
    pattern = rf"(fn|function|const|let)\s+{re.escape(bare)}\b|\b{re.escape(bare)}\s*\("
    hit = subprocess.run(
        ["grep", "-rqE", "--exclude-dir=node_modules", "--exclude-dir=vendor",
         "--exclude-dir=target", pattern, *HAYSTACK],
        cwd=ROOT,
        capture_output=True,
    ).returncode == 0
    cache[bare] = hit
    return hit


def main() -> int:
    show = "--list" in sys.argv
    found = docs()
    if not found:
        print("docs/ に *.ja.md がありません")
        return 1

    bad: list[str] = []
    funcs = paths = links = 0
    cache: dict[str, bool] = {}
    ignored = gitignored()
    for tok in ABSENT_BY_DESIGN:
        if tok.strip("/") not in ignored:
            bad.append(f"`ABSENT_BY_DESIGN` の `{tok}` が .gitignore に書かれていません")

    for doc in found:
        text = doc.read_text(encoding="utf-8")
        for tok in inline(text):
            if looks_like_func(tok):
                funcs += 1
                if not func_exists(tok, cache):
                    bad.append(f"{doc.name}: 実在しない関数 `{tok}`")
                elif show:
                    print(f"  関数 {doc.name}: {tok}")
            elif looks_like_path(tok):
                paths += 1
                at = ROOT / tok
                if not at.exists() and not absent_by_design(tok, ignored):
                    bad.append(f"{doc.name}: 実在しないパス `{tok}`")
                elif show:
                    print(f"  パス {doc.name}: {tok}")
        # 文書から文書へのリンクを確かめる。
        for target in re.findall(r"\]\(([^)#]+)\)", text):
            if target.startswith(("http://", "https://")):
                continue
            links += 1
            if not (doc.parent / target).resolve().exists():
                bad.append(f"{doc.name}: リンク先がありません ({target})")
            elif show:
                print(f"  リンク {doc.name}: {target}")

    print(f"設計書 {len(found)} 個：関数 {funcs} 件・パス {paths} 件・リンク {links} 件")
    if funcs < LEAST_FUNCS:
        bad.append(f"関数の表記を {funcs} 件しか読み取れません（下限 {LEAST_FUNCS}）。looks_like_func() を確認してください")
    if paths < LEAST_PATHS:
        bad.append(f"パスの表記を {paths} 件しか読み取れません（下限 {LEAST_PATHS}）。looks_like_path() を確認してください")

    if bad:
        for b in bad:
            print(f"  ✗ {b}")
        return 1
    print("  設計書に書いた関数・パス・リンクは、すべて実在します")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
