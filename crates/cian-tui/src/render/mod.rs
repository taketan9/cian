//! 画面を描く `draw_*` の関数と、色や位置を計算する補助の関数を置く。
//! アプリの状態は変えない。例外はマウスの処理が使う位置の記録などで、描いた範囲を `App` に残す。

use ratatui::layout::{Alignment, Constraint, Direction, Layout, Margin, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Clear, Paragraph, Scrollbar,
    ScrollbarOrientation, ScrollbarState, Wrap,
};
use ratatui::Frame;
use tui_term::widget::PseudoTerminal;

use super::*;

mod pane;
mod shell;
mod status;
mod preview;
mod style;
mod chat;
mod dialogs;
mod editor;
mod lists;
mod viewer;
mod compare;
mod pickers;
pub(crate) use pane::*;
pub(crate) use shell::*;
pub(crate) use status::*;
use preview::*;
pub(crate) use style::*;
use chat::*;
use dialogs::*;
pub(crate) use editor::*;
use lists::*;
pub(crate) use viewer::*;
use compare::*;
use pickers::*;
use crate::ai::StoredChatExt;

/// 簡易の AI の画面（会話・入力欄・結果の一覧）に使う水色である。`cian.ai` に設定した AI の答えだと見分けるためである。
const AI_SIMPLE: Color = Color::Rgb(0, 190, 205);
/// crmaine との会話と、リモートのペインの枠に使う赤である。サーバーの一覧を、手元の一覧と見間違えないためである。
const CRMAINE: Color = Color::Rgb(214, 45, 70);
/// cian のシアンで、通常のモードでキーを受けているペインの枠に使う。アイコンのグラデーションの明るい側の色である。
/// 配色から取らずに固定する。枠の色が配色ごとに変わると、どちらのペインがキーを受けているかを色で見分けられない。
const CIAN: Color = Color::Rgb(22, 203, 225);

/// 簡易の AI の画面かを返す。true の場合は、配色の強調色ではなく [`AI_SIMPLE`] を使う。
fn is_ai_simple(popup: &Popup) -> bool {
    match popup {
        Popup::AiChat { skin, .. } => skin.simple,
        Popup::AiShellConfirm { .. } | Popup::CommitMessage { .. } => true,
        // AI への入力欄だけを数える。ほかの入力欄はファイルの操作である。
        Popup::TextInput { kind, .. } => matches!(
            kind,
            InputKind::AiShellCmd | InputKind::AiShellRefine { .. }
        ),
        _ => false,
    }
}

/// ダイアログの枠の色を返す。簡易の AI は水色、ほかは配色の強調色にする。
fn popup_accent(popup: &Popup) -> Color {
    // ダイアログの背景は画面の背景と色が違うため、ダイアログの背景の上で読める明るさに直す。
    let c = if is_ai_simple(popup) { AI_SIMPLE } else { theme().accent };
    text_tone(c, theme().popup_bg)
}

/// ペインだけの配色があれば切り替え、描いた後に戻すための元の配色を返す。`side` は 0 が左、1 が右である。
/// `None` はペインだけの配色が無い場合で、配色を変えていないため、呼び出し側は戻さない。
fn push_pane_theme(app: &App, side: usize) -> Option<ResolvedTheme> {
    let t = app.pane_theme[side].as_deref().and_then(theme_preset)?;
    let prev = theme();
    set_theme(t);
    Some(prev)
}

fn draw_split(f: &mut Frame, main_area: Rect, app: &mut App, ov: AnimOverride) {
    app.ensure_git();
    let main_pct = ov.ratio_for(DividerTarget::Main, app.main_pct);
    let main_split = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Percentage(main_pct), Constraint::Percentage(100 - main_pct)])
        .split(main_area);
    let panes_area = main_split[0];
    let shell_area = main_split[1];

    let panes_pct = ov.ratio_for(DividerTarget::Panes, app.panes_pct);
    let panes_split = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(panes_pct), Constraint::Percentage(100 - panes_pct)])
        .split(panes_area);

    app.layout_rects = LayoutRects {
        left: panes_split[0],
        right: panes_split[1],
        shell: shell_area,
    };

    let mut leaves = Vec::new();
    let mut tab_rects = Vec::new();
    let mut sort_rects = Vec::new();
    let mut crumb_rects = Vec::new();
    let mut nav_rects = Vec::new();
    let mut dividers = vec![
        Divider {
            zone: seam_zone(Direction::Vertical, panes_area, shell_area),
            parent: main_area,
            dir: Direction::Vertical,
            target: DividerTarget::Main,
        },
        Divider {
            zone: seam_zone(Direction::Horizontal, panes_split[0], panes_split[1]),
            parent: panes_area,
            dir: Direction::Horizontal,
            target: DividerTarget::Panes,
        },
    ];

    let visual_for_left = if app.focused == FocusedPane::Left { app.visual_anchor } else { None };
    let visual_for_right = if app.focused == FocusedPane::Right { app.visual_anchor } else { None };

    let (bg_l, bg_r) = (app.pane_bg[0], app.pane_bg[1]);
    let mut tracks: Vec<crate::ScrollTrack> = Vec::new();
    // 左右のペインの点滅の強さを、`app.left` と `app.right` を借りて描く前に求める。
    let (fl_l, fl_r) = (app.flash_level(FocusedPane::Left), app.flash_level(FocusedPane::Right));
    let restore = push_pane_theme(app, 0);
    // git の情報は [`App::take_git`] で取り出し、描いた後に戻す。借りたままでは、ペインを `&mut` で渡せないためである。
    let (git_l, git_r) = (
        app.take_git(FocusedPane::Left),
        app.take_git(FocusedPane::Right),
    );
    draw_file_pane(f, panes_split[0], &mut app.left, &mut tracks, app.focused == FocusedPane::Left, visual_for_left, app.mode, bg_l, fl_l, FocusedPane::Left, &mut tab_rects, git_l.as_ref(), app.lang, &mut sort_rects, &mut crumb_rects, &mut nav_rects);
    if let Some(prev) = restore { set_theme(prev); }
    let restore = push_pane_theme(app, 1);
    draw_file_pane(f, panes_split[1], &mut app.right, &mut tracks, app.focused == FocusedPane::Right, visual_for_right, app.mode, bg_r, fl_r, FocusedPane::Right, &mut tab_rects, git_r.as_ref(), app.lang, &mut sort_rects, &mut crumb_rects, &mut nav_rects);
    if let Some(prev) = restore { set_theme(prev); }
    app.put_git(FocusedPane::Left, git_l);
    app.put_git(FocusedPane::Right, git_r);
    // スクロールバーの位置を、マウスの処理のために記録する。
    app.scroll_tracks = std::mem::take(&mut tracks);
    // プレビューが ON でファイルのペインにフォーカスがあれば、シェルパネルの場所にカーソルのファイルを表示する。
    let log_border = recording_pulse(app.started.elapsed());
    if app.preview_on && app.focused != FocusedPane::Shell {
        draw_preview_panel(f, shell_area, app);
    } else {
        // `draw_shell` が、分割したシェルごとに PTY の大きさを合わせる。
        draw_shell(f, shell_area, &mut app.shell, app.lang, app.focused == FocusedPane::Shell, &mut dividers, &mut leaves, ov, &mut tab_rects, log_border);
    }
    app.dividers = dividers;
    app.shell_leaves = leaves;
    app.tab_rects = tab_rects;
    app.sort_rects = sort_rects;
    app.crumb_rects = crumb_rects;
    app.nav_rects = nav_rects;
}

