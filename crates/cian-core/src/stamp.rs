//! 保存の前に、読んだ後でファイルが変わったかを長さと更新時刻で判定する。共有フォルダで他人の保存を上書きしないためである。
//! 更新時刻も長さも同じまま書き換えられた場合は、変化なしと判定する。内容まで比べると、保存のたびに時間がかかるためである。

use std::path::Path;
use std::time::SystemTime;

/// 読んだ時点のファイルの長さと更新時刻を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamp {
    pub len: u64,
    /// ファイルシステムが更新時刻を返さない場合は `None` である。`None` の場合は、長さだけで比べる。
    pub modified: Option<SystemTime>,
}

/// ファイルの長さと更新時刻を記録する。ファイルが無い場合は `None` を返す。
/// 後で同じ場所にファイルが作られた場合は、`None` との違いで変化として判定される。
pub fn of(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok()?;
    Some(Stamp { len: m.len(), modified: m.modified().ok() })
}

/// 読んだ後でファイルが変わったかを返す。ファイルが消えた場合も変化として扱う。
/// 保存すると、誰かが意図して消したファイルを確認なしに戻してしまうためである。
pub fn changed(path: &Path, since: &Stamp) -> bool {
    match of(path) {
        Some(now) => now != *since,
        None => true,
    }
}

/// 何が変わったか（消えた・長さが違う・書き換えられた）を、利用者に見せる文にして返す。
pub fn describe(path: &Path, since: &Stamp) -> String {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    match of(path) {
        None => format!("{name} が見つかりません"),
        Some(now) if now.len != since.len => {
            let (a, b) = (since.len, now.len);
            format!("{name} は開いた後に変更されています（{a} → {b} バイト）")
        }
        Some(_) => format!("{name} は開いた後に書き換えられています"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write(p: &Path, s: &str) {
        let mut f = std::fs::File::create(p).unwrap();
        f.write_all(s.as_bytes()).unwrap();
    }

    #[test]
    fn an_untouched_file_is_unchanged() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("note.md");
        write(&p, "one\n");
        let s = of(&p).unwrap();
        assert!(!changed(&p, &s));
    }

    /// 開いている間に他の人がファイルへ書き込んだ場合を確かめる。
    #[test]
    fn a_different_length_is_a_change() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("note.md");
        write(&p, "one\n");
        let s = of(&p).unwrap();
        write(&p, "one\ntwo\n");
        assert!(changed(&p, &s));
        assert!(describe(&p, &s).contains("4 → 8"), "{}", describe(&p, &s));
    }

    /// 消えたファイルは変化として扱う。保存すると、意図して消したファイルを戻してしまうためである。
    #[test]
    fn a_missing_file_is_a_change() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("note.md");
        write(&p, "one\n");
        let s = of(&p).unwrap();
        std::fs::remove_file(&p).unwrap();
        assert!(changed(&p, &s));
        assert!(describe(&p, &s).contains("見つかりません"));
    }

    /// 同じ長さの書き換えでも、時刻が離れていれば変化として判定されることを確かめる。
    /// 更新時刻が同じ書き換えは、判定できない（モジュールの doc に理由がある）。
    #[test]
    fn the_same_length_at_a_different_time_is_a_change() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("note.md");
        write(&p, "one\n");
        let s = of(&p).unwrap();
        // 更新時刻を120秒前に戻して、時刻の違いを作る。実際に待つと、試験に時間がかかるためである。
        let old = std::fs::metadata(&p).unwrap().modified().unwrap()
            - std::time::Duration::from_secs(120);
        std::fs::OpenOptions::new().write(true).open(&p).unwrap().set_modified(old).unwrap();
        assert!(changed(&p, &s));
    }
}
