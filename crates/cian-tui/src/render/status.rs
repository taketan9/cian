//! 状態行・コマンドの入力行・キーの案内・進捗バーを描く。

use super::*;

/// A prompt line with a right-aligned hint, used by filter mode.
/// The one style a typed prompt wears, wherever it is typed: a dark bar with
/// white on it. The file panes' `:` and `/` have always looked like this, and
/// the viewer's now do too — a prompt that changed colour depending on which
/// half of cian raised it was the same prompt pretending to be two.
pub(crate) fn prompt_style() -> Style {
    Style::default()
        .bg(theme().popup_bg)
        .fg(readable_on(theme().popup_bg))
        .add_modifier(Modifier::BOLD)
}

pub(super) fn draw_prompt_line(f: &mut Frame, area: Rect, left: &str, right: &str) {
    let style = prompt_style();
    f.render_widget(Paragraph::new(left).style(style), area);
    // 桁で。いまの `right` は英数字だけだが、測定方法を字数にしておくと
 // 日本語を1語入れた瞬間に右端がずれる（4か所やっている）。
    let w = crate::util::width(right) as u16 + 1;
    if area.width > w {
        let hint = Rect::new(area.x + area.width - w, area.y, w, 1);
        f.render_widget(
            Paragraph::new(right).style(
                style.fg(muted_on(theme().popup_bg)).remove_modifier(Modifier::BOLD),
            ),
            hint,
        );
    }
}

/// The `:` line, with the caret where the next character will land.
///
/// **It had no caret because it had no cursor**: the line only ever grew and
/// shrank at the end, so there was nothing to draw. Now that Left, Right,
/// Home and End work, the caret is the only thing that says where they went.
pub(super) fn draw_command_line(f: &mut Frame, area: Rect, buf: &str, cursor: usize) {
    let chars: Vec<char> = buf.chars().collect();
    let at = cursor.min(chars.len());
    let before: String = chars[..at].iter().collect();
    let on: String = chars.get(at).map(|c| c.to_string()).unwrap_or_else(|| " ".to_string());
    let after: String = chars.get(at + 1..).map(|s| s.iter().collect()).unwrap_or_default();
    let line = Line::from(vec![
        Span::raw(":"),
        Span::raw(before),
        Span::styled(on, Style::default().fg(readable_on(theme().accent)).bg(theme().accent)),
        Span::raw(after),
    ]);
    let p = Paragraph::new(line).style(prompt_style());
    f.render_widget(p, area);
}

/// Blend `c` toward white by `t` (0 = unchanged, 1 = fully lit). Used for the
/// operation flash, which fades a border back to its resting color.
/// The recording-border color at time `elapsed`: carmine that pulses between a
/// deep and a bright shade on a ~10-second cycle, so a logging pane reads as
/// "● recording" without ever disappearing.
pub(super) fn recording_pulse(elapsed: std::time::Duration) -> Color {
    let period = 10.0_f32;
    let phase = (elapsed.as_secs_f32() % period) / period;
    // Smooth 0→1→0 over the cycle (cosine), never reaching either extreme.
    let level = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * phase).cos();
    let lerp = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * level) as u8;
    // Deep carmine → bright carmine.
    Color::Rgb(lerp(120, 214), lerp(0, 45), lerp(20, 70))
}

pub(super) fn fade(c: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let (r, g, b) = match c {
        Color::Rgb(r, g, b) => (r, g, b),
        // Named colors have no components to blend; approximate with a light
        // neutral so the flash still reads.
        _ => (200, 220, 255),
    };
    let mix = |v: u8| (v as f32 + (255.0 - v as f32) * t) as u8;
    Color::Rgb(mix(r), mix(g), mix(b))
}

