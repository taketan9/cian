#!/usr/bin/env python3
"""ソースのコメントの指摘を、ファイルごと・項目ごとに数えて記録ファイルの上限と比べる。
使い方は docs/cleanup-plan.ja.md にあり、判定は skill の comment-review と同じである。"""
from __future__ import annotations

import importlib.util
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LEDGER = ROOT / "scripts" / "comments.json"
# CI は手元の skill を持たないため、リポジトリに置いた comment_review.py で判定する。
COPY = ROOT / "scripts" / "comment_review.py"
SKILL = Path.home() / ".claude" / "skills" / "comment-review" / "comment_diff.py"

# 指摘の文の頭から項目を決める。上から順に照合し、最初に一致した項目で数える。
ITEMS = [
    ("長さ", re.compile(r"^(?:長い|1行が長い|1文が長い)")),
    ("太字", re.compile(r"^太字")),
    ("指示語", re.compile(r"^指示語")),
    ("AI的な言い回し", re.compile(r"^AI的な言い回し")),
    ("作った言い回し", re.compile(r"^作った言い回し")),
    ("ダッシュ", re.compile(r"^ダッシュ")),
    ("日付", re.compile(r"^日付")),
    ("経緯", re.compile(r"^経緯")),
    ("macOS", re.compile(r"^macOS")),
]
# 日本語を含まず、英単語が3つ以上並ぶ塊を英語のコメントとして数える。コメントは日本語で書く決まりのためである。
ENGLISH = re.compile(r"[A-Za-z]{2,}[ ,.'()-]+[A-Za-z]{2,}[ ,.'()-]+[A-Za-z]{2,}")
JA = re.compile(r"[ぁ-んァ-ヶ一-龠]")
# 同梱した外部の部品は数えない。comment_review.py は skill のコピーで、中身は skill の側で直すため数えない。
SKIP = re.compile(r"^(?:gui/vendor/|gui/node_modules/)|\.min\.js$|^scripts/comment_review\.py$")
# 件数の下限である。数える対象を取りこぼした場合に、0件のまま合格するのを防ぐ。
LEAST_FILES = 150


def load(path: Path):
    """comment-review の判定のモジュールを読み込む。"""
    spec = importlib.util.spec_from_file_location("comment_review", path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def without_markers(text: str) -> str:
    """kotoba.py の対象外の目印の行を落とす。手元の skill と比べる際、目印だけの違いを許すためである。"""
    return "\n".join(x for x in text.splitlines() if not x.startswith("# 規則の本文"))


def drift() -> str:
    """手元の skill と comment_review.py の中身が違う場合に、理由の文を返す。"""
    if not SKILL.exists():
        return ""
    if without_markers(SKILL.read_text(encoding="utf-8")) != without_markers(COPY.read_text(encoding="utf-8")):
        return (f"{COPY.relative_to(ROOT)} が {SKILL} と違います。"
                "skill の判定が変わった場合は、comment_review.py にコピーしてください")
    return ""


def files(cd) -> list[str]:
    """数える対象のソースを返す。git add の前の新しいファイルも数えるため、無視の設定に無い未追跡のファイルを含める。"""
    out = subprocess.run(["git", "-c", "core.quotepath=false", "ls-files", "--cached", "--others", "--exclude-standard"], cwd=ROOT,
                         capture_output=True, text=True, check=True).stdout.splitlines()
    return sorted(f for f in out if Path(f).suffix in cd.CODE_EXT and not SKIP.search(f))


def count(cd) -> tuple[dict, list]:
    """{ファイル: {項目: 件数}} と、表示用の (ファイル, 行, 項目, 指摘) の一覧を返す。"""
    coined = cd.load_coined(str(ROOT))
    counts: dict = {}
    listing = []
    for f in files(cd):
        for _path, start, lines in cd.added_blocks(None, [str(ROOT / f)]):
            found = []
            for msg in cd.findings(lines, coined):
                item = next((name for name, rx in ITEMS if rx.search(msg)), None)
                if item:
                    found.append((item, msg))
            text = " ".join(lines)
            if ENGLISH.search(text) and not JA.search(text):
                found.append(("英語", "英語のコメント（日本語の である調 で書く）"))
            for item, msg in found:
                counts.setdefault(f, {})
                counts[f][item] = counts[f].get(item, 0) + 1
                listing.append((f, start, item, msg))
    return counts, listing


def main() -> int:
    cd = load(COPY)
    why = drift()
    if why:
        print(f"NG: {why}")
        return 1
    counts, listing = count(cd)
    if "--list" in sys.argv:
        only = next((a for a in sys.argv[1:] if not a.startswith("--")), "")
        for f, start, item, msg in listing:
            if only in f or only == item:
                print(f"{f}:{start}  {item}  {msg}")
    total = sum(sum(v.values()) for v in counts.values())
    seen = len(files(cd))
    if seen < LEAST_FILES:
        print(f"NG: 数えたファイルが {seen} 個しかありません（下限 {LEAST_FILES}）。files() が対象を取りこぼしていないかを確認してください")
        return 1
    ledger = json.loads(LEDGER.read_text(encoding="utf-8")) if LEDGER.exists() else {}
    rose = [(f, item, n, ledger.get(f, {}).get(item, 0))
            for f, items in counts.items() for item, n in items.items()
            if n > ledger.get(f, {}).get(item, 0)]
    if "--update" in sys.argv:
        if rose and "--allow-rise" not in sys.argv:
            for f, item, n, cap in rose:
                print(f"増えています: {f} {item} {n}件（上限 {cap}件）")
            print("NG: 増えた項目があるため、上限を更新しません")
            return 1
        LEDGER.write_text(json.dumps(counts, ensure_ascii=False, indent=1, sort_keys=True) + "\n", encoding="utf-8")
        print(f"上限を更新しました: {total}件")
        return 0
    if rose:
        for f, item, n, cap in rose:
            print(f"増えています: {f} {item} {n}件（上限 {cap}件）")
        print("NG: コメントの指摘が上限より増えました。--list <ファイル> で一覧を表示し、直してください")
        return 1
    cap_total = sum(sum(v.values()) for v in ledger.values())
    by_item: dict = {}
    for items in counts.values():
        for item, n in items.items():
            by_item[item] = by_item.get(item, 0) + n
    print("、".join(f"{k} {v}" for k, v in sorted(by_item.items(), key=lambda x: -x[1])))
    print(f"OK: コメントの指摘は {total}件です（上限の合計 {cap_total}件、{seen}ファイル）")
    if total < cap_total:
        print("減った分は python3 scripts/comments.py --update で上限を下げてください")
    return 0


if __name__ == "__main__":
    sys.exit(main())
