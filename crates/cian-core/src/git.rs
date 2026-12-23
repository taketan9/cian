//! `git` のコマンドを呼んで、ファイルの横に出す状態の取得と、ステージ・取り消しを行う。
//! libgit2 は C の依存で単体の実行ファイルにできないため使わず、git が無い・リポジトリでない場合は `None` を返す。

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// `git status --porcelain` が1つのファイルについて出す、2文字の状態を持つ。
/// `index` はステージ済みの側、`worktree` は未ステージの側で、どちらも git の記号（`M`・`A`・`D`・`?` など）である。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileState {
    pub index: char,
    pub worktree: char,
}

/// 色分けのための大まかな分類である。2文字の状態を、色で見分けられる数の種類にまとめる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitMark {
    /// ステージ済み（インデックスに変更がある）。緑で表示する。
    Staged,
    /// 作業ツリーで変更済み（未ステージ）。黄で表示する。
    Modified,
    /// Not tracked: blue-grey.
    Untracked,
    /// Merge conflict: red.
    Conflict,
    /// 下の階層に変更を含むディレクトリである。
    DirDirty,
}

impl GitMark {
    /// 名前の前に出す1〜2文字の印を返す。
    pub fn badge(self) -> &'static str {
        match self {
            GitMark::Staged => "●",
            GitMark::Modified => "✚",
            GitMark::Untracked => "?",
            GitMark::Conflict => "‼",
            GitMark::DirDirty => "~",
        }
    }
}

impl FileState {
    /// 色分けの分類を返す。
    /// 衝突とステージ済みを、作業ツリーだけの変更より優先する。
    pub fn mark(self) -> GitMark {
        match (self.index, self.worktree) {
            ('?', '?') => GitMark::Untracked,
            ('U', _) | (_, 'U') | ('D', 'D') | ('A', 'A') => GitMark::Conflict,
            (i, _) if i != ' ' && i != '?' => GitMark::Staged,
            _ => GitMark::Modified,
        }
    }

    /// [`Self::mark`] が `mark` を返すような、2文字の状態を作る。
    /// GitMark で状態を返すバックエンド（svn）が [`RepoStatus`] を作るために使う。
    fn from_mark(mark: GitMark) -> Self {
        let (index, worktree) = match mark {
            GitMark::Staged | GitMark::DirDirty => ('M', ' '),
            GitMark::Modified => (' ', 'M'),
            GitMark::Untracked => ('?', '?'),
            GitMark::Conflict => ('U', 'U'),
        };
        FileState { index, worktree }
    }
}

/// ペインがいるリポジトリについて、cian が表示する情報をまとめる。
#[derive(Debug, Clone)]
pub struct RepoStatus {
    pub root: PathBuf,
    /// ブランチ名である。ブランチが無い場合は短いハッシュか "(detached)" を入れる。
    pub branch: String,
    pub ahead: u32,
    pub behind: u32,
    /// 正規化したパスから状態を引く表である。
    /// 変更を含むディレクトリは `dirty_dirs` が持つ。
    files: HashMap<String, FileState>,
    /// 下の階層に変更を含むディレクトリの、正規化したパスの集合である。
    dirty_dirs: HashSet<String>,
}

/// 絶対パスを、OS をまたいで表のキーに使える形に正規化する（区切りは `/`、Windows では小文字）。
/// `git` の出力と cian のパスの、区切りと大文字小文字の違いを吸収するためである。
fn norm(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('\\', "/");
    // Windows の verbatim の接頭辞（`\\?\C:\…` → `C:/…`）を外す。
    // canonicalize したパスを git の出力と一致させるためである。
    if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_string();
    }
    let s = s.trim_end_matches('/').to_string();
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s
    }
}

impl RepoStatus {
    /// `path` の印を返す（ファイルは自身の状態、ディレクトリは「変更を含む」）。印が無ければ `None` を返す。
    pub fn mark_for(&self, path: &Path) -> Option<GitMark> {
        let key = norm(path);
        if let Some(st) = self.files.get(&key) {
            return Some(st.mark());
        }
        if self.dirty_dirs.contains(&key) {
            return Some(GitMark::DirDirty);
        }
        None
    }

