//! ディレクトリから下を再帰的に検索する。検索には時間がかかる場合があるため、
//! 見つけた結果を順に返し、途中で取り消せるようにする。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// One match.
#[derive(Debug, Clone)]
pub struct Hit {
    /// 項目の絶対パスを持つ。
    pub path: PathBuf,
    /// 検索の起点からの相対パスを持つ。結果の一覧は相対パスを表示する。絶対パスで表示すると、どの行も起点の長いパスで始まるためである。
    pub rel: PathBuf,
    pub is_dir: bool,
    /// 内容の一致では、1から数えた行番号と行の文字列を持つ。
    pub line: Option<(usize, String)>,
}

/// 検索が何を調べるかを表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// 項目の名前を照合する。
    Name,
    /// ファイルの中の文字列を照合する。
    Content,
}

/// 検索語の照合方法を表す。そのままの語は大文字小文字を区別しない部分一致で照合する。
/// `/pattern/` は正規表現で、大文字小文字を区別する。`/pattern/i` は区別しない。
#[derive(Debug, Clone)]
pub enum Matcher {
    /// 大文字小文字を区別しない部分一致で、小文字にして保持する。
    Literal(String),
    Regex(regex::Regex),
}

impl Matcher {
    /// 利用者の入力から照合方法を作る。`/re/` と `/re/i` は正規表現になる。
    /// 誤った正規表現は部分一致に切り替えずエラーを返す。利用者の意図と違う検索の結果を表示しないためである。
    pub fn parse(input: &str) -> Result<Matcher, String> {
        let Some(body) = input.strip_prefix('/') else {
            return Ok(Matcher::Literal(input.to_lowercase()));
        };
        // 最後の `/` で正規表現を閉じ、後ろをフラグとして読む。`/a/b/` のように、途中に `/` を含む正規表現も書けるようにするためである。
        let Some(end) = body.rfind('/') else {
            return Err("unterminated pattern — close it with / (e.g. /ORA-\\d+/)".to_string());
        };
        let (pat, flags) = (&body[..end], &body[end + 1..]);
        if !flags.is_empty() && flags != "i" {
            return Err(format!("unknown regex flag {flags:?} — only /…/i is supported"));
        }
        let re = regex::RegexBuilder::new(pat)
            .case_insensitive(flags == "i")
            .build()
            .map_err(|e| shorten_regex_error(&e))?;
        Ok(Matcher::Regex(re))
    }

    pub fn is_empty(&self) -> bool {
        match self {
            Matcher::Literal(s) => s.is_empty(),
            Matcher::Regex(re) => re.as_str().is_empty(),
        }
    }

    /// `hay` が一致するかを返す。一覧のマスク（`*.log` など）も `matches` で名前を照合する。
    pub fn matches(&self, hay: &str) -> bool {
        match self {
            Matcher::Literal(s) => hay.to_lowercase().contains(s),
            Matcher::Regex(re) => re.is_match(hay),
        }
    }

    /// `hay` の中の一致を、文字の位置の `(start, end)`（end は含まない）で順に返す。
    /// ビューアが強調と n/N の移動に使う。長さが 0 の一致は、強調する文字が無いため除く。
    pub fn find_ranges(&self, hay: &str) -> Vec<(usize, usize)> {
        let char_at = |byte: usize| hay[..byte].chars().count();
        match self {
            Matcher::Literal(s) => {
                if s.is_empty() {
                    return Vec::new();
                }
                // 小文字にしてもバイト長が変わらない場合だけ、小文字にした文字列のバイト位置を、元の文字列でも使える。
                // バイト長が変わる文字を含む場合は、1文字ずつ照合する。
                let lower = hay.to_lowercase();
                if lower.len() == hay.len() {
                    let mut out = Vec::new();
                    let mut from = 0;
                    while let Some(rel) = lower[from..].find(s.as_str()) {
                        let b = from + rel;
                        out.push((char_at(b), char_at(b + s.len())));
                        from = b + s.len().max(1);
                    }
                    out
                } else {
                    let hay_chars: Vec<char> = hay.chars().collect();
                    let needle: Vec<char> = s.chars().collect();
                    let mut out = Vec::new();
                    let mut i = 0;
                    while i + needle.len() <= hay_chars.len() {
                        let window = &hay_chars[i..i + needle.len()];
                        let matched = window
                            .iter()
                            .flat_map(|c| c.to_lowercase())
                            .eq(needle.iter().copied());
                        if matched {
                            out.push((i, i + needle.len()));
                            i += needle.len();
                        } else {
                            i += 1;
                        }
                    }
                    out
                }
            }
            Matcher::Regex(re) => re
                .find_iter(hay)
                .filter(|m| m.start() < m.end())
                .map(|m| (char_at(m.start()), char_at(m.end())))
                .collect(),
        }
    }
}

