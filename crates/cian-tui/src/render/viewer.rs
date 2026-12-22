//! ビューアとエディタの本体を描く。

use super::*;

/// Pull a colour back towards the background, for the entries that are not
/// the current one — the same hue, so the kind is still readable at a glance.
/// The quieter form of an outline colour: the same hue, mixed toward the page
/// it is written on, then pulled back if that took it too close to read.
///
/// It used to halve each channel toward a fixed mid-grey, which is a dark
/// theme's answer — on Nord it landed at 3.0:1 and on a light theme it went
/// the wrong way entirely.
pub(super) fn dim_of(c: Color) -> Color {
    let bg = surface();
    let (Color::Rgb(r, g, b), Color::Rgb(br, bg_, bb)) = (as_rgb(c), as_rgb(bg)) else {
        return c;
    };
    let mix = |a: u8, b: u8| ((a as u16 * 11 + b as u16 * 9) / 20) as u8;
    text_tone(Color::Rgb(mix(r, br), mix(g, bg_), mix(b, bb)), bg)
}

/// A shade of the current surface, `amount` steps away from it.
///
/// Away, not darker: on a dark theme that means lighter and on a light theme
/// darker, so a tint meant to be *noticed* stays noticeable and a tint meant
/// to sit *under* the text never swallows it. Fixed dark values did the second
/// of those on a light theme, which is where this came from.
pub(crate) fn shade_of_surface(amount: i16) -> Color {
    let (r, g, b) = match surface() {
        Color::Rgb(r, g, b) => (r as i16, g as i16, b as i16),
        _ => (30, 30, 40),
    };
    // In i32: 299 × 255 alone overflows an i16, and a panic here would take
    // the program down every frame.
    let lum = (299 * r as i32 + 587 * g as i32 + 114 * b as i32) / 1000;
    let step = if lum > 140 { -amount } else { amount };
    let clamp = |v: i16| v.saturating_add(step).clamp(0, 255) as u8;
    Color::Rgb(clamp(r), clamp(g), clamp(b))
}

/// Tint the cursor's line.
///
/// A background rather than a colour change, so it sits under the syntax
/// highlighting instead of arguing with it — the tint says which line you are
/// on, and the colours go on saying what the text is. There is no matching
/// stripe down the column: the ruler already marks it, and a full-height bar
/// through the text costs more reading than it repays.
pub(super) fn cross(base: Style, on_line: bool) -> Style {
    if on_line {
        base.bg(shade_of_surface(28))
    } else {
        base
    }
}

/// The two halves of a split viewer. The focused one comes first.
pub(super) fn split_viewer_areas(area: Rect, left_right: bool) -> (Rect, Rect) {
    if left_right {
        let w = area.width / 2;
        (
            Rect::new(area.x, area.y, w, area.height),
            Rect::new(area.x + w, area.y, area.width - w, area.height),
        )
    } else {
        let h = area.height / 2;
        (
            Rect::new(area.x, area.y, area.width, h),
            Rect::new(area.x, area.y + h, area.width, area.height - h),
        )
    }
}

/// Where the viewer's ✕ was drawn, so a click can find it. Set by
/// `draw_viewer` each frame; zero-sized when the frame is too narrow for one.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_viewer(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    lang: Lang,
    // The two things the viewer draws over the text but does not hold itself:
    // the invisible-character marks and the ruler with its crosshair.
    marks: (bool, bool),
    // Which of the viewer's open files this is, what they are all called, and
    // — when a comparison is running — what each line of *this* half is.
    tab: (usize, &[String], &[cian_core::diff::Mark]),
    // Docked in a pane rather than floating over the window, and whether the
    // keyboard is pointed at it.
    docked: bool,
    active: bool,
    vtracks: &mut Vec<crate::ScrollTrack>,
) -> (Vec<(Rect, usize)>, Rect) {
    let ruler = marks.1;
    let (tab_at, tab_names, diff_marks) = tab;
    let mut tab_rects: Vec<(Rect, usize)> = Vec::new();
    let mut close_rect = Rect::new(0, 0, 0, 0);
    if !matches!(popup, Popup::Viewer { .. }) {
        return (tab_rects, close_rect);
    }
    let rect = viewer_frame_rect_docked(area, docked);
    clear_popup(f, rect);
    refresh_viewer_text(popup, rect.width.saturating_sub(4).max(1));
    let (mode, mode_color) =
        editor_mode_of(popup, notepad_keys()).map(editor_mode).unwrap_or(("", Color::Reset));
    let cur_col = viewer_cursor_col(popup);
    let chrome = ViewerChrome { rect, lang, tab_at, tab_names, docked, active, mode, mode_color, cur_col };
    let block = viewer_block(popup, &chrome, &mut tab_rects);
    let whole = rect.inner(Margin { vertical: 1, horizontal: 2 });
    f.render_widget(block, rect);
    // ✕ はマウスで閉じる手段である。キーボードで閉じる手段は `:q` である。
    let close_w = 3u16;
    if rect.width > close_w + 4 {
        let close = Rect::new(rect.x + rect.width - close_w - 1, rect.y, close_w, 1);
        let x_bg = if active { mode_color } else { theme().border };
        f.render_widget(
            Paragraph::new(" ✕ ").style(
                Style::default().fg(readable_on(x_bg)).bg(x_bg).add_modifier(Modifier::BOLD),
            ),
            close,
        );
        close_rect = close;
    }
    let lay = viewer_layout(popup, whole, ruler, docked);
    let rows = ViewerRows::of(popup, &lay, marks, diff_marks).map(|r| r.lines()).unwrap_or_default();
    let Popup::Viewer { view, scroll, hscroll, line, md_map, shape, .. } = &*popup else {
        return (tab_rects, close_rect);
    };
    let inner = lay.inner;
    let top = inner.y + u16::from(lay.show_ruler);
    f.render_widget(Paragraph::new(rows), Rect::new(inner.x, top, inner.width, lay.body_h as u16));
    draw_viewer_vbar(f, area, top, &lay, active, vtracks);
    draw_viewer_hbar(f, area, &lay, &view.lines, *hscroll, active, vtracks);
    if lay.show_ruler {
        draw_viewer_ruler(f, inner, &lay, cur_col, mode_color);
    }
    if lay.outline_w > 0 {
        if let Some(sh) = shape.as_deref() {
            draw_outline_column(
                f,
                Rect::new(whole.x, whole.y, lay.outline_w.saturating_sub(1), lay.body_h as u16),
                &sh.items,
                src_line(md_map, *line),
            );
        }
    }
    let pos = match lay.max_scroll {
        0 => "all".to_string(),
        m => format!("{}%", *scroll * 100 / m),
    };
    let footer = viewer_footer(popup, lang, &pos);
    draw_viewer_footer(f, popup, inner, docked, (footer, mode_color), lang);
    (tab_rects, close_rect)
}