/// Colour a status message by what kind of news it carries, so a failure never
/// wears the same clothes as a success. Classified from the text itself —
/// messages come from a hundred call sites and most already start with a glyph
/// (✔/⚠) or contain an unambiguous failure word; the rest stay accent-neutral.
pub(crate) fn message_color(msg: &str) -> Color {
    const GOOD: Color = Color::Rgb(110, 200, 130);
    const WARN: Color = Color::Rgb(235, 200, 100);
    const BAD: Color = Color::Rgb(235, 110, 110);
    if msg.starts_with('✔') || msg.starts_with("saved") || msg.starts_with("copied")
        || msg.starts_with("renamed") || msg.starts_with("created")
    {
        return GOOD;
    }
    if msg.starts_with('⚠') || msg.contains("cancelled") || msg.contains("中止")
        || msg.contains("unsaved") || msg.contains("未保存")
    {
        return WARN;
    }
    let lower = msg.to_lowercase();
    if lower.contains("fail") || lower.contains("error") || lower.contains("cannot")
        || lower.contains("not found") || lower.contains("denied")
        || msg.contains("できません") || msg.contains("失敗") || msg.contains("ありません")
    {
        return BAD;
    }
    theme().accent
}

pub(super) fn focus_badge_color(mode: Mode) -> Color {
    match mode {
        Mode::Normal => CIAN,
        Mode::Visual => Color::Rgb(255, 140, 0),
        Mode::Search => Color::Rgb(80, 200, 120),
        Mode::Command => Color::Rgb(200, 100, 200),
        Mode::Filter => Color::Rgb(80, 200, 120),
        // **The shell is a surface too.** It used to be gold; his call:
        // 「シェルパネルに焦点があたったときは、金じゃなくシアンにして
        // ほしい。アクティブパネルはシアンにしたい」。The frame answers
        // "which surface has the keys", and an answer that changes colour
        // depending on *which* surface is one more thing to learn. Green and
        // purple stay: those say what you are *doing*, not where you are.
        Mode::Shell => CIAN,
    }
}