    /// 変更のあるファイルの数を返す（ステージの有無を問わず、未追跡は除く）。
    pub fn changed_count(&self) -> usize {
        self.files
            .values()
            .filter(|s| s.mark() != GitMark::Untracked)
            .count()
    }

    /// ファイルごとの印から状態を組み立てる。GitMark と表示の型を共用する SVN のバックエンドが使う。
    /// `label` はブランチ名の欄に入れ（例: `"svn r123"`）、変更を含むディレクトリには自動で印を付ける。
    pub fn from_marks(
        root: PathBuf,
        label: String,
        marks: impl IntoIterator<Item = (PathBuf, GitMark)>,
    ) -> Self {
        let mut files = HashMap::new();
        let mut dirty_dirs = HashSet::new();
        for (abs, mark) in marks {
            let mut cur = abs.parent();
            while let Some(d) = cur {
                if !d.starts_with(&root) && d != root {
                    break;
                }
                dirty_dirs.insert(norm(d));
                if d == root {
                    break;
                }
                cur = d.parent();
            }
            files.insert(norm(&abs), FileState::from_mark(mark));
        }
        RepoStatus { root, branch: label, ahead: 0, behind: 0, files, dirty_dirs }
    }
}

/// `dir` で `git` を実行し、終了コードが 0 なら標準出力を返す。
/// git が無い・リポジトリでない・0 以外で終わった場合は、呼び出し側が同じに扱えるように `None` を返す。
fn git_output(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = crate::proc::quiet("git")
        .arg("-C")
        .arg(dir)
        // 利用者が設定したページャや入力の要求で、コマンドが止まらないようにする。
        .env("GIT_PAGER", "cat")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(args)
        .output()
        .ok()?;
    if out.status.success() {
        Some(out.stdout)
    } else {
        None
    }
}

/// `dir` がいるリポジトリの状態を返す。リポジトリの外なら `None` を返す。
pub fn status(dir: &Path) -> Option<RepoStatus> {
    let root_out = git_output(dir, &["rev-parse", "--show-toplevel"])?;
    let root = PathBuf::from(String::from_utf8_lossy(&root_out).trim());

    let raw = git_output(dir, &["status", "--porcelain=v1", "--branch", "-z"])?;
    let text = String::from_utf8_lossy(&raw);
    let mut fields = text.split('\0');

    let mut branch = String::from("(unknown)");
    let mut ahead = 0u32;
    let mut behind = 0u32;
    let mut files: HashMap<String, FileState> = HashMap::new();
    let mut dirty_dirs: HashSet<String> = HashSet::new();

    while let Some(field) = fields.next() {
        if field.is_empty() {
            continue;
        }
        if let Some(rest) = field.strip_prefix("## ") {
            let (b, a, be) = parse_branch_line(rest);
            branch = b;
            ahead = a;
            behind = be;
            continue;
        }
        // 通常の項目は "XY <path>" である。
        // 名前の変更とコピー（X が R か C）では、次の NUL の後に元のパスが続くため、読み飛ばす。
        let bytes = field.as_bytes();
        if bytes.len() < 4 {
            continue;
        }
        let x = field.chars().next().unwrap_or(' ');
        let y = field.chars().nth(1).unwrap_or(' ');
        let path = field[3..].to_string();
        if x == 'R' || x == 'C' {
            let _ = fields.next(); // 元のパスを読み飛ばす
        }
        let abs = root.join(&path);
        // リポジトリの最上位からファイルまでの間の全ディレクトリに、変更を含む印を付ける。
        // 一覧のフォルダが、中に変更があることを表示できるようにするためである。
        let mut cur = abs.parent();
        while let Some(d) = cur {
            if !d.starts_with(&root) && d != root {
                break;
            }
            dirty_dirs.insert(norm(d));
            if d == root {
                break;
            }
            cur = d.parent();
        }
        files.insert(norm(&abs), FileState { index: x, worktree: y });
    }

    Some(RepoStatus { root, branch, ahead, behind, files, dirty_dirs })
}

