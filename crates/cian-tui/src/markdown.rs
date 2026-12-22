//! Markdown を、F3 のビューアのプレビューに出す色付きの行に変える。行ごとに読む簡単な処理で、CommonMark の全部は扱わない。
//! Mermaid は、graph と flowchart だけを矢印の一覧で描く。ほかの図は、ソースをコードの囲みで表示する。

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

// Markdown の読み取りは cian-core に置き、端末での見た目だけを描く。ウィンドウ版と読み方を一致させるためである。
use cian_core::markdown::{
    cell_align, fence_lang, heading, is_rule, is_table_separator, list_item, split_cells,
    task_item, Align,
};

use crate::render::{dim_text, readable_on, text_tone};
use crate::theme;
use crate::theme::surface;
use crate::util::{pad_left, pad_to, truncate, wrap_str};





/// 文中の記号を除いた文字を返す。表のセルで 強調の記号の分だけ列が広がらないようにするためである。
fn plain(text: &str) -> String {
    inline(text, Style::default(), usize::MAX)
        .iter()
        .map(|s| s.content.as_ref())
        .collect()
}

/// コードと引用の背景を、ページの背景から離した色にする。暗い背景は明るく、明るい背景は暗くする。
/// 明るい背景をさらに明るくすると白に近づき、囲みが見えなくなるためである。
fn elevate(c: Color, n: u8) -> Color {
    let Color::Rgb(r, g, b) = crate::render::as_rgb(c) else {
        // 明るさを計算できない色（名前で指定した ANSI の色）は変えない。明暗のどちらに動かすかを決められないためである。
        return c;
    };
    if crate::render::rel_luminance(Color::Rgb(r, g, b)) > 0.5 {
        Color::Rgb(r.saturating_sub(n), g.saturating_sub(n), b.saturating_sub(n))
    } else {
        Color::Rgb(r.saturating_add(n), g.saturating_add(n), b.saturating_add(n))
    }
}

/// `s` を `align` の向きで `w` 桁に埋める。`s` の幅は `w` 以下とする。
fn pad_align(s: &str, w: usize, align: Align) -> String {
    match align {
        Align::Left => pad_to(s, w),
        Align::Right => pad_left(s, w),
        Align::Center => {
            let gap = w.saturating_sub(s.width());
            let l = gap / 2;
            format!("{}{s}{}", " ".repeat(l), " ".repeat(gap - l))
        }
    }
}

/// パイプで書いた表を、罫線の付いた、列のそろった表に描く。
fn render_table(
    header: &[String],
    aligns: &[Align],
    rows: &[Vec<String>],
    width: usize,
) -> Vec<Line<'static>> {
    let ncols = header.len().max(1);
    let cell = |row: &[String], i: usize| plain(row.get(i).map(String::as_str).unwrap_or(""));
    let align = |i: usize| aligns.get(i).copied().unwrap_or(Align::Left);

    // 中身の幅から、列ごとの幅を決める。
    let mut colw = vec![0usize; ncols];
    for (i, w) in colw.iter_mut().enumerate() {
        *w = plain(header.get(i).map(String::as_str).unwrap_or("")).width();
    }
    for row in rows {
        for (i, w) in colw.iter_mut().enumerate() {
            *w = (*w).max(cell(row, i).width());
        }
    }
    // 表が `width` に収まるまで、一番広い列を縮める。
    // 罫線の分は `3*ncols + 1` 桁である（列ごとに縦線1つと空白2つ、最後に縦線1つ）。
    let frame = 3 * ncols + 1;
    let budget = width.saturating_sub(frame).max(ncols); // 1列に1桁は残す
    while colw.iter().sum::<usize>() > budget {
        let (idx, _) = colw.iter().enumerate().max_by_key(|(_, w)| **w).unwrap();
        if colw[idx] <= 1 {
            break;
        }
        colw[idx] -= 1;
    }

    let border = Style::default().fg(dim_text(surface()));
    let head_style = Style::default()
        .fg(text_tone(theme().accent, surface()))
        .add_modifier(Modifier::BOLD);
    let body_style = Style::default().fg(readable_on(surface()));

    // 列の幅だけ `fill` を並べ、左・列の間・右の角の字でつないだ罫線の行を作る。
    let rule = |left: &str, mid: &str, right: &str, fill: &str| {
        let mut s = String::from(left);
        for (i, w) in colw.iter().enumerate() {
            s.push_str(&fill.repeat(w + 2));
            s.push_str(if i + 1 == ncols { right } else { mid });
        }
        Line::from(Span::styled(s, border))
    };
    let data_row = |cells: &dyn Fn(usize) -> String, style: Style| {
        let mut spans = vec![Span::styled("│".to_string(), border)];
        for (i, w) in colw.iter().enumerate() {
            let text = truncate(&cells(i), *w);
            spans.push(Span::styled(format!(" {} ", pad_align(&text, *w, align(i))), style));
            spans.push(Span::styled("│".to_string(), border));
        }
        Line::from(spans)
    };

    let mut out = Vec::new();
    out.push(rule("┌", "┬", "┐", "─"));
    let hdr: Vec<String> = (0..ncols).map(|i| plain(header.get(i).map(String::as_str).unwrap_or(""))).collect();
    out.push(data_row(&|i| hdr[i].clone(), head_style));
    out.push(rule("├", "┼", "┤", "─"));
    for row in rows {
        let r: Vec<String> = (0..ncols).map(|i| cell(row, i)).collect();
        out.push(data_row(&|i| r[i].clone(), body_style));
    }
    out.push(rule("└", "┴", "┘", "─"));
    out
}

