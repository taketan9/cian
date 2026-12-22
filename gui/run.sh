#!/bin/sh
# cian（Electron 版）を起動する。run.bat と同じ順に、環境変数・リポジトリの隣の配布版・npm で入れたものを探す。
# 見つからない場合は、探した場所を表示して終わる。
set -eu

here=$(cd "$(dirname "$0")" && pwd)
found=""

if [ -n "${CIAN_ELECTRON:-}" ] && [ -x "$CIAN_ELECTRON" ]; then
    found="$CIAN_ELECTRON"
fi

if [ -z "$found" ]; then
    for d in "$here"/../../electron-v*; do
        # 配布版の Electron は、.app の中か展開したフォルダの直下に実行ファイルを置く。
        for candidate in \
            "$d/Electron.app/Contents/MacOS/Electron" \
            "$d/electron"
        do
            [ -x "$candidate" ] && found="$candidate" && break 2
        done
    done
fi

if [ -z "$found" ]; then
    for candidate in \
        "$here/node_modules/electron/dist/Electron.app/Contents/MacOS/Electron" \
        "$here/node_modules/electron/dist/electron"
    do
        [ -x "$candidate" ] && found="$candidate" && break
    done
fi

if [ -z "$found" ]; then
    echo "Electron が見つかりません。探した場所:" >&2
    echo "  1. \$CIAN_ELECTRON  (いまの値: '${CIAN_ELECTRON:-}')" >&2
    echo "  2. $here/../../electron-v*/" >&2
    echo "  3. $here/node_modules/electron/dist/" >&2
    exit 1
fi

# エンジンが無い場合、空のウィンドウを表示する前にエラーを表示する。
if [ ! -x "$here/cian-server" ] \
   && [ ! -x "$here/../target/release/cian-server" ] \
   && [ ! -x "$here/../target/debug/cian-server" ]; then
    echo "cian-server がありません: cargo build --release -p cian-server" >&2
    exit 1
fi

# エディタの資材が無い場合、エディタを開く前に警告を表示する。
if [ ! -f "$here/vendor/monaco/vs/loader.js" ]; then
    echo "gui/vendor がありません（エディタは開けません）: node gui/vendor.js" >&2
fi

echo "Electron: $found"
exec "$found" "$here" "$@"
