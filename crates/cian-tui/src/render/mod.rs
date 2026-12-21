//! The rendering layer: every `draw_*` function plus the colour/geometry
//! helpers they use. Split out of lib.rs. These take `&App` / `&mut App` and
//! never mutate domain state beyond stashing layout rects for the mouse code.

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

/// The local model's colour. Every "AI - simple" window — the chat, the prompts
/// it asks first, and the review lists its answers become — wears this cyan, so
/// a glance says the answer came from the model configured in `cian.ai`.
const AI_SIMPLE: Color = Color::Rgb(0, 190, 205);
/// The carmine a remote pane wears, so a listing on a server never looks like
/// a listing on this disk.
const CRMAINE: Color = Color::Rgb(214, 45, 70);
/// cian's own cyan, and it never moves.
///
/// The bright stop of the icon's gradient (`packaging/icon.py` G1) — the two
/// colours he said he liked the look of. The frame round the pane holding the
/// keys wears this in the ordinary mode, in every one of the eighteen
/// palettes.
///
/// 枠の色は、どのテーマでも同じにする。要求は「シアンっぽい色に
/// なっていたはずだ」。It was `theme().accent`, so the frame was a different
/// colour in each palette — and the one thing the frame says (**this side has
/// the keys**) is the same sentence in all of them. The four mode colours
/// beside it in `focus_badge_color` were already fixed for that exact reason;
/// this was the odd one out.
const CIAN: Color = Color::Rgb(22, 203, 225);

/// True when this popup belongs to the AI - simple family, and so wears
/// [`AI_SIMPLE`] rather than the theme accent.
fn is_ai_simple(popup: &Popup) -> bool {
    match popup {
        Popup::AiChat { skin, .. } => skin.simple,
        Popup::AiShellConfirm { .. } | Popup::CommitMessage { .. } => true,
        // The AI prompts; every other text input is a plain file operation.
        Popup::TextInput { kind, .. } => matches!(
            kind,
            InputKind::AiShellCmd | InputKind::AiShellRefine { .. }
        ),
        _ => false,
    }
}

/// The frame colour for a popup: cyan for the AI - simple family, the theme's
/// own accent for everything else.
fn popup_accent(popup: &Popup) -> Color {
    // Fitted to the dialog it frames: the accent is chosen to *be* an accent
    // on the theme's page, and a dialog is a different surface — one that is
    // light on a light theme, since dialogs follow the theme now.
    let c = if is_ai_simple(popup) { AI_SIMPLE } else { theme().accent };
    text_tone(c, theme().popup_bg)
}

/// Normal three-surface layout: left/right file panes on top, shell below.
/// Apply a file pane's theme override (if any) to the active-theme global
/// before it draws, returning the palette to restore once it has. Per-pane
/// themes (#8) let the two columns wear different palettes; the swap is scoped
/// to that single `draw_file_pane` call so the shell and bars keep the app
/// theme. `side` is 0 = left, 1 = right.
/// Returns `Some(previous theme)` only when this pane actually has an override
/// and the global was swapped — the caller restores it afterward. `None` means
/// the pane follows the app theme and the global was left untouched (so a frame
/// with no per-pane themes does no theme writes at all).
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
    // The listings' scroll, settled once a frame from the geometry the last
    // one measured — the same arrangement the editor panel uses. Doing it
    // inside the pane renderer would mean borrowing the pane mutably while
    // its own title is still borrowed from it.
    let (fl_l, fl_r) = (app.flash_level(FocusedPane::Left), app.flash_level(FocusedPane::Right));
    let restore = push_pane_theme(app, 0);
    // Taken rather than borrowed: the panes are drawn with `&mut`, and a borrow
    // of `app.git` would keep the whole `app` borrowed alongside it. Put back a
    // few lines down — see [`App::take_git`].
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
    // With preview on and a file pane focused, the shell panel's area shows
    // the file under the cursor instead; the PTY runs on underneath, and
    // focusing the shell (Shift+J / click) gets its pixels back.
    app.scroll_tracks = std::mem::take(&mut tracks);
    // 表示切替がこの上端の枠に乗っていた。**押しても何も起きない
    // ボタンだった**。`view_request` を立てるだけで、それを読むのは winit 版
    // だけだったので、あのポップアップが出た時点で見えるだけの飾りになっていた
 // （撤去）。押せないものを画面に出さない。
    let log_border = recording_pulse(app.started.elapsed());
    if app.preview_on && app.focused != FocusedPane::Shell {
        draw_preview_panel(f, shell_area, app);
    } else {
        // draw_shell sizes each pane's PTY to its computed sub-rect.
        draw_shell(f, shell_area, &mut app.shell, app.lang, app.focused == FocusedPane::Shell, &mut dividers, &mut leaves, ov, &mut tab_rects, log_border);
    }
    app.dividers = dividers;
    app.shell_leaves = leaves;
    app.tab_rects = tab_rects;
    app.sort_rects = sort_rects;
    app.crumb_rects = crumb_rects;
    app.nav_rects = nav_rects;
}

