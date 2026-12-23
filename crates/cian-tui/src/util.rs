//! 端末版の全体で使う補助の関数を置く。文字列の折り返しと桁揃え、F3 ビューアのカーソルと選択範囲の計算である。
//! どの関数も `App` の状態に触れない。

use unicode_width::UnicodeWidthStr;
use ratatui::layout::{Position, Rect};

/// エラーの文と原因を、1行ずつに分けて返す。`Display` は最も外側の文だけを出し、権限不足などの原因が落ちる。
/// `{e:#}` で1行にまとめると、長いパスが原因の文をダイアログの表示範囲の外へ押し出す。
pub(crate) fn why(e: &anyhow::Error) -> Vec<String> {
    let mut out: Vec<String> = e.chain().map(|c| c.to_string()).collect();
    out.dedup();
    if out.is_empty() {
        out.push(e.to_string());
    }
    out
}

/// ポインタが矩形の中にあるかを返す。大きさが 0 の矩形は点を含まないため、配置前の部品には当たらない。
pub(crate) fn hit_rect(r: Rect, col: u16, row: u16) -> bool {
    r.contains(Position::new(col, row))
}

/// `s` を表示幅 `width` 桁以内に、文字の境目で分ける。ハイフンは入れない。
/// 空の文字列も1行分の場所を取るように、空の要素を1つ返す。
pub(crate) fn wrap_str(s: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    if s.is_empty() {
        return vec![String::new()];
    }
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut w = 0usize;
    for ch in s.chars() {
        let cw = UnicodeWidthStr::width(ch.to_string().as_str()).max(1);
        if w + cw > width && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
            w = 0;
        }
        cur.push(ch);
        w += cw;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// 日本語入力がオンのときに `c` の代わりに届く記号を、ASCII のキーに直す。`：` はコロンのキーとして扱う。
/// コマンドのキーにだけ使う。ファイル名には全角のコロンを使えるため、入力欄の文字は変換しない。
pub(crate) fn fold_ime_key(c: char) -> Option<char> {
    // 全角の記号は、同じ形の ASCII より 0xFEE0 だけ大きい位置に並ぶ。
    if ('！'..='～').contains(&c) {
        return char::from_u32(c as u32 - 0xFEE0);
    }
    Some(match c {
        '　' => ' ',
        '。' => '.',
        '、' => ',',
        // かな配列の記号である。コマンドの入力では別の意味を持たないため、押したキーとして読んでよい。
        '・' => '/',
        '「' => '[',
        '」' => ']',
        'ー' => '-',
        _ => return None,
    })
}

/// 1語を同じ規則で ASCII に直す。`:` のコマンド名にだけ使い、引数は入力された字のまま残す。
pub(crate) fn fold_ime_word(s: &str) -> String {
    s.chars().map(|c| fold_ime_key(c).unwrap_or(c)).collect()
}

/// `line` の `col` にある単語を返す。`*` と `#` の検索に使い、文字・数字・下線の連なりを単語とする。
/// カーソルより後ろに単語が無い場合は `None` を返す。
pub(crate) fn word_under_cursor(line: &str, col: usize) -> Option<String> {
    let chars: Vec<char> = line.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    if chars.is_empty() {
        return None;
    }
    // 単語でない文字の上では、vi と同じく行の中の次の単語を探す。
    let mut i = col.min(chars.len() - 1);
    while i < chars.len() && !is_word(chars[i]) {
        i += 1;
    }
    if i >= chars.len() {
        return None;
    }
    let mut s = i;
    while s > 0 && is_word(chars[s - 1]) {
        s -= 1;
    }
    let mut e = i;
    while e + 1 < chars.len() && is_word(chars[e + 1]) {
        e += 1;
    }
    Some(chars[s..=e].iter().collect())
}

/// ビューアの `l` 行目の文字数を返す。範囲の外は 0 を返す。
pub(crate) fn vlen(view: &cian_core::viewer::View, l: usize) -> usize {
    view.lines.get(l).map(|s| s.chars().count()).unwrap_or(0)
}

/// 単語の移動で、2つの文字を同じ種類とみなすかを返す。word は記号で切れ、WORD（`big`）は空白まで続く。
/// `w` と `W` の動きがずれないように、下の移動の関数は `big` を受け取り、1つの関数で両方を扱う。
pub(crate) fn same_class(a: char, b: char, big: bool) -> bool {
    if big {
        a.is_whitespace() == b.is_whitespace()
    } else {
        a.is_whitespace() == b.is_whitespace()
            && (a.is_whitespace() || is_word_char(a) == is_word_char(b))
    }
}

pub(crate) fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

pub(crate) fn viewer_word_forward_big(
    lines: &[String],
    line: usize,
    col: usize,
    last: usize,
    big: bool,
) -> (usize, usize) {
    let chars: Vec<char> = lines.get(line).map(|s| s.chars().collect()).unwrap_or_default();
    let mut i = col;
    // カーソルのある連なりを抜ける。word では単語の字か記号の連なり、WORD では空白までの連なりである。
    if let Some(&here) = chars.get(i) {
        while i < chars.len() && !chars[i].is_whitespace() && same_class(chars[i], here, big) {
            i += 1;
        }
    }
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    if i < chars.len() {
        return (line, i);
    }
    let mut l = line + 1;
    while l <= last {
        let c: Vec<char> = lines[l].chars().collect();
        let first = c.iter().position(|ch| !ch.is_whitespace()).unwrap_or(0);
        if !c.is_empty() {
            return (l, first);
        }
        l += 1;
    }
    (line, chars.len())
}

/// `b` / `B`：カーソルのある単語の先頭へ移る。先頭にいる場合は1つ前の単語の先頭へ移る。
pub(crate) fn viewer_word_back_big(
    lines: &[String],
    line: usize,
    col: usize,
    big: bool,
) -> (usize, usize) {
    let chars: Vec<char> = lines.get(line).map(|s| s.chars().collect()).unwrap_or_default();
    let mut i = col;
    if i == 0 {
        if line == 0 {
            return (0, 0);
        }
        let prev = line - 1;
        let c: Vec<char> = lines[prev].chars().collect();
        let mut j = c.len();
        while j > 0 && c[j - 1].is_whitespace() {
            j -= 1;
        }
        if let Some(&here) = c.get(j.saturating_sub(1)) {
            while j > 0 && !c[j - 1].is_whitespace() && same_class(c[j - 1], here, big) {
                j -= 1;
            }
        }
        return (prev, j);
    }
    i -= 1;
    while i > 0 && chars[i].is_whitespace() {
        i -= 1;
    }
    if let Some(&here) = chars.get(i) {
        while i > 0 && !chars[i - 1].is_whitespace() && same_class(chars[i - 1], here, big) {
            i -= 1;
        }
    }
    (line, i)
}

/// `e` / `E`：カーソルのある単語の末尾へ移る。末尾にいる場合は次の単語の末尾へ移る。
pub(crate) fn viewer_word_end_big(
    lines: &[String],
    line: usize,
    col: usize,
    big: bool,
) -> (usize, usize) {
    let chars: Vec<char> = lines.get(line).map(|s| s.chars().collect()).unwrap_or_default();
    let mut i = col + 1;
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    if let Some(&here) = chars.get(i) {
        while i + 1 < chars.len() && !chars[i + 1].is_whitespace() && same_class(chars[i + 1], here, big) {
            i += 1;
        }
    }
    (line, i.min(chars.len().saturating_sub(1)))
}

/// `%`：カーソルの位置か後ろにある括弧から、対になる括弧の位置を返す。行をまたぎ、入れ子も数える。
/// 行に括弧が無い場合と、対が見つからない場合は `None` を返す。
pub(crate) fn viewer_match_bracket(
    view: &cian_core::viewer::View,
    line: usize,
    col: usize,
) -> Option<(usize, usize)> {
    const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
    let opener = |c: char| PAIRS.iter().find(|(o, _)| *o == c).map(|(_, cl)| *cl);
    let closer = |c: char| PAIRS.iter().find(|(_, cl)| *cl == c).map(|(o, _)| *o);

    let chars: Vec<char> = view.lines.get(line)?.chars().collect();
    // 移動の起点にする括弧を探す。カーソルの位置に無ければ、行の中の次の括弧を使う。
    let mut start = col;
    while start < chars.len() && opener(chars[start]).is_none() && closer(chars[start]).is_none() {
        start += 1;
    }
    let br = *chars.get(start)?;

    if let Some(want_close) = opener(br) {
        // 対になる閉じ括弧を、後ろへ向かって探す。
        let mut depth = 0i32;
        let mut l = line;
        let mut c = start;
        loop {
            let cs: Vec<char> = view.lines.get(l).map(|s| s.chars().collect()).unwrap_or_default();
            while c < cs.len() {
                if cs[c] == br {
                    depth += 1;
                } else if cs[c] == want_close {
                    depth -= 1;
                    if depth == 0 {
                        return Some((l, c));
                    }
                }
                c += 1;
            }
            l += 1;
            c = 0;
            if l >= view.lines.len() {
                return None;
            }
        }
    } else if let Some(want_open) = closer(br) {
        // 対になる開き括弧を、前へ向かって探す。
        let mut depth = 0i32;
        let mut l = line as isize;
        let mut c = start as isize;
        loop {
            let cs: Vec<char> = view.lines.get(l as usize).map(|s| s.chars().collect()).unwrap_or_default();
            while c >= 0 {
                let ch = cs[c as usize];
                if ch == br {
                    depth += 1;
                } else if ch == want_open {
                    depth -= 1;
                    if depth == 0 {
                        return Some((l as usize, c as usize));
                    }
                }
                c -= 1;
            }
            l -= 1;
            if l < 0 {
                return None;
            }
            c = view.lines.get(l as usize).map(|s| s.chars().count() as isize - 1).unwrap_or(-1);
        }
    } else {
        None
    }
}

/// `{` / `}`：前または次の空行（段落の境目）の行番号を返す。
pub(crate) fn viewer_paragraph(view: &cian_core::viewer::View, line: usize, forward: bool) -> usize {
    let blank = |l: usize| view.lines.get(l).map(|s| s.trim().is_empty()).unwrap_or(true);
    let last = view.lines.len().saturating_sub(1);
    if forward {
        let mut l = line + 1;
        while l < last && !blank(l) {
            l += 1;
        }
        l.min(last)
    } else {
        if line == 0 {
            return 0;
        }
        let mut l = line - 1;
        while l > 0 && !blank(l) {
            l -= 1;
        }
        l
    }
}

/// `from` から見て次または前の `query` の一致を探し、一致の先頭の `(行, 桁)` を返す。
/// ファイルの端まで来たら反対の端から続ける。
pub(crate) fn viewer_find(
    view: &cian_core::viewer::View,
    from: (usize, usize),
    query: &str,
    forward: bool,
) -> Option<(usize, usize)> {
    if query.is_empty() || view.lines.is_empty() {
        return None;
    }
    // 書き方は `:find` / `:grep` と同じである。`/re/` は正規表現、ほかは大文字と小文字を区別しない部分一致になる。
    // 読めない式は入力の時点でエラーにするため、読めなかった場合は一致なしとして扱う。
    let matcher = cian_core::search::Matcher::parse(query).ok()?;
    let n = view.lines.len();

    if forward {
        // カーソルの行の後ろ、続く行、先頭へ戻った行の順に探す。
        for step in 0..=n {
            let l = (from.0 + step) % n;
            let first = if step == 0 { from.1 + 1 } else { 0 };
            if let Some((s, _)) =
                matcher.find_ranges(&view.lines[l]).into_iter().find(|(s, _)| *s >= first)
            {
                return Some((l, s));
            }
        }
    } else {
        for step in 0..=n {
            let l = (from.0 + n - (step % n)) % n;
            // カーソルの行では、カーソルより前にある一致だけを使う。
            let limit = if step == 0 { from.1 } else { usize::MAX };
            if let Some((s, _)) = matcher
                .find_ranges(&view.lines[l])
                .into_iter()
                .rev()
                .find(|(s, _)| *s < limit)
            {
                return Some((l, s));
            }
        }
    }
    None
}

/// 2つの `(行, 桁)` を、前にある方が先になるように並べる。
pub(crate) fn order_pos(a: (usize, usize), b: (usize, usize)) -> ((usize, usize), (usize, usize)) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

/// メモ帳式の選択の終わりを1文字戻し、終わりの文字を含む vi 式の位置にする。行頭では前の行の末尾に戻す。
/// 選択が空の場合は `None` を返す。vi 式は1文字以上を選ぶため、空の選択を表せない。
pub(crate) fn back_one_char(
    lines: &[String],
    s: (usize, usize),
    e: (usize, usize),
) -> Option<(usize, usize)> {
    if e <= s {
        return None;
    }
    match e {
        (l, 0) if l > 0 => Some((l - 1, lines.get(l - 1).map(|x| x.chars().count()).unwrap_or(0))),
        (l, c) if c > 0 => Some((l, c - 1)),
        _ => None,
    }
}

/// 並べ替え済みの2つの位置の間の文字列を返す。vim の `v` のヤンクと同じく、終わりの文字を含む。
pub(crate) fn viewer_charwise(lines: &[String], s: (usize, usize), e: (usize, usize)) -> String {
    let take = |l: usize, from: usize, to_incl: Option<usize>| -> String {
        let chars: Vec<char> = lines.get(l).map(|x| x.chars().collect()).unwrap_or_default();
        let end = match to_incl {
            Some(c) => (c + 1).min(chars.len()),
            None => chars.len(),
        };
        let start = from.min(end);
        chars[start..end].iter().collect()
    };
    if s.0 == e.0 {
        return take(s.0, s.1, Some(e.1));
    }
    let mut out = vec![take(s.0, s.1, None)];
    for l in (s.0 + 1)..e.0 {
        out.push(lines.get(l).cloned().unwrap_or_default());
    }
    out.push(take(e.0, 0, Some(e.1)));
    out.join("\n")
}

/// 表示幅 `max` 桁に縮める。切った場合は末尾を `…` にする。
/// 日本語は1文字が2桁のため、文字数で切ると後ろの列がずれて右端から出る。
pub(crate) fn truncate(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    if max == 0 {
        return String::new();
    }
    // 1桁は `…` のために空ける。
    let (mut out, mut used) = (String::new(), 0usize);
    for c in s.chars() {
        let cw = width(c.to_string().as_str());
        if used + cw > max - 1 {
            break;
        }
        used += cw;
        out.push(c);
    }
    out.push('…');
    out
}

/// 表示幅 `w` 桁に切り、足りない分を空白で埋めて `w` 桁に揃える。
/// 切る処理と埋める処理の片方だけが文字数で数えると列がずれるため、両方を1つの関数で行う。
pub(crate) fn fit(s: &str, w: usize) -> String {
    pad_to(&truncate(s, w), w)
}

/// ファイルの1行を、ビューア以外の場所（プレビュー・検索結果・差分の行）に描ける形へ直す。
/// タブを端末へそのまま送るとカーソルが飛び、飛ばした桁に前の表示の文字が残る。
pub(crate) fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\t' => {
                let at = width(&out);
                let stop = cian_core::viewer::tab_width();
                out.push_str(&" ".repeat(stop - (at % stop)));
            }
            // ほかの制御文字はカーソルや色を動かすため、文字があることを示す `·` に置き換える。
            c if c.is_control() => out.push('·'),
            c => out.push(c),
        }
    }
    out
}

