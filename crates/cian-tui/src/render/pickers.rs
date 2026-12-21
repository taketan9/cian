//! パレット・ディスクの使用量・git のログ・マクロと、並べ替え・文字コード・色の選択を描く。

use super::*;

pub(super) fn draw_palette(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    lang: Lang,
) {
    let Popup::Palette { kind, query, items, shown, cursor, scroll } = popup else { return };
    let w = 84u16.min(area.width.saturating_sub(2));
    let h = (area.height.saturating_sub(4)).clamp(6, 22);
    let title = match kind {
        PaletteKind::Commands => tr(lang, " command palette ", " コマンドパレット "),
        PaletteKind::Jump => tr(lang, " jump to ", " ジャンプ "),
        PaletteKind::File => tr(lang, " find file ", " ファイル検索 "),
    };
    let inner = popup_frame(f, area, w, h, title, "");

    // Row 0 is the live query; the list fills the rest above the footer.
    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("› ", accent_on_popup()),
            Span::styled(format!("{}_", query), Style::default().fg(readable_on(theme().popup_bg))),
        ])),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );
    let list_top = inner.y + 1;
    let body_h = inner.height.saturating_sub(2) as usize;
    keep_in_view(*cursor, scroll, body_h);
    for (row, si) in (*scroll..shown.len().min(*scroll + body_h)).enumerate() {
        let idx = shown[si];
        let it = &items[idx];
        let sel = si == *cursor;
        let y = list_top + row as u16;
        let line = Rect::new(inner.x, y, inner.width, 1);
        if sel {
            f.render_widget(Block::default().style(Style::default().bg(theme().selected_bg)), line);
        }
        let base = if sel { Style::default().bg(theme().selected_bg) } else { Style::default() };
        let label_w = (inner.width as usize * 2 / 5).max(10);
        let detail_w = (inner.width as usize).saturating_sub(label_w + 4);
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(if sel { " ▸ " } else { "   " }, base),
                Span::styled(
                    // `fit` は「桁で切って桁で詰める」ひと組である。label は `tr()`
                    // を通るので、日本語では**必ず**ずれていた。
                    fit(&it.label, label_w),
                    base.fg(if sel {
                        readable_on(theme().selected_bg)
                    } else {
                        readable_on(theme().popup_bg)
                    })
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(truncate_middle(&it.detail, detail_w), base.fg(muted_on(row_bg(sel)))),
            ])),
            line,
        );
    }
    if shown.is_empty() {
        f.render_widget(
            Paragraph::new(tr(lang, "  (no matches)", "  （一致なし）")).style(Style::default().fg(muted_on(theme().popup_bg))),
            Rect::new(inner.x, list_top, inner.width, 1),
        );
    }
    f.render_widget(
        Paragraph::new(tr(lang, " type to filter   ↑/↓ move   Enter run   Esc close ", " フィルタ   ↑/↓ 移動   Enter 実行   Esc 閉じる "))
            .style(accent_bar()),
        footer_row(inner),
    );
}

pub(super) fn draw_disk_usage(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::DiskUsage { dir, entries, total, cursor, scroll } = popup else { return };
    let w = 96u16.min(area.width.saturating_sub(2));
    let h = area.height.saturating_sub(4).max(8);
    let title = format!(
        " {}  —  {}  ({} items) ",
        truncate_middle(&dir.display().to_string(), 60),
        cian_core::human_size(*total),
        entries.len()
    );
    let inner = popup_frame(f, area, w, h, title, "");

    let body_h = inner.height.saturating_sub(1) as usize;
    keep_in_view(*cursor, scroll, body_h);
    // Bars scale to the biggest child, so the space hog fills the bar.
    let max = entries.first().map(|e| e.size).unwrap_or(0).max(1);
    let bar_w = 18usize;
    for (row, (i, e)) in entries.iter().enumerate().skip(*scroll).take(body_h).enumerate() {
        let sel = i == *cursor;
        let y = inner.y + row as u16;
        let line = Rect::new(inner.x, y, inner.width, 1);
        push_row_zone(zones, inner, y, i);
        if sel {
            f.render_widget(Block::default().style(Style::default().bg(theme().selected_bg)), line);
        }
        let base = if sel { Style::default().bg(theme().selected_bg) } else { Style::default() };
        let filled = ((e.size as u128 * bar_w as u128) / max as u128) as usize;
        let bar: String = "█".repeat(filled) + &"░".repeat(bar_w.saturating_sub(filled));
        let pct = if *total > 0 { e.size as f64 * 100.0 / *total as f64 } else { 0.0 };
        let mut name = e.name.clone();
        if e.is_dir {
            name.push('/');
        }
        let name_w = (inner.width as usize).saturating_sub(bar_w + 24);
        let name_style = if e.is_dir {
            base.fg(text_tone(FileKind::Directory.color(), row_bg(sel))).add_modifier(Modifier::BOLD)
        } else {
            base.fg(readable_on(row_bg(sel)))
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(if sel { " ▸ " } else { "   " }, base),
                Span::styled(pad_to(&truncate_middle(&name, name_w), name_w), name_style),
                Span::styled(bar, base.fg(text_tone(theme().accent, row_bg(sel)))),
                Span::styled(format!(" {:>8}", cian_core::human_size(e.size)), base.fg(readable_on(row_bg(sel)))),
                Span::styled(format!(" {:>4.0}%", pct), base.fg(muted_on(row_bg(sel)))),
            ])),
            line,
        );
    }
    if entries.is_empty() {
        f.render_widget(
            Paragraph::new(tr(lang, "  (empty)", "  （空）")).style(Style::default().fg(muted_on(theme().popup_bg))),
            Rect::new(inner.x, inner.y, inner.width, 1),
        );
    }
    f.render_widget(
        Paragraph::new(tr(lang,
            " Enter=into folder   -=up   j/k move   Esc=close ",
            " Enter=ディレクトリへ   -=上へ   j/k 移動   Esc=閉じる ",
        ))
        .style(accent_bar()),
        footer_row(inner),
    );
}

