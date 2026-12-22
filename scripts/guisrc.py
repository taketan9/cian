"""ウィンドウ版の画面のソース（gui/index.html が読み込む JavaScript）を、読み込みの順に返す。

一覧は index.html の <script> から取る。検査が名前を並べると、足したファイルが検査から外れるためである。
"""
from __future__ import annotations

import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GUI = ROOT / "gui"

# FLOOR は、index.html から取れる画面のファイルの数の下限である。<script> の書き方が変わって取りこぼした
# 場合に、検査が少ないファイルを見て ok を返さないようにするためである。
FLOOR = 20


def renderer_files() -> list[Path]:
    """index.html が読み込む画面のファイルを、読み込みの順に返す。外部の部品（vendor/）は除く。"""
    html = (GUI / "index.html").read_text(encoding="utf-8")
    names = re.findall(r'<script src="([^"]+\.js)"></script>', html)
    files = [GUI / n for n in names if not n.startswith("vendor/")]
    missing = [str(f.relative_to(ROOT)) for f in files if not f.is_file()]
    if missing:
        raise SystemExit(f"index.html が読み込むファイルがありません: {', '.join(missing)}")
    if len(files) < FLOOR:
        raise SystemExit(f"index.html から画面のファイルが {len(files)} 個しか取れません（下限 {FLOOR}）")
    return files


def rel(f: Path) -> str:
    """報告に使う、リポジトリの最上位からのパスを返す。"""
    return f.relative_to(ROOT).as_posix()


def renderer_text() -> str:
    """画面のファイルを読み込みの順につなげて返す。ファイルの境目には改行を1つ入れる。"""
    return "\n".join(f.read_text(encoding="utf-8") for f in renderer_files())
