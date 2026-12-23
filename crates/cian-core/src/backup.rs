//! 管理者のバックアップ特権で、ACL がアクセスを拒否するファイルを読み書きする。権限は一切変えない。
//! 所有権の取得や ACL の編集は他の利用者の権限まで変えるため、cian は `robocopy /B` を使う。

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Result};

use crate::elevate::CopyItem;
use crate::ops::{Conflict, OpReport};

/// robocopy の終了コードは 0〜7 が成功、8 以上が失敗を表す。
/// 8 未満を失敗とみなすと、正しく終わったコピーを失敗と報告してしまう。
#[cfg(windows)]
const ROBOCOPY_FAILURE: i32 = 8;

/// バックアップ特権を使える環境か（Windows か）を返す。
pub fn is_available() -> bool {
    cfg!(windows)
}

/// robocopy に渡すパスから末尾の区切り文字を取り除く。引用符の直前の `\` が閉じ引用符を
/// 打ち消し、robocopy が残りの引数までパスと読むためである。`C:\` などの最上位は残す。
fn trim_for_robocopy(p: &Path) -> String {
    let s = p.display().to_string();
    let trimmed = s.trim_end_matches(['\\', '/']);
    // `C:` だけでは C: の最上位ではなく「C: の現在のディレクトリ」を指すため、区切り文字を残す。
    // UNC の共有の最上位（`\\host\share\`）も同じ理由で残す。
    let looks_like_a_root = trimmed.is_empty()
        || trimmed.ends_with(':')
        || trimmed.strip_prefix(r"\\").is_some_and(|rest| rest.matches('\\').count() < 2);
    if looks_like_a_root {
        s
    } else {
        trimmed.to_string()
    }
}

/// 1件分の robocopy の引数を作る。`/B` でバックアップ特権を使い、`/COPY:DAT` で中身・属性・日時をコピーする。
/// `S`（ACL）と `O`（所有者）をコピーすると宛先の権限が変わるため、`/COPY:` に含めない。
pub fn robocopy_args(item: &CopyItem, moving: bool, on_conflict: Conflict) -> Result<Vec<String>> {
    let name = item
        .src
        .file_name()
        .ok_or_else(|| anyhow!("{} からファイル名を取り出せません", item.src.display()))?
        .to_string_lossy()
        .into_owned();

    // robocopy はディレクトリを単位にコピーする。1つのファイルは、親のフォルダを元にして3つ目の引数で名前を渡す。
    let is_dir = item.src.is_dir();
    let mut args: Vec<String> = if is_dir {
        vec![
            trim_for_robocopy(&item.src),
            trim_for_robocopy(&item.dest_dir.join(&name)),
        ]
    } else {
        let parent = item
            .src
            .parent()
            .ok_or_else(|| anyhow!("{} の親ディレクトリがありません", item.src.display()))?;
        vec![
            trim_for_robocopy(parent),
            trim_for_robocopy(&item.dest_dir),
            name,
        ]
    };

    if is_dir {
        args.push("/E".into()); // 空のものを含めてサブディレクトリもコピーする
    }
    args.push("/B".into()); // バックアップモードで、管理者の特権を使う
    args.push("/COPY:DAT".into());
    // 確認で「既にあるものは飛ばす」を選んだ場合、再試行でも上書きしない。
    // robocopy は初期設定で差のあるファイルを上書きするため、3つの除外を指定する。
    if on_conflict == Conflict::Skip {
        for flag in ["/XC", "/XN", "/XO"] {
            args.push(flag.into());
        }
    }
    if moving {
        // `/MOVE` はディレクトリごと移動し、`/MOV` はファイルだけを移動する。1ファイルのコピーは `/MOV` を使う。
        args.push(if is_dir { "/MOVE".into() } else { "/MOV".into() });
    }
    // 再試行を1回・間隔1秒にする。初期設定の100万回・30秒間隔では、利用者が待ち続けることになるためである。
    args.push("/R:1".into());
    args.push("/W:1".into());
    // ファイルの一覧・見出し・集計・進捗率を出さない。結果は cian が報告し、進捗の表示に使う復帰文字は、画面の表示を崩すためである。
    for flag in ["/NFL", "/NDL", "/NJH", "/NJS", "/NP"] {
        args.push(flag.into());
    }
    Ok(args)
}

