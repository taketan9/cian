//! AI の会話・会話の履歴・コミットのメッセージのダイアログを描く。

use super::*;

/// 1行の中の Markdown の太字とコードを、色付きの文字に変える。折り返しをまたぐ記法は、記号のまま表示する。
pub(super) fn md_inline(text: &str, base: Style, code_c: Color) -> Vec<Span<'static>> {
    let chars: Vec<char> = text.chars().collect();
    let mut spans: Vec<Span> = Vec::new();
    let mut buf = String::new();
    let mut i = 0;
    while i < chars.len() {
        // 行の中のコード（`...`）。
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
        // 太字（アスタリスク2つで囲んだ文字）。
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

/// AI の答えの1行を Markdown として折り返し、色付きの行と、コピーとスクロールに使う平文の組を返す。
/// `in_code` はコードブロックの中かを次の行へ引き継ぎ、`gutter` は話し手を示す縦棒の色である。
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

    // ``` の行はコードブロックの始まりか終わりである。状態を切り替え、薄い線を描く。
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
    // 見出し。行頭の # が1〜3個の行である。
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
    // 箇条書き。「- 」と「* 」の行頭を「• 」に置き換える。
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
    // 引用。「> 」で始まる行である。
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
    // 普通の段落。行の中の太字とコードだけに色を付ける。
    for chunk in wrap_str(raw, w) {
        let mut spans = vec![bar()];
        spans.extend(md_inline(&chunk, Style::default().fg(body_c), code_c));
        out.push((chunk, Line::from(spans)));
    }
    out
}

/// AI との会話のパネルの枠を作る。答える側ごとに枠の色を変え、枠だけで誰が答えるかが分かるようにする。
fn chat_block(skin: &ChatSkin, accent: Color, lang: Lang) -> Block<'static> {
    Block::default()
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
        ))
}

/// 会話の記録を、色付きの行とコピー用の平文の行に組む。発言ごとに話し手の見出しと、折り返した本文を置く。
fn chat_transcript(log: &[ChatMsg], simple: bool, accent: Color, lang: Lang, body_w: usize, styled: &mut Vec<Line<'static>>, flat: &mut Vec<String>) {
    let body_c = readable_on(theme().popup_bg);
    let source_c = Color::Rgb(150, 175, 205);
    let dim_c = muted_on(theme().popup_bg);
    for m in log.iter() {
        // 答えには、実際に答えた側の名前を付ける。
        let (glyph, name, name_c) = if m.user {
            ("▍", tr(lang, "you", "あなた"), text_tone(theme().accent, theme().popup_bg))
        } else if simple {
            ("◆", "AI - simple", accent)
        } else {
            ("◆", tr(lang, "crmaine", "カーマイン"), accent)
        };
        styled.push(Line::from(vec![
            Span::styled(format!("{glyph} "), Style::default().fg(name_c).add_modifier(Modifier::BOLD)),
            Span::styled(name.to_string(), Style::default().fg(name_c).add_modifier(Modifier::BOLD)),
        ]));
        flat.push(name.to_string());
        // 「sources」の見出しの行より後ろは参照元の一覧として、控えめな青で描く。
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
            // 答えの本文は Markdown として描き、利用者の文と参照元は文字どおりに描く。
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
                    Span::styled("▏ ", Style::default().fg(name_c)),
                    Span::styled(chunk.clone(), Style::default().fg(text_c)),
                ]));
                flat.push(chunk);
            }
        }
        styled.push(Line::from(""));
        flat.push(String::new());
    }
}

/// 入力欄を描く。先頭の行に「> 」を付け、末尾にカーソルを描く。入りきらない場合は末尾の行を表示する。
fn draw_chat_input(f: &mut Frame, area: Rect, input_wrapped: &[String], input_rows: usize) {
    let in_style = Style::default()
        .fg(readable_on(theme().selected_bg))
        .add_modifier(Modifier::BOLD)
        .bg(theme().selected_bg);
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
        area,
    );
}

