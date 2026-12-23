//! 指定したディレクトリの下のファイル数・行数・ステップ数（空行とコメントを除いた行数）を数える。
//! 何をステップに数えるかはプロジェクトで違うため、`count.lua` から [`Options`] で設定できる。

use std::path::{Path, PathBuf};

/// 数える対象と数え方を持つ。`count.lua` から読み込み、無い場合は既定値を使う。
#[derive(Debug, Clone)]
pub struct Options {
    /// 数える拡張子（小文字、ドット無し）の一覧で、空の場合はすべてのテキストファイルを数える。
    pub extensions: Vec<String>,
    /// 空行もステップに数えるかを持つ。オフの場合は「かぞえちゃお」と同じ SLOC になる。
    pub count_blank: bool,
    /// コメントの行もステップに数えるかを持つ。
    pub count_comments: bool,
    /// 行コメントの記号の一覧で、空白を除いた行の頭が記号で始まる行をコメントとする。
    /// 複数行のコメント（`/* */` など）は見分けず、コードの行として数える。判定を単純にするためである。
    pub comment_prefixes: Vec<String>,
    /// たどるファイルの件数の上限である。
    pub max_files: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            extensions: Vec::new(),
            count_blank: false,
            count_comments: false,
            comment_prefixes: ["//", "#", "--", ";", "%", "'", "*", "<!--", "rem "]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            max_files: 200_000,
        }
    }
}

/// 1つのファイルか、ファイルの集まりの行数を持つ。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub files: usize,
    /// Physical lines.
    pub total: usize,
    pub blank: usize,
    pub comment: usize,
    /// 空行でもコメントでもない行の数である。
    pub code: usize,
}

impl Counts {
    fn add(&mut self, other: Counts) {
        self.files += other.files;
        self.total += other.total;
        self.blank += other.blank;
        self.comment += other.comment;
        self.code += other.code;
    }

    /// `o` の設定でのステップ数を返す。コードの行数に、設定に応じて空行とコメントの行数を足す。
    pub fn steps(&self, o: &Options) -> usize {
        self.code
            + if o.count_blank { self.blank } else { 0 }
            + if o.count_comments { self.comment } else { 0 }
    }
}

/// 数えた結果を持つ。全体の合計と、拡張子ごとの内訳を持つ。
#[derive(Debug, Clone, Default)]
pub struct Report {
    pub total: Counts,
    /// `(拡張子, 行数)` の一覧で、ステップ数の多い順に並べる。拡張子の無いファイルは `""` にまとめる。
    pub by_ext: Vec<(String, Counts)>,
    /// ファイルの件数の上限に達し、途中で数えるのをやめた場合に true になる。
    pub truncated: bool,
}

/// バージョン管理の管理用ディレクトリの名前で、ソースを含まないため数えずに飛ばす。
const SKIP_DIRS: [&str; 3] = [".git", ".svn", ".hg"];
/// 1つのファイルから読む大きさの上限である。
/// 上限を超える分は数えない。自動生成された巨大なファイルが、ステップ数の大半を占めないようにするためである。
const READ_LIMIT: u64 = 8 * 1024 * 1024;

/// `paths` の下で条件に合うファイルをすべて数える。ファイルはそのまま数え、ディレクトリはたどる。
/// 結果は渡した順に関係なく同じになり、内訳は表示のために並べ替える。
pub fn count(paths: &[PathBuf], o: &Options) -> Report {
    use std::collections::HashMap;
    let mut by_ext: HashMap<String, Counts> = HashMap::new();
    let mut total = Counts::default();
    let mut truncated = false;

    let mut stack: Vec<PathBuf> = paths.to_vec();
    while let Some(p) = stack.pop() {
        if total.files >= o.max_files {
            truncated = true;
            break;
        }
        let meta = match std::fs::symlink_metadata(&p) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.is_dir() {
            if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| SKIP_DIRS.contains(&n)) {
                continue;
            }
            if let Ok(rd) = std::fs::read_dir(&p) {
                for e in rd.flatten() {
                    stack.push(e.path());
                }
            }
            continue;
        }
        if !meta.is_file() {
            continue; // シンボリックリンクやソケットなどは数えない
        }
        if !ext_matches(&p, o) {
            continue;
        }
        if let Some(c) = count_file(&p, o) {
            total.add(c);
            by_ext.entry(ext_of(&p)).or_default().add(c);
        }
    }

    let mut by_ext: Vec<(String, Counts)> = by_ext.into_iter().collect();
    by_ext.sort_by(|a, b| b.1.steps(o).cmp(&a.1.steps(o)).then_with(|| a.0.cmp(&b.0)));
    Report { total, by_ext, truncated }
}