/// The focused surface drawn at an arbitrary rect, used as the floating layer
/// of a zoom transition. Deliberately does not touch `app.layout_rects`: the
/// backdrop already set those, and hit-testing should follow the resting
/// layout rather than a rect that is still moving.
fn draw_zoom_overlay(f: &mut Frame, rect: Rect, app: &mut App, ov: AnimOverride) {
    let mut sink = Vec::new();
    // A zoomed pane draws over the resting layout; its bar is the one the
    // mouse should find, so these replace what the backdrop recorded.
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

/// Float the active shell pane's terminal at `rect`, for the pane-zoom
/// transition. Just the one pane's screen, bordered, so it reads as that pane
/// growing rather than the whole panel.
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
    // 枠の中を消してから描く。理由は `draw_shell_inner` と同じである。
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

/// Zoomed layout: only the focused surface, filling the available area.
fn draw_zoomed(f: &mut Frame, area: Rect, app: &mut App, ov: AnimOverride) {
    let mut rects = LayoutRects::default();
    // Only the shell's internal splits are draggable while zoomed; the
    // main/panes borders are not on screen.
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

/// 一枚の画面。描いたあと、**前の画面で全角だった桁を失った行**を送り直させる。
///
/// **観測**（本物の pty）: `?` でマニュアルを開いて Esc で閉じると、
/// その文字が一覧の上に残った。j も k も **F5 も**動かせず、そのセルに何か
/// 書かれるまで居座る。翌日、151 個のコマンドを一つずつ叩いたら、同じものが
/// **ポップアップ以外でも**出た。`:shell` でシェル枠へ移ると、後ろにあった
/// 日本語のファイル名の片割れが 27 個残る。状態行も、文言が短くなった回に
/// 末尾の2桁が残る。
///
/// 見つけ方は**セルの対**を数えること（`tui-drive.py` の⑥）。全角は
/// 「1つ目に字、2つ目に空」で持たれるので、崩れは「相方が潰れた」か
/// 「片割れが残った」の二通りしかない。字はぜんぶ読めるので、目でも
/// `cargo test` でも通る。**桁のある場所でしか出ない。**
///
/// **なぜ差分が送らないのか。** ratatui は前の画面と比べて、変わったセルだけを
/// 送る。全角の2桁目は `Cell::EMPTY`（記号は `" "`）で持たれていて、次の画面の
/// そこも空白なら**等しい**ので送られない。ところが端末のほうには、前の
/// 全角の右半分がまだ描かれている。だから「変わっていないから送らない」が、
/// そのまま「消えない」になる。
///
/// 直し方は、**前の画面で全角だった桁を覚えておく**こと。そこが今回は全角で
/// ないなら、**その行を丸ごと** `AlwaysUpdate`（変わっていなくても送れ）に
/// する。覚えるのは桁ごとの真偽値ひとつで、120×36 なら 4320 個になる。毎フレーム
/// 画面ぜんぶを送り直す手もあるが、**cian はサーバ越しに使う**ので、送る量は
/// 要るところにだけ払う（`j` を1回押して塗り直すのは2行）。
pub(crate) fn draw(f: &mut Frame, app: &mut App) {
    draw_frame(f, app);
    // ポップアップが開いた・閉じた・形が変わったフレームは**画面ぜんぶ**を
    // 送り直す。パネルの下は丸ごと入れ替わるので、桁ごとに繕うより確実で、
    // 繕いが「まだ端末に残っている全角」の右半分だけ空白にする形も
    // 起きない（そうすると、マニュアルの「キー一覧」が半分だけ残った）。
    mend_wide_leftovers(f, app.full_repaint);
}

thread_local! {
    /// 前の画面で全角だった桁。添字は `y * width + x`。
    static WAS_WIDE: std::cell::RefCell<(u16, Vec<bool>)> =
        const { std::cell::RefCell::new((0, Vec::new())) };
}

/// 前の画面で全角だった桁を失った**行**を、送り直させる。`whole` のときは
/// 画面ぜんぶ。ポップアップの開け閉めはパネルの下が丸ごと入れ替わるので、
/// 行ごとに繕うより確実。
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
            // 幅が変わった直後は、覚えている桁の意味が違う（上の条件）。
            // その回は繕わず、次のフレームから。
            //
            // **消えた全角のある行は、行ごと送り直す。**
            //
            // 「消えた全角の右隣だけ」を送り直させると、崩れは
            // 1 件に減ったが、**別の崩れを1つ作った。** 印を付けたセルは
            // `diff_option` ごと次のフレームの「前の画面」になるので、次に
            // そこが全角の2桁目になると、中身が等しくないと見なされ
            // **空白が右半分に書かれた**（`Backspace` で親へ上がると
            // 「長い名前のファイル」の字が割れた）。
            //
            // 行ごとなら、その順番が存在しない。ratatui は左から送り、全角は
            // 1つ送ったら2桁目を飛ばすので、片割れに空白が乗ることが無い。
            // **値段は行1本ぶん。** `j` を1回押して塗り直すのは2行で、
            // 細い回線の向こうでも払える。画面ぜんぶを毎回送る案は、
            // **cian をサーバ相手に使う**以上とれない。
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
    // What the popup covers is worked out afresh every frame, by the drawing
    // itself. See [`clear_popup`].
    POPUP_INK.with(|c| c.set(None));
    // Which editor grammar is in force, for this frame. See [`notepad_keys`].
    NOTEPAD_KEYS.with(|c| c.set(app.notepad_keys()));

    // A popup that opened, closed, changed or scrolled: repaint everything.
    // See [`App::popup_shape`].
    let shape = (std::mem::discriminant(&app.popup), popup_scroll(&app.popup));
    if app.popup_shape != Some(shape) {
        app.popup_shape = Some(shape);
        // Painted again, not wiped. What this is for is overhanging ink, and
        // painting over it is enough to remove it — blanking the screen first
        // only added the flash. See [`App::full_repaint`].
        app.full_repaint = true;
    }
    // A light theme paints the whole surface so gaps, the shell panel and the
    // bottom bars share one background rather than showing the terminal's own.
    if let Some(bg) = theme().base_bg {
        f.render_widget(Block::default().style(Style::default().bg(bg)), area);
    }
    // Command and filter modes add a prompt line above the status bar; the key
    // hints take another. A very short window drops the hints rather than the
    // listing.
    // The editor panel types on cian's own prompt line while it is docked in
    // a pane, so everything typed at cian is typed in the same place.
    let docked_prompt = app
        .viewer_dock
        .filter(|p| *p == app.focused)
        .and_then(|_| editor_prompt(&app.popup, app.lang));
    let prompt_line =
        matches!(app.mode, Mode::Command | Mode::Filter) || docked_prompt.is_some();
    let hint_line = app.show_key_hints && area.height >= 12;
    let bottom_lines = 1 + u16::from(prompt_line) + u16::from(hint_line);
    // 画面の下にある行が増え減りすると、その上の枠が1行ずれる。
    // ずれた分の古い字が残る端末があるので、そのフレームは全部を塗り直す。
    if app.bottom_lines != Some(bottom_lines) {
        app.bottom_lines = Some(bottom_lines);
        app.full_repaint = true;
    }
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(bottom_lines)])
        .split(area);
    let main_area = vertical[0];
    let bottom_area = vertical[1];

    let ov = app.anim_override();
    // A zoom transition draws the normal layout as a backdrop and floats the
    // zooming surface above it, so it visibly grows out of (or shrinks back
    // into) its own pane.
    if let Some(Anim { kind: AnimKind::Zoom { from, to }, .. }) = app.anim {
        let t = app.anim.map(|a| a.progress()).unwrap_or(1.0);
        draw_split(f, main_area, app, ov);
        let rect = lerp_rect(from, to, t);
        f.render_widget(Clear, rect);
        draw_zoom_overlay(f, rect, app, ov);
    } else if let Some(Anim { kind: AnimKind::PaneZoom { from, to }, .. }) = app.anim {
        // Backdrop keeps the shell's splits (ov.show_splits); the active pane
        // floats above them, growing out of or shrinking into its slot.
        let t = app.anim.map(|a| a.progress()).unwrap_or(1.0);
        draw_split(f, main_area, app, ov);
        let rect = lerp_rect(from, to, t);
        f.render_widget(Clear, rect);
        draw_pane_zoom_overlay(f, rect, app);
    // ここにアイコンビューと詳細ビュー（Finder ふう）の枝があった。
 // 撤去。どちらも winit 版のウィンドウが出していた見せ方で、端末版は
    // クラシックだけ（`:view` 自身が「その表示はウィンドウ版のものです」と答えていた）。
    // ウィンドウ版（Electron）の詳細一覧は JS の別実装なので、そちらは無関係である。
    } else if app.zoomed {
        draw_zoomed(f, main_area, app, ov);
    } else {
        draw_split(f, main_area, app, ov);
    }

    // Nothing is drawn over a popup. The picture layer composites on top of
    // every cell, so an icon recorded for a row underneath would sit on the
    // dialog rather than behind it — and a file listing's worth of them looks
    // like the listing is still there.

    // Reverse the cells of a shell text selection, over whatever was drawn.
    if let Some(sel) = app.shell_sel {
        highlight_shell_selection(f, &sel);
    }

    // Stack the bottom rows: [prompt] [hints] [status]. Each is claimed only if
    // the strip actually has room — a window can be short enough that Layout
    // hands back fewer rows than were asked for, and writing past the buffer
    // panics.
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

    // Note: `claim` must only be called for rows that are actually drawn, so
    // each branch guards its flag *before* claiming.
    if prompt_line {
        if let Some(cmd_area) = claim(&mut row) {
            if let Some(text) = &docked_prompt {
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
                    &format!("filter /{}_", app.filter_buffer),
                    &format!("{}/{} match  Enter=keep  Esc=clear", matched, total),
                );
            } else {
                draw_command_line(f, cmd_area, &app.command_buffer, app.command_cursor);
            }
        }
    }
    if hint_line {
        if let Some(r) = claim(&mut row) {
            draw_key_hints(f, r, app);
        }
    }
    if let Some(r) = claim(&mut row) {
        draw_status(f, r, app);
    }

    if app.op_job.is_some() && !app.op_bar_hidden {
        draw_op_progress(f, area, app);
    }
    // The directory comparison shows the same bar while it runs.
    if let Some(job) = &app.diff_job {
        draw_progress_bar(f, area, job.label, &job.latest, job.started, app.lang);
    }
    // The popups that draw themselves and are the last word on the frame — each
    // needs `&mut App`, to stash the geometry the mouse is measured against.
    //
    // They leave through one door on purpose. Each used to `return` where it
    // stood, which skipped the tidying at the foot of this function — and the
    // first thing that tidying does is take the file icons away from under the
    // popup. So in the window, where the icons are real pictures composited
    // over the cells, a listing's worth of them was drawn *on top of* the AI
    // chat. Which is exactly how it was reported.
    if draws_its_own_frame(f, area, app) {
        return;
    }
    // Where the viewer goes: over everything when it was opened with F3 or
    // Shift+Tab, or in the pane whose listing it replaced when Enter opened
    // it. Everything below — the geometry the mouse is measured against and
    // the drawing itself — is told the same rectangle.
    // `viewer_return` counts too: a menu opened from the panel leaves the
    // file stashed behind it, and it is still docked in its pane — drawing it
    // over the whole window instead looked like the panel had maximised.
    let viewer_area = match app.viewer_dock {
        Some(p) if matches!(app.popup, Popup::Viewer { .. }) || app.viewer_return.is_some() => {
            app.layout_rects.for_pane(p)
        }
        _ => area,
    };
    if !matches!(app.popup, Popup::None) {
        // Remember where the context menu landed so a click can hit its rows.
        if let Popup::ContextMenu { items, at, .. } = &app.popup {
            app.menu_rect = context_menu_rect(items, *at, area, app.menu_lang);
        }
        // And the viewer's text body, so a drag maps to a line — plus the
        // line-number gutter width, so it maps to a char column too.
        if let Popup::Viewer { view, preview, blame, editing, shape, .. } = &app.popup {
            let inner_w = centered_rect(
                viewer_area.width.saturating_sub(4),
                viewer_area.height.saturating_sub(2),
                viewer_area,
            )
            .inner(Margin { vertical: 1, horizontal: 2 })
            .width;
            let ow = shape.as_deref().map_or(0, |s| outline_width(inner_w, s.shown, s.items.len()));
            // The ruler takes the first row of the body; without counting it
            // here a click lands one line above what was pointed at.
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
        let find_state = app
            .find_job
            .as_ref()
            .map(|j| (j.query.as_str(), j.root_label.as_str(), j.done, j.mode));
        let dests = app.dest_choices();
        let lang = app.lang;
        let menu_lang = app.menu_lang;
        let show_ws = app.show_ws;
        let ruler = app.show_ruler;
        app.popup_zones.clear();
        // Every open file's name, in order, with the one on screen back in its
        // place — the strip has to name them all, and the active one is not in
        // the list while it is being read.
        let names: Vec<String> = {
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
        };
        let mut tab_rects: Vec<(Rect, usize)> = Vec::new();
        let mut close_rect = Rect::new(0, 0, 0, 0);
        let mut vtracks: Vec<crate::ScrollTrack> = Vec::new();
        // A menu — or a chat, or the theme gallery — opened *from* the viewer
        // is drawn on top of it, not instead of it. The file is what the
        // question is about; losing sight of it while answering is the wrong
        // way round.
        if let Some(behind) = app.viewer_return.take() {
            let mut behind = behind;
            if let Some(other) = app.viewer_split.take() {
                let (first, second) = split_viewer_areas(viewer_area, app.viewer_split_lr);
                let (mine, theirs) = if app.viewer_split_focus {
                    (second, first)
                } else {
                    (first, second)
                };
                let mut other = other;
                let docked = app.viewer_dock.is_some();
                draw_viewer(f, theirs, &mut other, lang, (show_ws, ruler), (0, &[], &[]), docked, true, &mut Vec::new());
                draw_viewer(f, mine, &mut behind, lang, (show_ws, ruler), (0, &[], &[]), docked, true, &mut Vec::new());
                app.viewer_split = Some(other);
            } else {
                draw_viewer(
                    f,
                    viewer_area,
                    &mut behind,
                    lang,
                    (show_ws, ruler),
                    (0, &[], &[]),
                    app.viewer_dock.is_some(),
                    true,
                    &mut Vec::new(),
                );
            }
            app.viewer_return = Some(behind);
        }
        // A split viewer is two viewers. The half not in focus is drawn first
        // and dimmed, exactly as the unfocused file pane is, so which one the
        // keyboard is pointed at is never a guess.
        // Only while a viewer is what is on screen. A menu, a confirm dialog
        // or a chat is a different popup entirely, and letting the split
        // branch draw it meant drawing nothing at all — the dialog was there,
        // invisible, quietly taking the next Enter.
        if matches!(app.popup, Popup::Viewer { .. }) && app.viewer_split.is_some() {
            let other = app.viewer_split.take().expect("just checked");
            let full = area;
            // Within the panel: a docked panel splits inside the pane it is
            // docked in, not across the window it happens to sit on.
            let (first, second) = split_viewer_areas(viewer_area, app.viewer_split_lr);
            // Which half each file occupies is fixed; crossing over moves the
            // focus, not the files. Drawing the focused one always on the left
            // made the two look as though they had traded places.
            let (mine, theirs) = if app.viewer_split_focus {
                (second, first)
            } else {
                (first, second)
            };
            // Where each half ended up, so a click in the one the keyboard is
            // not on can cross to it.
            app.viewer_half_rects = [mine, theirs];
            let mut other = other;
            // Either buffer moved on: work the marks out again, so the
            // comparison keeps telling the truth while both are edited. This
            // is the whole reason for doing it in place rather than in a
            // window that would have gone stale the moment you typed.
            if app.viewer_diff.is_some() {
                let now = {
                    let f = |p: &Popup| match p {
                        Popup::Viewer { view, .. } => crate::content_key(&view.lines),
                        _ => 0,
                    };
                    (f(&app.popup), f(&other))
                };
                if app.viewer_diff.as_deref().is_some_and(|d| d.fp != now) {
                    app.viewer_split = Some(other);
                    app.recompute_viewer_diff();
                    other = app.viewer_split.take().expect("put back just above");
                }
            }
            let (dm, dt) = match app.viewer_diff.as_deref() {
                Some(d) => (d.mine.as_slice(), d.theirs.as_slice()),
                None => (&[][..], &[][..]),
            };
            draw_viewer(f, theirs, &mut other, lang, (show_ws, ruler), (0, &[], dt), false, true, &mut Vec::new());
            f.render_widget(
                Block::default().style(Style::default().fg(Color::Rgb(90, 90, 105))),
                theirs,
            );
            (app.viewer_tab_rects, app.viewer_close_rect) = draw_viewer(
                f,
                mine,
                &mut app.popup,
                lang,
                (show_ws, ruler),
                (app.viewer_tab_idx, &names, dm),
                false,
                true,
                &mut app.scroll_tracks,
            );
            app.viewer_split = Some(other);
            app.popup_zones.clear();
            // Everything the mouse needs, for the half the keyboard is on —
            // without this the clicks were being measured against a viewer
            // that filled the whole screen, which is not where anything was.
            let ow = if let Popup::Viewer { shape, .. } = &app.popup {
                let inner_w = viewer_frame_rect(mine)
                    .inner(Margin { vertical: 1, horizontal: 2 })
                    .width;
                shape.as_deref().map_or(0, |s| outline_width(inner_w, s.shown, s.items.len()))
            } else {
                0
            };
            let rr = if let Popup::Viewer { preview, view, .. } = &app.popup {
                u16::from(
                    app.show_ruler && !*preview && view.kind == cian_core::viewer::ViewKind::Text,
                )
            } else {
                0
            };
            app.viewer_frame = viewer_frame_rect(mine);
            app.viewer_rect = viewer_body_rect(mine, ow, rr);
            app.outline_rect = Rect::new(
                app.viewer_rect.x.saturating_sub(ow),
                app.viewer_rect.y,
                ow.saturating_sub(1),
                app.viewer_rect.height,
            );
            let _ = full;
            return;
        }
        draw_popup(
            f,
            viewer_area,
            &mut app.popup,
            &app.config.ssh_hosts,
            &app.config.snippets,
            find_state,
            &dests,
            &mut app.popup_zones,
            lang,
            menu_lang,
            show_ws,
            ruler,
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
    } else {
        app.popup_zones.clear();
    }
    if !matches!(app.popup, Popup::Viewer { .. }) {
        app.viewer_tab_rects.clear();
    }
    if app.viewer_split.is_none() {
        app.viewer_half_rects = [Rect::new(0, 0, 0, 0); 2];
    }

    // A brief "starting up" splash while the AI probe runs — non-blocking (it
    // never intercepts input, and yields the moment a popup opens), just so the
    // first couple of seconds don't feel dead.
    if matches!(app.popup, Popup::None) && app.is_starting_up() {
        draw_startup_splash(f, area, app.startup_at.elapsed().as_millis());
    }
}

thread_local! {
    /// Where the popup on screen is, as of the last frame — the union of every
    /// rectangle a popup wiped before drawing itself.
    ///
    /// The mouse needs to know where "outside the popup" is, and no one owns
    /// that answer: two dozen popups each work out their own frame, and most of
    /// them are handed a `&mut Popup` rather than the whole of cian, so there is
    /// nowhere to put it on the way past. What they do all have in common is
    /// this: a popup begins by clearing the cells it is about to cover. So the
    /// clearing is what records it.
    ///
    /// Read by the mouse, which runs on the thread that draws — the loop is one
    /// thread in both front ends — between one frame and the next.
    static POPUP_INK: std::cell::Cell<Option<Rect>> = const { std::cell::Cell::new(None) };

    /// Whether the editor is answering to notepad keys, for the frame being
    /// drawn.
    ///
    /// Mirrored here rather than threaded down. The viewer is drawn four calls
    /// deep and not one of the layers in between owns an `App`, so carrying a
    /// bool through would mean widening four signatures to tell one badge what
    /// word to use. The theme and the popup's ink already reach the renderer
    /// this way, on the same thread and with the same lifetime — one frame.
    static NOTEPAD_KEYS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The editor grammar in force for the frame being drawn. See [`NOTEPAD_KEYS`].
fn notepad_keys() -> bool {
    NOTEPAD_KEYS.with(|c| c.get())
}

/// Wipe the cells a popup is about to draw over, and remember them as its own.
fn clear_popup(f: &mut Frame, rect: Rect) {
    f.render_widget(Clear, rect);
    POPUP_INK.with(|c| {
        c.set(Some(match c.get() {
            // A popup drawn in two pieces — a frame and a box inside it — is
            // one popup, and both pieces are inside it.
            Some(had) => had.union(rect),
            None => rect,
        }))
    });
}

/// The rectangle the popup on screen covers, if one is showing.
pub(crate) fn popup_ink() -> Option<Rect> {
    POPUP_INK.with(|c| c.get())
}

/// The popups that take the whole frame and end it. Returns whether one drew.
///
/// Each of these needs the application, not just its popup — they record where
/// they put things so a click can be turned back into a line, a row, a tile.
/// That is why they are not in [`draw_popup`] with the rest.
fn draws_its_own_frame(f: &mut Frame, area: Rect, app: &mut App) -> bool {
    match app.popup {
        Popup::AiChat { .. } => draw_ai_chat(f, area, app),
        Popup::AiHistory { .. } => draw_ai_history(f, area, app),
        Popup::Toggles { .. } => draw_toggles(f, area, app),
        Popup::OpQueue { .. } => draw_op_queue(f, area, app),
        // The image preview decodes to fit its box and caches by size.
        Popup::ImageView { .. } => draw_image(f, area, app),
        _ => {
            // The F3 image popup closed: drop its protocol state, and — for a
            // protocol whose pictures outlive the cells under them — wipe the
            // terminal once so it does not linger over what is now underneath.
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

/// How far the popup on top is scrolled, for the ones that scroll.
///
/// Part of the fingerprint that decides whether the surface needs wiping — a
/// manual scrolled by a line is as much of a change as a manual that just
/// opened, and leaves the same leftovers if the renderer is left to work it
/// out from the cells alone.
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

/// Where a spinner is in its turn, `elapsed_ms` into it.
///
/// Braille — ⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏ — is what everything spins with, and it is the one
/// thing this cannot use. The window draws with exactly one font and no
/// fallback (deliberately: it ships one face, `gui/vendor/fonts/cian.ttf`),
/// and not one of the Japanese Nerd Fonts it looks for has the braille block
/// in it — HackGen Console NF, checked: 28,584 characters, U+2800 not among
/// them. Ten frames that are all the same missing glyph is a spinner that does
/// not spin, which is exactly how it was reported. The quarter-filled circles
/// are in every font on this machine — HackGen Console NF and Hack Nerd Font,
/// both weights of each — at the same advance as `m`, so they sit in one cell
/// and read as one thing turning.
///
/// Four frames rather than ten, at 120ms each: half a second to the turn, which
/// is a spinner rather than a flicker.
pub(crate) fn spinner_frame(elapsed_ms: u128) -> &'static str {
    const SPIN: [&str; 4] = ["◐", "◓", "◑", "◒"];
    SPIN[((elapsed_ms / 120) % SPIN.len() as u128) as usize]
}

fn draw_startup_splash(f: &mut Frame, area: Rect, elapsed_ms: u128) {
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
            Span::styled("  starting up…", Style::default().fg(readable_on(theme().popup_bg))),
        ]),
        Line::from(Span::styled(
            "  checking AI helper (crmaine)…",
            Style::default().fg(muted_on(theme().popup_bg)).add_modifier(Modifier::ITALIC),
        )),
    ];
    f.render_widget(Paragraph::new(lines).alignment(Alignment::Center), inner);
}

/// The viewer's text body rect, mirroring its renderer's geometry so a mouse
/// click maps to the right line.
/// The viewer's frame within `area` — the bordered box, whose top row carries
/// the title and the tab arrows.
pub(crate) fn viewer_frame_rect(area: Rect) -> Rect {
    centered_rect(area.width.saturating_sub(4), area.height.saturating_sub(2), area)
}

/// The frame, given whether the viewer is docked in a pane. A floating
/// viewer stands off the edges of the window; a docked one *is* the pane, so
/// it takes the rectangle exactly rather than drawing a second frame inside
/// the pane's own.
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

/// How wide the outline column is, or 0 when it is not showing.
///
/// Shared by the renderer and the mouse handler: a click has to land on the
/// entry that was drawn there, and two copies of this arithmetic would drift.
pub(crate) fn outline_width(inner_w: u16, show: bool, items: usize) -> u16 {
    // 90 rather than 60 since a file can be docked in a pane: half a window
    // is wide enough to *fit* the column and not wide enough to afford it —
    // it was taking a third of the text away. `:outline` still asks for it,
    // and the full-window viewer is past the bar in any ordinary terminal.
    if show && items > 0 && inner_w >= 90 { 28u16.min(inner_w / 3) } else { 0 }
}

/// The source line a viewer line stands for.
///
/// In source mode they are the same number. In the Markdown preview they are
/// not, and everything that reads the *file* (the outline) has to be told
/// which of the two it is holding before it compares it with anything that
/// reads the *screen* (the cursor).
pub(crate) fn src_line(md_map: &[usize], line: usize) -> usize {
    md_map.get(line).copied().unwrap_or(line)
}

/// The viewer line showing source line `src` — the trip back.
///
/// A rendered block often opens with a blank line for spacing, and that blank
/// belongs to the same source line as the heading under it. Landing on the
/// blank is landing one line short of what was asked for, so the first line
/// with something on it wins.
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

/// The first outline entry drawn, given where the cursor is and how many rows
/// there is room for.
pub(crate) fn outline_top(items: &[cian_core::outline::Item], line: usize, h: usize) -> usize {
    match items.iter().rposition(|i| i.line <= line) {
        Some(i) if h > 0 && i >= h => i + 1 - h,
        _ => 0,
    }
}

/// The rect the context menu occupies, from its anchor and item count. Shared
/// by the renderer and the mouse handler so a click lands where the row is
/// drawn.
/// What to call a sort key on screen.
///
/// One place, because there were three and only one of them was translated:
/// the column heading said 日時, the picker said `date`, and the message after
/// sorting said `sorted by date (ascending)` in a Japanese window. The
/// [`cian_core::SortKey::label`] behind those last two is the wire name — it
/// goes over the pipe to the windowed build — and a wire name is not a label.
pub(crate) fn sort_label(key: cian_core::SortKey, lang: Lang) -> &'static str {
    use cian_core::SortKey;
    match key {
        SortKey::Name => tr(lang, "Name", "名前"),
        SortKey::Size => tr(lang, "Size", "サイズ"),
        SortKey::Modified => tr(lang, "Date", "日時"),
        SortKey::Extension => tr(lang, "Extension", "拡張子"),
    }
}

