//! マニュアル・コンテキストメニュー・SSH・スニペット・検索の結果などの一覧を描く。

use super::*;

/// The manual is taller than any terminal, so it renders as a scrolling
/// viewport rather than the fixed block the other popups use.
pub(super) fn draw_manual(f: &mut Frame, area: Rect, popup: &mut Popup, lang: Lang) {
    let Popup::Manual { lines, scroll } = popup else { return };
    // 70 cut a third of the entries in half: the widest is 122 cells, and the
    // Japanese descriptions are two cells a character. Wide enough for almost
    // all of them, and the rest wrap.
    draw_scrolling_text(f, area, lines, scroll, tr(lang, " manual ", " キー一覧 "), 104, lang);
}

/// A read-only report — the manual's viewport with its own title. (It was
/// built for `:ragdebug`, which left with the crmaine bridge; the viewer's
/// own reports use it now.)
pub(super) fn draw_report(f: &mut Frame, area: Rect, popup: &mut Popup, lang: Lang) {
    let Popup::Report { title, lines, scroll, .. } = popup else { return };
    let title = title.clone();
    // Wider than the manual: a report is a table of keys, and a truncated row
    // is a row that has to be guessed at.
    draw_scrolling_text(f, area, lines, scroll, &title, 92, lang);
}

/// The scrolling viewport both of the above share: a bordered block whose body
/// is `lines` from `scroll`, with a percentage in the frame and the scroll keys
/// along the bottom. `scroll` is clamped here, which also normalises an
/// over-scrolled offset from the key handler.
pub(super) fn draw_scrolling_text(
    f: &mut Frame,
    area: Rect,
    lines: &[String],
    scroll: &mut usize,
    title: &str,
    max_w: u16,
    lang: Lang,
) {
    let height = area.height.saturating_sub(2).max(6);
    let width: u16 = max_w.min(area.width.saturating_sub(2));
    let rect = centered_rect(width, height, area);
    let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
    let view_h = inner.height.saturating_sub(1) as usize;

    // Wrapped, not cut. This viewport used to truncate every line that reached
    // the edge, which in a narrow terminal is most of the manual — and a key
    // list whose descriptions end in `…` is a key list you have to guess at.
    // The continuations line up under the description so an entry that took
    // two rows still reads as one entry.
    let lines: Vec<String> =
        lines.iter().flat_map(|l| crate::util::wrap_hanging(l, inner.width as usize)).collect();

    // Clamp so the last page sits flush with the bottom; this also
    // normalises an over-scrolled offset from the key handler.
    let max_scroll = lines.len().saturating_sub(view_h);
    *scroll = (*scroll).min(max_scroll);
    let offset = *scroll;

    clear_popup(f, rect);
    let pos = match (offset * 100).checked_div(max_scroll) {
        Some(pct) => format!(" {}% ", pct),
        // Everything fits; there is nothing to scroll.
        None => " all ".to_string(),
    };
    // The dialog's own surface. Without this the manual and the reports were
    // the one thing on screen the theme did not reach: `Clear` leaves the
    // cells at the terminal's own colours, which is a dark box on a light
    // theme and a stranger's colours on any of them.
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(accent_on_popup())
        .style(popup_style())
        .title(title.to_string())
        .title_bottom(pos);
    f.render_widget(block, rect);

    // Every row already fits, so nothing here can cut a 全角 character in half
    // — which used to leave the second cell as one nobody wrote, drawn as a
    // stray reversed block at the end of exactly the lines long enough to
    // reach the edge.
    let body: Vec<Line> = lines
        .iter()
        .skip(offset)
        .take(view_h)
        .map(|l| Line::from(l.clone()))
        .collect();
    let body_area = Rect::new(inner.x, inner.y, inner.width, view_h as u16);
    f.render_widget(
        Paragraph::new(body)
            .style(popup_style()),
        body_area,
    );

    let footer_area =
        footer_row(inner);
    let footer_text = match lang {
        Lang::En => " j/k scroll  u/d page  g/G  Esc close ",
        Lang::Ja => " j/k スクロール  u/d ページ  g/G  Esc 閉じる ",
    };
    let footer = Paragraph::new(footer_text).style(
        accent_bar(),
    );
    f.render_widget(footer, footer_area);
}

