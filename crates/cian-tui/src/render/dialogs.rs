//! 確認のダイアログと一覧の見直しのダイアログを描く。

use super::*;

/// 重複したファイルの一覧を、中身が同じ組ごとにまとめて描く。Enter はチェックしたファイルを削除する。
/// 各組の残す1件は、チェックを外した状態で表示する。
pub(super) fn draw_dupe_review(f: &mut Frame, area: Rect, app: &mut App) {
    let lang = app.lang;
    let width: u16 = 96u16.min(area.width.saturating_sub(2));
    let height = area.height.saturating_sub(2).clamp(8, 30);
    let rect = centered_rect(width, height, area);
    clear_popup(f, rect);
    let (n, checked) = if let Popup::DupeReview { items, .. } = &app.popup {
        (items.len(), items.iter().filter(|i| i.selected).count())
    } else {
        (0, 0)
    };
    let title = if lang == Lang::Ja {
        format!(" 重複ファイル  {}/{} 選択 ", checked, n)
    } else {
        format!(" duplicate files  {}/{} checked ", checked, n)
    };
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(accent_on_popup())
        .style(popup_style())
        .title(title)
        .title_bottom(tr(lang,
            " Space/click=toggle  a=all  Enter/d=delete checked  Esc=cancel ",
            " Space/クリック=切替  a=全て  Enter/d=選択を削除  Esc=取消 "));
    let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
    f.render_widget(block, rect);

    let body_h = inner.height as usize;
    let body_w = inner.width as usize;
    let mut rows: Vec<Line> = Vec::new();
    if let Popup::DupeReview { items, cursor, scroll } = &mut app.popup {
        keep_in_view(*cursor, scroll, body_h);
        for (i, it) in items.iter().enumerate().skip(*scroll).take(body_h) {
            let sel = i == *cursor;
            // 組の先頭の行に「#N」を付け、組の境目が分かるようにする。
            let group_start = i == 0 || items.get(i.wrapping_sub(1)).map(|p| p.group != it.group).unwrap_or(true);
            let checkbox = if it.selected { "[x] " } else { "[ ] " };
            let box_c = if it.selected { theme().mark_fg } else { Color::Rgb(120, 120, 140) };
            let base = if sel { Style::default().bg(theme().selected_bg) } else { Style::default() };
            let tag = if group_start { format!("#{} ", it.group + 1) } else { "   ".to_string() };
            let path_c = if it.keeper {
                text_tone(Color::Rgb(130, 205, 150), theme().popup_bg)
            } else {
                readable_on(theme().popup_bg)
            };
            let suffix = if it.keeper { tr(lang, "  (keep)", "  (残す)") } else { "" };
            let shown = it.path.display().to_string();
            rows.push(Line::from(vec![
                Span::styled(checkbox, base.fg(box_c).add_modifier(Modifier::BOLD)),
                Span::styled(tag, base.fg(muted_on(row_bg(sel)))),
                Span::styled(truncate_middle(&shown, body_w.saturating_sub(14)), base.fg(path_c)),
                Span::styled(suffix, base.fg(text_tone(Color::Rgb(130, 205, 150), row_bg(sel)))),
            ]));
        }
        app.dupe_rect = Rect::new(inner.x, inner.y, inner.width, body_h.min(items.len().saturating_sub(*scroll)) as u16);
    }
    f.render_widget(Paragraph::new(rows), inner);
}

/// 一括リネームの候補を、チェックボックスと「旧 → 新」の行で描く。
/// Enter はチェックしたファイルを改名する。
pub(super) fn draw_rename_review(f: &mut Frame, area: Rect, app: &mut App) {
    let lang = app.lang;
    let width: u16 = 92u16.min(area.width.saturating_sub(2));
    let height = area.height.saturating_sub(2).clamp(8, 30);
    let rect = centered_rect(width, height, area);
    clear_popup(f, rect);
    let (n, checked) = if let Popup::RenameReview { items, .. } = &app.popup {
        (items.len(), items.iter().filter(|i| i.selected).count())
    } else {
        (0, 0)
    };
    let head = tr(lang, "proposed renames", "リネーム候補");
    let title = if lang == Lang::Ja {
        format!(" {}  {}/{} 選択 ", head, checked, n)
    } else {
        format!(" {}  {}/{} checked ", head, checked, n)
    };
    let accent = text_tone(theme().accent, theme().popup_bg);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(Style::default().fg(accent).add_modifier(Modifier::BOLD))
        .style(popup_style())
        .title(title)
        .title_bottom(tr(lang,
            " Space/click=toggle  a=all  Enter/r=rename checked  Esc=cancel ",
            " Space/クリック=切替  a=全て  Enter/r=選択をリネーム  Esc=取消 "));
    let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
    f.render_widget(block, rect);

    let body_h = inner.height as usize;
    let body_w = inner.width as usize;
    let half = body_w.saturating_sub(8) / 2;
    let mut rows: Vec<Line> = Vec::new();
    if let Popup::RenameReview { items, cursor, scroll, .. } = &mut app.popup {
        keep_in_view(*cursor, scroll, body_h);
        for (i, it) in items.iter().enumerate().skip(*scroll).take(body_h) {
            let sel = i == *cursor;
            let checkbox = if it.selected { "[x] " } else { "[ ] " };
            let box_c = if it.selected { theme().mark_fg } else { Color::Rgb(120, 120, 140) };
            let base = if sel { Style::default().bg(theme().selected_bg) } else { Style::default() };
            let old_c = if sel { readable_on(theme().popup_bg) } else { Color::Rgb(200, 200, 215) };
            rows.push(Line::from(vec![
                Span::styled(checkbox, base.fg(box_c).add_modifier(Modifier::BOLD)),
                Span::styled(format!("{}  →  ", pad_to(&truncate_middle(&it.old, half), half)),
                    base.fg(old_c)),
                Span::styled(truncate_middle(&it.new, half),
                    base.fg(theme().accent).add_modifier(Modifier::BOLD)),
            ]));
        }
        app.rename_rect = Rect::new(inner.x, inner.y, inner.width, body_h.min(items.len().saturating_sub(*scroll)) as u16);
    }
    f.render_widget(Paragraph::new(rows), inner);
}

