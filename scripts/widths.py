#!/usr/bin/env python3
"""画面の幅を文字数で測っている箇所を、Rust と JS のソースから挙げる（`--list` で全件を表示する）。
英語では文字数と桁数が一致し、日本語でだけ桁がずれる。英語の試験では検知できないため、ソースの書き方を調べる。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

import guisrc

ROOT = Path(__file__).resolve().parent.parent
RUST = sorted((ROOT / "crates").glob("*/src/**/*.rs"))

# 画面の桁を測っていない行の一覧である。関数名ではなく行の全文で書く。関数名で除くと、中身が変わっても除いたままになる。
WAIVED = {
    # 数字の先頭を 0 で埋める行である。中身は半角だけである。
    "const one = (x, y) => Math.round(x + (y - x) * t).toString(16).padStart(2, '0');",
    "const p = (n) => String(n).padStart(2, '0');",
    # 桁を揃える文字列が、固定の英字か、半角しか入らない値の行である。
    'format!("{:<10}: {}", "state", state),',            # 見出しは固定の英字
    'format!("{:<10}: {}", "remembered", remembered),',
    'format!("{:<10}: {}", "query", cfg.query_cmd().unwrap_or_else(|| dash.clone())),',
    'format!("{:<10}: {}", "set", cfg.set_cmd("<id>").unwrap_or_else(|| dash.clone())),',
    'format!("{:<10}: {}", "off", cfg.off.clone().unwrap_or(dash)),',
    'format!("{:<10}: {}", "restore", cfg.restore),',
    'format!("{:<10}: {}", "last", last),',
    # 次の行からは、画面の桁ではなく、文字列の何文字目かを数える行である。桁に直すとカーソルがずれる。
    # パスワードを隠す行は、1文字を1つの `•` に置き換えるため、文字数を数える。
    'let shown: String = if secret { "•".repeat(buffer.chars().count()) } else { buffer.to_string() };',
    # カーソルの位置を、行の文字数以下に抑える行である。
    "let cur = cursor.min(shown.chars().count());",
    "*col = (*col).min(view.lines.get(*line).map(|l| l.chars().count()).unwrap_or(0));",
    # 行末の空白が始まる位置を求める行である。
    "l.chars().count() - l.chars().rev().take_while(|c| *c == ' ').count()",
    # 選択範囲の長さを求める行である。`sel_cols` には、何文字目かを渡す。
    "let len = l.chars().count();",
    "if marks && len == l.chars().count() {",
    'let badge = format!("{:<6} ", c.mode().badge());',  # badge() は "simple" だけ
    'format!("{:<7} {} ", shown_hash, pad_to(&shown_who, 11)),',  # git のハッシュ
    'format!("{:08x}  {:<49}|{}|", index * 16, hex, ascii)',      # 16進ダンプ
    # `{:<w$}` のうち、桁を揃える文字列が固定の英字の行である。mermaid の図の見出しに使う。
    'format!("{:<w$}", " mermaid flow ", w = width),',
    # 差分で省いた行数を表示する行である。中身は英字と数字と `⋯` で、`unicode-width` は `⋯` を1桁と数えるため、
    # 文字数と桁数が一致する。
    'format!("{:^w$}", format!("⋯ {} identical lines", lines), w = inner.width as usize),',
}

RUST_SUSPECT = re.compile(
    r"chars\(\)\.count\(\)\s+as\s+u16"
    # `{:<9}` は9桁ではなく9文字に揃えるため、日本語の行だけ列がずれる。数字に使う右詰めの `{:>N}` は調べない。
    r"|\{:[<^]\d+\}"
    # 幅を変数で渡す `{:<w$}` も文字数で揃える。桁で切る `truncate()` と組み合わせると、単位が合わない。
    # 桁で揃えるには `fit()`（= `pad_to(&truncate(s, w), w)`）を使う。
    r"|\{:[<^][A-Za-z_][A-Za-z0-9_]*\$\}"
)
# 描画のフォルダ（render）では、`as u16` が同じ行に無い `chars().count()` も挙げる。render で使う長さは、多くが桁のためである。
# 文字の位置（カーソル・選択の範囲・`•` の数）を数える行は、WAIVED に行の全文と理由を書いて除く。
DRAW = sorted((ROOT / "crates" / "cian-tui" / "src" / "render").glob("*.rs"))
# `chars().take(n)` も、桁数の上限に合わせて文字数で切っている可能性があるため挙げる。
DRAW_SUSPECT = re.compile(r"chars\(\)\.count\(\)|chars\(\)\.take\(")
# JS は、`.length` を桁数の上限と比べる形と、`padEnd`・`padStart` を挙げる。`slice` は配列にも使うため挙げない。
JS_SUSPECT = re.compile(
    r"\.padEnd\(|\.padStart\(|\.length\s*(?:<=|<|>=|>)\s*(?:max|width|cols)\b"
)


# 調べるファイルの数の下限である。フォルダの場所が変わって読めなくなった場合に、検査を失敗させる。
LEAST_RUST = 150
LEAST_DRAW = 11


def stale_waivers() -> list[str]:
    """WAIVED のうち、ソースに無い行を返す。残すと、後で同じ文の行を足した場合に、調べないまま除かれる。"""
    lines = set()
    for path in [*RUST, *guisrc.renderer_files()]:
        lines |= {x.strip() for x in path.read_text(encoding="utf-8").splitlines()}
    return sorted(w for w in WAIVED if w not in lines)


def hits():
    out = []
    for path in RUST:
        if path.name == "tests.rs" or path.parent.name == "tests":
            continue
        for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            t = line.strip()
            if t.startswith("//") or t in WAIVED:
                continue
            if RUST_SUSPECT.search(line):
                out.append((str(path.relative_to(ROOT)), n, t))
    for path in DRAW:
        for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            t = line.strip()
            if t.startswith("//") or t in WAIVED:
                continue
            if DRAW_SUSPECT.search(line) and not RUST_SUSPECT.search(line):
                out.append((str(path.relative_to(ROOT)), n, t))
    for js in guisrc.renderer_files():
        for n, line in enumerate(js.read_text(encoding="utf-8").splitlines(), 1):
            t = line.strip()
            if t.startswith("//") or t.startswith("///") or t in WAIVED:
                continue
            if JS_SUSPECT.search(line):
                # 数字の文字列を作る行は、中身が半角のため除く。
                if re.search(r"toString\(\d+\)|String\(\w+\)|\bNumber\b", line):
                    continue
                out.append((guisrc.rel(js), n, t))
    return out


def main() -> int:
    print("=" * 72)
    if len(RUST) < LEAST_RUST or len(DRAW) < LEAST_DRAW:
        print(f"  ✗ 調べるファイルが足りません。Rust {len(RUST)} 個（下限 {LEAST_RUST}）"
              f" / 描画のフォルダ {len(DRAW)} 個（下限 {LEAST_DRAW}）")
        print("=" * 72)
        return 1
    stale = stale_waivers()
    if stale:
        print("  ✗ WAIVED に、ソースに無い行が残っています。scripts/widths.py から消してください")
        for one in stale:
            print(f"      {one}")
        print("=" * 72)
        return 1
    found = hits()
    listing = "--list" in sys.argv
    if not found:
        print("  画面の幅を文字数で測っている箇所はありません"
              f"（WAIVED に書いて除いた行は {len(WAIVED)} 行）")
        print("=" * 72)
        return 0
    print(f"  画面の幅を文字数で測っている可能性がある箇所 {len(found)} 件")
    print()
    for path, n, line in found if listing else found[:20]:
        print(f"    {path}:{n}")
        print(f"      {line[:88]}")
    print()
    print("  画面の幅を測る行は、桁で測る関数に直してください。"
          "Rust は `crate::util::width(s)` と `pad_to(s, n)`、JS は `cellWidth(s)` と `padCells(s, n)` です")
    print("  画面の幅を測っていない行は、`scripts/widths.py` の WAIVED に、"
          "行の全文と理由を書いてください")
    print("=" * 72)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