/// The context menu is anchored at the pointer rather than centred, so it
/// sizes and positions itself.
pub(super) fn draw_context_menu(f: &mut Frame, area: Rect, popup: &mut Popup, menu_lang: Lang) {
    let Popup::ContextMenu { items, cursor, at } = popup else { return };
    // The context menu follows `menu_lang` (which may differ from the rest
    // of the UI) so it can be pinned to Japanese on an English interface.
    let lang = menu_lang;
    let (name_w, hint_w) = menu_dims(items, lang);
    let rect = context_menu_rect(items, *at, area, lang);

    clear_popup(f, rect);
    // Follow the theme's own surface (light on a light theme) with readable
    // text, rather than the always-dark popup background.
    let surf = surface();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(Style::default().fg(text_tone(theme().accent, theme().popup_bg)))
        .style(Style::default().bg(surf));
    let inner = rect.inner(Margin { vertical: 1, horizontal: 1 });
    f.render_widget(block, rect);

    let rows: Vec<Line> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            let sel = i == *cursor;
            let style = if sel {
                Style::default().bg(theme().selected_bg).fg(readable_on(theme().selected_bg)).add_modifier(Modifier::BOLD)
            } else {
                Style::default().bg(surf).fg(readable_on(surf))
            };
            // "▸ name … (hint)": name left-aligned, hint right-aligned in a
            // shared column, with even 2-cell gutters on both sides.
            let (name, hint) = menu_label_parts(item.label(lang));
            let marker = if sel { "▸ " } else { "  " };
            let body = if hint_w > 0 {
                format!("{}{}  {}  ", marker, pad_to(name, name_w), pad_left(hint, hint_w))
            } else {
                format!("{}{}  ", marker, pad_to(name, name_w))
            };
            Line::from(Span::styled(body, style))
        })
        .collect();
    f.render_widget(Paragraph::new(rows), inner);
}

/// The two lines every filterable list opens with: what has been typed, and
/// "(no match)" when it has ruled everything out.
/// Everything inside a popup's frame except the footer row.
pub(super) fn body_rows(inner: Rect) -> Rect {
    Rect::new(inner.x, inner.y, inner.width, inner.height.saturating_sub(1))
}

/// The last row inside a popup's frame — where its key hints go. Written out
/// twenty-two times, and off by one in the twenty-third is a footer drawn over
/// the last line of the body.
pub(super) fn footer_row(inner: Rect) -> Rect {
    Rect::new(inner.x, inner.y + inner.height.saturating_sub(1), inner.width, 1)
}

pub(super) fn filter_head(filter: &str, empty: bool) -> Vec<Line<'static>> {
    let mut lines = vec![Line::from(Span::styled(format!("/{filter}_"), accent_on_popup()))];
    if empty {
        lines.push(Line::from(Span::styled(
            "  (no match)",
            Style::default().fg(muted_on(theme().popup_bg)),
        )));
    }
    lines
}

/// One row of such a list: the accent when the cursor is on it, plain text
/// otherwise.
pub(super) fn row_style(selected: bool) -> Style {
    if selected {
        accent_on_popup()
    } else {
        Style::default().fg(readable_on(theme().popup_bg))
    }
}

pub(super) fn draw_ssh_hosts(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    hosts: &[cian_lua::SshHost],
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::SshHosts { cursor, filter } = popup else { return };
    let needle = filter.to_lowercase();
    let matches: Vec<&cian_lua::SshHost> = hosts
        .iter()
        .filter(|h| {
            needle.is_empty()
                || h.name.to_lowercase().contains(&needle)
                || h.host.to_lowercase().contains(&needle)
        })
        .collect();
    let w = 56u16.min(area.width);
    let h = (matches.len() as u16 + 5).min(area.height.saturating_sub(2)).max(6);
    let footer = tr(lang, " Enter=select  F2=type by hand  Esc ", " Enter=選択  F2=手入力  Esc ");
    let inner = popup_frame(f, area, w, h, tr(lang, " ssh host ", " SSH ホスト "), footer);

    let mut lines = filter_head(filter, matches.is_empty());
    for (i, hst) in matches.iter().enumerate() {
        let sel = i == *cursor;
        let style = row_style(sel);
        let users = if hst.users.len() == 1 {
            hst.users[0].name.clone()
        } else {
            format!("{} users", hst.users.len())
        };
        lines.push(Line::from(vec![
            Span::styled(format!("{}{}", if sel { "▸ " } else { "  " }, pad_to(&hst.name, 16)), style),
            Span::styled(
                format!("{} {}", pad_to(&hst.host, 22), users),
                Style::default().fg(muted_on(theme().popup_bg)),
            ),
        ]));
        // Row 0 is the filter line, so host `i` sits one below it.
        push_row_zone(zones, inner, inner.y + 1 + i as u16, i);
    }
    let body_area = body_rows(inner);
    f.render_widget(Paragraph::new(lines), body_area);
    let footer_area =
        footer_row(inner);
    f.render_widget(
        Paragraph::new(tr(lang, " type to filter  ↑↓ select  Enter next  Esc cancel ", " フィルタ  ↑↓ 選択  Enter 次へ  Esc 取消 ")).style(
            accent_bar(),
        ),
        footer_area,
    );
}