/// Markdown を、装飾の無い文字の行と、1文字ごとの色の表に変える。
/// ビューアのカーソル・選択・検索が、描画した文書でも同じ処理で動くようにするためである。
pub(crate) fn render_styled(
    source: &[String],
    width: usize,
) -> (Vec<String>, Vec<Vec<Style>>, Vec<usize>) {
    let (lines, map) = render_mapped(source, width);
    let mut plain = Vec::with_capacity(lines.len());
    let mut styles = Vec::with_capacity(lines.len());
    for line in &lines {
        let mut text = String::new();
        let mut st = Vec::new();
        for span in &line.spans {
            for ch in span.content.chars() {
                text.push(ch);
                st.push(span.style);
            }
        }
        plain.push(text);
        styles.push(st);
    }
    (plain, styles, map)
}

/// 描画した行と、行ごとの元のファイルの行番号を返す。折り返しや囲みの行で、2つの行番号がずれるためである。
/// アウトラインと `]]` の移動は元のファイルの行番号を使うため、画面の行への変換に使う。
pub(crate) fn render_mapped(source: &[String], width: usize) -> (Vec<Line<'static>>, Vec<usize>) {
    let mut marks: Vec<(usize, usize)> = Vec::new();
    let out = render_inner(source, width, &mut marks);
    // 「出力の何行目から元の何行目か」の記録を、出力の1行ごとの対応に広げる。
    let mut map = vec![0usize; out.len()];
    for w in 0..marks.len() {
        let (from, src) = marks[w];
        let to = marks.get(w + 1).map(|m| m.0).unwrap_or(out.len());
        for slot in map.iter_mut().take(to.min(out.len())).skip(from) {
            *slot = src;
        }
    }
    (out, map)
}

