//! シェルの端末のペインを描く（分割・スクロールバック・色）。

use super::*;

/// How far back through the scrollback this pane is looking: a bar down its
/// right border, and a badge saying so.
///
/// The badge matters more than the bar. Output scrolling past is the normal
/// state of a shell, and a panel that has quietly stopped following it —
/// while a build carries on underneath — is a panel that looks hung.
pub(super) fn draw_shell_scrollback(
    f: &mut Frame,
    area: Rect,
    inner: Rect,
    s: &PtySession,
    focused: bool,
) {
    let at = s.scrollback_pos();
    if at == 0 || inner.height == 0 {
        return;
    }
    let view = inner.height as usize;
    let total = at + view;
    f.render_stateful_widget(
        Scrollbar::new(ScrollbarOrientation::VerticalRight)
            .thumb_symbol("┃")
            .thumb_style(Style::default().fg(if focused { theme().accent } else { theme().border }))
            .track_symbol(Some("│"))
            .track_style(Style::default().fg(theme().border))
            .begin_symbol(None)
            .end_symbol(None),
        Rect::new(area.x + area.width.saturating_sub(1), inner.y, 1, inner.height),
        // Counting from the bottom, so the thumb is where the eye expects it:
        // at the foot of the track while looking at live output.
        &mut ScrollbarState::new(total).position(total.saturating_sub(at + view / 2)),
    );
    let badge = format!(" ↑ {at} ");
    let bw = width(&badge) as u16;
    if bw < inner.width {
        f.render_widget(
            Paragraph::new(badge).style(
                Style::default()
                    .fg(readable_on(theme().accent))
                    .bg(theme().accent)
                    .add_modifier(Modifier::BOLD),
            ),
            Rect::new(inner.x + inner.width - bw, inner.y + inner.height - 1, bw, 1),
        );
    }
}

/// Repaint every still-uncolored cell in `area` with `bg`.
pub(crate) fn tint_default_cells(f: &mut Frame, area: Rect, bg: Color) {
    tint_reset_cells(f, area, bg, None);
}

/// Like [`tint_default_cells`], but also recolors the *foreground* of cells the
/// shell left at the terminal default. On a light theme the shell's own default
/// text is otherwise a pale terminal color on the pale base — the letters you
/// type look washed out. Colors the shell chose for itself are left alone.
pub(super) fn tint_shell_base(f: &mut Frame, area: Rect, bg: Color, fg: Color) {
    tint_reset_cells(f, area, bg, Some(fg));
}

/// `area` の中で、シェルが色を決めていない（`Reset` のままの）背景を `bg` に塗る。`fg` を渡した場合は、文字の色も同じ条件で塗る。
fn tint_reset_cells(f: &mut Frame, area: Rect, bg: Color, fg: Option<Color>) {
    let buf = f.buffer_mut();
    for y in area.y..area.y.saturating_add(area.height) {
        for x in area.x..area.x.saturating_add(area.width) {
            if let Some(cell) = buf.cell_mut((x, y)) {
                if cell.bg == Color::Reset {
                    cell.set_bg(bg);
                }
                if let Some(fg) = fg.filter(|_| cell.fg == Color::Reset) {
                    cell.set_fg(fg);
                }
            }
        }
    }
}

/// シェルの枠の色を決める。枠が囲むペインが記録中の場合は、脈打つ赤にする。
fn shell_border_style(shell: &ShellPane, focused: bool, log_border: Color) -> Style {
    let panel_logs = shell
        .active_tab()
        .map(|t| {
            let single = t.leaves().len() == 1;
            (single || shell.zoom_pane)
                && matches!(
                    t.nodes.get(t.active).and_then(|n| n.as_ref()),
                    Some(Node::Leaf { session, .. }) if session.is_logging()
                )
        })
        .unwrap_or(false);
    if panel_logs {
        Style::default().fg(log_border).add_modifier(Modifier::BOLD)
    } else if focused {
        accent_on_popup()
    } else {
        Style::default().fg(theme().border)
    }
}