/// `cursor` の行を、`scroll` から始まる `body_h` 行の中に収める。
/// 高さが 0 の場合は送らない。送ると、一覧がカーソルの次の行まで進むためである。
pub(super) fn keep_in_view(cursor: usize, scroll: &mut usize, body_h: usize) {
    if cursor < *scroll {
        *scroll = cursor;
    } else if body_h > 0 && cursor >= *scroll + body_h {
        *scroll = cursor + 1 - body_h;
    }
}

/// 多くのダイアログが使う枠を中央に描き、中身を描く範囲を返す。`title` は上端、`footer` は下端に出す。
/// 題や下端の説明が要らない場合は `""` を渡す。別の余白や位置が要るダイアログは、自分で枠を描く。
pub(super) fn popup_frame<'a>(
    f: &mut Frame,
    area: Rect,
    w: u16,
    h: u16,
    title: impl Into<Line<'a>>,
    footer: impl Into<Line<'a>>,
) -> Rect {
    popup_frame_in(f, area, w, h, title, footer, text_tone(theme().accent, theme().popup_bg))
}

/// `popup_frame` と同じ枠を、指定した色で描く。
/// 簡易 AI のダイアログは、テーマの強調色ではなく [`AI_SIMPLE`] を使うためである。
#[allow(clippy::too_many_arguments)]
pub(super) fn popup_frame_in<'a>(
    f: &mut Frame,
    area: Rect,
    w: u16,
    h: u16,
    title: impl Into<Line<'a>>,
    footer: impl Into<Line<'a>>,
    accent: Color,
) -> Rect {
    let rect = centered_rect(w, h, area);
    clear_popup(f, rect);
    // `Clear` は文字を消すだけで、色を付けない。
    // 背景色を指定しないと、テーマの色ではなく端末の背景色が見えるためである。
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(Style::default().fg(accent).add_modifier(Modifier::BOLD))
        .style(popup_style())
        .title(title)
        .title_bottom(footer);
    let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
    f.render_widget(block, rect);
    inner
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_popup(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    hosts: &[cian_lua::SshHost],
    snippets: &[cian_lua::Snippet],
    find: Option<(&str, &str, Option<cian_core::search::Outcome>, cian_core::search::Mode)>,
    dests: &[(String, PathBuf)],
    zones: &mut Vec<PopupZone>,
    lang: Lang,
    menu_lang: Lang,
    show_ws: bool,
    ruler: bool,
    tab_at: usize,
    tab_names: &[String],
    tab_rects: &mut Vec<(Rect, usize)>,
    close_rect: &mut Rect,
    docked: bool,
    active: bool,
    tracks: &mut Vec<crate::ScrollTrack>,
) {
    // 専用の形を持つダイアログは、それぞれの関数が描く。
    // 文言だけが違う確認とメッセージのダイアログは、`draw_simple_dialog` がまとめて描く。
    match popup {
        Popup::ThemePicker { .. } => draw_theme_picker(f, area, popup, lang),
        Popup::Manual { .. } => draw_manual(f, area, popup, lang),
        Popup::Report { .. } => draw_report(f, area, popup, lang),
        Popup::ContextMenu { .. } => draw_context_menu(f, area, popup, menu_lang),
        Popup::SshHosts { .. } => draw_ssh_hosts(f, area, popup, hosts, zones, lang),
        Popup::Snippets { .. } => draw_snippets(f, area, popup, snippets, zones, lang),
        Popup::RemoteBrowser { .. } => draw_remote_browser(f, area, popup, zones, lang),
        Popup::LocalDest { .. } => draw_local_dest(f, area, popup, zones, lang),
        Popup::SshUsers { .. } => draw_ssh_users(f, area, popup, hosts, zones, lang),
        Popup::FindResults { .. } => draw_find_results(f, area, popup, find, zones, lang),
        Popup::GrepReplace(_) => draw_grep_replace(f, area, popup, zones, lang),
        Popup::Shortcuts { .. } => draw_shortcuts(f, area, popup, zones, lang),
        Popup::History { .. } => draw_history(f, area, popup, zones, lang),
        Popup::DestPicker { .. } => draw_dest_picker(f, area, popup, dests, zones, lang),
        Popup::Viewer { .. } => {
            let (rects, close) =
                draw_viewer(f, area, popup, lang, (show_ws, ruler), (tab_at, tab_names, &[]), docked, active, tracks);
            *tab_rects = rects;
            *close_rect = close;
        }
        Popup::DirCompare { .. } => draw_dir_compare(f, area, popup, zones, lang),
        Popup::Diff { .. } => draw_diff(f, area, popup, lang),
        Popup::Archive { .. } => draw_archive(f, area, popup, zones, lang),
        Popup::Palette { .. } => draw_palette(f, area, popup, lang),
        Popup::DiskUsage { .. } => draw_disk_usage(f, area, popup, zones, lang),
        Popup::GitLog { .. } => draw_git_log(f, area, popup, zones, lang),
        Popup::Macros { .. } => draw_macros(f, area, popup, zones, lang),
        Popup::SortPicker { .. } => draw_sort_picker(f, area, popup, zones, lang),
        Popup::EncodingPicker { .. } => draw_encoding_picker(f, area, popup, zones, lang),
        Popup::ColorPicker { .. } => draw_color_picker(f, area, popup, zones, lang),
        // `_` で受けないのは、画面を足したときの書き忘れをコンパイラに検知させるためである。
        Popup::None | Popup::ConfirmDelete { .. } | Popup::ConfirmFetchDiff { .. }
        | Popup::OpQueue { .. } | Popup::ConfirmNoBom { .. } | Popup::ConfirmZipAdd { .. }
        | Popup::ConfirmZipDelete { .. } | Popup::ConfirmTransfer { .. }
        | Popup::ConfirmDiffCopy { .. } | Popup::ConfirmShortcutDelete { .. }
        | Popup::ConfirmDirSync { .. } | Popup::ConfirmRemoteDelete { .. }
        | Popup::ConfirmRemoteMove { .. } | Popup::TextInput { .. } | Popup::Notice { .. }
        | Popup::ImageView { .. } | Popup::ConfirmSnippet { .. } | Popup::Search { .. }
        | Popup::ConfirmHostKey { .. } | Popup::ConfirmQuit | Popup::ConfirmClose { .. } | Popup::ConfirmNewTab { .. }
        | Popup::AiShellConfirm { .. } | Popup::AiChat { .. } | Popup::AiHistory { .. }
        | Popup::Toggles { .. } | Popup::ConfirmRetry { .. } | Popup::CommitMessage { .. }
        | Popup::RenameReview { .. } | Popup::ConfirmDiscard { .. } | Popup::DupeReview { .. } => {
            draw_simple_dialog(f, area, popup, zones, lang)
        }
    }
}

/// `paths` のすべてが同じディレクトリにある場合に、共通のディレクトリを返す。
/// 1つでも違えば `None` を返す。別々の場所のファイルは、フルパスで示さないと区別できないためである。
pub(super) fn common_parent(paths: &[PathBuf]) -> Option<PathBuf> {
    let mut it = paths.iter().map(|p| p.parent());
    let first = it.next().flatten()?;
    it.all(|p| p == Some(first)).then(|| first.to_path_buf())
}

/// 文言だけが違う、確認とメッセージのダイアログを描く。
/// 種類ごとの題・本文・下端の説明を、共通の枠とボタンの行に入れる。
pub(super) fn draw_simple_dialog(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let popup: &Popup = popup;
    let Some((title, body, footer)) = simple_dialog_text(popup, lang) else { return };
    let (rect, inner_w) = simple_dialog_rect(popup, &body, area);
    clear_popup(f, rect);
    // AI に関係する確認の枠は、AI の画面と同じ水色（[`AI_SIMPLE`]）にする。
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(Style::default().fg(popup_accent(popup)).add_modifier(Modifier::BOLD))
        .style(popup_style())
        .title(title);
    let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
    f.render_widget(block, rect);
    let buttons = dialog_buttons(popup, lang);
    // 本文は高さを測った `wrap_input` で折る。入力欄は `caret_lines` が折るため、`wrap_input` では折らない。
    let body: Vec<String> = if matches!(popup, Popup::TextInput { .. }) {
        body
    } else {
        body.iter().flat_map(|l| wrap_input(l, inner_w)).collect()
    };
    let mut body_text: Vec<Line> = body.into_iter().map(Line::from).collect();
    // 入力欄は本文の2行目に置き、カーソルの字に色を付けて表す。
    if let Popup::TextInput { buffer, cursor, kind, select_all, .. } = popup {
        if body_text.len() >= 2 {
            let field = caret_lines(buffer, *cursor, kind.is_secret(), *select_all);
            body_text.splice(1..2, field);
        }
    }
    let button_row = !buttons.is_empty() && inner.height >= 3;
    let body_h = inner.height.saturating_sub(if button_row { 2 } else { 1 });
    let body_area = Rect::new(inner.x, inner.y, inner.width, body_h);
    let footer_area = footer_row(inner);
    // 文字色は明示する。枠の色は中の段落に引き継がれないためである。`Wrap` は入力欄のために残す。
    let p = Paragraph::new(body_text)
        .style(Style::default().fg(readable_on(theme().popup_bg)))
        .wrap(Wrap { trim: false });
    f.render_widget(p, body_area);
    if button_row {
        draw_dialog_buttons(f, inner, &buttons, zones);
    }
    let footer_p = Paragraph::new(footer).style(
        accent_bar(),
    );
    f.render_widget(footer_p, footer_area);
}

/// 確認とメッセージのダイアログの、題・本文の行・下端の説明である。
type DialogText = (String, Vec<String>, String);

/// ダイアログの種類ごとに、題・本文・下端の説明を返す。ほかの画面が描くものは None を返す。
fn simple_dialog_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let yes_no = || tr(lang, " y / Enter = yes   n / Esc = no ", " y / Enter = はい   n / Esc = いいえ ").to_string();
    match popup {
        Popup::ConfirmFetchDiff { .. } => fetch_diff_text(popup, lang),
        Popup::ConfirmDelete { .. } => delete_text(popup, lang),
        Popup::ConfirmNoBom { .. } => no_bom_text(popup, lang),
        Popup::ConfirmZipAdd { .. } => zip_add_text(popup, lang),
        Popup::ConfirmZipDelete { .. } => zip_delete_text(popup, lang),
        Popup::ConfirmTransfer { .. } => transfer_text(popup, lang),
        Popup::TextInput { .. } => text_input_text(popup, lang),
        Popup::Notice { lines } => {
            let title = tr(lang, " message ", " メッセージ ").to_string();
            let foot = tr(lang, " y = copy   Enter / Esc = close ", " y = コピー   Enter / Esc = 閉じる ");
            Some((title, lines.clone(), foot.to_string()))
        }
        Popup::Search { buffer } => Some((
            tr(lang, " search ", " 検索 ").to_string(),
            vec![
                tr(lang, "find (substring, case-insensitive):", "検索（部分一致・大小無視）:").to_string(),
                format!("/{}_", buffer),
            ],
            tr(lang, " ↑↓ step matches  Enter=jump  Esc=cancel  (then n/N) ",
                " ↑↓ マッチ移動  Enter=ジャンプ  Esc=取消  (後で n/N) ").to_string(),
        )),
        Popup::ConfirmQuit => Some((
            tr(lang, " quit cian? ", " cian を終了？ ").to_string(),
            vec![tr(lang, "Are you sure you want to quit?", "本当に終了しますか？").to_string()],
            yes_no(),
        )),
        Popup::ConfirmClose { .. } => close_text(popup, lang),
        Popup::ConfirmNewTab { .. } => Some((
            tr(lang, " new tab ", " 新しいタブ ").to_string(),
            vec![tr(lang, "Open another tab in this pane?", "このペインにタブをもう一つ開きますか？")
                .to_string()],
            yes_no(),
        )),
        Popup::AiShellConfirm { .. } => ai_shell_text(popup, lang),
        Popup::ConfirmDiscard { .. } => discard_text(popup, lang),
        Popup::ConfirmShortcutDelete { .. } => shortcut_delete_text(popup, lang),
        Popup::ConfirmDiffCopy { .. } => diff_copy_text(popup, lang),
        Popup::ConfirmDirSync { .. } => dir_sync_text(popup, lang),
        Popup::ConfirmRemoteDelete { .. } => remote_delete_text(popup, lang),
        Popup::ConfirmRemoteMove { .. } => remote_move_text(popup, lang),
        Popup::ConfirmSnippet { .. } => snippet_text(popup, lang),
        Popup::ConfirmRetry { .. } => retry_text(popup, lang),
        Popup::ConfirmHostKey { .. } => host_key_text(popup, lang),
        // ほかの種類は、それぞれ専用の関数が描く。
        _ => None,
    }
}