fn render_inner(
    source: &[String],
    width: usize,
    marks: &mut Vec<(usize, usize)>,
) -> Vec<Line<'static>> {
    let width = width.max(8);
    let mut out: Vec<Line<'static>> = Vec::new();
    let mut i = 0;
    while i < source.len() {
        // 行の対応は、出力する行数が決まる前に記録する。下の `continue` で記録が抜けないようにするためである。
        marks.push((out.len(), i));
        let raw = &source[i];
        let trimmed = raw.trim_start();

        // コードの囲み（``` か ~~~）である。言語の名前が付く場合もある。
        if let Some(lang) = fence_lang(trimmed) {
            i += 1;
            let mut code = Vec::new();
            while i < source.len() && fence_lang(source[i].trim_start()).is_none() {
                code.push(source[i].clone());
                i += 1;
            }
            i += 1; // 閉じる囲みの行を読み飛ばす
            out.extend(code_block(&lang, &code, width));
            continue;
        }

        // 罫線である。
        if is_rule(trimmed) {
            out.push(Line::from(Span::styled(
                "─".repeat(width),
                Style::default().fg(dim_text(surface())),
            )));
            i += 1;
            continue;
        }

        // `#` から `######` の見出しである。
        if let Some((level, text)) = heading(trimmed) {
            md_heading(&mut out, level, &text, width);
            i += 1;
            continue;
        }

        // 引用である。左の縦線と少し明るい背景で、本文と見分けられるようにする。
        if let Some(rest) = trimmed.strip_prefix('>') {
            md_quote(&mut out, rest, width);
            i += 1;
            continue;
        }

        // 表である。見出しの行・`|---|:--:|` の区切りの行・本体の行の順に並ぶ。
        if raw.contains('|')
            && i + 1 < source.len()
            && is_table_separator(&source[i + 1])
        {
            let header = split_cells(raw);
            let aligns = split_cells(&source[i + 1]).iter().map(|c| cell_align(c)).collect::<Vec<_>>();
            i += 2;
            let mut rows = Vec::new();
            while i < source.len() {
                let r = source[i].trim();
                if r.is_empty() || !r.contains('|') {
                    break;
                }
                rows.push(split_cells(&source[i]));
                i += 1;
            }
            out.extend(render_table(&header, &aligns, &rows, width));
            continue;
        }

        // 箇条書き（記号か番号）の項目である。
        if let Some((marker, text, indent)) = list_item(raw) {
            md_list_item(&mut out, marker, text, indent, width);
            i += 1;
            continue;
        }

        // 空の行である。
        if trimmed.is_empty() {
            out.push(Line::from(""));
            i += 1;
            continue;
        }

        // 通常の本文である。幅に合わせて折り返す。
        let base = Style::default().fg(readable_on(surface()));
        for chunk in wrap_str(trimmed, width) {
            out.push(Line::from(inline(&chunk, base, width)));
        }
        i += 1;
    }
    out
}
/// 見出しを描く。1段と2段の見出しには、下に罫線を引く。
fn md_heading(out: &mut Vec<Line<'static>>, level: usize, text: &str, width: usize) {
    if !out.is_empty() {
        out.push(Line::from(""));
    }
    // 見出しの色は背景に合わせて読める濃さに直す。強調色が背景に近い配色があるためである。
    let color = text_tone(theme().accent, surface());
    let prefix = match level {
        1 => "█ ",
        2 => "▊ ",
        _ => "▎ ",
    };
    let style = Style::default().fg(color).add_modifier(Modifier::BOLD);
    let mut spans = vec![Span::styled(prefix.to_string(), style)];
    spans.extend(inline(text, style, width.saturating_sub(2)));
    out.push(Line::from(spans));
    if level <= 2 {
        out.push(Line::from(Span::styled(
            "─".repeat(width),
            Style::default().fg(dim_text(surface())),
        )));
    }
}

/// 引用を、左の縦線と少し明るい背景の行で描く。
fn md_quote(out: &mut Vec<Line<'static>>, rest: &str, width: usize) {
    let qbg = elevate(surface(), 14);
    let bar = Style::default().fg(text_tone(theme().accent, qbg)).bg(qbg).add_modifier(Modifier::BOLD);
    let body = Style::default().fg(readable_on(qbg)).bg(qbg).add_modifier(Modifier::ITALIC);
    for chunk in wrap_str(rest.trim_start(), width.saturating_sub(2)) {
        let mut spans = vec![Span::styled("▎ ".to_string(), bar)];
        spans.extend(inline(&chunk, body, width));
        // 行の末尾まで空白で埋め、背景を1つの塊として塗る。
        let used: usize = spans.iter().map(|s| s.content.width()).sum();
        if used < width {
            spans.push(Span::styled(" ".repeat(width - used), Style::default().bg(qbg)));
        }
        out.push(Line::from(spans));
    }
}