pub(super) fn draw_snippets(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    snippets: &[cian_lua::Snippet],
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::Snippets { cursor, filter } = popup else { return };
    let needle = filter.to_lowercase();
    let matches: Vec<&cian_lua::Snippet> = snippets
        .iter()
        .filter(|s| {
            needle.is_empty()
                || s.name.to_lowercase().contains(&needle)
                || s.cmd.to_lowercase().contains(&needle)
        })
        .collect();
    let w = 64u16.min(area.width);
    let h = (matches.len() as u16 + 5).min(area.height.saturating_sub(2)).max(6);
    let inner = popup_frame(f, area, w, h, tr(lang, " snippets → shell ", " スニペット → シェル "), "");

    let mut lines = filter_head(filter, matches.is_empty());
    for (i, s) in matches.iter().enumerate() {
        let sel = i == *cursor;
        let style = row_style(sel);
        // A tag shows what will happen: run, type-only, or confirm-first.
        let tag = if s.confirm { "?" } else if s.enter { "↵" } else { "…" };
        lines.push(Line::from(vec![
            Span::styled(format!("{}{} ", if sel { "▸ " } else { "  " }, tag), style),
            Span::styled(pad_to(&truncate(&s.name, 20), 20), style),
            Span::styled(
                format!("  {}", truncate(&s.cmd, (inner.width as usize).saturating_sub(26))),
                Style::default().fg(muted_on(theme().popup_bg)),
            ),
        ]));
        push_row_zone(zones, inner, inner.y + 1 + i as u16, i);
    }
    let body_area = body_rows(inner);
    f.render_widget(Paragraph::new(lines), body_area);
    let footer_area =
        footer_row(inner);
    f.render_widget(
        Paragraph::new(tr(lang, " type to filter  ↑↓ select  Enter send  Esc cancel ", " フィルタ  ↑↓ 選択  Enter 送信  Esc 取消 ")).style(
            accent_bar(),
        ),
        footer_area,
    );
}

pub(super) fn draw_remote_browser(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::RemoteBrowser { label, cwd, entries, cursor, scroll, marked, loading, purpose } = popup else { return };
    let uploading = *purpose == BrowsePurpose::Upload;
    let th = theme();
    let w = 70u16.min(area.width);
    let h = area.height.saturating_sub(4).clamp(8, 30);
    let title = if uploading {
        format!(" upload → {}  :  {} ", label, cwd)
    } else {
        format!(" download ← {}  :  {} ", label, cwd)
    };
    let footer = if uploading {
        tr(
            lang,
            " Enter=open  -=up  PgUp/PgDn  u=upload here  Esc ",
            " Enter=開く  -=上  PgUp/PgDn  u=ここへアップロード  Esc ",
        )
    } else {
        tr(
            lang,
            " Enter=open/mark  Space=mark  -=up  PgUp/PgDn  d=download  Esc ",
            " Enter=開く/選択  Space=選択  -=上  PgUp/PgDn  d=ダウンロード  Esc ",
        )
    };
    let inner = popup_frame(f, area, w, h, title, footer);
    let view_h = inner.height as usize;
    if *loading {
        f.render_widget(
            Paragraph::new(tr(lang, "  …listing", "  …取得中"))
                .style(Style::default().fg(muted_on(theme().popup_bg)).add_modifier(Modifier::ITALIC)),
            inner,
        );
        return;
    }
    // The window follows the cursor, and the arithmetic has to say so: this
    // took the *smaller* of where it was and where the cursor needs it, which
    // for a cursor walking downwards is always where it already was. So the
    // listing never scrolled: everything past the first screenful of a server
    // directory could be walked onto and not seen. The panes have had the right
    // version of this all along — one line, and now one owner.
    *scroll = clamp_list_scroll(*scroll, *cursor, view_h, entries.len());
    let mut lines: Vec<Line> = Vec::new();
    if entries.is_empty() {
        lines.push(Line::from(Span::styled("  (empty)", Style::default().fg(muted_on(theme().popup_bg)))));
    }
    // How much listing there is, and where in it this screen sits. A server
    // directory is the one listing whose length is a surprise — you cannot see
    // the folder to guess — so it says so rather than leaving the reader to
    // find out by walking off the end.
    if entries.len() > view_h {
        let bar = Rect::new(inner.x + inner.width.saturating_sub(1), inner.y, 1, inner.height);
        f.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .thumb_symbol("█")
                .thumb_style(Style::default().fg(text_tone(th.accent, th.popup_bg)))
                .track_symbol(Some("│"))
                .track_style(Style::default().fg(th.border))
                .begin_symbol(None)
                .end_symbol(None),
            bar,
            &mut ScrollbarState::new(entries.len().saturating_sub(view_h)).position(*scroll),
        );
    }
    for (i, e) in entries.iter().enumerate().skip(*scroll).take(view_h) {
        let sel = i == *cursor;
        let checked = marked.contains(&e.name);
        let mark = if checked { "◉ " } else if sel { "▸ " } else { "  " };
        let (icon, name_c) = if e.is_dir {
            ("▸ ", th.file.directory)
        } else {
            ("  ", th.file.plain)
        };
        let size = if e.is_dir { String::new() } else { cian_core::disk::human_size(e.size) };
        // Base fg per row; the selected row also gets a full-width background
        // below so it reads as the focused row, like the file panes.
        let base = if sel {
            Style::default().fg(th.accent).add_modifier(Modifier::BOLD)
        } else if checked {
            Style::default().fg(text_tone(Color::Rgb(130, 205, 150), theme().popup_bg))
        } else {
            Style::default().fg(name_c)
        };
        let mut line = Line::from(vec![
            Span::styled(format!("{}{}", mark, icon), base),
            Span::styled(pad_to(&truncate(&e.name, 40), 40), base),
            Span::styled(format!("{:>10}", size), Style::default().fg(th.dim)),
        ]);
        if sel {
            line = line.style(Style::default().bg(th.selected_bg));
        }
        lines.push(line);
        push_row_zone(zones, inner, inner.y + (i - *scroll) as u16, i);
    }
    // Paint the selected row's background across the full inner width first,
    // then the text on top (the spans carry no bg, so it shows through).
    if !entries.is_empty() && *cursor >= *scroll {
        let sel_y = inner.y + (*cursor - *scroll) as u16;
        if sel_y < inner.y + inner.height {
            f.render_widget(
                Block::default().style(Style::default().bg(th.selected_bg)),
                Rect::new(inner.x, sel_y, inner.width, 1),
            );
        }
    }
    f.render_widget(Paragraph::new(lines), inner);
}