/// porcelain のブランチの見出し（`## ` の後ろ）を読む。例は `main...origin/main [ahead 2, behind 1]` である。
/// コミットの無いブランチは `No commits yet on trunk`、ブランチの外は `HEAD (no branch)` になる。
fn parse_branch_line(rest: &str) -> (String, u32, u32) {
    // コミットがまだ無い新しいリポジトリは "No commits yet on <branch>" を出す。
    if let Some(name) = rest.strip_prefix("No commits yet on ") {
        let branch = name.split_whitespace().next().unwrap_or("").to_string();
        return (if branch.is_empty() { "(unborn)".into() } else { branch }, 0, 0);
    }
    let name_part = rest.split("...").next().unwrap_or(rest);
    let branch = name_part.split_whitespace().next().unwrap_or("").to_string();
    let mut ahead = 0;
    let mut behind = 0;
    if let Some(inside) = rest.split_once('[').and_then(|(_, r)| r.split_once(']')).map(|(a, _)| a) {
        for part in inside.split(',') {
            let p = part.trim();
            if let Some(n) = p.strip_prefix("ahead ") {
                ahead = n.trim().parse().unwrap_or(0);
            } else if let Some(n) = p.strip_prefix("behind ") {
                behind = n.trim().parse().unwrap_or(0);
            }
        }
    }
    let branch = if branch.is_empty() { "(detached)".to_string() } else { branch };
    (branch, ahead, behind)
}

/// ステージ済みの差分（`git diff --cached`）を返す。リポジトリの外なら `None` を返す。
/// 空の文字列は、リポジトリの中だがステージ済みの変更が無いことを表す。
pub fn staged_diff(dir: &Path) -> Option<String> {
    // AI が ANSI のエスケープではなく素の文字列を受け取るように、`--no-color` を付ける。
    let out = git_output(dir, &["diff", "--cached", "--no-color"])?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// ステージ済みの変更の要約（`git diff --cached --stat`）を返す。
/// 生成したメッセージがどのファイルを含むかを、利用者に見せるために使う。
pub fn staged_stat(dir: &Path) -> Option<String> {
    let out = git_output(dir, &["diff", "--cached", "--stat", "--no-color"])?;
    Some(String::from_utf8_lossy(&out).trim_end().to_string())
}

/// ログの一覧の1件のコミットである。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// Short hash.
    pub hash: String,
    /// 作者の日付である（`YYYY-MM-DD`）。
    pub date: String,
    pub author: String,
    pub subject: String,
}

/// 最近のコミットを新しい順に、最大 `limit` 件返す。
/// `path` を指定した場合は、`path` のファイルを変えたコミットだけを返す。
pub fn log(dir: &Path, path: Option<&Path>, limit: usize) -> Vec<Commit> {
    let n = format!("-{}", limit.max(1));
    // 項目は制御文字（0x1f）で区切る。件名に使われない文字のため、件名の内容によらず分けられる。
    let mut args: Vec<String> = vec![
        "log".into(),
        "--no-color".into(),
        "--date=short".into(),
        "--pretty=format:%h\u{1f}%ad\u{1f}%an\u{1f}%s".into(),
        n,
    ];
    let path_str;
    if let Some(path) = path {
        args.push("--".into());
        path_str = path.to_string_lossy().into_owned();
        args.push(path_str);
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let Some(out) = git_output(dir, &arg_refs) else { return Vec::new() };
    String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|line| {
            let mut f = line.split('\u{1f}');
            Some(Commit {
                hash: f.next()?.to_string(),
                date: f.next()?.to_string(),
                author: f.next()?.to_string(),
                subject: f.next().unwrap_or("").to_string(),
            })
        })
        .collect()
}

