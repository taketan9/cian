//! 内容が同じファイルを探す。先に大きさで分け、大きさが重なったファイルだけハッシュを取る。
//! すべてのファイルを読むと時間がかかるためである。ハッシュの計算は大きいファイルで長くかかるので、途中で中止できる。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::attrs::{hash_file, HashKind};

/// `paths` を内容ごとに分け、2つ以上ある組だけを、ファイルの数の多い組から順に返す。組の中はパスの順に並べる。
/// 空のファイルは同じハッシュになるため除く。中止した場合は、そこまでに作った組を返す。
pub fn find_duplicates(paths: &[PathBuf], cancel: &AtomicBool) -> Vec<Vec<PathBuf>> {
    // 大きさで分ける。2つ以上のファイルが同じ大きさの場合だけ、重複の候補になる。
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    for p in paths {
        if cancel.load(Ordering::Relaxed) {
            return Vec::new();
        }
        if let Ok(m) = std::fs::metadata(p) {
            // クラウドの未ダウンロードのファイルは、ハッシュの前に除く。比べるには両方をダウンロードする必要があるためである。
            if m.is_file() && m.len() > 0 && !crate::cloud::skip_meta(&m) {
                by_size.entry(m.len()).or_default().push(p.clone());
            }
        }
    }

    let mut groups: Vec<Vec<PathBuf>> = Vec::new();
    for (_size, same_size) in by_size {
        if same_size.len() < 2 {
            continue;
        }
        // 大きさが重なったファイルのハッシュを取り、ハッシュの値で分け直す。
        let mut by_hash: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for p in same_size {
            if cancel.load(Ordering::Relaxed) {
                return finalize(groups);
            }
            if let Ok(Some(h)) = hash_file(&p, HashKind::Sha256, cancel) {
                by_hash.entry(h).or_default().push(p);
            }
        }
        for (_hash, dupes) in by_hash {
            if dupes.len() >= 2 {
                let mut g = dupes;
                g.sort();
                groups.push(g);
            }
        }
    }
    finalize(groups)
}

/// 組を、ファイルの数の多い順に並べる。数が同じ組は、パスの順に並べる。
fn finalize(mut groups: Vec<Vec<PathBuf>>) -> Vec<Vec<PathBuf>> {
    groups.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn groups_identical_files_and_ignores_uniques_and_empties() {
        let d = tempfile::tempdir().unwrap();
        // 同じ内容を2つ、違う内容を1つ、空のファイルを2つ作る（空のファイルは除かれる）。
        fs::write(d.path().join("a.txt"), b"hello world").unwrap();
        fs::write(d.path().join("b.txt"), b"hello world").unwrap();
        fs::write(d.path().join("c.txt"), b"different").unwrap();
        fs::write(d.path().join("e1"), b"").unwrap();
        fs::write(d.path().join("e2"), b"").unwrap();

        let paths: Vec<PathBuf> = ["a.txt", "b.txt", "c.txt", "e1", "e2"]
            .iter()
            .map(|n| d.path().join(n))
            .collect();
        let cancel = AtomicBool::new(false);
        let groups = find_duplicates(&paths, &cancel);
        assert_eq!(groups.len(), 1, "one duplicate group");
        assert_eq!(groups[0].len(), 2);
        let names: Vec<String> = groups[0]
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["a.txt", "b.txt"], "sorted within the group");
    }

    #[test]
    fn same_size_but_different_content_is_not_a_duplicate() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("x"), b"abcd").unwrap();
        fs::write(d.path().join("y"), b"abce").unwrap(); // 同じ長さで内容が違う
        let paths = vec![d.path().join("x"), d.path().join("y")];
        let cancel = AtomicBool::new(false);
        assert!(find_duplicates(&paths, &cancel).is_empty());
    }
}
