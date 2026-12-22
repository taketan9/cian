//! フォルダの比較・差分・書庫の中を描く。

use super::*;

pub(super) fn draw_dir_compare(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::DirCompare { left, right, entries, cursor, scroll, truncated, .. } = popup else { return };
    use cian_core::dirdiff::Status;
    let counts = {
        let (mut a, mut d, mut m) = (0, 0, 0);
        for e in entries.iter() {
            match e.status {
                Status::OnlyRight => a += 1,
                Status::OnlyLeft => d += 1,
                Status::Differ => m += 1,
            }
        }
        let cut = if *truncated { "  (stopped at 5000)" } else { "" };
        format!("~{} +{} -{}{}", m, a, d, cut)
    };
    let title = format!(" {}  ↔  {}   —   {} ", left, right, counts);
    let (w, h) = (area.width.saturating_sub(2), area.height.saturating_sub(2));
    let inner = popup_frame(f, area, w, h, title, "");

    let body_h = (inner.height.saturating_sub(1) as usize).max(1);
    // Keep the cursor on screen.
    keep_in_view(*cursor, scroll, body_h);
    let first = *scroll;
    let add = Color::Rgb(130, 225, 150);
    let del = Color::Rgb(255, 140, 145);
    let chg = Color::Rgb(240, 210, 120);
    // Two columns with a marker between them, mirroring the file diff: a
    // path sits on the side(s) it exists, so which tree has (or differs on)
    // an entry is read straight down either column.
    let mid = 3usize;
    let col = (inner.width as usize).saturating_sub(mid) / 2;
    for (row, (i, e)) in entries.iter().enumerate().skip(first).take(body_h).enumerate() {
        let sel = i == *cursor;
        let y = inner.y + row as u16;
        let line = Rect::new(inner.x, y, inner.width, 1);
        push_row_zone(zones, inner, y, i);
        if sel {
            f.render_widget(Block::default().style(Style::default().bg(theme().selected_bg)), line);
        }
        let base = if sel { Style::default().bg(theme().selected_bg) } else { Style::default() };
        let mut name = e.rel.display().to_string().replace('\\', "/");
        if e.is_dir {
            name.push('/');
        }
        let shown = truncate_middle(&name, col);
        let blank = " ".repeat(col);
        let (mark, mcol, left_txt, right_txt) = match e.status {
            Status::OnlyLeft => ("◀", del, shown.clone(), blank.clone()),
            Status::OnlyRight => ("▶", add, blank.clone(), shown.clone()),
            Status::Differ => ("≠", chg, shown.clone(), shown.clone()),
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(pad_to(&left_txt, col), base.fg(mcol)),
                Span::styled(format!(" {} ", mark), base.fg(mcol).add_modifier(Modifier::BOLD)),
                Span::styled(pad_to(&right_txt, col), base.fg(mcol)),
            ])),
            line,
        );
    }
    f.render_widget(
        Paragraph::new(tr(lang,
            " ◀ left  ▶ right  ≠ differ   Enter=go  </> copy one  [/] sync all  w save  Esc ",
            " ◀ 左  ▶ 右  ≠ 相違   Enter=移動  </> 1件コピー  [/] 一括同期  w 保存  Esc ",
        ))
        .style(accent_bar()),
        footer_row(inner),
    );
}

/// 差分の1行の左右の欄を作るための、桁数と色をまとめる。
struct DiffCells {
    gutter: usize,
    col: usize,
    num: Style,
    dim: Style,
    del: Style,
    add: Style,
    chg: Style,
    chg_hot: Style,
}

impl DiffCells {
    fn new(width: u16) -> Self {
        // 左右を同じ幅の2列にし、間に印を置く。どちらのファイルも上から下へ読めるようにするためである。
        let gutter = 5usize;
        let col = (width as usize).saturating_sub(3 + gutter * 2) / 2;
        let bg = theme().popup_bg;
        DiffCells {
            gutter,
            col,
            num: Style::default().fg(dim_text(bg)),
            dim: Style::default().fg(dim_text(bg)),
            del: Style::default().fg(text_tone(theme().file.archive, bg)),
            add: Style::default().fg(text_tone(theme().file.executable, bg)),
            chg: Style::default().fg(text_tone(theme().file.code, bg)),
            // 変更した行のうち、実際に変わった文字だけを塗りつぶして示す。
            chg_hot: Style::default()
                .fg(readable_on(Color::Rgb(240, 210, 120)))
                .bg(Color::Rgb(240, 210, 120))
                .add_modifier(Modifier::BOLD),
        }
    }