/// 拡大のアニメーションの途中で、アクティブなペインかシェルを `rect` に重ねて描く。
/// `app.layout_rects` は変えない。クリックの判定は、動いている枠ではなく、動き終わった配置で行うためである。
fn draw_zoom_overlay(f: &mut Frame, rect: Rect, app: &mut App, ov: AnimOverride) {
    let mut sink = Vec::new();
    // 重ねて描いたペインのスクロールバーで、背景の画面が記録した位置を置き換える。
    let mut tracks: Vec<crate::ScrollTrack> = Vec::new();
    match app.focused {
        FocusedPane::Left => {
            let (bg, fl) = (app.pane_bg[0], app.flash_level(FocusedPane::Left));
            let va = app.visual_anchor;
            let restore = push_pane_theme(app, 0);
            let g = app.take_git(FocusedPane::Left);
            draw_file_pane(f, rect, &mut app.left, &mut tracks, true, va, app.mode, bg, fl, FocusedPane::Left, &mut Vec::new(), g.as_ref(), app.lang, &mut Vec::new(), &mut Vec::new(), &mut Vec::new());
            app.put_git(FocusedPane::Left, g);
            if let Some(prev) = restore { set_theme(prev); }
        }
        FocusedPane::Right => {
            let (bg, fl) = (app.pane_bg[1], app.flash_level(FocusedPane::Right));
            let va = app.visual_anchor;
            let restore = push_pane_theme(app, 1);
            let g = app.take_git(FocusedPane::Right);
            draw_file_pane(f, rect, &mut app.right, &mut tracks, true, va, app.mode, bg, fl, FocusedPane::Right, &mut Vec::new(), g.as_ref(), app.lang, &mut Vec::new(), &mut Vec::new(), &mut Vec::new());
            app.put_git(FocusedPane::Right, g);
            if let Some(prev) = restore { set_theme(prev); }
        }
        FocusedPane::Shell => {
            let log_border = recording_pulse(app.started.elapsed());
            draw_shell(f, rect, &mut app.shell, app.lang, true, &mut sink, &mut Vec::new(), ov, &mut Vec::new(), log_border);
        }
    }
}

/// 選択中のシェルのペインだけを、枠を付けて `rect` に描く。拡大の途中で、1つのペインが広がるように見せるためである。
fn draw_pane_zoom_overlay(f: &mut Frame, rect: Rect, app: &mut App) {
    if rect.width < 2 || rect.height < 2 {
        return;
    }
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(accent_on_popup());
    let inner = rect.inner(Margin { vertical: 1, horizontal: 1 });
    f.render_widget(block, rect);
    // 枠の中を消してから描く。理由は `draw_shell` と同じである。
    f.render_widget(Clear, inner);

    let tab = app.shell.active;
    let leaf = app.shell.tabs.get(tab).map(|t| t.active);
    if let Some(leaf) = leaf {
        if let Some(Node::Leaf { session, bg }) =
            app.shell.tabs.get(tab).and_then(|t| t.nodes.get(leaf)).and_then(|n| n.as_ref())
        {
            if let Ok(parser) = session.parser().lock() {
                f.render_widget(PseudoTerminal::new(parser.screen()), inner);
            }
            if let Some(c) = bg {
                tint_default_cells(f, inner, *c);
            }
        }
    }
    if let Some(base) = theme().base_bg {
        tint_shell_base(f, inner, base, theme().file.plain);
    }
}

