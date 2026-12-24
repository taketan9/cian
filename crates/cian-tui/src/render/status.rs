//! 状態行・コマンドの入力行・キーの案内・進捗バーを描く。

use super::*;

/// 入力の行の見た目である。ファイルのペインとビューアの `:` と `/` で共用する。
/// 場所ごとに色が違うと、同じ入力欄が別の機能に見えるためである。
pub(crate) fn prompt_style() -> Style {
    Style::default()
        .bg(theme().popup_bg)
        .fg(readable_on(theme().popup_bg))
        .add_modifier(Modifier::BOLD)
}

pub(super) fn draw_prompt_line(f: &mut Frame, area: Rect, left: &str, right: &str) {
    let style = prompt_style();
    f.render_widget(Paragraph::new(left).style(style), area);
    // 幅は字数ではなく桁で測る。字数で測ると、`right` に日本語が入った場合に右端がずれるためである。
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

/// `:` の行を、次の文字が入る位置のカーソルとともに描く。
/// 左右の矢印・Home・End で動かした位置を、利用者が確かめるための表示である。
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

/// 記録中のペインの枠線の色を、経過時間 `elapsed` から求める。
/// 暗い赤と明るい赤の間を10秒の周期で変え、消える瞬間を作らずに記録中であることを示す。
pub(super) fn recording_pulse(elapsed: std::time::Duration) -> Color {
    let period = 10.0_f32;
    let phase = (elapsed.as_secs_f32() % period) / period;
    // 明るさを周期の中で 0→1→0 と滑らかに変える。
    let level = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * phase).cos();
    let lerp = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * level) as u8;
    // 暗い赤から明るい赤までの色を求める。
    Color::Rgb(lerp(120, 214), lerp(0, 45), lerp(20, 70))
}

pub(super) fn fade(c: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let (r, g, b) = match c {
        Color::Rgb(r, g, b) => (r, g, b),
        // 名前で指定した色は混ぜる成分を持たないため、明るい灰色で代用し、強調が見えるようにする。
        _ => (200, 220, 255),
    };
    let mix = |v: u8| (v as f32 + (255.0 - v as f32) * t) as u8;
    Color::Rgb(mix(r), mix(g), mix(b))
}

/// 状態行のメッセージの色を、成功・注意・失敗の種類で変える。
/// 多くの箇所が文だけを渡すため、先頭の記号（✔・⚠）と失敗を表す語から種類を判断する。
pub(crate) fn message_color(msg: &str) -> Color {
    const GOOD: Color = Color::Rgb(110, 200, 130);
    const WARN: Color = Color::Rgb(235, 200, 100);
    const BAD: Color = Color::Rgb(235, 110, 110);
    if msg.starts_with('✔') || msg.starts_with("saved") || msg.starts_with("copied")
        || msg.starts_with("renamed") || msg.starts_with("created")
        || ["保存しました", "リネームしました", "作成しました"].iter().any(|s| msg.starts_with(s))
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
        || msg.contains("できません") || msg.contains("失敗") || msg.contains("ありません") || msg.contains("戻せません")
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
        // シェルも、フォーカスがある場合はファイルのペインと同じシアンにする。
        // 場所ごとに色を変えると、どこにフォーカスがあるかを色から読み取りにくくなる。緑や紫は操作の種類を表す。
        Mode::Shell => CIAN,
    }
}

/// 英語と日本語のどちらかの説明を選ぶ関数の型である。キーの列は言語によらず同じである。
type Pick<'a> = &'a dyn Fn(&'static str, &'static str) -> &'static str;