pub(super) fn draw_git_log(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::GitLog { title, commits, cursor, scroll, .. } = popup else { return };
    let rect = centered_rect(area.width.saturating_sub(4), area.height.saturating_sub(4), area);
    clear_popup(f, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(accent_on_popup())
        .style(popup_style())
        .title(format!(" {} ", title))
        .title_bottom(tr(lang, " Enter=show diff  j/k  g/G  Esc ", " Enter=差分表示  j/k  g/G  Esc "));
    let inner = rect.inner(Margin { vertical: 1, horizontal: 1 });
    f.render_widget(block, rect);
    let body_h = inner.height as usize;
    keep_in_view(*cursor, scroll, body_h);
    let hash_w = 8usize;
    let date_w = 10usize;
    let author_w = 14usize;
    let subj_w = (inner.width as usize).saturating_sub(hash_w + date_w + author_w + 3);
    let rows: Vec<Line> = commits
        .iter()
        .enumerate()
        .skip(*scroll)
        .take(body_h)
        .map(|(i, c)| {
            let sel = i == *cursor;
            // **桁で切って、桁で詰める。** ここは二重に崩れていた。
            // `chars().take(author_w)` が**字**で切り（14字の日本語は 28桁）、
            // そのうえ `{:<aw$}` が**字**で詰め直す。blame 欄（7351）は同じ形を
            // 直してあったのに、ここまで届いていなかった。
            // hash と date は英数字なので桁＝字だが、`pad_to` に揃えておく。
            // 同じ行の中で二つの単位が混ざっているほうが、あとで読み違える。
            let author = fit(&c.author, author_w);
            let subject = truncate(&c.subject, subj_w);
            let line = format!(
                "{} {} {} {}",
                pad_to(&c.hash, hash_w), pad_to(&c.date, date_w), author, subject,
            );
            let style = if sel {
                Style::default().fg(readable_on(theme().accent)).bg(theme().accent)
            } else {
                Style::default().fg(readable_on(theme().popup_bg))
            };
            Line::from(Span::styled(line, style))
        })
        .collect();
    for i in 0..commits.len().min(body_h) {
        push_row_zone(zones, inner, inner.y + i as u16, *scroll + i);
    }
    f.render_widget(Paragraph::new(rows), inner);
}

pub(super) fn draw_macros(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::Macros { cursor, names } = popup else { return };
    let widest = names.iter().map(|n| crate::util::width(n)).max().unwrap_or(10);
    let w = (widest as u16 + 8).clamp(28, area.width);
    let h = (names.len() as u16 + 3).min(area.height);
    let inner = popup_frame(f, area, w, h, tr(lang, " run a macro ", " マクロを実行 "), "");

    let rows: Vec<Line> = names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let sel = i == *cursor;
            let style = if sel {
                accent_on_popup()
            } else {
                Style::default().fg(readable_on(theme().popup_bg))
            };
            Line::from(Span::styled(
                format!("{}{}", if sel { "▸ " } else { "  " }, name),
                style,
            ))
        })
        .collect();
    let body_area = body_rows(inner);
    f.render_widget(Paragraph::new(rows), body_area);
    for i in 0..names.len() {
        push_row_zone(zones, inner, inner.y + i as u16, i);
    }
    let footer_area = footer_row(inner);
    f.render_widget(
        Paragraph::new(tr(lang, " Enter=run  j/k  Esc ", " Enter=実行  j/k  Esc ")).style(
            accent_bar(),
        ),
        footer_area,
    );
}