/// 拡大表示を描く。アクティブなペインかシェルだけを、画面全体に出す。
fn draw_zoomed(f: &mut Frame, area: Rect, app: &mut App, ov: AnimOverride) {
    let mut rects = LayoutRects::default();
    // 拡大中にドラッグで動かせる境界は、シェルの中の分割だけである。ほかの境界は画面に出ていない。
    let mut dividers = Vec::new();
    let mut leaves = Vec::new();
    let mut tab_rects = Vec::new();
    let mut sort_rects = Vec::new();
    let mut crumb_rects = Vec::new();
    let mut nav_rects = Vec::new();
    let mut tracks: Vec<crate::ScrollTrack> = Vec::new();
    match app.focused {
        FocusedPane::Left => {
            rects.left = area;
            app.layout_rects = rects;
            let va = app.visual_anchor;
            let (bg, fl) = (app.pane_bg[0], app.flash_level(FocusedPane::Left));
            let restore = push_pane_theme(app, 0);
            let g = app.take_git(FocusedPane::Left);
            draw_file_pane(f, area, &mut app.left, &mut tracks, true, va, app.mode, bg, fl, FocusedPane::Left, &mut tab_rects, g.as_ref(), app.lang, &mut sort_rects, &mut crumb_rects, &mut nav_rects);
            app.put_git(FocusedPane::Left, g);
            if let Some(prev) = restore { set_theme(prev); }
        }
        FocusedPane::Right => {
            rects.right = area;
            app.layout_rects = rects;
            let va = app.visual_anchor;
            let (bg, fl) = (app.pane_bg[1], app.flash_level(FocusedPane::Right));
            let restore = push_pane_theme(app, 1);
            let g = app.take_git(FocusedPane::Right);
            draw_file_pane(f, area, &mut app.right, &mut tracks, true, va, app.mode, bg, fl, FocusedPane::Right, &mut tab_rects, g.as_ref(), app.lang, &mut sort_rects, &mut crumb_rects, &mut nav_rects);
            app.put_git(FocusedPane::Right, g);
            if let Some(prev) = restore { set_theme(prev); }
        }
        FocusedPane::Shell => {
            rects.shell = area;
            app.layout_rects = rects;
            let log_border = recording_pulse(app.started.elapsed());
            draw_shell(f, area, &mut app.shell, app.lang, true, &mut dividers, &mut leaves, ov, &mut tab_rects, log_border);
        }
    }
    app.dividers = dividers;
    app.shell_leaves = leaves;
    app.tab_rects = tab_rects;
    app.sort_rects = sort_rects;
    app.crumb_rects = crumb_rects;
    app.nav_rects = nav_rects;
}

/// 画面を1回描き、全角の字が消えた行を端末へ送り直す。
/// ratatui は変わったセルだけを送るため、全角の2桁目が前後とも空白だと送られず、字の右半分が端末に残る。
pub(crate) fn draw(f: &mut Frame, app: &mut App) {
    draw_frame(f, app);
    // ポップアップの開閉や大きさの変化があった回は、下の画面が全部入れ替わるため、全部のセルを送り直す。
    mend_wide_leftovers(f, app.full_repaint);
}

thread_local! {
    /// 前の画面で全角だった桁。添字は `y * width + x`。
    static WAS_WIDE: std::cell::RefCell<(u16, Vec<bool>)> =
        const { std::cell::RefCell::new((0, Vec::new())) };
}

/// 前の画面で全角だった桁に全角が無くなった行を送り直す。`whole` が true なら画面全体を送り直す。
fn mend_wide_leftovers(f: &mut Frame, whole: bool) {
    let buf = f.buffer_mut();
    let (area, w) = (buf.area, buf.area.width);
    let mut now = vec![false; (area.width as usize) * (area.height as usize)];
    for y in 0..area.height {
        for x in 0..area.width {
            let at = (area.x + x, area.y + y);
            now[(y as usize) * (w as usize) + x as usize] =
                crate::util::width(buf[at].symbol()) > 1;
        }
    }
    WAS_WIDE.with(|c| {
        let mut slot = c.borrow_mut();
        let (last_w, was) = &mut *slot;
        if whole {
            for y in 0..area.height {
                for x in 0..area.width {
                    buf[(area.x + x, area.y + y)]
                        .set_diff_option(ratatui::buffer::CellDiffOption::AlwaysUpdate);
                }
            }
        } else if *last_w == w && was.len() == now.len() {
            // 消えた全角のある行を、行ごと送り直す。画面の幅が変わった回は、前の桁の記録と位置が合わないため送り直さない。
            // 右隣の1桁だけを送り直すと、次の画面で全角の2桁目に空白が書かれ、字が割れる。
            for y in 0..area.height {
                let row = (y as usize) * (w as usize);
                let lost = (0..area.width as usize).any(|x| was[row + x] && !now[row + x]);
                if lost {
                    for x in 0..area.width {
                        buf[(area.x + x, area.y + y)]
                            .set_diff_option(ratatui::buffer::CellDiffOption::AlwaysUpdate);
                    }
                }
            }
        }
        *last_w = w;
        *was = now;
    });
}

fn draw_frame(f: &mut Frame, app: &mut App) {
    let area = f.area();
    // ポップアップが覆う範囲は、毎フレーム描きながら求め直す。[`clear_popup`] を参照。
    POPUP_INK.with(|c| c.set(None));
    // 描画中のフレームで使うエディタの操作の種類である。[`notepad_keys`] を参照。
    NOTEPAD_KEYS.with(|c| c.set(app.notepad_keys()));
    // ポップアップが開閉・変化・スクロールした場合は、全体を塗り直す。[`App::popup_shape`] を参照。
    let shape = (std::mem::discriminant(&app.popup), popup_scroll(&app.popup));
    if app.popup_shape != Some(shape) {
        app.popup_shape = Some(shape);
        app.full_repaint = true;
    }
    // 明るい配色では画面全体を塗り、隙間や下端の行の背景を端末の色にしない。
    if let Some(bg) = theme().base_bg {
        f.render_widget(Block::default().style(Style::default().bg(bg)), area);
    }
    let bottom = bottom_rows(app, area);
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(bottom.lines)])
        .split(area);
    draw_main_area(f, vertical[0], app);
    // シェルの文字の選択は、描いた後に色を反転して示す。
    if let Some(sel) = app.shell_sel {
        highlight_shell_selection(f, &sel);
    }
    draw_bottom_rows(f, vertical[1], app, &bottom);
    if app.op_job.is_some() && !app.op_bar_hidden {
        draw_op_progress(f, area, app);
    }
    if let Some(job) = &app.diff_job {
        draw_progress_bar(f, area, job.label, &job.latest, job.started, app.lang);
    }
    // 自分で枠を描くポップアップは、共通の枠を描く前に描いて終える。
    if draws_its_own_frame(f, area, app) {
        return;
    }
    if !draw_frame_popup(f, area, app) {
        return;
    }
    if !matches!(app.popup, Popup::Viewer { .. }) {
        app.viewer_tab_rects.clear();
    }
    if app.viewer_split.is_none() {
        app.viewer_half_rects = [Rect::new(0, 0, 0, 0); 2];
    }
    // AI の確認を待つ間は、起動中の表示を出す。入力は妨げず、ポップアップが開くと消える。
    if matches!(app.popup, Popup::None) && app.is_starting_up() {
        draw_startup_splash(f, area, app.startup_at.elapsed().as_millis(), app.lang);
    }
}