/// 今の状態で案内するキーの一覧を返す。多く並べると読まれないため、状態ごとに絞る。
/// `?` を最後に置き、どの状態からもマニュアルを開けるようにする。
pub(crate) fn key_hints(app: &App) -> Vec<(&'static str, &'static str)> {
    let ja = app.lang == Lang::Ja;
    let d = move |en: &'static str, jp: &'static str| -> &'static str {
        if ja {
            jp
        } else {
            en
        }
    };
    // ペインに置いたファイルにフォーカスがある場合は、ファイルのキーを案内する。
    if matches!(app.popup, Popup::Viewer { .. }) && app.viewer_dock == Some(app.focused) {
        return viewer_hints(app, &d);
    }
    if app.focused == FocusedPane::Shell {
        return shell_hints(app, &d);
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
        _ if app.active_pane().map(|p| p.archive_view().is_some()).unwrap_or(false) => {
            archive_hints(app, &d)
        }
        // 絞り込んだ一覧は、絞り込みを外す方法を案内する。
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
        _ => listing_hints(&d),
    }
}

/// ペインに置いたファイルのキーの案内を作る。notepad の方式では、Esc で抜けるモードも `:` の行も無い。
fn viewer_hints(app: &App, d: Pick) -> Vec<(&'static str, &'static str)> {
    let editing = matches!(app.popup, Popup::Viewer { editing: true, .. });
    if app.notepad_keys() {
        return vec![
            ("Ctrl+S", d("save", "保存")),
            ("Shift+←→", d("select", "選択")),
            ("Ctrl+C / V", d("copy / paste", "コピー / 貼り付け")),
            ("Ctrl+F", d("search", "検索")),
            ("Esc", d("close", "閉じる")),
            // キー操作の切り替えは、パネルのメニューから行う。`T` は字として入力されるためである。
            ("S-Enter", d("menu. editor keys", "メニュー。キー操作切替")),
        ];
    }
    // 編集中は、入力しても字にならないキーだけを案内する。`:` と `?` はファイルへ入力されるためである。
    if editing {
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
    }
}

/// シェルのキーの案内を作る。シェルでは `?` が字としてプログラムへ届くため、`?` を案内しない。
fn shell_hints(app: &App, d: Pick) -> Vec<(&'static str, &'static str)> {
    let mut v = vec![("Esc", d("files", "ファイル"))];
    // 選択がある間は、Ctrl+C でコピーできることを案内する。
    if app.shell_ctrl_c_copies() {
        v.push(("^C", d("copy the selection", "選択をコピー")));
    } else {
        v.push((d("drag", "ドラッグ"), d("select = copy", "選択でコピー")));
    }
    // 直前の出力がエラーに見える場合は、メニューのエラーの説明を案内する。
    if app.shell_error_detected() {
        v.push(("⚠ S-Enter", d("explain error", "エラーを説明")));
    }
    // 分割の移動は、分割がある場合だけ案内する。
    if app.shell.active_pane_count() > 1 {
        v.push(("S-F1/S-F2", d("prev/next pane", "前/次のペイン")));
    }
    v.extend([
        ("F1/F2", d("tab 1/2", "タブ1/2")),
        ("F9", d("new tab", "新規タブ")),
        ("F10", d("close tab", "タブを閉じる")),
        // 分割のキーは1つずつ書く。「S-F8/F9」と書くと、F9 だけで分割すると読めるためである。
        ("S-F8", d("v-split", "左右分割")),
        ("S-F9", d("h-split", "上下分割")),
        ("S-F10", d("close split", "分割を閉じる")),
        ("F12", d("zoom", "ズーム")),
        ("S-Enter", d("menu", "メニュー")),
    ]);
    v
}