pub(super) fn draw_local_dest(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::LocalDest { files, cursor } = popup else { return };
    let opts_len = 4usize;
    let w = 56u16.min(area.width);
    let h = (opts_len as u16 + 4).min(area.height);
    let inner = popup_frame(f, area, w, h, format!(" download {} file(s) to… ", files.len()), "");
    // Labels only; the actual dirs are resolved when a row is chosen.
    let labels = [
        tr(lang, "Left pane", "左ペイン"),
        tr(lang, "Right pane", "右ペイン"),
        tr(lang, "Desktop", "デスクトップ"),
        tr(lang, "Type a path…", "パスを入力…"),
    ];
    let rows: Vec<Line> = labels
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let sel = i == *cursor;
            let style = if sel {
                accent_on_popup()
            } else {
                Style::default().fg(readable_on(theme().popup_bg))
            };
            push_row_zone(zones, inner, inner.y + i as u16, i);
            Line::from(Span::styled(format!("{}{}", if sel { "▸ " } else { "  " }, l), style))
        })
        .collect();
    f.render_widget(Paragraph::new(rows), inner);
}

pub(super) fn draw_ssh_users(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    hosts: &[cian_lua::SshHost],
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::SshUsers { host, cursor } = popup else { return };
    let Some(hst) = hosts.get(*host) else { return };
    let w = 40u16.min(area.width);
    let h = (hst.users.len() as u16 + 4).min(area.height.saturating_sub(2)).max(6);
    let inner = popup_frame(f, area, w, h, format!(" {} — {} ", tr(lang, "ssh", "SSH"), hst.name), "");

    let lines: Vec<Line> = hst
        .users
        .iter()
        .enumerate()
        .map(|(i, u)| {
            let sel = i == *cursor;
            let style = if sel {
                accent_on_popup()
            } else {
                Style::default().fg(readable_on(theme().popup_bg))
            };
            // A key marks logins that will authenticate without typing.
            let mark = if u.has_secret() { "  ◆" } else { "" };
            Line::from(Span::styled(
                format!("{}{}@{}{}", if sel { "▸ " } else { "  " }, u.name, hst.host, mark),
                style,
            ))
        })
        .collect();
    for i in 0..hst.users.len() {
        push_row_zone(zones, inner, inner.y + i as u16, i);
    }
    let body_area = body_rows(inner);
    f.render_widget(Paragraph::new(lines), body_area);
    let footer_area =
        footer_row(inner);
    f.render_widget(
        Paragraph::new(tr(lang, " Enter connect   Esc back ", " Enter 接続   Esc 戻る ")).style(
            accent_bar(),
        ),
        footer_area,
    );
}

