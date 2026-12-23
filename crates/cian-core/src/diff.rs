//! 左右のペインのカーソル位置のファイルを比べ、左右に並べた行で返す。2つのペインで選んだファイルを、同じ位置で見比べられるようにするためである。
//! 比較は最長共通部分列で行い、先に共通の先頭と末尾を削る。行数の2乗の大きさの表は、違う中央の部分だけに作る。

use std::path::Path;

use anyhow::Result;

use crate::viewer::{view_file, ViewKind};

/// 1行の文字と、自分のファイルでの行番号を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// 行番号である。エディタの表示と同じく1から数える。
    pub no: usize,
    pub text: String,
}

/// 左右に並べた表示の1行を表す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// 両方にあり、同じ行である。
    Same { left: Line, right: Line },
    /// 置き換わった行である。両方にあるが違う。
    Changed { left: Line, right: Line },
    /// 左のファイルにだけある行である。
    Removed { left: Line },
    /// 右のファイルにだけある行である。
    Added { right: Line },
    /// 同じ行が続く部分を畳んだものである。
    Skipped { lines: usize },
}

impl Row {
    pub fn is_difference(&self) -> bool {
        !matches!(self, Row::Same { .. } | Row::Skipped { .. })
    }
}

/// ファイルの1行が、反対側のファイルと同じかどうかを表す。編集中のファイルの行に、比較の結果を印として表示するために使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// 反対側にも同じ行がある。
    Same,
    /// 反対側の同じ位置に行があり、中身が違う。
    Changed,
    /// 反対側の同じ位置に何も無い。
    Only,
}

/// 両側の各行に [`Mark`] を1つずつ返す。並べた表示と違い、揃えるための空行を入れない。
/// 編集する画面に、ファイルに無い空行を入れると、利用者が空行に入力した文字を書き戻す行が無いためである。
pub fn marks(a: &[String], b: &[String]) -> (Vec<Mark>, Vec<Mark>) {
    let d = diff_lines(a, b);
    let mut left = vec![Mark::Same; a.len()];
    let mut right = vec![Mark::Same; b.len()];
    let set = |v: &mut Vec<Mark>, no: usize, m: Mark| {
        // `Line::no` はエディタの表示と同じく1から数える。
        if let Some(slot) = no.checked_sub(1).and_then(|i| v.get_mut(i)) {
            *slot = m;
        }
    };
    for row in &d.rows {
        match row {
            Row::Same { .. } | Row::Skipped { .. } => {}
            Row::Changed { left: l, right: r } => {
                set(&mut left, l.no, Mark::Changed);
                set(&mut right, r.no, Mark::Changed);
            }
            Row::Removed { left: l } => set(&mut left, l.no, Mark::Only),
            Row::Added { right: r } => set(&mut right, r.no, Mark::Only),
        }
    }
    (left, right)
}

/// 2つのファイルを比べた結果を持つ。
#[derive(Debug, Clone)]
pub struct Diff {
    pub rows: Vec<Row>,
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
    /// どちらかのファイルがビューアの読む量の上限より長い場合に true である。読んだ部分だけを比べている。
    pub truncated: bool,
    /// どちらかのファイルがバイナリの場合に true である。比較はファイル全体が同じかどうかだけである。
    pub binary: bool,
    /// 読んだ範囲で、2つのファイルの中身が同じである。
    pub identical: bool,
    /// 違う中央の部分が大きすぎて、1行ずつ比べなかった場合に true である。中央の部分の全体を、置き換えとして報告する。
    pub too_large: bool,
}

/// 行数の2乗の大きさの表に作るセルの上限である。4M セルは `u32` で 16 MB になり、1回の比較で使うメモリの上限とする。
const MAX_CELLS: usize = 4_000_000;

/// 違いの前後に残す同じ行の数である。残りの同じ行は畳む。多くの diff ツールと同じく3行にする。
pub const CONTEXT: usize = 3;

/// 2つのファイルを1行ずつ比べる。
pub fn diff_files(left: &Path, right: &Path) -> Result<Diff> {
    diff_files_as(left, right, None)
}

/// [`diff_files`] と同じ比較を、指定した文字コードで両側を読み直してから行う。
/// 比較のビューアで、F3 のビューアと同じく文字コードを切り替えるために使う。
pub fn diff_files_with_encoding(
    left: &Path,
    right: &Path,
    enc: crate::viewer::TextEncoding,
) -> Result<Diff> {
    diff_files_as(left, right, Some(enc))
}

