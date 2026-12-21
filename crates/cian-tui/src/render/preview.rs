//! プレビューのパネルと画像を描く。

use super::*;

/// The AI chat, rendered with `&mut App` so it can stash the transcript's rect,
/// scroll and flat lines for mouse selection.
/// The image preview. On a terminal that answered the startup graphics query
/// (kitty / iTerm2 / sixel), the picture renders as real pixels; everywhere
/// else it falls back to half-block (`▀`) cells — top pixel the glyph's
/// foreground, bottom pixel its background — which any 24-bit terminal can
/// show. Both paths decode to fit and cache.
pub(super) fn draw_image(f: &mut Frame, area: Rect, app: &mut App) {
    let lang = app.lang;
    let rect = centered_rect(area.width.saturating_sub(2), area.height.saturating_sub(2), area);
    clear_popup(f, rect);
    let inner = rect.inner(Margin { vertical: 1, horizontal: 1 });
    let body_w = inner.width;
    let body_h = inner.height.saturating_sub(1); // leave a row for the footer

    // Real pixels when the terminal offers them — but only while that path is
    // actually producing a picture. When it fails (a protocol the terminal
    // advertised and then would not take, a format the decoder does not
    // know), the half-block renderer below is a worse picture rather than no
    // picture, which is the difference between "grainy" and "broken".
    if app.gfx_picker.is_some() && !app.gfx_failed {
        draw_image_gfx(f, rect, inner, app);
        return;
    }

    // (Re)decode when first shown or after a resize.
    let (title, caption, rows, err) = if let Popup::ImageView { path, title, shown, error } = &mut app.popup {
        if error.is_none() && shown.as_ref().map(|(c, r, _)| (*c, *r)) != Some((body_w, body_h)) {
            match cian_core::image::thumbnail(path, body_w, body_h) {
                Ok(t) => *shown = Some((body_w, body_h, t)),
                Err(e) => *error = Some(e.to_string()),
            }
        }
        let mut rows: Vec<Line> = Vec::new();
        let mut caption = String::new();
        if let Some((_, _, t)) = shown {
            caption = format!("{}×{}px", t.src_w, t.src_h);
            for ry in 0..t.rows as usize {
                let mut spans: Vec<Span> = Vec::with_capacity(t.cols as usize);
                for cx in 0..t.cols as usize {
                    let (top, bot) = t.cells[ry * t.cols as usize + cx];
                    spans.push(Span::styled(
                        "▀",
                        Style::default()
                            .fg(Color::Rgb(top.0, top.1, top.2))
                            .bg(Color::Rgb(bot.0, bot.1, bot.2)),
                    ));
                }
                rows.push(Line::from(spans));
            }
        }
        (title.clone(), caption, rows, error.clone())
    } else {
        (String::new(), String::new(), Vec::new(), None)
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(accent_on_popup())
        .style(Style::default().bg(theme().popup_bg).fg(readable_on(theme().popup_bg)))
        .title(format!(" {}  —  {} ", title, caption));
    f.render_widget(block, rect);

    if let Some(e) = err {
        f.render_widget(
            Paragraph::new(format!("cannot show image: {}", e)).style(Style::default().fg(text_tone(theme().file.archive, surface()))),
            inner,
        );
    } else {
        // Centre the picture in its box, vertically and horizontally.
        let img_h = rows.len() as u16;
        let img_w = rows.first().map(|l| l.spans.len() as u16).unwrap_or(0);
        let top = inner.y + (body_h.saturating_sub(img_h)) / 2;
        let left = inner.x + (body_w.saturating_sub(img_w)) / 2;
        let pic = Rect::new(left, top, img_w.min(body_w), img_h.min(body_h));
        f.render_widget(Paragraph::new(rows), pic);
    }

    let footer_area = footer_row(inner);
    f.render_widget(
        Paragraph::new(tr(lang, " S-Enter reveal   E edit   Esc close ", " S-Enter 場所へ   E 編集   Esc 閉じる "))
            .style(Style::default().fg(readable_on(theme().accent)).bg(theme().accent).add_modifier(Modifier::BOLD)),
        footer_area,
    );
}

/// The `:preview` panel, borrowing the shell's area: what the cursor is on,
/// rendered with the F3 assets — syntax colour for code, pixels for images
/// where the terminal can, listings for folders and archives.
pub(super) fn draw_preview_panel(f: &mut Frame, area: Rect, app: &mut App) {
    let lang = app.lang;
    // Resolve what to show; a reason-not-to is shown as a note.
    let target = crate::preview::preview_target(app);
    let (title_name, note) = match &target {
        Ok(p) => {
            app.ensure_preview(p);
            (p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), None)
        }
        Err(e) => (String::new(), Some(e.clone())),
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(Style::default().fg(theme().border))
        .title(Line::from(vec![
            Span::styled(
                " ⌥ preview ",
                Style::default()
                    .fg(text_tone(theme().accent, surface()))
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(truncate_middle(&title_name, 48), Style::default().fg(dim_text(surface()))),
            Span::raw(" "),
        ]))
        // Explicitly styled: an unstyled title takes the *border's* colour,
        // and a border colour is chosen to be quiet.
        .title_bottom(Span::styled(
            tr(
                lang,
                " :preview off   Shift+J = shell ",
                " :preview で解除   シェルは Shift+J ",
            ),
            Style::default().fg(dim_text(surface())),
        ));
    let inner = area.inner(Margin { vertical: 1, horizontal: 1 });
    // Wipe the panel before drawing into it. A `Paragraph` writes only the
    // characters it has, and a `Block`'s style recolours cells without
    // replacing them — so the tail of a longer previous file stayed on screen
    // underneath the shorter new one, and the two read as one garbled
    // document. The preview changes contents on every cursor move, which is
    // the worst case for leaving anything behind.
    f.render_widget(Clear, area);
    f.render_widget(
        Block::default().style(Style::default().bg(surface())),
        area,
    );
    f.render_widget(block, area);
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    // Two rows is the floor for anything readable. Below it, say why rather
    // than drawing a one-line sliver that looks like a failure.
    if inner.height < 2 {
        f.render_widget(
            Paragraph::new(tr(lang, "(drag the border down for a preview)", "（境界線を下げるとプレビューが出ます）"))
                .style(Style::default().fg(theme().dim)),
            inner,
        );
        return;
    }

    if let Some(msg) = note {
        // A note can be several lines (the cloud explanation is), so it wraps
        // rather than being clipped to the first row.
        f.render_widget(
            Paragraph::new(msg)
                .wrap(Wrap { trim: false })
                .style(Style::default().fg(theme().dim)),
            inner,
        );
        return;
    }

    // Image: pixels when the terminal can, half-blocks otherwise. Cached like
    // the F3 popup, but in preview-owned state.
    if matches!(app.preview.as_ref().map(|p| &p.body), Some(crate::preview::PreviewBody::Image)) {
        let path = app.preview.as_ref().map(|p| p.path.clone()).unwrap_or_default();
        // Decoding happens on another thread: several megabytes of PNG has to
        // be unpacked whole before anything can be scaled, and doing that here
        // takes the time out of the interface — the cursor stopped dead on
        // every large picture. `decoded` is what has arrived, if it has.
        let decoded = app.take_decoded(&path);
        let waiting = app.preview_decode.is_some();
        if app.gfx_picker.is_some() && !app.gfx_failed {
            if app.preview_gfx.as_ref().map(|(p, _)| p != &path).unwrap_or(true) {
                app.preview_gfx = None;
                if let (Some(img), Some(picker)) = (decoded.clone(), app.gfx_picker.as_ref()) {
                    app.preview_gfx = Some((path.clone(), picker.new_resize_protocol(img)));
                }
            }
            if let Some((_, proto)) = app.preview_gfx.as_mut() {
                f.render_stateful_widget(ratatui_image::StatefulImage::default(), inner, proto);
                // If the terminal's own image protocol did not produce
                // anything, fall through to the half-block renderer rather
                // than leaving an empty box: an unreadable picture is still
                // better than none, and the failure is silent otherwise.
                match proto.last_encoding_result() {
                    Some(Err(_)) => {
                        app.gfx_failed = true;
                        app.preview_gfx = None;
                        app.full_clear = true;
                    }
                    _ => return,
                }
            }
        }
        let mut drew = false;
        // The half-block renderer scales from the image the decoder thread
        // handed over, rather than decoding it again for every box size.
        if let Some(img) = decoded {
            if let Some(state) = app.preview.as_mut() {
                state.decoded = Some(img);
            }
        }
        if let Some(state) = app.preview.as_mut() {
            if state.thumb.as_ref().map(|(c, r, _)| (*c, *r)) != Some((inner.width, inner.height)) {
                state.thumb = state
                    .decoded
                    .as_ref()
                    .and_then(|i| {
                        cian_core::image::thumbnail_of(i, inner.width, inner.height).ok()
                    })
                    .map(|t| (inner.width, inner.height, t));
            }
            if state.thumb.is_none() && waiting {
                f.render_widget(
                    Paragraph::new(tr(lang, "reading the picture…", "画像を読み込み中…"))
                        .style(Style::default().fg(muted_on(surface()))),
                    inner,
                );
                return;
            }
            if let Some((_, _, t)) = &state.thumb {
                drew = true;
                let mut rows: Vec<Line> = Vec::new();
                for ry in 0..t.rows as usize {
                    let mut spans = Vec::with_capacity(t.cols as usize);
                    for cx in 0..t.cols as usize {
                        let (top, bot) = t.cells[ry * t.cols as usize + cx];
                        spans.push(Span::styled(
                            "▀",
                            Style::default()
                                .fg(Color::Rgb(top.0, top.1, top.2))
                                .bg(Color::Rgb(bot.0, bot.1, bot.2)),
                        ));
                    }
                    rows.push(Line::from(spans));
                }
                let left = inner.x + (inner.width.saturating_sub(t.cols)) / 2;
                let pic = Rect::new(left, inner.y, t.cols.min(inner.width), (t.rows).min(inner.height));
                f.render_widget(Paragraph::new(rows), pic);
            }
        }
        // Never leave the panel blank: an empty box reads as "the feature is
        // broken", when the honest answer is that this image could not be
        // decoded (or the panel has no room for it).
        if !drew {
            f.render_widget(
                Paragraph::new(tr(lang, "(cannot render this image here)", "（この画像はここに描画できません）"))
                    .style(Style::default().fg(theme().dim)),
                inner,
            );
        }
        return;
    }

    let Some(state) = app.preview.as_ref() else { return };
    let body_fg = readable_on(theme().base_bg.unwrap_or(Color::Black));
    match &state.body {
        crate::preview::PreviewBody::Text { lines, hl } => {
            let mut shown: Vec<Line> = Vec::with_capacity(inner.height as usize);
            for (i, l) in lines.iter().take(inner.height as usize).enumerate() {
                let clipped = truncate(l, inner.width as usize);
                match hl.get(i) {
                    Some(cats) if !cats.is_empty() => {
                        let spans: Vec<Span> = clipped
                            .chars()
                            .enumerate()
                            .map(|(ci, ch)| {
                                let style = cats
                                    .get(ci)
                                    .map(|c| hl_style(*c))
                                    .unwrap_or(Style::default().fg(body_fg));
                                Span::styled(ch.to_string(), style)
                            })
                            .collect();
                        shown.push(Line::from(spans));
                    }
                    _ => shown.push(Line::from(Span::styled(
                        clipped,
                        Style::default().fg(body_fg),
                    ))),
                }
            }
            if shown.is_empty() {
                shown.push(Line::from(Span::styled(
                    tr(lang, "(empty file)", "（空のファイル）"),
                    Style::default().fg(dim_text(surface())),
                )));
            }
            f.render_widget(Paragraph::new(shown), inner);
        }
        crate::preview::PreviewBody::List { rows, truncated } => {
            let mut shown: Vec<Line> = rows
                .iter()
                .take(inner.height as usize)
                .map(|r| Line::from(Span::styled(truncate(r, inner.width as usize), Style::default().fg(body_fg))))
                .collect();
            if *truncated && shown.len() == inner.height as usize {
                if let Some(last) = shown.last_mut() {
                    *last = Line::from(Span::styled("…", Style::default().fg(theme().dim)));
                }
            }
            f.render_widget(Paragraph::new(shown), inner);
        }
        crate::preview::PreviewBody::Note(msg) => {
            f.render_widget(
                Paragraph::new(msg.clone()).style(Style::default().fg(theme().dim)),
                inner,
            );
        }
        crate::preview::PreviewBody::Image => unreachable!("handled above"),
    }
}

/// The terminal-graphics image path: decode once per file (cached on `App`,
/// keyed by path), then let ratatui-image resize/encode for the box each
/// frame in whatever protocol the terminal offered at startup.
pub(super) fn draw_image_gfx(f: &mut Frame, rect: Rect, inner: Rect, app: &mut App) {
    let lang = app.lang;
    let body_h = inner.height.saturating_sub(1); // the footer keeps its row
    let (path, title) = if let Popup::ImageView { path, title, .. } = &app.popup {
        (path.clone(), title.clone())
    } else {
        return;
    };
    // (Re)decode when a different image opens.
    if app.img_proto.as_ref().map(|(p, _)| p != &path).unwrap_or(true) {
        app.img_proto = None;
        if let (Ok(img), Some(picker)) = (image::open(&path), app.gfx_picker.as_ref()) {
            app.img_proto = Some((path.clone(), picker.new_resize_protocol(img)));
        }
    }
    let caption = image::image_dimensions(&path)
        .map(|(w, h)| format!("{}×{}px", w, h))
        .unwrap_or_default();
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(accent_on_popup())
        .style(Style::default().bg(theme().popup_bg).fg(readable_on(theme().popup_bg)))
        .title(format!(" {}  —  {} ", title, caption));
    f.render_widget(block, rect);

    let pic = Rect::new(inner.x, inner.y, inner.width, body_h);
    match app.img_proto.as_mut() {
        Some((_, proto)) => {
            f.render_stateful_widget(
                ratatui_image::StatefulImage::default(),
                pic,
                proto,
            );
            if matches!(proto.last_encoding_result(), Some(Err(_))) {
                // Remembered rather than retried: a protocol that failed once
                // fails every frame, and the half-block renderer is right
                // there.
                app.gfx_failed = true;
                app.img_proto = None;
                app.full_clear = true;
            }
        }
        None => {
            // Nothing decoded it: say so here, since the half-block path
            // would have nothing to draw either.
            f.render_widget(
                Paragraph::new(tr(lang, "cannot show image", "画像を表示できません"))
                    .style(Style::default().fg(text_tone(theme().file.archive, surface()))),
                pic,
            );
        }
    }

    let footer_area = footer_row(inner);
    f.render_widget(
        Paragraph::new(tr(lang, " S-Enter reveal   E edit   Esc close ", " S-Enter 場所へ   E 編集   Esc 閉じる "))
            .style(Style::default().fg(readable_on(theme().accent)).bg(theme().accent).add_modifier(Modifier::BOLD)),
        footer_area,
    );
}

/// Width of the viewer's blame gutter: `hash(7) + " " + author(11) + " "`.
pub(super) const BLAME_W: usize = 20;
