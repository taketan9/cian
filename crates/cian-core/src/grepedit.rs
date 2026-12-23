//! grep で見つけたファイルをまとめて置換する。[`plan`] は読むだけで、[`apply`] が書く。
//! [`apply`] は各ファイルを読み直し、確認後に変わった行と、元に戻せないファイルを書き換えずに報告する。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::substitute::{self, Substitution};
use crate::viewer::{Eol, TextEncoding};

/// 置換で扱うファイルの大きさの上限である。grep と同じ上限にする。grep で見つかったファイルが、大きさのために置換できなくなるのを防ぐためである。
pub const MAX_BYTES: u64 = crate::search::MAX_GREP_BYTES;

/// 編集のために読んだテキストファイルである。
/// 書き戻すために、文字コード・BOM・改行の種類を一緒に持つ。
#[derive(Debug, Clone)]
pub struct TextFile {
    pub lines: Vec<String>,
    pub encoding: TextEncoding,
    pub bom: bool,
    pub eol: Eol,
    /// ファイルが改行で終わっていた場合に true である。
    /// 記録しないと、保存のたびに末尾の改行が増えるか消え、置換した全ファイルに差分が出るためである。
    pub trailing_eol: bool,
}

/// `path` をテキストとして読み、保存で戻す情報（文字コード・BOM・改行）を一緒に返す。
/// ビューアの読み込みと違ってタブを展開しない。Makefile のタブが空白に変わると、動かなくなるためである。
pub fn read_text(path: &Path) -> Result<TextFile> {
    let meta = std::fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    if meta.is_dir() {
        anyhow::bail!("is a directory");
    }
    if meta.len() > MAX_BYTES {
        anyhow::bail!("{} MB を超えています", MAX_BYTES / (1024 * 1024));
    }
    if crate::cloud::skip_meta(&meta) {
        anyhow::bail!("まだダウンロードされていません（クラウドのファイルです）");
    }
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    if bytes.iter().take(8000).any(|b| *b == 0) {
        anyhow::bail!("バイナリに見えます");
    }
    let (encoding, bom) = match () {
        _ if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) => (TextEncoding::Utf8, true),
        _ if bytes.starts_with(&[0xFF, 0xFE]) => (TextEncoding::Utf16Le, true),
        _ if bytes.starts_with(&[0xFE, 0xFF]) => (TextEncoding::Utf16Be, true),
        _ => {
            // grep と同じく UTF-8 を先に試し、読めない場合は Shift_JIS で読む。社内のログやバッチの出力が SJIS のためである。
            let (_, _, bad) = encoding_rs::UTF_8.decode(&bytes);
            if bad {
                let (_, _, sjis_bad) = encoding_rs::SHIFT_JIS.decode(&bytes);
                if sjis_bad {
                    anyhow::bail!("UTF-8 でも Shift_JIS でもありません");
                }
                (TextEncoding::ShiftJis, false)
            } else {
                (TextEncoding::Utf8, false)
            }
        }
    };
    let text = encoding.decode(&bytes);
    let eol = Eol::detect(&text);
    let trailing_eol = text.ends_with('\n') || text.ends_with('\r');
    Ok(TextFile { lines: text.lines().map(str::to_string).collect(), encoding, bom, eol, trailing_eol })
}

/// `file` を、読んだときの文字コード・BOM・改行の種類のまま `path` に書き戻す。
pub fn write_text(path: &Path, file: &TextFile) -> Result<()> {
    let sep = file.eol.as_str();
    let mut text = file.lines.join(sep);
    if file.trailing_eol {
        text.push_str(sep);
    }
    let mut bytes = Vec::new();
    if file.bom {
        bytes.extend_from_slice(match file.encoding {
            TextEncoding::Utf8 => &[0xEF, 0xBB, 0xBF][..],
            TextEncoding::Utf16Le => &[0xFF, 0xFE][..],
            TextEncoding::Utf16Be => &[0xFE, 0xFF][..],
            TextEncoding::ShiftJis => &[][..],
        });
    }
    let lost = file.encoding.cannot_hold(&text);
    if !lost.is_empty() {
        anyhow::bail!(
            "{} is Shift_JIS, which has no {} — not saved",
            path.display(),
            lost.iter().collect::<String>()
        );
    }
    bytes.extend_from_slice(&file.encoding.encode(&text));
    std::fs::write(path, bytes).with_context(|| format!("write {}", path.display()))
}