/// 箇条書きの1項目を描く。`- [ ]` と `- [x]` は、印の代わりにチェックボックスを描く。
fn md_list_item(out: &mut Vec<Line<'static>>, marker: String, text: String, indent: usize, width: usize) {
    let pad = " ".repeat(indent);
    // `- [ ]` と `- [x]` は、印を本文から除いてチェックボックスの字に置き換える。
    let (marker, text, mstyle) = if let Some(r) = task_item(&text) {
        match r {
            (true, rest) => (
                "☑".to_string(),
                rest,
                Style::default()
                    .fg(text_tone(theme().file.executable, surface()))
                    .add_modifier(Modifier::BOLD),
            ),
            (false, rest) => (
                "☐".to_string(),
                rest,
                Style::default().fg(theme().dim).add_modifier(Modifier::BOLD),
            ),
        }
    } else {
        (
            marker,
            text,
            Style::default()
                .fg(text_tone(theme().accent, surface()))
                .add_modifier(Modifier::BOLD),
        )
    };
    let avail = width.saturating_sub(indent + marker.chars().count() + 1);
    let wrapped = inline(&text, Style::default().fg(readable_on(surface())), avail);
    let mut spans = vec![
        Span::styled(pad.clone(), Style::default()),
        Span::styled(format!("{} ", marker), mstyle),
    ];
    spans.extend(wrapped);
    out.push(Line::from(spans));
}





/// flowchart の1行を分けた要素で、ノードの参照（括弧を含む元の字）か、`|文字|` の付く矢印である。
enum Tok {
    Node(String),
    Arrow(String),
}

/// 1行にある `id[文字]`・`id(文字)`・`id{文字}`・`id((文字))` を、id から文字への対応として `map` に集める。
/// 矢印の行に id だけが書かれていても、文字で表示するためである。
fn collect_node_labels(line: &str, map: &mut std::collections::HashMap<String, String>) {
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_alphanumeric() || chars[i] == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            let id: String = chars[start..i].iter().collect();
            if let Some((label, next)) = read_bracket_label(&chars, i) {
                map.entry(id).or_insert(label);
                i = next;
            }
        } else {
            i += 1;
        }
    }
}

/// `chars[i]` がノードの文字を囲む括弧（`((` のような重ねも含む）であれば、中の文字と閉じた後の位置を返す。
fn read_bracket_label(chars: &[char], i: usize) -> Option<(String, usize)> {
    let open = *chars.get(i)?;
    let close = match open {
        '[' => ']',
        '(' => ')',
        '{' => '}',
        _ => return None,
    };
    let mut j = i;
    let mut depth = 0; // 重ねた開き括弧の数である（(( )) や [[ ]] を扱う）
    while chars.get(j) == Some(&open) {
        depth += 1;
        j += 1;
    }
    let text_start = j;
    let mut closes = 0;
    while j < chars.len() && closes < depth {
        if chars[j] == close {
            closes += 1;
        } else {
            closes = 0;
        }
        j += 1;
    }
    let label: String = chars[text_start..j.saturating_sub(depth)].iter().collect();
    let label = label.trim().trim_matches('"').trim().to_string();
    Some((label, j))
}

/// `A`・`A[X]`・`A(( Y ))` のようなノードの参照から、表示する文字を返す。
fn node_label(token: &str, map: &std::collections::HashMap<String, String>) -> String {
    let chars: Vec<char> = token.trim().chars().collect();
    let mut i = 0;
    while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
        i += 1;
    }
    let id: String = chars[..i].iter().collect();
    if let Some((label, _)) = read_bracket_label(&chars, i) {
        if !label.is_empty() {
            return label;
        }
    }
    map.get(&id).cloned().unwrap_or(id)
}

/// flowchart の1行を、ノードと矢印に分ける。
fn tokenize_flow(line: &str) -> Vec<Tok> {
    let s = line.trim().trim_end_matches(';');
    let chars: Vec<char> = s.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    let mut buf = String::new();
    let mut depth = 0i32; // 括弧の中にいる深さである
    while i < chars.len() {
        let c = chars[i];
        if depth == 0 && (c == '-' || c == '=' || c == '<') {
            // 矢印の始まりである。
            if !buf.trim().is_empty() {
                toks.push(Tok::Node(std::mem::take(&mut buf)));
            } else {
                buf.clear();
            }
            while i < chars.len() && matches!(chars[i], '-' | '=' | '.' | '<' | '>') {
                i += 1;
            }
            if matches!(chars.get(i), Some('x') | Some('o')) {
                i += 1; // --x と --o の矢じりを読み飛ばす
            }
            let mut label = String::new();
            if chars.get(i) == Some(&'|') {
                i += 1;
                while i < chars.len() && chars[i] != '|' {
                    label.push(chars[i]);
                    i += 1;
                }
                i += 1; // 閉じる | を読み飛ばす
            }
            toks.push(Tok::Arrow(label.trim().to_string()));
            continue;
        }
        if matches!(c, '[' | '(' | '{') {
            depth += 1;
        } else if matches!(c, ']' | ')' | '}') {
            depth -= 1;
        }
        buf.push(c);
        i += 1;
    }
    if !buf.trim().is_empty() {
        toks.push(Tok::Node(buf));
    }
    toks
}

