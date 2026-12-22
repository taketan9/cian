#!/usr/bin/env python3
"""両前端が同じ機能を同じ名前で打たせるかを、本名の食い違い・片方だけの名前・別名の落差の3つで数える。
使い方は `python3 scripts/names.py [--list]` である。--list を付けると、名前を1つずつ表示する。"""

from __future__ import annotations

import re
import sys
from pathlib import Path

import guisrc

ROOT = Path(__file__).resolve().parent.parent
TUI = ROOT / "crates" / "cian-tui" / "src" / "commands.rs"
PALETTE = ROOT / "crates" / "cian-tui" / "src" / "palette.rs"
VIEWER = ROOT / "crates" / "cian-tui" / "src" / "viewer" / "mod.rs"

# ②と③の件数の上限である。片方の前端にしか無い名前を足すと、検査が失敗する。
ONLY_ONE_SIDE_CEILING = 0
ALIAS_GAP_CEILING = 0

# 同じ機能の、意図した別名と理由である。ALIAS_OK に書いた別名は③に数えない。
ALIAS_OK = {
    "chat": "`:ai` の別名。ウィンドウ版だけが持つが、端末版の `:ai` と同じ機能",
}


def tui_commands() -> list[list[str]]:
    """`run_command` の match の分岐から、各分岐の名前を書かれた順に返す。"""
    text = TUI.read_text(encoding="utf-8")
    start = text.index("match verb {")
    # match の終わりは、メッセージの文言ではなく `other =>` の分岐で見つける。
    # 文言で探すと、メッセージを書き換えただけで検査が例外で止まるためである。
    end = text.index("other =>", start)
    body = text[start:end]
    out = []
    for line in body.splitlines():
        # 分岐は12桁の字下げである。入れ子の match（`:readonly` の on/off など）は
        # 字下げが深いため、12桁でない行として読み飛ばす。
        if not line.startswith(" " * 12) or line.startswith(" " * 13):
            continue
        stripped = line.strip()
        if not stripped.startswith('"'):
            continue
        head = stripped.split("=>")[0]
        names = re.findall(r'"([^"]+)"', head)
        if names:
            out.append(names)
    return out


def viewer_verbs() -> list[list[str]]:
    """ビューアの `:` が答える語を `VIEWER_VERBS` の表から返す。端末版は一覧の `:` でも同じ語を受けるため、打てる名前に数える。
    `commands.rs` の分岐は `VIEWER_VERBS` を見るガードで、名前を直接書いていないためである。"""
    text = VIEWER.read_text(encoding="utf-8")
    m = re.search(r"pub\(crate\) const VIEWER_VERBS: &\[&\[&str\]\] = &\[(.*?)\n\];", text, re.DOTALL)
    if not m:
        return []
    return [re.findall(r'"([^"]+)"', g) for g in re.findall(r"&\[([^\]]*)\]", m.group(1))]


def gui_commands() -> list[list[str]]:
    """ウィンドウ版の `buildCommands()`。`name` が本名、`alias` が別名。"""
    text = guisrc.renderer_text()
    # 表は `buildCommandsFirst()` などに分けてあるため、名前が buildCommands で始まる関数をすべて読む。
    body = "".join(text[m.start():text.index("\n}", m.start())]
                   for m in re.finditer(r"function buildCommands\w*\(\)", text))
    out = []
    for m in re.finditer(r"\{\s*name:\s*'([^']+)'(?:,\s*alias:\s*\[([^\]]*)\])?", body):
        names = [m.group(1)]
        if m.group(2):
            names += re.findall(r"'([^']+)'", m.group(2))
        out.append(names)
    return out


