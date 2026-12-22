#!/usr/bin/env python3
"""画面の幅を字数で測っている箇所を、Rust と JS のソースから挙げる（`--list` で全件を表示する）。
英語では字数と桁数が一致するため、日本語でだけ桁がずれる誤りは `cargo test` でも目視でも検知できない。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

import guisrc

ROOT = Path(__file__).resolve().parent.parent
RUST = sorted((ROOT / "crates").glob("*/src/**/*.rs"))

# 桁の話ではない行を、関数名ではなく行の全文で免除する。関数名で免除すると、中身が変わっても免除が残るためである。
WAIVED = {
    # 数字の0詰め。文字幅ではなく桁揃えの話で、どちらも半角。
    "const one = (x, y) => Math.round(x + (y - x) * t).toString(16).padStart(2, '0');",
    "const p = (n) => String(n).padStart(2, '0');",
    # 詰めている中身が作りからして半角の行である。日本語が入ることが無い。
    'format!("{:<10}: {}", "state", state),',            # 見出しは英字の即値
    'format!("{:<10}: {}", "remembered", remembered),',
    'format!("{:<10}: {}", "query", cfg.query_cmd().unwrap_or_else(|| dash.clone())),',
    'format!("{:<10}: {}", "set", cfg.set_cmd("<id>").unwrap_or_else(|| dash.clone())),',
    'format!("{:<10}: {}", "off", cfg.off.clone().unwrap_or(dash)),',
    'format!("{:<10}: {}", "restore", cfg.restore),',
    'format!("{:<10}: {}", "last", last),',
    # 以下は render.rs で画面の桁ではなく文字列の何文字目かを数える行である。桁に直すとカーソルがずれる。
    # 伏字の行は、1文字を1つの `•` に置き換えるため、字の数そのものを数える。
    'let shown: String = if secret { "•".repeat(buffer.chars().count()) } else { buffer.to_string() };',
    # カーソルの位置を、行の文字数で止める。
    "let cur = cursor.min(shown.chars().count());",
    "*col = (*col).min(view.lines.get(*line).map(|l| l.chars().count()).unwrap_or(0));",
    # 行末の空白がどこから始まるか。空白は半角なので桁と字が一致する。
    "l.chars().count() - l.chars().rev().take_while(|c| *c == ' ').count()",
    # 選択範囲の長さ。`sel_cols` に渡すのは文字の添字である。
    "let len = l.chars().count();",
    "if marks && len == l.chars().count() {",
    # 桁の目盛りそのものである。中身は数字と `|` だけなので字数＝桁数である。
    "while scale.chars().count() < avail {",
    "let c = scale.chars().count() + 1; // 1-based, as the corner reads",
    'let badge = format!("{:<6} ", c.mode().badge());',  # badge() は "simple" だけ
    'format!("{:<7} {} ", shown_hash, pad_to(&shown_who, 11)),',  # git のハッシュ
    'format!("{:08x}  {:<49}|{}|", index * 16, hex, ascii)',      # 16進ダンプ
    # `{:<w$}` のうち、詰める中身が作りからして半角で、中身が変わらない行である。
    # マーメイドの定義行である。詰めているのは即値の英字で、`lang` すら通らない。
    'format!("{:<w$}", " mermaid flow ", w = width),',
    # 差分の「N 行同じ」。英字と数字だけで、`tr()` を通っていない。`⋯` は
    # East Asian Width が曖昧で `unicode-width` は1桁と答えるので、字＝桁。
    'format!("{:^w$}", format!("⋯ {} identical lines", lines), w = inner.width as usize),',
}

RUST_SUSPECT = re.compile(
    r"chars\(\)\.count\(\)\s+as\s+u16"
    # `{:<9}` は9桁ではなく9字で詰めるため、日本語の行だけ列がずれる。右詰め `{:>N}` は数字に使う形なので見ない。
    r"|\{:[<^]\d+\}"
    # 幅を変数で渡す `{:<w$}` も字で詰める。`truncate()` は桁で切るため、組にしても単位が合わない。
    # 桁で揃えるには `fit()`（= `pad_to(&truncate(s, w), w)`）を使う。
    r"|\{:[<^][A-Za-z_][A-Za-z0-9_]*\$\}"
)
# 描画のフォルダ（render）では、`as u16` が同じ行に無い `chars().count()` も疑う。render の「長さ」はたいてい桁のためである。
# 文字の位置（カーソル・選択の範囲・伏字の数）は桁ではないため、WAIVED に行の全文と理由を書いて外す。
DRAW = sorted((ROOT / "crates" / "cian-tui" / "src" / "render").glob("*.rs"))
# `chars().take(n)` も、桁の予算を字で切る形として疑う。
DRAW_SUSPECT = re.compile(r"chars\(\)\.count\(\)|chars\(\)\.take\(")
# JS は `.length` を桁の予算と比べる形だけを疑う。`slice` は配列やバイト数の打ち切りにも使うため、指摘が当てにならない。
JS_SUSPECT = re.compile(
    r"\.padEnd\(|\.padStart\(|\.length\s*(?:<=|<|>=|>)\s*(?:max|width|cols)\b"
)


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
                # 数字を作っている行は桁の話ではない。
                if re.search(r"toString\(\d+\)|String\(\w+\)|\bNumber\b", line):
                    continue
                out.append((guisrc.rel(js), n, t))
    return out


def main() -> int:
    found = hits()
    listing = "--list" in sys.argv
    print("=" * 72)
    if not found:
        print("  画面の幅は、どこも桁で測っています"
              f"（免除 {len(WAIVED)} 行。数字の0詰めと、半角しか入らない欄）")
        print("=" * 72)
        return 0
    print(f"  字数で測っているかもしれないところ {len(found)} 件")
    print()
    for path, n, line in found if listing else found[:20]:
        print(f"    {path}:{n}")
        print(f"      {line[:88]}")
    print()
    print("  桁で測るなら: Rust は `crate::util::width(s)` / `pad_to(s, n)`、"
          "JS は `cellWidth(s)` / `padCells(s, n)`")
    print("  桁の話でないなら、その行を `scripts/widths.py` の WAIVED に"
          "理由つきで書く")
    print("=" * 72)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