/// サーバーのファイルを、比較のために取得するかを確認する文を返す。
fn fetch_diff_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmFetchDiff { name, mb } = popup else { return None };
    let title = tr(lang, " fetch ", " 取り寄せ ").to_string();
    let lines = if lang == Lang::Ja {
        vec![
            format!("{name} はサーバにある {mb:.1}MB のファイルです"),
            String::new(),
            "比較するために、手元へコピーします".to_string(),
        ]
    } else {
        vec![
            format!("{name} is {mb:.1}MB on the server"),
            String::new(),
            "comparing copies it here first".to_string(),
        ]
    };
    let foot = tr(lang, " y/Enter=fetch  n/Esc=cancel ", " y/Enter=取り寄せる  n/Esc=取消 ");
    Some((title, lines, foot.to_string()))
}

/// 本文の行に、パスを8件まで並べ、残りの件数を足す。
fn push_paths(lines: &mut Vec<String>, paths: &[PathBuf], lang: Lang) {
    for p in paths.iter().take(8) {
        lines.push(format!("  {}", p.display()));
    }
    if paths.len() > 8 {
        lines.push(tr_count(lang, paths.len() - 8));
    }
}

/// ゴミ箱へ移すかを確認する文を返す。
fn delete_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmDelete { targets } = popup else { return None };
    let title = tr(lang, " delete ", " 削除 ").to_string();
    let head = if lang == Lang::Ja {
        format!("{} 件 → ゴミ箱:", targets.len())
    } else {
        format!("{} item(s) → trash:", targets.len())
    };
    let mut lines = vec![head, String::new()];
    push_paths(&mut lines, targets, lang);
    let foot = tr(lang, " y/Enter=trash  a=delete permanently  n/Esc=cancel ",
        " y/Enter=ゴミ箱  a=完全削除  n/Esc=取消 ");
    Some((title, lines, foot.to_string()))
}

