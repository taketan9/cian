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
    let (show_ws, ruler) = marks;
    let (tab_at, tab_names, diff_marks) = tab;
    let tabs = tab_names.len();
    let mut tab_rects: Vec<(Rect, usize)> = Vec::new();
    let mut close_rect = Rect::new(0, 0, 0, 0);
    let Popup::Viewer { title, view, scroll, hscroll, line, col, visual, anchor, find_input, find_query, sub_input, sub_walk, block_input, git_lines, markdown, preview, source, md_styles, md_map, md_width, md_gen, md_seek, editing, dirty, editable, hl, hl_lang, blame, shape, path, count, pending, .. } = popup else { return (tab_rects, close_rect) };
    let rect = viewer_frame_rect_docked(area, docked);
    clear_popup(f, rect);

    // The preview owns `view.lines`: render the source to plain text plus a
    // parallel per-character style grid at the current width and swap it in;
    // leaving preview (or a width change) restores/re-wraps. Everything below
    // — cursor, visual selection, `/` search, the mouse — then works over
    // whichever text is on screen.
    let inner_w = rect.width.saturating_sub(4).max(1);
    let gen = crate::theme::theme_generation();
    if *preview {
        // Rebuilt when the width changes — and when the *theme* does. The
        // grid holds colours, and a preview opened on a light theme kept its
        // near-black text after `:theme` switched to a dark one: black on
        // black, with only the headings and the code blocks (which carry a
        // background of their own) still visible.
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
    // The place asked for before the preview existed, now that the map does.
    if let Some(src) = md_seek.take() {
        if *preview {
            *line = disp_line(md_map, &view.lines, src);
            *scroll = line.saturating_sub(6);
        }
    }
    *line = (*line).min(view.lines.len().saturating_sub(1));
    *col = (*col).min(view.lines.get(*line).map(|l| l.chars().count()).unwrap_or(0));

    // Syntax highlight source code (not the Markdown preview, not while
    // editing). Computed once and cached; the cache is cleared on an edit
    // or re-decode so it refreshes. Colours come from the per-char category.
    if !*preview && !*editing {
        if let Some(lang) = hl_lang {
            // Same as the preview's grid: these are colours, so a theme
            // change makes them wrong rather than merely stale.
            if hl.is_empty() || *md_gen != gen {
                // eight categories, one surface — fit each colour once
                // per pass instead of once per character.
                let table = HlTable::now();
                *hl = cian_core::highlight::highlight(&view.lines, *lang)
                    .into_iter()
                    .map(|cats| cats.into_iter().map(|c| table.get(c)).collect())
                    .collect();
                *md_gen = gen;
            }
        }
    }

    // An edit changes the file's shape. Re-read it when the buffer has moved
    // on — but not while typing, where the outline would flicker on every
    // keystroke and the fold under the cursor could vanish mid-word.
    if !*editing && !*preview {
        let now = crate::fingerprint(&view.lines);
        if shape.as_deref().is_some_and(|s| s.fp != now) {
            *shape = crate::Shape::read(path, &view.lines, shape.as_deref());
        }
    }

    // Where the cursor is drawn, in columns — what the ruler measures and what
    // the crosshair has to agree with. Characters and columns part company the
    // moment a line has Japanese in it.
    let cur_col = view
        .lines
        .get(*line)
        .map(|l| {
            l.chars()
                .take(*col)
                .fold(0usize, |at, c| at + cian_core::textops::char_cols(c, at))
        })
        .unwrap_or(0);

    let kind = match view.kind {
        cian_core::viewer::ViewKind::Text => view.encoding.label(),
        cian_core::viewer::ViewKind::Binary => "binary",
    };
    let size = cian_core::human_size(view.total_bytes);
    let cut = if view.truncated { "  (first 4M shown)" } else { "" };
    // A little mode badge in the title, so which visual mode is active — and
    // where the cursor sits — is never a guess.
    // The viewer says what mode it is in the way the file panes do: a word and
    // a colour, on the border as well as in the chip. Reading, selecting and
    // editing are three quite different things to have a keyboard pointed at,
    // and a badge alone is easy to have not looked at.
    // Typing at a prompt is its own mode and takes the frame, exactly as it
    // does in the file panes and in the same colours — otherwise `:` and `i`
    // begin the same way on screen while meaning opposite things.
    let (mode, mode_color) = editor_mode(popup_mode_of(
        sub_input.is_some(),
        find_input.is_some(),
        *editing,
        *visual,
        notepad_keys(),
    ));
    let dirty_mark = if *dirty { " ●" } else { "" };
    // The BOM is invisible in the text, which is exactly why it gets a badge:
    // three unseen bytes at the top of a script are a classic breakage.
    let bom_mark = if view.bom {
        match view.encoding {
            cian_core::viewer::TextEncoding::Utf8 => " · UTF-8 BOM",
            _ => " · BOM",
        }
    } else {
        ""
    };
    // The line ending is as invisible as the BOM and just as easy to convert
    // by accident, so it gets the same treatment: shown, and only changed on
    // purpose (`:lf` / `:crlf`).
    // The line ending, with the arrow the marks would draw, so the badge and
    // the text agree about which is which.
    let eol_mark = if view.kind == cian_core::viewer::ViewKind::Text {
        let arrow = match view.eol {
            cian_core::viewer::Eol::Crlf => "↵",
            cian_core::viewer::Eol::Cr => "←",
            cian_core::viewer::Eol::Lf => "↓",
        };
        format!(" · {} {}", view.eol.label(), arrow)
    } else {
        String::new()
    };
    let head = if *preview {
        tr(lang, "Markdown preview", "Markdown プレビュー").to_string()
    } else {
        format!("{}, {}{}{}{}", kind, size, cut, bom_mark, eol_mark)
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        // Unfocused, the frame goes quiet — the same border colour an
        // unfocused pane wears. A panel that keeps its mode colour while the
        // keys are going somewhere else is a panel that looks live and is
        // not.
        .border_style(if active {
            Style::default().fg(mode_color).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(theme().border)
        })
        // The viewer takes the theme's own surface (light on a light theme),
        // so it truly follows the theme; its text uses readable_on below.
        .style(Style::default().bg(surface()))
        .title(if tabs > 1 {
            // With several files open, which one this is matters more than how
            // big it is: the count replaces the size, and the name keeps its
            // dirty mark.
            // The two arrows come first, at a fixed column, so the mouse can
            // find them without the file name's length coming into it — the
            // same shape the file panes' history arrows have.
            // A strip, as the shell panel has: every open file named, the one
            // being read picked out. The two arrows come first at a fixed
            // column so the mouse can find them whatever the names are.
            let mut spans = vec![Span::styled(
                " ◂ ▸ ".to_string(),
                accent_on_popup(),
            )];
            let mut at = rect.x + 1 + 5;
            for (i, name) in tab_names.iter().enumerate() {
                let label = format!(" {} {} ", i + 1, truncate(name, 18));
                let w = width(&label) as u16;
                tab_rects.push((Rect::new(at, rect.y, w, 1), i));
                at += w;
                spans.push(Span::styled(
                    label,
                    if i == tab_at {
                        // Black on the mode colour is only legible while the
                        // mode colour is dark; on a light theme the badge and
                        // its text came out the same shade. What reads on the
                        // chip is a question about the chip.
                        Style::default()
                            .fg(readable_on(mode_color))
                            .bg(mode_color)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        // The tabs not being read are quieter than the one that
                        // is, but they still have to be readable on this page —
                        // a dark-theme grey vanishes into a light one.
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
            Line::from(format!(" {}{}  —  {} ", title, dirty_mark, head))
        })
        .title_bottom(Line::from(if docked {
            Vec::new()
        } else {
            vec![
            Span::styled(
                format!(" {} ", mode),
                Style::default()
                    .fg(readable_on(mode_color))
                    .bg(mode_color)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                // The column, counted as the screen counts it — the same
                // number the ruler marks. A character count would disagree
                // with the ruler on any line with Japanese in it, and the
                // column is what a fixed-width record is about anyway.
                format!(" {}:{} ", *line + 1, cur_col + 1),
                // The mode's colour, but as text on the page rather than on a
                // chip — a theme accent alone is not always enough to read a
                // number in on that theme's own paper.
                Style::default().fg(text_tone(mode_color, surface())),
            ),
            ]
        }));
    let whole = rect.inner(Margin { vertical: 1, horizontal: 2 });
    f.render_widget(block, rect);

    // A close button where a window keeps one. `:q` is the keyboard's way out
    // now that Esc no longer closes; this is the mouse's, and it says out loud
    // that the file *can* be closed — which a bare border does not.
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

    // The outline takes a column off the left, but only when there is room
    // for both it and a usable amount of text — on a narrow terminal the file
    // is what you came for.
    let outline_w = shape.as_deref().map_or(0, |s| outline_width(whole.width, s.shown, s.items.len()));
    let inner = Rect::new(whole.x + outline_w, whole.y, whole.width - outline_w, whole.height);

    // The ruler is only for reading a fixed-width record, which the rendered
    // Markdown is not, and it costs a row.
    let show_ruler = ruler && !*preview && view.kind == cian_core::viewer::ViewKind::Text;
    // Docked, the hints live on the window's own bottom bar — there is no
    // room for them in a half-width frame, and a truncated hint is worse
    // than none. The row goes back to the file.
    let hint_row = u16::from(!docked);
    // A prompt being typed takes a row of its own above the hints (see
    // `prompt` further down), so the text gives one up while it is open.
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
    // Closed folds take their lines out of the picture entirely: `visible` is
    // the buffer as it is actually shown, and everything below — scrolling,
    // the cursor, the mouse — works over that rather than over raw line
    // numbers, so a fold cannot leave a gap or a cursor stranded off screen.
    // Not while editing: folding is a reading aid, and hiding lines from
    // someone who is typing into the file is a good way to lose an edit into
    // a region they cannot see.
    let folded = shape
        .as_deref()
        .filter(|_| !*preview && !*editing)
        .map(|s| s.hidden(view.lines.len()))
        .unwrap_or_default();
    // The cursor never sits inside a closed fold; it sits on the heading that
    // closed. Doing it here catches every way the cursor can move — a search
    // hit, a `G`, a grep jump — instead of one arm at a time.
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
    // `scroll` stays a real line number — it is the file's position, and the
    // percentage in the corner would otherwise lie — so it is converted to and
    // from an index into `visible` around the clamping.
    let vpos = |l: usize| visible.partition_point(|v| *v < l);
    let cur_v = vpos(*line);
    let mut top_v = vpos(*scroll);
    let max_top = visible.len().saturating_sub(body_h);
    top_v = top_v.min(max_top);
    if cur_v < top_v {
        top_v = cur_v;
    } else if cur_v >= top_v + body_h.max(1) {
        top_v = cur_v + 1 - body_h.max(1);
    }
    *scroll = visible.get(top_v).copied().unwrap_or(0);
    let max_scroll = max_top;

    // Line numbers and the git change bar belong to the source only; the
    // rendered preview is a document, not a file listing. The blame gutter,
    // when on, takes the left column instead of line numbers.
    let show_blame = !blame.is_empty() && !*preview && !*editing;
    let numbered = !*preview && !show_blame && view.kind == cian_core::viewer::ViewKind::Text;
    // One column for the fold markers, present on every numbered line whether
    // or not that line folds: a gutter that changes width per line would
    // stagger the text and break the mouse's column mapping.
    let fold_col = usize::from(numbered && shape.as_deref().is_some_and(|s| !s.items.is_empty()));
    let gutter = if show_blame {
        BLAME_W
    } else if numbered {
        format!("{}", view.lines.len()).len().max(3) + 1 + fold_col
    } else {
        0
    };
    let avail = (inner.width as usize).saturating_sub(gutter);
    let hscroll = *hscroll;

    // Ordered selection endpoints, for the highlight geometry.
    let (s0, e0) = order_pos(*anchor, (*line, *col));
    let sel_bg = Style::default().bg(theme().selected_bg);
    // The page's own two colours, swapped. Not `REVERSED`, which swaps
    // whatever is underneath — on a tinted line that is the tint, and the
    // cursor came out as a smudge the same shade as the line it was on.
    let cursor_style = Style::default().fg(surface()).bg(readable_on(surface()));
    let search_bg = Style::default().bg(Color::Rgb(120, 100, 0)).fg(Color::Rgb(255, 240, 190));
    // Body text adapts to the (themed) surface so it reads on light themes.
    let text_fg = readable_on(surface());
    // Character columns matched by the active search, per line, for highlight.
    // Compiled once per frame; the same `/re/`-or-literal language as n/N uses
    // (util::viewer_find), so what glows is exactly what n lands on.
    let matcher = find_query
        .as_ref()
        .filter(|q| !q.is_empty())
        .and_then(|q| cian_core::search::Matcher::parse(q).ok());
    let match_cols = |l: &str| -> Vec<(usize, usize)> {
        let Some(m) = matcher.as_ref() else { return Vec::new() };
        // find_ranges is end-exclusive; the highlight loop below wants
        // inclusive ends.
        m.find_ranges(l).into_iter().map(|(s, e)| (s, e.saturating_sub(1).max(s))).collect()
    };

    // The inclusive selected column range on absolute line `i`, if any.
    let sel_cols = |i: usize, len: usize| -> Option<(usize, usize)> {
        match visual {
            None => None,
            Some(ViewVisual::Line) => {
                if i >= s0.0 && i <= e0.0 { Some((0, len)) } else { None }
            }
            // The block is a rectangle in *columns*, so which characters of
            // this line it covers depends on how wide this line's characters
            // are. Asking the block itself keeps the highlight and the edit
            // agreeing about where the rectangle is.
            Some(ViewVisual::Block) => {
                if i >= s0.0 && i <= e0.0 {
                    let b = cian_core::textops::Block::between(&view.lines, *anchor, (*line, *col));
                    let (from, to) = b.char_range(view.lines.get(i).map(|s| s.as_str()).unwrap_or(""));
                    (to > from).then(|| (from, to - 1))
                } else {
                    None
                }
            }
            Some(ViewVisual::Char) => {
                // Where the two grammars part company. vi's caret sits *on* a
                // character and its selection includes it; a notepad caret
                // sits *between* two and the selection stops short of the one
                // it is in front of. Drawn the way it will be deleted, or the
                // highlight promises a character the next keystroke does not
                // take. See `delete_viewer_selection`.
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
    };

    let rows: Vec<Line> = visible
        .iter()
        .skip(top_v)
        .take(body_h)
        .map(|i| (*i, &view.lines[*i]))
        .map(|(i, l)| {
            // The buffer keeps real tabs; the screen cannot show one. Each
            // buffer character is drawn as whatever it looks like — a tab as
            // the spaces up to the next stop — while every column reckoning
            // below (the cursor, the selection, the highlighter, a search hit)
            // stays in buffer characters. Expanding the string first, as this
            // used to, meant the file was saved back with its tabs already
            // spent.
            let marks = show_ws && !*preview;
            let trail_from = if marks {
                l.chars().count() - l.chars().rev().take_while(|c| *c == ' ').count()
            } else {
                usize::MAX
            };
            // `w` is how many columns this character will take, worked out by
            // the same function the block selection and the mouse use.
            let shown = |j: usize, ch: char, w: usize| -> String {
                match ch {
                    '\t' if marks => format!("→{}", " ".repeat(w.saturating_sub(1))),
                    '\t' => " ".repeat(w),
                    // An ideographic space is the one that breaks YAML and
                    // shell scripts while looking exactly like nothing.
                    '\u{3000}' if marks => "□".to_string(),
                    // Only the *trailing* half-width spaces. Dotting every
                    // gap between words makes prose unreadable, and the ones
                    // that matter — the invisible difference between a line
                    // that ends cleanly and one that does not — are at the end.
                    ' ' if j >= trail_from => "·".to_string(),
                    other => other.to_string(),
                }
            };
            // Take buffer characters until their *drawn* width fills the row,
            // starting from the first one past the columns scrolled off to
            // the left. `first` is kept because everything below indexes by
            // buffer character — the cursor, the selection, the highlighter —
            // and those indices do not move when the view does.
            let mut chars: Vec<char> = Vec::new();
            let mut first = 0usize;
            let mut drawn = 0usize;
            for (j, ch) in l.chars().enumerate() {
                let w = cian_core::textops::char_cols(ch, drawn);
                // Off to the left: counted for the tab stops, not drawn. A
                // character straddling the edge is left out rather than
                // sliced, since half of a wide one is not a character.
                if drawn + w <= hscroll {
                    drawn += w;
                    first = j + 1;
                    continue;
                }
                if drawn + w > hscroll + avail {
                    break;
                }
                drawn += w;
                chars.push(ch);
            }
            let len = l.chars().count();
            let sel = sel_cols(i, len);
            // While hex-editing, `col` holds a nibble index (0..32); map it to
            // the dump's on-screen column: offset(8) + 2 spaces, 3 cells per
            // byte, one extra gap after byte 8.
            let cur = if i == *line {
                if *editing && view.kind == cian_core::viewer::ViewKind::Binary {
                    let nib = (*col).min(31);
                    let byte = nib / 2;
                    Some(10 + byte * 3 + usize::from(byte >= 8) + nib % 2)
                } else {
                    Some(*col)
                }
            } else {
                None
            };
            let matches = match_cols(l);
            // The line the cursor is on, and the column it is in, tinted so
            // both can be followed across a wide record without a finger on
            // the screen. Underneath everything that says more than "you are
            // here" — a selection, a search hit, the cursor itself.
            let cross_line = ruler && !*preview && i == *line;
            let cell_style = |j: usize| -> Style {
                // Priority: cursor over selection over a search match; the
                // resting style is the Markdown colour in preview, else plain.
                if cur == Some(j) {
                    // Exactly as built: the page's two colours swapped. Putting
                    // the body colour back on top of it made the character the
                    // same near-black as the block behind it — a solid square
                    // with the letter painted out inside.
                    cursor_style
                } else if sel.map(|(a, b)| j >= a && j <= b).unwrap_or(false) {
                    sel_bg.fg(text_fg)
                } else if matches.iter().any(|(a, b)| j >= *a && j <= *b) {
                    search_bg
                } else if *preview {
                    md_styles.get(i).and_then(|s| s.get(j)).copied().unwrap_or_default()
                } else if !*editing && !hl.is_empty() {
                    let base = hl
                        .get(i)
                        .and_then(|s| s.get(j))
                        .copied()
                        .unwrap_or(Style::default().fg(text_fg));
                    cross(base, cross_line)
                } else {
                    cross(Style::default().fg(text_fg), cross_line)
                }
            };
            // Build the body char-by-char, merging same-styled runs.
            let mut spans: Vec<Span> = Vec::new();
            if show_blame {
                // "hash author……" per line, dimmed; a run of the same commit
                // reads as one block.
                let (hash, who) = blame
                    .get(i)
                    .map(|b| (b.hash.as_str(), b.author.as_str()))
                    .unwrap_or(("", ""));
                // 桁で切る。`chars().take(11)` は日本語の作者名を11**字**
                // 取るので、11桁のつもりの欄が22桁になり、その行だけ本文が
                // 右へ流れていた。
                let who: String = truncate(who, 11);
                let same_as_prev = i > 0 && blame.get(i - 1).map(|p| p.hash.as_str()) == Some(hash);
                let (shown_hash, shown_who) = if same_as_prev {
                    (String::new(), String::new()) // repeat block: leave blank
                } else {
                    (hash.to_string(), who)
                };
                spans.push(Span::styled(
                    format!("{:<7} {} ", shown_hash, pad_to(&shown_who, 11)),
                    Style::default().fg(dim_text(surface())),
                ));
            }
            if numbered {
                // The line number, then a 1-column separator that doubles as
                // the git change bar (green added / amber modified / red for
                // a deletion just above). Keeping the width fixed means the
                // mouse column mapping is unaffected.
                spans.push(Span::styled(
                    format!("{:>w$}", i + 1, w = gutter.saturating_sub(1 + fold_col)),
                    Style::default().fg(dim_text(surface())),
                ));
                // A heading with something under it says so, and says whether
                // it is open. The marker is also the click target.
                if fold_col == 1 {
                    let sh = shape.as_deref();
                    let foldable = sh.is_some_and(|s| s.extent_at(i, view.lines.len()).is_some());
                    let shut = foldable && sh.is_some_and(|s| s.folds.contains(&i));
                    spans.push(Span::styled(
                        if !foldable { " " } else if shut { "▸" } else { "▾" },
                        Style::default().fg(if shut { theme().accent } else { Color::Rgb(110, 110, 135) }),
                    ));
                }
                // The 1-column separator (previously a plain space) is the
                // change bar.
                // A live comparison takes this column while it is running: it
                // is the more urgent of the two answers, and they are both
                // "how does this line differ from something".
                let (bar, bar_c) = match diff_marks.get(i) {
                    Some(cian_core::diff::Mark::Changed) => ("▌", fit_to_surface(Color::Rgb(240, 210, 120))),
                    Some(cian_core::diff::Mark::Only) => ("▌", fit_to_surface(Color::Rgb(130, 205, 150))),
                    _ => match git_lines.get(&i) {
                        Some(cian_core::git::LineChange::Added) => ("▏", fit_to_surface(Color::Rgb(130, 205, 150))),
                        Some(cian_core::git::LineChange::Modified) => ("▏", fit_to_surface(Color::Rgb(240, 210, 120))),
                        Some(cian_core::git::LineChange::DeletedBefore) => ("▁", fit_to_surface(Color::Rgb(230, 120, 120))),
                        None => (" ", Color::Reset),
                    },
                };
                spans.push(Span::styled(bar.to_string(), Style::default().fg(bar_c)));
            }
            let mut run = String::new();
            let mut run_style = cell_style(first);
            // The *absolute* drawn column, so a tab lands on its own stop
            // whatever has scrolled past.
            let mut at = hscroll;
            for (k, ch) in chars.iter().enumerate() {
                let j = first + k;
                let st = cell_style(j);
                if st != run_style && !run.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut run), run_style));
                }
                run_style = st;
                let w = cian_core::textops::char_cols(*ch, at);
                let text = shown(j, *ch, w);
                at += w;
                run.push_str(&text);
            }
            if !run.is_empty() {
                spans.push(Span::styled(run, run_style));
            }
            // The cursor can sit just past the last char (empty line, or end
            // of line): show it as a reversed space so it stays visible.
            if cur == Some(len) && at >= hscroll {
                spans.push(Span::styled(" ".to_string(), cursor_style));
            }
            // A tint that stops where the text stops is not a line highlight;
            // it is a highlight on some words. Carry it to the edge.
            if cross_line {
                let used = (at - hscroll) + usize::from(cur == Some(len));
                if used < avail {
                    spans.push(Span::styled(
                        " ".repeat(avail - used),
                        cross(Style::default(), true),
                    ));
                }
            }
            // With the marks on, the line ending is drawn too, and the two
            // kinds look different — which is the point. A file that is CRLF
            // except for three lines is not something a badge in the title can
            // tell you, and it is exactly the file that causes trouble.
            if marks && len == l.chars().count() {
                spans.push(Span::styled(
                    match view.eol {
                        // One glyph each, the way Sakura draws them: a bent
                        // arrow for a carriage return, a straight one for a
                        // line feed. Two glyphs for CRLF said the same thing
                        // twice and cost a column.
                        cian_core::viewer::Eol::Crlf => "↵",
                        cian_core::viewer::Eol::Cr => "←",
                        cian_core::viewer::Eol::Lf => "↓",
                    },
                    Style::default().fg(text_tone(theme().file.directory, surface())),
                ));
            }
            Line::from(spans)
        })
        .collect();
    let top = inner.y + u16::from(show_ruler);
    let body_area = Rect::new(inner.x, top, inner.width, body_h as u16);
    f.render_widget(Paragraph::new(rows), body_area);
    // How much of the file this is: down the right border, and — when a line
    // runs past the edge — along the bottom one. Both sit *on* the frame, so
    // they cost no text, and both are only drawn when there is something off
    // screen to report.
    let bar = Style::default().fg(if active { theme().accent } else { theme().border });
    let track = Style::default().fg(theme().border);
    if visible.len() > body_h {
        vtracks.push(crate::ScrollTrack {
            rect: Rect::new(area.x + area.width.saturating_sub(1), top, 1, body_h as u16),
            what: crate::ScrollWhat::ViewerRows,
            total: visible.len(),
            shown: body_h,
        });
        f.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .thumb_symbol("┃")
                .thumb_style(bar)
                .track_symbol(Some("│"))
                .track_style(track)
                .begin_symbol(None)
                .end_symbol(None),
            Rect::new(area.x + area.width.saturating_sub(1), top, 1, body_h as u16),
            &mut ScrollbarState::new(visible.len().saturating_sub(body_h)).position(top_v),
        );
    }
    // The widest line in view, which is what the bar has to describe: the
    // whole file's widest would jump about as the view moves through it, and
    // measuring every line of a large file on every frame is not free.
    let widest = visible
        .iter()
        .skip(top_v)
        .take(body_h)
        .filter_map(|i| view.lines.get(*i))
        .map(|l| cian_core::textops::col_span(l, usize::MAX).1)
        .max()
        .unwrap_or(0);
    if widest > avail && avail > 0 {
        let w = avail.min(u16::MAX as usize) as u16;
        vtracks.push(crate::ScrollTrack {
            rect: Rect::new(inner.x + gutter as u16, area.y + area.height.saturating_sub(1), w, 1),
            what: crate::ScrollWhat::ViewerCols,
            total: widest,
            shown: avail,
        });
        f.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::HorizontalBottom)
                .thumb_symbol("━")
                .thumb_style(bar)
                .track_symbol(Some("─"))
                .track_style(track)
                .begin_symbol(None)
                .end_symbol(None),
            Rect::new(
                inner.x + gutter as u16,
                area.y + area.height.saturating_sub(1),
                w,
                1,
            ),
            &mut ScrollbarState::new(widest.saturating_sub(avail)).position(hscroll),
        );
    }
    if show_ruler {
        // A scale over the text, starting where the text starts: every tenth
        // column numbered, every fifth marked. Counting characters by eye is
        // exactly what it is here to stop.
        let mut scale = String::with_capacity(avail);
        while scale.chars().count() < avail {
            let c = scale.chars().count() + 1; // 1-based, as the corner reads
            scale.push(match c {
                _ if c % 10 == 0 => char::from_digit((c / 10 % 10) as u32, 10).unwrap_or('|'),
                _ if c % 5 == 0 => '+',
                _ => '·',
            });
        }
        // Split by characters, not bytes: the scale is made of `·`, which is
        // two bytes wide, so a column number used as a byte offset lands
        // inside one and takes the program with it.
        let marks: Vec<char> = scale.chars().collect();
        // The scale counts *display* columns, so the mark has to be where the
        // cursor is drawn rather than how many characters precede it. On a
        // line of Japanese those are different numbers, and the ruler was
        // pointing at neither the right column nor a useful one.
        let cur = cur_col.min(marks.len().saturating_sub(1));
        let before: String = marks[..cur.min(marks.len())].iter().collect();
        let at: String = marks.get(cur).into_iter().collect();
        let after: String = marks[(cur + 1).min(marks.len())..].iter().collect();
        let dim = Style::default().fg(dim_text(surface()));
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(" ".repeat(gutter), dim),
                Span::styled(before, dim),
                // Where the cursor is, in the scale as well as in the text.
                Span::styled(at, Style::default().fg(readable_on(mode_color)).bg(mode_color)),
                Span::styled(after, dim),
            ])),
            Rect::new(inner.x, inner.y, inner.width, 1),
        );
    }
    if outline_w > 0 {
        if let Some(sh) = shape.as_deref() {
            draw_outline_column(
                f,
                Rect::new(whole.x, whole.y, outline_w.saturating_sub(1), body_h as u16),
                &sh.items,
                src_line(md_map, *line),
            );
        }
    }
    let pos = match max_scroll {
        0 => "all".to_string(),
        m => format!("{}%", *scroll * 100 / m),
    };
    // While editing, the footer shows the editor keys; otherwise the usual
    // hints. What is being *typed* is not a hint and does not take their row —
    // see `prompt` below.
    let ed = if *editable { tr(lang, " i edit ", " i 編集 ") } else { " " };
    // The `:` / `/` / block prompt, when one is open. It gets a line of its
    // own directly above the hints, the way `:` and `/` do in the file panes:
    // painting over the hints made the two halves of cian behave differently
    // at the very moment the keyboard has been handed somewhere new.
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
    let footer = if *editing {
        tr(lang,
            " EDIT. type to insert   Ctrl+S save   Esc leave   Shift+Q discard ",
            " 編集中。入力で挿入   Ctrl+S 保存   Esc 終了   Shift+Q 破棄 ").to_string()
    } else if let Some(w) = sub_walk {
        // The decision prompt names the change and the progress, so neither
        // has to be held in the head while answering. This one is answered
        // with single keys, not typed into, so it stays on the hint row.
        let h = &w.hits[w.idx.min(w.hits.len().saturating_sub(1))];
        let shorten = |s: &str| truncate(s, 24);
        format!(
            "{}  {} → {}   [{}/{}]",
            tr(lang, " replace?  y yes   n no   a all   q stop ", " 置換?  y はい   n いいえ   a 残り全部   q 中止 "),
            shorten(&h.from),
            shorten(&h.to),
            w.idx + 1,
            w.hits.len(),
        )
    } else {
        {
            {
                let mmd = source.iter().any(|l| {
                    let t = l.trim_start();
                    (t.starts_with("```") || t.starts_with("~~~"))
                        && t.trim_start_matches(['`', '~']).trim().eq_ignore_ascii_case("mermaid")
                });
                // `]]` and `[[` only mean something when the file has a shape,
                // and folding only in the source; offering either otherwise is
                // a hint that answers a question nobody can ask.
                let has_shape = shape.as_deref().is_some_and(|s| !s.items.is_empty());
                let shape_hint = match (has_shape, *preview) {
                    (false, _) => "",
                    (true, true) => tr(lang, " ]] [[ section ", " ]] [[ 見出し "),
                    (true, false) => tr(lang, " ]] [[ section  Space fold  zA all ", " ]] [[ 見出し  Space 折りたたみ  zA 全部 "),
                };
                // `r` only means something once there is something to replace.
                let after_find = if find_query.is_some() {
                    tr(lang, " r replace ", " r 置換 ")
                } else {
                    ""
                };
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
        }
    };
    // Messages the panel raises — "copied", "saved", "nothing to fold here" —
    // go to cian's own status line along the bottom of the window, where
    // every other message in the program appears. They used to take this
    // footer, and docked there is no footer to take: the line was drawn over
    // the *text*, without clearing it, so "copied" appeared with a couple of
    // the file's own characters trailing after it.
    let footer_style =
        Style::default().fg(readable_on(mode_color)).bg(mode_color).add_modifier(Modifier::BOLD);
    let last_row = inner.y + inner.height.saturating_sub(1);
    if !docked {
        f.render_widget(
            Paragraph::new(truncate(&footer, inner.width as usize)).style(footer_style),
            Rect::new(inner.x, last_row, inner.width, 1),
        );
    }
    // The prompt sits on the row above, in the file panes' prompt colours, so
    // the hints it used to cover stay readable while something is being typed.
    // Docked, it goes to the window's prompt line instead — the one `:` and
    // `/` already use in the panes — so everything typed at cian is typed in
    // the same place.
    if let Some(text) = prompt.filter(|_| !docked) {
        if inner.height >= 2 {
            f.render_widget(
                Paragraph::new(truncate(&text, inner.width as usize)).style(prompt_style()),
                Rect::new(inner.x, last_row - 1, inner.width, 1),
            );
        }
    }
    (tab_rects, close_rect)
}
