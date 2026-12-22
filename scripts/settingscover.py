#!/usr/bin/env python3
"""cian の設定 API と設定ファイルのうち、設定画面が触るか行き先を出すものの割合を調べる。
画面から見えない設定は、API_OK・FILE_OK に理由を書いた分だけ免除する（--list で一つずつ出す）。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LUA = ROOT / "crates" / "cian-lua" / "src" / "lib.rs"
SCHEMA = ROOT / "crates" / "cian-lua" / "src" / "settings_schema.rs"
# cian が読む設定ファイルの一覧 CONFIG_FILES は cian-lua にあり、端末版もエンジンも読む。
CONFIG_FILES_AT = ROOT / "crates" / "cian-lua" / "src" / "lib.rs"
SERVER = ROOT / "crates" / "cian-server" / "src" / "main.rs"
# エンジンの要求の処理は、領域ごとのファイル（methods）に分けてある。
METHODS = ROOT / "crates" / "cian-server" / "src" / "methods"

# 設定画面に出さない API と、出さない理由の表である。
API_OK = {
    "set_option": "画面の本体。20 個ぜんぶ出ている",
    "ai": "AI の項目で出ている",
    "ssh": "SSH の項目で出ている",
    "set_keymap": "キー割当の項目で出ている（押して決める）",
    "snippets": "スニペットの項目で出ている",
    # 次の API は、画面より良い手段があるか、欄に収まらない形のため画面に出さない。
    "set_theme": "`:theme` のギャラリーで選ぶ。21 個を一覧から選ぶのは画面の仕事ではない",
    "font": "`cian.font{ face }` はウィンドウ版だけ。書体の一覧を出す手段がまだ無い",
    "ime": "IME の切替は外部コマンドを呼ぶ設定で、動くかどうかは機械による（`:ime` で試す）",
    "sharepoint": "会社ごとの対応表。行が長く、画面より init.lua が読みやすい",
    "open": "拡張子ごとの開き方。同上",
    "on_open": "Lua の関数そのもの。欄には入らない",
    "ai_context": "AI に渡す文脈。長い文章なので init.lua で",
    "spawn": "設定ではなく、init.lua から外部コマンドを起こすためのツール",
}

# 設定画面が行き先を出さないファイルと、出さない理由の表である。
FILE_OK = {
    "init.lua": "画面の本体",
    "ssh.lua": "SSH の項目が読み書きする",
}


def api_names() -> list[str]:
    text = LUA.read_text(encoding="utf-8")
    out: set[str] = set()
    for m in re.finditer(r"cian\.set\(\s*\n?\s*\"([a-z_]+)\"", text):
        out.add(m.group(1))
    return sorted(out)


def where_files() -> list[str]:
    """cian が読む設定ファイルの全部を、`cian-lua` の `CONFIG_FILES` から読む。
    `:log` と `:where` も同じ一覧を使うため、ほかの場所の配列は読まない。"""
    text = CONFIG_FILES_AT.read_text(encoding="utf-8")
    m = re.search(r"pub const CONFIG_FILES: \[&str; \d+\] = \[([^\]]*)\]", text)
    if not m:
        return []
    return re.findall(r'"([a-z_]+\.(?:lua|toml))"', m.group(1))


def named_in_screen() -> set[str]:
    """画面が「どこで直すか」を出しているファイル（`elsewhere` の表）。"""
    text = SCHEMA.read_text(encoding="utf-8")
    return set(re.findall(r'file:\s*"([a-z_]+\.(?:lua|toml))"', text))


def screen_touches() -> set[str]:
    """画面が実際に読み書きする API。エンジンの入口から数える。"""
    text = "\n".join(p.read_text(encoding="utf-8")
                     for p in [SERVER, *sorted(METHODS.glob("*.rs"))])
    out = set()
    if "settings_read" in text and "settings_schema::fields" in text:
        out.add("set_option")
    if 'get_field_in(&text, "ai"' in text or 'set_field_in(&out, "ai"' in text:
        out.add("ai")
    if "settings_ssh::set_host_in" in text or "settings_hosts_read" in text:
        out.add("ssh")
    if "settings_keymap::set_keymap_in" in text or "settings_keys_read" in text:
        out.add("set_keymap")
    if "settings_snips::set_snip_in" in text or "settings_snips_read" in text:
        out.add("snippets")
    return out


def main() -> int:
    listing = "--list" in sys.argv
    api = api_names()
    files = where_files()
    touched = screen_touches()
    named = named_in_screen()

    # 数える元の件数に下限を置き、下回ったら「読めていない」として失敗する。
    # 被覆率は読んだ一覧の割合しか表さず、一覧が縮んでも緑のままになるためである。
    if len(api) < 10 or len(files) < 7 or not touched:
        print("=" * 72)
        print(f"  数える元が読めていません。API {len(api)} 個 / ファイル {len(files)} 個"
              f" / 画面が触る {len(touched)} 個")
        print("  `cian.set(` の書き方か `cian_lua::CONFIG_FILES` が変わった可能性があります")
        print("=" * 72)
        return 1

    api_gap = [a for a in api if a not in touched and a not in API_OK]
    file_gap = [f for f in files if f not in named and f not in FILE_OK]
    # API_OK に理由を書いたのに、cian.set が登録しなくなった API である。免除が古いことを表す。
    stale = [a for a in API_OK if a not in api]

    print("=" * 72)
    print(f"  設定画面の被覆：API {len(touched)}/{len(api)} 個を直接触り、"
          f"ファイル {len(named)}/{len(files)} 個の行き先を出しています")
    print("=" * 72)
    if listing:
        print()
        print("  画面が直接触る   : " + " ".join(sorted(touched)))
        print("  画面が場所を出す : " + " ".join(sorted(named)))
        print()
        for a in api:
            if a in touched:
                continue
            print(f"    cian.{a:<12} {API_OK.get(a, '**理由が書かれていません**')}")
    bad = False
    if api_gap:
        bad = True
        print()
        print(f"  ✗ 画面からも見えず、理由も書かれていない API {len(api_gap)} 個:")
        for a in api_gap:
            print(f"      cian.{a}")
        print("    触るか、`API_OK` に**なぜ出さないのか**を書いてください")
    if file_gap:
        bad = True
        print()
        print(f"  ✗ 画面がどこで直すかを言っていない設定ファイル {len(file_gap)} 個:")
        for f in file_gap:
            print(f"      {f}")
        print("    `settings_schema::elsewhere` に足すか、`FILE_OK` に理由を")
    if stale:
        bad = True
        print()
        print(f"  ✗ 免除が古くなっています（もう API にありません）: {' '.join(stale)}")
    print("=" * 72)
    if bad:
        return 1
    print("  cian が読む設定は、画面が触るか、どこで直すかを画面が言っています")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