/// シェルがまだ無い場合と、起動したまま何も表示しない場合に、理由を文で描く。描いた場合に true を返す。
fn draw_shell_placeholder(f: &mut Frame, inner: Rect, shell: &ShellPane, lang: Lang) -> bool {
    if shell.tabs.get(shell.active).is_none() {
        let body = if let Some(err) = &shell.error {
            // 試したコマンドも表示する。起動しない原因は、多くの場合コマンドの名前にあるためである。
            format!("shell failed to start: {}\n  tried: {}", err, shell.shell_cmd)
        } else if shell.is_starting() {
            "starting shell…".to_string()
        } else {
            tr(
                lang,
                "shell pane — focus here (Shift+J / click / :shell) to start a shell. \
                 Esc returns to the files",
                "シェルパネル。ここに焦点を移すと（Shift+J ／ クリック ／ :shell）\
                 シェルが起動します。Esc でファイルへ戻ります",
            )
            .to_string()
        };
        f.render_widget(Paragraph::new(body).wrap(Wrap { trim: false }), inner);
        // 案内の文も、パネルのほかの部分と同じく背景の色を塗る。塗らないと明るい配色で読めないためである。
        if let Some(bg) = theme().base_bg {
            tint_shell_base(f, inner, bg, theme().file.plain);
        }
        return true;
    }
    // 起動して3秒たっても何も表示しない場合は、空の枠ではなく考えられる原因を表示する。
    let Some(s) = shell.active_session() else { return false };
    const PATIENCE: std::time::Duration = std::time::Duration::from_secs(3);
    if !(s.screen_is_blank() && s.age() >= PATIENCE) {
        return false;
    }
    let secs = s.age().as_secs();
    let waiting = format!(
        "{} は {secs} 秒前に起動しましたが、まだ何も表示していません。\n\n\
         プロファイルの読み込みで止まっていることがあります。\
         とくにホームが OneDrive にある環境では時間がかかります。\n\
         切り分け: init.lua に次を書いて起動し直すと、\
         プロファイルが原因かどうか分かります。\n\n\
         {}",
        shell.shell_cmd,
        r#"    cian.set_option("shell", "powershell.exe -NoLogo -NoProfile")"#,
    );
    f.render_widget(
        Paragraph::new(waiting)
            .wrap(Wrap { trim: false })
            .style(Style::default().fg(theme().dim)),
        inner,
    );
    true
}

/// Shift+F12 で拡大したペインだけを、パネルいっぱいに描く。隠したペインの数を右上に表示する。
fn draw_zoomed_leaf(f: &mut Frame, area: Rect, inner: Rect, shell: &mut ShellPane, focused: bool) {
    let active = shell.active;
    let leaf = shell.tabs[active].active;
    if let Some(tab) = shell.tabs.get_mut(active) {
        if let Some(Node::Leaf { session: s, .. }) = tab.nodes.get_mut(leaf).and_then(|n| n.as_mut()) {
            s.resize(inner.height.max(1), inner.width.max(1));
        }
    }
    if let Some(Node::Leaf { session: s, bg }) = shell.tabs[active].nodes.get(leaf).and_then(|n| n.as_ref()) {
        if let Ok(parser) = s.parser().lock() {
            f.render_widget(PseudoTerminal::new(parser.screen()), inner);
        }
        if let Some(c) = bg {
            tint_default_cells(f, inner, *c);
        }
        draw_shell_scrollback(f, area, inner, s, focused);
    }
    let (pos, total) = shell.active_pane_position();
    if total > 1 {
        let badge = format!(" ▣ pane {}/{}  ({} hidden) ", pos, total, total - 1);
        let bw = width(&badge) as u16;
        if bw < inner.width {
            let at = Rect::new(inner.x + inner.width - bw, inner.y, bw, 1);
            f.render_widget(
                Paragraph::new(badge).style(
                    Style::default()
                        .fg(readable_on(theme().accent))
                        .bg(theme().accent)
                        .add_modifier(Modifier::BOLD),
                ),
                at,
            );
        }
    }
}