/// UTF-8 の BOM を除くかを確認する文を返す。
fn no_bom_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmNoBom { targets } = popup else { return None };
    let title = tr(lang, " strip BOM ", " BOM除去 ").to_string();
    let head = if lang == Lang::Ja {
        format!("{} 件から UTF-8 BOM を除去します:", targets.len())
    } else {
        format!("strip the UTF-8 BOM from {} file(s):", targets.len())
    };
    let mut lines = vec![head, String::new()];
    push_paths(&mut lines, targets, lang);
    lines.push(String::new());
    lines.push(
        tr(lang,
           "UTF-16 files are detected and left alone (their BOM is load-bearing)",
           "UTF-16 のファイルは検出してスキップします（BOM が必須のため）")
        .to_string(),
    );
    let foot = tr(lang, " y/Enter=strip  n/Esc=cancel ", " y/Enter=除去  n/Esc=取消 ");
    Some((title, lines, foot.to_string()))
}

/// zip へ追加するかを確認する文を返す。
fn zip_add_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmZipAdd { archive, sub, sources } = popup else { return None };
    let title = tr(lang, " add to zip ", " zipへ追加 ").to_string();
    let where_ = format!(
        "{}{}{}",
        archive.file_name().map(|s| s.to_string_lossy()).unwrap_or_default(),
        if sub.is_empty() { "" } else { "/" },
        sub
    );
    let head = if lang == Lang::Ja {
        format!("{} 件 → {}:", sources.len(), where_)
    } else {
        format!("{} item(s) → {}:", sources.len(), where_)
    };
    let mut lines = vec![head, String::new()];
    for p in sources.iter().take(8) {
        lines.push(format!("  {}", p.file_name().map(|s| s.to_string_lossy()).unwrap_or_default()));
    }
    if sources.len() > 8 {
        lines.push(tr_count(lang, sources.len() - 8));
    }
    lines.push(String::new());
    lines.push(tr(lang, "same names inside the zip are replaced", "zip内の同名メンバーは置き換えられます").to_string());
    let foot = tr(lang, " y/Enter=add  n/Esc=cancel ", " y/Enter=追加  n/Esc=取消 ");
    Some((title, lines, foot.to_string()))
}