/// ビューアの枠と、題の行と、下端のモードの表示を組み立てる値をまとめる。
struct ViewerChrome<'a> {
    rect: Rect,
    lang: Lang,
    tab_at: usize,
    tab_names: &'a [String],
    docked: bool,
    active: bool,
    mode: &'static str,
    mode_color: Color,
    cur_col: usize,
}

/// プレビューの本文と構文の色とアウトラインを、幅と配色と編集に合わせて作り直す。
fn refresh_viewer_text(popup: &mut Popup, inner_w: u16) {
    let Popup::Viewer { view, scroll, line, col, preview, source, md_styles, md_map, md_width, md_gen, md_seek, editing, hl, hl_lang, shape, path, .. } = popup else { return };
    let gen = crate::theme::theme_generation();
    // プレビューは幅と配色が変わった場合に作り直す。字の色を持つので、配色が変わると読めなくなるためである。
    if *preview {
        if md_styles.is_empty() || *md_width != inner_w || *md_gen != gen {
            let (plain, styles, map) = crate::markdown::render_styled(source, inner_w as usize);
            view.lines = plain;
            *md_styles = styles;
            *md_map = map;
            *md_width = inner_w;
            *md_gen = gen;
        }
    } else if !md_styles.is_empty() {
        view.lines = source.clone();
        md_styles.clear();
        md_map.clear();
        *md_width = 0;
    }
    // プレビューを作る前に求められた行へ、対応表ができた後で移る。
    if let Some(src) = md_seek.take() {
        if *preview {
            *line = disp_line(md_map, &view.lines, src);
            *scroll = line.saturating_sub(6);
        }
    }
    *line = (*line).min(view.lines.len().saturating_sub(1));
    *col = (*col).min(view.lines.get(*line).map(|l| l.chars().count()).unwrap_or(0));
    // 構文の色は、ソースを読んでいる間だけ付ける。結果は保持し、編集か配色の変更で作り直す。
    if !*preview && !*editing {
        if let Some(lang) = hl_lang {
            if hl.is_empty() || *md_gen != gen {
                let table = HlTable::now();
                *hl = cian_core::highlight::highlight(&view.lines, *lang)
                    .into_iter()
                    .map(|cats| cats.into_iter().map(|c| table.get(c)).collect())
                    .collect();
                *md_gen = gen;
            }
        }
    }
    // アウトラインは編集を終えてから読み直す。入力の途中で読み直すと、カーソルの下の折りたたみが消えるためである。
    if !*editing && !*preview {
        let now = crate::fingerprint(&view.lines);
        if shape.as_deref().is_some_and(|s| s.fp != now) {
            *shape = crate::Shape::read(path, &view.lines, shape.as_deref());
        }
    }
}

/// カーソルを描く列を、画面の桁で返す。日本語の行では字数と桁数が違うためである。
fn viewer_cursor_col(popup: &Popup) -> usize {
    let Popup::Viewer { view, line, col, .. } = popup else { return 0 };
    view.lines
        .get(*line)
        .map(|l| {
            l.chars()
                .take(*col)
                .fold(0usize, |at, c| at + cian_core::textops::char_cols(c, at))
        })
        .unwrap_or(0)
}

