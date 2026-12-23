#!/usr/bin/env python3
"""cian の設定の API と設定ファイルを、設定画面で変更できるか、変更する場所を画面に表示しているかを調べる。
設定画面に出さないものは、API_OK と FILE_OK に理由を書く（`--list` で1つずつ表示する）。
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
    # 設定画面で変更できる API は書かない。書くと、設定画面から機能が消えても検知できないためである。
    # 次の API は、別の手段で設定するか、入力欄に収まらない形のため、設定画面に出さない。
    "set_theme": "`:theme` の一覧で、見た目を確かめながら選ぶ",
    "font": "`cian.font{ face }` はウィンドウ版だけの設定で、書体の一覧を表示する画面が無い",
    "ime": "IME を切り替える外部コマンドの設定で、使えるコマンドがパソコンごとに違う（`:ime` で試す）",
    "sharepoint": "会社ごとの対応表。1行が長いため、init.lua に書く",
    "open": "拡張子ごとの開き方の対応表。1行が長いため、init.lua に書く",
    "on_open": "Lua の関数を渡す設定のため、入力欄に書けない",
    "ai_context": "AI に渡す説明の文章。長いため、init.lua に書く",
    "spawn": "設定ではなく、init.lua から外部コマンドを起動する関数",
}

# 設定画面が行き先を出さないファイルと、出さない理由の表である。
FILE_OK = {
    "init.lua": "設定画面の各項目が読み書きする",
    "ssh.lua": "設定画面の SSH の項目が読み書きする",
}


def api_names() -> list[str]:
    text = LUA.read_text(encoding="utf-8")
    out: set[str] = set()
    for m in re.finditer(r"cian\.set\(\s*\n?\s*\"([a-z_]+)\"", text):
        out.add(m.group(1))
    return sorted(out)


def where_files() -> list[str]:
    """cian が読む設定ファイルの全部を、`cian-lua` の `CONFIG_FILES` から読む。
    `:log` と `:where` も CONFIG_FILES を使うため、ほかの配列は調べない。"""
    text = CONFIG_FILES_AT.read_text(encoding="utf-8")
    m = re.search(r"pub const CONFIG_FILES: \[&str; \d+\] = \[([^\]]*)\]", text)
    if not m:
        return []
    return re.findall(r'"([a-z_]+\.(?:lua|toml))"', m.group(1))


def named_in_screen() -> set[str]:
    """設定画面が「変更する場所」として表示するファイルの名前を、`elsewhere` の表から返す。"""
    text = SCHEMA.read_text(encoding="utf-8")
    return set(re.findall(r'file:\s*"([a-z_]+\.(?:lua|toml))"', text))


def screen_touches() -> set[str]:
    """設定画面から変更できる API の名前を返す。エンジンに読む処理と書く処理の両方があるかで判断する。"""
    text = "\n".join(p.read_text(encoding="utf-8")
                     for p in [SERVER, *sorted(METHODS.glob("*.rs"))])
    out = set()
    if "settings_read" in text and "settings_schema::fields" in text:
        out.add("set_option")
    if 'get_field_in(&text, "ai"' in text and 'set_field_in(&out, "ai"' in text:
        out.add("ai")
    if "settings_ssh::set_host_in" in text and "settings_hosts_read" in text:
        out.add("ssh")
    if "settings_keymap::set_keymap_in" in text and "settings_keys_read" in text:
        out.add("set_keymap")
    if "settings_snips::set_snip_in" in text and "settings_snips_read" in text:
        out.add("snippets")
    return out


def main() -> int:
    listing = "--list" in sys.argv
    api = api_names()
    files = where_files()
    touched = screen_touches()
    named = named_in_screen()

    # 読み取った件数に下限を置く。割合だけを見ると、API やファイルの一覧を
    # 読み取れずに件数が減っても合格になるためである。
    if len(api) < 10 or len(files) < 7 or not touched:
        print("=" * 72)
        print(f"  設定の一覧を読み取れません。API {len(api)} 個（下限 10）/ ファイル {len(files)} 個（下限 7）"
              f" / 設定画面で変更できる API {len(touched)} 個（下限 1）")
        print("  `cian.set(` の書き方か `cian_lua::CONFIG_FILES` が変わった場合は、"
              "scripts/settingscover.py を直してください")
        print("=" * 72)
        return 1

    api_gap = [a for a in api if a not in touched and a not in API_OK]
    file_gap = [f for f in files if f not in named and f not in FILE_OK]
    # 設定画面で変更できるのに、出さない理由も書いてある API である。残すと、機能が消えたときに検知できない。
    doubled = [a for a in API_OK if a in touched]
    # API_OK に理由を書いたのに、cian.set が登録しなくなった API である。免除が古いことを表す。
    stale = [a for a in API_OK if a not in api]

    print("=" * 72)
    print(f"  設定画面で変更できる API {len(touched)}/{len(api)} 個、"
          f"設定画面が変更する場所を表示するファイル {len(named)}/{len(files)} 個")
    print("=" * 72)
    if listing:
        print()
        print("  設定画面で変更できる API       : " + " ".join(sorted(touched)))
        print("  変更する場所を表示するファイル : " + " ".join(sorted(named)))
        print()
        for a in api:
            if a in touched:
                continue
            print(f"    cian.{a:<12} {API_OK.get(a, '**理由が書かれていません**')}")
    bad = False
    if api_gap:
        bad = True
        print()
        print(f"  ✗ 設定画面で変更できず、理由も書かれていない API {len(api_gap)} 個:")
        for a in api_gap:
            print(f"      cian.{a}")
        print("    設定画面に足すか、scripts/settingscover.py の `API_OK` に、出さない理由を書いてください")
    if file_gap:
        bad = True
        print()
        print(f"  ✗ 設定画面が変更する場所を表示していない設定ファイル {len(file_gap)} 個:")
        for f in file_gap:
            print(f"      {f}")
        print("    `settings_schema::elsewhere` に足すか、scripts/settingscover.py の `FILE_OK` に理由を書いてください")
    if stale:
        bad = True
        print()
        print(f"  ✗ `API_OK` に、cian-lua に無い API が残っています。行を消してください: {' '.join(stale)}")
    if doubled:
        bad = True
        print()
        print(f"  ✗ 設定画面で変更できる API が `API_OK` にあります。行を消してください: {' '.join(doubled)}")
    print("=" * 72)
    if bad:
        return 1
    print("  cian が読む設定は、設定画面で変更できるか、変更する場所か理由が書いてあります")
    print("=" * 72)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
