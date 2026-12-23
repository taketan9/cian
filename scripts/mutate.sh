#!/usr/bin/env bash
# ファイルの文字列を置き換え、依頼された機能を消した場合に requests.py が失敗するかを確かめてから、元に戻す。
#   scripts/mutate.sh crates/cian-core/src/note.rs 'pub fn spans(' 'pub fn colours('
set -euo pipefail
cd "$(dirname "$0")/.."

file="${1:?1つ目の引数に、書き換えるファイルを指定してください}"
from="${2:?2つ目の引数に、置き換える前の文字列を指定してください}"
to="${3:?3つ目の引数に、置き換えた後の文字列を指定してください}"

[ -f "$file" ] || { echo "ファイルがありません: $file"; exit 1; }

before=$(python3 scripts/requests.py 2>&1 | grep -c "✗" || true)
if [ "$before" != "0" ]; then
    echo "書き換える前から、requests.py が $before 件失敗しています。先に直してください"
    exit 1
fi

keep=$(mktemp)
cp "$file" "$keep"
trap 'cp "$keep" "$file"; rm -f "$keep"' EXIT

FROM="$from" TO="$to" perl -0pi -e 's/\Q$ENV{FROM}\E/$ENV{TO}/g' "$file"
if ! grep -qF -- "$to" "$file"; then
    echo "置き換えられませんでした。$file に次の文字列がありません: $from"
    exit 1
fi

after=$(python3 scripts/requests.py 2>&1 | grep -c "✗" || true)
if [ "$after" = "0" ]; then
    echo "✗ 書き換えても requests.py が失敗しません: $file の「${from}」"
    echo "  gui/REQUESTS.ja.md の検査の正規表現が、別の箇所にも一致していないかを確認してください"
    exit 1
fi
echo "ok 書き換えると requests.py が $after 件失敗します: $file の「${from}」"