/// The grep-replace preview: every line that would change, before / after,
/// with a checkbox. Unchecked rows are dimmed rather than hidden — the point
/// of the list is to see what you decided *not* to do as well as what you did.
pub(super) fn draw_grep_replace(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::GrepReplace(plan) = popup else { return };
    let w = 110u16.min(area.width.saturating_sub(2));
    let h = area.height.saturating_sub(4).max(8);
    let picked = plan.changes.iter().filter(|c| c.picked).count();
    let files = {
        let mut seen: Vec<&std::path::Path> = Vec::new();
        for c in plan.changes.iter().filter(|c| c.picked) {
            if !seen.contains(&c.path.as_path()) {
                seen.push(c.path.as_path());
            }
        }
        seen.len()
    };
    let title = format!(
        " replace  {}  —  {}/{} line(s) in {} file(s) ",
        plan.what,
        picked,
        plan.changes.len(),
        files
    );
    let inner = popup_frame(f, area, w, h, truncate_middle(&title, w.saturating_sub(4) as usize), "");

    // Bottom-up: the hint bar, the "before" text of the line under the cursor,
    // and — when there is one — a note about files that could not be read,
    // because a silently ignored file is the thing most likely to be mistaken
    // for "already correct".
    let note = (!plan.skipped.is_empty()) as u16;
    let body_h = inner.height.saturating_sub(2 + note) as usize;
    if plan.cursor < plan.scroll {
        plan.scroll = plan.cursor;
    } else if body_h > 0 && plan.cursor >= plan.scroll + body_h {
        plan.scroll = plan.cursor + 1 - body_h;
    }

    let dim = Color::Rgb(120, 120, 140);
    let mut last_file: Option<&std::path::Path> = None;
    if plan.scroll > 0 {
        last_file = plan.changes.get(plan.scroll - 1).map(|c| c.path.as_path());
    }
    for (row, (i, c)) in plan.changes.iter().enumerate().skip(plan.scroll).take(body_h).enumerate() {
        let sel = i == plan.cursor;
        let y = inner.y + row as u16;
        let line_area = Rect::new(inner.x, y, inner.width, 1);
        push_row_zone(zones, inner, y, i);
        if sel {
            f.render_widget(
                Block::default().style(Style::default().bg(theme().selected_bg)),
                line_area,
            );
        }
        let base = if sel { Style::default().bg(theme().selected_bg) } else { Style::default() };
        // The file name is printed once per run of lines from that file: with
        // twenty hits in one file, repeating the path twenty times crowds out
        // the text that is actually being decided on.
        let same_file = last_file == Some(c.path.as_path());
        last_file = Some(c.path.as_path());
        let loc = if same_file {
            format!("{:>8}: ", c.line + 1)
        } else {
            format!("{}:{}: ", c.path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(), c.line + 1)
        };
        let mark = if c.picked { "[x] " } else { "[ ] " };
        let loc_w = width(&loc).min(inner.width as usize / 3);
        let rest = (inner.width as usize).saturating_sub(4 + loc_w);
        let text_style = if c.picked {
            base.fg(readable_on(row_bg(sel)))
        } else {
            base.fg(dim).add_modifier(Modifier::CROSSED_OUT)
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(mark, if c.picked { base.fg(text_tone(theme().accent, row_bg(sel))) } else { base.fg(dim) }),
                Span::styled(truncate_middle(&loc, loc_w), base.fg(dim_text(row_bg(sel)))),
                Span::styled(truncate(&crate::util::plain(&c.after.replace('\n', "⏎")), rest), text_style),
            ])),
            line_area,
        );
    }

    // The rows show what each line becomes. The one under the cursor is the
    // one being decided, so show what it is now too — a diff of one, exactly
    // where it is needed and nowhere it is not.
    if let Some(c) = plan.changes.get(plan.cursor) {
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(" now ", Style::default().fg(dim)),
                Span::styled(
                    truncate(&crate::util::plain(&c.before), inner.width.saturating_sub(5) as usize),
                    Style::default().fg(text_tone(theme().file.archive, theme().popup_bg)),
                ),
            ])),
            Rect::new(inner.x, inner.y + inner.height.saturating_sub(2 + note), inner.width, 1),
        );
    }

    if note == 1 {
        let why = plan
            .skipped
            .iter()
            .take(2)
            .map(|s| {
                format!("{} ({})", s.path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default(), s.why)
            })
            .collect::<Vec<_>>()
            .join(", ");
        let more = if plan.skipped.len() > 2 { format!(" +{}", plan.skipped.len() - 2) } else { String::new() };
        f.render_widget(
            Paragraph::new(truncate(
                &format!(" {} not read: {why}{more}", plan.skipped.len()),
                inner.width as usize,
            ))
            .style(Style::default().fg(text_tone(theme().file.code, theme().popup_bg))),
            Rect::new(inner.x, inner.y + inner.height.saturating_sub(2), inner.width, 1),
        );
    }

    f.render_widget(
        Paragraph::new(tr(
            lang,
            " Space=toggle  a=all  f=this file  Enter=write  Esc=cancel ",
            " Space=切替  a=全部  f=このファイル  Enter=書き込み  Esc=取消 ",
        ))
        .style(accent_bar()),
        footer_row(inner),
    );
}