fn ext_of(p: &Path) -> String {
    p.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).unwrap_or_default()
}

fn ext_matches(p: &Path, o: &Options) -> bool {
    if o.extensions.is_empty() {
        return true;
    }
    let ext = ext_of(p);
    o.extensions.iter().any(|e| e.trim_start_matches('.').to_lowercase() == ext)
}

/// 1つのファイルの行を数える。読めない場合とバイナリに見える場合は `None` を返す。
fn count_file(p: &Path, o: &Options) -> Option<Counts> {
    use std::io::Read;
    if crate::cloud::skip_read(p) {
        return None;
    }
    let f = std::fs::File::open(p).ok()?;
    let mut buf = Vec::new();
    f.take(READ_LIMIT).read_to_end(&mut buf).ok()?;
    // 先頭に NUL のバイトがあるファイルはバイナリとみなし、ソースとして数えない。
    if buf.iter().take(8000).any(|&b| b == 0) {
        return None;
    }
    let text = String::from_utf8_lossy(&buf);
    let mut c = Counts { files: 1, ..Counts::default() };
    for line in text.lines() {
        c.total += 1;
        let t = line.trim_start();
        if t.is_empty() {
            c.blank += 1;
        } else if is_comment(t, o) {
            c.comment += 1;
        } else {
            c.code += 1;
        }
    }
    Some(c)
}

fn is_comment(trimmed: &str, o: &Options) -> bool {
    let lower = trimmed.to_lowercase();
    o.comment_prefixes.iter().any(|pfx| {
        // `rem `（バッチファイル）は単語のため、空白まで含めて大文字と小文字を区別せずに比べる。ほかの記号はそのまま比べる。
        if pfx.ends_with(' ') {
            lower.starts_with(pfx)
        } else {
            !pfx.is_empty() && trimmed.starts_with(pfx.as_str())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, name: &str, body: &str) {
        std::fs::write(dir.join(name), body).unwrap();
    }

    #[test]
    fn steps_exclude_blanks_and_comments_by_default() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "a.rs", "fn main() {}\n\n// a comment\nlet x = 1;\n");
        let o = Options { extensions: vec!["rs".into()], ..Default::default() };
        let r = count(&[d.path().to_path_buf()], &o);
        assert_eq!(r.total.files, 1);
        assert_eq!(r.total.total, 4);
        assert_eq!(r.total.blank, 1);
        assert_eq!(r.total.comment, 1);
        assert_eq!(r.total.code, 2);
        assert_eq!(r.total.steps(&o), 2, "blank + comment excluded");
    }

    #[test]
    fn options_can_fold_blanks_and_comments_in() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "a.rs", "code\n\n// c\n");
        let o = Options {
            extensions: vec!["rs".into()],
            count_blank: true,
            count_comments: true,
            ..Default::default()
        };
        let r = count(&[d.path().to_path_buf()], &o);
        assert_eq!(r.total.steps(&o), 3, "all physical lines count");
    }

    #[test]
    fn extension_filter_and_breakdown() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "a.rs", "let a = 1;\nlet b = 2;\n");
        write(d.path(), "b.py", "x = 1\n");
        write(d.path(), "note.txt", "ignored\n");
        let o = Options { extensions: vec!["rs".into(), "py".into()], ..Default::default() };
        let r = count(&[d.path().to_path_buf()], &o);
        assert_eq!(r.total.files, 2, "txt excluded");
        assert_eq!(r.total.code, 3);
        // rs（2ステップ）が py（1ステップ）より先に並ぶ。
        assert_eq!(r.by_ext[0].0, "rs");
        assert_eq!(r.by_ext[0].1.code, 2);
        assert_eq!(r.by_ext[1].0, "py");
    }

    #[test]
    fn binary_and_vcs_are_skipped() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join(".git")).unwrap();
        write(d.path(), ".git/config.rs", "should not be counted\n");
        std::fs::write(d.path().join("bin.rs"), [0u8, 1, 2, 3]).unwrap();
        let o = Options { extensions: vec!["rs".into()], ..Default::default() };
        let r = count(&[d.path().to_path_buf()], &o);
        assert_eq!(r.total.files, 0, "vcs dir and binary file skipped");
    }
}