    /// 行番号と本文の欄を作る。無い側は塗らずに空けて、どちらのファイルに無い行かを示す。
    fn cell(&self, line: Option<&cian_core::diff::Line>, style: Style) -> Vec<Span<'static>> {
        let (gutter, col) = (self.gutter, self.col);
        match line {
            Some(l) => vec![
                Span::styled(format!("{:>w$} ", l.no, w = gutter - 1), self.num),
                Span::styled(pad_to(&truncate(&l.text, col), col), style),
            ],
            None => vec![Span::raw(" ".repeat(gutter + col))],
        }
    }

    /// 変更した行の欄を作る。共通の前後は普通の色で、変わった中央だけを強調して描く。
    fn emph(&self, line: &cian_core::diff::Line, prefix: usize, suffix: usize) -> Vec<Span<'static>> {
        let (gutter, col, chg, chg_hot) = (self.gutter, self.col, self.chg, self.chg_hot);
        let chars: Vec<char> = line.text.chars().collect();
        let n = chars.len();
        let suffix = suffix.min(n.saturating_sub(prefix));
        let mid_end = n - suffix;
        // `cell` と同じく `col` 字までを表示し、切った場合は「…」を付ける。
        let fits = n <= col;
        let budget = if fits { col } else { col.saturating_sub(1) };
        let mut spans = vec![Span::styled(format!("{:>w$} ", line.no, w = gutter - 1), self.num)];
        let mut buf = String::new();
        let mut buf_hot = false;
        let mut shown = String::new();
        for (i, &c) in chars.iter().take(budget).enumerate() {
            let is_hot = i >= prefix && i < mid_end;
            if !buf.is_empty() && is_hot != buf_hot {
                spans.push(Span::styled(std::mem::take(&mut buf), if buf_hot { chg_hot } else { chg }));
            }
            buf_hot = is_hot;
            buf.push(c);
            shown.push(c);
        }
        if !buf.is_empty() {
            spans.push(Span::styled(buf, if buf_hot { chg_hot } else { chg }));
        }
        if !fits {
            spans.push(Span::styled("…".to_string(), chg));
            shown.push('…');
        }
        let pad = col.saturating_sub(crate::util::width(&shown));
        if pad > 0 {
            spans.push(Span::raw(" ".repeat(pad)));
        }
        spans
    }

    /// 差分の1行を、左の欄・印・右の欄の順に組む。
    fn row(&self, r: &cian_core::diff::Row, inner: Rect) -> Line<'static> {
        use cian_core::diff::Row;
        let (num, dim, del, add, chg) = (self.num, self.dim, self.del, self.add, self.chg);
        match r {
            Row::Skipped { lines } => Line::from(Span::styled(
                format!("{:^w$}", format!("⋯ {} identical lines", lines), w = inner.width as usize),
                Style::default().fg(dim_text(theme().popup_bg)),
            )),
            Row::Same { left: l, right: rr } => {
                let mut s = self.cell(Some(l), dim);
                s.push(Span::styled(" │ ", num));
                s.extend(self.cell(Some(rr), dim));
                Line::from(s)
            }
            Row::Changed { left: l, right: rr } => {
                let (p, sfx) = cian_core::diff::common_affixes(&l.text, &rr.text);
                let mut s = self.emph(l, p, sfx);
                s.push(Span::styled(" ~ ", chg.add_modifier(Modifier::BOLD)));
                s.extend(self.emph(rr, p, sfx));
                Line::from(s)
            }
            Row::Removed { left: l } => {
                let mut s = self.cell(Some(l), del);
                s.push(Span::styled(" - ", del.add_modifier(Modifier::BOLD)));
                s.extend(self.cell(None, del));
                Line::from(s)
            }
            Row::Added { right: rr } => {
                let mut s = self.cell(None, add);
                s.push(Span::styled(" + ", add.add_modifier(Modifier::BOLD)));
                s.extend(self.cell(Some(rr), add));
                Line::from(s)
            }
        }
    }
}

/// 差分の行の左右どちらかに、検索の語（小文字にしたもの）が含まれるかを返す。
fn diff_row_matches(r: &cian_core::diff::Row, needle: Option<&str>) -> bool {
    use cian_core::diff::Row;
    let Some(q) = needle else { return false };
    let has = |o: Option<&cian_core::diff::Line>| o.map(|l| l.text.to_lowercase().contains(q)).unwrap_or(false);
    match r {
        Row::Same { left, right } | Row::Changed { left, right } => has(Some(left)) || has(Some(right)),
        Row::Removed { left } => has(Some(left)),
        Row::Added { right } => has(Some(right)),
        Row::Skipped { .. } => false,
    }
}