/// 置換が変える1行を、利用者の承認のために表示する形で持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: PathBuf,
    /// ファイルの中の行の番号（0 始まり）である。画面には `line + 1` で表示する。
    pub line: usize,
    pub before: String,
    pub after: String,
    /// 変更を置換に含める場合に true である。最初は、すべての変更をチェック済みにする。
    /// 全部を置換する場合が多く、除く変更だけチェックを外すほうが、操作が少ないためである。
    pub picked: bool,
}

/// 置換の対象から外したファイルと、外した理由を持つ。
/// 「一致が0件」と「読んでいない」を区別できるように、省かずに報告する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skipped {
    pub path: PathBuf,
    pub why: String,
}

/// `sub` が `paths` に加える変更をすべて求める。ファイルには書かない。
pub fn plan(paths: &[PathBuf], sub: &Substitution) -> (Vec<Change>, Vec<Skipped>) {
    let mut changes = Vec::new();
    let mut skipped = Vec::new();
    for path in paths {
        let file = match read_text(path) {
            Ok(f) => f,
            Err(e) => {
                skipped.push(Skipped { path: path.clone(), why: root_cause(&e) });
                continue;
            }
        };
        let hits = substitute::find(sub, &file.lines, None);
        // 置換の結果に改行を含むと `apply` が行を分けるため、変更前と変更後を行ごとに対にできない。
        // そのため、一致を元の行ごとにまとめ、行ごとに置換の結果を求める。
        let mut by_line: BTreeMap<usize, Vec<substitute::Hit>> = BTreeMap::new();
        for h in hits {
            by_line.entry(h.line).or_default().push(h);
        }
        for (no, group) in by_line {
            let Some(before) = file.lines.get(no) else { continue };
            let one = [before.clone()];
            let flat: Vec<substitute::Hit> =
                group.into_iter().map(|h| substitute::Hit { line: 0, ..h }).collect();
            let after = substitute::apply(&one, &flat).join("\n");
            if &after == before {
                continue;
            }
            changes.push(Change { path: path.clone(), line: no, before: before.clone(), after, picked: true });
        }
    }
    (changes, skipped)
}

/// What [`apply`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Report {
    pub files: usize,
    pub lines: usize,
    /// 確認の後にディスク上で内容が変わったため、置換が書き換えなかった行の数である。
    pub stale: usize,
    pub errors: Vec<String>,
}

/// チェックした変更を書き込む。各ファイルを読み直し、すべての行を利用者が承認した `before` と比べる。
/// 内容が変わった行が1つあっても、ファイルのほかの行は書き込む。ログのように追記されるファイルで全体を断ると、置換をやり直すことになるためである。
pub fn apply(changes: &[Change]) -> Report {
    let mut report = Report::default();
    let mut by_file: BTreeMap<&Path, Vec<&Change>> = BTreeMap::new();
    for c in changes.iter().filter(|c| c.picked) {
        by_file.entry(c.path.as_path()).or_default().push(c);
    }
    for (path, group) in by_file {
        let mut file = match read_text(path) {
            Ok(f) => f,
            Err(e) => {
                report.errors.push(format!("{}: {}", path.display(), root_cause(&e)));
                continue;
            }
        };
        let mut touched = 0usize;
        // 後ろの行から書き込む。改行を含む置換で行が増えても、まだ書いていない行の番号がずれないためである。
        let mut group = group;
        group.sort_by_key(|c| std::cmp::Reverse(c.line));
        for c in group {
            match file.lines.get(c.line) {
                Some(cur) if cur == &c.before => {}
                _ => {
                    report.stale += 1;
                    continue;
                }
            }
            let split: Vec<String> = c.after.split('\n').map(str::to_string).collect();
            file.lines.splice(c.line..=c.line, split);
            touched += 1;
        }
        if touched == 0 {
            continue;
        }
        match write_text(path, &file) {
            Ok(()) => {
                report.files += 1;
                report.lines += touched;
            }
            Err(e) => report.errors.push(format!("{}: {}", path.display(), root_cause(&e))),
        }
    }
    report
}