/// zip の中から削除するかを確認する文を返す。
fn zip_delete_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmZipDelete { archive, members, shown } = popup else { return None };
    let title = tr(lang, " delete from zip ", " zipから削除 ").to_string();
    let name = archive.file_name().map(|s| s.to_string_lossy()).unwrap_or_default();
    let head = if lang == Lang::Ja {
        format!("{} 件（メンバー {} 個）を {} から削除:", shown.len(), members.len(), name)
    } else {
        format!("{} item(s) ({} member(s)) from {}:", shown.len(), members.len(), name)
    };
    let mut lines = vec![head, String::new()];
    for m in shown.iter().take(8) {
        lines.push(format!("  {}", m));
    }
    if shown.len() > 8 {
        lines.push(tr_count(lang, shown.len() - 8));
    }
    lines.push(String::new());
    lines.push(tr(
        lang,
        "the zip is rewritten. there is no trash for this",
        "zipを書き直します。ゴミ箱には行きません",
    ).to_string());
    let foot = tr(lang, " y/Enter=delete  n/Esc=cancel ", " y/Enter=削除  n/Esc=取消 ");
    Some((title, lines, foot.to_string()))
}

/// コピーと移動を確認する文を返す。行き先に同名がある項目を先に並べ、↑ の印を付ける。
fn transfer_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmTransfer { op, targets, dest, clashes } = popup else { return None };
    let title = match (op, lang) {
        (PendingOp::Copy, Lang::Ja) => " コピー ",
        (PendingOp::Move, Lang::Ja) => " 移動 ",
        (PendingOp::Copy, Lang::En) => " copy ",
        (PendingOp::Move, Lang::En) => " move ",
    }.to_string();
    let head = format!("{} {} → {}", targets.len(), tr(lang, "item(s)", "件"), dest.display());
    let mut lines = vec![head];
    // 同名の件数を示す。スキップと上書きを選ぶ前に、同名があるかを知るためである。
    if !clashes.is_empty() {
        lines.push(if lang == Lang::Ja {
            format!("うち {} 件は同じ名前が既にあります（↑ 印）", clashes.len())
        } else {
            format!("{} of them are already there (marked ↑)", clashes.len())
        });
    }
    lines.push(String::new());
    let (mut hit, mut clear): (Vec<&PathBuf>, Vec<&PathBuf>) = (Vec::new(), Vec::new());
    for p in targets {
        if clashes.contains(p) { hit.push(p) } else { clear.push(p) }
    }
    let room = 8usize.saturating_sub(hit.len().min(8));
    let shown = hit.len().min(8) + clear.len().min(room);
    // 名前は共通のディレクトリからの相対で出す。行が折り返すと、↑ の印と名前が別の行に分かれるためである。
    let root = common_parent(targets);
    let show = |p: &PathBuf| {
        root.as_ref()
            .and_then(|r| p.strip_prefix(r).ok())
            .unwrap_or(p.as_path())
            .display()
            .to_string()
    };
    for p in hit.iter().take(8) { lines.push(format!("↑ {}", show(p))); }
    for p in clear.iter().take(room) { lines.push(format!("  {}", show(p))); }
    if targets.len() > shown {
        lines.push(tr_count(lang, targets.len() - shown));
    }
    let foot = if targets.len() == 1 {
        tr(lang, " y/Enter=Yes  a=overwrite  r=rename  n/Esc=cancel ",
            " y/Enter=実行  a=上書き  r=改名  n/Esc=取消 ")
    } else {
        tr(lang, " y/Enter=Yes(skip)  a=overwrite  n/Esc=cancel ",
            " y/Enter=実行(重複はスキップ)  a=上書き  n/Esc=取消 ")
    };
    Some((title, lines, foot.to_string()))
}

/// 入力欄の題と問いを返す。入力欄そのものは、描く際に本文の2行目へ入れる。
fn text_input_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::TextInput { title, prompt, kind, .. } = popup else { return None };
    let body = vec![prompt.clone(), String::new()];
    // 複数行の欄だけ、Shift+Enter の改行を案内する。
    let foot = if kind.is_multiline() {
        tr(
            lang,
            " Enter=ok  Shift+Enter=newline  ←→ move  Esc=cancel ",
            " Enter=決定  Shift+Enter=改行  ←→ 移動  Esc=取消 ",
        )
    } else {
        tr(lang, " Enter=ok  ←→ move  Esc=cancel ", " Enter=決定  ←→ 移動  Esc=取消 ")
    };
    Some((format!(" {} ", title), body, foot.to_string()))
}