/// 正規表現のエラーを1行に縮める。複数行の診断と ^ の図は、端末版のメッセージの行に収まらないためである。
pub(crate) fn shorten_regex_error(e: &regex::Error) -> String {
    let s = e.to_string();
    let mut lines = s.lines().filter(|l| !l.trim().is_empty());
    let head = lines.next().unwrap_or("bad regex").trim().to_string();
    match lines.next_back() {
        Some(reason) => format!("{}: {}", head, reason.trim()),
        None => head,
    }
}

/// 何を検索するかを表す。
#[derive(Debug, Clone)]
pub struct Query {
    pub matcher: Matcher,
    /// 名前がドットで始まるディレクトリの中も検索する。
    pub include_hidden: bool,
    pub mode: Mode,
}

impl Query {
    /// 名前を部分一致で探す検索の条件を作る。コードから条件を組み立てる呼び出し側が使う。
    pub fn new(needle: impl Into<String>) -> Self {
        Self {
            matcher: Matcher::Literal(needle.into().to_lowercase()),
            include_hidden: false,
            mode: Mode::Name,
        }
    }

    pub fn content(needle: impl Into<String>) -> Self {
        Self { mode: Mode::Content, ..Self::new(needle) }
    }

    /// 利用者の入力から検索の条件を作る。`/re/` は正規表現、ほかは部分一致になる。`mode` で名前か内容かを選ぶ。
    pub fn parse(input: &str, mode: Mode) -> Result<Self, String> {
        Ok(Self { matcher: Matcher::parse(input)?, include_hidden: false, mode })
    }

    fn matches(&self, name: &str) -> bool {
        self.matcher.is_empty() || self.matcher.matches(name)
    }
}

/// 内容の検索は、`MAX_GREP_BYTES` より大きいファイルを読まない。
/// データベースのダンプやディスクイメージを読むと、検索に時間がかかりすぎるためである。
pub const MAX_GREP_BYTES: u64 = 8 * 1024 * 1024;

/// バイナリかを判定するため、ファイルの先頭から NUL を探すバイト数を表す。
const SNIFF: usize = 8000;

/// `path` の中で検索語に一致する行をすべて報告する。大きすぎるファイルとバイナリは飛ばす。
/// UTF-8 で読めないファイルは Shift_JIS で読み直す。業務の日本語のログは SJIS が多く、読まずに飛ばすと、「一致なし」と誤って報告するためである。
fn grep_file(
    path: &Path,
    matcher: &Matcher,
    cancel: &AtomicBool,
    mut on_line: impl FnMut(usize, String),
) {
    let Ok(meta) = fs::metadata(path) else { return };
    if meta.len() > MAX_GREP_BYTES {
        return;
    }
    // クラウドの未取得のファイルは、検索のためにダウンロードしない。
    if crate::cloud::skip_meta(&meta) {
        return;
    }
    let Ok(bytes) = fs::read(path) else { return };
    if bytes[..bytes.len().min(SNIFF)].contains(&0) {
        return;
    }
    let text = match String::from_utf8(bytes) {
        Ok(t) => t,
        Err(e) => {
            let bytes = e.into_bytes();
            let (decoded, _, had_errors) = encoding_rs::SHIFT_JIS.decode(&bytes);
            if had_errors {
                return; // UTF-8 でも SJIS でもないため、バイナリとして飛ばす
            }
            decoded.into_owned()
        }
    };
    for (i, line) in text.lines().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if matcher.matches(line) {
            // 長い行は一覧に収まらず、メモリも多く使うため、300字で切る。
            let shown: String = line.trim().chars().take(300).collect();
            on_line(i + 1, shown);
        }
    }
}

/// 検索の結果の件数の上限である。上限に達すると、検索を止める。上限を超える一覧は、スクロールして読めないためである。
pub const MAX_HITS: usize = 5000;