pub(crate) fn width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

/// 表示幅で折り返す。行の後ろ半分に空白があれば最後の空白で切り、英単語の途中で切らない。
/// 空白が無い日本語は、[`wrap_str`] と同じくどの文字の間でも切る。
pub(crate) fn wrap_words(s: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    if s.is_empty() {
        return vec![String::new()];
    }
    let mut out: Vec<String> = Vec::new();
    let mut row = String::new();
    let mut w = 0usize;
    // `row` の中の最後の空白の位置と、空白の手前までの表示幅を持つ。
    let mut space: Option<(usize, usize)> = None;
    for ch in s.chars() {
        let cw = UnicodeWidthStr::width(ch.to_string().as_str()).max(1);
        if w + cw > width && !row.is_empty() {
            match space {
                Some((at, upto)) if upto * 2 >= width => {
                    // 空白は切った行の末尾に残す。行をつなげたときに、マニュアルの項目が元の文に戻るためである。
                    let tail = row[at + 1..].to_string();
                    row.truncate(at + 1);
                    out.push(std::mem::take(&mut row));
                    w = UnicodeWidthStr::width(tail.as_str());
                    row = tail;
                }
                _ => {
                    out.push(std::mem::take(&mut row));
                    w = 0;
                }
            }
            space = None;
        }
        if ch == ' ' {
            space = Some((row.len(), w));
        }
        row.push(ch);
        w += cw;
    }
    if !row.is_empty() {
        out.push(row);
    }
    out
}

