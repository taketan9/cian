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
    "shell": "起動するシェルはエンジンが決める",
    "transfer_limit": "SFTP の速度の上限はエンジンが適用する。ウィンドウ版は値を使わない",
    "home": "引数が無いときに開く場所を、エンジンが `main()` で決める（端末版の `default_home` と同じ順）",
    "editor": "外部エディタはエンジンが起動する（`editexternal` → `cian_core::editor::resolve`）",
}

# エンジンが送る設定の数の下限である。`config_json` の書き方が変わって名前を読み取れなくなった
# 場合に、少ない件数のまま合格するのを防ぐ。
FLOOR = 14


def cfg_block() -> tuple[int, int]:
    """エンジンの `config_json` が作る `json!({ … })` の始まりと終わりの位置を、括弧の対応で求めて返す。

    決まった行数で切ると、行が増えたときに末尾の設定を読み落とすためである。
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
    raise SystemExit(f"！ {ENGINE} の config_json の閉じ括弧が見つかりません")


def sends() -> list[str]:
    """`config_json` がウィンドウ版へ渡している設定の名前。"""
    src = engine_text()
    at, end = cfg_block()
    body = src[at:end]
    # 入れ子の中の名前（`note_roots` の内側など）を数えないよう、一番外側の名前だけを集める。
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
    # rustfmt が改行した書き方（`cian_lua::load()\n    .options\n    .home`）も拾う。
    # 拾わないと、エンジンが使っている設定を「使っていない」と誤って判定する。
    return set(re.findall(r"\boptions\s*\.\s*([a-z_]+)\b", outside))


def reads() -> set[str]:
    """ウィンドウ版が読んでいる名前を、`c.foo`（`s.cfg` を受けた側）と `cfg.foo`（保存する側）の綴りから拾う。
    読んだ値を画面で使っているかまでは調べない。"""
    src = guisrc.renderer_text()
    return set(re.findall(r"\bc\.([a-z_]+)\b", src)) | set(
        re.findall(r"\bcfg\.([a-z_]+)\b", src)
    )


def main() -> int:
    listing = "--list" in sys.argv
    sent = sends()
    if len(sent) < FLOOR:
        print(f"！ エンジンが送る設定を {len(sent)} 個しか読み取れません（下限 {FLOOR}）")
        print("   config_json の書き方が変わった場合は、sends() を直してください")
        return 1
    seen = reads()

    # ENGINE_SIDE で免除した設定を、エンジンが本当に使っているかを確かめる。
    used = engine_uses()
    unbacked = [n for n in ENGINE_SIDE if n not in used]
    if unbacked:
        print(f"！ ENGINE_SIDE で免除した設定を、エンジンが使っていません: {', '.join(unbacked)}")
        print(f"   {ENGINE.name} と methods/ に `options.<名前>` がありません。"
              "ENGINE_SIDE から外し、ウィンドウ版で読んでください")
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
        print("  エンジンが送る設定のうち、ウィンドウ版が読んでいないもの"
              "（利用者が init.lua に書いても、何も表示されずに無視されます）:")
        for name in missing:
            print(f"    ✗ {name}")
        if not listing:
            print()
            print("  ウィンドウ版で `cfg.<名前>` を読む処理を足してください。端末版での使い方は、"
                  "`grep -rn 'options.<名前>' crates/cian-tui/src` で調べられます")
    if listing:
        print()
        print("  読んでいるもの :", " ".join(kept))
        print("  免除          :", " ".join(f"{n}（{ENGINE_SIDE[n]}）" for n in waived))
    print("=" * 72)
    return 1 if missing else 0


if __name__ == "__main__":
    raise SystemExit(main())