pub(super) fn draw_sort_picker(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::SortPicker { cursor } = popup else { return };
    let w = 34u16.min(area.width);
    let h = SortKey::ALL.len() as u16 + 3;
    let inner = popup_frame(f, area, w, h.min(area.height), tr(lang, " sort by ", " 並び替え "), "");

    let rows: Vec<Line> = SortKey::ALL
        .iter()
        .enumerate()
        .map(|(i, k)| {
            let sel = i == *cursor;
            let style = if sel {
                accent_on_popup()
            } else {
                Style::default().fg(readable_on(theme().popup_bg))
            };
            // The shortcut letter doubles as the mnemonic.
            let hint = match k {
                SortKey::Name => "n",
                SortKey::Size => "s",
                SortKey::Modified => "d",
                SortKey::Extension => "e",
            };
            Line::from(Span::styled(
                format!("{}{}  ({})", if sel { "▸ " } else { "  " }, sort_label(*k, lang), hint),
                style,
            ))
        })
        .collect();
    let body_area = body_rows(inner);
    f.render_widget(Paragraph::new(rows), body_area);
    for i in 0..SortKey::ALL.len() {
        push_row_zone(zones, inner, inner.y + i as u16, i);
    }
    let footer_area =
        footer_row(inner);
    f.render_widget(
        Paragraph::new(tr(lang, " Enter=apply (again = reverse)  Esc ", " Enter=適用（再度で逆順）  Esc ")).style(
            accent_bar(),
        ),
        footer_area,
    );
}

pub(super) fn draw_encoding_picker(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::EncodingPicker { cursor, .. } = popup else { return };
    use cian_core::viewer::TextEncoding;
    let w = 34u16.min(area.width);
    let h = TextEncoding::ALL.len() as u16 + 3;
    let inner = popup_frame(f, area, w, h.min(area.height), tr(lang, " text encoding ", " 文字コード "), "");
    let rows: Vec<Line> = TextEncoding::ALL
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let sel = i == *cursor;
            let style = if sel {
                accent_on_popup()
            } else {
                Style::default().fg(readable_on(theme().popup_bg))
            };
            Line::from(Span::styled(
                format!("{}{}", if sel { "▸ " } else { "  " }, e.label()),
                style,
            ))
        })
        .collect();
    f.render_widget(
        Paragraph::new(rows),
        Rect::new(inner.x, inner.y, inner.width, inner.height.saturating_sub(1)),
    );
    for i in 0..TextEncoding::ALL.len() {
        push_row_zone(zones, inner, inner.y + i as u16, i);
    }
    f.render_widget(
        Paragraph::new(tr(lang, " Enter=apply  Esc=cancel ", " Enter=適用  Esc=取消 ")).style(
            accent_bar(),
        ),
        footer_row(inner),
    );
}

pub(super) fn draw_color_picker(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let Popup::ColorPicker { cursor, .. } = popup else { return };
    let w = 26u16.min(area.width);
    let h = pane_bg_presets().len() as u16 + 3;
    let inner = popup_frame(f, area, w, h.min(area.height), tr(lang, " background ", " 背景色 "), "");

    let rows: Vec<Line> = pane_bg_presets()
        .iter()
        .enumerate()
        .map(|(i, (name, color))| {
            let sel = i == *cursor;
            // A swatch of the actual color, so the name is not the only cue.
            let swatch = Span::styled(
                "  ",
                Style::default().bg(color.unwrap_or(Color::Rgb(16, 16, 20))),
            );
            let label = Span::styled(
                format!(" {}{}", if sel { "▸ " } else { "  " }, name),
                if sel {
                    Style::default()
                        .add_modifier(Modifier::BOLD)
                        .fg(text_tone(theme().accent, theme().popup_bg))
                } else {
                    Style::default().fg(readable_on(theme().popup_bg))
                },
            );
            Line::from(vec![swatch, label])
        })
        .collect();
    let body_area = body_rows(inner);
    f.render_widget(Paragraph::new(rows), body_area);
    for i in 0..pane_bg_presets().len() {
        push_row_zone(zones, inner, inner.y + i as u16, i);
    }
    let footer_area =
        footer_row(inner);
    f.render_widget(
        Paragraph::new(tr(lang, " Enter=apply  Esc=cancel ", " Enter=適用  Esc=取消 ")).style(
            accent_bar(),
        ),
        footer_area,
    );
}