/// 画面の下端に積む行の数と、入力の行・キーの説明の行を出すかどうかである。
struct BottomRows {
    lines: u16,
    prompt_line: bool,
    hint_line: bool,
    docked_prompt: Option<String>,
}

/// 下端の行の構成を決める。行の数が変わった場合は、全体を塗り直す。
fn bottom_rows(app: &mut App, area: Rect) -> BottomRows {
    // パネルとして置いたエディタは、cian の入力の行に入力する。
    let docked_prompt = app
        .viewer_dock
        .filter(|p| *p == app.focused)
        .and_then(|_| editor_prompt(&app.popup, app.lang));
    let prompt_line =
        matches!(app.mode, Mode::Command | Mode::Filter) || docked_prompt.is_some();
    // 低いウィンドウでは、一覧ではなくキーの説明の行を省く。
    let hint_line = app.show_key_hints && area.height >= 12;
    let lines = 1 + u16::from(prompt_line) + u16::from(hint_line);
    // 下端の行の数が変わると上の枠が1行ずれ、古い字が残る端末があるため、全体を塗り直す。
    if app.bottom_lines != Some(lines) {
        app.bottom_lines = Some(lines);
        app.full_repaint = true;
    }
    BottomRows { lines, prompt_line, hint_line, docked_prompt }
}

/// ペインとシェルパネルを描く。拡大のアニメーションの途中は、通常の配置の上に拡大中の領域を描く。
fn draw_main_area(f: &mut Frame, main_area: Rect, app: &mut App) {
    let ov = app.anim_override();
    if let Some(Anim { kind: AnimKind::Zoom { from, to }, .. }) = app.anim {
        let t = app.anim.map(|a| a.progress()).unwrap_or(1.0);
        draw_split(f, main_area, app, ov);
        let rect = lerp_rect(from, to, t);
        f.render_widget(Clear, rect);
        draw_zoom_overlay(f, rect, app, ov);
    } else if let Some(Anim { kind: AnimKind::PaneZoom { from, to }, .. }) = app.anim {
        let t = app.anim.map(|a| a.progress()).unwrap_or(1.0);
        draw_split(f, main_area, app, ov);
        let rect = lerp_rect(from, to, t);
        f.render_widget(Clear, rect);
        draw_pane_zoom_overlay(f, rect, app);
    } else if app.zoomed {
        draw_zoomed(f, main_area, app, ov);
    } else {
        draw_split(f, main_area, app, ov);
    }
}

/// 下端に、入力の行・キーの説明・状態行を積む。
/// 低いウィンドウでは配置が求めた行数より少ない行を返すため、残りがある行だけを使う。
fn draw_bottom_rows(f: &mut Frame, bottom_area: Rect, app: &mut App, b: &BottomRows) {
    let end = bottom_area.y.saturating_add(bottom_area.height);
    let mut row = bottom_area.y;
    let claim = |row: &mut u16| -> Option<Rect> {
        if *row >= end {
            return None;
        }
        let r = Rect::new(bottom_area.x, *row, bottom_area.width, 1);
        *row += 1;
        Some(r)
    };
    if b.prompt_line {
        if let Some(cmd_area) = claim(&mut row) {
            if let Some(text) = &b.docked_prompt {
                f.render_widget(
                    Paragraph::new(truncate(text, cmd_area.width as usize)).style(prompt_style()),
                    cmd_area,
                );
            } else if app.mode == Mode::Filter {
                let matched = app.active_pane().map(|p| p.entries.len()).unwrap_or(0);
                let total = app.active_pane().map(|p| p.all_entries.len()).unwrap_or(0);
                draw_prompt_line(
                    f,
                    cmd_area,
                    &trf!(app.lang, "filter /{}_", "フィルタ /{}_", app.filter_buffer),
                    &trf!(app.lang, "{}/{} match  Enter=keep  Esc=clear", "{}/{} 件一致  Enter=維持  Esc=解除", matched, total),
                );
            } else {
                draw_command_line(f, cmd_area, &app.command_buffer, app.command_cursor);
            }
        }
    }
    if b.hint_line {
        if let Some(r) = claim(&mut row) {
            draw_key_hints(f, r, app);
        }
    }
    if let Some(r) = claim(&mut row) {
        draw_status(f, r, app);
    }
}