/// [`diff_files`] と [`diff_files_with_encoding`] の共通の処理である。`enc` があれば、両側を指定の文字コードで読み直す。
fn diff_files_as(
    left: &Path,
    right: &Path,
    enc: Option<crate::viewer::TextEncoding>,
) -> Result<Diff> {
    let mut a = view_file(left)?;
    let mut b = view_file(right)?;
    let truncated = a.truncated || b.truncated;

    // 16進の表示を1行ずつ比べると、1バイトずれただけで後のすべての行が違いになる。
    // バイナリは、違うかどうかだけを返す。
    if a.kind == ViewKind::Binary || b.kind == ViewKind::Binary {
        let identical = a.total_bytes == b.total_bytes && a.lines == b.lines;
        return Ok(Diff {
            rows: Vec::new(),
            added: 0,
            removed: 0,
            changed: 0,
            truncated,
            binary: true,
            identical,
            too_large: false,
        });
    }
    if let Some(enc) = enc {
        a.redecode(enc);
        b.redecode(enc);
    }

    let mut d = diff_lines(&a.lines, &b.lines);
    d.truncated = truncated;
    Ok(d)
}

/// 行の比較を、ファイルの読み込みから分けたものである。直接試験できるようにするためである。
pub fn diff_lines(a: &[String], b: &[String]) -> Diff {
    // 共通の先頭と末尾を削り、計算を軽くする。同じファイルの2つの版は、数行しか違わない場合が多く、
    // 時間のかかる比較を、違う中央の部分だけで済ませられる。
    let mut head = 0;
    while head < a.len() && head < b.len() && a[head] == b[head] {
        head += 1;
    }
    let mut tail = 0;
    while tail < a.len() - head && tail < b.len() - head && a[a.len() - 1 - tail] == b[b.len() - 1 - tail]
    {
        tail += 1;
    }

    let mid_a = &a[head..a.len() - tail];
    let mid_b = &b[head..b.len() - tail];

    let mut rows = Vec::with_capacity(a.len().max(b.len()));
    let mut tally = Tally::default();
    let mut too_large = false;

    for i in 0..head {
        rows.push(Row::Same {
            left: Line { no: i + 1, text: a[i].clone() },
            right: Line { no: i + 1, text: b[i].clone() },
        });
    }

    let pairs = if mid_a.is_empty() || mid_b.is_empty() {
        Vec::new()
    } else if mid_a.len().saturating_mul(mid_b.len()) > MAX_CELLS {
        // 比較をやめずに、中央の部分の全体を置き換えとして報告する。画面には、細かく比べていないことを表示する。
        too_large = true;
        Vec::new()
    } else {
        lcs(mid_a, mid_b)
    };

    // 両側の中央の部分を順に進み、一致する行と行の間を違いとして出力する。
    let mut ia = 0;
    let mut ib = 0;
    for &(ma, mb) in &pairs {
        let dels: Vec<usize> = (ia..ma).collect();
        let adds: Vec<usize> = (ib..mb).collect();
        emit_hunk(&mut rows, &mut tally, (mid_a, mid_b), head, &dels, &adds);
        rows.push(Row::Same {
            left: Line { no: head + ma + 1, text: mid_a[ma].clone() },
            right: Line { no: head + mb + 1, text: mid_b[mb].clone() },
        });
        ia = ma + 1;
        ib = mb + 1;
    }
    let dels: Vec<usize> = (ia..mid_a.len()).collect();
    let adds: Vec<usize> = (ib..mid_b.len()).collect();
    emit_hunk(&mut rows, &mut tally, (mid_a, mid_b), head, &dels, &adds);

    for t in 0..tail {
        let i = a.len() - tail + t;
        let j = b.len() - tail + t;
        rows.push(Row::Same {
            left: Line { no: i + 1, text: a[i].clone() },
            right: Line { no: j + 1, text: b[j].clone() },
        });
    }

    let Tally { added, removed, changed } = tally;
    Diff {
        identical: added == 0 && removed == 0 && changed == 0,
        rows,
        added,
        removed,
        changed,
        truncated: false,
        binary: false,
        too_large,
    }
}

/// 比較で数えた、追加・削除・変更の行数である。
#[derive(Default)]
struct Tally {
    added: usize,
    removed: usize,
    changed: usize,
}