/// `file` の作業ツリーの変更を、HEAD との unified diff で返す。変更が無ければ空を返す。
pub fn file_diff(dir: &Path, file: &Path) -> Option<String> {
    let out = git_output(dir, &["diff", "HEAD", "--no-color", "--", &file.to_string_lossy()])?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// コミットを unified diff で返す（`git show <hash>`）。
pub fn show(dir: &Path, hash: &str) -> Option<String> {
    let out = git_output(dir, &["show", "--no-color", hash])?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// 1行分の blame である。短いコミットのハッシュ・作者・日付を持つ。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BlameLine {
    pub hash: String,
    pub author: String,
    pub date: String,
}

/// `file` の行ごとの blame を、行の順に返す。未追跡のファイルや git の失敗では `None` を返す。
/// コミットしていない行は、ゼロのハッシュと "Not Committed Yet" になる。
pub fn blame(dir: &Path, file: &Path) -> Option<Vec<BlameLine>> {
    let out = git_output(dir, &["blame", "--line-porcelain", "--", &file.to_string_lossy()])?;
    let text = String::from_utf8_lossy(&out);
    let mut lines = Vec::new();
    let (mut hash, mut author, mut date) = (String::new(), String::new(), String::new());
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("author ") {
            author = rest.to_string();
        } else if let Some(rest) = line.strip_prefix("author-time ") {
            if let Some(d) = rest.trim().parse::<i64>().ok().and_then(epoch_ymd) {
                date = d;
            }
        } else if line.starts_with('\t') {
            // 内容の行で1行分の情報が終わるため、集めた blame を記録する。
            lines.push(BlameLine { hash: hash.clone(), author: author.clone(), date: date.clone() });
        } else {
            // A group header: "<40-hex> <orig> <final> [count]".
            let first = line.split(' ').next().unwrap_or("");
            if first.len() >= 7 && first.bytes().all(|b| b.is_ascii_hexdigit()) {
                hash = first[..7].to_string(); // match `git log %h`
            }
        }
    }
    Some(lines)
}

/// unix の時刻を `YYYY-MM-DD` に変換する。
fn epoch_ymd(ts: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(ts, 0).map(|d| d.format("%Y-%m-%d").to_string())
}

/// ステージ済みの変更を `message` でコミットする。失敗した場合は、画面に表示できるよう、git のエラーの文を返す。
/// git の出力は端末へ出さずに受け取る。端末版の表示が崩れるためである。
pub fn commit(dir: &Path, message: &str) -> Result<()> {
    let out = crate::proc::quiet("git")
        .arg("-C")
        .arg(dir)
        .args(["commit", "-m", message])
        .output()
        .context("run git commit")?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim();
        let msg = if err.is_empty() {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        } else {
            err.to_string()
        };
        anyhow::bail!("{}", if msg.is_empty() { "git commit failed".into() } else { msg })
    }
}

/// 作業中のファイルの行が、HEAD の版とどう違うかを表す。ビューアの変更の印に使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineChange {
    /// HEAD の版に同じ位置の行が無い。
    Added,
    /// 別の行を置き換えた。
    Modified,
    /// 直前で1行以上が削除された。
    DeletedBefore,
}

/// `file` の行ごとの変更を、作業中のファイルの0始まりの行番号をキーに返す。リポジトリの外や git が無い場合は `None` を返す。
/// 空の表は HEAD と同じことを表し、未追跡や新しいファイルは全行を [`LineChange::Added`] にする。
pub fn line_changes(dir: &Path, file: &Path) -> Option<std::collections::HashMap<usize, LineChange>> {
    // リポジトリの中でのファイルの位置を求める（git はリポジトリからの相対パスを受け取る）。
    let root_out = git_output(dir, &["rev-parse", "--show-toplevel"])?;
    let root = PathBuf::from(String::from_utf8_lossy(&root_out).trim());
    let rel = norm_rel(&root, file)?;

    let work = std::fs::read_to_string(file).ok()?;
    let work_lines: Vec<String> = work.lines().map(|s| s.to_string()).collect();

    // コミット済みの版を取る。版が無い（新しい・未追跡の）ファイルは、全行を新しい行にする。
    let spec = format!("HEAD:{}", rel);
    let head = git_output(dir, &["show", &spec]);
    let mut map = std::collections::HashMap::new();
    let Some(head_bytes) = head else {
        for i in 0..work_lines.len() {
            map.insert(i, LineChange::Added);
        }
        return Some(map);
    };
    let head_text = String::from_utf8_lossy(&head_bytes);
    let head_lines: Vec<String> = head_text.lines().map(|s| s.to_string()).collect();
    changes_from_lines(&head_lines, &work_lines, &mut map);
    Some(map)
}

