#!/usr/bin/env python3
"""公開済みの Release に資材を1つ足す。使い方は `release-asset.py v3.0.1 --zip <資材名>` である。
ダウンロードした資材を照合して zip にし、SHA256SUMS に1行を足す。アップロードした後に、もう一度照合する。
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SUMS = "SHA256SUMS"


def run(*args: str, **kw) -> subprocess.CompletedProcess:
    """`gh` を実行する。失敗した場合は gh のエラーメッセージを出して止める。"""
    p = subprocess.run(args, capture_output=True, text=True, **kw)
    if p.returncode != 0:
        sys.exit(f"✗ {' '.join(args)}\n{p.stderr.strip() or p.stdout.strip()}")
    return p


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def make_zip(src: Path, dest: Path) -> None:
    """src だけを、元の名前のまま zip の直下に入れる。OS の zip コマンドは拡張属性や
    `__MACOSX` を混ぜる場合があるため、`zipfile` で入れるものを1つずつ決める。"""
    with zipfile.ZipFile(dest, "w", zipfile.ZIP_DEFLATED) as z:
        z.write(src, arcname=src.name)


def zip_holds_exactly(zip_path: Path, name: str, want_sha: str) -> None:
    """zip の中身が name の1つだけで、元と同じ SHA-256 かを調べる。
    名前だけ合っていて中身が違う資材を公開しないためである。"""
    with zipfile.ZipFile(zip_path) as z:
        names = z.namelist()
        if names != [name]:
            sys.exit(f"✗ zip の中身が {names} です。{name} の1つだけにしてください")
        got = hashlib.sha256(z.read(name)).hexdigest()
    if got != want_sha:
        sys.exit(f"✗ zip から取り出したファイルが、元のファイルと違います\n  元  {want_sha}\n  zip {got}")


def merge_sums(existing: str, name: str, digest: str) -> str:
    """`SHA256SUMS` に1行足す。既存の行は変えず、`sha256sum cian-*` と同じ名前の辞書順に並べる。"""
    lines = [l for l in existing.splitlines() if l.strip()]
    for l in lines:
        if l.split(maxsplit=1)[1:] == [name]:
            sys.exit(f"✗ {name} の行は既に {SUMS} にあります")
    lines.append(f"{digest}  {name}")
    lines.sort(key=lambda l: l.split(maxsplit=1)[1])
    return "\n".join(lines) + "\n"


def assets_of(tag: str, repo: str) -> list[str]:
    out = run("gh", "release", "view", tag, "-R", repo, "--json", "assets").stdout
    return [a["name"] for a in json.loads(out)["assets"]]


def prepare_zip(args, have: list, work: Path) -> tuple:
    """Release の資材をダウンロードし、公開中の SHA256SUMS で照合してから zip にする。(zip の名前, zip のパス) を返す。"""
    if args.zip not in have:
        sys.exit(f"✗ {args.tag} の Release に {args.zip} がありません")
    name = args.zip + ".zip"
    if name in have:
        sys.exit(f"✗ {name} は既に Release にあります。release-asset.py は、既にある資材を差し替えません")

    # ① 公開中の資材をダウンロードする。ビルドし直すと、公開中の資材と中身が変わるためである。
    print(f"① {args.zip} をダウンロードします")
    run("gh", "release", "download", args.tag, "-R", args.repo,
        "-p", args.zip, "-p", SUMS, "-D", str(work))
    src = work / args.zip

    # ② ダウンロードした資材を、公開中の SHA256SUMS で照合する。
    sums = (work / SUMS).read_text()
    want = next((l.split()[0] for l in sums.splitlines()
                 if l.split(maxsplit=1)[1:] == [args.zip]), None)
    if want is None:
        sys.exit(f"✗ {SUMS} に {args.zip} の行がありません")
    got = sha256(src)
    if got != want:
        sys.exit(f"✗ ダウンロードした資材が {SUMS} と一致しません\n  {SUMS} {want}\n  資材       {got}")
    print(f"② {SUMS} と一致しました  {got}")

    # ③④ zip を作り、中身を取り出して元と比べる。
    out = work / name
    make_zip(src, out)
    zip_holds_exactly(out, args.zip, got)
    print(f"③④ {name} を作りました。{out.stat().st_size:,} バイトで、取り出した中身は元と一致します")
    return name, out


def prepare_local(args, have: list, work: Path) -> tuple:
    """手元のファイルを作業用ディレクトリにコピーし、公開中の SHA256SUMS をダウンロードする。(名前, コピーのパス) を返す。"""
    local = Path(args.add)
    if not local.is_file():
        sys.exit(f"✗ {local} がありません")
    name = local.name
    if name in have:
        sys.exit(f"✗ {name} は既に Release にあります。release-asset.py は、既にある資材を差し替えません")
    out = work / name
    shutil.copy2(local, out)
    run("gh", "release", "download", args.tag, "-R", args.repo,
        "-p", SUMS, "-D", str(work))
    print(f"①〜④ 手元の {name} をそのまま使います（{out.stat().st_size:,} バイト）")
    return name, out


def append_sums(work: Path, name: str, out: Path) -> None:
    """SHA256SUMS に1行を足す。既にある行が1つでも変わった場合は中止する。"""
    # ⑤ SHA256SUMS に1行を足し、既にある行が変わっていないことを確かめる。
    before = (work / SUMS).read_text()
    after = merge_sums(before, name, sha256(out))
    kept = [l for l in after.splitlines() if not l.endswith(f"  {name}")]
    if sorted(kept) != sorted(l for l in before.splitlines() if l.strip()):
        sys.exit(f"✗ {SUMS} の既にある行が変わったため、アップロードせずに中止しました")
    (work / SUMS).write_text(after)
    print(f"⑤ {SUMS} に1行を足しました（既にある {len(kept)} 行は変えていません）")


def verify_release(args, work: Path) -> None:
    """Release の資材をすべてダウンロードし、SHA256SUMS と1点ずつ照合する。一致しない場合は失敗で終わる。"""
    # ⑦ アップロードが途中で壊れていないかを、公開中の資材で確かめる。
    check = work / "verify"
    check.mkdir()
    run("gh", "release", "download", args.tag, "-R", args.repo, "-D", str(check))
    sums = (check / SUMS).read_text()
    bad = []
    for line in sums.splitlines():
        if not line.strip():
            continue
        digest, fname = line.split(maxsplit=1)
        f = check / fname
        if not f.is_file():
            bad.append(f"{fname}: Release にありません")
        elif sha256(f) != digest:
            bad.append(f"{fname}: ハッシュが {SUMS} と一致しません")
    if bad:
        sys.exit("✗ アップロードした後の照合が失敗しました:\n  " + "\n  ".join(bad))
    print(f"⑦ 公開中の資材をダウンロードし、{len(sums.splitlines())} 点すべてが {SUMS} と一致しました")


def main() -> int:
    ap = argparse.ArgumentParser(description="公開済みの Release に資材を1つ足す")
    ap.add_argument("tag", nargs="?", help="足す先のタグ（例: v3.0.1）")
    g = ap.add_mutually_exclusive_group()
    g.add_argument("--zip", metavar="資材名",
                   help="Release にある資材を zip にして足す")
    g.add_argument("--add", metavar="パス", help="手元のファイルをそのまま足す")
    ap.add_argument("--repo", default="taketan9/cian")
    ap.add_argument("--dry-run", action="store_true",
                    help="アップロードの直前まで実行して止める")
    ap.add_argument("--self-test", action="store_true", help=argparse.SUPPRESS)
    args = ap.parse_args()

    if args.self_test:
        return self_test()
    if not args.tag:
        ap.error("資材を足すタグを指定してください（例: v3.0.1）")
    if not (args.zip or args.add):
        ap.error("--zip か --add のどちらかを指定してください")

    work = Path(tempfile.mkdtemp(prefix="cian-release-"))
    try:
        have = assets_of(args.tag, args.repo)
        print(f"{args.tag} の資材: {', '.join(have)}")

        if args.zip:
            name, out = prepare_zip(args, have, work)
        else:
            name, out = prepare_local(args, have, work)
        append_sums(work, name, out)

        if args.dry_run:
            print(f"\n--dry-run のため、アップロードせずに止めました。作ったファイルは {work} にあります")
            return 0

        # ⑥ アップロードする。SHA256SUMS は Release に既にあるため、--clobber で置き換える。
        run("gh", "release", "upload", args.tag, str(out), "-R", args.repo)
        run("gh", "release", "upload", args.tag, str(work / SUMS),
            "-R", args.repo, "--clobber")
        print("⑥ アップロードしました")

        verify_release(args, work)
        print(f"\n✓ {args.tag} に {name} を足しました")
        return 0
    finally:
        if not args.dry_run:
            shutil.rmtree(work, ignore_errors=True)


def self_test() -> int:
    """ネットワークを使わない2つの処理（zip の作成と `SHA256SUMS` の追記）を試す。
    余計なファイルの入った zip と重複した行を渡し、失敗で終わることも確かめる。"""
    d = Path(tempfile.mkdtemp(prefix="cian-selftest-"))
    try:
        src = d / "cian-server-win-x64.exe"
        src.write_bytes(os.urandom(4096))
        want = sha256(src)
        z = d / "cian-server-win-x64.exe.zip"
        make_zip(src, z)
        zip_holds_exactly(z, src.name, want)
        with zipfile.ZipFile(z) as zf:
            assert zf.namelist() == [src.name], zf.namelist()
        print("  zip: ファイルが1つだけ、元の名前で直下に入り、中身も元と一致する ok")

        # 余計なファイルが入った zip を、失敗にするかを確かめる。
        bad = d / "bad.zip"
        with zipfile.ZipFile(bad, "w") as zf:
            zf.write(src, arcname=src.name)
            zf.writestr("__MACOSX/._x", b"junk")
        try:
            zip_holds_exactly(bad, src.name, want)
        except SystemExit:
            print("  zip: 余計なファイルが入っていれば失敗で終わる ok")
        else:
            sys.exit("✗ 余計なファイルが入った zip を、失敗にしませんでした")

        before = ("aaa  cian-gui-win-x64.zip\n"
                  "bbb  cian-server-win-x64.exe\n")
        after = merge_sums(before, "cian-server-win-x64.exe.zip", "ccc")
        assert after.splitlines() == [
            "aaa  cian-gui-win-x64.zip",
            "bbb  cian-server-win-x64.exe",
            "ccc  cian-server-win-x64.exe.zip",
        ], after
        for line in before.splitlines():
            assert line in after, line
        print("  sums: 既にある行を変えずに、名前の辞書順に1行を足す ok")

        try:
            merge_sums(after, "cian-server-win-x64.exe.zip", "ddd")
        except SystemExit:
            print("  sums: 同じ名前の行を足そうとすると失敗で終わる ok")
        else:
            sys.exit("✗ 同じ名前の行を2回足しても、失敗になりませんでした")
        print("\n✓ ネットワークを使わない処理の確認は、すべて合格しました")
        return 0
    finally:
        shutil.rmtree(d, ignore_errors=True)


if __name__ == "__main__":
    sys.exit(main())