def main() -> int:
    listing = "--list" in sys.argv
    tui = tui_commands() + viewer_verbs()
    gui = gui_commands()
    if len(tui) < 50 or len(gui) < 50:
        print("=" * 72)
        print(f"  数える元が読めていません。端末版 {len(tui)} 個 / ウィンドウ版 {len(gui)} 個")
        print("  `run_command` の match か `buildCommands()` の形が変わった可能性があります")
        print("=" * 72)
        return 1

    tui_all = {n for arm in tui for n in arm}
    gui_all = {n for arm in gui for n in arm}
    # 名前から、名前を含む機能の全別名を引く辞書である。
    tui_of = {n: arm for arm in tui for n in arm}
    gui_of = {n: arm for arm in gui for n in arm}

    # ① 本名の食い違いである。両前端が知っている名前を手がかりに機能を突き合わせ、
    #    突き合わせた機能の「先頭の名前」が違うものを出す。
    primary_clash = []
    seen = set()
    for name in sorted(tui_all & gui_all):
        t, g = tui_of[name], gui_of[name]
        key = (t[0], g[0])
        if t[0] != g[0] and key not in seen:
            seen.add(key)
            primary_clash.append((t[0], g[0], name))

    # ② 片方にしか無い名前
    only_tui = sorted(tui_all - gui_all)
    only_gui = sorted(gui_all - tui_all)

    # ③ 別名の落差（本名が一致している機能のなかで）
    alias_gap = []
    for name in sorted(tui_all & gui_all):
        t, g = tui_of[name], gui_of[name]
        if t[0] != g[0]:
            continue
        for extra in sorted(set(t) - set(g)):
            if extra not in ALIAS_OK:
                alias_gap.append((t[0], extra, "端末版だけ"))
        for extra in sorted(set(g) - set(t)):
            if extra not in ALIAS_OK:
                alias_gap.append((t[0], extra, "ウィンドウ版だけ"))
    alias_gap = sorted(set(alias_gap))

    print("=" * 72)
    print(f"  打つ名前：端末版 {len(tui_all)} 個 / ウィンドウ版 {len(gui_all)} 個")
    print("=" * 72)
    print(f"  ① 本名の食い違い   {len(primary_clash)} 件（上限 0）")
    print(f"  ② 片方にしか無い   端末版だけ {len(only_tui)} / ウィンドウ版だけ {len(only_gui)}"
          f"（合計の上限 {ONLY_ONE_SIDE_CEILING}）")
    print(f"  ③ 別名の落差       {len(alias_gap)} 件（上限 {ALIAS_GAP_CEILING}）")

    if listing or primary_clash:
        print()
        print("  ① 同じ機能を、別の名前で「正」としているもの")
        for t, g, via in primary_clash:
            print(f"    端末版 :{t}   ↔   ウィンドウ版 :{g}      （どちらも :{via} で届く）")
    if listing:
        print()
        print("  ② 端末版にしか無い名前")
        print("    " + "  ".join(f":{n}" for n in only_tui))
        print()
        print("  ② ウィンドウ版にしか無い名前")
        print("    " + "  ".join(f":{n}" for n in only_gui))
        print()
        print("  ③ 別名の落差")
        for primary, extra, side in alias_gap:
            print(f"    :{primary} の別名 :{extra} は {side}")

    bad = len(primary_clash) > 0
    if len(only_tui) + len(only_gui) > ONLY_ONE_SIDE_CEILING:
        print(f"\n  ✗ ② が増えました（{len(only_tui) + len(only_gui)} > {ONLY_ONE_SIDE_CEILING}）")
        bad = True
    if len(alias_gap) > ALIAS_GAP_CEILING:
        print(f"\n  ✗ ③ が増えました（{len(alias_gap)} > {ALIAS_GAP_CEILING}）")
        bad = True
    print("=" * 72)
    if bad:
        print("  同じ機能は、同じ名前で呼べるようにしてください")
    else:
        print("  同じ機能を、両前端が同じ名前で呼んでいます")
    print("=" * 72)
    return 1 if bad else 0


if __name__ == "__main__":
    raise SystemExit(main())