/// 一致する行の間の差（`mid_a` の `dels` 行と `mid_b` の `adds` 行）を行に並べ、`tally` に数える。
/// 削除と追加が両方ある場合は1行ずつ組にし、変更として扱う。左右に並べた表示で、変更の前後を同じ行で見比べるためである。
fn emit_hunk(
    rows: &mut Vec<Row>,
    tally: &mut Tally,
    (mid_a, mid_b): (&[String], &[String]),
    head: usize,
    dels: &[usize],
    adds: &[usize],
) {
    let paired = dels.len().min(adds.len());
    for k in 0..paired {
        rows.push(Row::Changed {
            left: Line { no: head + dels[k] + 1, text: mid_a[dels[k]].clone() },
            right: Line { no: head + adds[k] + 1, text: mid_b[adds[k]].clone() },
        });
        tally.changed += 1;
    }
    for &k in &dels[paired..] {
        rows.push(Row::Removed { left: Line { no: head + k + 1, text: mid_a[k].clone() } });
        tally.removed += 1;
    }
    for &k in &adds[paired..] {
        rows.push(Row::Added { right: Line { no: head + k + 1, text: mid_b[k].clone() } });
        tally.added += 1;
    }
}

/// 最長共通部分列の位置を、`(a での位置, b での位置)` の一覧で返す。
fn lcs(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let n = a.len();
    let m = b.len();
    let w = m + 1;
    let mut t = vec![0u32; (n + 1) * w];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i * w + j] = if a[i] == b[j] {
                t[(i + 1) * w + j + 1] + 1
            } else {
                t[(i + 1) * w + j].max(t[i * w + j + 1])
            };
        }
    }
    let mut out = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if a[i] == b[j] {
            out.push((i, j));
            i += 1;
            j += 1;
        } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// 同じ行が長く続く部分を [`Row::Skipped`] に置き換える。
/// 置き換えないと、1か所だけ違う2000行のファイルで、違いを探すために2000行をスクロールすることになる。
pub fn fold(rows: &[Row], context: usize) -> Vec<Row> {
    let keep: Vec<bool> = (0..rows.len())
        .map(|i| {
            let lo = i.saturating_sub(context);
            let hi = (i + context).min(rows.len().saturating_sub(1));
            (lo..=hi).any(|k| rows[k].is_difference())
        })
        .collect();

    let mut out = Vec::with_capacity(rows.len());
    let mut run = 0usize;
    for (i, row) in rows.iter().enumerate() {
        if keep[i] {
            if run > 0 {
                out.push(Row::Skipped { lines: run });
                run = 0;
            }
            out.push(row.clone());
        } else {
            run += 1;
        }
    }
    if run > 0 {
        out.push(Row::Skipped { lines: run });
    }
    out
}

/// ポップアップの題名に使う、1行の要約を返す。
pub fn summary(d: &Diff) -> String {
    if d.binary {
        return if d.identical {
            "binary, identical".to_string()
        } else {
            "binary, differ".to_string()
        };
    }
    if d.identical {
        return "identical".to_string();
    }
    let mut parts = Vec::new();
    if d.changed > 0 {
        parts.push(format!("~{}", d.changed));
    }
    if d.added > 0 {
        parts.push(format!("+{}", d.added));
    }
    if d.removed > 0 {
        parts.push(format!("-{}", d.removed));
    }
    let mut s = parts.join(" ");
    if d.too_large {
        s.push_str("  (too large to align)");
    }
    if d.truncated {
        s.push_str("  (compared the first 4 MB)");
    }
    s
}

/// 変わった2行の、先頭と末尾で同じ部分の長さを文字数で返す（`(prefix, suffix)`）。2つの和は短い行の長さを超えない。
/// 行全体ではなく、WinMerge のように編集した部分だけを強調して表示するために使う。
pub fn common_affixes(a: &str, b: &str) -> (usize, usize) {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    let mut p = 0;
    while p < ac.len() && p < bc.len() && ac[p] == bc[p] {
        p += 1;
    }
    // 末尾の走査は共通の先頭の位置で止める。短い側で、先頭と末尾が同じ文字を数えないためである。
    let max_s = ac.len().min(bc.len()) - p;
    let mut s = 0;
    while s < max_s && ac[ac.len() - 1 - s] == bc[bc.len() - 1 - s] {
        s += 1;
    }
    (p, s)
}

// 比較の結果を、HTML（色と、変わった部分の強調つき）か Markdown の表に書き出す。
// どちらも WinMerge と同じく左右2列で並べる。Markdown は GitHub と cian のビューアで表として表示される。

pub(crate) fn html_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            _ => o.push(c),
        }
    }
    o
}