pub(super) fn draw_find_results(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    find: Option<(&str, &str, Option<cian_core::search::Outcome>, cian_core::search::Mode)>,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let accent = popup_accent(popup);
    let Popup::FindResults { hits, cursor, scroll } = popup else { return };
    let w = 96u16.min(area.width.saturating_sub(2));
    let h = area.height.saturating_sub(4).max(8);
    let title = {
        match find {
            Some((query, root, done, mode)) => {
                let verb = match mode {
                    cian_core::search::Mode::Name => "find",
                    cian_core::search::Mode::Content => "grep",
                };
                let state = match done {
                    None => "searching…".to_string(),
                    Some(cian_core::search::Outcome::Complete) => format!("{} found", hits.len()),
                    Some(cian_core::search::Outcome::Cancelled) => {
                        format!("{} found (stopped)", hits.len())
                    }
                    Some(cian_core::search::Outcome::Truncated) => {
                        format!("{} found (too many, stopped)", hits.len())
                    }
                };
                format!(" {} \"{}\" in {} — {} ", verb, query, root, state)
            }
            None => " find ".to_string(),
        }
    };
    let inner = popup_frame_in(
        f,
        area,
        w,
        h,
        truncate_middle(&title, w.saturating_sub(4) as usize),
        "",
        accent,
    );

    let body_h = inner.height.saturating_sub(1) as usize;
    // Keep the cursor on screen as results stream in beneath it.
    keep_in_view(*cursor, scroll, body_h);

    if hits.is_empty() {
        f.render_widget(
            Paragraph::new("(nothing yet)").style(Style::default().fg(muted_on(theme().popup_bg))),
            Rect::new(inner.x, inner.y, inner.width, 1),
        );
    }
    for (row, (i, hit)) in hits.iter().enumerate().skip(*scroll).take(body_h).enumerate() {
        let sel = i == *cursor;
        let y = inner.y + row as u16;
        let line_area = Rect::new(inner.x, y, inner.width, 1);
        push_row_zone(zones, inner, y, i);
        if sel {
            f.render_widget(
                Block::default().style(Style::default().bg(theme().selected_bg)),
                line_area,
            );
        }
        let base = if sel { Style::default().bg(theme().selected_bg) } else { Style::default() };
        // The directory part is context; the name is the answer.
        let rel = hit.rel.display().to_string();
        let (dir, name) = match rel.rfind(std::path::MAIN_SEPARATOR) {
            Some(i) => (rel[..=i].to_string(), rel[i + 1..].to_string()),
            None => (String::new(), rel.clone()),
        };
        let avail = inner.width.saturating_sub(4) as usize;
        let mut spans = vec![Span::styled(if sel { " ▸ " } else { "   " }, base)];
        match &hit.line {
            // A content match: the location is a prefix, the matched text
            // is the answer, so give the text the room and the emphasis.
            Some((n, text)) => {
                let loc = format!("{}:{}  ", rel, n);
                let loc_w = width(&loc).min(avail / 2);
                spans.push(Span::styled(
                    truncate_middle(&loc, loc_w),
                    base.fg(dim_text(row_bg(sel))),
                ));
                spans.push(Span::styled(
                    truncate(&crate::util::plain(text), avail.saturating_sub(loc_w)),
                    base.fg(readable_on(row_bg(sel))),
                ));
            }
            None => {
                spans.push(Span::styled(
                    truncate_middle(&dir, avail.saturating_sub(width(&name))),
                    base.fg(dim_text(row_bg(sel))),
                ));
                spans.push(Span::styled(
                    name.clone(),
                    if hit.is_dir {
                        base.fg(text_tone(FileKind::Directory.color(), row_bg(sel))).add_modifier(Modifier::BOLD)
                    } else {
                        base.fg(readable_on(row_bg(sel)))
                    },
                ));
            }
        }
        f.render_widget(Paragraph::new(Line::from(spans)), line_area);
    }
    f.render_widget(
        Paragraph::new(tr(lang, " Enter=go  r=replace all  p=panelize  j/k=move  Esc=close ", " Enter=移動  r=一括置換  p=ペイン化  j/k=カーソル  Esc=閉じる ")).style(
            accent_bar(),
        ),
        footer_row(inner),
    );
}

