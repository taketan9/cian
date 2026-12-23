//! 2つのディレクトリのツリーを比べ、違うファイルとフォルダを一覧にする。ファイルの中身のどこが違うかは調べない。
//! 大きさが同じファイルはバイトを比べ、日時には頼らない。読む量が多いため、進み具合を伝え、取り消しを受け付ける。

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use crate::progress::Progress;

/// 項目を一覧に載せた理由を表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// 左だけにある。
    OnlyLeft,
    /// 右だけにある。
    OnlyRight,
    /// 両方にあるが違う（大きさか中身が違う、またはファイルとディレクトリが違う）。
    Differ,
}

/// 違う1つのパスを、2つの最上位からの相対パスで表す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub rel: PathBuf,
    pub status: Status,
    /// 項目が、存在する側でディレクトリの場合に true である。
    pub is_dir: bool,
}

/// 2つのツリーを比べた結果を持つ。
#[derive(Debug, Clone, Default)]
pub struct DirDiff {
    /// 違う項目を、パスの順に並べて持つ。
    pub entries: Vec<Entry>,
    /// 走査が [`MAX_ENTRIES`] に達して途中で止まった場合に true である。
    pub truncated: bool,
    /// 終わる前に取り消された場合に true である。
    pub cancelled: bool,
}

impl DirDiff {
    pub fn is_identical(&self) -> bool {
        self.entries.is_empty() && !self.truncated && !self.cancelled
    }
}

/// 結果の一覧の件数の上限である。上限を超える一覧は、スクロールして読めないためである。
pub const MAX_ENTRIES: usize = 5000;

/// `left` と `right` を再帰的に比べ、違うパスの一覧を返す。`on_progress` には、走査の進み具合を渡す。
/// 最初に `stat` だけで全体の件数を数え、進捗バーが本当の割合を表示できるようにする。
pub fn compare(
    left: &Path,
    right: &Path,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(&Progress),
) -> DirDiff {
    let total = count_entries(left, right, Path::new(""), cancel);
    let mut out = DirDiff::default();
    let mut done = 0usize;
    let mut last_report = 0usize;
    walk(left, right, Path::new(""), cancel, total, &mut done, &mut last_report, on_progress, &mut out);
    out.entries.sort_by(|a, b| a.rel.cmp(&b.rel));
    out
}

/// `stat` だけで数える最初の走査である。比べる項目（両側の和）の件数を返す。
fn count_entries(left: &Path, right: &Path, rel: &Path, cancel: &AtomicBool) -> usize {
    if cancel.load(Ordering::Relaxed) {
        return 0;
    }
    let ln = names(&left.join(rel));
    let rn = names(&right.join(rel));
    let all: BTreeSet<&String> = ln.iter().chain(rn.iter()).collect();
    let mut n = 0;
    for name in all {
        n += 1;
        let child = rel.join(name);
        let l = fs::symlink_metadata(left.join(&child)).ok();
        let r = fs::symlink_metadata(right.join(&child)).ok();
        if matches!((&l, &r), (Some(a), Some(b)) if a.is_dir() && b.is_dir()) {
            n += count_entries(left, right, &child, cancel);
        }
    }
    n
}

