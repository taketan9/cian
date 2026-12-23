//! ディレクトリの直下の項目ごとに配下の合計の大きさを求め、大きい順に並べる。ファイルの中身は読まない。
//! シンボリックリンクはたどらない。上の階層へ戻るリンクで、走査が終わらなくなったり二重に数えたりするのを防ぐためである。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// 調べたディレクトリの直下の項目1つと、項目の配下の合計の大きさを持つ。
#[derive(Debug, Clone)]
pub struct DuEntry {
    pub name: String,
    pub path: PathBuf,
    /// 項目の配下の合計のバイト数である（ディレクトリは再帰で合計する）。
    pub size: u64,
    pub is_dir: bool,
}

/// `dir` の直下の項目ごとに大きさを合計し、大きい順に返す。`on_progress` は数えた項目の件数を受け取る。
/// `cancel` が true になると走査を中止し、そこまでの合計を返す。
pub fn analyze(dir: &Path, cancel: &AtomicBool, on_progress: &mut dyn FnMut(u64)) -> Vec<DuEntry> {
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(dir) else { return out };
    let mut visited = 0u64;
    for e in rd.flatten() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let path = e.path();
        let ft = e.file_type();
        // シンボリックリンクは、ディレクトリを指す場合もたどらず、リンク自身の大きさで載せる。
        // 再帰の走査と同じ規則である。
        let is_symlink = ft.as_ref().map(|t| t.is_symlink()).unwrap_or(false);
        let is_dir = !is_symlink && ft.as_ref().map(|t| t.is_dir()).unwrap_or(false);
        let size = if is_dir {
            dir_size(&path, cancel, &mut visited, on_progress)
        } else {
            visited += 1;
            on_progress(visited);
            e.metadata().map(|m| m.len()).unwrap_or(0)
        };
        out.push(DuEntry { name: e.file_name().to_string_lossy().into_owned(), path, size, is_dir });
    }
    out.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
    out
}

/// `dir` の配下の通常のファイルの大きさを合計する。シンボリックリンクは飛ばす。
/// 深い階層でスタックがあふれないように、再帰ではなく繰り返しで走査する。
fn dir_size(dir: &Path, cancel: &AtomicBool, visited: &mut u64, on_progress: &mut dyn FnMut(u64)) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            *visited += 1;
            // 進捗は512件ごとに報告する。1件ごとに呼ぶと、走査より報告に時間がかかるためである。
            if *visited % 512 == 0 {
                on_progress(*visited);
            }
            let ft = e.file_type();
            let is_symlink = ft.as_ref().map(|t| t.is_symlink()).unwrap_or(false);
            if is_symlink {
                continue;
            }
            if ft.as_ref().map(|t| t.is_dir()).unwrap_or(false) {
                stack.push(e.path());
            } else {
                total += e.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn totals_each_child_recursively_and_sorts_largest_first() {
        let d = tempfile::tempdir().unwrap();
        // 小さいファイルを1つと、大きいファイルを入れたディレクトリを1つ作る。
        fs::write(d.path().join("small.txt"), vec![0u8; 100]).unwrap();
        fs::create_dir(d.path().join("big")).unwrap();
        fs::write(d.path().join("big/data.bin"), vec![0u8; 5000]).unwrap();
        fs::create_dir(d.path().join("big/nested")).unwrap();
        fs::write(d.path().join("big/nested/more.bin"), vec![0u8; 2000]).unwrap();

        let cancel = AtomicBool::new(false);
        let mut seen = 0u64;
        let result = analyze(d.path(), &cancel, &mut |n| seen = n);

        assert_eq!(result.len(), 2);
        // 「big」（再帰で 7000）が「small.txt」（100）より前に並ぶ。
        assert_eq!(result[0].name, "big");
        assert!(result[0].is_dir);
        assert_eq!(result[0].size, 7000);
        assert_eq!(result[1].name, "small.txt");
        assert_eq!(result[1].size, 100);
    }

    #[test]
    fn an_unreadable_or_empty_directory_gives_an_empty_list() {
        let d = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        assert!(analyze(d.path(), &cancel, &mut |_| {}).is_empty());
        assert!(analyze(&d.path().join("nope"), &cancel, &mut |_| {}).is_empty());
    }
}