/// シェルのペイン・タブ・ファイルを閉じるかを確認する文を返す。
fn close_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmClose { target } = popup else { return None };
    // 閉じる対象の名前を示し、未保存の変更が失われる場合は書き添える。
    let what = match (target, lang) {
        (CloseTarget::ShellPane, Lang::Ja) => "このシェルペイン",
        (CloseTarget::ShellTab, Lang::Ja) => "このシェルタブ（分割ごと）",
        (CloseTarget::ViewerFile, Lang::Ja) => "このファイル（未保存の変更は失われます）",
        (CloseTarget::FileTab(_), Lang::Ja) => "このタブ",
        (CloseTarget::ShellPane, Lang::En) => "this shell pane",
        (CloseTarget::ShellTab, Lang::En) => "this shell tab, splits and all",
        (CloseTarget::ViewerFile, Lang::En) => "this file (unsaved changes will be lost)",
        (CloseTarget::FileTab(_), Lang::En) => "this tab",
    };
    let head = if lang == Lang::Ja { format!("{}を閉じますか？", what) } else { format!("Close {}?", what) };
    Some((
        tr(lang, " close? ", " 閉じる？ ").to_string(),
        vec![head],
        tr(lang, " y / Enter = yes   n / Esc = no ", " y / Enter = はい   n / Esc = いいえ ").to_string(),
    ))
}

/// AI が説明から作ったコマンドを、シェルへ入力するかを確認する文を返す。
fn ai_shell_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::AiShellConfirm { command, .. } = popup else { return None };
    Some((
        tr(lang, " Command from description ", " 説明からコマンド生成 ").to_string(),
        vec![
            tr(lang, "Insert this command at the shell prompt?", "このコマンドをシェルのプロンプトに入力しますか？").to_string(),
            String::new(),
            format!("  {}", command),
        ],
        tr(
            lang,
            " y/Enter = insert   r = not quite, try again   n/Esc = cancel ",
            " y/Enter = 入力   r = 作り直す   n/Esc = 取消 ",
        )
        .to_string(),
    ))
}

/// git の変更を破棄するかを確認する文を返す。
fn discard_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmDiscard { targets, .. } = popup else { return None };
    let head = if lang == Lang::Ja {
        format!("{} 件の変更をコミット時点に戻します:", targets.len())
    } else {
        format!("discard changes to {} path(s):", targets.len())
    };
    let mut lines = vec![head, String::new()];
    push_paths(&mut lines, targets, lang);
    lines.push(String::new());
    lines.push(tr(lang,
        "This throws away uncommitted changes and cannot be undone",
        "コミットしていない変更は失われ、元に戻せません").to_string());
    Some((
        tr(lang, " discard changes ", " 変更を破棄 ").to_string(),
        lines,
        tr(lang, " y/Enter = discard   n/Esc = cancel ", " y/Enter = 破棄   n/Esc = 取消 ").to_string(),
    ))
}

/// ショートカットを削除するかを確認する文を返す。
fn shortcut_delete_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmShortcutDelete { name, .. } = popup else { return None };
    let lines = vec![
        tr(lang, "remove this shortcut?", "このショートカットを削除しますか？").to_string(),
        String::new(),
        format!("  {name}"),
        String::new(),
        tr(
            lang,
            "The place itself is untouched. Only the shortcut goes",
            "登録だけを削除します。登録先のファイルやディレクトリは残ります",
        )
        .to_string(),
    ];
    Some((
        tr(lang, " remove shortcut ", " ショートカットの削除 ").to_string(),
        lines,
        tr(
            lang,
            " y/Enter = remove   n/Esc = keep ",
            " y/Enter = 削除   n/Esc = やめる ",
        )
        .to_string(),
    ))
}

/// 比較の画面から、反対側の既存のものを上書きするかを確認する文を返す。
fn diff_copy_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmDiffCopy { src, dst, is_dir, .. } = popup else { return None };
    let what = if *is_dir {
        tr(lang, "directory", "ディレクトリ")
    } else {
        tr(lang, "file", "ファイル")
    };
    let head = if lang == Lang::Ja {
        format!("既存の{}を上書きします:", what)
    } else {
        format!("overwrite the existing {}:", what)
    };
    let lines = vec![
        head,
        String::new(),
        format!("  {} {}", tr(lang, "from", "元"), src.display()),
        format!("  {}   {}", tr(lang, "to", "先"), dst.display()),
        String::new(),
        tr(lang, "The destination will be replaced", "コピー先は置き換えられます").to_string(),
    ];
    Some((
        tr(lang, " copy across ", " 反対側へコピー ").to_string(),
        lines,
        tr(lang, " y/Enter = overwrite   n/Esc = cancel ", " y/Enter = 上書き   n/Esc = 取消 ").to_string(),
    ))
}

/// ディレクトリを一方向に同期するかを確認する文を返す。
fn dir_sync_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmDirSync { to_right, ops, extra, .. } = popup else { return None };
    let arrow = if *to_right { "left → right" } else { "right → left" };
    let arrow_ja = if *to_right { "左 → 右" } else { "右 → 左" };
    let n = ops.len();
    let head = if lang == Lang::Ja {
        format!("ディレクトリを一方向に同期（{}）", arrow_ja)
    } else {
        format!("one-way folder sync ({})", arrow)
    };
    let mut lines = vec![
        head,
        String::new(),
        format!("  {} {}", tr(lang, "copy / overwrite:", "コピー／上書き:"), n),
    ];
    if *extra > 0 {
        lines.push(format!(
            "  {} {}",
            tr(lang, "destination-only, kept:", "コピー先のみ・保持:"),
            extra
        ));
    }
    lines.push(String::new());
    lines.push(
        tr(
            lang,
            "Nothing is deleted; the source's files are copied over",
            "削除は行いません。コピー元のファイルで置き換えます",
        )
        .to_string(),
    );
    Some((
        tr(lang, " synchronize ", " 同期 ").to_string(),
        lines,
        tr(lang, " y/Enter = sync   n/Esc = cancel ", " y/Enter = 同期   n/Esc = 取消 ").to_string(),
    ))
}