/// 変わった行を HTML にする。編集した中央の部分だけを `<mark>` で囲む。
fn changed_html(text: &str, prefix: usize, suffix: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let n = chars.len();
    let suffix = suffix.min(n.saturating_sub(prefix));
    let mid_end = n - suffix;
    if prefix >= mid_end {
        // 違う文字が片側に無い場合（反対側に挿入しただけの場合）は、`<mark>` を付けずに行の文字だけを返す。
        return html_escape(text);
    }
    let seg = |a: usize, b: usize| chars[a..b].iter().collect::<String>();
    format!(
        "{}<mark>{}</mark>{}",
        html_escape(&seg(0, prefix)),
        html_escape(&seg(prefix, mid_end)),
        html_escape(&seg(mid_end, n)),
    )
}

fn html_row(cls: &str, ln: Option<usize>, lt: &str, rn: Option<usize>, rt: &str) -> String {
    let cell = |no: Option<usize>, text: &str| -> String {
        match no {
            None => "<td class=\"num\"></td><td class=\"empty\"></td>".to_string(),
            Some(n) => format!(
                "<td class=\"num\">{}</td><td class=\"code\">{}</td>",
                n,
                if text.is_empty() { "&nbsp;" } else { text }
            ),
        }
    };
    format!("<tr class=\"{}\">{}{}</tr>\n", cls, cell(ln, lt), cell(rn, rt))
}