/// 書庫の中のキーの案内を作る。書き換えられるのは zip と jar だけである。
fn archive_hints(app: &App, d: Pick) -> Vec<(&'static str, &'static str)> {
    let mut v = vec![
        ("Enter/l", d("in", "入る")),
        // 戻るキーは Backspace である。`h` はディレクトリの履歴を開く。
        ("Bksp", d("out", "戻る")),
        ("F3", d("view member", "メンバー閲覧")),
        ("Space", d("mark", "マーク")),
        ("c", d("extract →", "展開 →")),
    ];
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

/// 一覧のキーの案内を、よく使う順に作る。狭いウィンドウでは末尾から省く。
fn listing_hints(d: Pick) -> Vec<(&'static str, &'static str)> {
    vec![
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
        ("F1/F2", d("prev/next tab", "前/次タブ")),
        ("F9", d("new tab", "新規タブ")),
        ("F10", d("close tab", "タブを閉じる")),
        ("=", d("diff", "差分")),
        ("?", d("help", "ヘルプ")),
    ]
}

pub(super) fn draw_key_hints(f: &mut Frame, area: Rect, app: &App) {
    let key_style = Style::default()
        // キーの文字の色を、案内の行の背景に合わせて調整する。明るい配色では、2つの色が近く読みにくいためである。
        .fg(text_tone(theme().accent, theme().status_bg))
        .bg(theme().status_bg)
        .add_modifier(Modifier::BOLD);
    // 説明はキーより控えめな色にする。色を固定すると明るい背景で読めなくなるため、案内の行の背景から求める。
    let desc_style = Style::default().fg(muted_on(theme().status_bg)).bg(theme().status_bg);
    let gap = Span::styled("   ", desc_style);

    let hints = key_hints(app);
    // キーと説明の間の空白と末尾の空白の分として4を足す。文字数で測ると日本語の説明が行からはみ出すため、桁の幅で測る。
    let width_of = |(k, d): &(&str, &str)| width(k) as u16 + width(d) as u16 + 4;

    // 最後の案内は `? help` で、ほかのキーを知らない利用者がマニュアルを開く手段である。
    // 幅が狭くても消えないように、先に幅を確保し、途中の案内を省く。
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

/// 状態行の項目の区切りを作る。
fn status_sep() -> Span<'static> {
    Span::styled(
        "  ▏  ",
        Style::default().fg(muted_on(theme().status_bg)).bg(theme().status_bg),
    )
}

/// 状態行の項目を作る。色は状態行の背景に合わせて読める濃さに直す。
fn status_chip(label: String, fg: Color) -> Span<'static> {
    Span::styled(
        label,
        Style::default()
            .fg(text_tone(fg, theme().status_bg))
            .bg(theme().status_bg)
            .add_modifier(Modifier::BOLD),
    )
}

/// 状態行の先頭の、ペインとモードの印・件数・マーク数・カーソルの下の名前を作る。
fn status_head(app: &App) -> Vec<Span<'static>> {
    let focus_label = match app.focused {
        FocusedPane::Left => "L",
        FocusedPane::Right => "R",
        FocusedPane::Shell => "S",
    };
    let (item_count, mark_count) = match app.active_pane() {
        Some(p) => (p.entries.len(), p.mark_count()),
        None => (0, 0),
    };
    let ja = app.lang == Lang::Ja;
    let items_chip = if ja { format!("{} 件", item_count) } else { format!("{} items", item_count) };
    let marks_chip = if ja { format!("マーク {}", mark_count) } else { format!("marks {}", mark_count) };
    // 印は、Normal 以外のモードの名前も表示する。次のキーがどう読まれるかを示すためである。
    let mode_word = match app.mode {
        Mode::Normal | Mode::Shell => "",
        Mode::Visual => " VISUAL",
        Mode::Search => " SEARCH",
        Mode::Command => " CMD",
        Mode::Filter => " FILTER",
    };
    // エディタのパネルにフォーカスがある場合は、ファイルのモードを印に表示する。
    let docked_editor = app
        .viewer_dock
        .filter(|p| *p == app.focused)
        .and_then(|_| editor_mode_of(&app.popup, app.notepad_keys()))
        .map(editor_mode);
    let (badge_text, badge_bg) = match docked_editor {
        Some((word, colour)) => (format!(" {focus_label} {word} "), colour),
        None => (format!(" {}{} ", focus_label, mode_word), focus_badge_color(app.mode)),
    };
    let mut spans: Vec<Span> = vec![
        Span::styled(
            badge_text,
            Style::default().fg(readable_on(badge_bg)).bg(badge_bg).add_modifier(Modifier::BOLD),
        ),
        Span::styled(" ", Style::default().bg(theme().status_bg)),
    ];
    if docked_editor.is_some() {
        if let Some((line, col)) = editor_position(&app.popup) {
            spans.push(status_chip(format!("{line}:{col}"), readable_on(theme().status_bg)));
            spans.push(status_sep());
        }
    }
    spans.extend([
        status_chip(items_chip, readable_on(theme().status_bg)),
        status_sep(),
        status_chip(
            marks_chip,
            if mark_count > 0 { theme().mark_fg } else { muted_on(theme().status_bg) },
        ),
    ]);
    // カーソルの下のファイルの名前を省かずに表示する。一覧では長い名前が切れるためである。
    if let Some(name) = app
        .active_pane()
        .and_then(|p| p.selected())
        .map(|e| e.name.clone())
        .filter(|n| n != "..")
    {
        spans.push(status_sep());
        spans.push(status_chip(name, readable_on(theme().status_bg)));
    }
    spans
}