/// ポップアップを描き、マウスが測る位置を記録する。分割したビューアを描いた場合は false を返す。
fn draw_frame_popup(f: &mut Frame, area: Rect, app: &mut App) -> bool {
    // パネルとして置いたビューアは、置いたペインの中に描く。パネルから開いたメニューの後ろでも同じである。
    let viewer_area = match app.viewer_dock {
        Some(p) if matches!(app.popup, Popup::Viewer { .. }) || app.viewer_return.is_some() => {
            app.layout_rects.for_pane(p)
        }
        _ => area,
    };
    if matches!(app.popup, Popup::None) {
        app.popup_zones.clear();
        return true;
    }
    if let Popup::ContextMenu { items, at, .. } = &app.popup {
        app.menu_rect = context_menu_rect(items, *at, area, app.menu_lang);
    }
    measure_viewer(app, viewer_area);
    app.popup_zones.clear();
    let names = viewer_tab_names(app);
    // ビューアから開いたメニューや会話は、ビューアの上に重ねて描く。
    draw_viewer_behind(f, app, viewer_area);
    if matches!(app.popup, Popup::Viewer { .. }) && app.viewer_split.is_some() {
        draw_split_viewer(f, app, viewer_area, &names);
        return false;
    }
    let find_state = app
        .find_job
        .as_ref()
        .map(|j| (j.query.as_str(), j.root_label.as_str(), j.done, j.mode));
    let dests = app.dest_choices();
    let mut tab_rects: Vec<(Rect, usize)> = Vec::new();
    let mut close_rect = Rect::new(0, 0, 0, 0);
    let mut vtracks: Vec<crate::ScrollTrack> = Vec::new();
    draw_popup(
        f,
        viewer_area,
        &mut app.popup,
        &app.config.ssh_hosts,
        &app.config.snippets,
        find_state,
        &dests,
        &mut app.popup_zones,
        app.lang,
        app.menu_lang,
        app.show_ws,
        app.show_ruler,
        app.viewer_tab_idx,
        &names,
        &mut tab_rects,
        &mut close_rect,
        app.viewer_dock.is_some(),
        app.viewer_dock.map(|d| d == app.focused).unwrap_or(true),
        &mut vtracks,
    );
    app.scroll_tracks.append(&mut vtracks);
    app.viewer_tab_rects = tab_rects;
    app.viewer_close_rect = close_rect;
    true
}

/// ビューアの本文・枠・アウトラインの位置と行番号の欄の幅を記録する。マウスの位置を行と字へ直すためである。
fn measure_viewer(app: &mut App, viewer_area: Rect) {
    let Popup::Viewer { view, preview, blame, editing, shape, .. } = &app.popup else { return };
    let inner_w = centered_rect(
        viewer_area.width.saturating_sub(4),
        viewer_area.height.saturating_sub(2),
        viewer_area,
    )
    .inner(Margin { vertical: 1, horizontal: 2 })
    .width;
    let ow = shape.as_deref().map_or(0, |s| outline_width(inner_w, s.shown, s.items.len()));
    // ルーラーは本文の1行目を使う。数えないと、クリックが1行上に当たるためである。
    let rr = u16::from(
        app.show_ruler && !*preview && view.kind == cian_core::viewer::ViewKind::Text,
    );
    let docked = app.viewer_dock.is_some();
    app.viewer_frame = viewer_frame_rect_docked(viewer_area, docked);
    app.viewer_rect = viewer_body_rect_docked(viewer_area, ow, rr, docked);
    app.outline_rect = Rect::new(
        app.viewer_rect.x.saturating_sub(ow),
        app.viewer_rect.y,
        ow.saturating_sub(1),
        app.viewer_rect.height,
    );
    app.viewer_gutter = if !blame.is_empty() && !*preview && !*editing {
        BLAME_W as u16
    } else if !*preview && view.kind == cian_core::viewer::ViewKind::Text {
        let fold_col = u16::from(shape.as_deref().is_some_and(|s| !s.items.is_empty()));
        (format!("{}", view.lines.len()).len().max(3) + 1) as u16 + fold_col
    } else {
        0
    };
}

/// 開いているファイルの名前を順に返す。表示中のファイルは、一覧の元の位置に戻して並べる。
fn viewer_tab_names(app: &App) -> Vec<String> {
    let mut v: Vec<String> = app
        .viewer_tabs
        .iter()
        .map(|p| match p {
            Popup::Viewer { title, .. } => title.clone(),
            _ => String::new(),
        })
        .collect();
    if let Popup::Viewer { title, .. } = &app.popup {
        let at = app.viewer_tab_idx.min(v.len());
        v.insert(at, title.clone());
    }
    v
}

/// ビューアから開いたポップアップの後ろに、元のビューアを描く。
fn draw_viewer_behind(f: &mut Frame, app: &mut App, viewer_area: Rect) {
    let Some(mut behind) = app.viewer_return.take() else { return };
    let (lang, marks, docked) = (app.lang, (app.show_ws, app.show_ruler), app.viewer_dock.is_some());
    if let Some(mut other) = app.viewer_split.take() {
        let (first, second) = split_viewer_areas(viewer_area, app.viewer_split_lr);
        let (mine, theirs) = if app.viewer_split_focus { (second, first) } else { (first, second) };
        draw_viewer(f, theirs, &mut other, lang, marks, (0, &[], &[]), docked, true, &mut Vec::new());
        draw_viewer(f, mine, &mut behind, lang, marks, (0, &[], &[]), docked, true, &mut Vec::new());
        app.viewer_split = Some(other);
    } else {
        draw_viewer(f, viewer_area, &mut behind, lang, marks, (0, &[], &[]), docked, true, &mut Vec::new());
    }
    app.viewer_return = Some(behind);
}