/// `base` と `work` の差分を取り、作業中の各行の変更を `map` に記録する。
/// git と svn の変更の印が共用し、両者の違いは `base` の取り方だけである。
pub(crate) fn changes_from_lines(
    base: &[String],
    work: &[String],
    map: &mut std::collections::HashMap<usize, LineChange>,
) {
    let d = crate::diff::diff_lines(base, work);
    let mut pending_del = false;
    for row in &d.rows {
        use crate::diff::Row;
        match row {
            Row::Changed { right, .. } => {
                map.insert(right.no.saturating_sub(1), LineChange::Modified);
                pending_del = false;
            }
            Row::Added { right } => {
                let mark = if pending_del { LineChange::Modified } else { LineChange::Added };
                map.insert(right.no.saturating_sub(1), mark);
                pending_del = false;
            }
            Row::Removed { .. } => pending_del = true,
            Row::Same { right, .. } => {
                if pending_del {
                    map.entry(right.no.saturating_sub(1)).or_insert(LineChange::DeletedBefore);
                    pending_del = false;
                }
            }
            Row::Skipped { .. } => {}
        }
    }
}

/// `root` の下にある `file` の、リポジトリからの相対パスを `/` 区切りで返す。`root` の外なら `None` を返す。
fn norm_rel(root: &Path, file: &Path) -> Option<String> {
    let r = norm(root);
    let f = norm(file);
    let rest = f.strip_prefix(&r)?.trim_start_matches('/');
    if rest.is_empty() {
        None
    } else {
        Some(rest.to_string())
    }
}

/// 指定のパスを `git add` する。
pub fn stage(dir: &Path, paths: &[PathBuf]) -> Result<()> {
    run_git(dir, "add", paths)
}

/// 指定のパスを `git reset HEAD` する（ステージを外し、作業ツリーの変更は残す）。
pub fn unstage(dir: &Path, paths: &[PathBuf]) -> Result<()> {
    let mut args: Vec<String> = vec!["reset".into(), "HEAD".into(), "--".into()];
    args.extend(paths.iter().map(|p| p.display().to_string()));
    run_git_args(dir, &args)
}

/// 追跡中の指定のパスについて、作業ツリーの変更を消す（`git checkout --`）。
/// 未追跡のファイルは git が触らないため、残る。
pub fn discard(dir: &Path, paths: &[PathBuf]) -> Result<()> {
    run_git(dir, "checkout", paths)
}

fn run_git(dir: &Path, verb: &str, paths: &[PathBuf]) -> Result<()> {
    let mut args: Vec<String> = vec![verb.into(), "--".into()];
    args.extend(paths.iter().map(|p| p.display().to_string()));
    run_git_args(dir, &args)
}

