#!/bin/sh
# ウィンドウ版の .app を作る。使い方は `bundle-gui.sh [--dock] [出力先.app]` である。--dock は Dock にも追加する。
# .app はリポジトリの gui/ を参照するため、gui/ を変えても作り直さなくてよい。
set -eu

root=$(cd "$(dirname "$0")/../.." && pwd)
dock=no
app=

for a in "$@"; do
    case "$a" in
        --dock) dock=yes ;;
        -*)     echo "使えない引数です: ${a}（使い方: bundle-gui.sh [--dock] [出力先.app]）" >&2; exit 2 ;;
        *)      app=$a ;;
    esac
done
app=${app:-/Applications/cian.app}
case "$app" in /*) ;; *) app=$(pwd)/$app ;; esac   # Dock の設定には絶対パスを書く必要がある

# Electron を run.sh と同じ順で探す。環境変数 CIAN_ELECTRON_DIST、リポジトリの隣の electron-v*、
# npm で入れたものの順である。
electron=
if [ -n "${CIAN_ELECTRON_DIST:-}" ] && [ -d "${CIAN_ELECTRON_DIST}/Electron.app" ]; then
    electron=$CIAN_ELECTRON_DIST/Electron.app
fi
if [ -z "$electron" ]; then
    for d in "$root"/../electron-v* "$root/gui/node_modules/electron/dist"; do
        [ -d "$d/Electron.app" ] && electron=$d/Electron.app && break
    done
fi
[ -n "$electron" ] || {
    echo "Electron が見つかりません。(cd gui && npm install) を実行してください" >&2
    exit 1
}

# .app を開いた後に問題になる不足を、先に表示する。後から用意できるため、.app の作成は続ける。
[ -f "$root/gui/vendor/monaco/vs/loader.js" ] \
    || echo "注意: gui/vendor が無いため、エディタを開けません。node gui/vendor.js を実行してください" >&2
ls "$root"/target/*/cian-server >/dev/null 2>&1 \
    || echo "注意: cian-server がまだありません。初回の起動でビルドします（数分かかります）" >&2

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
work=$tmp/cian.app

echo "Electron: $electron"
cp -R "$electron" "$work"
rm -rf "$work/Contents/_CodeSignature"   # 中身を変えるため、Electron の署名を残すと「壊れている」と表示される

# Electron の plist を土台に、名前とアイコンを cian のものに書き換える。
# CFBundleVersion は、中の Electron の版が分かるよう、Electron の値のまま残す。
plist=$work/Contents/Info.plist
set_key() {
    /usr/libexec/PlistBuddy -c "Set :$1 $2" "$plist" >/dev/null 2>&1 \
        || /usr/libexec/PlistBuddy -c "Add :$1 string $2" "$plist" >/dev/null
}
set_key CFBundleName cian
set_key CFBundleDisplayName cian
set_key CFBundleExecutable cian
set_key CFBundleIdentifier com.taketan.cian
set_key CFBundleIconFile cian.icns
set_key CFBundleShortVersionString "$version"

python3 "$root/packaging/macos/icns.py" "$work/Contents/Resources/cian.icns"
rm -f "$work/Contents/Resources/electron.icns"

# 起動スクリプトは、cian.app の中の Electron を起動する。Dock は、実行ファイルのある .app の名前と
# アイコンを表示するため、外にある Electron を起動すると、表示が Electron になる。
cat > "$work/Contents/MacOS/cian" <<LAUNCH
#!/bin/zsh
# cian の起動スクリプトである。Dock と Finder が Contents/MacOS/cian を実行する。
#
# Dock から開いた場合の PATH には cargo の場所が入っていないため、足す。
PATH=/usr/local/bin:/opt/homebrew/bin:\$PATH

# エンジンをビルドしてから開く。ビルドが失敗した場合も古いエンジンで開き、
# 失敗の理由を cian-launch.log に残す。エンジンの変更が反映されない場合に、原因を調べられる。
log=\${HOME}/Library/Logs/cian-launch.log
{
    echo "--- \$(date '+%Y-%m-%d %H:%M:%S')  $root"
    cd "$root" && cargo build --release -p cian-server
} > "\$log" 2>&1 || echo "cargo build が失敗しました（古いエンジンで開きます）: \$log" >> "\$log"

exec "\$0:A:h/Electron" "\$@"
LAUNCH
chmod +x "$work/Contents/MacOS/cian"

# Electron は、起動時に Resources/app の main.js を読む。リポジトリの gui/main.js を読み込む処理だけを書く。
mkdir -p "$work/Contents/Resources/app"
cat > "$work/Contents/Resources/app/package.json" <<JSON
{
  "name": "cian",
  "version": "$version",
  "private": true,
  "main": "main.js"
}
JSON
cat > "$work/Contents/Resources/app/main.js" <<JS
// リポジトリの gui/main.js を読み込む。gui/main.js の中の \`__dirname\` は gui/ を指すため、
// index.html・preload.js・engine.js もコピーせずに使える。
const fs = require('node:fs');
const body = '$root/gui/main.js';

if (fs.existsSync(body)) {
    require(body);
} else {
    // 何も表示せずに終わると利用者に理由が分からないため、ダイアログを表示してから終わる。
    const { app, dialog } = require('electron');
    app.whenReady().then(() => {
        dialog.showErrorBox('cian', 'cian の本体のファイルが見つかりません:\n' + body
            + '\n\nリポジトリの場所を変えた場合は、packaging/macos/bundle-gui.sh をもう一度実行してください');
        app.quit();
    });
}
JS

# .app が「壊れている」と表示されないよう、中身を全部置いた後で ad-hoc の署名を付ける。
# 配布用の署名と公証ではないため、作った Mac でだけ使える。
codesign --force --deep --sign - "$work" >/dev/null 2>&1 \
    || echo "注意: 署名できませんでした。起動はできますが、初回に警告が表示される場合があります" >&2

rm -rf "$app"
mkdir -p "$(dirname "$app")"
mv "$work" "$app" 2>/dev/null || { cp -R "$work" "$app" && rm -rf "$work"; }
trap - EXIT
rm -rf "$tmp"

lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
[ -x "$lsregister" ] && "$lsregister" -f "$app" >/dev/null 2>&1

echo "$app を作りました（cian ${version}）"

# Dock に追加した後、設定を読み直して、追加されたかを確かめる。Dock を再起動したときに、
# Dock が古い並びを書き戻し、追加が消える場合があるためである。
if [ "$dock" = yes ]; then
    in_dock() {
        defaults export com.apple.dock - 2>/dev/null \
            | plutil -p - 2>/dev/null \
            | grep -q "$(basename "$app")"
    }
    if in_dock; then
        echo "Dock には既に追加されています"
    else
        defaults write com.apple.dock persistent-apps -array-add "<dict><key>tile-data</key><dict><key>file-data</key><dict><key>_CFURLString</key><string>$app</string><key>_CFURLStringType</key><integer>0</integer></dict></dict></dict>"
        killall Dock
        sleep 3
        if in_dock; then
            echo "Dock に追加しました"
        else
            echo "Dock に追加できませんでした。--dock を付けて、もう一度実行してください" >&2
            exit 1
        fi
    fi
fi