/// 題に出す、文字コード・大きさ・BOM・改行の種類を返す。
fn viewer_head(view: &cian_core::viewer::View, preview: bool, lang: Lang) -> String {
    if preview {
        return tr(lang, "Markdown preview", "Markdown プレビュー").to_string();
    }
    let kind = match view.kind {
        cian_core::viewer::ViewKind::Text => view.encoding.label(),
        cian_core::viewer::ViewKind::Binary => "binary",
    };
    let size = cian_core::human_size(view.total_bytes);
    let cut = if view.truncated { "  (first 4M shown)" } else { "" };
    // BOM は本文に見えないため、題に表示する。
    let bom_mark = if view.bom {
        match view.encoding {
            cian_core::viewer::TextEncoding::Utf8 => " · UTF-8 BOM",
            _ => " · BOM",
        }
    } else {
        ""
    };
    // 改行の種類は、空白の表示と同じ矢印を添えて題に表示する。
    let eol_mark = if view.kind == cian_core::viewer::ViewKind::Text {
        format!(" · {} {}", view.eol.label(), eol_glyph(view.eol))
    } else {
        String::new()
    };
    format!("{}, {}{}{}{}", kind, size, cut, bom_mark, eol_mark)
}

/// 改行の種類を表す矢印を返す。
fn eol_glyph(eol: cian_core::viewer::Eol) -> &'static str {
    match eol {
        cian_core::viewer::Eol::Crlf => "↵",
        cian_core::viewer::Eol::Cr => "←",
        cian_core::viewer::Eol::Lf => "↓",
    }
}

/// ビューアの枠を組み立てる。複数のファイルを開いている場合は、題の行にファイルの一覧を並べる。
fn viewer_block(popup: &Popup, c: &ViewerChrome, tab_rects: &mut Vec<(Rect, usize)>) -> Block<'static> {
    let Popup::Viewer { title, view, line, dirty, preview, .. } = popup else { return Block::default() };
    let rect = c.rect;
    let dirty_mark = if *dirty { " ●" } else { "" };
    let title_line = if c.tab_names.len() > 1 {
        // 左右の矢印を決まった桁に置き、マウスがファイル名の長さに関係なく押下できるようにする。
        let mut spans = vec![Span::styled(" ◂ ▸ ".to_string(), accent_on_popup())];
        let mut at = rect.x + 1 + 5;
        for (i, name) in c.tab_names.iter().enumerate() {
            let label = format!(" {} {} ", i + 1, truncate(name, 18));
            let w = width(&label) as u16;
            tab_rects.push((Rect::new(at, rect.y, w, 1), i));
            at += w;
            spans.push(Span::styled(
                label,
                if i == c.tab_at {
                    Style::default()
                        .fg(readable_on(c.mode_color))
                        .bg(c.mode_color)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(muted_on(surface()))
                },
            ));
        }
        if *dirty {
            spans.push(Span::styled(
                " ●".to_string(),
                Style::default().fg(fit_to_surface(Color::Rgb(240, 200, 120))),
            ));
        }
        Line::from(spans)
    } else {
        Line::from(format!(" {}{}  —  {} ", title, dirty_mark, viewer_head(view, *preview, c.lang)))
    };
    let bottom = if c.docked {
        Vec::new()
    } else {
        vec![
            Span::styled(
                format!(" {} ", c.mode),
                Style::default()
                    .fg(readable_on(c.mode_color))
                    .bg(c.mode_color)
                    .add_modifier(Modifier::BOLD),
            ),
            // 列は画面の桁で数える。ルーラーの目盛りと同じ数にするためである。
            Span::styled(
                format!(" {}:{} ", *line + 1, c.cur_col + 1),
                Style::default().fg(text_tone(c.mode_color, surface())),
            ),
        ]
    };
    Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        // キーが別の場所へ向いている間は、枠をペインの枠と同じ色にする。
        .border_style(if c.active {
            Style::default().fg(c.mode_color).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme().border)
        })
        .style(Style::default().bg(surface()))
        .title(title_line)
        .title_bottom(Line::from(bottom))
}

/// ビューアの本文の配置を表す。
struct ViewerLayout {
    inner: Rect,
    outline_w: u16,
    show_ruler: bool,
    body_h: usize,
    visible: Vec<usize>,
    top_v: usize,
    max_scroll: usize,
    show_blame: bool,
    numbered: bool,
    fold_col: usize,
    gutter: usize,
    avail: usize,
}