pub(crate) const REPORT_STYLE: &str = r#"<style>
  :root { color-scheme: light dark; }
  body { font: 13px/1.5 -apple-system, Segoe UI, Roboto, sans-serif; margin: 1.5rem; }
  h1 { font-size: 1.1rem; font-weight: 600; }
  h1 .arrow { color: #888; margin: 0 .4rem; }
  .summary { color: #666; margin: .2rem 0 1rem; }
  table { border-collapse: collapse; width: 100%; table-layout: fixed; }
  th { text-align: left; font-weight: 600; padding: .2rem .5rem;
       border-bottom: 2px solid #ccc; }
  td { padding: 0 .5rem; vertical-align: top; }
  td.code, td.empty { font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
       white-space: pre-wrap; word-break: break-word; }
  td.num { width: 3.5em; text-align: right; color: #999; user-select: none;
       font-family: ui-monospace, monospace; }
  td.empty { background: repeating-linear-gradient(45deg,
       transparent, transparent 6px, rgba(128,128,128,.08) 6px, rgba(128,128,128,.08) 12px); }
  tr.add td.code { background: #e6ffed; }
  tr.del td.code { background: #ffeef0; }
  tr.chg td.code { background: #fff8e5; }
  tr.chg mark { background: #ffd966; color: inherit; padding: 0 1px; border-radius: 2px; }
  @media (prefers-color-scheme: dark) {
    th { border-color: #444; }
    tr.add td.code { background: #123a1c; }
    tr.del td.code { background: #3a1417; }
    tr.chg td.code { background: #3a3313; }
    tr.chg mark { background: #7a5c12; color: #ffe9a8; }
  }
</style>
"#;

/// 2つのファイルの比較を、単体で開ける WinMerge の形の HTML に書き出す。
/// すべての行を畳まずに表示し、行の中の変わった部分を強調する。
pub fn to_html(diff: &Diff, left: &str, right: &str) -> String {
    let mut s = String::new();
    s.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    s.push_str(&format!("<title>diff: {} \u{2194} {}</title>\n", html_escape(left), html_escape(right)));
    s.push_str(REPORT_STYLE);
    s.push_str("</head>\n<body>\n");
    s.push_str(&format!(
        "<h1>{} <span class=\"arrow\">\u{2194}</span> {}</h1>\n",
        html_escape(left),
        html_escape(right)
    ));
    s.push_str(&format!("<p class=\"summary\">{}</p>\n", html_escape(&summary(diff))));
    if diff.binary {
        s.push_str(&format!(
            "<p>{}</p>\n</body>\n</html>\n",
            if diff.identical { "Binary files, identical." } else { "Binary files differ." }
        ));
        return s;
    }
    s.push_str("<table>\n<thead><tr><th class=\"num\">#</th><th>");
    s.push_str(&html_escape(left));
    s.push_str("</th><th class=\"num\">#</th><th>");
    s.push_str(&html_escape(right));
    s.push_str("</th></tr></thead>\n<tbody>\n");
    for r in &diff.rows {
        match r {
            Row::Same { left: l, right: rr } => {
                s.push_str(&html_row("same", Some(l.no), &html_escape(&l.text), Some(rr.no), &html_escape(&rr.text)));
            }
            Row::Changed { left: l, right: rr } => {
                let (p, sfx) = common_affixes(&l.text, &rr.text);
                s.push_str(&html_row(
                    "chg",
                    Some(l.no),
                    &changed_html(&l.text, p, sfx),
                    Some(rr.no),
                    &changed_html(&rr.text, p, sfx),
                ));
            }
            Row::Removed { left: l } => {
                s.push_str(&html_row("del", Some(l.no), &html_escape(&l.text), None, ""));
            }
            Row::Added { right: rr } => {
                s.push_str(&html_row("add", None, "", Some(rr.no), &html_escape(&rr.text)));
            }
            Row::Skipped { .. } => {}
        }
    }
    s.push_str("</tbody>\n</table>\n</body>\n</html>\n");
    s
}

/// Markdown の表の1つのセルの文字を返す。`|` をエスケープし、先頭の空白が残るようにコードで囲む。
/// 空のセルは空白1つにして、列が崩れないようにする。
pub(crate) fn md_code(text: &str) -> String {
    if text.is_empty() {
        return " ".to_string();
    }
    // `` ` `` があるとインラインのコードが途中で終わるため、形の似た別の文字に置き換える。
    let t = text.replace('|', "\\|").replace('`', "\u{02bc}");
    format!("`{}`", t)
}

/// 2つのファイルの比較を、左右に並べた Markdown の表に書き出す。GitHub と cian のビューアで表として表示される。
/// 先頭の列に `~`・`+`・`-`・空白を置き、変更・追加・削除・同じ行を示す。
pub fn to_markdown(diff: &Diff, left: &str, right: &str) -> String {
    let mut s = String::new();
    s.push_str(&format!("# diff: {} \u{2194} {}\n\n", left, right));
    s.push_str(&format!("`{}`\n\n", summary(diff)));
    if diff.binary {
        s.push_str(if diff.identical { "Binary files, identical.\n" } else { "Binary files differ.\n" });
        return s;
    }
    let h = |x: &str| x.replace('|', "\\|");
    s.push_str(&format!("|   | # | {} | # | {} |\n", h(left), h(right)));
    s.push_str("|:-:|--:|---|--:|---|\n");
    let num = |n: usize| n.to_string();
    for r in &diff.rows {
        let (st, ln, lt, rn, rt) = match r {
            Row::Same { left: l, right: rr } => (" ", num(l.no), md_code(&l.text), num(rr.no), md_code(&rr.text)),
            Row::Changed { left: l, right: rr } => ("~", num(l.no), md_code(&l.text), num(rr.no), md_code(&rr.text)),
            Row::Removed { left: l } => ("-", num(l.no), md_code(&l.text), String::new(), " ".to_string()),
            Row::Added { right: rr } => ("+", String::new(), " ".to_string(), num(rr.no), md_code(&rr.text)),
            Row::Skipped { .. } => continue,
        };
        s.push_str(&format!("| {} | {} | {} | {} | {} |\n", st, ln, lt, rn, rt));
    }
    s
}

#[cfg(test)]
mod tests {
    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    /// 両側の各行に印を1つずつ付け、揃えるための行を入れないことを確かめる。
    #[test]
    fn marks_land_on_the_lines_they_describe() {
        let a = v(&["same", "old", "gone", "tail"]);
        let b = v(&["same", "new", "tail", "extra"]);
        let (l, r) = marks(&a, &b);
        assert_eq!(l.len(), a.len(), "one per line of the left, and no more");
        assert_eq!(r.len(), b.len(), "likewise the right");
        assert_eq!(l[0], Mark::Same);
        assert_eq!(l[1], Mark::Changed, "old → new");
        assert_eq!(r[1], Mark::Changed);
        assert_eq!(l[2], Mark::Only, "`gone` is not on the right");
        assert_eq!(l[3], Mark::Same, "`tail` survives the gap");
        assert_eq!(r[3], Mark::Only, "`extra` is not on the left");

        // 同じファイルはすべて Same で、片方が空ならもう片方の各行は Only である。
        let (l, r) = marks(&a, &a);
        assert!(l.iter().chain(r.iter()).all(|m| *m == Mark::Same));
        let (l, r) = marks(&a, &[]);
        assert!(l.iter().all(|m| *m == Mark::Only));
        assert!(r.is_empty());
    }

    use super::*;

    fn lines(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    /// 行の一覧を短い文字列に変える。期待する値を、画面に近い形で書けるようにするためである。
    fn render(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Same { left, .. } => format!("  {}", left.text),
                Row::Changed { left, right } => format!("~ {} | {}", left.text, right.text),
                Row::Removed { left } => format!("- {}", left.text),
                Row::Added { right } => format!("+ {}", right.text),
                Row::Skipped { lines } => format!("... {} lines", lines),
            })
            .collect()
    }

    #[test]
    fn common_affixes_isolates_the_edited_middle() {
        // 先頭の `let x = ` と末尾の `;` が共通で、間の値だけが違う。
        assert_eq!(common_affixes("let x = 1;", "let x = 42;"), (8, 1));
        // 先頭と末尾の共通部分が、同じ文字を重ねて数えないことを確かめる。
        assert_eq!(common_affixes("ab", "aXb"), (1, 1));
        // 片方がもう片方の先頭の部分の場合は、短い側の全体が共通である。
        assert_eq!(common_affixes("foo", "foobar"), (3, 0));
        // 共通の部分が無い場合は、行全体が編集である。
        assert_eq!(common_affixes("abc", "xyz"), (0, 0));
        // 文字単位で数えるため、マルチバイトの文字も文字の境目で分かれる。
        assert_eq!(common_affixes("あいう", "あXう"), (1, 1));
    }

    #[test]
    fn html_export_is_side_by_side_marks_the_edit_and_escapes() {
        let d = diff_lines(&["let x = 1;".to_string()], &["let x = 2;".to_string()]);
        let html = to_html(&d, "a.rs", "b.rs");
        assert!(html.contains("<table"), "has a table");
        // 行全体ではなく、編集した文字だけを囲む。
        assert!(html.contains("<mark>1</mark>"), "left edit marked: {}", html);
        assert!(html.contains("<mark>2</mark>"), "right edit marked");
        assert!(html.contains("let x = "), "the common prefix stays plain");

        let d2 = diff_lines(&["a<b".to_string()], &["a>b".to_string()]);
        let html2 = to_html(&d2, "l", "r");
        assert!(html2.contains("&lt;") && html2.contains("&gt;"), "angle brackets escaped");
        assert!(!html2.contains("a<b"), "raw content is not emitted");
    }

    #[test]
    fn markdown_export_is_a_side_by_side_table() {
        let d = diff_lines(
            &["same".to_string(), "gone".to_string()],
            &["same".to_string(), "new".to_string(), "extra".to_string()],
        );
        let md = to_markdown(&d, "a", "b");
        assert!(md.starts_with("# diff: a \u{2194} b"), "titled: {}", md);
        assert!(md.contains("| # | a | # | b |"), "two numbered columns");
        // 印・行番号・中身の組み合わせを、行ごとに比べる。
        let rows: Vec<&str> = md.lines().skip_while(|l| !l.starts_with("|:-:")).skip(1).collect();
        assert_eq!(
            rows,
            [
                "|   | 1 | `same` | 1 | `same` |",
                "| ~ | 2 | `gone` | 2 | `new` |",
                "| + |  |   | 3 | `extra` |",
            ]
        );
        // 中身の `|` は、表が崩れないようにエスケープする。
        let dp = diff_lines(&["a|b".to_string()], &["a|c".to_string()]);
        let mdp = to_markdown(&dp, "l", "r");
        assert!(mdp.contains("a\\|b"), "pipe escaped: {}", mdp);
    }

    #[test]
    fn identical_files_produce_no_differences() {
        let a = lines(&["one", "two", "three"]);
        let d = diff_lines(&a, &a);
        assert!(d.identical);
        assert_eq!(d.added + d.removed + d.changed, 0);
        assert_eq!(d.rows.len(), 3, "every line still shown, just as context");
        assert!(d.rows.iter().all(|r| matches!(r, Row::Same { .. })));
    }

    #[test]
    fn a_replaced_line_shows_both_sides_on_one_row() {
        let a = lines(&["one", "two", "three"]);
        let b = lines(&["one", "TWO", "three"]);
        let d = diff_lines(&a, &b);
        assert_eq!(render(&d.rows), vec!["  one", "~ two | TWO", "  three"]);
        assert_eq!((d.changed, d.added, d.removed), (1, 0, 0));
        assert!(!d.identical);
    }

    #[test]
    fn an_inserted_line_is_added_on_the_right_only() {
        let a = lines(&["one", "three"]);
        let b = lines(&["one", "two", "three"]);
        let d = diff_lines(&a, &b);
        assert_eq!(render(&d.rows), vec!["  one", "+ two", "  three"]);
        assert_eq!((d.changed, d.added, d.removed), (0, 1, 0));
    }

    #[test]
    fn a_deleted_line_is_removed_on_the_left_only() {
        let a = lines(&["one", "two", "three"]);
        let b = lines(&["one", "three"]);
        let d = diff_lines(&a, &b);
        assert_eq!(render(&d.rows), vec!["  one", "- two", "  three"]);
        assert_eq!((d.changed, d.added, d.removed), (0, 0, 1));
    }

    /// 行番号が各ファイル自身の番号であることを確かめる。利用者が、表示された番号をエディタに入力して、該当の行へ移動できるようにするためである。
    #[test]
    fn line_numbers_follow_each_file_separately() {
        let a = lines(&["a", "b", "c", "d"]);
        let b = lines(&["a", "c", "d"]);
        let d = diff_lines(&a, &b);
        let nums: Vec<(Option<usize>, Option<usize>)> = d
            .rows
            .iter()
            .map(|r| match r {
                Row::Same { left, right } => (Some(left.no), Some(right.no)),
                Row::Changed { left, right } => (Some(left.no), Some(right.no)),
                Row::Removed { left } => (Some(left.no), None),
                Row::Added { right } => (None, Some(right.no)),
                Row::Skipped { .. } => (None, None),
            })
            .collect();
        assert_eq!(
            nums,
            vec![(Some(1), Some(1)), (Some(2), None), (Some(3), Some(2)), (Some(4), Some(3))],
            "after the deletion the right side stays one behind"
        );
    }

    #[test]
    fn a_block_swapped_for_a_different_block_pairs_up_then_spills() {
        let a = lines(&["k", "x1", "x2", "x3", "z"]);
        let b = lines(&["k", "y1", "z"]);
        let d = diff_lines(&a, &b);
        assert_eq!(
            render(&d.rows),
            vec!["  k", "~ x1 | y1", "- x2", "- x3", "  z"],
            "one pairing, the surplus deletions after it"
        );
        assert_eq!((d.changed, d.added, d.removed), (1, 0, 2));
    }

    #[test]
    fn an_empty_file_against_a_full_one_is_all_additions() {
        let d = diff_lines(&[], &lines(&["a", "b"]));
        assert_eq!(render(&d.rows), vec!["+ a", "+ b"]);
        assert_eq!(d.added, 2);

        let d = diff_lines(&lines(&["a", "b"]), &[]);
        assert_eq!(d.removed, 2);
    }

    #[test]
    fn two_empty_files_are_identical() {
        let d = diff_lines(&[], &[]);
        assert!(d.identical);
        assert!(d.rows.is_empty());
    }

    /// まったく違うファイルを、たまたま同じ1行で揃えて意味の無い組にしないことを確かめる。
    #[test]
    fn nothing_in_common_is_a_clean_replacement() {
        let a = lines(&["aaa", "bbb"]);
        let b = lines(&["xxx", "yyy"]);
        let d = diff_lines(&a, &b);
        assert_eq!(render(&d.rows), vec!["~ aaa | xxx", "~ bbb | yyy"]);
        assert_eq!(d.changed, 2);
    }

    /// 共通の先頭と末尾を削っても、行が消えたり重なったりせず、両方のファイルの各行がちょうど1回ずつ出ることを確かめる。
    #[test]
    fn every_line_of_both_files_appears_exactly_once() {
        let a = lines(&["h1", "h2", "a", "b", "c", "t1", "t2"]);
        let b = lines(&["h1", "h2", "a", "B", "c", "d", "t1", "t2"]);
        let d = diff_lines(&a, &b);

        let mut left = Vec::new();
        let mut right = Vec::new();
        for r in &d.rows {
            match r {
                Row::Same { left: l, right: rr } | Row::Changed { left: l, right: rr } => {
                    left.push(l.text.clone());
                    right.push(rr.text.clone());
                }
                Row::Removed { left: l } => left.push(l.text.clone()),
                Row::Added { right: rr } => right.push(rr.text.clone()),
                Row::Skipped { .. } => {}
            }
        }
        assert_eq!(left, a);
        assert_eq!(right, b);
    }

    /// 削った末尾より後ろでも、行番号が正しいことを確かめる。削った長さを足し忘れると、行番号がずれるためである。
    #[test]
    fn suffix_line_numbers_are_not_shifted_by_the_trim() {
        let a = lines(&["a", "x", "t1", "t2"]);
        let b = lines(&["a", "t1", "t2"]);
        let d = diff_lines(&a, &b);
        let last = d.rows.last().unwrap();
        match last {
            Row::Same { left, right } => {
                assert_eq!((left.no, right.no), (4, 3), "each file's own numbering");
                assert_eq!(left.text, "t2");
            }
            other => panic!("expected the shared tail last, got {:?}", other),
        }
    }

    #[test]
    fn folding_hides_long_agreeing_runs_but_keeps_context() {
        let mut a: Vec<String> = (0..20).map(|i| format!("line {}", i)).collect();
        let b = a.clone();
        a[10] = "changed".to_string();
        let d = diff_lines(&a, &b);
        let folded = fold(&d.rows, CONTEXT);

        assert_eq!(
            render(&folded),
            vec![
                "... 7 lines",
                "  line 7",
                "  line 8",
                "  line 9",
                "~ changed | line 10",
                "  line 11",
                "  line 12",
                "  line 13",
                "... 6 lines",
            ]
        );
    }

    #[test]
    fn folding_an_identical_pair_leaves_one_marker() {
        let a = lines(&["a", "b", "c"]);
        let d = diff_lines(&a, &a);
        assert_eq!(fold(&d.rows, CONTEXT), vec![Row::Skipped { lines: 3 }]);
    }

    #[test]
    fn folding_a_small_file_hides_nothing() {
        let a = lines(&["a", "b"]);
        let b = lines(&["a", "B"]);
        let d = diff_lines(&a, &b);
        assert_eq!(fold(&d.rows, CONTEXT), d.rows, "nothing is far enough away to fold");
    }

    #[test]
    fn summaries_say_what_happened() {
        let d = diff_lines(&lines(&["a"]), &lines(&["a"]));
        assert_eq!(summary(&d), "identical");

        let d = diff_lines(&lines(&["a", "b"]), &lines(&["A", "b", "c"]));
        assert_eq!(summary(&d), "~1 +1");
    }

    #[test]
    fn a_middle_too_big_to_align_still_reports_the_files_differ() {
        // MAX_CELLS を超える場合は表を作らないが、違うことと変更の行数は正しく報告することを確かめる。
        let a: Vec<String> = (0..2100).map(|i| format!("a{}", i)).collect();
        let b: Vec<String> = (0..2100).map(|i| format!("b{}", i)).collect();
        let d = diff_lines(&a, &b);
        assert!(d.too_large);
        assert!(!d.identical);
        assert_eq!(d.changed, 2100, "reported as a wholesale replacement");
        assert!(summary(&d).contains("too large"));
    }

    /// 大きさの上限と比べる前に共通の先頭と末尾を削ることを確かめる。
    /// 1行だけ違う大きな2つのファイルを、大きすぎるとせずに揃えて表示する。
    #[test]
    fn big_files_with_a_small_difference_are_still_aligned() {
        let mut a: Vec<String> = (0..50_000).map(|i| format!("line {}", i)).collect();
        let b = a.clone();
        a[25_000] = "changed".to_string();
        let d = diff_lines(&a, &b);
        assert!(!d.too_large);
        assert_eq!((d.changed, d.added, d.removed), (1, 0, 0));
    }
}

#[cfg(test)]
mod file_tests {
    use super::*;
    use std::fs;

    #[test]
    fn two_text_files_are_compared() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.txt");
        let b = d.path().join("b.txt");
        fs::write(&a, "one\ntwo\nthree\n").unwrap();
        fs::write(&b, "one\nTWO\nthree\n").unwrap();
        let r = diff_files(&a, &b).unwrap();
        assert_eq!(r.changed, 1);
        assert!(!r.binary);
    }

    /// バイナリは「違う」とだけ返すことを確かめる。16進の表示を1行ずつ比べると、1バイトの挿入で後の行がすべて違いになるためである。
    #[test]
    fn a_binary_file_is_reported_as_binary_rather_than_hex_diffed() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.bin");
        let b = d.path().join("b.bin");
        fs::write(&a, b"\x00\x01\x02").unwrap();
        fs::write(&b, b"\x00\x01\x03").unwrap();
        let r = diff_files(&a, &b).unwrap();
        assert!(r.binary);
        assert!(!r.identical);
        assert!(r.rows.is_empty());
        assert_eq!(summary(&r), "binary, differ");

        let r = diff_files(&a, &a).unwrap();
        assert!(r.binary && r.identical);
    }

    #[test]
    fn comparing_a_directory_fails_rather_than_panicking() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        fs::write(&f, "x").unwrap();
        assert!(diff_files(&f, d.path()).is_err());
        assert!(diff_files(d.path(), &f).is_err());
    }

    #[test]
    fn a_missing_file_fails_rather_than_panicking() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        fs::write(&f, "x").unwrap();
        assert!(diff_files(&f, &d.path().join("nope")).is_err());
    }
}