/// How a search ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Complete,
    Cancelled,
    /// Stopped at [`MAX_HITS`].
    Truncated,
}

/// `root` から幅優先で辿り、一致を `on_hit` で報告する。目的のファイルは浅い階層にある場合が多く、
/// 浅い順に報告すれば、途中で取り消しても役に立つ結果が残るためである。
pub fn search(
    root: &Path,
    query: &Query,
    cancel: &AtomicBool,
    on_hit: &mut dyn FnMut(Hit),
) -> Outcome {
    let mut queue = std::collections::VecDeque::from([root.to_path_buf()]);
    let mut found = 0usize;
    while let Some(dir) = queue.pop_front() {
        if cancel.load(Ordering::Relaxed) {
            return Outcome::Cancelled;
        }
        // 読めないディレクトリ（権限が無いなど）は珍しくないため、検索全体を止めずに飛ばす。
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            if cancel.load(Ordering::Relaxed) {
                return Outcome::Cancelled;
            }
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let hidden = name.starts_with('.');
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);

            let visible = query.include_hidden || !hidden;
            match query.mode {
                Mode::Name => {
                    if visible && query.matches(&name) {
                        let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
                        on_hit(Hit { path: path.clone(), rel, is_dir, line: None });
                        found += 1;
                        if found >= MAX_HITS {
                            return Outcome::Truncated;
                        }
                    }
                }
                Mode::Content => {
                    if visible && !is_dir && !query.matcher.is_empty() {
                        let rel = path.strip_prefix(root).unwrap_or(&path).to_path_buf();
                        let mut stop = false;
                        grep_file(&path, &query.matcher, cancel, |n, text| {
                            if found < MAX_HITS {
                                on_hit(Hit {
                                    path: path.clone(),
                                    rel: rel.clone(),
                                    is_dir: false,
                                    line: Some((n, text)),
                                });
                                found += 1;
                            } else {
                                stop = true;
                            }
                        });
                        if stop {
                            return Outcome::Truncated;
                        }
                    }
                }
            }
            // シンボリックリンクのディレクトリは辿らない。上の階層を指すリンクがあると、検索が終わらなくなるためである。
            if is_dir && !path.is_symlink() && (query.include_hidden || !hidden) {
                queue.push_back(path);
            }
        }
    }
    Outcome::Complete
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("src/deep/deeper")).unwrap();
        fs::create_dir_all(d.path().join(".hidden")).unwrap();
        fs::write(d.path().join("readme.md"), b"").unwrap();
        fs::write(d.path().join("src/main.rs"), b"").unwrap();
        fs::write(d.path().join("src/deep/notes.md"), b"").unwrap();
        fs::write(d.path().join("src/deep/deeper/main.rs"), b"").unwrap();
        fs::write(d.path().join(".hidden/secret.md"), b"").unwrap();
        d
    }

    fn run(root: &Path, q: Query) -> (Vec<String>, Outcome) {
        let cancel = AtomicBool::new(false);
        let mut names = Vec::new();
        let out = search(root, &q, &cancel, &mut |h| {
            names.push(h.rel.display().to_string().replace('\\', "/"))
        });
        (names, out)
    }

    #[test]
    fn finds_matches_at_every_depth() {
        let d = tree();
        let (mut names, out) = run(d.path(), Query::new("main"));
        names.sort();
        assert_eq!(out, Outcome::Complete);
        assert_eq!(names, vec!["src/deep/deeper/main.rs", "src/main.rs"]);
    }

    #[test]
    fn matching_is_case_insensitive() {
        let d = tree();
        let (names, _) = run(d.path(), Query::new("README"));
        assert_eq!(names, vec!["readme.md"]);
    }

    /// 浅い階層の結果が先に届くことを確かめる。途中で取り消しても、浅い階層の一致が画面に残るようにするためである。
    #[test]
    fn results_come_back_shallowest_first() {
        let d = tree();
        let (names, _) = run(d.path(), Query::new(".md"));
        let depth = |s: &String| s.matches('/').count();
        assert!(
            names.windows(2).all(|w| depth(&w[0]) <= depth(&w[1])),
            "not breadth-first: {:?}",
            names
        );
    }

    #[test]
    fn hidden_directories_are_skipped_unless_asked_for() {
        let d = tree();
        let (names, _) = run(d.path(), Query::new("secret"));
        assert!(names.is_empty(), "should not descend into .hidden: {:?}", names);

        let q = Query { include_hidden: true, ..Query::new("secret") };
        let (names, _) = run(d.path(), q);
        assert_eq!(names, vec![".hidden/secret.md"]);
    }

    #[test]
    fn directories_are_matched_too() {
        let d = tree();
        let (names, _) = run(d.path(), Query::new("deeper"));
        assert_eq!(names, vec!["src/deep/deeper"]);
    }

    #[test]
    fn cancelling_stops_the_walk() {
        let d = tree();
        let cancel = AtomicBool::new(true);
        let mut n = 0;
        let out = search(d.path(), &Query::new(""), &cancel, &mut |_| n += 1);
        assert_eq!(out, Outcome::Cancelled);
        assert_eq!(n, 0, "already cancelled: nothing should be walked");
    }

    /// 読めないディレクトリがあっても、残りの場所の一致を最後まで返すことを確かめる。
    /// Windows では、読めないディレクトリを権限の数値で作れないため、Unix でだけ試験する。
    #[cfg(unix)]
    #[test]
    fn an_unreadable_directory_does_not_abort_the_search() {
        let d = tree();
        let locked = d.path().join("locked");
        fs::create_dir(&locked).unwrap();
        if !crate::testkit::lock_dir(&locked) {
            return;
        }
        let (mut names, out) = run(d.path(), Query::new("main"));
        crate::testkit::unlock_dir(&locked);
        names.sort();
        assert_eq!(out, Outcome::Complete);
        assert_eq!(names, ["src/deep/deeper/main.rs", "src/main.rs"]);
    }
}