fn run_git_args(dir: &Path, args: &[String]) -> Result<()> {
    // 出力を端末へ流さずに受け取る。git が進捗を端末に書くと、端末版の表示が崩れるためである。
    // 失敗した場合は、受け取った標準エラーをエラーの文にする。
    let out = crate::proc::quiet("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .context("run git")?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let err = err.trim();
        if err.is_empty() {
            anyhow::bail!("git {} failed", args.first().cloned().unwrap_or_default())
        } else {
            anyhow::bail!("{}", err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn branch_line_parses_ahead_behind() {
        assert_eq!(parse_branch_line("main"), ("main".into(), 0, 0));
        assert_eq!(
            parse_branch_line("main...origin/main [ahead 2, behind 1]"),
            ("main".into(), 2, 1)
        );
        assert_eq!(
            parse_branch_line("feature/x...origin/x [ahead 3]"),
            ("feature/x".into(), 3, 0)
        );
        assert_eq!(parse_branch_line("HEAD (no branch)"), ("HEAD".into(), 0, 0));
        // 最初のコミットの前の新しいリポジトリを読む。
        assert_eq!(parse_branch_line("No commits yet on trunk"), ("trunk".into(), 0, 0));
    }

    #[test]
    fn norm_strips_the_windows_verbatim_prefix() {
        // canonicalize した Windows のパス（`\\?\C:\…`）は、git の出力の `C:/…` と同じキーになる必要がある。
        assert_eq!(norm(Path::new(r"\\?\C:\a\b")), norm(Path::new(r"C:\a\b")));
        assert_eq!(norm(Path::new("/a/b/")), norm(Path::new("/a/b")));
    }

    #[test]
    fn file_state_categories() {
        assert_eq!(FileState { index: '?', worktree: '?' }.mark(), GitMark::Untracked);
        assert_eq!(FileState { index: 'M', worktree: ' ' }.mark(), GitMark::Staged);
        assert_eq!(FileState { index: ' ', worktree: 'M' }.mark(), GitMark::Modified);
        assert_eq!(FileState { index: 'U', worktree: 'U' }.mark(), GitMark::Conflict);
        // ステージした後にさらに変更した場合も、ステージ済みと分類する。
        assert_eq!(FileState { index: 'M', worktree: 'M' }.mark(), GitMark::Staged);
    }

    /// 試験用のフォルダ `dir` で `git init` を実行し、成功したかを返す。git が無い場合は false を返す。
    fn git_init(dir: &Path) -> bool {
        crate::proc::quiet("git")
            .arg("-C")
            .arg(dir)
            .args(["init", "-q"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    /// 使い捨ての本物のリポジトリで試す。git が無ければ飛ばす。
    /// コミットは作者と署名の設定に左右されるため実行せず、`git add` した状態と未追跡の状態だけを試す。
    #[test]
    fn status_of_a_real_repo() {
        let d = tempfile::tempdir().unwrap();
        // パスを `git rev-parse --show-toplevel` と一致させるため、canonicalize する。
        // git はシンボリックリンクを解決した最上位のパスを返すためである。
        let dir = &std::fs::canonicalize(d.path()).unwrap();
        if !git_init(dir) {
            eprintln!("git not available; skipping");
            return;
        }
        std::fs::write(dir.join("staged.txt"), "x\n").unwrap();
        std::fs::write(dir.join("untracked.txt"), "y\n").unwrap();
        assert!(stage(dir, &[dir.join("staged.txt")]).is_ok(), "git add");

        let st = status(dir).expect("in a repo");
        assert_eq!(st.mark_for(&dir.join("staged.txt")), Some(GitMark::Staged));
        assert_eq!(st.mark_for(&dir.join("untracked.txt")), Some(GitMark::Untracked));
        assert_eq!(st.mark_for(&dir.join("does-not-exist")), None);

        // ステージを外すと、未追跡に戻る（一度もコミットしていないため）。
        unstage(dir, &[dir.join("staged.txt")]).unwrap();
        let st = status(dir).unwrap();
        assert_eq!(st.mark_for(&dir.join("staged.txt")), Some(GitMark::Untracked));
    }

    /// F3 のビューアの git の表示に使う、HEAD に対する行ごとの変更を確かめる。
    #[test]
    fn line_changes_classify_added_modified_and_deletions() {
        let d = tempfile::tempdir().unwrap();
        let dir = &std::fs::canonicalize(d.path()).unwrap();
        let init_ok = crate::proc::quiet("git").arg("-C").arg(dir).args(["init", "-q"]).status()
            .map(|s| s.success()).unwrap_or(false);
        if !init_ok {
            eprintln!("git not available; skipping");
            return;
        }
        for kv in [["user.email", "t@e.com"], ["user.name", "T"], ["core.autocrlf", "false"]] {
            let _ = crate::proc::quiet("git").arg("-C").arg(dir).args(["config", kv[0], kv[1]]).status();
        }
        let f = dir.join("f.txt");
        std::fs::write(&f, "a\nb\nc\nd\n").unwrap();
        crate::proc::quiet("git").arg("-C").arg(dir).args(["add", "."]).status().unwrap();
        crate::proc::quiet("git").arg("-C").arg(dir).args(["commit", "-qm", "init"]).status().unwrap();

        // 2行目を変え、3行目を削除し、末尾に行を足す。
        std::fs::write(&f, "a\nB\nd\ne\n").unwrap();
        let m = line_changes(dir, &f).expect("in a repo");
        assert_eq!(m.get(&0), None, "line 1 unchanged");
        assert_eq!(m.get(&1), Some(&LineChange::Modified), "line 2 modified");
        assert_eq!(m.get(&3), Some(&LineChange::Added), "the appended line is new");
        // 未追跡の新しいファイルは、全行が追加になる。
        let n = dir.join("new.txt");
        std::fs::write(&n, "x\ny\n").unwrap();
        let mn = line_changes(dir, &n).unwrap();
        assert_eq!(mn.get(&0), Some(&LineChange::Added));
        assert_eq!(mn.get(&1), Some(&LineChange::Added));
    }

    #[test]
    fn log_blame_and_file_diff() {
        let d = tempfile::tempdir().unwrap();
        let dir = &std::fs::canonicalize(d.path()).unwrap();
        let init_ok = crate::proc::quiet("git").arg("-C").arg(dir).args(["init", "-q"]).status()
            .map(|s| s.success()).unwrap_or(false);
        if !init_ok {
            eprintln!("git not available; skipping");
            return;
        }
        for kv in [["user.email", "t@e.com"], ["user.name", "Alice"], ["core.autocrlf", "false"]] {
            let _ = crate::proc::quiet("git").arg("-C").arg(dir).args(["config", kv[0], kv[1]]).status();
        }
        let f = dir.join("f.txt");
        std::fs::write(&f, "one\ntwo\n").unwrap();
        crate::proc::quiet("git").arg("-C").arg(dir).args(["add", "."]).status().unwrap();
        crate::proc::quiet("git").arg("-C").arg(dir).args(["commit", "-qm", "first commit"]).status().unwrap();

        // log がコミットを一覧に出す。
        let commits = log(dir, None, 10);
        assert_eq!(commits.len(), 1);
        assert_eq!(commits[0].subject, "first commit");
        assert_eq!(commits[0].author, "Alice");
        assert!(commits[0].date.len() == 10, "YYYY-MM-DD");

        // blame が、コミット済みの2行とも Alice の行とする。
        let b = blame(dir, &f).expect("blame");
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].author, "Alice");
        assert_eq!(b[0].hash, commits[0].hash);

        // file_diff が、作業ツリーの HEAD に対する変更を表示する。
        std::fs::write(&f, "one\nTWO\n").unwrap();
        let diff = file_diff(dir, &f).expect("diff");
        assert!(diff.contains("-two") && diff.contains("+TWO"), "unified diff: {diff}");
        // コミットしていない行は、ゼロのハッシュの行になる。
        let b2 = blame(dir, &f).unwrap();
        assert!(b2[1].hash.starts_with("0000"), "line 2 is not committed yet: {:?}", b2[1]);
    }

    /// AI がコミットのメッセージを作るときに読むステージ済みの差分が、コミットの後に空になることを確かめる。
    /// 実行環境の設定に頼らないように、作者をリポジトリの中で設定する。
    #[test]
    fn staged_diff_and_commit_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let dir = &std::fs::canonicalize(d.path()).unwrap();
        if !git_init(dir) {
            eprintln!("git not available; skipping");
            return;
        }
        // `commit` が全体の設定に頼らないように、リポジトリの中だけの作者を設定する。
        for kv in [["user.email", "t@example.com"], ["user.name", "Test"]] {
            let _ = crate::proc::quiet("git").arg("-C").arg(dir).args(["config", kv[0], kv[1]]).status();
        }

        // まだ何もステージしていないため、空の（ただし Some の）差分を返す。
        assert_eq!(staged_diff(dir).as_deref(), Some(""));

        std::fs::write(dir.join("a.txt"), "hello\n").unwrap();
        stage(dir, &[dir.join("a.txt")]).unwrap();
        let diff = staged_diff(dir).expect("in a repo");
        assert!(diff.contains("a.txt") && diff.contains("+hello"), "diff:\n{diff}");

        commit(dir, "add a.txt").unwrap();
        // コミットの後は、ステージ済みの変更が再び空になる。
        assert_eq!(staged_diff(dir).as_deref(), Some(""));
        // コミットのメッセージが記録された。
        let log = git_output(dir, &["log", "-1", "--pretty=%s"]).unwrap();
        assert_eq!(String::from_utf8_lossy(&log).trim(), "add a.txt");
    }
}