/// Mermaid の `graph` と `flowchart` を、文字で書いた矢印の一覧に描く。
/// ほかの種類の図（sequence・class など）は `None` を返し、呼び出し側がソースを表示する。
fn mermaid_flow(lines: &[String], width: usize) -> Option<Vec<Line<'static>>> {
    let mut idx = 0;
    while idx < lines.len() && lines[idx].trim().is_empty() {
        idx += 1;
    }
    let header = lines.get(idx)?.trim();
    if !(header.starts_with("graph") || header.starts_with("flowchart")) {
        return None;
    }

    let mut map = std::collections::HashMap::new();
    for l in lines {
        collect_node_labels(l, &mut map);
    }

    // 矢印は、見出しの行の向きの後（`graph TD; A-->B`）にも書けるため、見出しの行の残りも読む。
    let head_tail = header.split_once(';').map(|(_, t)| t.to_string()).unwrap_or_default();
    let mut edges: Vec<(String, String, String)> = Vec::new();
    for l in std::iter::once(&head_tail).chain(lines[idx + 1..].iter()) {
        let lt = l.trim();
        if lt.is_empty() || lt.starts_with("%%") || lt.starts_with("subgraph") || lt == "end" {
            continue;
        }
        let toks = tokenize_flow(l);
        let mut k = 0;
        while k + 2 < toks.len() + 1 {
            if let (Some(Tok::Node(a)), Some(Tok::Arrow(lbl)), Some(Tok::Node(b))) =
                (toks.get(k), toks.get(k + 1), toks.get(k + 2))
            {
                edges.push((node_label(a, &map), lbl.clone(), node_label(b, &map)));
                k += 2; // 続く矢印では b を始点に使う
            } else {
                break;
            }
        }
    }
    if edges.is_empty() {
        return None;
    }

    let base = surface();
    let bg = elevate(base, 14);
    let node = Style::default().fg(readable_on(bg)).bg(bg).add_modifier(Modifier::BOLD);
    let arrow = Style::default().fg(text_tone(theme().accent, bg)).bg(bg);
    let lbl = Style::default()
        .fg(text_tone(theme().file.executable, bg))
        .bg(bg)
        .add_modifier(Modifier::ITALIC);
    let fill = Style::default().bg(bg);

    let mut out = Vec::new();
    out.push(Line::from(Span::styled(
        format!("{:<w$}", " mermaid flow ", w = width),
        Style::default()
            .bg(elevate(base, 30))
            .fg(text_tone(theme().accent, elevate(base, 30)))
            .add_modifier(Modifier::BOLD),
    )));
    for (from, elabel, to) in &edges {
        let mut spans = vec![Span::styled("  ".to_string(), fill), Span::styled(from.clone(), node)];
        if elabel.is_empty() {
            spans.push(Span::styled("  ──▶  ".to_string(), arrow));
        } else {
            spans.push(Span::styled("  ──".to_string(), arrow));
            spans.push(Span::styled(elabel.clone(), lbl));
            spans.push(Span::styled("──▶  ".to_string(), arrow));
        }
        spans.push(Span::styled(to.clone(), node));
        let used: usize = spans.iter().map(|s| s.content.width()).sum();
        if used < width {
            spans.push(Span::styled(" ".repeat(width - used), fill));
        }
        out.push(Line::from(spans));
    }
    Some(out)
}


