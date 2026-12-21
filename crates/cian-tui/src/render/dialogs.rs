//! 確認のダイアログと一覧の見直しのダイアログを描く。

use super::*;

/// The duplicate-file review: files grouped by identical content, a checkbox
/// per copy (the keeper of each group left unchecked). Enter deletes the checked.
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
            // A group-change gets a subtle "#N" tag so the groups read apart.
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

/// The bulk-rename review: a checkbox per proposed rename showing `old → new`.
/// Enter renames the checked files in place.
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

/// The frame nearly every popup wears: a centred `w`×`h` box, cleared, bordered
/// in the accent colour, with `title` along the top and `footer` along the
/// bottom. Returns the inner area to draw into.
///
/// Pass `""` for a title or footer the popup does not want — an empty one draws
/// nothing. The handful of popups that need something else (their own anchor
/// rect, a filled background, a tighter margin) still build their own block;
/// this is the common case, not a mandate.
/// Keep `cursor` inside the `body_h` rows that start at `scroll`.
///
/// Ten copies of this existed and they did not agree: some guarded on
/// `body_h > 0` and some did not. Without the guard a zero-height body makes
/// `cursor >= scroll + 0` true the moment the cursor is at or past the scroll,
/// and the list scrolls to `cursor + 1` — past the end of something that has no
/// room to show a row in the first place.
pub(super) fn keep_in_view(cursor: usize, scroll: &mut usize, body_h: usize) {
    if cursor < *scroll {
        *scroll = cursor;
    } else if body_h > 0 && cursor >= *scroll + body_h {
        *scroll = cursor + 1 - body_h;
    }
}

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

/// The same frame in a chosen colour — for the AI - simple windows, which wear
/// [`AI_SIMPLE`] instead of the theme accent.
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
    // `Clear` empties the cells; it does not colour them. Without a surface
    // of its own a dialog shows the terminal's background, which is no
    // theme's — the one place the palette never reached.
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
    // Every popup with a shape of its own draws itself. The rest — the
    // confirm/notice dialogs, which differ only in their wording — fall through
    // to the one renderer they share.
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
        _ => draw_simple_dialog(f, area, popup, zones, lang),
    }
}

/// The directory every one of `paths` is in, when they share one.
///
/// `None` as soon as two of them differ — a drop from the desktop can carry
/// files from anywhere, and there the full path is the only honest label.
pub(super) fn common_parent(paths: &[PathBuf]) -> Option<PathBuf> {
    let mut it = paths.iter().map(|p| p.parent());
    let first = it.next().flatten()?;
    it.all(|p| p == Some(first)).then(|| first.to_path_buf())
}