pub(super) fn draw_shortcuts(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::Shortcuts { entries, cursor, path } = popup else { return };
    let level = sc_level(entries, path);
    // Wide, because these are paths and URLs; the generic 70-column popup
    // wrapped them across lines, which made the list unreadable.
    let w = 96u16.min(area.width.saturating_sub(2));
    let h = (level.len() as u16 + 5).max(8).min(area.height.saturating_sub(2));
    // Breadcrumb of the current group path in the title.
    let mut crumb = String::new();
    let mut walk: &[Shortcut] = entries;
    for &i in path.iter() {
        if let Some(s) = walk.get(i) {
            crumb.push_str(&format!(" / {}", s.name));
            walk = s.children.as_deref().unwrap_or(&[]);
        }
    }
    let title = format!("{}{} ", tr(lang, " shortcuts", " ショートカット"), crumb);
    let inner = popup_frame(f, area, w, h, title, "");

    let body_h = inner.height.saturating_sub(1);
    let footer_area =
        footer_row(inner);

    if level.is_empty() {
        let hint = vec![
            Line::from(Span::styled(
                tr(lang, "(empty)", "（空）"),
                Style::default().fg(muted_on(theme().popup_bg)),
            )),
            Line::from(""),
            Line::from(tr(lang, "a = add a shortcut,  A = add a folder", "a = ショートカット追加,  A = ディレクトリ追加")),
        ];
        f.render_widget(
            Paragraph::new(hint),
            Rect::new(inner.x, inner.y, inner.width, body_h),
        );
    } else {
        // Name column sized to the longest name, within reason, so the
        // targets line up in a column of their own.
        let name_w = level
            .iter()
            .map(|s| width(&s.name))
            .max()
            .unwrap_or(8)
            .clamp(8, 24);
        let target_w = (inner.width as usize).saturating_sub(name_w + 8);

        // Keep the selected row visible once the list outgrows the popup.
        let view = body_h as usize;
        let first = cursor.saturating_sub(view.saturating_sub(1));
        for (row, (i, sc)) in level.iter().enumerate().skip(first).take(view).enumerate() {
            let sel = i == *cursor;
            let y = inner.y + row as u16;
            let line_area = Rect::new(inner.x, y, inner.width, 1);
            push_row_zone(zones, inner, y, i);
            if sel {
                // A full-width bar, not just a marker: which row is active
                // has to be obvious at a glance.
                f.render_widget(
                    Block::default().style(Style::default().bg(theme().selected_bg)),
                    line_area,
                );
            }
            let base = if sel {
                Style::default().bg(theme().selected_bg)
            } else {
                Style::default()
            };
            let name_style = if sel {
                base.fg(text_tone(theme().accent, row_bg(sel))).add_modifier(Modifier::BOLD)
            } else {
                base.fg(readable_on(row_bg(sel))).add_modifier(Modifier::BOLD)
            };
            // The target is reference material: same row, quieter, so the
            // name is what the eye lands on.
            let target_style = base.fg(muted_on(row_bg(sel)));
            // A folder shows a ▸ and its child count instead of a target.
            let (icon, tail) = if sc.is_group() {
                ("▸".to_string(), format!("{} items", sc.children.as_ref().map(|c| c.len()).unwrap_or(0)))
            } else {
                (shortcut_icon(sc.target_str()).to_string(), truncate_middle(sc.target_str(), target_w))
            };
            f.render_widget(
                Paragraph::new(Line::from(vec![
                    Span::styled(if sel { " ▸ " } else { "   " }, name_style),
                    Span::styled(format!("{}  ", icon), base),
                    Span::styled(
                        format!("{}  ", pad_to(&truncate_middle(&sc.name, name_w), name_w)),
                        name_style,
                    ),
                    Span::styled(tail, target_style),
                ])),
                line_area,
            );
        }
    }
    f.render_widget(
        Paragraph::new(tr(lang, " Enter=open/into  a=add  A=folder  d=del  r=edit  ←=back  Esc ", " Enter=開く/入る  a=追加  A=ディレクトリ  d=削除  r=編集  ←=戻る  Esc "))
            .style(
                Style::default()
                    .fg(readable_on(theme().accent))
                    .bg(theme().accent)
                    .add_modifier(Modifier::BOLD),
            ),
        footer_area,
    );
}

pub(super) fn draw_history(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::History { entries, cursor } = popup else { return };
    // Its own renderer rather than the plain-text popup, so the selected
    // row gets the same highlight bar the shortcuts list has.
    let w = 96u16.min(area.width.saturating_sub(2));
    let h = (entries.len() as u16 + 5).max(6).min(area.height.saturating_sub(2));
    let inner = popup_frame(f, area, w, h, format!(" {} ({}) ", tr(lang, "history", "履歴"), entries.len()), "");

    let body_h = inner.height.saturating_sub(1) as usize;
    let first = cursor.saturating_sub(body_h.saturating_sub(1));
    for (row, (i, p)) in entries.iter().enumerate().skip(first).take(body_h).enumerate() {
        let sel = i == *cursor;
        let line_area = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
        push_row_zone(zones, inner, inner.y + row as u16, i);
        if sel {
            f.render_widget(
                Block::default().style(Style::default().bg(theme().selected_bg)),
                line_area,
            );
        }
        let base =
            if sel { Style::default().bg(theme().selected_bg) } else { Style::default() };
        let text_style = if sel {
            base.fg(text_tone(theme().accent, row_bg(sel))).add_modifier(Modifier::BOLD)
        } else {
            base.fg(readable_on(row_bg(sel)))
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(if sel { " ▸ " } else { "   " }, text_style),
                Span::styled(
                    truncate_middle(&p.display().to_string(), inner.width as usize - 4),
                    text_style,
                ),
            ])),
            line_area,
        );
    }
    f.render_widget(
        Paragraph::new(tr(lang, " ↑↓/jk select  Enter jump  a add shortcut  Esc cancel ", " ↑↓/jk 選択  Enter 移動  a ショートカット追加  Esc 取消 ")).style(
            accent_bar(),
        ),
        footer_row(inner),
    );
}