/// コードの囲みを、背景の色を変えた等幅の行で描く。
/// Mermaid は矢印の一覧に描き、描けない場合だけソースを表示する。端末では図を描けないためである。
fn code_block(lang: &str, lines: &[String], width: usize) -> Vec<Line<'static>> {
    if lang == "mermaid" {
        if let Some(flow) = mermaid_flow(lines, width) {
            return flow;
        }
    }
    let base = surface();
    let code_bg = elevate(base, 18);
    let bg = Style::default().bg(code_bg);
    let mut out = Vec::new();
    let label = if lang == "mermaid" {
        " mermaid (source) ".to_string()
    } else if lang.is_empty() {
        " code ".to_string()
    } else {
        format!(" {} ", lang)
    };
    out.push(Line::from(Span::styled(
        // 見出しの行は、文字数ではなく桁数で幅をそろえる。囲みの言語の名前に全角の字が書かれる場合があるためである。
        pad_to(&label, width),
        Style::default()
            .bg(elevate(base, 34))
            .fg(text_tone(theme().accent, elevate(base, 34)))
            .add_modifier(Modifier::BOLD),
    )));
    let code_fg = readable_on(code_bg);
    for l in lines {
        // 文字数で詰める `{:<w$}` は使わない。日本語のある行だけ、背景の幅が足りなくなるためである。
        let shown = format!("  {}", pad_to(l, width.saturating_sub(2)));
        out.push(Line::from(Span::styled(shown, bg.fg(code_fg))));
    }
    out
}

/// `text` の中の強調・コード・リンクを読み、`base` に装飾を重ねた断片に分ける。折り返しは呼び出し側で済ませる。
fn inline(text: &str, base: Style, _width: usize) -> Vec<Span<'static>> {
    // 文中のコードの背景は、ページの背景から離した色にする。決まった暗い色では、明るい配色で本文から浮くためである。
    let code_bg = elevate(surface(), 18);
    // コードの字の色は、背景との差を広げてから使う。配色によっては、字と背景の色が近くて読めないためである。
    let mut code_fg = text_tone(theme().file.code, code_bg);
    if crate::render::contrast_ratio(code_fg, code_bg) < 4.0 {
        code_fg = readable_on(code_bg);
    }
    let code_style = Style::default().bg(code_bg).fg(code_fg);
    // リンクの色は、ページの背景で読める濃さに直す。強調色は、本文の字として読めるとは限らないためである。
    let link_style = base
        .fg(text_tone(theme().accent, surface()))
        .add_modifier(Modifier::UNDERLINED);

    // Markdown の読み取りは cian-core の関数を使う。`*a_b*` のような書き方の解釈を、ウィンドウ版と一致させるためである。
    fn hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
        let h = hex.strip_prefix('#')?;
        if h.len() != 6 {
            return None;
        }
        Some((
            u8::from_str_radix(&h[0..2], 16).ok()?,
            u8::from_str_radix(&h[2..4], 16).ok()?,
            u8::from_str_radix(&h[4..6], 16).ok()?,
        ))
    }

    let mut spans: Vec<Span<'static>> = cian_core::markdown::inline(text)
        .into_iter()
        .map(|piece| match piece {
            cian_core::markdown::Inline::Text(t) => Span::styled(t, base),
            cian_core::markdown::Inline::Code(t) => Span::styled(t, code_style),
            cian_core::markdown::Inline::Bold(t) => {
                Span::styled(t, base.add_modifier(Modifier::BOLD))
            }
            cian_core::markdown::Inline::Italic(t) => {
                Span::styled(t, base.add_modifier(Modifier::ITALIC))
            }
            cian_core::markdown::Inline::Strike(t) => {
                Span::styled(t, base.add_modifier(Modifier::CROSSED_OUT))
            }
            cian_core::markdown::Inline::Link { text, .. } => Span::styled(text, link_style),
            // 文書に書かれた色をそのまま指定する。24ビットの色を出せない端末でも、文字は読める。
            cian_core::markdown::Inline::Colored { text, color } => {
                match hex_rgb(&color) {
                    Some((r, g, b)) => Span::styled(text, base.fg(Color::Rgb(r, g, b))),
                    None => Span::styled(text, base),
                }
            }
        })
        .collect();
    if spans.is_empty() {
        spans.push(Span::styled(String::new(), base));
    }
    spans
}


#[cfg(test)]
mod tests {
    use super::*;


    fn lines(s: &str) -> Vec<String> {
        s.lines().map(|l| l.to_string()).collect()
    }