/// 分割したビューアを描く。フォーカスの無い側を先に描いて暗くし、比較中は差分の印を付ける。
fn draw_split_viewer(f: &mut Frame, app: &mut App, viewer_area: Rect, names: &[String]) {
    let mut other = app.viewer_split.take().expect("just checked");
    // 左右の位置はファイルごとに決まっている。移るのはフォーカスで、ファイルは入れ替えない。
    let (first, second) = split_viewer_areas(viewer_area, app.viewer_split_lr);
    let (mine, theirs) = if app.viewer_split_focus { (second, first) } else { (first, second) };
    app.viewer_half_rects = [mine, theirs];
    // どちらかを編集した場合は、比較の印を求め直す。
    if app.viewer_diff.is_some() {
        let key = |p: &Popup| match p {
            Popup::Viewer { view, .. } => crate::content_key(&view.lines),
            _ => 0,
        };
        let now = (key(&app.popup), key(&other));
        if app.viewer_diff.as_deref().is_some_and(|d| d.fp != now) {
            app.viewer_split = Some(other);
            app.recompute_viewer_diff();
            other = app.viewer_split.take().expect("put back just above");
        }
    }
    let (lang, marks) = (app.lang, (app.show_ws, app.show_ruler));
    let (dm, dt) = match app.viewer_diff.as_deref() {
        Some(d) => (d.mine.as_slice(), d.theirs.as_slice()),
        None => (&[][..], &[][..]),
    };
    draw_viewer(f, theirs, &mut other, lang, marks, (0, &[], dt), false, true, &mut Vec::new());
    f.render_widget(
        Block::default().style(Style::default().fg(Color::Rgb(90, 90, 105))),
        theirs,
    );
    (app.viewer_tab_rects, app.viewer_close_rect) = draw_viewer(
        f,
        mine,
        &mut app.popup,
        lang,
        marks,
        (app.viewer_tab_idx, names, dm),
        false,
        true,
        &mut app.scroll_tracks,
    );
    app.viewer_split = Some(other);
    app.popup_zones.clear();
    // マウスの位置は、フォーカスのある側のビューアで測る。
    let (ow, rr) = if let Popup::Viewer { shape, preview, view, .. } = &app.popup {
        let inner_w = viewer_frame_rect(mine).inner(Margin { vertical: 1, horizontal: 2 }).width;
        (
            shape.as_deref().map_or(0, |s| outline_width(inner_w, s.shown, s.items.len())),
            u16::from(app.show_ruler && !*preview && view.kind == cian_core::viewer::ViewKind::Text),
        )
    } else {
        (0, 0)
    };
    app.viewer_frame = viewer_frame_rect(mine);
    app.viewer_rect = viewer_body_rect(mine, ow, rr);
    app.outline_rect = Rect::new(
        app.viewer_rect.x.saturating_sub(ow),
        app.viewer_rect.y,
        ow.saturating_sub(1),
        app.viewer_rect.height,
    );
}

thread_local! {
    /// 表示中のポップアップが覆う範囲である。マウスの処理が、ポップアップの外のクリックを見分けるために読む。
    /// ポップアップは描く前に下のセルを消すため、消した範囲を合わせて記録する。
    static POPUP_INK: std::cell::Cell<Option<Rect>> = const { std::cell::Cell::new(None) };

    /// 描いている画面で、エディタがメモ帳の操作かを表す。
    /// ビューアを描く関数は `App` を受け取らないため、引数で渡さずに共有する。
    static NOTEPAD_KEYS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 描いている画面で、エディタがメモ帳の操作かを返す。値は [`NOTEPAD_KEYS`] にある。
fn notepad_keys() -> bool {
    NOTEPAD_KEYS.with(|c| c.get())
}

/// ポップアップが描く範囲のセルを消し、ポップアップの範囲として記録する。
fn clear_popup(f: &mut Frame, rect: Rect) {
    f.render_widget(Clear, rect);
    POPUP_INK.with(|c| {
        c.set(Some(match c.get() {
            // 枠と中の欄を分けて描くポップアップは、両方を合わせて1つの範囲とする。
            Some(had) => had.union(rect),
            None => rect,
        }))
    });
}

/// 表示中のポップアップが覆う範囲を返す。ポップアップが無ければ `None` である。
pub(crate) fn popup_ink() -> Option<Rect> {
    POPUP_INK.with(|c| c.get())
}

/// 画面全体を使うポップアップを描き、描いたかを返す。
/// クリックした位置から行や項目を求めるために、描いた位置を `App` に記録する。そのため [`draw_popup`] とは分けている。
fn draws_its_own_frame(f: &mut Frame, area: Rect, app: &mut App) -> bool {
    match app.popup {
        Popup::AiChat { .. } => draw_ai_chat(f, area, app),
        Popup::AiHistory { .. } => draw_ai_history(f, area, app),
        Popup::Toggles { .. } => draw_toggles(f, area, app),
        Popup::OpQueue { .. } => draw_op_queue(f, area, app),
        // 画像は枠の大きさに合わせて復号し、大きさごとにキャッシュする。
        Popup::ImageView { .. } => draw_image(f, area, app),
        _ => {
            // 画像の表示を閉じたら、表示用の状態を破棄する。セルを書き換えても画像が残る端末では、画面を1度消す。
            if app.img_proto.take().is_some() && app.needs_clear_after_image() {
                app.full_clear = true;
            }
            match app.popup {
                Popup::CommitMessage { .. } => draw_commit_message(f, area, app),
                Popup::DupeReview { .. } => draw_dupe_review(f, area, app),
                Popup::RenameReview { .. } => draw_rename_review(f, area, app),
                _ => return false,
            }
        }
    }
    true
}

/// 手前のポップアップのスクロール位置を返す。スクロールしないものは 0 である。
/// 画面全体を送り直すかの判定に使う。スクロールでも、開閉と同じく前の画面の字が残るためである。
fn popup_scroll(popup: &Popup) -> usize {
    match popup {
        Popup::Manual { scroll, .. }
        | Popup::Report { scroll, .. }
        | Popup::Diff { scroll, .. }
        | Popup::DiskUsage { scroll, .. }
        | Popup::GitLog { scroll, .. }
        | Popup::FindResults { scroll, .. }
        | Popup::DirCompare { scroll, .. }
        | Popup::Archive { scroll, .. }
        | Popup::DupeReview { scroll, .. }
        | Popup::RenameReview { scroll, .. }
        | Popup::RemoteBrowser { scroll, .. }
        | Popup::AiChat { scroll, .. } => *scroll,
        _ => 0,
    }
}

/// 経過時間から、待ち時間の印の字を返す。120ミリ秒ごとに次の字へ進む。
/// 点字の印は日本語の Nerd Font に字が無く、回って見えないため、4分の1ずつ塗った丸を使う。
pub(crate) fn spinner_frame(elapsed_ms: u128) -> &'static str {
    const SPIN: [&str; 4] = ["◐", "◓", "◑", "◒"];
    SPIN[((elapsed_ms / 120) % SPIN.len() as u128) as usize]
}