/// The keys worth advertising in the current context.
///
/// Deliberately short and mode-specific: a bar listing everything is wallpaper
/// that stops being read. `?` is always last so the full manual is reachable
/// from whatever state the user is stuck in.
pub(crate) fn key_hints(app: &App) -> Vec<(&'static str, &'static str)> {
    // Pick the English or Japanese label; the key column is the same either way.
    let ja = app.lang == Lang::Ja;
    let d = move |en: &'static str, jp: &'static str| -> &'static str {
        if ja {
            jp
        } else {
            en
        }
    };
    // A file docked in this pane: the hints are the file's, because the keys
    // are. The full-screen viewer carries its own bar inside its frame; a
    // docked one is only as wide as the pane, so its hints go here where
    // there is room for them.
    if matches!(app.popup, Popup::Viewer { .. }) && app.viewer_dock == Some(app.focused) {
        let editing = matches!(app.popup, Popup::Viewer { editing: true, .. });
        // Notepad style first: half of what the editor otherwise advertises
        // does not exist there. There is no mode for Esc to leave and no
        // command line for `:q` to be typed at, so those two hints would be
        // instructions that fail.
        if app.notepad_keys() {
            return vec![
                ("Ctrl+S", d("save", "保存")),
                ("Shift+←→", d("select", "選択")),
                ("Ctrl+C / V", d("copy / paste", "コピー / 貼り付け")),
                ("Ctrl+F", d("search", "検索")),
                ("Esc", d("close", "閉じる")),
                // Not `T`: that is a character in this grammar and a vi motion
                // in the other, so it only reaches the switch from a listing.
                // The panel's own menu is what is reachable from inside it —
                // by right-click too, which no terminal can take away.
                ("S-Enter", d("menu. editor keys", "メニュー。キー操作切替")),
            ];
        }
        // `T` on both of vim's rows. Someone who opens a file, types a
        // sentence and watches it not appear is not going to find the switch
        // by guessing that a *file manager* menu holds it — and that person is
        // exactly who it was added for. It costs one column to say so, and no
        // heuristic has to work out whether they are lost.
        // Only what works *while typing*. `:` and `?` are characters here —
        // the editor takes every key that is not an F-key or Shift+Enter — so
        // `:q`, `:notepad` and `?` were three hints that typed themselves into
        // the file. The `T` on this row was found and fixed; its neighbours,
        // which are wrong for the same reason, were not re-read at the time.
        return if editing {
            vec![
                ("Ctrl+S", d("save", "保存")),
                ("Esc", d("leave the editor", "編集終了")),
                ("S-Enter", d("menu", "メニュー")),
            ]
        } else {
            vec![
                ("/", d("search", "検索")),
                ("i", d("edit", "編集")),
                ("v", d("select", "選択")),
                ("y", d("copy", "コピー")),
                ("d c y", d("+ motion", "＋モーション")),
                ("Tab", d("the other pane", "反対ペインへ")),
                (":q", d("close", "閉じる")),
                (":notepad", d("notepad keys", "notepad のキー操作に")),
                ("?", d("keys", "キー一覧")),
            ]
        };
    }
    if app.focused == FocusedPane::Shell {
        let mut v = vec![("Esc", d("files", "ファイル"))];
        // How to copy out of a shell, which nothing on screen said. Shown while
        // a selection is up, when it is the question being asked; the rest of
        // the time the row has more useful things on it.
        if app.shell_ctrl_c_copies() {
            v.push(("^C", d("copy the selection", "選択をコピー")));
        } else {
            v.push((d("drag", "ドラッグ"), d("select = copy", "選択でコピー")));
        }
        // When the last output looks like an error, nudge toward asking Carmine
        // to explain it — the action lives at the top of the shell menu
        // (Shift+Enter), which works everywhere a modifier-combo might not.
        if app.shell_error_detected() {
            v.push(("⚠ S-Enter", d("explain error", "エラーを説明")));
        }
        // Moving between split panes only exists once there is a split, and it
        // is the hint most worth showing then — the key is easy to forget and
        // there is nothing on screen otherwise to suggest it.
        if app.shell.active_pane_count() > 1 {
            v.push(("S-F1/S-F2", d("prev/next pane", "前/次のペイン")));
        }
        v.extend([
            // F1..F8 jump straight to tab N; naming F1/F2 stands in for the row.
            ("F1/F2", d("tab 1/2", "タブ1/2")),
            ("F9", d("new tab", "新規タブ")),
            ("F10", d("close tab", "タブを閉じる")),
            // Named per key rather than as a pair. "S-F8/F9" read as
            // "Shift+F8 or F9" — with plain F9 (new tab) sitting right beside
            // it — and gave no clue which key gave which orientation.
            ("S-F8", d("v-split", "左右分割")),
            ("S-F9", d("h-split", "上下分割")),
            ("S-F10", d("close split", "分割を閉じる")),
            ("F12", d("zoom", "ズーム")),
            // No `? help` here: in the shell `?` is a literal character that
            // goes to the running program, so advertising it would be a lie.
            // Shift+Enter opens the menu, which leads to the manual.
            ("S-Enter", d("menu", "メニュー")),
        ]);
        return v;
    }
    match app.mode {
        Mode::Visual => vec![
            ("j/k", d("extend", "伸ばす")),
            ("a", d("all", "全選択")),
            ("gg/G", d("top/bottom", "先頭/末尾")),
            ("Enter", d("confirm", "確定")),
            ("Esc", d("cancel", "取消")),
        ],
        Mode::Filter => vec![
            ("type", d("narrow", "フィルタ")),
            ("Enter", d("keep", "適用")),
            ("Esc", d("clear", "解除")),
        ],
        Mode::Command => vec![("Enter", d("run", "実行")), ("Esc", d("cancel", "取消"))],
        // A flat / search listing is a mode of its own: the one thing that must
        // be obvious is how to get out of it, then that marks and file ops work
        // on the results just like a normal listing.
        // Inside an archive the keys mean archive things — and there is
        // nothing else on screen to say so, which is exactly when the bar
        // earns its row.
        _ if app.active_pane().map(|p| p.archive_view().is_some()).unwrap_or(false) => {
            let mut v = vec![
                ("Enter/l", d("in", "入る")),
                // Backspace, not `-/h`: `-` is bound to nothing at all unless
                // a keymap says so, and `h` opens the directory history.
                ("Bksp", d("out", "戻る")),
                ("F3", d("view member", "メンバー閲覧")),
                ("Space", d("mark", "マーク")),
                ("c", d("extract →", "展開 →")),
            ];
            // The write half exists for zip only; saying so beats a key that
            // answers "read-only for now".
            let zip = app
                .active_pane()
                .and_then(|p| p.archive_view())
                .map(|(a, _)| {
                    a.extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("jar"))
                        .unwrap_or(false)
                })
                .unwrap_or(false);
            if zip {
                v.extend([("r", d("rename", "リネーム")), ("d", d("delete", "削除"))]);
            } else {
                v.push(("", d("(this archive cannot be written)", "（このアーカイブは書き換えられません）")));
            }
            v.push(("?", d("help", "ヘルプ")));
            v
        }
        // A narrowed listing says how to widen it again, in the bar rather than
        // in the manual: the state is easy to get into and used to be hard to
        // notice you were in.
        _ if app.active_pane().map(|p| !p.filter.is_empty()).unwrap_or(false) => vec![
            ("⇦/Esc", d("clear filter", "フィルタ解除")),
            ("Space", d("mark", "マーク")),
            ("/", d("filter", "フィルタ")),
            ("Enter", d("open", "開く")),
            ("F3", d("view", "閲覧")),
            ("M", d("menu", "メニュー")),
            ("?", d("help", "ヘルプ")),
        ],
        _ if app.active_pane().map(|p| p.is_flat()).unwrap_or(false) => vec![
            ("b/Esc", d("leave", "戻る")),
            ("Space", d("mark", "マーク")),
            ("/", d("filter", "フィルタ")),
            ("Enter", d("open", "開く")),
            ("F3", d("view", "閲覧")),
            ("?", d("help", "ヘルプ")),
        ],
        // Ordered by how often each is reached for: a narrow window drops
        // from the end, and `? help` is reserved separately. Kept short on
        // purpose — a bar listing everything becomes wallpaper, and the
        // manual is one keystroke away.
        _ => vec![
            // Switching focus between the two file panes and the shell is the
            // core two-pane move, so it leads the bar.
            ("←→", d("panes", "ペイン")),
            ("S-J", d("shell", "シェル")),
            ("Space", d("mark", "マーク")),
            ("/", d("filter", "フィルタ")),
            (",", d("sort", "並替")),
            ("S-F", d("find", "検索")),
            ("C-F", d("grep", "grep")),
            ("b", d("branch", "ブランチ")),
            ("F3", d("view", "閲覧")),
            ("M", d("menu", "メニュー")),
            // The tab F-keys, which are otherwise invisible: F1/F2 step tabs,
            // F9 opens one, F10 closes one.
            ("F1/F2", d("prev/next tab", "前/次タブ")),
            ("F9", d("new tab", "新規タブ")),
            ("F10", d("close tab", "タブを閉じる")),
            // Last, so it is the first to drop on a narrow window: comparing
            // two files is the rarest of these by some distance.
            ("=", d("diff", "差分")),
            ("?", d("help", "ヘルプ")),
        ],
    }
}