/// 本文の高さと幅を決め、閉じた折りたたみを除いた行の一覧に合わせてカーソルと表示位置を直す。
fn viewer_layout(popup: &mut Popup, whole: Rect, ruler: bool, docked: bool) -> ViewerLayout {
    let Popup::Viewer { view, scroll, line, col, find_input, sub_input, block_input, preview, editing, blame, shape, count, pending, .. } = popup else {
        unreachable!("viewer_layout is called only for Popup::Viewer")
    };
    // 狭い端末では、アウトラインの列を出さずに本文へ幅を回す。
    let outline_w = shape.as_deref().map_or(0, |s| outline_width(whole.width, s.shown, s.items.len()));
    let inner = Rect::new(whole.x + outline_w, whole.y, whole.width - outline_w, whole.height);
    let show_ruler = ruler && !*preview && view.kind == cian_core::viewer::ViewKind::Text;
    // パネルとして置いた場合は、操作の説明と入力欄をウィンドウの下端の行へ出す。
    let hint_row = u16::from(!docked);
    let prompt_row = !docked
        && (sub_input.is_some()
            || find_input.is_some()
            || block_input.is_some()
            || count.is_some()
            || pending.is_some());
    let body_h = inner
        .height
        .saturating_sub(hint_row + u16::from(show_ruler) + u16::from(prompt_row))
        as usize;
    // 閉じた折りたたみの行は表示しない。編集中は折りたたまない。見えない場所への入力を防ぐためである。
    let folded = shape
        .as_deref()
        .filter(|_| !*preview && !*editing)
        .map(|s| s.hidden(view.lines.len()))
        .unwrap_or_default();
    // カーソルが閉じた折りたたみの中にある場合は、折りたたんだ見出しへ移す。
    if !folded.is_empty() && folded.get(*line).copied().unwrap_or(false) {
        if let Some(h) = shape.as_deref().and_then(|s| s.enclosing_fold(*line, view.lines.len())) {
            *line = h;
            *col = 0;
        }
    }
    let visible: Vec<usize> = if folded.is_empty() {
        (0..view.lines.len()).collect()
    } else {
        (0..view.lines.len()).filter(|i| !folded[*i]).collect()
    };
    // `scroll` はファイルの行番号のまま持ち、`visible` の位置に直してから範囲に収める。
    let vpos = |l: usize| visible.partition_point(|v| *v < l);
    let cur_v = vpos(*line);
    let max_top = visible.len().saturating_sub(body_h);
    let mut top_v = vpos(*scroll).min(max_top);
    if cur_v < top_v {
        top_v = cur_v;
    } else if cur_v >= top_v + body_h.max(1) {
        top_v = cur_v + 1 - body_h.max(1);
    }
    *scroll = visible.get(top_v).copied().unwrap_or(0);
    // 行番号と git の変更の印はソースにだけ付ける。blame を出す間は行番号の代わりに blame を出す。
    let show_blame = !blame.is_empty() && !*preview && !*editing;
    let numbered = !*preview && !show_blame && view.kind == cian_core::viewer::ViewKind::Text;
    // 折りたたみの印の列は、番号のある行すべてに取る。行ごとに幅が変わるとマウスの列の対応が崩れるためである。
    let fold_col = usize::from(numbered && shape.as_deref().is_some_and(|s| !s.items.is_empty()));
    let gutter = if show_blame {
        BLAME_W
    } else if numbered {
        format!("{}", view.lines.len()).len().max(3) + 1 + fold_col
    } else {
        0
    };
    let avail = (inner.width as usize).saturating_sub(gutter);
    ViewerLayout {
        inner, outline_w, show_ruler, body_h, visible, top_v, max_scroll: max_top,
        show_blame, numbered, fold_col, gutter, avail,
    }
}

/// 本文の1行を組み立てるのに使う値をまとめる。
struct ViewerRows<'a> {
    view: &'a cian_core::viewer::View,
    lay: &'a ViewerLayout,
    line: usize,
    col: usize,
    anchor: (usize, usize),
    visual: Option<ViewVisual>,
    editing: bool,
    preview: bool,
    md_styles: &'a [Vec<Style>],
    hl: &'a [Vec<Style>],
    blame: &'a [cian_core::git::BlameLine],
    shape: Option<&'a crate::Shape>,
    git_lines: &'a std::collections::HashMap<usize, cian_core::git::LineChange>,
    diff_marks: &'a [cian_core::diff::Mark],
    show_ws: bool,
    ruler: bool,
    hscroll: usize,
    matcher: Option<cian_core::search::Matcher>,
}

/// 1行の中で、カーソルの列・選択の範囲・検索の該当範囲・カーソル行かどうかを表す。
struct RowMarks {
    cur: Option<usize>,
    sel: Option<(usize, usize)>,
    matches: Vec<(usize, usize)>,
    cross_line: bool,
}

/// 文字色と背景を入れ替えた、カーソルの字の色を返す。
fn viewer_cursor_style() -> Style {
    Style::default().fg(surface()).bg(readable_on(surface()))
}

impl<'a> ViewerRows<'a> {
    /// ビューアの状態から、本文の行を組み立てる値を作る。
    fn of(
        popup: &'a Popup,
        lay: &'a ViewerLayout,
        marks: (bool, bool),
        diff_marks: &'a [cian_core::diff::Mark],
    ) -> Option<Self> {
        let Popup::Viewer { view, hscroll, line, col, visual, anchor, find_query, git_lines, preview, md_styles, editing, hl, blame, shape, .. } = popup else { return None };
        // 検索の該当箇所は、`n` と同じ照合で1画面に1回だけ求める。
        let matcher = find_query
            .as_ref()
            .filter(|q| !q.is_empty())
            .and_then(|q| cian_core::search::Matcher::parse(q).ok());
        Some(Self {
            view, lay, line: *line, col: *col, anchor: *anchor, visual: *visual,
            editing: *editing, preview: *preview, md_styles, hl, blame,
            shape: shape.as_deref(), git_lines, diff_marks,
            show_ws: marks.0, ruler: marks.1, hscroll: *hscroll, matcher,
        })
    }