fn draw_startup_splash(f: &mut Frame, area: Rect, elapsed_ms: u128, lang: Lang) {
    let frame = spinner_frame(elapsed_ms);
    let w = 34u16.min(area.width);
    let h = 5u16.min(area.height);
    let rect = centered_rect(w, h, area);
    f.render_widget(Clear, rect);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(accent_on_popup())
        .style(Style::default().bg(theme().popup_bg).fg(readable_on(theme().popup_bg)));
    let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
    f.render_widget(block, rect);
    let lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{}  ", frame),
                accent_on_popup(),
            ),
            Span::styled(
                "cian",
                accent_on_popup(),
            ),
            Span::styled(tr(lang, "  starting up…", "  起動中…"), Style::default().fg(readable_on(theme().popup_bg))),
        ]),
        Line::from(Span::styled(
            tr(lang, "  checking AI helper (crmaine)…", "  AI（crmaine）を確認中…"),
            Style::default().fg(muted_on(theme().popup_bg)).add_modifier(Modifier::ITALIC),
        )),
    ];
    f.render_widget(Paragraph::new(lines).alignment(Alignment::Center), inner);
}

/// ビューアの枠の範囲を返す。枠の上端の行に、題名とタブの矢印を出す。
pub(crate) fn viewer_frame_rect(area: Rect) -> Rect {
    centered_rect(area.width.saturating_sub(4), area.height.saturating_sub(2), area)
}

/// ビューアの枠の範囲を返す。ペインの中に開いた場合は、ペインの範囲をそのまま使う。
/// ペインの枠の内側に、もう1つ枠を描かないためである。
pub(crate) fn viewer_frame_rect_docked(area: Rect, docked: bool) -> Rect {
    if docked {
        area
    } else {
        viewer_frame_rect(area)
    }
}

fn viewer_body_rect(area: Rect, outline_w: u16, ruler_rows: u16) -> Rect {
    viewer_body_rect_docked(area, outline_w, ruler_rows, false)
}

fn viewer_body_rect_docked(area: Rect, outline_w: u16, ruler_rows: u16, docked: bool) -> Rect {
    let rect = viewer_frame_rect_docked(area, docked);
    let inner = rect.inner(Margin { vertical: 1, horizontal: 2 });
    let body_h = inner.height.saturating_sub(1 + ruler_rows);
    Rect::new(inner.x + outline_w, inner.y + ruler_rows, inner.width - outline_w, body_h)
}

/// アウトラインの列の幅を返す。表示しない場合は 0 である。
/// 描く処理とマウスの処理で同じ値を使う。計算を分けると、クリックした項目と選ばれる項目がずれる。
pub(crate) fn outline_width(inner_w: u16, show: bool, items: usize) -> u16 {
    // 内側の幅が90桁未満なら出さない。ペインの中で開いたときに、本文の幅が3分の1減るためである。
    if show && items > 0 && inner_w >= 90 { 28u16.min(inner_w / 3) } else { 0 }
}

/// 表示の行が、ファイルの何行目かを返す。ソースの表示では同じ番号である。
/// Markdown のプレビューでは番号が違うため、アウトラインの行と比べる前に直す。
pub(crate) fn src_line(md_map: &[usize], line: usize) -> usize {
    md_map.get(line).copied().unwrap_or(line)
}

/// ファイルの `src` 行目を表示している行を返す。
/// Markdown の見出しの前には間隔のための空行が入るため、同じ行から作られた中で、字のある最初の行を返す。
pub(crate) fn disp_line(md_map: &[usize], lines: &[String], src: usize) -> usize {
    if md_map.is_empty() {
        return src;
    }
    let first = md_map.iter().position(|s| *s >= src).unwrap_or(md_map.len().saturating_sub(1));
    let mut i = first;
    while i + 1 < md_map.len()
        && md_map[i + 1] == md_map[first]
        && lines.get(i).is_some_and(|l| l.trim().is_empty())
    {
        i += 1;
    }
    i
}

/// アウトラインで最初に表示する項目を返す。カーソルの位置の項目が、`h` 行の中に入るようにする。
pub(crate) fn outline_top(items: &[cian_core::outline::Item], line: usize, h: usize) -> usize {
    match items.iter().rposition(|i| i.line <= line) {
        Some(i) if h > 0 && i >= h => i + 1 - h,
        _ => 0,
    }
}

/// 並べ替えの項目の、画面に出す名前を返す。
/// [`cian_core::SortKey::label`] はウィンドウ版との通信に使う英語の名前のため、画面には出さない。
pub(crate) fn sort_label(key: cian_core::SortKey, lang: Lang) -> &'static str {
    use cian_core::SortKey;
    match key {
        SortKey::Name => tr(lang, "Name", "名前"),
        SortKey::Size => tr(lang, "Size", "サイズ"),
        SortKey::Modified => tr(lang, "Date", "日時"),
        SortKey::Extension => tr(lang, "Extension", "拡張子"),
    }
}

/// メニューの項目を、名前と説明に分ける。説明は、2つの空白の後に続く末尾の `(…)` である。
/// 説明が無い場合は、2つ目に空の文字列を返す。
pub(crate) fn menu_label_parts(label: &str) -> (&str, &str) {
    if label.ends_with(')') {
        if let Some(pos) = label.rfind("  (") {
            return (label[..pos].trim_end(), &label[pos + 2..]);
        }
    }
    (label, "")
}