    #[test]
    fn headings_lists_and_code_render_to_lines() {
        let src = lines("# Title\n\nSome **bold** and `code`.\n\n- one\n- two\n\n```mermaid\ngraph TD; A-->B\n```\n");
        let out = render_mapped(&src, 40).0;
        // 見出しの文字が残り、Mermaid の A から B への矢印がノードの文字で描かれることを確かめる。
        let flat: Vec<String> = out.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect();
        assert!(flat.iter().any(|l| l.contains("Title")));
        assert!(flat.iter().any(|l| l.contains("mermaid flow")));
        assert!(flat.iter().any(|l| l.contains("A") && l.contains("▶") && l.contains("B")));
        assert!(flat.iter().any(|l| l.contains("• one")));
    }

    #[test]
    fn a_pipe_table_renders_bordered_and_aligned() {
        let src = lines("| Name | Qty | Note |\n|:-----|----:|:----:|\n| apple | 3 | ok |\n| pear | 12 | **hi** |\n");
        let out = render_mapped(&src, 60).0;
        let flat: Vec<String> = out
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>())
            .collect();
        // 表の罫線があることを確かめる。
        assert!(flat.iter().any(|l| l.starts_with('┌') && l.ends_with('┐')), "top border: {flat:?}");
        assert!(flat.iter().any(|l| l.starts_with('├')), "header separator");
        assert!(flat.iter().any(|l| l.starts_with('└')), "bottom border");
        // 見出しとセルが表示され、セルの中の強調の記号が除かれることを確かめる。
        assert!(flat.iter().any(|l| l.contains("Name") && l.contains("Qty")));
        assert!(flat.iter().any(|l| l.contains("apple")));
        assert!(flat.iter().any(|l| l.contains("hi") && !l.contains("**hi**")), "markers stripped");
        // 右寄せの Qty の列で、「12」が右端に付くことを確かめる。
        assert!(flat.iter().any(|l| l.contains("12 │")), "right-aligned qty: {flat:?}");
    }

    #[test]
    fn mermaid_flow_and_tasklist_render() {
        let src = lines("```mermaid\ngraph TD\n    A[ファイラー] -->|F3| B(ビューア)\n    B --> C{Markdown?}\n    C -->|Yes| D[プレビュー]\n    C -->|No| E[プレーン]\n```\n\n- [ ] todo\n- [x] done\n");
        let out = render_mapped(&src, 60).0;
        let flat: Vec<String> = out
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>())
            .collect();
        // ノードが id ではなく文字で表示され、矢印と、矢印に付けた文字も出ることを確かめる。
        assert!(flat.iter().any(|l| l.contains("ファイラー") && l.contains("ビューア") && l.contains("F3")));
        assert!(flat.iter().any(|l| l.contains("Markdown?") && l.contains("Yes") && l.contains("プレビュー")));
        assert!(!flat.iter().any(|l| l.contains("A[ファイラー]")), "raw node syntax gone");
        // チェックの付く項目が、`[ ]` の字ではなくチェックボックスで描かれることを確かめる。
        assert!(flat.iter().any(|l| l.contains("☐") && l.contains("todo") && !l.contains("[ ]")));
        assert!(flat.iter().any(|l| l.contains("☑") && l.contains("done") && !l.contains("[x]")));
    }

    #[test]
    fn inline_emphasis_splits_into_spans() {
        let sp = inline("a **b** c", Style::default(), 40);
        // 強調した「b」が、前後の文字と別の断片になることを確かめる。
        assert!(sp.iter().any(|s| s.content == "b" && s.style.add_modifier.contains(Modifier::BOLD)));
    }

    #[test]
    fn inline_code_in_parens_is_not_padded() {
        // 括弧の中の「`meso`」の前後に空白が入らないことを確かめる。入ると、本文に無い空白が画面に出る。
        let sp = inline("hoge(`meso`)", Style::default(), 40);
        assert!(sp.iter().any(|s| s.content == "meso"), "code content is exactly `meso`: {:?}",
            sp.iter().map(|s| s.content.as_ref()).collect::<Vec<_>>());
        let flat: String = sp.iter().map(|s| s.content.as_ref()).collect();
        assert_eq!(flat, "hoge(meso)", "no stray spaces around the code");
    }
}
