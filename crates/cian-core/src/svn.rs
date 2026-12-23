//! `svn` のコマンドを呼んで、svn の作業コピーの状態の印・変更の印・履歴・blame を取得する。
//! git と同じ表示にするため [`crate::git`] の型で返し、作業コピーでないディレクトリでは `None` を返す。

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

use crate::git::{BlameLine, Commit, GitMark, LineChange, RepoStatus};

/// `dir` か `dir` の上にある作業コピーの最上位（`.svn` を持つディレクトリ）を返し、無ければ `None` を返す。
/// `svn` を実行せず、ディレクトリをたどるだけで判定する。
pub fn wc_root(dir: &Path) -> Option<PathBuf> {
    let mut cur = Some(dir);
    while let Some(d) = cur {
        if d.join(".svn").is_dir() {
            return Some(d.to_path_buf());
        }
        cur = d.parent();
    }
    None
}

/// `dir` が svn の作業コピーの中にあるかを返す。
pub fn is_working_copy(dir: &Path) -> bool {
    wc_root(dir).is_some()
}

/// `dir` で `svn` を実行し、終了コードが 0 の場合だけ標準出力を返す。
/// `--non-interactive` を付けるのは、認証の入力待ちで呼び出し元が止まらないためである。
fn svn_output(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = crate::proc::quiet("svn")
        .current_dir(dir)
        .arg("--non-interactive")
        .args(args)
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

/// `dir` を含む作業コピーの状態を、git と同じ表示の形で返す。
/// 印は `svn status` から取り、ブランチの欄には `svn r<リビジョン>` を入れる。
pub fn status(dir: &Path) -> Option<RepoStatus> {
    let root = wc_root(dir)?;
    let raw = svn_output(dir, &["status"])?;
    let text = String::from_utf8_lossy(&raw);

    let mut marks: Vec<(PathBuf, GitMark)> = Vec::new();
    for line in text.lines() {
        if line.len() < 8 {
            continue;
        }
        let code = line.chars().next().unwrap_or(' ');
        let Some(mark) = code_to_mark(code) else { continue };
        // `svn status` は、実行したディレクトリからの相対パスを出力する。
        let rel = line[8..].trim();
        if rel.is_empty() {
            continue;
        }
        marks.push((dir.join(rel), mark));
    }

    let label = match revision(dir) {
        Some(r) => format!("svn r{}", r),
        None => "svn".to_string(),
    };
    Some(RepoStatus::from_marks(root, label, marks))
}

/// `svn status` の1列目の記号を、表示する印に変換する。
fn code_to_mark(code: char) -> Option<GitMark> {
    match code {
        'M' | '!' => Some(GitMark::Modified), // 変更がある。または、ファイルが作業コピーから消えている
        'A' | 'D' | 'R' => Some(GitMark::Staged), // scheduled add / delete / replace
        'C' | '~' => Some(GitMark::Conflict), // 衝突している。または、ファイルとディレクトリのように種類が変わっている
        '?' | 'I' => Some(GitMark::Untracked),
        _ => None,
    }
}

/// 作業コピーのいまのリビジョンを `svn info` から取る。
fn revision(dir: &Path) -> Option<String> {
    let out = svn_output(dir, &["info"])?;
    String::from_utf8_lossy(&out)
        .lines()
        .find_map(|l| l.strip_prefix("Revision:").map(|r| r.trim().to_string()))
}

/// `file` の行ごとの変更の印を返す。
/// 作業中のファイルと `svn cat -r BASE` の中身を比べて求める。
pub fn line_changes(dir: &Path, file: &Path) -> Option<HashMap<usize, LineChange>> {
    wc_root(dir)?;
    let work = std::fs::read_to_string(file).ok()?;
    let work_lines: Vec<String> = work.lines().map(|s| s.to_string()).collect();
    let mut map = HashMap::new();
    let base = svn_output(dir, &["cat", "-r", "BASE", &file.to_string_lossy()]);
    let Some(base_bytes) = base else {
        // BASE が無いファイル（追加したばかりか、管理外のファイル）は、すべての行を追加とする。
        for i in 0..work_lines.len() {
            map.insert(i, LineChange::Added);
        }
        return Some(map);
    };
    let base_text = String::from_utf8_lossy(&base_bytes);
    let base_lines: Vec<String> = base_text.lines().map(|s| s.to_string()).collect();
    crate::git::changes_from_lines(&base_lines, &work_lines, &mut map);
    Some(map)
}

/// `file` の BASE からの変更を unified diff の形で返す。
pub fn file_diff(dir: &Path, file: &Path) -> Option<String> {
    let out = svn_output(dir, &["diff", &file.to_string_lossy()])?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// 1つのリビジョンの変更を diff の形で返す（`svn diff -c <リビジョン>`）。
pub fn show(dir: &Path, rev: &str) -> Option<String> {
    let r = rev.trim_start_matches('r');
    let out = svn_output(dir, &["diff", "-c", r])?;
    Some(String::from_utf8_lossy(&out).into_owned())
}

/// 最近のコミットを新しい順に返す。`path` を渡した場合は、`path` のファイルの履歴だけを返す。
pub fn log(dir: &Path, path: Option<&Path>, limit: usize) -> Vec<Commit> {
    let n = limit.max(1).to_string();
    let mut args: Vec<String> = vec!["log".into(), "-l".into(), n];
    let p;
    if let Some(path) = path {
        p = path.to_string_lossy().into_owned();
        args.push(p);
    }
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let Some(out) = svn_output(dir, &arg_refs) else { return Vec::new() };
    parse_log(&String::from_utf8_lossy(&out))
}

/// `svn log` の出力をコミットの一覧に変換する。コミットは破線の行で区切られている。
/// 見出しの行は `r<リビジョン> | <作者> | <日時 …> | N line(s)` の形である。
fn parse_log(text: &str) -> Vec<Commit> {
    let mut out = Vec::new();
    for block in text.split("------------------------------------------------------------------------") {
        let mut lines = block.trim_matches('\n').lines();
        let Some(header) = lines.next() else { continue };
        let parts: Vec<&str> = header.split(" | ").collect();
        if parts.len() < 3 || !parts[0].starts_with('r') {
            continue;
        }
        let hash = parts[0].trim().to_string();
        let author = parts[1].trim().to_string();
        // 「YYYY-MM-DD hh:mm:ss +0900 (…)」の形から日付の部分だけを取る。
        let date = parts[2].split_whitespace().next().unwrap_or("").to_string();
        // 空行を飛ばし、最初の空でないメッセージの行を件名にする。
        let subject = lines.find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
        out.push(Commit { hash, date, author, subject });
    }
    out
}

/// `file` の行ごとの blame を `svn blame -v` から取り、行の順に返す。
pub fn blame(dir: &Path, file: &Path) -> Option<Vec<BlameLine>> {
    let out = svn_output(dir, &["blame", "-v", &file.to_string_lossy()])?;
    let text = String::from_utf8_lossy(&out);
    let mut lines = Vec::new();
    for line in text.lines() {
        // 行の形は「リビジョン 作者 YYYY-MM-DD hh:mm:ss +0900 (…) 本文」である。
        let mut it = line.split_whitespace();
        let rev = it.next().unwrap_or("");
        let author = it.next().unwrap_or("").to_string();
        let date = it.next().unwrap_or("").to_string();
        lines.push(BlameLine { hash: format!("r{}", rev), author, date });
    }
    Some(lines)
}

// mutations

fn run_svn(dir: &Path, args: &[String]) -> Result<()> {
    let out = crate::proc::quiet("svn")
        .current_dir(dir)
        .arg("--non-interactive")
        .args(args)
        .output()?;
    if out.status.success() {
        Ok(())
    } else {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
}

fn with_paths(verb: &str, paths: &[PathBuf]) -> Vec<String> {
    let mut a = vec![verb.to_string()];
    a.extend(paths.iter().map(|p| p.display().to_string()));
    a
}

/// 渡したパスを `svn add` で追加の予定に入れる。
pub fn add(dir: &Path, paths: &[PathBuf]) -> Result<()> {
    run_svn(dir, &with_paths("add", paths))
}

/// 渡したパスを `svn revert` で、手元の変更と追加・削除の予定から元に戻す。
pub fn revert(dir: &Path, paths: &[PathBuf]) -> Result<()> {
    run_svn(dir, &with_paths("revert", paths))
}

/// 渡したパスを `svn resolve --accept working` で衝突の解決済みにする。
/// 作業コピーにある統合後の中身を残す。
pub fn resolve(dir: &Path, paths: &[PathBuf]) -> Result<()> {
    let mut a = vec!["resolve".to_string(), "--accept".into(), "working".into()];
    a.extend(paths.iter().map(|p| p.display().to_string()));
    run_svn(dir, &a)
}

/// 作業コピーを `svn update` で更新する。ネットワークに接続する。
pub fn update(dir: &Path) -> Result<()> {
    run_svn(dir, &["update".to_string()])
}

/// 渡したパスを `svn commit -m <メッセージ>` でコミットする。ネットワークに接続する。
pub fn commit(dir: &Path, paths: &[PathBuf], message: &str) -> Result<()> {
    let mut a = vec!["commit".to_string(), "-m".into(), message.to_string()];
    a.extend(paths.iter().map(|p| p.display().to_string()));
    run_svn(dir, &a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_mapping_and_log_parse() {
        assert_eq!(code_to_mark('M'), Some(GitMark::Modified));
        assert_eq!(code_to_mark('A'), Some(GitMark::Staged));
        assert_eq!(code_to_mark('C'), Some(GitMark::Conflict));
        assert_eq!(code_to_mark('?'), Some(GitMark::Untracked));
        assert_eq!(code_to_mark(' '), None);

        let sample = "\
------------------------------------------------------------------------
r42 | alice | 2026-07-26 10:00:00 +0900 (Fri, 26 Jul 2026) | 1 line

fix the thing
------------------------------------------------------------------------
r41 | bob | 2026-07-20 09:00:00 +0900 (Mon, 20 Jul 2026) | 2 lines

add the thing
more detail
------------------------------------------------------------------------";
        let commits = parse_log(sample);
        assert_eq!(commits.len(), 2);
        assert_eq!(commits[0].hash, "r42");
        assert_eq!(commits[0].author, "alice");
        assert_eq!(commits[0].date, "2026-07-26");
        assert_eq!(commits[0].subject, "fix the thing");
        assert_eq!(commits[1].subject, "add the thing");
    }

    #[test]
    fn not_a_working_copy_yields_none() {
        let d = tempfile::tempdir().unwrap();
        assert!(wc_root(d.path()).is_none());
        assert!(status(d.path()).is_none());
        assert!(line_changes(d.path(), &d.path().join("x")).is_none());
    }
}