pub(super) fn draw_key_hints(f: &mut Frame, area: Rect, app: &App) {
    let key_style = Style::default()
        // The accent, fitted to the bar: on a light theme the accent and the
        // status bar are two shades of the same idea.
        .fg(text_tone(theme().accent, theme().status_bg))
        .bg(theme().status_bg)
        .add_modifier(Modifier::BOLD);
    // The description is quieter than its key, on whatever the status bar is
    // painted — the fixed grey it used to be was picked against a dark bar.
    let desc_style = Style::default().fg(muted_on(theme().status_bg)).bg(theme().status_bg);
    let gap = Span::styled("   ", desc_style);

    let hints = key_hints(app);
    // +4 for the space between key and label plus the trailing gap. Display
    // width, not char count, so wide (CJK) labels don't overflow the row.
    let width_of = |(k, d): &(&str, &str)| width(k) as u16 + width(d) as u16 + 4;

    // The last hint is always `? help`. It is the way out of not knowing any
    // of the others, so it must never be the entry that a narrow window drops
    // — reserve its width and truncate the middle instead.
    let (body, tail) = hints.split_at(hints.len().saturating_sub(1));
    let reserved: u16 = tail.iter().map(width_of).sum();

    let mut spans = vec![Span::styled(" ", desc_style)];
    let mut used = 1u16;
    for h in body {
        let w = width_of(h);
        if used + w + reserved > area.width {
            break;
        }
        used += w;
        spans.push(Span::styled(h.0, key_style));
        spans.push(Span::styled(format!(" {}", h.1), desc_style));
        spans.push(gap.clone());
    }
    for h in tail {
        if used + width_of(h) <= area.width {
            spans.push(Span::styled(h.0, key_style));
            spans.push(Span::styled(format!(" {}", h.1), desc_style));
        }
    }
    f.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().bg(theme().status_bg)),
        area,
    );
}