#[allow(clippy::too_many_arguments)]
fn walk(
    left: &Path,
    right: &Path,
    rel: &Path,
    cancel: &AtomicBool,
    total: usize,
    done: &mut usize,
    last_report: &mut usize,
    on_progress: &mut dyn FnMut(&Progress),
    out: &mut DirDiff,
) {
    if cancel.load(Ordering::Relaxed) {
        out.cancelled = true;
        return;
    }
    if out.entries.len() >= MAX_ENTRIES {
        out.truncated = true;
        return;
    }

    // 両側の名前を集める。読めないディレクトリは空として扱い、比較全体を止めない。
    let ln = names(&left.join(rel));
    let rn = names(&right.join(rel));
    let all: BTreeSet<&String> = ln.iter().chain(rn.iter()).collect();

    for name in all {
        if cancel.load(Ordering::Relaxed) {
            out.cancelled = true;
            return;
        }
        if out.entries.len() >= MAX_ENTRIES {
            out.truncated = true;
            return;
        }
        let child = rel.join(name);
        let lp = left.join(&child);
        let rp = right.join(&child);
        let lm = fs::symlink_metadata(&lp).ok();
        let rm = fs::symlink_metadata(&rp).ok();

        *done += 1;
        // 進み具合は16件ごとに伝える。1件ごとに通知すると、受け取る側の処理が追いつかなくなるためである。
        if *done - *last_report >= 16 {
            *last_report = *done;
            let p = Progress {
                files_done: *done,
                files_total: total,
                current: child.display().to_string(),
                ..Default::default()
            };
            on_progress(&p);
        }

        match (lm, rm) {
            (Some(l), None) => {
                out.entries.push(Entry { rel: child, status: Status::OnlyLeft, is_dir: l.is_dir() });
            }
            (None, Some(r)) => {
                out.entries.push(Entry { rel: child, status: Status::OnlyRight, is_dir: r.is_dir() });
            }
            (Some(l), Some(r)) => {
                let both_dirs = l.is_dir() && r.is_dir();
                if both_dirs {
                    // 両方がディレクトリの場合は中へ進む。ディレクトリ自体は同じとみなし、違う中身だけを一覧に載せる。
                    walk(left, right, &child, cancel, total, done, last_report, on_progress, out);
                } else if l.is_dir() != r.is_dir() {
                    // 片方がディレクトリで、もう片方がファイルの場合は、違いとして載せる。
                    out.entries.push(Entry { rel: child, status: Status::Differ, is_dir: false });
                } else if files_differ(&lp, &rp, &l, &r, cancel) {
                    out.entries.push(Entry { rel: child, status: Status::Differ, is_dir: false });
                }
            }
            (None, None) => {}
        }
    }
}

/// `dir` の直下の名前を返す。読めない場合は空の一覧を返す。
fn names(dir: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()
}

/// 2つのファイルが違うかを返す。大きさが違えば違い、同じ大きさならバイトを比べる。
/// 読めないファイルは、同じと報告せずに違いとして扱う。
fn files_differ(lp: &Path, rp: &Path, l: &fs::Metadata, r: &fs::Metadata, cancel: &AtomicBool) -> bool {
    if l.len() != r.len() {
        return true;
    }
    // 読めないファイルは、同じと報告せずに違いとして扱う。
    contents_differ(lp, rp, cancel).unwrap_or(true)
}

/// 同じ大きさの2つのファイルをバイトごとに比べる。最初の違いで止め、塊ごとに取り消しの値を確かめる。
fn contents_differ(lp: &Path, rp: &Path, cancel: &AtomicBool) -> std::io::Result<bool> {
    let mut lf = fs::File::open(lp)?;
    let mut rf = fs::File::open(rp)?;
    let mut lb = vec![0u8; 64 * 1024];
    let mut rb = vec![0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(false); // 呼び出し側が取り消しに気付いて結果を使わない
        }
        let ln = read_full(&mut lf, &mut lb)?;
        let rn = read_full(&mut rf, &mut rb)?;
        if ln != rn {
            return Ok(true);
        }
        if ln == 0 {
            return Ok(false); // 両方が同時に終わりに達し、すべてのバイトが同じである
        }
        if lb[..ln] != rb[..rn] {
            return Ok(true);
        }
    }
}