/// ホスト鍵が変わったサーバーに接続するかを確認する文を返す。2つの鍵の指紋を並べて表示する。
fn host_key_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmHostKey { changed, .. } = popup else { return None };
    let mut lines = vec![
        format!("{}:{}", changed.host, changed.port),
        String::new(),
        tr(lang, "this server's host key is not the one recorded last time",
            "サーバのホスト鍵が、前回の接続で記録した鍵と違います").to_string(),
        tr(lang, "it may have been rebuilt, or something may be standing in for it",
            "サーバを入れ替えた場合のほか、別のサーバがなりすましている場合にも表示されます").to_string(),
        tr(lang, "check the new fingerprint with whoever runs it before you connect",
            "接続する前に、今の鍵の指紋をサーバの管理者に確かめてください").to_string(),
        String::new(),
        tr(lang, "recorded:", "記録した鍵:").to_string(),
    ];
    lines.extend(changed.recorded.iter().map(|k| format!("  {k}")));
    lines.push(tr(lang, "now:", "今の鍵:").to_string());
    lines.push(format!("  {}", changed.now));
    Some((
        tr(lang, " the host key has changed ", " ホスト鍵が変わりました ").to_string(),
        lines,
        tr(lang, " Enter/n/Esc = do not connect   y = trust the new key and connect ",
            " Enter/n/Esc = 接続しない   y = 新しい鍵を記録して接続 ").to_string(),
    ))
}

/// サーバー上のファイルを削除するかを確認する文を返す。
fn remote_delete_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmRemoteDelete { name, is_dir, .. } = popup else { return None };
    let head = if *is_dir {
        tr(lang, "delete this folder and everything inside it, on the server:",
              "このディレクトリを中身ごとサーバ上で削除します:").to_string()
    } else {
        tr(lang, "delete this file on the server:", "このファイルをサーバ上で削除します:").to_string()
    };
    let lines = vec![
        head,
        String::new(),
        format!("  {}", name),
        String::new(),
        tr(lang, "this cannot be undone. the server has no trash", "取り消せません。サーバにゴミ箱はありません").to_string(),
    ];
    Some((
        tr(lang, " remote delete ", " リモート削除 ").to_string(),
        lines,
        tr(lang, " y/Enter = delete   n/Esc = cancel ", " y/Enter = 削除   n/Esc = 取消 ").to_string(),
    ))
}

/// ホストの間で移動するかを確認する文を返す。
fn remote_move_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmRemoteMove { plan, from, to } = popup else { return None };
    let n = plan.files.len();
    let head = if lang == Lang::Ja {
        format!("{} 個をホスト間で移動します:", n)
    } else {
        format!("move {} item(s) across hosts:", n)
    };
    let lines = vec![
        head,
        String::new(),
        format!("  {}  →  {}", from, to),
        String::new(),
        tr(lang, "Each file is copied, then deleted from the source", "各ファイルをコピー後、コピー元から削除します").to_string(),
    ];
    Some((
        tr(lang, " move across hosts ", " ホスト間の移動 ").to_string(),
        lines,
        tr(lang, " y/Enter = move   n/Esc = cancel ", " y/Enter = 移動   n/Esc = 取消 ").to_string(),
    ))
}

/// スニペットをシェルへ送信するかを確認する文を返す。
fn snippet_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmSnippet { name, cmd, .. } = popup else { return None };
    let head = if lang == Lang::Ja {
        format!("スニペットを送信しますか？  「{}」", name)
    } else {
        format!("send this snippet?  \"{}\"", name)
    };
    let lines = vec![head, String::new(), format!("  $ {}", cmd)];
    Some((
        tr(lang, " send snippet ", " スニペット送信 ").to_string(),
        lines,
        tr(lang, " y/Enter = send   n/Esc = cancel ", " y/Enter = 送信   n/Esc = 取消 ").to_string(),
    ))
}

/// 失敗したコピーと移動を、robocopy か昇格でやり直すかを確認する文を返す。
fn retry_text(popup: &Popup, lang: Lang) -> Option<DialogText> {
    let Popup::ConfirmRetry { op, targets, dest, conflict, how, why } = popup else { return None };
    let verb = match (op, lang) {
        (PendingOp::Copy, Lang::Ja) => "コピー",
        (PendingOp::Move, Lang::Ja) => "移動",
        (PendingOp::Copy, Lang::En) => "copy",
        (PendingOp::Move, Lang::En) => "move",
    };
    // 失敗の理由は、OS が返した文のまま先に出す。
    let mut body = vec![
        if lang == Lang::Ja {
            format!("{} 件の{}ができませんでした", targets.len(), verb)
        } else {
            format!("{} item(s) could not be {}ed", targets.len(), verb)
        },
        format!("  {}", dest.display()),
        String::new(),
    ];
    if !why.is_empty() {
        body.push(format!("  {}", crate::util::truncate(why, 76)));
        body.push(String::new());
    }
    // 確認の文に、実行するプログラムの名前を示す。
    let (ask, note) = match (how, lang) {
        (RetryHow::Backup, Lang::Ja) => ("管理者の権限で robocopy を実行してやり直しますか？", "  権限（ACL）は変更しません"),
        (RetryHow::Backup, Lang::En) => ("Retry by running robocopy with administrator privileges?", "  No permissions (ACLs) are changed"),
        (RetryHow::Elevate, Lang::Ja) => ("robocopy でも失敗しました。昇格してやり直しますか？", "  Windows が確認を出します"),
        (RetryHow::Elevate, Lang::En) => ("robocopy could not either. Retry through an elevated process?", "  Windows will ask for permission"),
    };
    body.push(ask.into());
    body.push(note.into());
    body.push(match (conflict, lang) {
        (Conflict::Skip, Lang::Ja) => "  同じ名前が既にある項目はスキップします".into(),
        (Conflict::Skip, Lang::En) => "  Same names already there are skipped".to_string(),
        (Conflict::Overwrite, Lang::Ja) => "  同じ名前が既にある項目は上書きします".into(),
        (Conflict::Overwrite, Lang::En) => "  Same names already there are overwritten".to_string(),
    });
    Some((
        tr(lang, " could not copy ", " できませんでした ").to_string(),
        body,
        tr(lang, " y/Enter = yes   n/Esc = no ", " y/Enter = はい   n/Esc = いいえ ").to_string(),
    ))
}

