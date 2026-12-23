#!/usr/bin/env python3
"""3,000行を超えるファイル・100行を超える関数・10行以上同じ処理が続く組が、記録ファイルより増えていないかを検査する。
使い方は docs/cleanup-plan.ja.md にあり、上限は scripts/sizes.json が持つ。"""
from __future__ import annotations

import ast
import json
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LEDGER = ROOT / "scripts" / "sizes.json"
FILE_LIMIT = 3000
FUNC_LIMIT = 100
WINDOW = 10
EXTS = (".rs", ".js", ".py", ".html", ".css", ".sh", ".lua")
SKIP = re.compile(r"^(?:gui/vendor/|gui/node_modules/)")
# 数えた件数の下限である。対象のファイルや関数を取りこぼした場合に、0件のまま合格するのを防ぐ。
LEAST_FILES = 150
LEAST_FUNCS = 3000

RS_FN = re.compile(r"^[ \t]*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?"
                   r"(?:extern\s+\"C\"\s+)?fn\s+([A-Za-z_]\w*)", re.M)
JS_FN = re.compile(r"^[ \t]*(?:async\s+)?function\s*\*?\s*([A-Za-z_$][\w$]*)\s*\("
                   r"|^[ \t]*(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*(?:async\s*)?"
                   r"(?:function\b|\([^)]*\)\s*=>|[A-Za-z_$][\w$]*\s*=>)"
                   r"|^[ \t]*(?:async\s+)?([A-Za-z_$][\w$]*)\s*\([^)]*\)\s*\{", re.M)
JS_KEYWORDS = {"if", "for", "while", "switch", "catch", "function", "return", "with"}
COMMENT_LINE = {".py": re.compile(r"^\s*(#|$)"), ".js": re.compile(r"^\s*(//|/?\*|\*/|$)"),
                ".rs": re.compile(r"^\s*(//|/?\*|\*/|$)")}


def files() -> list[str]:
    """対象のソースを返す。git add の前の新しいファイルも数えるため、未追跡のファイルを含める。"""
    out = subprocess.run(["git", "-c", "core.quotepath=false", "ls-files", "--cached", "--others",
                          "--exclude-standard"], cwd=ROOT, capture_output=True, text=True, check=True).stdout
    return sorted(f for f in set(out.splitlines())
                  if f.endswith(EXTS) and not SKIP.search(f) and (ROOT / f).exists())


def read(rel: str) -> str:
    return (ROOT / rel).read_text(encoding="utf-8", errors="replace")


def _blank(out: list, a: int, b: int) -> None:
    """out の a から b の手前までを、改行を残して空白にする。行番号で報告するため、改行の位置は変えない。"""
    for k in range(a, min(b, len(out))):
        if out[k] != "\n":
            out[k] = " "


def blank_rs(src: str) -> str:
    """Rust のコメント・文字列・文字のリテラルを空白にする。中括弧の対応を数える前に行う。"""
    out = list(src)
    i, n = 0, len(src)
    while i < n:
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            _blank(out, i, j)
            i = j
            continue
        if src.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if src.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif src.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            _blank(out, i, j)
            i = j
            continue
        m = re.match(r"b?r(#*)\"", src[i:i + 10])
        if m and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")):
            end = "\"" + m.group(1)
            j = src.find(end, i + len(m.group(0)))
            j = n if j < 0 else j + len(end)
            _blank(out, i, j)
            i = j
            continue
        if src[i] == "\"":
            j = i + 1
            while j < n and src[j] != "\"":
                j += 2 if src[j] == "\\" else 1
            _blank(out, i, j + 1)
            i = j + 1
            continue
        if src[i] == "'":
            m = re.match(r"'(\\.|\\u\{[0-9a-fA-F]+\}|\\x..|[^\\'])'", src[i:i + 12])
            if m:
                _blank(out, i, i + len(m.group(0)))
                i += len(m.group(0))
                continue
        i += 1
    return "".join(out)


