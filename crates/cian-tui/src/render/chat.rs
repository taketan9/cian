//! AI の会話・会話の履歴・コミットのメッセージのダイアログを描く。

use super::*;

/// Inline Markdown within one text run: `**bold**` and `` `code` ``. Anything
/// that would cross a wrap boundary is simply left as plain text.
pub(super) fn md_inline(text: &str, base: Style, code_c: Color) -> Vec<Span<'static>> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans: Vec<Span> = Vec::new();
    let mut buf = String::new();
    let mut i = 0;
    while i < chars.len() {
        // Inline code: `...`
        if chars[i] == '`' {
            if let Some(rel) = chars[i + 1..].iter().position(|&c| c == '`') {
                if !buf.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut buf), base));
                }
                let code: String = chars[i + 1..i + 1 + rel].iter().collect();
                spans.push(Span::styled(code, Style::default().fg(code_c)));
                i = i + rel + 2;
                continue;
            }
        }
        // Bold: **...**
        if chars[i] == '*' && chars.get(i + 1) == Some(&'*') {
            if let Some(rel) = chars[i + 2..].windows(2).position(|w| w == ['*', '*']) {
                let end = i + 2 + rel;
                if !buf.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut buf), base));
                }
                let b: String = chars[i + 2..end].iter().collect();
                spans.push(Span::styled(b, base.add_modifier(Modifier::BOLD)));
                i = end + 2;
                continue;
            }
        }
        buf.push(chars[i]);
        i += 1;
    }
    if !buf.is_empty() {
        spans.push(Span::styled(buf, base));
    }
    if spans.is_empty() {
        spans.push(Span::styled(String::new(), base));
    }
    spans
}

/// Render one raw line of an assistant answer as Markdown into wrapped, styled
/// lines paired with their plain text (for copy / scroll mapping). `in_code`
/// carries fenced-code-block state between lines; `gutter` is the speaker bar.
pub(super) fn md_body_line(
    raw: &str,
    width: usize,
    gutter: Color,
    body_c: Color,
    in_code: &mut bool,
) -> Vec<(String, Line<'static>)> {
    let code_c = Color::Rgb(206, 145, 120);
    let head_c = Color::Rgb(120, 190, 255);
    let quote_c = muted_on(theme().popup_bg);
    let w = width.saturating_sub(2).max(1);
    let bar = || Span::styled("▏ ", Style::default().fg(gutter));
    let mut out: Vec<(String, Line)> = Vec::new();
    let trimmed = raw.trim_start();

    // A ``` fence toggles code mode and draws a faint rule.
    if trimmed.starts_with("```") {
        *in_code = !*in_code;
        out.push((
            raw.to_string(),
            Line::from(vec![bar(), Span::styled("─".repeat(w.min(40)), Style::default().fg(quote_c))]),
        ));
        return out;
    }
    if *in_code {
        for chunk in wrap_str(raw, w) {
            let line = Line::from(vec![bar(), Span::styled(chunk.clone(), Style::default().fg(code_c))]);
            out.push((chunk, line));
        }
        return out;
    }
    // Heading: one-to-three leading '#'.
    let hashes = trimmed.chars().take_while(|&c| c == '#').count();
    if (1..=3).contains(&hashes) && trimmed.chars().nth(hashes) == Some(' ') {
        let text = trimmed[hashes + 1..].trim();
        for chunk in wrap_str(text, w) {
            let line = Line::from(vec![
                bar(),
                Span::styled(chunk.clone(), Style::default().fg(head_c).add_modifier(Modifier::BOLD)),
            ]);
            out.push((chunk, line));
        }
        return out;
    }
    // Bullet: "- " / "* " → "• "
    if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
        let mut first = true;
        for chunk in wrap_str(rest, w.saturating_sub(2)) {
            let marker = if first { "• " } else { "  " };
            let mut spans = vec![bar(), Span::styled(marker, Style::default().fg(gutter))];
            spans.extend(md_inline(&chunk, Style::default().fg(body_c), code_c));
            out.push((format!("{marker}{chunk}"), Line::from(spans)));
            first = false;
        }
        return out;
    }
    // Blockquote: "> "
    if let Some(rest) = trimmed.strip_prefix("> ") {
        for chunk in wrap_str(rest, w.saturating_sub(2)) {
            let line = Line::from(vec![
                bar(),
                Span::styled("│ ", Style::default().fg(quote_c)),
                Span::styled(chunk.clone(), Style::default().fg(quote_c).add_modifier(Modifier::ITALIC)),
            ]);
            out.push((chunk, line));
        }
        return out;
    }
    // Plain paragraph with inline styling.
    for chunk in wrap_str(raw, w) {
        let mut spans = vec![bar()];
        spans.extend(md_inline(&chunk, Style::default().fg(body_c), code_c));
        out.push((chunk, Line::from(spans)));
    }
    out
}

