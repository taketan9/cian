#!/usr/bin/env python3
"""Windows の資材に同梱する vim を配布元から取得し、端末版の vim に要るファイルだけを残す。
cian-src-win.zip と cian-source-offline.zip の両方が呼ぶ。版は VERSION だけで決める。
"""

import io
import os
import shutil
import sys
import urllib.request
import zipfile

# 出力を UTF-8 に切り替える。Windows の runner の stdout は cp1252 で、日本語の print が
# 失敗するためである。呼び出し側の `PYTHONIOENCODING` には頼らない。
for stream in (sys.stdout, sys.stderr):
    if hasattr(stream, "reconfigure"):
        stream.reconfigure(encoding="utf-8", errors="replace")

# 配布元は https://github.com/vim/vim-win32-installer/releases である。版は固定し、
# 上げる場合は VERSION を手で書き換える。常に最新を取得すると、配布する vim が気づかないうちに変わる。
VERSION = "9.2.1122"
URL = (
    "https://github.com/vim/vim-win32-installer/releases/download"
    f"/v{VERSION}/gvim_{VERSION}_x64.zip"
)

# vim の実行に要るファイルである。`vim64.dll` が本体で、`vim.exe` が起動用の実行ファイルである。
# `xxd` と `diff` は vim が `:%!xxd` と `vimdiff` で呼ぶ。
BINARIES = [
    "vim.exe",
    "vim64.dll",
    "libiconv-2.dll",
    "libintl-8.dll",
    "libsodium.dll",
    "xxd.exe",
    "diff.exe",
]

# vim のランタイムである。構文の色分けとインデントの定義を含むため、削ると色分けが表示されない。
RUNTIME_DIRS = [
    "syntax",
    "ftplugin",
    "indent",
    "autoload",
    "colors",
    "plugin",
    "compiler",
    "keymap",
]
RUNTIME_FILES = [
    "defaults.vim",
    "filetype.vim",
    "ftplugin.vim",
    "ftplugof.vim",
    "indent.vim",
    "menu.vim",
    "scripts.vim",
    "synmenu.vim",
    "optwin.vim",
    "rgb.txt",
    # vim は charityware で、再配布する場合は LICENSE.txt を一緒に配る。
    "LICENSE.txt",
]


def wanted(rel: str) -> bool:
    """zip の中のパス `vim/vim92/…` のうち、残すものなら True を返す。"""
    parts = rel.split("/")
    # `vim/<版>/…` の形以外のパス（zip の最上位の install.exe など）は残さない。
    if len(parts) < 3 or parts[0] != "vim":
        return False
    tail = parts[2:]
    if len(tail) == 1:
        return tail[0] in BINARIES or tail[0] in RUNTIME_FILES
    return tail[0] in RUNTIME_DIRS


def main() -> int:
    out = sys.argv[1] if len(sys.argv) > 1 else "vim"
    print(f"vim {VERSION} をダウンロードします")
    with urllib.request.urlopen(URL) as r:
        blob = r.read()
    print(f"  取得 {len(blob) / 1024 / 1024:.1f} MB")

    if os.path.isdir(out):
        shutil.rmtree(out)

    kept = 0
    total = 0
    with zipfile.ZipFile(io.BytesIO(blob)) as z:
        for info in z.infolist():
            if info.is_dir() or not wanted(info.filename):
                continue
            # `vim/vim92/syntax/c.vim` → `<out>/vim92/syntax/c.vim`
            rel = info.filename.split("/", 1)[1]
            dest = os.path.join(out, *rel.split("/"))
            os.makedirs(os.path.dirname(dest), exist_ok=True)
            with z.open(info) as src, open(dest, "wb") as dst:
                shutil.copyfileobj(src, dst)
            kept += 1
            total += info.file_size

    # 展開先に vim.exe とランタイムのフォルダがあるかを最後に調べる。取得に失敗したまま続けると、
    # vim の入っていない資材を配ることになるためである。
    exe = None
    for root, _, files in os.walk(out):
        if "vim.exe" in files:
            exe = os.path.join(root, "vim.exe")
            break
    if exe is None:
        print("展開先に vim.exe がありません。配布元の zip の構成が変わった場合は、wanted() を直してください")
        return 1
    for name in RUNTIME_DIRS:
        if not os.path.isdir(os.path.join(os.path.dirname(exe), name)):
            print(f"展開先に {name}/ がありません。配布元の zip の構成が変わった場合は、RUNTIME_DIRS を直してください")
            return 1

    print(f"  残した {kept} ファイル / {total / 1024 / 1024:.1f} MB")
    print(f"  {os.path.relpath(exe)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
