//! テーマの選択と、エディタのモードと入力欄を描く。

use super::*;

/// The theme gallery. The active theme is already applied live (the global
/// was swapped as the cursor moved), so the popup itself renders in the
/// previewed palette; a swatch row lets palettes be compared at a glance.
pub(super) fn draw_theme_picker(f: &mut Frame, area: Rect, popup: &mut Popup, lang: Lang) {
    let Popup::ThemePicker { cursor, scope } = popup else { return };
    let names = crate::theme::THEME_NAMES;
    let pane_scope = matches!(scope, ThemeScope::Pane { .. });
    let w = 46u16.min(area.width);
    let h = (names.len() as u16 + 4).min(area.height.saturating_sub(2)).max(8);
    let rect = centered_rect(w, h, area);
    clear_popup(f, rect);
    f.render_widget(Block::default().style(popup_style()), rect);
    let title = match scope {
        ThemeScope::App { .. } => tr(lang, " theme. whole app ", " テーマ。全体 "),
        ThemeScope::Pane { side, .. } if *side == 0 => tr(lang, " theme. left pane ", " テーマ。左ペイン "),
        ThemeScope::Pane { .. } => tr(lang, " theme. right pane ", " テーマ。右ペイン "),
    };
    let footer = if pane_scope {
        tr(lang, " j/k=preview  Enter=keep  x=follow app  Esc=cancel ",
                 " j/k=プレビュー  Enter=決定  x=全体に従う  Esc=取消 ")
    } else {
        tr(lang, " j/k=preview  Enter=keep  Esc=cancel ",
                 " j/k=プレビュー  Enter=決定  Esc=取消 ")
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(accent_on_popup())
        .title(title)
        .title_bottom(footer);
    let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
    f.render_widget(block, rect);
    let view_h = inner.height as usize;
    let scroll = cursor.saturating_sub(view_h.saturating_sub(1)).min(*cursor);
    let mut lines: Vec<Line> = Vec::new();
    for (i, name) in names.iter().enumerate().skip(scroll).take(view_h) {
        let sel = i == *cursor;
        let pal = crate::theme::theme_preset(name).unwrap_or_default();
        // A compact swatch: directory / code / archive / executable accents.
        let sw = |c: Color| Span::styled("█", Style::default().fg(c));
        let name_style = if sel {
            accent_on_popup()
        } else {
            Style::default().fg(text_tone(theme().file.plain, theme().popup_bg))
        };
        lines.push(Line::from(vec![
            Span::styled(if sel { "▸ " } else { "  " }, name_style),
            Span::styled(pad_to(name, 20), name_style),
            sw(pal.file.directory), sw(pal.file.code), sw(pal.file.archive),
            sw(pal.file.executable), sw(pal.accent),
        ]));
    }
    f.render_widget(Paragraph::new(lines), inner);
}

/// What is half-typed at the editor panel, if anything: the `:` line, the
/// `/` search, a block insert, or the count and operator of a vi command
/// still being spelled out.
///
/// Its own function because the row it goes on depends on where the panel
/// is: inside the frame when the panel fills the window, and on cian's own
/// prompt line when it is docked in a pane — the line `:` and `/` use in the
/// file panes, so everything typed at cian is typed in the same place.
pub(crate) fn editor_prompt(popup: &Popup, lang: Lang) -> Option<String> {
    let Popup::Viewer {
        editing, sub_walk, block_input, sub_input, find_input, count, pending, replace, ..
    } = popup
    else {
        return None;
    };
    // The replace bar comes first: while it is open it is what is being typed
    // into, and everything below describes something else.
    if let Some(r) = replace {
        return Some(replace_bar_line(r, lang));
    }
    editor_prompt_parts(
        *editing,
        sub_walk.as_deref(),
        block_input.as_deref(),
        sub_input.as_deref(),
        find_input.as_deref(),
        *count,
        *pending,
        lang,
    )
}

/// The replace bar as one line: the two fields with the caret in the one being
/// typed into, the three switches with the ones that are on filled in, and the
/// keys that act. It has to fit a narrow window, so the switches are two
/// characters each and the key list is the shortest form that still names
/// them.
pub(super) fn replace_bar_line(r: &crate::ReplaceBar, lang: Lang) -> String {
    let caret = |s: &str, here: bool| if here { format!("{s}▏") } else { s.to_string() };
    let sw = |on: bool, label: &str| format!("{}{}", if on { "☑" } else { "☐" }, label);
    let (find, with) = (tr(lang, "find", "置換前"), tr(lang, "with", "置換後"));
    use cian_core::substitute::Pattern;
    // Named rather than ticked: it is one question with three answers, and a
    // box that is sometimes "wildcard" cannot be a box.
    let how = match r.pattern {
        Pattern::Plain => tr(lang, "as typed", "文字通り"),
        Pattern::Wildcard => tr(lang, "* ? wildcard", "ワイルドカード(*?)"),
        Pattern::Regex => tr(lang, "regex", "正規表現"),
    };
    format!(
        "{find} {}   {with} {}   {}{} {} {}   {}",
        caret(&r.find, !r.in_with),
        caret(&r.with, r.in_with),
        how,
        tr(lang, "(M-r)", "(M-r)"),
        sw(r.case_sensitive, tr(lang, "Aa(M-c)", "大小区別(M-c)")),
        sw(r.word, tr(lang, "word(M-w)", "単語(M-w)")),
        tr(
            lang,
            "Enter=this one  S-Enter=all  M-n=next  Tab=field  Esc",
            "Enter=1件ずつ  S-Enter=すべて  M-n=次へ  Tab=欄移動  Esc=閉じる",
        ),
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn editor_prompt_parts(
    editing: bool,
    sub_walk: Option<&SubWalk>,
    block_input: Option<&BlockInput>,
    sub_input: Option<&str>,
    find_input: Option<&str>,
    count: Option<usize>,
    pending: Option<char>,
    lang: Lang,
) -> Option<String> {
    let editing = &editing;
    if *editing || sub_walk.is_some() {
        None
    } else if let Some(b) = block_input {
        let what = match b.kind {
            crate::BlockEdit::Insert => tr(lang, "insert ▏", "左端に挿入 ▏"),
            crate::BlockEdit::Append => tr(lang, "append ▕", "右端に追記 ▕"),
            crate::BlockEdit::Replace => tr(lang, "replace ▊", "矩形を置換 ▊"),
            crate::BlockEdit::LineStart => tr(lang, "line start ▏", "各行の先頭 ▏"),
            crate::BlockEdit::LineEnd => tr(lang, "line end ▕", "各行の末尾 ▕"),
        };
        // A line selection has no column to report; a rectangle does.
        let ragged = matches!(b.kind, crate::BlockEdit::LineStart | crate::BlockEdit::LineEnd);
        let rows = b.block.bottom - b.block.top + 1;
        Some(format!(
            "{} {}_   {}",
            what,
            b.text,
            match (ragged, lang == Lang::Ja) {
                (true, true) => format!("({rows} 行)"),
                (true, false) => format!("({rows} lines)"),
                (false, true) => format!("({rows} 行, {} 桁目)", b.block.left + 1),
                (false, false) => format!("({rows} lines, col {})", b.block.left + 1),
            }
        ))
    } else if let Some(cmd) = sub_input {
        // What the prompt takes, shown rather than assumed: the replace form
        // first, then the word commands, because a blank prompt with no menu
        // is a prompt you have to have read the manual to use.
        // The menu is for someone who has not started yet. Once there is
        // something typed, it is the typed text that has to be readable, and
        // a wall of vocabulary beside it is only in the way.
        Some(if cmd.is_empty() {
            format!(
                ":_   {}",
                tr(lang,
                   "s/old/new/[gci] · w wq q q! · preview block outline ws sort uniq han zen expand[ all] unexpand reindent lf crlf",
                   "s/old/new/[gci] · w wq q q! · preview block outline ws sort uniq han zen expand[ all] unexpand reindent lf crlf"),
            )
        } else if cmd.starts_with('s') {
            // Mid-replace, the flags are the part still to be decided — and
            // the whole reason `r` seeded the prompt was so they would be.
            format!(
                ":{}_   {}",
                cmd,
                tr(lang,
                   "flags: g all on a line · c confirm each · i ignore case",
                   "フラグ: g 行内すべて · c 1件ずつ確認 · i 大小無視"),
            )
        } else {
            format!(":{}_", cmd)
        })
    } else if let Some(q) = find_input {
        Some(format!("/{}_", q))
    } else if count.is_some() || pending.is_some() {
        // A half-typed command — the `4` of `48G`, the `d` of `d3d`, the `z`
        // of `zz`. vi shows nothing here and leaves you to remember what you
        // have pressed; on a full-screen file that is a guess.
        let typed = format!(
            "{}{}",
            pending.map(String::from).unwrap_or_default(),
            count.map(|c| c.to_string()).unwrap_or_default(),
        );
        Some(format!(
            "{typed}_   {}",
            match pending {
                Some('z') => tr(lang, "z: a fold · zz zt zb the cursor line", "z: 折りたたみ · zz zt zb カーソル行の位置"),
                Some('d') => tr(lang, "d again deletes the line", "もう一度 d で行削除"),
                Some(_) => tr(lang, "Esc cancels", "Esc で取消"),
                None => tr(
                    lang,
                    "G line · j k l h · w b · } { · Esc cancels",
                    "G 行番号へ · j k l h · w b · } { · Esc で取消",
                ),
            }
        ))
    } else {
        None
    }
}

/// Where the cursor is in the editor panel, as a human counts it: the line,
/// and the column *the screen* is showing — two full-width characters are
/// four columns, and the ruler marks them that way. Counting characters
/// instead would disagree with the ruler on every Japanese line.
pub(crate) fn editor_position(popup: &Popup) -> Option<(usize, usize)> {
    let Popup::Viewer { view, line, col, .. } = popup else { return None };
    let shown = view
        .lines
        .get(*line)
        .map(|l| {
            l.chars()
                .take(*col)
                .fold(0usize, |at, c| at + cian_core::textops::char_cols(c, at))
        })
        .unwrap_or(0);
    Some((line + 1, shown + 1))
}

/// What the editor panel is doing, as a word and a colour.
///
/// Read once and used twice: on the panel's own frame when it fills the
/// window, and on cian's status bar when it is docked in a pane — where the
/// mode belongs with every other "what is going on" the window reports.
pub(crate) fn editor_mode(m: EditorMode) -> (&'static str, Color) {
    match m {
        EditorMode::Command => ("COMMAND", Color::Rgb(200, 100, 200)),
        EditorMode::Search => ("SEARCH", Color::Rgb(80, 200, 120)),
        // Not orange: the selecting modes are orange, and "the next key goes
        // into the file" is the one state worth never mistaking.
        EditorMode::Edit => ("EDIT", Color::Rgb(235, 105, 105)),
        // Notepad's typing state wears its own word. It is the same state as
        // EDIT underneath, but "EDIT" invites the question "as opposed to
        // what?" — and in this grammar there is no opposite to be in. Saying
        // NOTEPAD answers the question the badge would otherwise raise.
        EditorMode::Notepad => ("NOTEPAD", Color::Rgb(235, 105, 105)),
        EditorMode::Read => ("READ", theme().accent),
        EditorMode::Visual => ("VISUAL", Color::Rgb(255, 140, 0)),
        EditorMode::VisualLine => ("V-LINE", Color::Rgb(255, 140, 0)),
        EditorMode::VisualBlock => ("V-BLOCK", Color::Rgb(255, 175, 60)),
    }
}

/// The modes the editor panel can be in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditorMode {
    Read,
    Edit,
    Notepad,
    Command,
    Search,
    Visual,
    VisualLine,
    VisualBlock,
}

pub(super) fn popup_mode_of(
    sub: bool,
    find: bool,
    editing: bool,
    visual: Option<ViewVisual>,
    notepad: bool,
) -> EditorMode {
    if sub {
        EditorMode::Command
    } else if find {
        EditorMode::Search
    } else if editing {
        // In vim, typing is the news: a selection cannot be live at the same
        // time. In notepad the two coexist — typing is always possible, so it
        // is not news, and the selection is the more interesting of the facts.
        match (notepad, visual) {
            (true, Some(ViewVisual::Char)) => EditorMode::Visual,
            (true, Some(ViewVisual::Line)) => EditorMode::VisualLine,
            (true, Some(ViewVisual::Block)) => EditorMode::VisualBlock,
            (true, None) => EditorMode::Notepad,
            (false, _) => EditorMode::Edit,
        }
    } else {
        match visual {
            None => EditorMode::Read,
            Some(ViewVisual::Char) => EditorMode::Visual,
            Some(ViewVisual::Line) => EditorMode::VisualLine,
            Some(ViewVisual::Block) => EditorMode::VisualBlock,
        }
    }
}

/// The mode of the file the keyboard is pointed at, if that is a file.
pub(crate) fn editor_mode_of(popup: &Popup, notepad: bool) -> Option<EditorMode> {
    match popup {
        Popup::Viewer { sub_input, find_input, editing, visual, .. } => Some(popup_mode_of(
            sub_input.is_some(),
            find_input.is_some(),
            *editing,
            *visual,
            notepad,
        )),
        _ => None,
    }
}
