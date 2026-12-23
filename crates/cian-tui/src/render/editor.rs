//! テーマの選択と、エディタのモードと入力欄を描く。

use super::*;

/// 配色を選ぶ一覧を描く。カーソルのある配色は適用済みのため、一覧も同じ配色で描かれる。
/// 各行に色の見本を並べ、配色どうしを見比べられるようにする。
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
        // 色の見本として、フォルダ・コード・書庫・実行ファイルの色を並べる。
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

/// エディタに入力中の字を返す。`:` の行・`/` の検索・矩形の挿入・vi のコマンドの回数と演算子である。
/// 描く行が、全画面ではパネルの枠の中、ペインの中では cian の入力行と変わるため、字だけを作る。
pub(crate) fn editor_prompt(popup: &Popup, lang: Lang) -> Option<String> {
    let Popup::Viewer {
        editing, sub_walk, block_input, sub_input, find_input, count, pending, replace, ..
    } = popup
    else {
        return None;
    };
    // 置換の欄を先に調べる。開いている間は、入力した字がすべて置換の欄に入るためである。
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

/// 置換の欄を1行にする。置換前と置換後の字・切り替え・使えるキーを並べ、入力中の側にカーソルを付ける。
/// 幅の狭いウィンドウにも収めるため、切り替えとキーの説明は短くする。
pub(super) fn replace_bar_line(r: &crate::ReplaceBar, lang: Lang) -> String {
    let caret = |s: &str, here: bool| if here { format!("{s}▏") } else { s.to_string() };
    let sw = |on: bool, label: &str| format!("{}{}", if on { "☑" } else { "☐" }, label);
    let (find, with) = (tr(lang, "find", "置換前"), tr(lang, "with", "置換後"));
    use cian_core::substitute::Pattern;
    // 探し方は3つから1つを選ぶため、チェックの有無ではなく名前で表示する。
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
        // 行の選択には桁が無いため行数だけを出し、矩形では桁も出す。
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
        // 何も入力していない間だけ、使えるコマンドの一覧を出す。入力を始めたら、入力した字を読めるように一覧を消す。
        Some(if cmd.is_empty() {
            format!(
                ":_   {}",
                tr(lang,
                   "s/old/new/[gci] · w wq q q! · preview block outline ws sort uniq han zen expand[ all] unexpand reindent lf crlf",
                   "s/old/new/[gci] · w wq q q! · preview block outline ws sort uniq han zen expand[ all] unexpand reindent lf crlf"),
            )
        } else if cmd.starts_with('s') {
            // 置換の式を入力している間は、末尾に付けるフラグの説明を出す。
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
        // `48G` の `4` や `zz` の1つ目の `z` など、入力途中のコマンドを出す。どこまで入力したかを画面で確かめるためである。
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

/// カーソルの行と桁を、1から数えて返す。桁は画面の幅で数え、全角の1字は2桁とする。
/// 字数で数えると、日本語の行で桁の目盛りとずれる。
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

/// エディタのモードの名前と色を返す。全画面ではパネルの枠に、ペインの中では cian の状態行に出す。
pub(crate) fn editor_mode(m: EditorMode) -> (&'static str, Color) {
    match m {
        EditorMode::Command => ("COMMAND", Color::Rgb(200, 100, 200)),
        EditorMode::Search => ("SEARCH", Color::Rgb(80, 200, 120)),
        // 選択中の橙とは別の色にする。次のキーがファイルに書き込まれる状態を、選択中と見間違えないためである。
        EditorMode::Edit => ("EDIT", Color::Rgb(235, 105, 105)),
        // NOTEPAD は内部では EDIT と同じ状態である。メモ帳の操作には読む状態が無いため、別の名前で出す。
        EditorMode::Notepad => ("NOTEPAD", Color::Rgb(235, 105, 105)),
        EditorMode::Read => ("READ", theme().accent),
        EditorMode::Visual => ("VISUAL", Color::Rgb(255, 140, 0)),
        EditorMode::VisualLine => ("V-LINE", Color::Rgb(255, 140, 0)),
        EditorMode::VisualBlock => ("V-BLOCK", Color::Rgb(255, 175, 60)),
    }
}

/// エディタのモードである。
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
        // vim の操作では、編集中に選択は無いため EDIT とする。
        // メモ帳の操作では、いつでも入力でき選択も同時にあるため、選択を優先して出す。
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

/// キーを受けているのがファイルなら、モードを返す。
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