pub(super) fn draw_status(f: &mut Frame, area: Rect, app: &App) {
    let focus_label = match app.focused {
        FocusedPane::Left => "L",
        FocusedPane::Right => "R",
        FocusedPane::Shell => "S",
    };
    let badge_bg = focus_badge_color(app.mode);
    let (item_count, mark_count) = match app.active_pane() {
        Some(p) => (p.entries.len(), p.mark_count()),
        None => (0, 0),
    };
    let dim_sep = Span::styled(
        "  ▏  ",
        Style::default().fg(muted_on(theme().status_bg)).bg(theme().status_bg),
    );
    let pad = Span::styled(" ", Style::default().bg(theme().status_bg));
    // Every chip's colour is fitted to the bar it is drawn on. The colours
    // here mean something — amber for a filling disk, green for a clean tree
    // — and were picked against a dark bar; on a light one they were their
    // own background with words in it.
    let chip = |label: String, fg: Color| {
        Span::styled(
            label,
            Style::default()
                .fg(text_tone(fg, theme().status_bg))
                .bg(theme().status_bg)
                .add_modifier(Modifier::BOLD),
        )
    };

    let ja = app.lang == Lang::Ja;
    let items_chip = if ja {
        format!("{} 件", item_count)
    } else {
        format!("{} items", item_count)
    };
    let marks_chip = if ja {
        format!("マーク {}", mark_count)
    } else {
        format!("marks {}", mark_count)
    };
    // The badge names the mode once it leaves Normal (helix-style): the pane
    // letter alone said *where* keys go but not *what* they currently mean.
    let mode_word = match app.mode {
        Mode::Normal | Mode::Shell => "",
        Mode::Visual => " VISUAL",
        Mode::Search => " SEARCH",
        Mode::Command => " CMD",
        Mode::Filter => " FILTER",
    };
    // With the editor panel in focus, the badge is the *file's* mode — READ,
    // EDIT, COMMAND, VISUAL — because that is what the next key will mean.
    // It used to live on the panel's own frame; docked in a pane there is no
    // room for it there, and this is where the window already reports what is
    // going on.
    let notepad_keys = app.notepad_keys();
    let docked_editor = app
        .viewer_dock
        .filter(|p| *p == app.focused)
        .and_then(|_| editor_mode_of(&app.popup, notepad_keys))
        .map(editor_mode);
    let (badge_text, badge_bg) = match docked_editor {
        Some((word, colour)) => (format!(" {focus_label} {word} "), colour),
        None => (format!(" {}{} ", focus_label, mode_word), badge_bg),
    };
    let mut spans: Vec<Span> = vec![
        Span::styled(
            badge_text,
            Style::default().fg(readable_on(badge_bg)).bg(badge_bg).add_modifier(Modifier::BOLD),
        ),
        pad.clone(),
    ];
    if docked_editor.is_some() {
        if let Some((line, col)) = editor_position(&app.popup) {
            spans.push(chip(format!("{line}:{col}"), readable_on(theme().status_bg)));
            spans.push(dim_sep.clone());
        }
    }
    spans.extend([
        chip(items_chip, readable_on(theme().status_bg)),
        dim_sep.clone(),
        chip(
            marks_chip,
            if mark_count > 0 { theme().mark_fg } else { muted_on(theme().status_bg) },
        ),
    ]);

    // The whole name of the file under the cursor.
    //
    // Both desktop views cut a long name to the width they have — the detail
    // view to its name column, the grid to its tile — and a cut name is not a
    // name: `2026-04_...port.xlsx` could be any of six files. The bar has the
    // width, and the cursor is the one row anyone needs it for.
    if let Some(name) = app
        .active_pane()
        .and_then(|p| p.selected())
        .map(|e| e.name.clone())
        .filter(|n| n != "..")
    {
        spans.push(dim_sep.clone());
        spans.push(chip(name, readable_on(theme().status_bg)));
    }

    // `:mirror` is a mode, and a mode that moves the *other* pane has to be
    // visible on the bar that describes this one.
    if app.mirror {
        spans.push(dim_sep.clone());
        spans.push(chip(
            if ja { "ミラー".to_string() } else { "mirror".to_string() },
            Color::Rgb(120, 180, 240),
        ));
    }

    // **A mask is the one that follows you**, so it is the one most likely to
    // be forgotten: a directory that looks empty, three folders later, with
    // nothing on screen to say why. It is drawn in the filter's own green so
    // the two read as the same kind of fact, and it is never not shown.
    if let Some(mask) = app.active_pane().map(|p| p.mask.clone()).filter(|m| !m.is_empty()) {
        // **Counted without `..`.** `item_count` includes the way-up row, so
        // a masked listing said "4 of 4" while hiding one — a chip claiming
        // nothing was hidden is worse than no chip at all.
        let (shown, total) = match app.active_pane() {
            Some(p) => (
                p.entries.iter().filter(|e| !e.is_parent).count(),
                p.all_entries.iter().filter(|e| !e.is_parent).count(),
            ),
            None => (0, 0),
        };
        spans.push(dim_sep.clone());
        let mask_chip = if ja {
            format!("マスク {} ({}/{} 件)", mask, shown, total)
        } else {
            format!("mask {} ({} of {})", mask, shown, total)
        };
        spans.push(chip(mask_chip, Color::Rgb(80, 200, 120)));
    }

    // A narrowed listing must never look like a complete one, so the active
    // filter stays visible after leaving filter mode.
    if let Some(filter) = app.active_pane().map(|p| p.filter.clone()).filter(|f| !f.is_empty()) {
        let total = app.active_pane().map(|p| p.all_entries.len()).unwrap_or(0);
        spans.push(dim_sep.clone());
        let filter_chip = if ja {
            format!("フィルタ /{} ({}/{} 件)", filter, item_count, total)
        } else {
            format!("filter /{} ({} of {})", filter, item_count, total)
        };
        spans.push(chip(filter_chip, Color::Rgb(80, 200, 120)));
    }

    // The git branch of the active pane's repository, with ahead/behind and a
    // changed-file count — the "branch bar" every developer glances at.
    if let Some(git) = app.git_for(app.focused) {
        spans.push(dim_sep.clone());
        let branch_glyph = if nerd_fonts() { "\u{e0a0} " } else { "" };
        let mut label = format!("{}{}", branch_glyph, git.branch);
        if git.ahead > 0 {
            label.push_str(&format!(" ↑{}", git.ahead));
        }
        if git.behind > 0 {
            label.push_str(&format!(" ↓{}", git.behind));
        }
        let changed = git.changed_count();
        if changed > 0 {
            label.push_str(&format!("  ✚{}", changed));
        }
        // Green when clean, amber when there are uncommitted changes.
        let color = if changed > 0 { Color::Rgb(240, 210, 120) } else { Color::Rgb(130, 205, 150) };
        spans.push(chip(label, color));
    }

    // Free space on the active pane's mount — always in view, since a copy or
    // an extract of a huge tree is a glance away from "will this fit". Amber
    // past 80% used, red past 95%, so a filling disk announces itself.
    if let Some(u) = app.disk_for(app.focused) {
        spans.push(dim_sep.clone());
        let frac = u.used_fraction();
        let color = if frac >= 0.95 {
            Color::Rgb(230, 110, 110)
        } else if frac >= 0.80 {
            Color::Rgb(240, 210, 120)
        } else {
            Color::Rgb(130, 175, 210)
        };
        let label = format!(
            "{}{} free / {}",
            if nerd_fonts() { "\u{f0a0} " } else { "" },
            cian_core::disk::human_size(u.free),
            cian_core::disk::human_size(u.total),
        );
        spans.push(chip(label, color));
    }

    if app.zoomed {
        spans.push(dim_sep.clone());
        spans.push(chip("[zoom]".to_string(), theme().accent));
    }

    // A running operation keeps a chip here — the whole story once the
    // progress popup is tucked away, a heartbeat even while it shows.
    if let Some(job) = &app.op_job {
        spans.push(dim_sep.clone());
        let p = &job.latest;
        let pct = if let Some(f) = (p.bytes_done * 100).checked_div(p.bytes_total) {
            format!(" {}%", f.min(100))
        } else if p.files_total > 0 {
            format!(" {}/{}", p.files_done, p.files_total)
        } else {
            String::new()
        };
        let queued = if app.op_queue.is_empty() {
            String::new()
        } else {
            format!(" +{}", app.op_queue.len())
        };
        if app.op_stalled() {
            let secs = job.last_progress.elapsed().as_secs();
            spans.push(chip(
                format!("⚠ {}{} — stalled {}s{}", job.label, pct, secs, queued),
                Color::Rgb(235, 200, 100),
            ));
        } else {
            // …and the ceiling, when there is one: a transfer that is slow on
            // purpose should say so, or it looks like a transfer that is slow.
            let capped = match app.transfer_limit {
                Some(b) => format!("  ≤{}", crate::rate_text(b)),
                None => String::new(),
            };
            spans.push(chip(
                format!("↻ {}{}{}{}", job.label, pct, queued, capped),
                theme().accent,
            ));
        }
    }

    let has_msg = app.message.as_ref().is_some_and(|m| !m.is_empty());
    if let Some(msg) = app.message.as_ref() {
        if !msg.is_empty() {
            spans.push(dim_sep.clone());
            spans.push(Span::styled(
                format!("◂ {}", msg),
                Style::default()
                    .fg(text_tone(message_color(msg), theme().status_bg))
                    .bg(theme().status_bg)
                    .add_modifier(Modifier::ITALIC | Modifier::BOLD),
            ));
        }
    }

    // Everything on this row except the message is also on screen somewhere
    // else — the path is in the pane title, the branch in its header. The
    // message is the only thing here that is news, and it was last in the
    // queue for space: on a real terminal with a long path and a git chip it
    // was pushed off the right-hand edge and simply never seen. So when they
    // do not all fit, the chips give way, one at a time, from the left —
    // keeping the mode chip, which is what says whether a keystroke will be
    // read as a command.
    if has_msg {
        let total = |v: &[Span]| v.iter().map(|s| width(&s.content)).sum::<usize>();
        let room = area.width as usize;
        // The message is the last two spans (separator + text); never drop it.
        while total(&spans) > room && spans.len() > 3 {
            spans.remove(1);
        }
    }

    let line = Line::from(spans);
    let p = Paragraph::new(line).style(Style::default().bg(theme().status_bg));
    f.render_widget(p, area);

    // The active shell pane's title (its `user@host: cwd`), right-aligned so it
    // sits in the bottom-right and tracks whichever split/tab is active —
    // rather than staying on the first pane. Drawn as its own right-aligned
    // paragraph over the same row.
    // …but not over a message. The title is the same every frame; the message
    // is the answer to what was just pressed.
    if let Some(title) = app.shell.active_title().filter(|_| !has_msg) {
        let shown = format!(" {} ", truncate(&title, (area.width / 2).max(8) as usize));
        f.render_widget(
            Paragraph::new(shown)
                .alignment(Alignment::Right)
                .style(
                    Style::default()
                        .fg(Color::Rgb(150, 200, 235))
                        .bg(theme().status_bg)
                        .add_modifier(Modifier::BOLD),
                ),
            area,
        );
    }
}