    /// 画面に出す範囲の行を組み立てる。
    fn lines(&self) -> Vec<Line<'static>> {
        self.lay.visible.iter().skip(self.lay.top_v).take(self.lay.body_h).map(|i| self.row(*i)).collect()
    }

    /// 検索に該当した字の範囲を、末尾を含む形で返す。
    fn match_cols(&self, l: &str) -> Vec<(usize, usize)> {
        let Some(m) = self.matcher.as_ref() else { return Vec::new() };
        m.find_ranges(l).into_iter().map(|(s, e)| (s, e.saturating_sub(1).max(s))).collect()
    }

    /// 行 `i` で選択している字の範囲を、末尾を含む形で返す。
    fn sel_cols(&self, i: usize, len: usize) -> Option<(usize, usize)> {
        let (s0, e0) = order_pos(self.anchor, (self.line, self.col));
        match self.visual {
            None => None,
            Some(ViewVisual::Line) => {
                if i >= s0.0 && i <= e0.0 { Some((0, len)) } else { None }
            }
            // 行ごとの字の範囲は矩形の側に求めさせる。強調と編集の範囲をそろえるためである。
            Some(ViewVisual::Block) => {
                if i >= s0.0 && i <= e0.0 {
                    let b = cian_core::textops::Block::between(&self.view.lines, self.anchor, (self.line, self.col));
                    let (from, to) = b.char_range(self.view.lines.get(i).map(|s| s.as_str()).unwrap_or(""));
                    (to > from).then(|| (from, to - 1))
                } else {
                    None
                }
            }
            Some(ViewVisual::Char) => {
                // メモ帳の操作ではカーソルの前の字までを選ぶ。消す範囲と強調の範囲をそろえるためである。
                let end_col = if notepad_keys() { e0.1.checked_sub(1) } else { Some(e0.1) };
                if i < s0.0 || i > e0.0 {
                    None
                } else if s0.0 == e0.0 {
                    end_col.filter(|e| *e >= s0.1).map(|e| (s0.1, e))
                } else if i == s0.0 {
                    Some((s0.1, len))
                } else if i == e0.0 {
                    end_col.map(|e| (0, e))
                } else {
                    Some((0, len))
                }
            }
        }
    }

    /// 行 `i` の字 `j` の色を、カーソル・選択・検索・プレビュー・構文の順に決める。
    fn cell_style(&self, i: usize, j: usize, m: &RowMarks) -> Style {
        let text_fg = readable_on(surface());
        if m.cur == Some(j) {
            viewer_cursor_style()
        } else if m.sel.map(|(a, b)| j >= a && j <= b).unwrap_or(false) {
            Style::default().bg(theme().selected_bg).fg(text_fg)
        } else if m.matches.iter().any(|(a, b)| j >= *a && j <= *b) {
            Style::default().bg(Color::Rgb(120, 100, 0)).fg(Color::Rgb(255, 240, 190))
        } else if self.preview {
            self.md_styles.get(i).and_then(|s| s.get(j)).copied().unwrap_or_default()
        } else if !self.editing && !self.hl.is_empty() {
            let base = self
                .hl
                .get(i)
                .and_then(|s| s.get(j))
                .copied()
                .unwrap_or(Style::default().fg(text_fg));
            cross(base, m.cross_line)
        } else {
            cross(Style::default().fg(text_fg), m.cross_line)
        }
    }

    /// 横のスクロールで隠れた字を飛ばし、行の幅に収まる字と、最初の字の位置を返す。
    fn visible_chars(&self, l: &str) -> (Vec<char>, usize) {
        let mut chars: Vec<char> = Vec::new();
        let mut first = 0usize;
        let mut drawn = 0usize;
        for (j, ch) in l.chars().enumerate() {
            let w = cian_core::textops::char_cols(ch, drawn);
            // 左端にかかる幅の広い字は、半分に切らずに出さない。
            if drawn + w <= self.hscroll {
                drawn += w;
                first = j + 1;
                continue;
            }
            if drawn + w > self.hscroll + self.lay.avail {
                break;
            }
            drawn += w;
            chars.push(ch);
        }
        (chars, first)
    }

    /// 行 `i` の左に、blame の欄と、行番号・折りたたみの印・変更の印を足す。
    fn gutter_spans(&self, i: usize, spans: &mut Vec<Span<'static>>) {
        if self.lay.show_blame {
            let (hash, who) = self
                .blame
                .get(i)
                .map(|b| (b.hash.as_str(), b.author.as_str()))
                .unwrap_or(("", ""));
            // 作者名は桁で切る。字数で切ると、日本語の名前の行だけ本文が右へずれるためである。
            let who: String = truncate(who, 11);
            let same_as_prev = i > 0 && self.blame.get(i - 1).map(|p| p.hash.as_str()) == Some(hash);
            let (shown_hash, shown_who) =
                if same_as_prev { (String::new(), String::new()) } else { (hash.to_string(), who) };
            spans.push(Span::styled(
                format!("{:<7} {} ", shown_hash, pad_to(&shown_who, 11)),
                Style::default().fg(dim_text(surface())),
            ));
        }
        if !self.lay.numbered {
            return;
        }
        spans.push(Span::styled(
            format!("{:>w$}", i + 1, w = self.lay.gutter.saturating_sub(1 + self.lay.fold_col)),
            Style::default().fg(dim_text(surface())),
        ));
        // 折りたためる見出しには、開閉の印を出す。印はクリックの対象でもある。
        if self.lay.fold_col == 1 {
            let sh = self.shape;
            let foldable = sh.is_some_and(|s| s.extent_at(i, self.view.lines.len()).is_some());
            let shut = foldable && sh.is_some_and(|s| s.folds.contains(&i));
            spans.push(Span::styled(
                if !foldable { " " } else if shut { "▸" } else { "▾" },
                Style::default().fg(if shut { theme().accent } else { Color::Rgb(110, 110, 135) }),
            ));
        }
        // 区切りの1桁に変更の印を出す。比較中は git の変更より比較の結果を優先する。
        let (bar, bar_c) = match self.diff_marks.get(i) {
            Some(cian_core::diff::Mark::Changed) => ("▌", fit_to_surface(Color::Rgb(240, 210, 120))),
            Some(cian_core::diff::Mark::Only) => ("▌", fit_to_surface(Color::Rgb(130, 205, 150))),
            _ => match self.git_lines.get(&i) {
                Some(cian_core::git::LineChange::Added) => ("▏", fit_to_surface(Color::Rgb(130, 205, 150))),
                Some(cian_core::git::LineChange::Modified) => ("▏", fit_to_surface(Color::Rgb(240, 210, 120))),
                Some(cian_core::git::LineChange::DeletedBefore) => ("▁", fit_to_surface(Color::Rgb(230, 120, 120))),
                None => (" ", Color::Reset),
            },
        };
        spans.push(Span::styled(bar.to_string(), Style::default().fg(bar_c)));
    }

    /// 行 `i` のカーソル・選択・検索の該当箇所を求める。
    fn row_marks(&self, i: usize, l: &str) -> RowMarks {
        // 16進の編集では `col` が半バイトの位置のため、ダンプの画面上の列に直す。
        let cur = if i == self.line {
            if self.editing && self.view.kind == cian_core::viewer::ViewKind::Binary {
                let nib = self.col.min(31);
                let byte = nib / 2;
                Some(10 + byte * 3 + usize::from(byte >= 8) + nib % 2)
            } else {
                Some(self.col)
            }
        } else {
            None
        };
        let len = l.chars().count();
        RowMarks {
            cur,
            sel: self.sel_cols(i, len),
            matches: self.match_cols(l),
            cross_line: self.ruler && !self.preview && i == self.line,
        }
    }

    /// 行 `i` を、同じ色の字をまとめた Span の並びとして組み立てる。
    fn row(&self, i: usize) -> Line<'static> {
        let l = &self.view.lines[i];
        // バッファはタブのまま持ち、画面ではタブを次のタブ位置までの空白として描く。
        let marks = self.show_ws && !self.preview;
        let trail_from = if marks {
            l.chars().count() - l.chars().rev().take_while(|c| *c == ' ').count()
        } else {
            usize::MAX
        };
        let (chars, first) = self.visible_chars(l);
        let len = l.chars().count();
        let m = self.row_marks(i, l);
        let mut spans: Vec<Span<'static>> = Vec::new();
        self.gutter_spans(i, &mut spans);
        let mut run = String::new();
        let mut run_style = self.cell_style(i, first, &m);
        // タブ位置を合わせるため、スクロールで隠れた分も含めた桁で数える。
        let mut at = self.hscroll;
        for (k, ch) in chars.iter().enumerate() {
            let j = first + k;
            let st = self.cell_style(i, j, &m);
            if st != run_style && !run.is_empty() {
                spans.push(Span::styled(std::mem::take(&mut run), run_style));
            }
            run_style = st;
            let w = cian_core::textops::char_cols(*ch, at);
            run.push_str(&shown_char(marks, j >= trail_from, *ch, w));
            at += w;
        }
        if !run.is_empty() {
            spans.push(Span::styled(run, run_style));
        }
        // 行末にあるカーソルは、空白を反転して見せる。
        if m.cur == Some(len) && at >= self.hscroll {
            spans.push(Span::styled(" ".to_string(), viewer_cursor_style()));
        }
        // カーソル行の色は、本文の右端まで伸ばす。
        if m.cross_line {
            let used = (at - self.hscroll) + usize::from(m.cur == Some(len));
            if used < self.lay.avail {
                spans.push(Span::styled(" ".repeat(self.lay.avail - used), cross(Style::default(), true)));
            }
        }
        // 空白を表示する間は、行末の改行の種類も描く。
        if marks && len == l.chars().count() {
            spans.push(Span::styled(
                eol_glyph(self.view.eol),
                Style::default().fg(text_tone(theme().file.directory, surface())),
            ));
        }
        Line::from(spans)
    }
}