pub(super) fn draw_ai_chat(f: &mut Frame, area: Rect, app: &mut App) {
    let lang = app.lang;
    // ダイアログの題名と色を決める情報を取り出す。開いた操作と、答える側（内蔵の AI か crmaine か）で変わる。
    let skin = if let Popup::AiChat { skin, .. } = &app.popup {
        skin.clone()
    } else {
        ChatSkin::of(ChatMode::Ai)
    };
    let width: u16 = 76u16.min(area.width.saturating_sub(2));
    let height = area.height.saturating_sub(2).max(8);
    let rect = centered_rect(width, height, area);
    clear_popup(f, rect);
    let accent = text_tone(if skin.simple { AI_SIMPLE } else { CRMAINE }, theme().popup_bg);
    let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
    f.render_widget(chat_block(&skin, accent, lang), rect);
    let body_w = inner.width.max(1) as usize;

    // 入力は折り返して複数行にする。会話の表示を残すため、行数は8行までにする。
    let input_wrapped: Vec<String> = if let Popup::AiChat { input, .. } = &app.popup {
        wrap_input(input, inner.width.saturating_sub(2) as usize)
    } else {
        Vec::new()
    };
    let input_rows = input_wrapped.len().clamp(1, 8);
    // 貼り付けた画像の枚数は、入力欄の上の1行に表示する。
    let attach_n = app.chat_attachments.len();
    let attach_rows = u16::from(attach_n > 0);
    let view_h = inner.height.saturating_sub(input_rows as u16 + attach_rows) as usize;

    let mut flat: Vec<String> = Vec::new();
    let mut shown: Vec<Line> = Vec::new();
    let mut off = 0usize;
    if let Popup::AiChat { log, scroll, pending, sel, .. } = &mut app.popup {
        let mut styled: Vec<Line> = Vec::new();
        chat_transcript(log, skin.simple, accent, lang, body_w, &mut styled, &mut flat);
        if *pending {
            // 答えを待つ間は、答える側の色で回る印を表示する。
            let frame = spinner_frame(app.startup_at.elapsed().as_millis());
            let label = tr(lang, "AI - simple is thinking…", "AI - simple が考えています…");
            styled.push(Line::from(vec![
                Span::styled(
                    format!("{frame} "),
                    Style::default().fg(accent).add_modifier(Modifier::BOLD),
                ),
                Span::styled(label, Style::default().fg(muted_on(theme().popup_bg)).add_modifier(Modifier::ITALIC)),
            ]));
            flat.push(String::new());
        }
        let max_scroll = flat.len().saturating_sub(view_h);
        off = (*scroll).min(max_scroll);
        *scroll = off; // usize::MAX は「末尾を表示する」という指定のため、表示できる範囲に収める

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

    // マウスのドラッグを行の範囲に直してコピーできるよう、表示位置と行の文字を保存する。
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
    let input_area = Rect::new(inner.x, inner.y + view_h as u16 + attach_rows, inner.width, input_rows as u16);
    draw_chat_input(f, input_area, &input_wrapped, input_rows);
}

/// 入力中の文を `cols` 桁の行に分ける。改行で分け、幅を超える行は折り返して全文を読めるようにする。
/// 文字数ではなく桁数で測る。日本語は1文字が2桁のため、文字数では折り返しの位置がずれる。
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

/// `:queue` の画面を描く。実行中の操作の進み具合と停滞の時間を先頭に、待っている操作を続けて並べる。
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
    // 先頭の行は実行中の操作である。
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
    // 待っている操作の行である。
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

/// トグルのメニューを描く。項目ごとに今の状態を出し、カーソルの行を強調する。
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
    // 状態の文字を右端に揃える。余白は文字数ではなく桁数で測る。
    // 文字数で測ると、日本語の項目では ON / OFF が枠の外へ出て表示されない。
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

/// 会話の履歴の一覧を描く。新しい会話から順に並べる。
pub(super) fn draw_ai_history(f: &mut Frame, area: Rect, app: &App) {
    let lang = app.lang;
    let Popup::AiHistory { cursor } = &app.popup else { return };
let cursor = *cursor;
// 内蔵の AI と crmaine の会話が混ざるため、枠にはどちらの色も使わず、行ごとに印を付ける。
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

/// コミットのメッセージの画面を描く。`editing` が true ならカーソルを出し、編集用の操作の案内を表示する。
/// false なら参照のみの表示になり、コミット・編集・中止のキーを案内する。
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
// 送り先を書く。`:commit` は git と svn で同じ名前だが、git の記録は手元だけに残る。
// サーバーへ送る svn の案内は、`svn_commit_prompt` の入力の欄に書く。
lines.push(Line::from(Span::styled(
    tr(lang, "commits to the repository here", "手元のリポジトリに記録します").to_string(),
    Style::default().fg(dim_text(theme().popup_bg)),
)));
lines.push(Line::from(""));
// ステージ済みのファイルの要約を控えめな色で出し、コミットの範囲を確認できるようにする。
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
// メッセージの本文を描く。編集中は、入力の位置を示す四角を末尾に付ける。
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