#[cfg(test)]
mod grep_tests {
    use super::*;

    fn tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("src")).unwrap();
        fs::write(d.path().join("a.txt"), "alpha\nTODO: fix this\nomega\n").unwrap();
        fs::write(d.path().join("src/b.rs"), "fn main() {}\n// todo later\n").unwrap();
        fs::write(d.path().join("clean.txt"), "nothing here\n").unwrap();
        // 検索語をバイト列として含むバイナリのファイルを置く。
        fs::write(d.path().join("blob.bin"), b"\x00\x01todo\x00\xff").unwrap();
        d
    }

    fn run(root: &Path, needle: &str) -> Vec<(String, usize, String)> {
        let cancel = AtomicBool::new(false);
        let mut out = Vec::new();
        search(root, &Query::content(needle), &cancel, &mut |h| {
            let (n, text) = h.line.clone().unwrap();
            out.push((h.rel.display().to_string().replace('\\', "/"), n, text));
        });
        out.sort();
        out
    }

    #[test]
    fn finds_matching_lines_with_their_numbers() {
        let d = tree();
        let hits = run(d.path(), "todo");
        assert_eq!(
            hits,
            vec![
                ("a.txt".to_string(), 2, "TODO: fix this".to_string()),
                ("src/b.rs".to_string(), 2, "// todo later".to_string()),
            ],
            "case-insensitive, line-numbered, and recursive"
        );
    }

    /// バイナリのファイルを飛ばすことを確かめる。バイナリの中で一致しても、読めない文字の並びしか表示できないためである。
    #[test]
    fn binary_files_are_skipped() {
        let d = tree();
        let hits = run(d.path(), "todo");
        assert!(!hits.iter().any(|(p, _, _)| p.contains("blob")), "{:?}", hits);
    }

    #[test]
    fn files_over_the_size_limit_are_skipped() {
        let d = tempfile::tempdir().unwrap();
        let big = d.path().join("huge.log");
        let mut text = String::with_capacity(MAX_GREP_BYTES as usize + 64);
        while text.len() < MAX_GREP_BYTES as usize + 32 {
            text.push_str("filler line\n");
        }
        text.push_str("needle here\n");
        fs::write(&big, &text).unwrap();
        assert!(fs::metadata(&big).unwrap().len() > MAX_GREP_BYTES);
        assert!(run(d.path(), "needle").is_empty(), "should not read a huge file");
    }

    #[test]
    fn an_empty_needle_matches_nothing_rather_than_every_line() {
        let d = tree();
        assert!(run(d.path(), "").is_empty());
    }

    fn run_q(root: &Path, q: Query) -> Vec<(String, usize, String)> {
        let cancel = AtomicBool::new(false);
        let mut out = Vec::new();
        search(root, &q, &cancel, &mut |h| {
            let (n, text) = h.line.clone().unwrap();
            out.push((h.rel.display().to_string().replace('\\', "/"), n, text));
        });
        out.sort();
        out
    }

    /// Shift_JIS のログを、UTF-8 で入力した日本語の検索語で検索できることを確かめる。
    /// UTF-8 でないファイルを飛ばすと、調べていないのに「一致なし」と報告するためである。
    #[test]
    fn grep_reads_shift_jis_files() {
        let d = tempfile::tempdir().unwrap();
        let (sjis, _, _) = encoding_rs::SHIFT_JIS.encode("1行目は正常\n2行目でエラーが発生\n");
        fs::write(d.path().join("batch.log"), &sjis).unwrap();
        let hits = run_q(d.path(), Query::content("エラー"));
        assert_eq!(hits, vec![("batch.log".to_string(), 2, "2行目でエラーが発生".to_string())]);
    }

    /// `/re/` の形で正規表現の検索ができることを、ORA- のエラー番号で確かめる。
    #[test]
    fn grep_accepts_a_regex() {
        let d = tempfile::tempdir().unwrap();
        fs::write(
            d.path().join("alert.log"),
            "ok so far\nORA-01555: snapshot too old\nORA-00600: internal\nnot ora-1 here\n",
        )
        .unwrap();
        let q = Query::parse(r"/^ORA-\d+/", Mode::Content).unwrap();
        let hits = run_q(d.path(), q);
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert!(hits.iter().all(|(_, _, l)| l.starts_with("ORA-")));
    }

    /// `/re/` は正規表現、そのままの入力は部分一致になり、誤った正規表現はエラーになることを確かめる。
    #[test]
    fn pattern_language_parses_literals_regexes_and_rejects_junk() {
        assert!(matches!(Matcher::parse("ORA-").unwrap(), Matcher::Literal(s) if s == "ora-"));
        // 正規表現は、初期設定では大文字小文字を区別する。
        let re = Matcher::parse(r"/ORA-\d+/").unwrap();
        assert!(re.matches("ORA-01555: snapshot too old"));
        assert!(!re.matches("ora-01555"), "regex is case-sensitive without /i");
        // `i` を付けると大文字小文字を区別しない。
        assert!(Matcher::parse(r"/ora-\d+/i").unwrap().matches("ORA-600"));
        // 最後の `/` で正規表現を閉じるため、途中の `/` は文字として照合する。
        assert!(Matcher::parse("/a/b/").unwrap().matches("path a/b here"));

        assert!(Matcher::parse("/oops").is_err(), "unterminated pattern");
        assert!(Matcher::parse("/re/x").is_err(), "unknown flag");
        let msg = Matcher::parse(r"/(/").unwrap_err();
        assert!(msg.lines().count() == 1, "one line, fit for a status bar: {msg:?}");
    }

    /// 範囲はバイトではなく文字の位置で返る。バイトの位置で返すと、日本語を含む行で強調の位置がずれるためである。
    #[test]
    fn find_ranges_reports_char_columns() {
        let lit = Matcher::parse("エラー").unwrap();
        assert_eq!(lit.find_ranges("処理でエラー発生、エラー継続"), vec![(3, 6), (9, 12)]);
        let re = Matcher::parse(r"/\d+件/").unwrap();
        assert_eq!(re.find_ranges("成功12件、失敗3件"), vec![(2, 5), (8, 10)]);
        assert!(Matcher::parse("").unwrap().find_ranges("anything").is_empty());
    }

    #[test]
    fn name_search_accepts_a_regex() {
        let d = tree();
        let q = Query::parse(r"/\.rs$/", Mode::Name).unwrap();
        let cancel = AtomicBool::new(false);
        let mut names = Vec::new();
        search(d.path(), &q, &cancel, &mut |h| {
            names.push(h.rel.display().to_string().replace('\\', "/"));
        });
        names.sort();
        assert_eq!(names, vec!["src/b.rs"]);
    }

    #[test]
    fn a_name_search_still_reports_no_line() {
        let d = tree();
        let cancel = AtomicBool::new(false);
        let mut lines = Vec::new();
        search(d.path(), &Query::new("a.txt"), &cancel, &mut |h| lines.push(h.line.clone()));
        assert_eq!(lines, vec![None]);
    }
}