def blank_js(src: str) -> str:
    """JavaScript のコメント・文字列・正規表現のリテラルを空白にする。"""
    out = list(src)
    i, n, prev = 0, len(src), "\n"
    while i < n:
        c = src[i]
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            _blank(out, i, j)
            i = j
            continue
        if src.startswith("/*", i):
            j = src.find("*/", i + 2)
            j = n if j < 0 else j + 2
            _blank(out, i, j)
            i = j
            continue
        if c in "\"'`":
            j = i + 1
            while j < n and src[j] != c:
                j += 2 if src[j] == "\\" else 1
            _blank(out, i, j + 1)
            i, prev = j + 1, "x"
            continue
        if c == "/" and prev in "(,=:[!&|?{};\n":
            j, cls = i + 1, False
            while j < n and src[j] != "\n":
                if src[j] == "\\":
                    j += 2
                    continue
                if src[j] == "[":
                    cls = True
                elif src[j] == "]":
                    cls = False
                elif src[j] == "/" and not cls:
                    break
                j += 1
            if j < n and src[j] == "/":
                _blank(out, i, j + 1)
                i, prev = j + 1, "x"
                continue
        if not c.isspace():
            prev = c
        i += 1
    return "".join(out)


def brace_end(blanked: str, start: int) -> int | None:
    """start より後の最初の { と対になる } の位置を返す。"""
    i = blanked.find("{", start)
    if i < 0:
        return None
    depth = 0
    for j in range(i, len(blanked)):
        if blanked[j] == "{":
            depth += 1
        elif blanked[j] == "}":
            depth -= 1
            if depth == 0:
                return j
    return None


def expr_end(blanked: str, start: int) -> int | None:
    """start から始まる式の終わり（括弧の外で最初の ; か、式を囲む括弧が閉じる位置）を返す。

    本体が { で始まらないアロー関数（`() => [ … ]`）の行数を数えるために使う。{ を探すと、後ろにある別の関数まで数える。
    """
    depth = 0
    for j in range(start, len(blanked)):
        c = blanked[j]
        if c in "([{":
            depth += 1
        elif c in ")]}":
            depth -= 1
            if depth < 0:
                return j - 1
        elif c in ";," and depth == 0:
            return j
    return None


def functions(rel: str) -> list[tuple[str, int, int]]:
    """rel の関数を (名前, 始まりの行, 行数) の一覧で返す。Rust と JS は中括弧の対応、Python は ast で数える。"""
    src = read(rel)
    out = []
    if rel.endswith(".py"):
        try:
            tree = ast.parse(src)
        except SyntaxError:
            return []
        for node in ast.walk(tree):
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef)):
                out.append((node.name, node.lineno, node.end_lineno - node.lineno + 1))
        return out
    if rel.endswith(".rs"):
        blanked = blank_rs(src)
        for m in RS_FN.finditer(blanked):
            semi, brace = blanked.find(";", m.end()), blanked.find("{", m.end())
            if brace < 0 or 0 <= semi < brace:
                continue
            end = brace_end(blanked, m.start())
            if end is not None:
                a, b = src.count("\n", 0, m.start()) + 1, src.count("\n", 0, end) + 1
                out.append((m.group(1), a, b - a + 1))
        return out
    if rel.endswith(".js"):
        blanked = blank_js(src)
        for m in JS_FN.finditer(blanked):
            name = m.group(1) or m.group(2) or m.group(3)
            if name in JS_KEYWORDS:
                continue
            after = blanked[m.end():].lstrip()
            if blanked[m.end() - 2:m.end()] == "=>" and not after.startswith("{"):
                end = expr_end(blanked, m.end())
            else:
                end = brace_end(blanked, m.end() - 1 if blanked[m.end() - 1] == "{" else m.end())
            if end is not None:
                a, b = src.count("\n", 0, m.start()) + 1, src.count("\n", 0, end) + 1
                out.append((name, a, b - a + 1))
    return out


def code_lines(rel: str) -> list[tuple[int, str]]:
    """(元の行番号, 前後の空白を除いた行) の一覧を返す。空行・コメント・括弧だけの行は除く。"""
    rx = COMMENT_LINE[Path(rel).suffix]
    out = []
    for no, line in enumerate(read(rel).split("\n"), 1):
        s = line.strip()
        if rx.match(line) or re.fullmatch(r"[\])};,]+", s):
            continue
        out.append((no, s))
    return out