/// ダイアログの位置と大きさを決め、本文を折る幅と合わせて返す。
/// 高さは、本文を画面の桁で折った後の行数から求める。日本語の行は字数の倍の桁を占めるためである。
fn simple_dialog_rect(popup: &Popup, body: &[String], area: Rect) -> (Rect, usize) {
    let width: u16 = match popup {
        Popup::TextInput { .. } => 96u16.min(area.width.saturating_sub(2)),
        // メッセージは、いちばん長い行に合わせて広げる。キーの一覧が1行ずつ折り返さないためである。
        Popup::Notice { lines } => {
            let longest = lines.iter().map(|l| width(l)).max().unwrap_or(0) as u16;
            longest.saturating_add(6).clamp(40, 110).min(area.width.saturating_sub(2))
        }
        _ => 70u16.min(area.width.saturating_sub(2)),
    };
    let inner_w = width.saturating_sub(4).max(1) as usize;
    let grown = |s: &str| wrap_input(s, inner_w).len().saturating_sub(1) as u16;
    let mut extra_rows: u16 = body.iter().map(|l| grown(l)).sum();
    if let Popup::TextInput { buffer, .. } = popup {
        // 入力欄は本文の2行目に入り、先頭に1桁の印を持つ。
        extra_rows += grown(&format!(">{buffer}"));
    }
    let height = (body.len() as u16 + 4 + extra_rows).max(6).min(area.height.saturating_sub(2));
    (centered_rect(width, height, area), inner_w)
}

/// ダイアログの下端に並べるボタンと、押下したときに送るキーを返す。
fn dialog_buttons(popup: &Popup, lang: Lang) -> Vec<(&'static str, ZoneKind)> {
    let cancel = (tr(lang, "Cancel", "取消"), ZoneKind::Esc);
    let yes_no = vec![
        (tr(lang, "Yes", "はい"), ZoneKind::Enter),
        (tr(lang, "No", "いいえ"), ZoneKind::Esc),
    ];
    match popup {
        Popup::ConfirmFetchDiff { .. } => vec![(tr(lang, "Fetch", "取り寄せる"), ZoneKind::Enter), cancel],
        Popup::ConfirmDelete { .. } => vec![
            (tr(lang, "Trash", "ゴミ箱"), ZoneKind::Enter),
            (tr(lang, "Delete!", "完全削除"), ZoneKind::Char('a')),
            cancel,
        ],
        Popup::ConfirmTransfer { targets, .. } => {
            let mut b = vec![
                (tr(lang, "Yes", "実行"), ZoneKind::Enter),
                (tr(lang, "Overwrite", "上書き"), ZoneKind::Char('a')),
            ];
            if targets.len() == 1 {
                b.push((tr(lang, "Rename", "改名"), ZoneKind::Char('r')));
            }
            b.push(cancel);
            b
        }
        Popup::Notice { .. } => vec![
            (tr(lang, "Copy", "コピー"), ZoneKind::Char('y')),
            (tr(lang, "Close", "閉じる"), ZoneKind::Enter),
        ],
        Popup::TextInput { .. } => vec![(tr(lang, "OK", "決定"), ZoneKind::Enter), cancel],
        Popup::Search { .. } => vec![(tr(lang, "Jump", "ジャンプ"), ZoneKind::Enter), cancel],
        Popup::ConfirmQuit | Popup::ConfirmClose { .. } | Popup::ConfirmNewTab { .. } => yes_no,
        Popup::ConfirmRetry { .. } => yes_no,
        Popup::ConfirmHostKey { .. } => vec![
            (tr(lang, "Do not connect", "接続しない"), ZoneKind::Enter),
            (tr(lang, "Trust the new key", "新しい鍵を記録して接続"), ZoneKind::Char('y')),
        ],
        Popup::AiShellConfirm { .. } => vec![
            (tr(lang, "Insert", "入力"), ZoneKind::Enter),
            (tr(lang, "Try again", "やり直す"), ZoneKind::Char('r')),
            cancel,
        ],
        Popup::ConfirmDiscard { .. } => vec![(tr(lang, "Discard", "破棄"), ZoneKind::Enter), cancel],
        _ => vec![],
    }
}

/// ボタンを下端の説明の1行上に並べ、押下できる範囲を登録する。
fn draw_dialog_buttons(f: &mut Frame, inner: Rect, buttons: &[(&str, ZoneKind)], zones: &mut Vec<PopupZone>) {
    let btn_area = Rect::new(inner.x, inner.y + inner.height.saturating_sub(2), inner.width, 1);
    let mut x = btn_area.x;
    for (label, kind) in buttons {
        let text = format!("[ {} ]", label);
        // 幅は桁で測る。字数で測ると、日本語のボタンの名前が途中で切れるためである。
        let w = crate::util::width(&text) as u16;
        if x + w > btn_area.x + btn_area.width {
            break;
        }
        let r = Rect::new(x, btn_area.y, w, 1);
        f.render_widget(Paragraph::new(text).style(accent_on_popup()), r);
        zones.push(PopupZone { rect: r, kind: *kind });
        x += w + 2;
    }
}