/// ミラー・マスク・絞り込みの項目を足す。一覧の一部を隠している状態を、常に見えるようにする。
fn push_view_chips(app: &App, spans: &mut Vec<Span<'static>>) {
    let ja = app.lang == Lang::Ja;
    if app.mirror {
        spans.push(status_sep());
        spans.push(status_chip(
            if ja { "ミラー".to_string() } else { "mirror".to_string() },
            Color::Rgb(120, 180, 240),
        ));
    }
    if let Some(mask) = app.active_pane().map(|p| p.mask.clone()).filter(|m| !m.is_empty()) {
        // `..` の行を数えない。数えると、1件隠していても「4/4 件」と表示するためである。
        let (shown, total) = match app.active_pane() {
            Some(p) => (
                p.entries.iter().filter(|e| !e.is_parent).count(),
                p.all_entries.iter().filter(|e| !e.is_parent).count(),
            ),
            None => (0, 0),
        };
        spans.push(status_sep());
        let mask_chip = if ja {
            format!("マスク {} ({}/{} 件)", mask, shown, total)
        } else {
            format!("mask {} ({} of {})", mask, shown, total)
        };
        spans.push(status_chip(mask_chip, Color::Rgb(80, 200, 120)));
    }
    if let Some(filter) = app.active_pane().map(|p| p.filter.clone()).filter(|f| !f.is_empty()) {
        let item_count = app.active_pane().map(|p| p.entries.len()).unwrap_or(0);
        let total = app.active_pane().map(|p| p.all_entries.len()).unwrap_or(0);
        spans.push(status_sep());
        let filter_chip = if ja {
            format!("フィルタ /{} ({}/{} 件)", filter, item_count, total)
        } else {
            format!("filter /{} ({} of {})", filter, item_count, total)
        };
        spans.push(status_chip(filter_chip, Color::Rgb(80, 200, 120)));
    }
}

/// git のブランチ・ディスクの空き・拡大の項目を足す。
fn push_place_chips(app: &App, spans: &mut Vec<Span<'static>>) {
    if let Some(git) = app.git_for(app.focused) {
        spans.push(status_sep());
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
        // 変更が無ければ緑、未コミットの変更があれば黄色にする。
        let color = if changed > 0 { Color::Rgb(240, 210, 120) } else { Color::Rgb(130, 205, 150) };
        spans.push(status_chip(label, color));
    }
    // 使用率が80%以上で黄色、95%以上で赤にする。
    if let Some(u) = app.disk_for(app.focused) {
        spans.push(status_sep());
        let frac = u.used_fraction();
        let color = if frac >= 0.95 {
            Color::Rgb(230, 110, 110)
        } else if frac >= 0.80 {
            Color::Rgb(240, 210, 120)
        } else {
            Color::Rgb(130, 175, 210)
        };
        let label = trf!(
            app.lang,
            "{}{} free / {}",
            "{}空き {} / {}",
            if nerd_fonts() { "\u{f0a0} " } else { "" },
            cian_core::disk::human_size(u.free),
            cian_core::disk::human_size(u.total),
        );
        spans.push(status_chip(label, color));
    }
    if app.zoomed {
        spans.push(status_sep());
        spans.push(status_chip("[zoom]".to_string(), theme().accent));
    }
}