/// キーと説明の2列の行を折り返し、続きの行を説明の列に揃える。1つの項目として読めるようにするためである。
/// 2つ以上の空白の区切りが無い行（見出しや段落）は、続きの行を左端から始める。
pub(crate) fn wrap_hanging(line: &str, width: usize) -> Vec<String> {
    if width == 0 || UnicodeWidthStr::width(line) <= width {
        return vec![line.to_string()];
    }
    let split = column_gap(line).filter(|&(_, col)| col * 2 < width);
    let (at, hang) = split.unwrap_or((0, 0));
    let (head, rest) = line.split_at(at);
    let mut rows = wrap_words(rest, width - hang).into_iter();
    let first = rows.next().unwrap_or_default();
    let mut out = vec![format!("{head}{first}")];
    let pad = " ".repeat(hang);
    out.extend(rows.map(|r| format!("{pad}{r}")));
    out
}

/// 2列目が始まるバイト位置と表示桁を返す。字下げと最初の語の後にある、2つ以上の空白の次を2列目とする。
pub(crate) fn column_gap(line: &str) -> Option<(usize, usize)> {
    let mut col = 0usize;
    let mut seen_text = false;
    let mut run: Option<(usize, usize)> = None; // 空白が始まったバイト位置と桁
    for (i, ch) in line.char_indices() {
        if ch == ' ' {
            if seen_text && run.is_none() {
                run = Some((i, col));
            }
        } else {
            if let Some((start, start_col)) = run {
                // 文字の後に空白が2つ以上続いたところを、列の境目とする。
                if col - start_col >= 2 {
                    return Some((i, col));
                }
                let _ = start;
                run = None;
            }
            seen_text = true;
        }
        col += UnicodeWidthStr::width(ch.to_string().as_str()).max(1);
    }
    None
}