/// The confirm/notice dialogs, which differ only in their text: each supplies
/// a title, body lines and a footer hint, and they share one frame, one body
/// paragraph and one button row.
pub(super) fn draw_simple_dialog(
    f: &mut Frame,
    area: Rect,
    popup: &mut Popup,
    zones: &mut Vec<PopupZone>,
    lang: Lang,
) {
    let popup: &Popup = popup;
    let (title, body, footer) = match popup {
        Popup::ConfirmFetchDiff { name, mb } => {
            let title = tr(lang, " fetch ", " 取り寄せ ").to_string();
            let lines = if lang == Lang::Ja {
                vec![
                    format!("{name} はサーバにある {mb:.1}MB のファイルです"),
                    String::new(),
                    "比べるには、まず手元へ複製します".to_string(),
                ]
            } else {
                vec![
                    format!("{name} is {mb:.1}MB on the server"),
                    String::new(),
                    "comparing copies it here first".to_string(),
                ]
            };
            let foot = tr(lang, " y/Enter=fetch  n/Esc=cancel ", " y/Enter=取り寄せる  n/Esc=取消 ");
            (title, lines, foot.to_string())
        }
        Popup::ConfirmDelete { targets } => {
            let title = tr(lang, " delete ", " 削除 ").to_string();
            let head = if lang == Lang::Ja {
                format!("{} 件 → ゴミ箱:", targets.len())
            } else {
                format!("{} item(s) → trash:", targets.len())
            };
            let mut lines = vec![head, String::new()];
            for p in targets.iter().take(8) { lines.push(format!("  {}", p.display())); }
            if targets.len() > 8 {
                lines.push(tr_count(lang, targets.len() - 8));
            }
            let foot = tr(lang, " y/Enter=trash  a=delete permanently  n/Esc=cancel ",
                " y/Enter=ゴミ箱  a=完全削除  n/Esc=取消 ");
            (title, lines, foot.to_string())
        }
        Popup::ConfirmNoBom { targets } => {
            let title = tr(lang, " strip BOM ", " BOM除去 ").to_string();
            let head = if lang == Lang::Ja {
                format!("{} 件から UTF-8 BOM を除去します:", targets.len())
            } else {
                format!("strip the UTF-8 BOM from {} file(s):", targets.len())
            };
            let mut lines = vec![head, String::new()];
            for p in targets.iter().take(8) {
                lines.push(format!("  {}", p.display()));
            }
            if targets.len() > 8 {
                lines.push(tr_count(lang, targets.len() - 8));
            }
            lines.push(String::new());
            lines.push(
                tr(lang,
                   "UTF-16 files are detected and left alone (their BOM is load-bearing)",
                   "UTF-16 のファイルは検出してスキップします（BOM が必須のため）")
                .to_string(),
            );
            let foot = tr(lang, " y/Enter=strip  n/Esc=cancel ", " y/Enter=除去  n/Esc=取消 ");
            (title, lines, foot.to_string())
        }
        Popup::ConfirmZipAdd { archive, sub, sources } => {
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
            (title, lines, foot.to_string())
        }
        Popup::ConfirmZipDelete { archive, members, shown } => {
            let title = tr(lang, " delete from zip ", " zipから削除 ").to_string();
            let head = if lang == Lang::Ja {
                format!(
                    "{} 件（メンバー {} 個）を {} から削除:",
                    shown.len(),
                    members.len(),
                    archive.file_name().map(|s| s.to_string_lossy()).unwrap_or_default()
                )
            } else {
                format!(
                    "{} item(s) ({} member(s)) from {}:",
                    shown.len(),
                    members.len(),
                    archive.file_name().map(|s| s.to_string_lossy()).unwrap_or_default()
                )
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
            (title, lines, foot.to_string())
        }
        Popup::ConfirmTransfer { op, targets, dest, clashes } => {
            let title = match (op, lang) {
                (PendingOp::Copy, Lang::Ja) => " コピー ",
                (PendingOp::Move, Lang::Ja) => " 移動 ",
                (PendingOp::Copy, Lang::En) => " copy ",
                (PendingOp::Move, Lang::En) => " move ",
            }.to_string();
            let head = format!("{} {} → {}", targets.len(), tr(lang, "item(s)", "件"), dest.display());
            let mut lines = vec![head];
            // What the two answers are actually about. Without this line the
            // choice between "skip the duplicates" and "overwrite" was made
            // without knowing whether there were any.
            if !clashes.is_empty() {
                lines.push(if lang == Lang::Ja {
                    format!("うち {} 件は既に向こうにあります（↑ 印）", clashes.len())
                } else {
                    format!("{} of them are already there (marked ↑)", clashes.len())
                });
            }
            lines.push(String::new());
            // The marked rows come first, so the eight that fit are the eight
            // worth reading — a collision buried at position twenty was the
            // thing this popup most needed to show.
            let (mut hit, mut clear): (Vec<&PathBuf>, Vec<&PathBuf>) = (Vec::new(), Vec::new());
            for p in targets {
                if clashes.contains(p) { hit.push(p) } else { clear.push(p) }
            }
            let room = 8usize.saturating_sub(hit.len().min(8));
            let shown = hit.len().min(8) + clear.len().min(room);
            // Named from their common directory down, which for the ordinary
            // copy — the marked files of one pane — is the bare name. The head
            // line already says where they are going, and the full path made
            // each row wrap: the `↑` ended up a row or two above the name it
            // was marking, which is no mark at all.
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
            (title, lines, foot.to_string())
        }
        Popup::TextInput { title, prompt, kind, .. } => {
            // The field line is filled in below as styled Lines (the cursor
            // highlights a character rather than inserting one, so nothing
            // shifts as it moves).
            let body = vec![prompt.clone(), String::new()];
            // The fields that take a paragraph say so. A hint about a key that
            // does nothing is worse than no hint, so the plain ones keep theirs.
            let foot = if kind.is_multiline() {
                tr(
                    lang,
                    " Enter=ok  Shift+Enter=newline  ←→ move  Esc=cancel ",
                    " Enter=決定  Shift+Enter=改行  ←→ 移動  Esc=取消 ",
                )
            } else {
                tr(lang, " Enter=ok  ←→ move  Esc=cancel ", " Enter=決定  ←→ 移動  Esc=取消 ")
            };
            (format!(" {} ", title), body, foot.to_string())
        }
        Popup::Notice { lines } => {
            let title = tr(lang, " message ", " メッセージ ").to_string();
            let foot = tr(lang, " y = copy   Enter / Esc = close ", " y = コピー   Enter / Esc = 閉じる ");
            (title, lines.clone(), foot.to_string())
        }
        Popup::Search { buffer } => {
            (
                tr(lang, " search ", " 検索 ").to_string(),
                vec![
                    tr(lang, "find (substring, case-insensitive):", "検索（部分一致・大小無視）:").to_string(),
                    format!("/{}_", buffer),
                ],
                tr(lang, " ↑↓ step matches  Enter=jump  Esc=cancel  (then n/N) ",
                    " ↑↓ マッチ移動  Enter=ジャンプ  Esc=取消  (後で n/N) ").to_string(),
            )
        }
        Popup::ConfirmQuit => {
            (
                tr(lang, " quit cian? ", " cian を終了？ ").to_string(),
                vec![tr(lang, "Are you sure you want to quit?", "本当に終了しますか？").to_string()],
                tr(lang, " y / Enter = yes   n / Esc = no ", " y / Enter = はい   n / Esc = いいえ ").to_string(),
            )
        }
        Popup::ConfirmClose { target } => {
            let what = match (target, lang) {
                (CloseTarget::ShellPane, Lang::Ja) => "このシェルペイン",
                // Named for what goes: a tab is every pane split inside it, and
                // whatever each of them is still running.
                (CloseTarget::ShellTab, Lang::Ja) => "このシェルタブ（分割ごと）",
                // Named for what is at stake, not for the file: the file is
                // on disk either way, and what this question is really about
                // is the part of it that is not.
                (CloseTarget::ViewerFile, Lang::Ja) => "このファイル — 未保存の変更は失われます",
                (CloseTarget::FileTab(_), Lang::Ja) => "このタブ",
                (CloseTarget::ShellPane, Lang::En) => "this shell pane",
                (CloseTarget::ShellTab, Lang::En) => "this shell tab, splits and all",
                (CloseTarget::ViewerFile, Lang::En) => "this file — unsaved changes will be lost",
                (CloseTarget::FileTab(_), Lang::En) => "this tab",
            };
            let head = if lang == Lang::Ja { format!("{}を閉じますか？", what) } else { format!("Close {}?", what) };
            (
                tr(lang, " close? ", " 閉じる？ ").to_string(),
                vec![head],
                tr(lang, " y / Enter = yes   n / Esc = no ", " y / Enter = はい   n / Esc = いいえ ").to_string(),
            )
        }
        Popup::ConfirmNewTab { .. } => (
            tr(lang, " new tab ", " 新しいタブ ").to_string(),
            vec![tr(lang, "Open another tab in this pane?", "このペインにタブをもう一つ開きますか？")
                .to_string()],
            tr(lang, " y / Enter = yes   n / Esc = no ", " y / Enter = はい   n / Esc = いいえ ")
                .to_string(),
        ),
        Popup::AiShellConfirm { command, .. } => {
            (
                tr(lang, " Command from description ", " 説明からコマンド生成 ").to_string(),
                vec![
                    tr(lang, "Insert this command at the shell prompt?", "このコマンドをシェルのプロンプトに入力しますか？").to_string(),
                    String::new(),
                    format!("  {}", command),
                ],
                tr(
                    lang,
                    " y/Enter = insert   r = not quite, try again   n/Esc = cancel ",
                    " y/Enter = 入力   r = 少し違う、やり直す   n/Esc = 取消 ",
                )
                .to_string(),
            )
        }
        Popup::ConfirmDiscard { targets, .. } => {
            let head = if lang == Lang::Ja {
                format!("{} 件の変更をコミット時点に戻します:", targets.len())
            } else {
                format!("discard changes to {} path(s):", targets.len())
            };
            let mut lines = vec![
                head,
                String::new(),
            ];
            for p in targets.iter().take(8) {
                lines.push(format!("  {}", p.display()));
            }
            if targets.len() > 8 {
                lines.push(tr_count(lang, targets.len() - 8));
            }
            lines.push(String::new());
            lines.push(tr(lang,
                "This throws away uncommitted changes and cannot be undone",
                "コミットしていない変更は失われ、元に戻せません").to_string());
            (
                tr(lang, " discard changes ", " 変更を破棄 ").to_string(),
                lines,
                tr(lang, " y/Enter = discard   n/Esc = cancel ", " y/Enter = 破棄   n/Esc = 取消 ").to_string(),
            )
        }
        Popup::ConfirmShortcutDelete { name, .. } => {
            let lines = vec![
                tr(lang, "remove this bookmark?", "このお気に入りを削除しますか？").to_string(),
                String::new(),
                format!("  {name}"),
                String::new(),
                tr(
                    lang,
                    "The place itself is untouched. Only the bookmark goes",
                    "場所そのものは消えません。お気に入りの登録だけを消します",
                )
                .to_string(),
            ];
            (
                tr(lang, " remove bookmark ", " お気に入りの削除 ").to_string(),
                lines,
                tr(
                    lang,
                    " y/Enter = remove   n/Esc = keep ",
                    " y/Enter = 削除   n/Esc = やめる ",
                )
                .to_string(),
            )
        }
        Popup::ConfirmDiffCopy { src, dst, is_dir, .. } => {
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
            (
                tr(lang, " copy across ", " 反対側へコピー ").to_string(),
                lines,
                tr(lang, " y/Enter = overwrite   n/Esc = cancel ", " y/Enter = 上書き   n/Esc = 取消 ").to_string(),
            )
        }
        Popup::ConfirmDirSync { to_right, ops, extra, .. } => {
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
            (
                tr(lang, " synchronize ", " 同期 ").to_string(),
                lines,
                tr(lang, " y/Enter = sync   n/Esc = cancel ", " y/Enter = 同期   n/Esc = 取消 ").to_string(),
            )
        }
        Popup::ConfirmRemoteDelete { name, is_dir, .. } => {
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
            (
                tr(lang, " remote delete ", " リモート削除 ").to_string(),
                lines,
                tr(lang, " y/Enter = delete   n/Esc = cancel ", " y/Enter = 削除   n/Esc = 取消 ").to_string(),
            )
        }
        Popup::ConfirmRemoteMove { plan, from, to } => {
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
            (
                tr(lang, " move across hosts ", " ホスト間の移動 ").to_string(),
                lines,
                tr(lang, " y/Enter = move   n/Esc = cancel ", " y/Enter = 移動   n/Esc = 取消 ").to_string(),
            )
        }
        Popup::ConfirmSnippet { name, cmd, .. } => {
            let head = if lang == Lang::Ja {
                format!("スニペットを送信しますか？  「{}」", name)
            } else {
                format!("send this snippet?  \"{}\"", name)
            };
            let lines = vec![head, String::new(), format!("  $ {}", cmd)];
            (
                tr(lang, " send snippet ", " スニペット送信 ").to_string(),
                lines,
                tr(lang, " y/Enter = send   n/Esc = cancel ", " y/Enter = 送信   n/Esc = 取消 ").to_string(),
            )
        }
        Popup::ConfirmRetry { op, targets, dest, conflict, how, why } => {
            let verb = match (op, lang) {
                (PendingOp::Copy, Lang::Ja) => "コピー",
                (PendingOp::Move, Lang::Ja) => "移動",
                (PendingOp::Copy, Lang::En) => "copy",
                (PendingOp::Move, Lang::En) => "move",
            };
            // **What the machine said, first and verbatim.** A dialog raised
            // by a failure that does not show the failure is asking you to
            // trust its summary of something you cannot see.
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
            // One question, and it names the tool. `robocopy` is a word
            // anybody who has met this problem already knows, and a dialog
            // that says which program it is about to run is one you can
            // decide about.
            match (how, lang) {
                (RetryHow::Backup, Lang::Ja) => {
                    body.push("管理者の権限で robocopy を実行してやり直しますか？".into());
                    body.push("  権限（ACL）は変更しません。".into());
                }
                (RetryHow::Backup, Lang::En) => {
                    body.push("Retry by running robocopy with administrator privileges?".into());
                    body.push("  No permissions (ACLs) are changed.".into());
                }
                (RetryHow::Elevate, Lang::Ja) => {
                    body.push("robocopy でも通りませんでした。昇格してやり直しますか？".into());
                    body.push("  Windows が確認を出します。".into());
                }
                (RetryHow::Elevate, Lang::En) => {
                    body.push("robocopy could not either. Retry through an elevated process?".into());
                    body.push("  Windows will ask for permission.".into());
                }
            }
            body.push(match (conflict, lang) {
                (Conflict::Skip, Lang::Ja) => "  既にある同名はスキップします。".into(),
                (Conflict::Skip, Lang::En) => "  Same names already there are skipped.".to_string(),
                (Conflict::Overwrite, Lang::Ja) => "  既にある同名は上書きします。".into(),
                (Conflict::Overwrite, Lang::En) => "  Same names already there are overwritten.".to_string(),
            });
            (
                tr(lang, " could not copy ", " できませんでした ").to_string(),
                body,
                tr(lang, " y/Enter = yes   n/Esc = no ", " y/Enter = はい   n/Esc = いいえ ").to_string(),
            )
        }
        // All handled above, before this match.
        Popup::Manual { .. }
        | Popup::Report { .. }
        | Popup::ContextMenu { .. }
        | Popup::ColorPicker { .. }
        | Popup::SortPicker { .. }
        | Popup::Macros { .. }
        | Popup::GitLog { .. }
        | Popup::EncodingPicker { .. }
        | Popup::SshHosts { .. }
        | Popup::SshUsers { .. }
        | Popup::Snippets { .. }
        | Popup::ThemePicker { .. }
        | Popup::RemoteBrowser { .. }
        | Popup::LocalDest { .. }
        | Popup::Shortcuts { .. }
        | Popup::History { .. }
        | Popup::FindResults { .. }
        | Popup::GrepReplace(_)
        | Popup::DestPicker { .. }
        | Popup::Viewer { .. }
        | Popup::Diff { .. }
        | Popup::DirCompare { .. }
        | Popup::Archive { .. }
        | Popup::DiskUsage { .. }
        | Popup::Palette { .. }
        | Popup::AiChat { .. }
        | Popup::AiHistory { .. }
        | Popup::Toggles { .. }
        | Popup::ImageView { .. }
        | Popup::CommitMessage { .. }
        | Popup::RenameReview { .. }
        | Popup::DupeReview { .. }
        | Popup::OpQueue { .. }
        | Popup::None => return,
    };

    // A text-input box is wider (long descriptions and pasted paths need room)
    // and grows taller as the value wraps, so nothing you type is cut off.
    let width: u16 = match popup {
        Popup::TextInput { .. } => 96u16.min(area.width.saturating_sub(2)),
        // A notice can be a key list, whose lines are a key and a sentence; at
        // seventy columns every one of them wrapped, which turns a list into a
        // wall. It takes what the longest line asks for, within reason.
        Popup::Notice { lines } => {
            let longest = lines.iter().map(|l| width(l)).max().unwrap_or(0) as u16;
            longest.saturating_add(6).clamp(40, 110).min(area.width.saturating_sub(2))
        }
        _ => 70u16.min(area.width.saturating_sub(2)),
    };
    // How many rows the body actually needs once the paragraph below wraps it.
    //
    // Counted in display columns, not characters. A line of Japanese is twice
    // as wide as its character count says, so `chars().count() / cols` decided
    // a sixty-character sentence needed no second row when it needed two — and
    // the wrapped remainder fell off the bottom of the box. That was the whole
    // of "the text is cut off": the wrapping worked, the room for it did not.
    //
    // And for every popup, not only the text input. The command the AI proposes
    // is one long line that wraps exactly the same way, and nothing was making
    // room for *its* second row either.
    let inner_w = width.saturating_sub(4).max(1) as usize;
    let grown = |s: &str| wrap_input(s, inner_w).len().saturating_sub(1) as u16;
    let mut extra_rows: u16 = body.iter().map(|l| grown(l)).sum();
    if let Popup::TextInput { buffer, .. } = popup {
        // The field replaces body line 1 and carries a one-column prefix.
        extra_rows += grown(&format!(">{buffer}"));
    }
    let height = (body.len() as u16 + 4 + extra_rows).max(6).min(area.height.saturating_sub(2));
    let rect = centered_rect(width, height, area);

    clear_popup(f, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        // The AI - simple dialogs (the command confirm, the rename/search
        // prompts) wear the local model's cyan; the rest keep the theme accent.
        .border_style(Style::default().fg(popup_accent(popup)).add_modifier(Modifier::BOLD))
        .style(popup_style())
        .title(title);
    let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
    f.render_widget(block, rect);

    // Clickable buttons for the dialogs. Each stands in for the key it mirrors,
    // so the keyboard shortcuts in the footer keep working unchanged.
    let buttons: Vec<(&str, ZoneKind)> = match popup {
        Popup::ConfirmFetchDiff { .. } => vec![
            (tr(lang, "Fetch", "取り寄せる"), ZoneKind::Enter),
            (tr(lang, "Cancel", "取消"), ZoneKind::Esc),
        ],
        Popup::ConfirmDelete { .. } => vec![
            (tr(lang, "Trash", "ゴミ箱"), ZoneKind::Enter),
            (tr(lang, "Delete!", "完全削除"), ZoneKind::Char('a')),
            (tr(lang, "Cancel", "取消"), ZoneKind::Esc),
        ],
        Popup::ConfirmTransfer { targets, .. } => {
            let mut b = vec![
                (tr(lang, "Yes", "実行"), ZoneKind::Enter),
                (tr(lang, "Overwrite", "上書き"), ZoneKind::Char('a')),
            ];
            if targets.len() == 1 {
                b.push((tr(lang, "Rename", "改名"), ZoneKind::Char('r')));
            }
            b.push((tr(lang, "Cancel", "取消"), ZoneKind::Esc));
            b
        }
        Popup::Notice { .. } => vec![
            (tr(lang, "Copy", "コピー"), ZoneKind::Char('y')),
            (tr(lang, "Close", "閉じる"), ZoneKind::Enter),
        ],
        Popup::TextInput { .. } => vec![
            (tr(lang, "OK", "決定"), ZoneKind::Enter),
            (tr(lang, "Cancel", "取消"), ZoneKind::Esc),
        ],
        Popup::Search { .. } => vec![
            (tr(lang, "Jump", "ジャンプ"), ZoneKind::Enter),
            (tr(lang, "Cancel", "取消"), ZoneKind::Esc),
        ],
        Popup::ConfirmQuit | Popup::ConfirmClose { .. } | Popup::ConfirmNewTab { .. } => vec![
            (tr(lang, "Yes", "はい"), ZoneKind::Enter),
            (tr(lang, "No", "いいえ"), ZoneKind::Esc),
        ],
        Popup::ConfirmRetry { .. } => vec![
            (tr(lang, "Yes", "はい"), ZoneKind::Enter),
            (tr(lang, "No", "いいえ"), ZoneKind::Esc),
        ],
        Popup::AiShellConfirm { .. } => vec![
            (tr(lang, "Insert", "入力"), ZoneKind::Enter),
            (tr(lang, "Try again", "やり直す"), ZoneKind::Char('r')),
            (tr(lang, "Cancel", "取消"), ZoneKind::Esc),
        ],
        Popup::ConfirmDiscard { .. } => vec![
            (tr(lang, "Discard", "破棄"), ZoneKind::Enter),
            (tr(lang, "Cancel", "取消"), ZoneKind::Esc),
        ],
        _ => vec![],
    };

    // **測った折り方で、そのまま折る。**
    //
    // 高さは上で `wrap_input`（どこででも折る）で数え、描くほうは ratatui の
    // `Wrap`（空白でしか折らない）に任せていた。**二つが食い違う**ので、
    // 空白の無い長い一語を測る。300 文字の名前を付けたときの
    // `touch /長い/パス/xxxxx…`：は、どこにも折れずに消えた。メッセージに
    // 出るのは `touch` の4文字だけで、断られた理由も対象も見えない
 // （意地の悪い名前の全件検査で出た）。
    //
    // 測る関数と描く関数を同じにすれば、食い違いようが無い。
    // **入力欄は除く。** あちらは `caret_lines` が自分で折っていて、
    // 下の `splice(1..2, …)` が「本文の2行目が欄」であることに頼っている。
    // ここで先に折ると行がずれ、欄が別の行に化ける（実際に、長い問いかけの
    // 検査が2本落ちた）。直したい箇所はメッセージのほうにある。
    let body: Vec<String> = if matches!(popup, Popup::TextInput { .. }) {
        body
    } else {
        body.iter().flat_map(|l| wrap_input(l, inner_w)).collect()
    };
    let mut body_text: Vec<Line> = body.into_iter().map(Line::from).collect();
    // The text-input field renders the cursor as a highlighted character so
    // moving it never shifts the surrounding text (was inserting a caret glyph).
    // Not a popup renderer of its own: it rewrites the line the shared body
    // above already laid out.
    if let Popup::TextInput { buffer, cursor, kind, select_all, .. } = popup {
        if body_text.len() >= 2 {
            let field = caret_lines(buffer, *cursor, kind.is_secret(), *select_all);
            body_text.splice(1..2, field);
        }
    }
    // A dialog gets a dedicated button row above the hint footer; everything
    // else keeps the single hint line.
    let button_row = !buttons.is_empty() && inner.height >= 3;
    let body_h = inner.height.saturating_sub(if button_row { 2 } else { 1 });
    let body_area = Rect::new(inner.x, inner.y, inner.width, body_h);
    let footer_area = footer_row(inner);

    // Spelled out rather than inherited: a `Block`'s style does not reach a
    // paragraph rendered into it, so without this the text kept the
    // terminal's own foreground — invisible on a light dialog.
    // 折り終わったものを渡すので、`Wrap` は要らない。付けると、二度目の
    // 折り方（空白でしか折らない）がここで混ざる。
    // 折り終わったものを渡すので `Wrap` は要らない。ただし入力欄だけは
    // 上で折っていないので、そちらのために残す。
    let p = Paragraph::new(body_text)
        .style(Style::default().fg(readable_on(theme().popup_bg)))
        .wrap(Wrap { trim: false });
    f.render_widget(p, body_area);

    if button_row {
        let btn_area = Rect::new(inner.x, inner.y + inner.height.saturating_sub(2), inner.width, 1);
        let mut x = btn_area.x;
        for (label, kind) in &buttons {
            let text = format!("[ {} ]", label);
            // **桁で測る。** `[ コピー ]` は9字だが13桁で、字数で作った枠に
            // 入れると ratatui が9桁で切って `[ コピ` になる。実測でそう出た。
            // 当たり判定も同じ枠なので、押せる幅も足りていなかった。英語では
            // 字数と桁数が同じなので、日本語でしか出ない。
            let w = crate::util::width(&text) as u16;
            if x + w > btn_area.x + btn_area.width {
                break;
            }
            let r = Rect::new(x, btn_area.y, w, 1);
            f.render_widget(
                Paragraph::new(text).style(
                    accent_on_popup(),
                ),
                r,
            );
            zones.push(PopupZone { rect: r, kind: *kind });
            x += w + 2; // a gap so adjacent buttons are visually distinct
        }
    }

    let footer_p = Paragraph::new(footer).style(
        accent_bar(),
    );
    f.render_widget(footer_p, footer_area);
}