pub(super) fn draw_ai_chat(f: &mut Frame, area: Rect, app: &mut App) {
    let lang = app.lang;
    // How this window presents itself: the action that opened it, and whether
    // the local model or crmaine is answering.
    let skin = if let Popup::AiChat { skin, .. } = &app.popup {
        skin.clone()
    } else {
        ChatSkin::of(ChatMode::Ai)
    };
    let width: u16 = 76u16.min(area.width.saturating_sub(2));
    let height = area.height.saturating_sub(2).max(8);
    let rect = centered_rect(width, height, area);
    clear_popup(f, rect);
    // Each backend wears its own colour, so the frame alone says who is
    // answering: crmaine's signature carmine (the same frame the remote pane
    // wears), and cyan for the local model.
    let accent = text_tone(if skin.simple { AI_SIMPLE } else { CRMAINE }, theme().popup_bg);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(Style::default().fg(accent).add_modifier(Modifier::BOLD))
        .style(popup_style())
        .title(Line::from(vec![
            Span::styled(" ◈ ", Style::default().fg(accent).add_modifier(Modifier::BOLD)),
            Span::styled(
                format!("{} ", skin.title),
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ),
        ]))
        .title_bottom(tr(
            lang,
            " Enter=send  Shift+Enter=newline  Ctrl+V=paste  Ctrl+R=history  Esc=stop/close ",
            " Enter=送信  Shift+Enter=改行  Ctrl+V=貼り付け  Ctrl+R=履歴  Esc=中断/閉じる ",
        ));
    let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
    f.render_widget(block, rect);
    let body_w = inner.width.max(1) as usize;

    // The input can be several lines (Alt+Enter); the transcript gives up a row
    // per extra input line, capped so a huge paste can't swallow the answer.
    // Wrapped, not just split: a long line typed or pasted in one piece used
    // to run off the right-hand edge, so what had been typed could not be
    // read back. Capped, so a huge paste still leaves the answer on screen —
    // and it is the *end* that is kept, which is where the caret is.
    let input_wrapped: Vec<String> = if let Popup::AiChat { input, .. } = &app.popup {
        wrap_input(input, inner.width.saturating_sub(2) as usize)
    } else {
        Vec::new()
    };
    let input_rows = input_wrapped.len().clamp(1, 8);
    // Pasted images get their own row above the input, so the count is visible
    // before sending rather than only in the transient status message.
    let attach_n = app.chat_attachments.len();
    let attach_rows = u16::from(attach_n > 0);
    let view_h = inner.height.saturating_sub(input_rows as u16 + attach_rows) as usize;

    let mut flat: Vec<String> = Vec::new();
    let mut shown: Vec<Line> = Vec::new();
    let mut off = 0usize;
    if let Popup::AiChat { log, scroll, pending, sel, .. } = &mut app.popup {
        // Flat plain-text lines (for copying) and their styled counterparts.
        // Each turn is a speaker header line followed by the wrapped body,
        // indented — the "crmaine - Ajent" name is too long to sit inline.
        let mut styled: Vec<Line> = Vec::new();
        // Message text must contrast with the popup ground under any theme.
        let body_c = readable_on(theme().popup_bg);
        let source_c = Color::Rgb(150, 175, 205);
        let dim_c = muted_on(theme().popup_bg);
        for m in log.iter() {
            // The assistant signs with the backend that actually answered — a
            // reply from the local model must not read as crmaine's work.
            let (glyph, name, name_c) = if m.user {
                ("▍", tr(lang, "you", "あなた"), text_tone(theme().accent, theme().popup_bg))
            } else if skin.simple {
                ("◆", "AI - simple", accent)
            } else {
                ("◆", tr(lang, "crmaine", "カーマイン"), accent)
            };
            styled.push(Line::from(vec![
                Span::styled(format!("{glyph} "), Style::default().fg(name_c).add_modifier(Modifier::BOLD)),
                Span::styled(name.to_string(), Style::default().fg(name_c).add_modifier(Modifier::BOLD)),
            ]));
            flat.push(name.to_string());
            // Once crmaine's "— sources —" rule appears, the rest of the turn is
            // its citation list; render those quietly and in a link-ish blue.
            let mut in_sources = false;
            let mut in_code = false;
            for raw in m.text.split('\n') {
                if raw.trim() == "— sources —" {
                    in_sources = true;
                    styled.push(Line::from(vec![
                        Span::styled("  ", Style::default()),
                        Span::styled(
                            tr(lang, "sources", "参照元"),
                            Style::default().fg(dim_c).add_modifier(Modifier::BOLD),
                        ),
                    ]));
                    flat.push(raw.to_string());
                    continue;
                }
                // The assistant's prose is Markdown; the user's text and the
                // citation list stay literal.
                if !m.user && !in_sources {
                    for (plain, line) in md_body_line(raw, body_w, name_c, body_c, &mut in_code) {
                        styled.push(line);
                        flat.push(plain);
                    }
                    continue;
                }
                let text_c = if in_sources { source_c } else { body_c };
                for chunk in wrap_str(raw, body_w.saturating_sub(2)) {
                    styled.push(Line::from(vec![
                        // A thin gutter in the speaker's colour gives the thread
                        // a chat feel without boxing every message.
                        Span::styled("▏ ", Style::default().fg(name_c)),
                        Span::styled(chunk.clone(), Style::default().fg(text_c)),
                    ]));
                    flat.push(chunk);
                }
            }
            styled.push(Line::from(""));
            flat.push(String::new());
        }
        if *pending {
            // A spinner in the backend's colour, driven off the wall clock so it
            // turns while the answer is in flight (the loop force-repaints
            // meanwhile). See [`spinner_frame`] for why it is not braille.
            let frame = spinner_frame(app.startup_at.elapsed().as_millis());
            let label = tr(lang, "AI - simple is thinking…", "AI - simple が考えています…");
            styled.push(Line::from(vec![
                Span::styled(
                    format!("{frame} "),
                    Style::default().fg(accent).add_modifier(Modifier::BOLD),
                ),
                Span::styled(label, Style::default().fg(dim_c).add_modifier(Modifier::ITALIC)),
            ]));
            flat.push(String::new());
        }
        let max_scroll = flat.len().saturating_sub(view_h);
        off = (*scroll).min(max_scroll);
        *scroll = off; // usize::MAX means "stick to bottom"; clamp it here

        let sel_range = sel.map(|(a, b)| (a.min(b), a.max(b)));
        for (i, line) in styled.into_iter().enumerate().skip(off).take(view_h) {
            let selected = sel_range.map(|(a, b)| i >= a && i <= b).unwrap_or(false);
            shown.push(if selected {
                line.style(Style::default().bg(theme().selected_bg))
            } else {
                line
            });
        }
    }

    // Stash the geometry so a mouse drag can map to a line range and copy it.
    app.ai_rect = Rect::new(inner.x, inner.y, inner.width, view_h as u16);
    app.ai_scroll = off;
    app.ai_lines = flat;

    f.render_widget(Paragraph::new(shown), app.ai_rect);
    if attach_rows > 0 {
        let label = match lang {
            Lang::Ja => format!("画像 {attach_n} 枚"),
            Lang::En if attach_n == 1 => "1 image".to_string(),
            Lang::En => format!("{attach_n} images"),
        };
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                format!("▣ {label}"),
                Style::default().fg(accent).add_modifier(Modifier::BOLD),
            ))),
            Rect::new(inner.x, inner.y + view_h as u16, inner.width, 1),
        );
    }
    // The input, possibly several lines. A "> " prompt on the first row, aligned
    // continuation on the rest, and a block caret at the very end.
    let in_style = Style::default()
        .fg(readable_on(theme().selected_bg))
        .add_modifier(Modifier::BOLD)
        .bg(theme().selected_bg);
    // The tail of it: with more than fits, the end is what is being typed.
    let first = input_wrapped.len().saturating_sub(input_rows);
    let last = input_wrapped.len().saturating_sub(1);
    let mut in_lines: Vec<Line> = Vec::with_capacity(input_rows);
    for (i, seg) in input_wrapped.iter().enumerate().skip(first) {
        let prefix = if i == 0 { "> " } else { "  " };
        let caret = if i == last { "\u{2588}" } else { "" };
        in_lines.push(Line::from(Span::styled(format!("{prefix}{seg}{caret}"), in_style)));
    }
    f.render_widget(
        Paragraph::new(in_lines).style(Style::default().bg(theme().selected_bg)),
        Rect::new(inner.x, inner.y + view_h as u16 + attach_rows, inner.width, input_rows as u16),
    );
}