/// Split a menu label into (name, hint), where the hint is a trailing
/// `(…)`-style key/command annotation preceded by two spaces (e.g.
/// `"Rename by pattern…  (:renamepattern)"` → name and hint). No hint
/// yields an empty second element.
pub(crate) fn menu_label_parts(label: &str) -> (&str, &str) {
    if label.ends_with(')') {
        if let Some(pos) = label.rfind("  (") {
            return (label[..pos].trim_end(), &label[pos + 2..]);
        }
    }
    (label, "")
}

/// The widest name and widest hint across a menu's items — so names left-align
/// and hints right-align in a common column.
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

/// The text-input field, with the cursor shown as a highlighted character
/// (reverse video) so moving it never shifts the text around it. A password is
/// masked; a cursor at the end highlights a trailing space (a block cursor).
///
/// One row per typed line, because the AI prompts take a newline now
/// (Shift+Enter): "what do you want the command to do" is a sentence or three,
/// not a filename. Only the first row wears the `>`; the rest are indented by
/// one so the whole field reads as a block. Wrapping the *long* rows is the
/// paragraph's job, and the box is sized for it above.
fn caret_lines(buffer: &str, cursor: usize, secret: bool, selected: bool) -> Vec<Line<'static>> {
    let shown: String = if secret { "•".repeat(buffer.chars().count()) } else { buffer.to_string() };
    let lead = |i: usize| Span::raw(if i == 0 { ">" } else { " " });
    // Select-all: the whole value reversed out, so "the next key replaces this"
    // is visible rather than something you have to remember having pressed.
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
    // Chars consumed by the rows already emitted, counting the `\n` between
    // them, so the caret's index into the whole buffer can be resolved to a
    // row and an offset within it.
    let mut seen = 0usize;
    let mut placed = false;
    for (i, seg) in shown.split('\n').enumerate() {
        let chars: Vec<char> = seg.chars().collect();
        // The first row that could contain it does. `<=` rather than `<` so a
        // caret sitting at the end of a row is drawn there, on the space after
        // the last character, rather than falling between two rows and
        // vanishing.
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
    // marker(2) + name + gap(2, if any hint) + hint + right gutter(2) + borders(2).
    let (name_w, hint_w) = menu_dims(items, lang);
    let hint_col = if hint_w > 0 { hint_w + 2 } else { 0 };
    let w = (2 + name_w + hint_col + 2 + 2) as u16;
    let h = items.len() as u16 + 2;
    let x = at.0.min(area.width.saturating_sub(w));
    let y = at.1.min(area.height.saturating_sub(h));
    Rect::new(x, y, w.min(area.width), h.min(area.height))
}