/// エラーの連なりの最も内側のメッセージを返す。報告は1行のため、処理の説明ではなく、直接の原因（権限の不足など）を表示する。
fn root_cause(e: &anyhow::Error) -> String {
    e.chain().last().map(|c| c.to_string()).unwrap_or_else(|| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("cian-grepedit-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        d
    }
    fn write(name: &str, bytes: &[u8]) -> PathBuf {
        let p = tmp().join(name);
        std::fs::write(&p, bytes).unwrap();
        p
    }

    /// 置換がファイルを、読んだときと同じ文字コード・BOM・改行・タブのまま書き戻すことを確かめる。
    #[test]
    fn a_file_survives_the_round_trip_it_arrived_in() {
        let cases: Vec<(&str, Vec<u8>)> = vec![
            ("crlf.txt", b"one\r\ntwo\r\n".to_vec()),
            ("tabs.mk", b"target:\n\tcommand one\n".to_vec()),
            ("no-final-nl.txt", b"one\ntwo".to_vec()),
            ("bom.txt", [&[0xEF, 0xBB, 0xBF][..], "one\ntwo\n".as_bytes()].concat()),
            ("sjis.txt", encoding_rs::SHIFT_JIS.encode("one\n日本語\n").0.into_owned()),
        ];
        for (name, bytes) in cases {
            let p = write(name, &bytes);
            let f = read_text(&p).unwrap();
            write_text(&p, &f).unwrap();
            assert_eq!(std::fs::read(&p).unwrap(), bytes, "{name} changed by a no-op save");
        }
    }

    #[test]
    fn plan_reads_only_and_reports_what_it_would_not_touch() {
        let a = write("plan-a.txt", b"ORA-600 here\nfine\nORA-600 again\n");
        let bin = write("plan-b.bin", b"\0\0\0");
        let sub = substitute::parse("s/ORA-600/ORA-7445/g").unwrap();
        let (changes, skipped) = plan(&[a.clone(), bin.clone()], &sub);

        assert_eq!(changes.len(), 2, "one per changed line, not per file");
        assert_eq!(changes[0].line, 0);
        assert_eq!(changes[0].after, "ORA-7445 here");
        assert!(changes.iter().all(|c| c.picked), "everything starts checked");
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].path, bin);
        assert_eq!(
            std::fs::read(&a).unwrap(),
            b"ORA-600 here\nfine\nORA-600 again\n",
            "planning must not write",
        );
    }

    #[test]
    fn only_the_picked_changes_are_written() {
        let p = write("picked.txt", b"a\na\na\n");
        let sub = substitute::parse("s/a/b/").unwrap();
        let (mut changes, _) = plan(std::slice::from_ref(&p), &sub);
        changes[1].picked = false;
        let r = apply(&changes);
        assert_eq!((r.files, r.lines, r.stale), (1, 2, 0));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "b\na\nb\n");
    }

    /// 確認の後に内容が変わった行は、古い確認の内容で上書きせずに残すことを確かめる。
    #[test]
    fn a_line_that_changed_since_the_preview_is_refused() {
        let p = write("stale.txt", b"keep\nORA-600\n");
        let sub = substitute::parse("s/ORA-600/fixed/").unwrap();
        let (changes, _) = plan(std::slice::from_ref(&p), &sub);
        assert_eq!(changes.len(), 1);
        // 置換の確認と書き込みの間に、ほかの人がファイルを編集した状態を作る。
        std::fs::write(&p, b"keep\nsomething else entirely\n").unwrap();
        let r = apply(&changes);
        assert_eq!((r.files, r.lines, r.stale), (0, 0, 1));
        assert_eq!(
            std::fs::read_to_string(&p).unwrap(),
            "keep\nsomething else entirely\n",
            "the other edit is not clobbered",
        );
    }

    /// 改行を含む置換で1行が複数行に分かれても、下の行は承認したとおりに書き換わることを確かめる。
    #[test]
    fn a_replacement_that_adds_lines_does_not_shift_the_others() {
        let p = write("split.txt", b"a;b\nx\na;b\n");
        let sub = substitute::parse(r"s/;/;\n/g").unwrap();
        let (changes, _) = plan(std::slice::from_ref(&p), &sub);
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].after, "a;\nb", "the preview shows the split");
        let r = apply(&changes);
        assert_eq!((r.files, r.lines, r.stale), (1, 2, 0));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "a;\nb\nx\na;\nb\n");
    }

    #[test]
    fn a_file_with_no_hits_is_left_completely_alone() {
        let p = write("untouched.txt", b"nothing to see\n");
        let sub = substitute::parse("s/zzz/yyy/").unwrap();
        let (changes, skipped) = plan(std::slice::from_ref(&p), &sub);
        assert!(changes.is_empty() && skipped.is_empty());
        assert_eq!(apply(&changes), Report::default());
    }
}