def duplicates(targets: list[str]) -> list[list[tuple[str, int, int]]]:
    """10行以上同じ処理が続く組を、[(ファイル, 始まりの行, 終わりの行), ...] の一覧で返す。言語が違う組は数えない。"""
    seen = defaultdict(list)
    lines = {}
    for rel in targets:
        cl = lines[rel] = code_lines(rel)
        for i in range(len(cl) - WINDOW + 1):
            seen[tuple(s for _, s in cl[i:i + WINDOW])].append((rel, i))
    starts = {tuple(sorted(places)) for places in seen.values() if len(places) >= 2}
    covered = set()
    groups = []
    for key in sorted(starts):
        if key in covered:
            continue
        length = 0
        # 1行ずつずれて一致が続く箇所を、1つの組にまとめる。
        while tuple((rel, i + length + 1) for rel, i in key) in starts:
            covered.add(tuple((rel, i + length + 1) for rel, i in key))
            length += 1
        if len({Path(rel).suffix for rel, _ in key}) > 1:
            continue
        groups.append([(rel, lines[rel][i][0], lines[rel][i + WINDOW - 1 + length][0]) for rel, i in key])
    return groups


def measure() -> dict:
    """今の値を、記録ファイルと同じ形で返す。"""
    all_files = files()
    sizes = {f: read(f).count("\n") for f in all_files}
    long_funcs: dict = {}
    seen_funcs = 0
    for f in all_files:
        for name, _line, span in functions(f):
            seen_funcs += 1
            if span > FUNC_LIMIT:
                key = f"{f}::{name}"
                long_funcs[key] = max(long_funcs.get(key, 0), span)
    dups = duplicates([f for f in all_files if Path(f).suffix in COMMENT_LINE])
    return {
        "files": {f: n for f, n in sizes.items() if n > FILE_LIMIT},
        "functions": long_funcs,
        "duplicates": len(dups),
        "_seen": (len(all_files), seen_funcs),
        "_groups": dups,
    }


def main() -> int:
    now = measure()
    seen_files, seen_funcs = now.pop("_seen")
    groups = now.pop("_groups")
    if seen_files < LEAST_FILES or seen_funcs < LEAST_FUNCS:
        print(f"NG: 数えたファイルが {seen_files} 個、関数が {seen_funcs} 個しかありません"
              f"（下限 {LEAST_FILES} 個・{LEAST_FUNCS} 個）。files() と functions() が対象を取りこぼしていないかを確認してください")
        return 1
    if "--list" in sys.argv:
        for f, n in sorted(now["files"].items(), key=lambda x: -x[1]):
            print(f"ファイル {n}行  {f}")
        for k, n in sorted(now["functions"].items(), key=lambda x: -x[1]):
            print(f"関数 {n}行  {k}")
        for g in groups:
            print("重複  " + " / ".join(f"{rel}:{a}-{b}" for rel, a, b in g))
    ledger = json.loads(LEDGER.read_text(encoding="utf-8")) if LEDGER.exists() else {}
    rose = [f"3,000行を超えるファイル {f}: {n}行（記録 {ledger.get('files', {}).get(f, '無し')}）"
            for f, n in now["files"].items() if n > ledger.get("files", {}).get(f, FILE_LIMIT)]
    rose += [f"100行を超える関数 {k}: {n}行（記録 {ledger.get('functions', {}).get(k, '無し')}）"
             for k, n in now["functions"].items() if n > ledger.get("functions", {}).get(k, FUNC_LIMIT)]
    if now["duplicates"] > ledger.get("duplicates", 0):
        rose.append(f"10行以上同じ処理が続く組: {now['duplicates']}組（記録 {ledger.get('duplicates', 0)}組）")
    if "--update" in sys.argv:
        if rose and "--allow-rise" not in sys.argv:
            print("\n".join(rose))
            print("NG: 増えた項目があるため、記録ファイルを更新しません")
            return 1
        LEDGER.write_text(json.dumps(now, ensure_ascii=False, indent=1, sort_keys=True) + "\n", encoding="utf-8")
        print("記録ファイルを更新しました")
        return 0
    if rose:
        print("\n".join(rose))
        print("NG: 大きさの上限を超えました。ファイルは業務の領域か層で分け、関数は段に分け、"
              "同じ処理は共通の関数にまとめてください（--list で一覧を表示します）")
        return 1
    print(f"OK: 3,000行を超えるファイル {len(now['files'])}個、100行を超える関数 {len(now['functions'])}個、"
          f"10行以上同じ処理が続く組 {now['duplicates']}組（調べた数 {seen_files}ファイル・{seen_funcs}関数）")
    shrunk = (len(now["files"]) < len(ledger.get("files", {})) or len(now["functions"]) < len(ledger.get("functions", {}))
              or now["duplicates"] < ledger.get("duplicates", 0))
    if shrunk:
        print("減った分は python3 scripts/sizes.py --update で記録ファイルを下げてください")
    return 0


if __name__ == "__main__":
    sys.exit(main())
