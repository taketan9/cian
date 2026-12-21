#!/usr/bin/env python3
"""設定画面が、cian の設定の**どこまで**を触れているか。

設定画面が実装とずれていないかを確かめる。ずれると、`ssh.lua` の行き先の
ような間違いが表に出ない。

**画面に出ないものは、無いことにされる。** `Options` の 20 個と `cian.ai{}` と
SSH ホストは触れるが、cian が読む設定はそれだけではない。キー割当も
ブックマークもマクロもテーマもある。画面がそれらに一言も触れなければ、
「設定画面に無い＝設定できない」と読まれる。

    python3 scripts/settingscover.py          # 被覆
    python3 scripts/settingscover.py --list   # 一つずつ

## 何と何を比べているか

* **観点 A：`cian.*` の API**（`cian-lua/src/lib.rs` の `cian.set(…)`）。
  init.lua に書けることの全部
* **観点 B：`:where` が挙げるファイル**（`cian-tui/src/actions/reports.rs`）。cian が
  読む設定ファイルの全部

どちらも「画面が触る」か「画面が**どこで直すか**を出している」
（`settings_schema::elsewhere`）のどちらかであること。片方も無いものは、
**画面から見えない設定**として挙げる。

**免除には理由を書く。** `configcover.py` と同じで、消すのではなく
「なぜ画面に出さないのか」を残す。

## 下限

`keycover.py` が 72 → 2 種に落ちたまま百分率を出し続けた形を避ける。
数える元が読めなくなったら、それは「全部触れている」ではなく「読めていない」。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LUA = ROOT / "crates" / "cian-lua" / "src" / "lib.rs"
SCHEMA = ROOT / "crates" / "cian-lua" / "src" / "settings_schema.rs"
# cian が読む設定ファイルの一覧である。端末版も engine もここを歩く。
CONFIG_FILES_AT = ROOT / "crates" / "cian-lua" / "src" / "lib.rs"
RENDERER = ROOT / "gui" / "renderer.js"
SERVER = ROOT / "crates" / "cian-server" / "src" / "main.rs"
# エンジンの要求の処理は、領域ごとのファイル（methods）に分けてある。
METHODS = ROOT / "crates" / "cian-server" / "src" / "methods"

# 画面に出さない API と、その理由である。**理由が要る。**
API_OK = {
    "set_option": "画面の本体。20 個ぜんぶ出ている",
    "ai": "AI の項目で出ている",
    "ssh": "SSH の項目で出ている",
    "set_keymap": "キー割当の項目で出ている（押して決める）",
    "snippets": "スニペットの項目で出ている",
    # 出さないもの：どれも「画面より良い方法がある」か「形が畳めない」。
    "set_theme": "`:theme` のギャラリーで選ぶ。21 個を一覧から選ぶのは画面の仕事ではない",
    "font": "`cian.font{ face }` はウィンドウ版だけ。書体の一覧を出す手段がまだ無い",
    "ime": "IME の切替は外部コマンドを呼ぶ設定で、動くかどうかは機械による（`:ime` で試す）",
    "sharepoint": "会社ごとの対応表。行が長く、画面より init.lua が読みやすい",
    "open": "拡張子ごとの開き方。同上",
    "on_open": "Lua の関数そのもの。欄には入らない",
    "ai_context": "AI に渡す文脈。長い文章なので init.lua で",
    "spawn": "設定ではなく、init.lua から外部コマンドを起こすためのツール",
}

# 画面に出さないファイルと、その理由である。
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
    """cian が読む設定ファイルの全部（`:log` と `:where` が挙げるもの）。

    `actions.rs` に直書きされた配列を読むと、設定を足した日に取り残される。いまは
    **`cian-lua` の `CONFIG_FILES` が正**で、端末版も engine もそこを歩く
    一覧が2か所にあると、片方に足した日にこの検査が古いほうを数える。
    """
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

    # **下限である。** 読めなくなったら「全部触れている」ではなく「読めていない」。
    #
 # ファイルの下限を 5 から 7 に上げた。一覧が
    # `cian-lua::CONFIG_FILES` に移った日に変異テストをして、**init.lua を
    # 1行消しても 6/6 で緑のまま**だったからである。被覆率は「読んだ一覧の
    # 何割か」しか答えないので、一覧そのものが縮んだことは数では出ない。
    if len(api) < 10 or len(files) < 7 or not touched:
        print("=" * 72)
        print(f"  数える元が読めていません。API {len(api)} 個 / ファイル {len(files)} 個"
              f" / 画面が触る {len(touched)} 個")
        print("  `cian.set(` の書き方か `cian_lua::CONFIG_FILES` が変わった可能性があります")
        print("=" * 72)
        return 1

    api_gap = [a for a in api if a not in touched and a not in API_OK]
    file_gap = [f for f in files if f not in named and f not in FILE_OK]
    # 理由を書いたのに、画面も触っていて、`elsewhere` にも出ていないものである。
    # 免除が古くなっている合図。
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