/// シェルのパネルを描いてから、背景の色を塗る。端末の部品が色の無いマスに `Reset` を書くため、塗るのは描いた後である。
/// `Reset` のマスだけを塗り、シェルが決めた色（ls の色や vim の配色）は変えない。
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_shell(
    f: &mut Frame,
    area: Rect,
    shell: &mut ShellPane,
    lang: Lang,
    focused: bool,
    dividers: &mut Vec<Divider>,
    leaves: &mut Vec<(usize, usize, Rect, Rect)>,
    ov: AnimOverride,
    tab_rects: &mut Vec<(FocusedPane, usize, Rect)>,
    log_border: Color,
) {
    let border_style = shell_border_style(shell, focused, log_border);
    let mut offsets = Vec::new();
    let title = shell_tabs_title(shell, focused, &mut offsets);
    for (i, off, w) in offsets {
        tab_rects.push((FocusedPane::Shell, i, Rect::new(area.x + 1 + off, area.y, w, 1)));
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(border_style)
        .title(title);
    let inner = area.inner(Margin { vertical: 1, horizontal: 1 });
    f.render_widget(block, area);
    // 枠の中を消してから描く。`PseudoTerminal` は中身の無いセルに何も書かない。
    // 塗り残した桁に前のフレームの字が残り、PowerShell の出力が読めなくなる。
    f.render_widget(Clear, inner);

    // Remember the inner size for sizing newly-spawned panes.
    shell.rows = inner.height.max(1);
    shell.cols = inner.width.max(1);

    if draw_shell_placeholder(f, inner, shell, lang) {
        return;
    }
    // 拡大の切り替えの動きの間は、分割を背景として描くため拡大しない。
    if shell.zoom_pane && !ov.show_splits {
        draw_zoomed_leaf(f, area, inner, shell, focused);
        if let Some(bg) = theme().base_bg {
            tint_shell_base(f, inner, bg, theme().file.plain);
        }
        return;
    }

    let active = shell.active;
    let root = shell.tabs[active].root;
    // While a transition runs the PTYs keep their old size; the real resize
    // happens on the frame after it lands.
    if !ov.freeze_pty {
        if let Some(tab) = shell.tabs.get_mut(active) {
            resize_node(tab, active, root, inner, false, ov);
        }
    }
    let broadcast = shell.is_broadcasting();
    let sync_members = shell.sync_members.clone();
    let tab = &shell.tabs[active];
    render_node(f, tab, active, root, inner, tab.active, focused, false, dividers, leaves, ov, log_border, broadcast, &sync_members);
    // Fill any cell the shell left at the terminal default with the theme's
    // base, so a light theme's shell panel matches the rest.
    if let Some(bg) = theme().base_bg {
        tint_shell_base(f, inner, bg, theme().file.plain);
    }
}

/// Recursively size each leaf's PTY to its rect. `bordered` is true for leaves
/// inside a split (which draw a 1-cell border), false for a lone root leaf.
pub(super) fn resize_node(tab: &mut ShellTab, tab_idx: usize, i: usize, area: Rect, bordered: bool, ov: AnimOverride) {
    let split = match tab.nodes.get(i).and_then(|n| n.as_ref()) {
        Some(Node::Split { dir, first, second, ratio }) => Some((*dir, *first, *second, *ratio)),
        Some(Node::Leaf { .. }) => None,
        None => return,
    };
    match split {
        None => {
            let (h, w) = if bordered {
                (area.height.saturating_sub(2).max(1), area.width.saturating_sub(2).max(1))
            } else {
                (area.height.max(1), area.width.max(1))
            };
            if let Some(Node::Leaf { session: s, .. }) = tab.nodes[i].as_mut() {
                s.resize(h, w);
            }
        }
        Some((dir, first, second, ratio)) => {
            let r = ov.ratio_for(DividerTarget::ShellSplit { tab: tab_idx, node: i }, ratio);
            let rects = split_rects(dir, area, r);
            resize_node(tab, tab_idx, first, rects.0, true, ov);
            resize_node(tab, tab_idx, second, rects.1, true, ov);
        }
    }
}

/// Recursively render the split tree. Leaves inside a split get a border (the
/// active one highlighted); a lone root leaf fills its area without one.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_node(
    f: &mut Frame,
    tab: &ShellTab,
    tab_idx: usize,
    i: usize,
    area: Rect,
    active_leaf: usize,
    focused: bool,
    bordered: bool,
    dividers: &mut Vec<Divider>,
    leaves: &mut Vec<(usize, usize, Rect, Rect)>,
    ov: AnimOverride,
    log_border: Color,
    broadcast: bool,
    sync_members: &std::collections::BTreeSet<usize>,
) {
    match tab.nodes.get(i).and_then(|n| n.as_ref()) {
        Some(Node::Leaf { session, bg }) => {
            let target = if bordered {
                let is_active = focused && i == active_leaf;
                // A pane is a live sync target when broadcast is on AND either the
                // member set is empty (all panes) or it lists this leaf.
                let sync_here = broadcast && (sync_members.is_empty() || sync_members.contains(&i));
                // Broadcast/synchronize is the loudest state (input hits every
                // pane), so it wins the border colour — a bright amber with a
                // `⇄` badge on each pane it targets.
                let bs = if sync_here {
                    Style::default().fg(Color::Rgb(255, 176, 32)).add_modifier(Modifier::BOLD)
                } else if session.is_logging() {
                    Style::default().fg(log_border).add_modifier(Modifier::BOLD)
                } else if is_active {
                    accent_on_popup()
                } else {
                    Style::default().fg(dim_text(surface()))
                };
                let mut blk = Block::default().borders(Borders::ALL)
        .border_type(border_type()).border_style(bs);
                if sync_here {
                    // Show the group size (n/total) only when it is a real subset.
                    let title = if sync_members.is_empty() {
                        " ⇄ SYNC ".to_string()
                    } else {
                        let all = tab.leaves();
                        let live = all.iter().filter(|l| sync_members.contains(l)).count();
                        format!(" ⇄ SYNC {}/{} ", live, all.len())
                    };
                    blk = blk.title(title);
                }
                let pinner = area.inner(Margin { vertical: 1, horizontal: 1 });
                f.render_widget(blk, area);
                pinner
            } else {
                area
            };
            // (tab, leaf, outer area for focus, inner PTY area for selection).
            leaves.push((tab_idx, i, area, target));
            if let Ok(parser) = session.parser().lock() {
                f.render_widget(PseudoTerminal::new(parser.screen()), target);
            }
            // Tint after the PTY has drawn: it writes an explicit Reset
            // background into every cell the shell left uncolored, which would
            // otherwise clobber anything set underneath.
            if let Some(c) = bg {
                tint_default_cells(f, area, *c);
            }
            // Each half of a split says where it is looking, independently:
            // the wheel scrolls the one under the pointer, so two of them can
            // be at different places in their own output.
            draw_shell_scrollback(f, area, target, session, focused);
        }
        Some(Node::Split { dir, first, second, ratio }) => {
            let target = DividerTarget::ShellSplit { tab: tab_idx, node: i };
            let rects = split_rects(*dir, area, ov.ratio_for(target, *ratio));
            let d = match dir {
                SplitDir::LeftRight => Direction::Horizontal,
                SplitDir::TopBottom => Direction::Vertical,
            };
            dividers.push(Divider {
                zone: seam_zone(d, rects.0, rects.1),
                parent: area,
                dir: d,
                target,
            });
            render_node(f, tab, tab_idx, *first, rects.0, active_leaf, focused, true, dividers, leaves, ov, log_border, broadcast, sync_members);
            render_node(f, tab, tab_idx, *second, rects.1, active_leaf, focused, true, dividers, leaves, ov, log_border, broadcast, sync_members);
        }
        None => {}
    }
}