/// 管理者のバックアップ特権で `items` をコピー（または移動）する。昇格の確認は出さない。
/// 管理者として起動していない cian には特権が無いため、成功したように見せず失敗を報告する。
pub fn backup_copy(items: &[CopyItem], move_after: bool, on_conflict: Conflict) -> OpReport {
    let mut report = OpReport::default();
    if items.is_empty() {
        return report;
    }
    if !is_available() {
        report.note_error(
            "backup mode is a Windows privilege; there is no equivalent here".to_string(),
        );
        return report;
    }
    for item in items {
        match run_one(item, move_after, on_conflict) {
            Ok(()) => report.ok += 1,
            Err(e) => report.note_error(format!("{}: {}", item.src.display(), e)),
        }
    }
    report.note = Some(if report.errors.is_empty() {
        "administrator's backup mode; no permissions were changed".to_string()
    } else {
        "backup mode could not get past it either".to_string()
    });
    report
}

#[cfg(windows)]
fn run_one(item: &CopyItem, moving: bool, on_conflict: Conflict) -> Result<()> {
    use anyhow::Context;
    let args = robocopy_args(item, moving, on_conflict)?;
    let out = crate::proc::quiet("robocopy")
        .args(&args)
        .output()
        .context("run robocopy in backup mode")?;
    let code = out.status.code().unwrap_or(ROBOCOPY_FAILURE);
    if code < ROBOCOPY_FAILURE {
        return Ok(());
    }
    // robocopy は理由を標準出力に書き、最後の空でない行が止まったファイルを示す。
    // ACL の設定は cian から分からないため、理由を推測せず、robocopy の文のまま報告する。
    let said = String::from_utf8_lossy(&out.stdout);
    let last = said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    Err(anyhow!(
        "robocopy /B exited {code}{}",
        if last.is_empty() { String::new() } else { format!(": {last}") }
    ))
}

#[cfg(not(windows))]
fn run_one(_item: &CopyItem, _moving: bool, _on_conflict: Conflict) -> Result<()> {
    Err(anyhow!("バックアップ特権は Windows だけの権限です"))
}

