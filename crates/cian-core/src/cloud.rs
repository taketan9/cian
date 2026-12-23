//! 同期ツール（OneDrive・iCloud Drive・Google Drive）が一覧に表示し、まだダウンロードしていないファイルを見分ける。
//! 中身を開くとネットワークからダウンロードされるため、一括で読む処理（`Ctrl+F` など）は読む前に [`skip_read`] で確かめる。

use std::fs::Metadata;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// `FILE_ATTRIBUTE_OFFLINE`
#[cfg(windows)]
const OFFLINE: u32 = 0x0000_1000;
/// `FILE_ATTRIBUTE_RECALL_ON_OPEN`
#[cfg(windows)]
const RECALL_ON_OPEN: u32 = 0x0004_0000;
/// `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS`
#[cfg(windows)]
const RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

/// `SF_DATALESS` は、中身の無いプレースホルダーに macOS の File Provider が付けるフラグである。Windows では属性で見分ける。
#[cfg(target_os = "macos")]
const SF_DATALESS: u32 = 0x4000_0000;

/// ファイルを読むと、同期ツールがダウンロードを始めるかを返す。
#[cfg(windows)]
pub fn is_placeholder(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    let a = meta.file_attributes();
    a & (RECALL_ON_DATA_ACCESS | RECALL_ON_OPEN | OFFLINE) != 0
}

#[cfg(target_os = "macos")]
pub fn is_placeholder(meta: &Metadata) -> bool {
    use std::os::macos::fs::MetadataExt;
    meta.st_flags() & SF_DATALESS != 0
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn is_placeholder(_meta: &Metadata) -> bool {
    false
}

/// パスについて [`is_placeholder`] を返す。`Metadata` を持っていない呼び出し側が使う。
/// `symlink_metadata` で読むため、プレースホルダー自身の属性を読み、ダウンロードを起こさない。
pub fn placeholder_at(path: &Path) -> bool {
    std::fs::symlink_metadata(path).map(|m| is_placeholder(&m)).unwrap_or(false)
}

/// 一括で読む処理がプレースホルダーを読んでよいかを持つ。初期設定では読まない。
/// 利用者が cian 全体に対して選ぶ設定のため、各処理の引数ではなく、プロセス全体の値として持つ。
static INCLUDE: AtomicBool = AtomicBool::new(false);

/// 一括で読む処理に、プレースホルダーを読ませる（つまりダウンロードさせる）かを設定する。
/// トグルのメニューと `cian.set_option("read_cloud_files", true)` が呼ぶ。
pub fn set_include(on: bool) {
    INCLUDE.store(on, Ordering::Relaxed);
}

pub fn include() -> bool {
    INCLUDE.load(Ordering::Relaxed)
}

/// プレースホルダーで、読まない設定の場合だけ true を返す。読む設定の場合は `placeholder` を呼ばず、`stat` を省く。
fn skips(placeholder: impl FnOnce() -> bool) -> bool {
    !include() && placeholder()
}

/// 一括で読む処理が、ファイルを開く前に呼び、読み飛ばすかを返す。プレースホルダーで、読まない設定の場合だけ true である。
/// 利用者が1つのファイルを指した操作（F3・コピーなど）は呼ばない。指したファイルのダウンロードは、利用者の意図どおりのためである。
pub fn skip_read(path: &Path) -> bool {
    skips(|| placeholder_at(path))
}

/// `Metadata` を持っている呼び出し側のための [`skip_read`] である。`stat` を2回呼ばずに判断する。
pub fn skip_meta(meta: &Metadata) -> bool {
    skips(|| is_placeholder(meta))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 普通のファイルは、どの OS でもプレースホルダーと判定しないことを確かめる。
    /// プレースホルダーの判定は、同期ツールの実物で手で確かめる（macOS は `flags=0x40000060`、Windows は属性）。
    #[test]
    fn a_local_file_is_not_a_placeholder() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("real.txt");
        std::fs::write(&p, b"here").unwrap();
        assert!(!placeholder_at(&p));
        assert!(!skip_read(&p), "a local file is never skipped");
    }

    /// 設定の値が読み飛ばしを切り替えることと、存在しないファイルをプレースホルダーと判定しないことを確かめる。
    /// 存在しないファイルは、読む側のエラーの処理が扱う。
    #[test]
    fn include_switch_gates_skipping() {
        let d = tempfile::tempdir().unwrap();
        let missing = d.path().join("nope.txt");
        assert!(!placeholder_at(&missing));

        assert!(!include(), "sweeps leave placeholders alone by default");
        assert!(!skip_read(&missing), "存在しないファイルを読み飛ばしている");
        assert!(skips(|| true), "読まない設定で、プレースホルダーを読んでいる");
        assert!(!skips(|| false), "読まない設定で、普通のファイルを読み飛ばしている");
        set_include(true);
        assert!(include());
        assert!(!skips(|| true), "読む設定で、プレースホルダーを読み飛ばしている");
        assert!(!skips(|| false), "読む設定で、普通のファイルを読み飛ばしている");
        set_include(false);
    }
}