pub(super) fn draw_diff(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    lang: Lang,
) {
    let Popup::Diff { left, right, result, folded, fold, scroll, encoding, find, find_input, .. } = popup else { return };
    use cian_core::diff::Row;

    let title = format!(" {} ↔ {}  —  {} ", left, right, cian_core::diff::summary(result));
    let (w, h) = (area.width.saturating_sub(2), area.height.saturating_sub(2));
    let inner = popup_frame(f, area, w, h, title, "");

    let body_h = inner.height.saturating_sub(1) as usize;
    let rows: &[Row] = if *fold { folded } else { &result.rows };
    let max_scroll = rows.len().saturating_sub(body_h);
    *scroll = (*scroll).min(max_scroll);
    let cells = DiffCells::new(inner.width);

    // 検索の語を含む行は、背景を塗って示す。
    let needle = find.as_ref().map(|s| s.to_lowercase());
    let search_bg = Style::default().bg(Color::Rgb(80, 70, 20));
    let body: Vec<Line> = rows
        .iter()
        .skip(*scroll)
        .take(body_h)
        .map(|r| {
            let line = cells.row(r, inner);
            if diff_row_matches(r, needle.as_deref()) { line.style(search_bg) } else { line }
        })
        .collect();

    // A binary comparison has no rows; say why rather than showing a void.
    let body = if result.binary {
        vec![Line::from(Span::styled(
            if result.identical {
                "  These are binary files, and they are byte-for-byte the same."
            } else {
                "  These are binary files, and their contents differ."
            },
            cells.dim,
        ))]
    } else if result.identical {
        vec![Line::from(Span::styled("  The two files are identical.", cells.add))]
    } else {
        body
    };

    f.render_widget(
        Paragraph::new(body),
        Rect::new(inner.x, inner.y, inner.width, body_h as u16),
    );
    let pos = match max_scroll {
        0 => "all".to_string(),
        m => format!("{}%", *scroll * 100 / m),
    };
    let fold_word = if *fold { tr(lang, "show all", "全表示") } else { tr(lang, "fold", "畳む") };
    // A live `/` search prompt takes over the footer while typing.
    let footer = if let Some(q) = find_input {
        format!(" /{}_ ", q)
    } else {
        format!(
            "{}{}  {}  [{}] {} ",
            tr(lang, " n/N change  / find  f ", " n/N 変更  / 検索  f "),
            fold_word,
            tr(lang, "c copy  w save(.html/.md)  e enc  x explain  g/G  Esc",
                  "c コピー  w 保存(.html/.md)  e 文字コード  x 説明  g/G  Esc"),
            encoding.label(),
            pos
        )
    };
    f.render_widget(
        Paragraph::new(footer)
        .style(accent_bar()),
        footer_row(inner),
    );
}

pub(super) fn draw_archive(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::Archive { path, members, cursor, scroll } = popup else { return };
    let w = 96u16.min(area.width.saturating_sub(2));
    let h = area.height.saturating_sub(4).max(8);
    let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let total: u64 = members.iter().map(|m| m.size).sum();
    let title =
        format!(" {}  —  {} entries, {} unpacked ", name, members.len(), cian_core::human_size(total));
    let inner = popup_frame(f, area, w, h, title, "");

    let body_h = inner.height.saturating_sub(1) as usize;
    keep_in_view(*cursor, scroll, body_h);
    for (row, (i, m)) in members.iter().enumerate().skip(*scroll).take(body_h).enumerate() {
        let sel = i == *cursor;
        let line = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
        push_row_zone(zones, inner, inner.y + row as u16, i);
        if sel {
            f.render_widget(
                Block::default().style(Style::default().bg(theme().selected_bg)),
                line,
            );
        }
        let base = if sel { Style::default().bg(theme().selected_bg) } else { Style::default() };
        let size = if m.is_dir { "—".to_string() } else { cian_core::human_size(m.size) };
        let name_w = inner.width as usize - 14;
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(if sel { " ▸ " } else { "   " }, base),
                Span::styled(
                    // **桁で詰める。** `{:<w$}` は `truncate_middle` が桁で
                    // 切ったものを**字**で詰め直すので、日本語のファイル名の
                    // 行だけ後ろが右へ流れる（7351 の blame 欄と同じ形）。
                    pad_to(&truncate_middle(&m.name, name_w), name_w),
                    if m.is_dir {
                        base.fg(text_tone(FileKind::Directory.color(), row_bg(sel))).add_modifier(Modifier::BOLD)
                    } else {
                        base.fg(readable_on(row_bg(sel)))
                    },
                ),
                Span::styled(format!("{:>6}", size), base.fg(muted_on(row_bg(sel)))),
            ])),
            line,
        );
    }
    f.render_widget(
        Paragraph::new(tr(lang, " Enter=extract this   a=extract all   Esc=close ", " Enter=これを展開   a=全展開   Esc=閉じる ")).style(
            accent_bar(),
        ),
        footer_row(inner),
    );
}