pub(super) fn draw_dest_picker(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    dests: &[(String, PathBuf)],
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::DestPicker { op, targets, cursor } = popup else { return };
    let rows = dests.len();
    let w = 84u16.min(area.width.saturating_sub(2));
    let h = (rows as u16 + 6).min(area.height.saturating_sub(2));
    let verb = match (op, lang) {
        (PendingOp::Copy, Lang::En) => "copy",
        (PendingOp::Move, Lang::En) => "move",
        (PendingOp::Copy, Lang::Ja) => "コピー",
        (PendingOp::Move, Lang::Ja) => "移動",
    };
    let dp_title = if lang == Lang::Ja {
        format!(" {} 件を{} ", targets.len(), verb)
    } else {
        format!(" {} {} item(s) to ", verb, targets.len())
    };
    let inner = popup_frame(f, area, w, h, dp_title, "");

    for (i, (kind, path)) in dests.iter().enumerate().take(inner.height.saturating_sub(2) as usize) {
        let sel = i == *cursor;
        let y = inner.y + i as u16;
        let line = Rect::new(inner.x, y, inner.width, 1);
        push_row_zone(zones, inner, y, i);
        if sel {
            f.render_widget(
                Block::default().style(Style::default().bg(theme().selected_bg)),
                line,
            );
        }
        let base = if sel { Style::default().bg(theme().selected_bg) } else { Style::default() };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(if sel { " ▸ " } else { "   " }, base),
                Span::styled(
                    pad_to(kind, 11),
                    base.fg(dim_text(row_bg(sel))),
                ),
                Span::styled(
                    truncate_middle(&path.display().to_string(), inner.width as usize - 16),
                    base.fg(readable_on(row_bg(sel))),
                ),
            ])),
            line,
        );
    }
    f.render_widget(
        Paragraph::new(tr(lang, " Enter=send here   n=type a path   Esc=cancel ", " Enter=ここへ   n=パス入力   Esc=取消 ")).style(
            accent_bar(),
        ),
        footer_row(inner),
    );
}

/// The outline column down the left of the viewer.
///
/// The highlighted entry is the one the cursor is *inside*, not the one it is
/// on: scrolling through a function body should keep saying which function
/// that is, which is the whole reason to give up the screen width.
pub(super) fn draw_outline_column(
    f: &mut Frame,
    area: Rect,
    items: &[cian_core::outline::Item],
    line: usize,
) {
    use cian_core::outline::Kind;
    if area.width == 0 || area.height == 0 {
        return;
    }
    // Paint the column's own background first. A `Paragraph` writes only the
    // characters it has, so a row that is now short — or empty — would keep
    // whatever the last frame left in the cells beyond it.
    f.render_widget(Block::default().style(Style::default().bg(surface())), area);
    let here = items.iter().rposition(|i| i.line <= line);
    // Scroll the list so the current entry stays visible in a long file.
    let h = area.height as usize;
    let top = outline_top(items, line, h);
    for (row, (i, item)) in items.iter().enumerate().skip(top).take(h).enumerate() {
        let y = area.y + row as u16;
        let cur = here == Some(i);
        // Four colours that say what a thing is, each pulled onto the page
        // it is written on — they were picked against a dark ground, where a
        // pale blue heading reads and on cream is barely there.
        let colour = text_tone(
            match item.kind {
                Kind::Heading => Color::Rgb(150, 190, 250),
                Kind::Type => Color::Rgb(230, 200, 140),
                Kind::Function => Color::Rgb(170, 220, 175),
                Kind::Section => Color::Rgb(190, 175, 220),
            },
            surface(),
        );
        let indent = "  ".repeat(item.level.min(4));
        let text = format!("{indent}{}", item.text);
        let mut style = Style::default().fg(if cur { colour } else { dim_of(colour) });
        if cur {
            style = style.add_modifier(Modifier::BOLD);
        }
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(if cur { "▎" } else { " " }, Style::default().fg(colour)),
                Span::styled(truncate(&text, area.width.saturating_sub(1) as usize), style),
            ])),
            Rect::new(area.x, y, area.width, 1),
        );
    }
}