/// 表示幅 `w` 桁まで空白で埋める。`format!("{:<9}")` は文字数で埋めるため、日本語の列がずれる。
/// `w` より長い文字列は切らずに返す。列の幅を守る場合は、先に [`truncate`] で切る。
pub(crate) fn pad_to(s: &str, w: usize) -> String {
    let mut out = s.to_string();
    for _ in width(s)..w {
        out.push(' ');
    }
    out
}

/// 表示幅 `w` 桁の中で右に寄せる（左を空白で埋める）。
pub(crate) fn pad_left(s: &str, w: usize) -> String {
    format!("{}{}", " ".repeat(w.saturating_sub(width(s))), s)
}

/// 両端を残して中央を縮める。
/// パスは末尾のフォルダ名、URL は先頭のホスト名で見分けるため、片端を切ると区別できなくなる。
pub(crate) fn truncate_middle(s: &str, max: usize) -> String {
    if width(s) <= max {
        return s.to_string();
    }
    if max <= 3 {
        return truncate(s, max);
    }
    // 両端に残す幅を桁で数える。全角の文字は2桁を使う。
    let keep = max - 1;
    let (head_budget, tail_budget) = (keep.div_ceil(2), keep / 2);
    let take_from = |it: &mut dyn Iterator<Item = char>, budget: usize| -> String {
        let (mut out, mut used) = (String::new(), 0usize);
        for c in it {
            let cw = UnicodeWidthStr::width(c.to_string().as_str());
            if used + cw > budget {
                break;
            }
            used += cw;
            out.push(c);
        }
        out
    };
    let h = take_from(&mut s.chars(), head_budget);
    let t: String = take_from(&mut s.chars().rev(), tail_budget).chars().rev().collect();
    format!("{}…{}", h, t)
}

pub(crate) fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let w = width.min(area.width.saturating_sub(2));
    let h = height.min(area.height.saturating_sub(2));
    let x = area.x + (area.width.saturating_sub(w)) / 2;
    let y = area.y + (area.height.saturating_sub(h)) / 2;
    Rect::new(x, y, w, h)
}

/// 2つの矩形を両方含む最小の矩形を返す。
/// 大きさ 0 の矩形（ズーム中に隠れた部分など）は除く。含めると結果が画面の左上まで広がるためである。
pub(crate) fn union_rect(a: Rect, b: Rect) -> Rect {
    if a.width == 0 || a.height == 0 {
        return b;
    }
    if b.width == 0 || b.height == 0 {
        return a;
    }
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    let r = (a.x + a.width).max(b.x + b.width);
    let bo = (a.y + a.height).max(b.y + b.height);
    Rect { x, y, width: r - x, height: bo - y }
}