/// A progress bar for the running file operation, and the way to stop it.
pub(super) fn draw_op_progress(f: &mut Frame, area: Rect, app: &App) {
    let Some(job) = &app.op_job else { return };
    draw_progress_bar(f, area, job.label, &job.latest, job.started, app.lang);
}

/// A centered progress dialog: label, current item, a bar, counts and elapsed.
/// Shared by file operations and the directory comparison.
pub(super) fn draw_progress_bar(
    f: &mut Frame,
    area: Rect,
    label: &str,
    p: &cian_core::progress::Progress,
    started: Instant,
    lang: Lang,
) {
    let w = 74u16.min(area.width.saturating_sub(2));
    let rect = centered_rect(w, 8, area);
    clear_popup(f, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(accent_on_popup())
        .title(format!(" {} ", tr_op_label(lang, label)));
    let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
    f.render_widget(block, rect);

    // Which entry, shortened from the middle so the directory and the filename
    // both stay legible.
    f.render_widget(
        Paragraph::new(truncate_middle(&p.current, inner.width as usize))
            .style(Style::default().fg(Color::Rgb(190, 190, 210))),
        Rect::new(inner.x, inner.y, inner.width, 1),
    );

    let frac = p.fraction().clamp(0.0, 1.0);
    let bar_y = inner.y + 2;
    f.render_widget(
        Block::default().style(Style::default().bg(Color::Rgb(50, 50, 66))),
        Rect::new(inner.x, bar_y, inner.width, 1),
    );
    let filled = ((inner.width as f32) * frac).round() as u16;
    if filled > 0 {
        f.render_widget(
            Block::default().style(Style::default().bg(theme().accent)),
            Rect::new(inner.x, bar_y, filled.min(inner.width), 1),
        );
    }

    let counts = if p.bytes_total > 0 {
        format!(
            "{} / {}   ({} of {} files)",
            cian_core::human_size(p.bytes_done),
            cian_core::human_size(p.bytes_total),
            p.files_done,
            p.files_total
        )
    } else {
        format!("{} of {} files", p.files_done, p.files_total)
    };
    // Elapsed time, so a slow volume looks slow rather than stuck.
    let secs = started.elapsed().as_secs();
    let elapsed = if secs >= 60 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{}s", secs)
    };
    f.render_widget(
        Paragraph::new(format!("{:>3}%   {}   ·  {}", (frac * 100.0) as u16, counts, elapsed)),
        Rect::new(inner.x, bar_y + 2, inner.width, 1),
    );
    f.render_widget(
        Paragraph::new(tr(lang, " Esc = stop   b = background ", " Esc = 中止   b = バックグラウンドへ ")).style(
            Style::default().fg(readable_on(theme().accent)).bg(theme().accent).add_modifier(Modifier::BOLD),
        ),
        footer_row(inner),
    );
}

#[allow(clippy::type_complexity)]
/// Register one clickable row spanning `inner`'s width at `y`, standing in for
/// selecting list index `idx`.
pub(super) fn push_row_zone(zones: &mut Vec<PopupZone>, inner: Rect, y: u16, idx: usize) {
    zones.push(PopupZone {
        rect: Rect::new(inner.x, y, inner.width, 1),
        kind: ZoneKind::SelectRow(idx),
    });
}