/// 実行中のファイル操作の項目を足す。進捗の表示を隠した後も、作業の状態が分かるようにする。
fn push_job_chip(app: &App, spans: &mut Vec<Span<'static>>) {
    let Some(job) = &app.op_job else { return };
    let label = crate::theme::tr_op_label(app.lang, job.label);
    spans.push(status_sep());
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
        spans.push(status_chip(
            trf!(app.lang, "⚠ {}{} · stalled {}s{}", "⚠ {}{} · 停滞 {}秒{}", label, pct, secs, queued),
            Color::Rgb(235, 200, 100),
        ));
    } else {
        // 転送の速さに上限がある場合は、上限も表示する。
        let capped = match app.transfer_limit {
            Some(b) => format!("  ≤{}", crate::rate_text(b)),
            None => String::new(),
        };
        spans.push(status_chip(
            format!("↻ {}{}{}{}", label, pct, queued, capped),
            theme().accent,
        ));
    }
}

pub(super) fn draw_status(f: &mut Frame, area: Rect, app: &App) {
    let mut spans = status_head(app);
    push_view_chips(app, &mut spans);
    push_place_chips(app, &mut spans);
    push_job_chip(app, &mut spans);

    let has_msg = app.message.as_ref().is_some_and(|m| !m.is_empty());
    if let Some(msg) = app.message.as_ref() {
        if !msg.is_empty() {
            spans.push(status_sep());
            spans.push(Span::styled(
                format!("◂ {}", msg),
                Style::default()
                    .fg(text_tone(message_color(msg), theme().status_bg))
                    .bg(theme().status_bg)
                    .add_modifier(Modifier::ITALIC | Modifier::BOLD),
            ));
        }
    }
    // 収まらない場合は、モードの印とメッセージを残して左の項目から省く。ほかの項目は画面の別の場所にも出ているためである。
    if has_msg {
        let total = |v: &[Span]| v.iter().map(|s| width(&s.content)).sum::<usize>();
        let room = area.width as usize;
        while total(&spans) > room && spans.len() > 3 {
            spans.remove(1);
        }
    }

    let line = Line::from(spans);
    let p = Paragraph::new(line).style(Style::default().bg(theme().status_bg));
    f.render_widget(p, area);

    // 選択中のシェルの題名を右端に重ねて描く。メッセージがある間は、メッセージを隠さないよう描かない。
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

/// 実行中のファイル操作の進み具合と、中止する方法を描く。
pub(super) fn draw_op_progress(f: &mut Frame, area: Rect, app: &App) {
    let Some(job) = &app.op_job else { return };
    draw_progress_bar(f, area, job.label, &job.latest, job.started, app.lang);
}

/// 進み具合のダイアログを画面の中央に描く。操作名・処理中の項目・進捗バー・件数・経過時間を出す。
/// ファイル操作とフォルダの比較で共用する。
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

    // 処理中の項目のパスは中央を省略し、フォルダ名とファイル名の両方を読めるようにする。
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
        trf!(
            lang,
            "{} / {}   ({} of {} files)",
            "{} / {}   （{} / {} ファイル）",
            cian_core::human_size(p.bytes_done),
            cian_core::human_size(p.bytes_total),
            p.files_done,
            p.files_total
        )
    } else {
        trf!(lang, "{} of {} files", "{} / {} ファイル", p.files_done, p.files_total)
    };
    // 経過時間を表示し、遅いドライブの処理を停止と見分けられるようにする。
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
/// `inner` の幅の行 `y` を、一覧の `idx` 番目を選ぶクリックの範囲として登録する。
pub(super) fn push_row_zone(zones: &mut Vec<PopupZone>, inner: Rect, y: u16, idx: usize) {
    zones.push(PopupZone {
        rect: Rect::new(inner.x, y, inner.width, 1),
        kind: ZoneKind::SelectRow(idx),
    });
}