/// Split a rect along `dir`, giving `ratio` percent of it to the first child.
pub(super) fn split_rects(dir: SplitDir, area: Rect, ratio: u16) -> (Rect, Rect) {
    let direction = match dir {
        SplitDir::LeftRight => Direction::Horizontal,
        SplitDir::TopBottom => Direction::Vertical,
    };
    let first = ratio.min(100);
    let rects = Layout::default()
        .direction(direction)
        .constraints([Constraint::Percentage(first), Constraint::Percentage(100 - first)])
        .split(area);
    (rects[0], rects[1])
}

/// The band of cells that counts as grabbing the border between `a` and `b`.
/// The two rects are adjacent, so the seam is the last row/column of `a` plus
/// the first of `b` — two cells, which is a comfortable grab target.
pub(super) fn seam_zone(dir: Direction, a: Rect, b: Rect) -> Rect {
    match dir {
        Direction::Horizontal => Rect {
            x: a.x + a.width.saturating_sub(1),
            y: a.y,
            width: 2.min(b.x + b.width - (a.x + a.width.saturating_sub(1))),
            height: a.height,
        },
        Direction::Vertical => Rect {
            x: a.x,
            y: a.y + a.height.saturating_sub(1),
            width: a.width,
            height: 2.min(b.y + b.height - (a.y + a.height.saturating_sub(1))),
        },
    }
}