/// バッファの1字を、画面に描く文字列にする。`w` は字が占める桁数である。
fn shown_char(marks: bool, trailing: bool, ch: char, w: usize) -> String {
    match ch {
        '\t' if marks => format!("→{}", " ".repeat(w.saturating_sub(1))),
        '\t' => " ".repeat(w),
        // 全角の空白は、何も無いように見えて YAML やシェルのスクリプトを壊すため、印を出す。
        '\u{3000}' if marks => "□".to_string(),
        // 半角の空白は、行末の分だけ印を出す。
        ' ' if trailing => "·".to_string(),
        other => other.to_string(),
    }
}

/// 本文が高さに収まらない場合に、右の枠へ縦のスクロールバーを描く。
fn draw_viewer_vbar(
    f: &mut Frame,
    area: Rect,
    top: u16,
    lay: &ViewerLayout,
    active: bool,
    vtracks: &mut Vec<crate::ScrollTrack>,
) {
    if lay.visible.len() <= lay.body_h {
        return;
    }
    let bar = Style::default().fg(if active { theme().accent } else { theme().border });
    let at = Rect::new(area.x + area.width.saturating_sub(1), top, 1, lay.body_h as u16);
    vtracks.push(crate::ScrollTrack {
        rect: at,
        what: crate::ScrollWhat::ViewerRows,
        total: lay.visible.len(),
        shown: lay.body_h,
    });
    f.render_stateful_widget(
        Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .thumb_symbol("┃")
            .thumb_style(bar)
            .track_symbol(Some("│"))
            .track_style(Style::default().fg(theme().border))
            .begin_symbol(None)
            .end_symbol(None),
        at,
        &mut ScrollbarState::new(lay.visible.len().saturating_sub(lay.body_h)).position(lay.top_v),
    );
}