/// What is being typed, laid out in rows of `cols` columns.
///
/// Explicit line breaks split; anything longer than the width wraps, because
/// a prompt you cannot read back is a prompt you cannot correct. Measured in
/// columns rather than characters, so a line of Japanese wraps where it looks
/// like it should.
pub(super) fn wrap_input(text: &str, cols: usize) -> Vec<String> {
    let mut out = Vec::new();
    for seg in text.split('\n') {
        if seg.is_empty() || cols == 0 {
            out.push(String::new());
            continue;
        }
        let mut cur = String::new();
        let mut w = 0usize;
        for ch in seg.chars() {
            let cw = cian_core::textops::char_cols(ch, w);
            if w + cw > cols {
                out.push(std::mem::take(&mut cur));
                w = 0;
            }
            cur.push(ch);
            w += cw;
        }
        out.push(cur);
    }
    out
}

/// The operation queue (`:queue`): the running op with its progress and
/// stall age, then everything waiting its turn.
pub(super) fn draw_op_queue(f: &mut Frame, area: Rect, app: &mut App) {
    let lang = app.lang;
    let cursor = match &app.popup {
        Popup::OpQueue { cursor } => *cursor,
        _ => return,
    };
    let w = 60u16.min(area.width.saturating_sub(2));
    let n_rows = 1 + app.op_queue.len();
    let h = (n_rows as u16 + 4).clamp(6, area.height.saturating_sub(2));
    let inner = popup_frame(
        f,
        area,
        w,
        h,
        tr(lang, " operation queue ", " 操作キュー "),
        tr(lang, " x=stop/remove (x again=abandon)  Esc ", " x=停止/削除（再度x=強制終了）  Esc "),
    );
    let body_c = readable_on(theme().popup_bg);
    let mut lines: Vec<Line> = Vec::new();
    // Row 0: the runner.
    match &app.op_job {
        Some(job) => {
            let p = &job.latest;
            let pct = if let Some(f) = (p.bytes_done * 100).checked_div(p.bytes_total) {
                format!("{}%", f.min(100))
            } else {
                format!("{}/{}", p.files_done, p.files_total)
            };
            let stalled = app.op_stalled();
            let state = if job.cancel_requested.is_some() {
                tr(lang, "stopping…", "停止中…").to_string()
            } else if stalled {
                let s = job.last_progress.elapsed().as_secs();
                if lang == Lang::Ja { format!("⚠ 停滞 {}秒", s) } else { format!("⚠ stalled {}s", s) }
            } else {
                tr(lang, "running", "実行中").to_string()
            };
            let c = if stalled { Color::Rgb(235, 200, 100) } else { Color::Rgb(130, 205, 150) };
            lines.push(Line::from(vec![
                Span::styled(if cursor == 0 { "▶ " } else { "  " }, Style::default().fg(text_tone(theme().accent, theme().popup_bg))),
                Span::styled(format!("{} {} ", job.label, pct), Style::default().fg(body_c).add_modifier(Modifier::BOLD)),
                Span::styled(state, Style::default().fg(c)),
            ]));
        }
        None => lines.push(Line::from(Span::styled(
            tr(lang, "  (nothing running)", "  （実行中なし）"),
            Style::default().fg(dim_text(theme().popup_bg)),
        ))),
    }
    // The waiting line.
    for (i, q) in app.op_queue.iter().enumerate() {
        let sel = cursor == i + 1;
        lines.push(Line::from(vec![
            Span::styled(if sel { "▶ " } else { "  " }, Style::default().fg(text_tone(theme().accent, theme().popup_bg))),
            Span::styled(
                format!("{}. {}", i + 1, q.label),
                Style::default().fg(if sel { body_c } else { dim_text(theme().popup_bg) }),
            ),
        ]));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

/// The UI-toggles menu: each switch with its current state, cursor-highlighted.
pub(super) fn draw_toggles(f: &mut Frame, area: Rect, app: &App) {
    let lang = app.lang;
    let Popup::Toggles { cursor } = &app.popup else { return };
let cursor = *cursor;
let rows = app.toggle_rows();
let width: u16 = 42u16.min(area.width.saturating_sub(2));
let height = (rows.len() as u16 + 3).clamp(5, area.height.saturating_sub(2));
let rect = centered_rect(width, height, area);
clear_popup(f, rect);
let block = Block::default()
    .borders(Borders::ALL)
    .border_type(border_type())
    .border_style(accent_on_popup())
    .style(popup_style())
    .title(tr(lang, " toggles ", " トグル "))
    .title_bottom(tr(lang, " Enter/Space=flip  ↑↓  Esc ", " Enter/Space=切替  ↑↓  Esc "));
let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
f.render_widget(block, rect);

let body_c = readable_on(theme().popup_bg);
let dim_c = muted_on(theme().popup_bg);
let on_c = text_tone(Color::Rgb(130, 205, 150), theme().popup_bg);
let w = inner.width as usize;
let mut lines: Vec<Line> = Vec::new();
for (i, (_, label, state, on)) in rows.iter().enumerate() {
    let sel = i == cursor;
    let marker = if sel { "▶ " } else { "  " };
    // Right-align the state text on the row.
    // **桁で測る。** 字数で測っていたので、日本語のラベル（1字2桁）では
    // 右詰めした状態の文字が枠の外へ押し出され、**どのスイッチも ON / OFF が
    // 一つも見えていなかった**。英語は字数と桁数が同じなので出ない。
    let pad = w.saturating_sub(2 + crate::util::width(label) + crate::util::width(state)).max(1);
    let label_style = if sel {
        Style::default().fg(readable_on(theme().selected_bg)).bg(theme().selected_bg).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(body_c)
    };
    let state_style = if *on {
        Style::default().fg(on_c).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(dim_c)
    };
    lines.push(Line::from(vec![
        Span::styled(marker, Style::default().fg(text_tone(theme().accent, theme().popup_bg))),
        Span::styled(label.clone(), label_style),
        Span::raw(" ".repeat(pad)),
        Span::styled(state.clone(), state_style),
    ]));
}
f.render_widget(Paragraph::new(lines), inner);
}

/// The chat history picker: past conversations this session, newest first.
pub(super) fn draw_ai_history(f: &mut Frame, area: Rect, app: &App) {
    let lang = app.lang;
    let Popup::AiHistory { cursor } = &app.popup else { return };
let cursor = *cursor;
// This list mixes both backends' conversations, so it wears neither one's
// colour — each row carries its own badge instead.
let frame_c = text_tone(theme().accent, theme().popup_bg);
let dim_c = muted_on(theme().popup_bg);
let width: u16 = 72u16.min(area.width.saturating_sub(2));
let height = (app.ai_history.len() as u16 + 3).clamp(6, area.height.saturating_sub(2));
let rect = centered_rect(width, height, area);
clear_popup(f, rect);
let block = Block::default()
    .borders(Borders::ALL)
    .border_type(border_type())
    .border_style(Style::default().fg(frame_c).add_modifier(Modifier::BOLD))
    .style(popup_style())
    .title(tr(lang, " chat history ", " チャット履歴 "))
    .title_bottom(tr(lang, " Enter=open  d=delete  ↑↓  Esc ", " Enter=開く  d=削除  ↑↓  Esc "));
let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
f.render_widget(block, rect);

let body_c = readable_on(theme().popup_bg);
let view_h = inner.height as usize;
let first = if cursor >= view_h { cursor + 1 - view_h } else { 0 };
let mut lines: Vec<Line> = Vec::new();
for (i, c) in app.ai_history.iter().enumerate().skip(first).take(view_h) {
    let sel = i == cursor;
    let log = c.log();
    let title = App::ai_history_title(log);
    let turns = log.iter().filter(|m| m.user).count();
    let marker = if sel { "▶ " } else { "  " };
    let badge = format!("{:<6} ", c.mode().badge());
    let title_style = if sel {
        Style::default()
            .fg(readable_on(theme().selected_bg))
            .bg(theme().selected_bg)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(body_c)
    };
    lines.push(Line::from(vec![
        Span::styled(marker, Style::default().fg(frame_c)),
        Span::styled(badge, Style::default().fg(dim_c)),
        Span::styled(title, title_style),
        Span::styled(format!("  ({turns})"), Style::default().fg(dim_c)),
    ]));
}
f.render_widget(Paragraph::new(lines), inner);
}

/// The editable commit-message preview. `editing` shows a caret and a different
/// footer; otherwise it is a read-only preview with commit / edit / cancel keys.
pub(super) fn draw_commit_message(f: &mut Frame, area: Rect, app: &mut App) {
    let lang = app.lang;
    let Popup::CommitMessage { buffer, stat, editing, drafted, .. } = &app.popup else { return };
let editing = *editing;
let drafted = *drafted;
let width: u16 = 80u16.min(area.width.saturating_sub(2));
let height = area.height.saturating_sub(2).clamp(10, 30);
let rect = centered_rect(width, height, area);
clear_popup(f, rect);
let title = match (drafted, editing) {
    (true, true) => tr(lang, " Draft commit message. editing ", " コミットメッセージ生成 — 編集中 "),
    (true, false) => tr(lang, " Draft commit message ", " コミットメッセージ生成 "),
    (false, true) => tr(lang, " Commit message. editing ", " コミットメッセージ。編集中 "),
    (false, false) => tr(lang, " Commit message ", " コミットメッセージ "),
};
let footer = if editing {
    tr(lang, " type to edit   Enter=newline   Esc=done editing ",
          " 入力で編集   Enter=改行   Esc=編集終了 ")
} else {
    tr(lang, " Enter/c=commit   e=edit   Esc=cancel ",
          " Enter/c=コミット   e=編集   Esc=取消 ")
};
let block = Block::default()
    .borders(Borders::ALL)
    .border_type(border_type())
    .border_style(Style::default().fg(text_tone(AI_SIMPLE, theme().popup_bg)).add_modifier(Modifier::BOLD))
    .style(popup_style())
    .title(title)
    .title_bottom(footer);
let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
f.render_widget(block, rect);

let body_w = inner.width.max(1) as usize;
let mut lines: Vec<Line> = Vec::new();
// **Where it goes.** `:commit` is one word for git and for svn now, and the
// two do not cost the same: this one stays on the machine, while svn's is on
// the server the moment it succeeds. This popup is git's, so it says so —
// svn's own prompt says the other half (`svn_commit_prompt`).
lines.push(Line::from(Span::styled(
    tr(lang, "commits to the repository here", "手元のリポジトリに記録します").to_string(),
    Style::default().fg(dim_text(theme().popup_bg)),
)));
lines.push(Line::from(""));
// The staged-files summary, quietly, so the reviewer sees what it covers.
if !stat.is_empty() {
    for raw in stat.lines() {
        for chunk in wrap_str(raw, body_w) {
            lines.push(Line::from(Span::styled(
                chunk,
                Style::default().fg(muted_on(theme().popup_bg)),
            )));
        }
    }
    lines.push(Line::from(Span::styled(
        "─".repeat(body_w.min(60)),
        Style::default().fg(dim_text(theme().popup_bg)),
    )));
}
// The message itself. A trailing block marks the edit point when editing.
let subject_c = readable_on(theme().popup_bg);
let body_c = muted_on(theme().popup_bg);
let shown = if editing { format!("{}\u{2588}", buffer) } else { buffer.clone() };
for (i, raw) in shown.split('\n').enumerate() {
    let c = if i == 0 { subject_c } else { body_c };
    let modifier = if i == 0 { Modifier::BOLD } else { Modifier::empty() };
    let wrapped = wrap_str(raw, body_w);
    if wrapped.is_empty() {
        lines.push(Line::from(""));
    }
    for chunk in wrapped {
        lines.push(Line::from(Span::styled(chunk, Style::default().fg(c).add_modifier(modifier))));
    }
}
f.render_widget(Paragraph::new(lines), inner);
}