/// 失敗した転送を再試行する項目を、確認ダイアログが持つ元のパスと宛先から作る。
pub fn items_for(targets: &[PathBuf], dest: &Path) -> Vec<CopyItem> {
    targets
        .iter()
        .map(|src| CopyItem { src: src.clone(), dest_dir: dest.to_path_buf() })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(src: &str, dest: &str) -> CopyItem {
        CopyItem { src: PathBuf::from(src), dest_dir: PathBuf::from(dest) }
    }

    /// 引用符で囲んだ引数の末尾の `\` は閉じ引用符を打ち消す。cian が渡す宛先は常にディレクトリのため、末尾の区切り文字を外す。
    #[test]
    fn a_trailing_separator_comes_off() {
        assert_eq!(trim_for_robocopy(Path::new(r"C:\share\proj\")), r"C:\share\proj");
        assert_eq!(trim_for_robocopy(Path::new(r"C:\share\proj")), r"C:\share\proj");
    }

    /// 最上位（`C:\`）では区切り文字を外さない。`C:` だけでは「C: の現在のディレクトリ」を指すためである。
    #[test]
    fn but_not_from_a_root() {
        assert_eq!(trim_for_robocopy(Path::new(r"C:\")), r"C:\");
        assert_eq!(trim_for_robocopy(Path::new(r"\\host\share\")), r"\\host\share\");
    }

    /// Windows 風の文字列ではなく、一時ディレクトリの実在するパスを使う。
    /// `\` を区切りと読むのは Windows だけのため、文字列では親のフォルダの判定が OS によって変わる。
    fn a_file() -> (tempfile::TempDir, CopyItem) {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("report.xlsx");
        std::fs::write(&src, b"x").unwrap();
        let item = CopyItem { src, dest_dir: d.path().join("dest") };
        (d, item)
    }

    /// 1つのファイルは、親のフォルダを元にして、robocopy の3つ目の引数で名前を渡す。
    #[test]
    fn a_file_is_named_beside_its_folder() {
        let (d, it) = a_file();
        let args = robocopy_args(&it, false, Conflict::Overwrite).unwrap();
        assert_eq!(args[0], trim_for_robocopy(d.path()), "the folder it is in");
        assert_eq!(args[1], trim_for_robocopy(&d.path().join("dest")));
        assert_eq!(args[2], "report.xlsx");
        assert!(!args.contains(&"/E".to_string()), "a file has no subtree");
    }

    /// バックアップモードと日時を指定し、`S`（ACL）と `O`（所有者）はコピーしないことを確かめる。
    /// ACL や所有者をコピーすると、宛先の権限が変わるためである。
    #[test]
    fn it_asks_for_backup_mode_and_carries_the_dates() {
        let (_d, it) = a_file();
        let args = robocopy_args(&it, false, Conflict::Overwrite).unwrap();
        assert!(args.contains(&"/B".to_string()), "backup mode is the point");
        // `/COPY:` の後ろの文字だけを調べる。引数全体を調べると、`/COPY:` 自身の `O` に一致してしまう。
        let what: Vec<&str> =
            args.iter().filter_map(|a| a.strip_prefix("/COPY:")).collect();
        assert_eq!(what, ["DAT"], "data, attributes, timestamps — and nothing else");
        assert!(
            !what.iter().any(|w| w.contains('S') || w.contains('O')),
            "copying the ACL or the owner would change permissions: {args:?}",
        );
    }

    #[test]
    fn a_directory_takes_its_subtree_and_lands_under_its_own_name() {
        let args = robocopy_args(&item(env!("CARGO_MANIFEST_DIR"), r"D:\b"), false, Conflict::Overwrite).unwrap();
        assert!(args.contains(&"/E".to_string()));
        assert!(args[1].ends_with("cian-core"), "the tree lands under its own name: {}", args[1]);
    }

    /// 確認で「既にあるものは飛ばす」を選んだ場合、再試行の引数にも3つの除外が付くことを確かめる。
    /// 除外が無いと、robocopy が残すはずのファイルを上書きするためである。
    #[test]
    fn skipping_is_carried_into_the_retry() {
        let (_d, it) = a_file();
        let skip = robocopy_args(&it, false, Conflict::Skip).unwrap();
        for flag in ["/XC", "/XN", "/XO"] {
            assert!(skip.contains(&flag.to_string()), "{flag} missing: {skip:?}");
        }
        let over = robocopy_args(&it, false, Conflict::Overwrite).unwrap();
        assert!(
            !over.iter().any(|a| a.starts_with("/X")),
            "overwrite excludes nothing: {over:?}",
        );
    }

    /// 移動は robocopy 自身の `/MOV` で行う。特権の無い別の削除処理に元のファイルの削除を任せないためである。
    #[test]
    fn moving_says_so() {
        let (_d, it) = a_file();
        let file = robocopy_args(&it, true, Conflict::Overwrite).unwrap();
        assert!(file.contains(&"/MOV".to_string()), "files only: {file:?}");
        let dir = robocopy_args(&item(env!("CARGO_MANIFEST_DIR"), r"D:\b"), true, Conflict::Overwrite).unwrap();
        assert!(dir.contains(&"/MOVE".to_string()), "directories too: {dir:?}");
    }

    /// Windows 以外では、実行していないコピーを成功と報告せず、失敗を報告することを確かめる。
    #[test]
    #[cfg(not(windows))]
    fn elsewhere_it_refuses_rather_than_pretending() {
        let r = backup_copy(&[item(r"C:\a\f.txt", r"D:\b")], false, Conflict::Skip);
        assert_eq!(r.ok, 0);
        assert!(!r.errors.is_empty(), "a copy that did not happen is not a success");
    }
}