/// メニューの名前と説明の、それぞれ最も広い幅を返す。名前を左、説明を右にそろえるためである。
fn menu_dims(items: &[MenuItem], lang: Lang) -> (usize, usize) {
    let mut name_w = 0;
    let mut hint_w = 0;
    for i in items {
        let (n, h) = menu_label_parts(i.label(lang));
        name_w = name_w.max(width(n));
        hint_w = hint_w.max(width(h));
    }
    (name_w.max(6), hint_w)
}

/// 入力欄を描く行を返す。カーソルは字の色を反転して示すため、動かしても字の位置がずれない。パスワードは伏せ字にする。
/// AI への入力では Shift+Enter で改行できるため、1行ずつに分け、先頭の行だけに `>` を付ける。
fn caret_lines(buffer: &str, cursor: usize, secret: bool, selected: bool) -> Vec<Line<'static>> {
    let shown: String = if secret { "•".repeat(buffer.chars().count()) } else { buffer.to_string() };
    let lead = |i: usize| Span::raw(if i == 0 { ">" } else { " " });
    // 全選択では値の全部を反転する。次に入力した字で全部が置き換わることを、画面で示すためである。
    if selected && !shown.is_empty() {
        let hl = Style::default().fg(readable_on(theme().accent)).bg(theme().accent);
        return shown
            .split('\n')
            .enumerate()
            .map(|(i, seg)| Line::from(vec![lead(i), Span::styled(seg.to_string(), hl)]))
            .collect();
    }
    let cur = cursor.min(shown.chars().count());
    let mut out = Vec::new();
    // 出力した行までの字数を、改行も含めて数える。全体の中でのカーソルの位置から、行と行内の位置を求めるためである。
    let mut seen = 0usize;
    let mut placed = false;
    for (i, seg) in shown.split('\n').enumerate() {
        let chars: Vec<char> = seg.chars().collect();
        // カーソルは、収まる最初の行に描く。`<` で比べると、行末のカーソルがどの行にも描かれず消える。
        if !placed && cur <= seen + chars.len() {
            placed = true;
            let at_i = cur - seen;
            let before: String = chars[..at_i].iter().collect();
            let at: String =
                chars.get(at_i).map(|c| c.to_string()).unwrap_or_else(|| " ".to_string());
            let after: String =
                chars.get(at_i + 1..).map(|s| s.iter().collect()).unwrap_or_default();
            out.push(Line::from(vec![
                lead(i),
                Span::raw(before),
                Span::styled(
                    at,
                    Style::default().fg(readable_on(theme().accent)).bg(theme().accent),
                ),
                Span::raw(after),
            ]));
        } else {
            out.push(Line::from(vec![lead(i), Span::raw(seg.to_string())]));
        }
        seen += chars.len() + 1;
    }
    out
}

fn context_menu_rect(items: &[MenuItem], at: (u16, u16), area: Rect, lang: Lang) -> Rect {
    // 左の印2桁・名前・説明の前の間隔2桁（説明がある場合）・説明・右の余白2桁・枠2桁を合わせた幅である。
    let (name_w, hint_w) = menu_dims(items, lang);
    let hint_col = if hint_w > 0 { hint_w + 2 } else { 0 };
    let w = (2 + name_w + hint_col + 2 + 2) as u16;
    let h = items.len() as u16 + 2;
    let x = at.0.min(area.width.saturating_sub(w));
    let y = at.1.min(area.height.saturating_sub(h));
    Rect::new(x, y, w.min(area.width), h.min(area.height))
}

/// 一覧にはあるが、まだダウンロードしていないクラウドのファイルに付ける印である。
fn cloud_mark() -> &'static str {
    "☁ "
}

#[cfg(test)]
mod md_tests {
    use super::*;

    /// 書式の付いた字を、書式の無い1つの文字列に戻す。
    fn plain(spans: &[Span]) -> String {
        spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn inline_splits_bold_and_code_but_keeps_text() {
        let base = Style::default();
        let spans = md_inline("run `ls -l` then **stop**", base, Color::Rgb(1, 2, 3));
        assert_eq!(plain(&spans), "run ls -l then stop");
        // コードの部分にはコードの色が付き、太字の部分には太字の書式が付く。
        assert!(spans.iter().any(|s| s.style.fg == Some(Color::Rgb(1, 2, 3)) && s.content == "ls -l"));
        assert!(spans.iter().any(|s| s.style.add_modifier.contains(Modifier::BOLD) && s.content == "stop"));
    }

    #[test]
    fn unterminated_markers_stay_literal() {
        let spans = md_inline("a `b and **c", Style::default(), Color::Rgb(0, 0, 0));
        assert_eq!(plain(&spans), "a `b and **c");
    }

    #[test]
    fn body_line_handles_headings_bullets_and_code_fences() {
        let g = Color::Rgb(9, 9, 9);
        let b = Color::Rgb(8, 8, 8);
        let mut in_code = false;

        let head = md_body_line("## Title", 40, g, b, &mut in_code);
        assert_eq!(head.len(), 1);
        assert_eq!(head[0].0, "Title"); // hashes stripped

        let bullet = md_body_line("- item", 40, g, b, &mut in_code);
        assert!(bullet[0].0.starts_with("• "));

        // ``` の行でコードの表示に切り替わり、中の行は書式を解釈せずに出る。
        let _fence = md_body_line("```", 40, g, b, &mut in_code);
        assert!(in_code, "opening fence enters code mode");
        let code = md_body_line("x = **not bold** here", 40, g, b, &mut in_code);
        assert_eq!(code[0].0, "x = **not bold** here");
        let _close = md_body_line("```", 40, g, b, &mut in_code);
        assert!(!in_code, "closing fence leaves code mode");
    }
}