/// The mark for a file that is listed but not downloaded.
///
/// A terminal lets the ink of `☁` spill into the next cell, so the cloud
/// survives being given the one cell `unicode-width` says an "ambiguous"
/// character needs. A cell renderer that rasterises into exactly that cell
/// does not — cian's own window drew the left half of a cloud, and used `↓`
/// instead. That window is gone; this is a terminal, and `☁` says it best.
fn cloud_mark() -> &'static str {
    "☁ "
}

#[cfg(test)]
mod md_tests {
    use super::*;

    /// Concatenate a styled run's text back to a plain string.
    fn plain(spans: &[Span]) -> String {
        spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn inline_splits_bold_and_code_but_keeps_text() {
        let base = Style::default();
        let spans = md_inline("run `ls -l` then **stop**", base, Color::Rgb(1, 2, 3));
        assert_eq!(plain(&spans), "run ls -l then stop");
        // The code span carries the code colour; the bold span the bold modifier.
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

        // A fence flips code mode; the line inside is verbatim.
        let _fence = md_body_line("```", 40, g, b, &mut in_code);
        assert!(in_code, "opening fence enters code mode");
        let code = md_body_line("x = **not bold** here", 40, g, b, &mut in_code);
        assert_eq!(code[0].0, "x = **not bold** here");
        let _close = md_body_line("```", 40, g, b, &mut in_code);
        assert!(!in_code, "closing fence leaves code mode");
    }
}