/// 画面の中でいちばん長い行が幅を超える場合に、下の枠へ横のスクロールバーを描く。
fn draw_viewer_hbar(
    f: &mut Frame,
    area: Rect,
    lay: &ViewerLayout,
    lines: &[String],
    hscroll: usize,
    active: bool,
    vtracks: &mut Vec<crate::ScrollTrack>,
) {
    // 測るのは画面に出ている行だけである。ファイル全体を毎回測ると、大きなファイルで遅くなるためである。
    let widest = lay
        .visible
        .iter()
        .skip(lay.top_v)
        .take(lay.body_h)
        .filter_map(|i| lines.get(*i))
        .map(|l| cian_core::textops::col_span(l, usize::MAX).1)
        .max()
        .unwrap_or(0);
    if widest <= lay.avail || lay.avail == 0 {
        return;
    }
    let bar = Style::default().fg(if active { theme().accent } else { theme().border });
    let w = lay.avail.min(u16::MAX as usize) as u16;
    let at = Rect::new(lay.inner.x + lay.gutter as u16, area.y + area.height.saturating_sub(1), w, 1);
    vtracks.push(crate::ScrollTrack {
        rect: at,
        what: crate::ScrollWhat::ViewerCols,
        total: widest,
        shown: lay.avail,
    });
    f.render_stateful_widget(
        Scrollbar::new(ScrollbarOrientation::HorizontalBottom)
            .thumb_symbol("━")
            .thumb_style(bar)
            .track_symbol(Some("─"))
            .track_style(Style::default().fg(theme().border))
            .begin_symbol(None)
            .end_symbol(None),
        at,
        &mut ScrollbarState::new(widest.saturating_sub(lay.avail)).position(hscroll),
    );
}

/// 本文の上に、10桁ごとに番号、5桁ごとに印を付けた目盛りを描き、カーソルの桁に色を付ける。
fn draw_viewer_ruler(f: &mut Frame, inner: Rect, lay: &ViewerLayout, cur_col: usize, mode_color: Color) {
    let avail = lay.avail;
    let mut scale = String::with_capacity(avail);
    for c in 1..=avail {
        scale.push(match c {
            _ if c % 10 == 0 => char::from_digit((c / 10 % 10) as u32, 10).unwrap_or('|'),
            _ if c % 5 == 0 => '+',
            _ => '·',
        });
    }
    // 目盛りは字で分ける。`·` は2バイトなので、バイトの位置で切ると字の途中で切れるためである。
    let marks: Vec<char> = scale.chars().collect();
    let cur = cur_col.min(marks.len().saturating_sub(1));
    let before: String = marks[..cur.min(marks.len())].iter().collect();
    let at: String = marks.get(cur).into_iter().collect();
    let after: String = marks[(cur + 1).min(marks.len())..].iter().collect();
    let dim = Style::default().fg(dim_text(surface()));
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" ".repeat(lay.gutter), dim),
            Span::styled(before, dim),
            Span::styled(at, Style::default().fg(readable_on(mode_color)).bg(mode_color)),
            Span::styled(after, dim),
        ])),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
}