/// `buf` をできるだけ埋め、読んだバイト数を返す（終わりでは 0）。
/// 片方のファイルが短く読めただけの場合を、違いと取り違えないためである。
fn read_full(f: &mut fs::File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// パスの更新日時を設定する。試験のために用意した関数である。
#[doc(hidden)]
pub fn set_mtime(path: &Path, t: SystemTime) -> std::io::Result<()> {
    fs::OpenOptions::new().write(true).open(path)?.set_modified(t)
}

// フォルダの比較の結果を、HTML か Markdown に書き出す

fn counts(entries: &[Entry]) -> (usize, usize, usize) {
    let (mut m, mut a, mut d) = (0, 0, 0);
    for e in entries {
        match e.status {
            Status::Differ => m += 1,
            Status::OnlyRight => a += 1,
            Status::OnlyLeft => d += 1,
        }
    }
    (m, a, d)
}

fn rel_name(e: &Entry) -> String {
    let mut n = e.rel.display().to_string().replace('\\', "/");
    if e.is_dir {
        n.push('/');
    }
    n
}

/// フォルダの比較の結果を、単体で開ける HTML に書き出す。パスがどちらの側にあるかを、左右の列で示す。
pub fn to_html(entries: &[Entry], left: &str, right: &str, truncated: bool) -> String {
    use crate::diff::{html_escape, REPORT_STYLE};
    let (m, a, d) = counts(entries);
    let mut s = String::new();
    s.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    s.push_str(&format!("<title>compare: {} \u{2194} {}</title>\n", html_escape(left), html_escape(right)));
    s.push_str(REPORT_STYLE);
    s.push_str("</head>\n<body>\n");
    s.push_str(&format!(
        "<h1>{} <span class=\"arrow\">\u{2194}</span> {}</h1>\n",
        html_escape(left),
        html_escape(right)
    ));
    let cut = if truncated { "  (stopped at 5000)" } else { "" };
    s.push_str(&format!("<p class=\"summary\">~{} differ · +{} right-only · -{} left-only{}</p>\n", m, a, d, cut));
    s.push_str("<table>\n<thead><tr><th>");
    s.push_str(&html_escape(left));
    s.push_str("</th><th class=\"num\">\u{0394}</th><th>");
    s.push_str(&html_escape(right));
    s.push_str("</th></tr></thead>\n<tbody>\n");
    for e in entries {
        let name = html_escape(&rel_name(e));
        let (cls, l, mid, r) = match e.status {
            Status::OnlyLeft => ("del", name.as_str(), "\u{25c0}", ""),
            Status::OnlyRight => ("add", "", "\u{25b6}", name.as_str()),
            Status::Differ => ("chg", name.as_str(), "\u{2260}", name.as_str()),
        };
        let cell = |t: &str| if t.is_empty() {
            "<td class=\"empty\"></td>".to_string()
        } else {
            format!("<td class=\"code\">{}</td>", t)
        };
        s.push_str(&format!(
            "<tr class=\"{}\">{}<td class=\"num\">{}</td>{}</tr>\n",
            cls, cell(l), mid, cell(r)
        ));
    }
    s.push_str("</tbody>\n</table>\n</body>\n</html>\n");
    s
}

/// フォルダの比較の結果を Markdown の表に書き出す。左右の列の間に、`-` 左だけ・`+` 右だけ・`~` 違う、の印を置く。
pub fn to_markdown(entries: &[Entry], left: &str, right: &str, truncated: bool) -> String {
    use crate::diff::md_code;
    let (m, a, d) = counts(entries);
    let mut s = String::new();
    s.push_str(&format!("# compare: {} \u{2194} {}\n\n", left, right));
    let cut = if truncated { "  (stopped at 5000)" } else { "" };
    s.push_str(&format!("`~{} differ  +{} right-only  -{} left-only{}`\n\n", m, a, d, cut));
    let h = |x: &str| x.replace('|', "\\|");
    s.push_str(&format!("| {} |   | {} |\n", h(left), h(right)));
    s.push_str("|---|:-:|---|\n");
    for e in entries {
        let name = rel_name(e);
        let (st, l, r) = match e.status {
            Status::OnlyLeft => ("-", md_code(&name), " ".to_string()),
            Status::OnlyRight => ("+", " ".to_string(), md_code(&name)),
            Status::Differ => ("~", md_code(&name), md_code(&name)),
        };
        s.push_str(&format!("| {} | {} | {} |\n", l, st, r));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn run(l: &Path, r: &Path) -> Vec<(String, Status)> {
        let cancel = AtomicBool::new(false);
        compare(l, r, &cancel, &mut |_| {})
            .entries
            .into_iter()
            .map(|e| (e.rel.display().to_string().replace('\\', "/"), e.status))
            .collect()
    }

    fn sample_entries() -> Vec<Entry> {
        vec![
            Entry { rel: PathBuf::from("only_left.txt"), status: Status::OnlyLeft, is_dir: false },
            Entry { rel: PathBuf::from("only_right.txt"), status: Status::OnlyRight, is_dir: false },
            Entry { rel: PathBuf::from("changed.txt"), status: Status::Differ, is_dir: false },
        ]
    }

    #[test]
    fn html_export_puts_each_path_on_its_side() {
        let html = to_html(&sample_entries(), "LEFT", "RIGHT", false);
        assert!(html.contains("<table"));
        assert!(html.contains("only_left.txt") && html.contains("only_right.txt"));
        // 左だけの行は削除、右だけの行は追加、違う行は変更の見た目にする。違う行のパスは左右に1回ずつ出る。
        assert!(html.contains("class=\"del\"") && html.contains("class=\"add\"") && html.contains("class=\"chg\""));
        assert_eq!(html.matches("changed.txt").count(), 2, "differing path on both sides");
    }

    #[test]
    fn markdown_export_is_a_left_right_table() {
        let md = to_markdown(&sample_entries(), "LEFT", "RIGHT", false);
        assert!(md.starts_with("# compare: LEFT \u{2194} RIGHT"));
        assert!(md.contains("| LEFT |   | RIGHT |"), "header names both sides: {}", md);
        // 名前の列と印の組み合わせを、行ごとに比べる。
        let rows: Vec<&str> = md.lines().skip_while(|l| !l.starts_with("|---")).skip(1).collect();
        assert_eq!(
            rows,
            [
                "| `only_left.txt` | - |   |",
                "|   | + | `only_right.txt` |",
                "| `changed.txt` | ~ | `changed.txt` |",
            ]
        );
    }

    #[test]
    fn identical_trees_report_nothing_regardless_of_mtime() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        for d in [l.path(), r.path()] {
            fs::create_dir(d.join("sub")).unwrap();
            fs::write(d.join("a.txt"), b"hello").unwrap();
            fs::write(d.join("sub/b.txt"), b"world").unwrap();
        }
        // 片方の更新日時だけを変える。中身の比較は日時を見ないため、2つのツリーは同じと判定する。
        set_mtime(&l.path().join("a.txt"), SystemTime::UNIX_EPOCH + Duration::from_secs(5)).unwrap();
        let cancel = AtomicBool::new(false);
        assert!(compare(l.path(), r.path(), &cancel, &mut |_| {}).is_identical());
    }

    #[test]
    fn same_size_but_different_bytes_is_a_diff() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        fs::write(l.path().join("f.txt"), b"aaaaa").unwrap();
        fs::write(r.path().join("f.txt"), b"aaaab").unwrap(); // 長さは同じで、最後のバイトだけが違う
        assert_eq!(run(l.path(), r.path()), vec![("f.txt".to_string(), Status::Differ)]);
    }

    #[test]
    fn progress_is_reported() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        for i in 0..40 {
            fs::write(l.path().join(format!("f{i}")), b"x").unwrap();
            fs::write(r.path().join(format!("f{i}")), b"x").unwrap();
        }
        let cancel = AtomicBool::new(false);
        let mut seen_total = 0;
        compare(l.path(), r.path(), &cancel, &mut |p| seen_total = p.files_total);
        assert!(seen_total >= 40, "a total was reported: {}", seen_total);
    }

    #[test]
    fn only_on_one_side_is_reported_without_descending() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        // 中身を持つディレクトリを、左だけに置く。
        fs::create_dir_all(l.path().join("onlyL/deep")).unwrap();
        fs::write(l.path().join("onlyL/deep/x.txt"), b"x").unwrap();
        // ファイルを、右だけに置く。
        fs::write(r.path().join("onlyR.txt"), b"r").unwrap();

        let hits = run(l.path(), r.path());
        assert!(hits.contains(&("onlyL".to_string(), Status::OnlyLeft)), "{:?}", hits);
        assert!(hits.contains(&("onlyR.txt".to_string(), Status::OnlyRight)), "{:?}", hits);
        // 左だけのディレクトリは名前を載せ、中身は載せない。
        assert!(!hits.iter().any(|(p, _)| p.contains("deep")), "should not descend: {:?}", hits);
    }

    #[test]
    fn a_size_difference_is_a_diff() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        fs::write(l.path().join("f.txt"), b"short").unwrap();
        fs::write(r.path().join("f.txt"), b"a much longer body").unwrap();
        assert_eq!(run(l.path(), r.path()), vec![("f.txt".to_string(), Status::Differ)]);
    }

    #[test]
    fn same_size_same_bytes_different_mtime_is_not_a_diff() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        fs::write(l.path().join("f.txt"), b"12345").unwrap();
        fs::write(r.path().join("f.txt"), b"12345").unwrap();
        let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        set_mtime(&l.path().join("f.txt"), base).unwrap();
        set_mtime(&r.path().join("f.txt"), base + Duration::from_secs(60)).unwrap();
        assert!(run(l.path(), r.path()).is_empty(), "content is equal, timestamps ignored");
    }

    #[test]
    fn a_file_versus_a_directory_of_the_same_name_differs() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        fs::write(l.path().join("thing"), b"file").unwrap();
        fs::create_dir(r.path().join("thing")).unwrap();
        assert_eq!(run(l.path(), r.path()), vec![("thing".to_string(), Status::Differ)]);
    }

    #[test]
    fn cancelling_stops_the_walk() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        fs::write(l.path().join("a"), b"x").unwrap();
        let cancel = AtomicBool::new(true);
        let d = compare(l.path(), r.path(), &cancel, &mut |_| {});
        assert!(d.cancelled);
    }
}
