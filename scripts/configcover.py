#!/usr/bin/env python3
"""エンジンの `config_json` が送る設定のうち、ウィンドウ版が `c.<名前>`・`cfg.<名前>` で読むものを数える。
使い方は `python3 scripts/configcover.py [--list]` で、送られた値を誰も読まない設定を探すためにある。"""

from __future__ import annotations

import re
import sys
from pathlib import Path

import guisrc

ROOT = Path(__file__).resolve().parent.parent
ENGINE = ROOT / "crates" / "cian-server" / "src" / "main.rs"
# エンジンの要求の処理は、領域ごとのファイル（methods）に分けてある。
METHODS = ROOT / "crates" / "cian-server" / "src" / "methods"


def engine_text() -> str:
    """エンジンの main.rs と methods/*.rs を、1つの文字列としてつなげて返す。"""
    paths = [ENGINE, *sorted(METHODS.glob("*.rs"))]
    return "\n".join(p.read_text(encoding="utf-8") for p in paths)

# エンジンが自分で使うため、ウィンドウ版が読まなくてよい設定である。
# エンジンに `options.<名前>` が無い名前を書くと検査が失敗し、免除の一覧が直さない設定の置き場になるのを防ぐ。
ENGINE_SIDE = {
    "shell": "どのシェルを起こすかはエンジンが決める",
    "transfer_limit": "SFTP の絞りはエンジンの中で掛かる。ウィンドウ版は速度を知らなくてよい",
    "home": "引数が無いときに開く場所を、エンジンが `main()` で決める（端末版の `default_home` と同じ順）",
    "editor": "外部エディタを起こすのはエンジン（`editexternal` → `cian_core::editor::resolve`）",
}

# 送る側の下限である。`config_json` から名前が拾えなくなったら、検査ではなく
# 読み取りが壊れている。
FLOOR = 14


def cfg_block() -> tuple[int, int]:
    """エンジンの `config_json` が作る `json!({ … })` の範囲を、括弧の対応で切り出す。

    行数で切ると、間に1行入っただけで件数が減っても検査が気づかない。
    """
    src = engine_text()
    at = src.index("json!({", src.index("fn config_json(")) + len("json!(")
    depth = 0
    for i in range(at, len(src)):
        if src[i] == "{":
            depth += 1
        elif src[i] == "}":
            depth -= 1
            if depth == 0:
                return at, i
    raise SystemExit(f"！ {ENGINE} の config_json の括弧が閉じていません")


def sends() -> list[str]:
    """`config_json` がウィンドウ版へ渡している設定の名前。"""
    src = engine_text()
    at, end = cfg_block()
    body = src[at:end]
    # ネストした中身（`note_roots` の内側など）まで拾わないよう、深さ1だけ見る。
    names, depth = [], 0
    for m in re.finditer(r'[{}]|"([a-z_]+)":', body):
        if m.group(0) == "{":
            depth += 1
        elif m.group(0) == "}":
            depth -= 1
        elif depth == 1:
            names.append(m.group(1))
    return names


def engine_uses() -> set[str]:
    """エンジンが自分で読んでいる設定の名前（`options.<名前>`）を返す。
    ENGINE_SIDE の免除が、エンジンで本当に使われているかを確かめるために使う。"""
    src = engine_text()
    # `config_json` の中の名前は数えない。`config_json` はウィンドウ版へ値を渡すだけで、エンジンが使っている証拠にはならないためである。
    at, end = cfg_block()
    outside = src[:at] + src[end:]
    # 改行をまたぐ書き方も拾う（`cian_lua::load()\n    .options\n    .home`）。
    # rustfmt が折り返すと、免除が「使っていない」に化ける。
    return set(re.findall(r"\boptions\s*\.\s*([a-z_]+)\b", outside))


def reads() -> set[str]:
    """ウィンドウ版が読んでいる名前を、`c.foo`（`s.cfg` を受けた側）と `cfg.foo`（保存する側）の綴りから拾う。
    使われ方までは見ない。見ようとすると検査が大きくなり、検査自身を信用できなくなるためである。"""
    src = guisrc.renderer_text()
    return set(re.findall(r"\bc\.([a-z_]+)\b", src)) | set(
        re.findall(r"\bcfg\.([a-z_]+)\b", src)
    )


def main() -> int:
    listing = "--list" in sys.argv
    sent = sends()
    if len(sent) < FLOOR:
        print(f"！ 送る側から {len(sent)} 個しか拾えませんでした（下限 {FLOOR}）")
        print("   エンジンの config_json の書き方が変わっていませんか")
        return 1
    seen = reads()

    # 免除の裏を取る。失敗した場合に直すのは、検査ではなく ENGINE_SIDE の一覧である。
    used = engine_uses()
    unbacked = [n for n in ENGINE_SIDE if n not in used]
    if unbacked:
        print(f"！ 免除に書いてあるのにエンジンが使っていません: {', '.join(unbacked)}")
        print(f"   {ENGINE.name} に `options.<名前>` がありません。"
              " 免除は「エンジンが使う」という主張なので、使っていないなら免除ではない")
        return 1

    kept, missing, waived = [], [], []
    for name in sent:
        if name in ENGINE_SIDE:
            waived.append(name)
        elif name in seen:
            kept.append(name)
        else:
            missing.append(name)

    checked = len(kept) + len(missing)
    pct = round(100 * len(kept) / checked) if checked else 0
    print("=" * 72)
    print(f"  init.lua の設定 {len(sent)} 個のうち、ウィンドウ版が読んでいるもの "
          f"{len(kept)} / {checked}（{pct}%）"
          + (f"（エンジン側で使うもの {len(waived)} 件は除く）" if waived else ""))
    if missing:
        print()
        print("  **送られているのに、ウィンドウ版が一度も読んでいないもの**"
              "。メッセージを出さずに失敗するので、動かしても気づけません:")
        for name in missing:
            print(f"    ✗ {name}")
        if not listing:
            print()
            print("  端末版が同じ設定で何をしているかは "
                  "`grep -rn 'options.<名前>' crates/cian-tui/src`")
    if listing:
        print()
        print("  読んでいるもの :", " ".join(kept))
        print("  免除          :", " ".join(f"{n}（{ENGINE_SIDE[n]}）" for n in waived))
    print("=" * 72)
    return 1 if missing else 0


if __name__ == "__main__":
    raise SystemExit(main())