/// 下端に出す操作の説明を返す。編集中はエディタのキー、確認つき置換の間は置換の進み具合を返す。
fn viewer_footer(popup: &Popup, lang: Lang, pos: &str) -> String {
    let Popup::Viewer { editing, editable, sub_walk, source, shape, preview, markdown, find_query, .. } = popup else {
        return String::new();
    };
    if *editing {
        return tr(lang,
            " EDIT. type to insert   Ctrl+S save   Esc leave   Shift+Q discard ",
            " 編集中。入力で挿入   Ctrl+S 保存   Esc 終了   Shift+Q 破棄 ").to_string();
    }
    if let Some(w) = sub_walk {
        let h = &w.hits[w.idx.min(w.hits.len().saturating_sub(1))];
        let shorten = |s: &str| truncate(s, 24);
        return format!(
            "{}  {} → {}   [{}/{}]",
            tr(lang, " replace?  y yes   n no   a all   q stop ", " 置換?  y はい   n いいえ   a 残り全部   q 中止 "),
            shorten(&h.from),
            shorten(&h.to),
            w.idx + 1,
            w.hits.len(),
        );
    }
    let ed = if *editable { tr(lang, " i edit ", " i 編集 ") } else { " " };
    let mmd = source.iter().any(|l| {
        let t = l.trim_start();
        (t.starts_with("```") || t.starts_with("~~~"))
            && t.trim_start_matches(['`', '~']).trim().eq_ignore_ascii_case("mermaid")
    });
    // `]]` と `[[` はアウトラインのあるファイルでだけ、折りたたみはソースでだけ案内する。
    let has_shape = shape.as_deref().is_some_and(|s| !s.items.is_empty());
    let shape_hint = match (has_shape, *preview) {
        (false, _) => "",
        (true, true) => tr(lang, " ]] [[ section ", " ]] [[ 見出し "),
        (true, false) => tr(lang, " ]] [[ section  Space fold  zA all ", " ]] [[ 見出し  Space 折りたたみ  zA 全部 "),
    };
    let after_find = if find_query.is_some() { tr(lang, " r replace ", " r 置換 ") } else { "" };
    let hints = if *preview {
        format!("{}{}{}{}{}{}",
            tr(lang, " / f search  n/N  v/V select  y copy ", " / f 検索  n/N  v/V 選択  y コピー "),
            after_find,
            ed,
            shape_hint,
            if mmd { tr(lang, " m diagram ", " m 図 ") } else { "" },
            tr(lang, " :preview source  ", " :preview ソース  "))
    } else if *markdown {
        format!("{}{}{}{}{}",
            tr(lang, " / f search  n/N  v/V select  y copy ", " / f 検索  n/N  v/V 選択  y コピー "),
            after_find,
            ed,
            shape_hint,
            tr(lang, " p paste  :preview  ", " p 貼り付け  :preview  "))
    } else {
        format!("{}{}{}{}{}",
            tr(lang, " / f search  n/N  v/V select  y copy  p paste ", " / f 検索  n/N  v/V 選択  y コピー  p 貼り付け "),
            after_find,
            ed,
            shape_hint,
            tr(lang, " e enc  ", " e 文字コード  "))
    };
    format!("{}{} ", hints, pos)
}

/// 浮かせたビューアの下端に操作の説明を描き、入力中の欄を説明の1行上に描く。
/// パネルとして置いた場合は、どちらもウィンドウの下端の行が受け持つため描かない。
fn draw_viewer_footer(
    f: &mut Frame,
    popup: &Popup,
    inner: Rect,
    docked: bool,
    (footer, mode_color): (String, Color),
    lang: Lang,
) {
    let Popup::Viewer { editing, sub_walk, block_input, sub_input, find_input, count, pending, .. } = popup else { return };
    if docked {
        return;
    }
    let prompt: Option<String> = editor_prompt_parts(
        *editing,
        sub_walk.as_deref(),
        block_input.as_deref(),
        sub_input.as_deref(),
        find_input.as_deref(),
        *count,
        *pending,
        lang,
    );
    let footer_style =
        Style::default().fg(readable_on(mode_color)).bg(mode_color).add_modifier(Modifier::BOLD);
    let last_row = inner.y + inner.height.saturating_sub(1);
    f.render_widget(
        Paragraph::new(truncate(&footer, inner.width as usize)).style(footer_style),
        Rect::new(inner.x, last_row, inner.width, 1),
    );
    if let Some(text) = prompt {
        if inner.height >= 2 {
            f.render_widget(
                Paragraph::new(truncate(&text, inner.width as usize)).style(prompt_style()),
                Rect::new(inner.x, last_row - 1, inner.width, 1),
            );
        }
    }
}
