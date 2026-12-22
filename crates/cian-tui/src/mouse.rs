//! Mouse handling: routing clicks/drags/scroll to the viewer, AI chat, review
//! popups, the context menu, panes and borders, plus the popup hit-zone and
//! row-cursor helpers. Split out of lib.rs as an `impl App` block.
use super::*;

impl App {
    // ------- Mouse -------
    /// One mouse event.
    pub(crate) fn handle_mouse(&mut self, ev: MouseEvent) {
        // The mirror follows a double-click into a folder as well as an Enter
        // — see `handle_key` for why it is measured here rather than at every
        // place that moves a pane.
        let was = self.mirror_anchor();
        self.handle_mouse_inner(ev);
        self.mirror_follow(was);
    }

    /// Whether the pointer is over the viewer panel's own frame.
    ///
    /// Purely geometric — it does not ask whether the panel is docked, because
    /// one caller wants the answer for a floating one too. Written once because
    /// three places ask it and they have to agree: two carried a copy each and
    /// the third had none, which is how a right-click inside a docked panel
    /// ended up being answered by the pane behind it.
    fn pointer_over_panel(&self, col: u16, row: u16) -> bool {
        let hit = |r: Rect| hit_rect(r, col, row);
        // Split in two, the panel is both halves — `viewer_frame` only
        // describes the one the keyboard is on.
        hit(self.viewer_frame)
            || (self.viewer_split.is_some()
                && (hit(self.viewer_half_rects[0]) || hit(self.viewer_half_rects[1])))
    }

    fn handle_mouse_inner(&mut self, ev: MouseEvent) {
        let (col, row) = (ev.column, ev.row);
        if self.held_drag_mouse(ev) {
            return;
        }
        // 境界線の上のクリックは、横に何が描いてあっても大きさの変更として扱う。
        let on_divider = self.dividers.iter().any(|d| hit_rect(d.zone, col, row));
        if self.docked_panel_focus_click(ev, on_divider) {
            return;
        }
        let inside_panel = self.pointer_over_panel(col, row);
        // ホイールはフォーカスではなく、ポインタの下にあるものを動かす。
        let wheel = matches!(
            ev.kind,
            MouseEventKind::ScrollUp
                | MouseEventKind::ScrollDown
                | MouseEventKind::ScrollLeft
                | MouseEventKind::ScrollRight
        );
        if matches!(self.popup, Popup::Viewer { .. })
            && (!wheel || inside_panel)
            && (self.viewer_dock.is_none()
                || (inside_panel && !on_divider && self.viewer_dock == Some(self.focused)))
        {
            if !self.viewer_chrome_click(ev) {
                self.viewer_body_mouse(ev);
            }
            return;
        }
        if self.list_popup_mouse(ev) {
            return;
        }
        // パネルとして置いたビューアの外では、マウスはポインタの下のペインと境界線のものである。
        let panel_docked = matches!(self.popup, Popup::Viewer { .. }) && self.viewer_dock.is_some();
        let border_gesture = panel_docked
            && (self.drag.is_some()
                || (on_divider && matches!(ev.kind, MouseEventKind::Down(MouseButton::Left))));
        let outside_panel = panel_docked && !inside_panel;
        if !matches!(self.popup, Popup::None) && !border_gesture && !outside_panel {
            if self.click_dismissed_popup(ev) {
                return;
            }
            let _ = self.handle_popup_mouse(ev);
            return;
        }
        self.pane_mouse(ev);
    }

    /// 境界線とスクロールバーのドラッグを、ボタンを離すまで続ける。処理した場合に true を返す。
    fn held_drag_mouse(&mut self, ev: MouseEvent) -> bool {
        let (col, row) = (ev.column, ev.row);
        if let Some(d) = self.drag {
            match ev.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    self.set_divider_ratio(d, d.ratio_at(col, row));
                    return true;
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    self.drag = None;
                    return true;
                }
                _ => {}
            }
        }
        // スクロールバーは、ポインタが1桁の溝から外れてもドラッグを続ける。
        if let Some(what) = self.scroll_drag {
            match ev.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    self.scroll_to_fraction(what, col, row);
                    return true;
                }
                MouseEventKind::Up(MouseButton::Left) => {
                    self.scroll_drag = None;
                    return true;
                }
                _ => {}
            }
        }
        if matches!(ev.kind, MouseEventKind::Down(MouseButton::Left)) {
            if let Some(t) = self.scroll_tracks.iter().copied().find(|t| hit_rect(t.rect, col, row)) {
                self.scroll_drag = Some(t.what);
                self.scroll_to_fraction(t.what, col, row);
                return true;
            }
        }
        false
    }

    /// ポインタの下にあるペインを返す。
    fn pane_under(&self, col: u16, row: u16) -> Option<FocusedPane> {
        let hit = |r: Rect| hit_rect(r, col, row);
        if hit(self.layout_rects.left) {
            Some(FocusedPane::Left)
        } else if hit(self.layout_rects.right) {
            Some(FocusedPane::Right)
        } else if hit(self.layout_rects.shell) {
            Some(FocusedPane::Shell)
        } else {
            None
        }
    }

    /// パネルとして置いたビューアがある間、押下した場所へフォーカスを移す。
    /// パネルの外を押下してフォーカスが移った場合に true を返し、クリックの処理を終える。
    fn docked_panel_focus_click(&mut self, ev: MouseEvent, on_divider: bool) -> bool {
        let (col, row) = (ev.column, ev.row);
        if on_divider
            || !matches!(self.popup, Popup::Viewer { .. })
            || self.viewer_dock.is_none()
            || !matches!(ev.kind, MouseEventKind::Down(_))
        {
            return false;
        }
        let inside = self.pointer_over_panel(col, row);
        // パネルを押下した場合もフォーカスを移す。移さないと、パネルの処理がクリックを受け取らないためである。
        let to = if inside { self.viewer_dock } else { self.pane_under(col, row) };
        match to {
            Some(to) if to != self.focused => {
                self.focus(to);
                // パネルの中のクリックは、フォーカスを移した後もカーソルの移動やボタンとして続ける。
                !inside
            }
            _ => false,
        }
    }

    /// ビューアの枠の ✕・ファイルの一覧・分割のもう片方・アウトラインの列のクリックを処理する。
    fn viewer_chrome_click(&mut self, ev: MouseEvent) -> bool {
        let (col, row) = (ev.column, ev.row);
        if !matches!(ev.kind, MouseEventKind::Down(MouseButton::Left)) {
            return false;
        }
        let frame = self.viewer_frame;
        let x_rect = self.viewer_close_rect;
        if x_rect.width > 0 && row == x_rect.y && col >= x_rect.x && col < x_rect.x + x_rect.width {
            if matches!(self.popup, Popup::Viewer { dirty: true, .. }) {
                self.message = Some(
                    tr(
                        self.lang,
                        "unsaved changes. :w to save, :q! to discard",
                        "未保存の変更があります。:w で保存、:q! で破棄",
                    )
                    .into(),
                );
            } else {
                self.close_viewer_file();
            }
            return true;
        }
        // 題の行は " ◂ ▸ " で始まるため、矢印は枠の3桁目と5桁目にある。
        if self.viewer_tab_count() > 1 && row == frame.y {
            if col == frame.x + 2 {
                self.viewer_switch_tab(false);
                return true;
            }
            if col == frame.x + 4 {
                self.viewer_switch_tab(true);
                return true;
            }
            if let Some((_, i)) = self
                .viewer_tab_rects
                .iter()
                .copied()
                .find(|(r, _)| col >= r.x && col < r.x + r.width)
            {
                self.viewer_goto_tab(i);
                return true;
            }
        }
        // フォーカスの無い側を押下した場合は、カーソルを動かさずに押下した側へ移る。
        if self.viewer_split.is_some() && hit_rect(self.viewer_half_rects[1], col, row) {
            self.swap_viewer_split();
            self.full_clear = true;
            return true;
        }
        let ol = self.outline_rect;
        if ol.width > 0 && hit_rect(ol, col, row) {
            if let Popup::Viewer { shape, line, col: c, goal, visual, md_map, view, .. } = &mut self.popup {
                let items = shape.as_deref().map(|s| s.items.as_slice()).unwrap_or(&[]);
                let here = crate::render::src_line(md_map, *line);
                let top = crate::render::outline_top(items, here, ol.height as usize);
                let idx = top + (row - ol.y) as usize;
                if let Some(item) = items.get(idx).cloned() {
                    *line = crate::render::disp_line(md_map, &view.lines, item.line);
                    *c = 0;
                    *goal = 0;
                    *visual = None;
                }
            }
            return true;
        }
        false
    }

    /// 画面に描いた行の番号を、上から順に返す。閉じた折りたたみの行は含めない。
    fn viewer_rows_on_screen(&self, body_h: usize) -> Vec<usize> {
        let Popup::Viewer { view, scroll, shape, preview, .. } = &self.popup else { return Vec::new() };
        let hid = shape
            .as_deref()
            .filter(|_| !*preview)
            .map(|sh| sh.hidden(view.lines.len()))
            .unwrap_or_default();
        (*scroll..view.lines.len())
            .filter(|i| hid.is_empty() || !hid[*i])
            .take(body_h)
            .collect()
    }

    /// ビューアの本文で、クリックでカーソルを置き、ドラッグで選択し、ホイールで表示を動かす。
    fn viewer_body_mouse(&mut self, ev: MouseEvent) {
        let (col, row) = (ev.column, ev.row);
        let body = self.viewer_rect;
        let body_h = (body.height as usize).max(1);
        let text_x = body.x + self.viewer_gutter;
        let rows = self.viewer_rows_on_screen(body_h);
        let line_at = |row: u16, scroll: usize, n: usize| -> usize {
            let rel = row.saturating_sub(body.y) as usize;
            match rows.get(rel) {
                Some(l) => *l,
                None => rows.last().copied().unwrap_or((scroll + rel).min(n.saturating_sub(1))),
            }
        };
        // 行番号の欄の折りたたみの印は、本文の2桁左にある。押下すると開閉する。
        if matches!(ev.kind, MouseEventKind::Down(MouseButton::Left))
            && self.viewer_gutter > 1
            && col + 2 == text_x
            && row >= body.y
            && ((row - body.y) as usize) < rows.len()
        {
            let l = line_at(row, 0, 0);
            self.toggle_viewer_fold(Some(l));
            return;
        }
        let rel = |hscroll: usize| col.saturating_sub(text_x) as usize + hscroll;
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                if let Popup::Viewer { view, scroll, hscroll, line, col, goal, visual, anchor, .. } =
                    &mut self.popup
                {
                    let l = line_at(row, *scroll, view.lines.len());
                    let c = col_at_cell(view, l, rel(*hscroll));
                    (*line, *col, *goal, *anchor) = (l, c, c, (l, c));
                    *visual = None;
                }
            }
            // Alt を押しながらのドラッグは矩形の選択、それ以外は字の選択である。
            MouseEventKind::Drag(MouseButton::Left) => {
                let mode = if ev.modifiers.contains(KeyModifiers::ALT) {
                    ViewVisual::Block
                } else {
                    ViewVisual::Char
                };
                if let Popup::Viewer { view, scroll, hscroll, line, col, goal, visual, .. } = &mut self.popup {
                    let l = line_at(row, *scroll, view.lines.len());
                    let c = col_at_cell(view, l, rel(*hscroll));
                    (*line, *col, *goal) = (l, c, c);
                    *visual = Some(mode);
                }
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                self.viewer_vwheel(matches!(ev.kind, MouseEventKind::ScrollDown), body_h)
            }
            MouseEventKind::ScrollLeft | MouseEventKind::ScrollRight => {
                self.viewer_hwheel(matches!(ev.kind, MouseEventKind::ScrollRight), body_h)
            }
            MouseEventKind::Down(MouseButton::Right) => self.open_viewer_menu(col, row),
            _ => {}
        }
    }

    /// ホイールで表示を3行動かす。カーソルは画面の外へ出る場合だけ動かす。
    fn viewer_vwheel(&mut self, down: bool, body_h: usize) {
        if let Popup::Viewer { view, scroll, line, col, goal, .. } = &mut self.popup {
            let n = view.lines.len();
            let max_scroll = n.saturating_sub(body_h);
            *scroll = if down { (*scroll + 3).min(max_scroll) } else { scroll.saturating_sub(3) };
            *line = (*line).clamp(*scroll, (*scroll + body_h - 1).min(n.saturating_sub(1)));
            *col = (*goal).min(vlen(view, *line));
        }
    }

    /// 横のホイールで表示を3桁動かす。カーソルは画面の外へ出る場合だけ、表示の左端の字へ動かす。
    fn viewer_hwheel(&mut self, right: bool, body_h: usize) {
        let body_w = (self.viewer_rect.width as usize)
            .saturating_sub(self.viewer_gutter as usize)
            .max(1);
        let Popup::Viewer { view, hscroll, scroll, line, col, goal, .. } = &mut self.popup else { return };
        // 動かせる幅は、画面に出ている行でいちばん長い行で決める。下のスクロールバーと同じ基準である。
        let widest = view
            .lines
            .iter()
            .skip(*scroll)
            .take(body_h)
            .map(|l| cian_core::textops::col_span(l, usize::MAX).1)
            .max()
            .unwrap_or(0);
        *hscroll = if right {
            (*hscroll + 3).min(widest.saturating_sub(body_w))
        } else {
            hscroll.saturating_sub(3)
        };
        let Some(l) = view.lines.get(*line) else { return };
        let (at, _) = cian_core::textops::col_span(l, *col);
        if at < *hscroll || at >= *hscroll + body_w {
            let want = *hscroll;
            let mut c = 0usize;
            let mut drawn = 0usize;
            for (j, ch) in l.chars().enumerate() {
                if drawn >= want {
                    c = j;
                    break;
                }
                drawn += cian_core::textops::char_cols(ch, drawn);
                c = j;
            }
            *col = c;
            *goal = c;
        }
    }

    /// AI の会話・確認の一覧・右クリックのメニューのマウスを処理する。処理した場合に true を返す。
    fn list_popup_mouse(&mut self, ev: MouseEvent) -> bool {
        match &self.popup {
            Popup::AiChat { .. } => {
                // 会話の外を押下すると閉じる。会話は保存してあるため、閉じても失われない。
                if !self.click_dismissed_popup(ev) {
                    self.ai_chat_mouse(ev);
                }
            }
            Popup::DupeReview { .. } => {
                if !self.click_dismissed_popup(ev) {
                    let body = self.dupe_rect;
                    if let Popup::DupeReview { items, cursor, scroll } = &mut self.popup {
                        review_list_mouse(items, cursor, scroll, body, ev);
                    }
                }
            }
            Popup::RenameReview { .. } => {
                if !self.click_dismissed_popup(ev) {
                    let body = self.rename_rect;
                    if let Popup::RenameReview { items, cursor, scroll, .. } = &mut self.popup {
                        review_list_mouse(items, cursor, scroll, body, ev);
                    }
                }
            }
            Popup::ContextMenu { .. } => self.context_menu_mouse(ev),
            _ => return false,
        }
        true
    }

    /// AI の会話で、ドラッグした行を離した時点でコピーし、ホイールでスクロールする。
    fn ai_chat_mouse(&mut self, ev: MouseEvent) {
        let (col, row) = (ev.column, ev.row);
        let body = self.ai_rect;
        let n = self.ai_lines.len();
        let scroll = self.ai_scroll;
        let line_at = |row: u16| -> usize {
            let rel = row.saturating_sub(body.y) as usize;
            (scroll + rel).min(n.saturating_sub(1))
        };
        let in_body = hit_rect(body, col, row);
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) if in_body && n > 0 => {
                let l = line_at(row);
                if let Popup::AiChat { sel, .. } = &mut self.popup {
                    *sel = Some((l, l));
                }
            }
            MouseEventKind::Drag(MouseButton::Left) if n > 0 => {
                let l = line_at(row);
                if let Popup::AiChat { sel: Some(s), .. } = &mut self.popup {
                    s.1 = l;
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                // 複数の行にわたってドラッグした場合はコピーし、ただのクリックは選択を外す。
                let dragged = matches!(self.popup, Popup::AiChat { sel: Some((a, b)), .. } if a != b);
                if dragged {
                    self.copy_ai_text();
                } else if let Popup::AiChat { sel, .. } = &mut self.popup {
                    *sel = None;
                }
            }
            MouseEventKind::ScrollDown => {
                if let Popup::AiChat { scroll, .. } = &mut self.popup {
                    *scroll = scroll.saturating_add(3);
                }
            }
            MouseEventKind::ScrollUp => {
                if let Popup::AiChat { scroll, .. } = &mut self.popup {
                    *scroll = scroll.saturating_sub(3);
                }
            }
            MouseEventKind::Down(MouseButton::Right) => self.copy_ai_text(),
            _ => {}
        }
    }

    /// 右クリックのメニューで、ポインタの下の行を選び、押下した行を実行する。
    fn context_menu_mouse(&mut self, ev: MouseEvent) {
        let (col, row) = (ev.column, ev.row);
        let m = self.menu_rect;
        let top = m.y + 1;
        let in_cols = col >= m.x && col < m.x + m.width;
        let Popup::ContextMenu { items, cursor, .. } = &mut self.popup else { return };
        let n = items.len();
        let idx = row.saturating_sub(top) as usize;
        let on_row = in_cols && row >= top && idx < n;
        match ev.kind {
            MouseEventKind::Moved | MouseEventKind::Drag(MouseButton::Left) => {
                if on_row {
                    *cursor = idx;
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if on_row {
                    let item = items[idx];
                    let _ = self.run_menu_item(item);
                } else {
                    // メニューの外を押下すると、親のメニューも含めてすべて閉じる。
                    self.menu_stack.clear();
                    self.popup = Popup::None;
                }
            }
            // サブメニューの中の右クリックは、1段上へ戻る。
            MouseEventKind::Down(MouseButton::Right) => self.menu_back(),
            _ => {}
        }
    }

    /// ペインと端末のマウスを処理する。
    fn pane_mouse(&mut self, ev: MouseEvent) {
        let (col, row) = (ev.column, ev.row);
        if matches!(ev.kind, MouseEventKind::Down(MouseButton::Right)) {
            self.pane_right_click(col, row);
            return;
        }
        if self.file_drag_mouse(ev) || self.pane_wheel(ev) || self.shell_select_mouse(ev) {
            return;
        }
        if !matches!(ev.kind, MouseEventKind::Down(MouseButton::Left)) {
            return;
        }
        if self.title_row_click(col, row) {
            return;
        }
        // タブ以外の場所で境界線をつかむと、大きさの変更を始める。
        if let Some(d) = self.dividers.iter().copied().find(|d| hit_rect(d.zone, col, row)) {
            self.drag = Some(d);
            return;
        }
        self.pane_body_click(col, row);
    }

    /// 右クリックしたペインへフォーカスを移し、ポインタの下の行にカーソルを置いてメニューを開く。
    fn pane_right_click(&mut self, col: u16, row: u16) {
        let Some(t) = self.pane_under(col, row) else { return };
        if self.focused != t {
            self.focus(t);
        }
        match t {
            // 端末は、分割したうちのポインタの下の側を選ぶ。
            FocusedPane::Shell => self.select_shell_leaf_at(col, row),
            _ => self.cursor_to_row(t, row),
        }
        self.open_context_menu(col, row);
    }

    /// ファイルのドラッグを、ボタンを離すまで続ける。処理した場合に true を返す。
    fn file_drag_mouse(&mut self, ev: MouseEvent) -> bool {
        let (col, row) = (ev.column, ev.row);
        let Some((from, _anchor)) = self.file_drag.as_ref().map(|d| (d.from, d.anchor)) else { return false };
        match ev.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                let over = self.pane_under(col, row);
                if let Some(d) = &mut self.file_drag {
                    d.moved = true;
                    d.over = over;
                }
                // 元のペインの中のドラッグは、カーソルを動かすだけである。
                if over == Some(from) && from != FocusedPane::Shell {
                    self.cursor_to_row(from, row);
                }
                true
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let over = self.pane_under(col, row);
                self.finish_file_drag(over, ev.modifiers);
                true
            }
            _ => false,
        }
    }

    /// ホイールで、ポインタの下の一覧のカーソルか、端末の過去の出力を動かす。処理した場合に true を返す。
    fn pane_wheel(&mut self, ev: MouseEvent) -> bool {
        if !matches!(ev.kind, MouseEventKind::ScrollDown | MouseEventKind::ScrollUp) {
            return false;
        }
        let (col, row) = (ev.column, ev.row);
        let up = matches!(ev.kind, MouseEventKind::ScrollUp);
        match self.pane_under(col, row) {
            Some(pane @ (FocusedPane::Left | FocusedPane::Right)) => {
                self.focus(pane);
                if let Some(p) = self.active_pane_mut() {
                    p.move_cursor(if up { -3 } else { 3 });
                }
            }
            // 端末はフォーカスを移さず、ポインタの下の分割を動かす。
            Some(FocusedPane::Shell) => {
                self.select_shell_leaf_at(col, row);
                if let Some(s) = self.shell.active_session() {
                    s.scroll_back(if up { 3 } else { -3 });
                }
            }
            None => {}
        }
        true
    }

    /// 端末の文字の選択を、ドラッグで広げ、離した時点でコピーする。処理した場合に true を返す。
    fn shell_select_mouse(&mut self, ev: MouseEvent) -> bool {
        if self.shell_sel.is_none() {
            return false;
        }
        match ev.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(sel) = &mut self.shell_sel {
                    sel.end = grid_pos(sel.inner, ev.column, ev.row);
                    sel.ready = true;
                }
                true
            }
            MouseEventKind::Up(MouseButton::Left) => {
                let dragged = self.shell_sel.map(|s| s.ready).unwrap_or(false);
                if dragged {
                    self.copy_shell_selection();
                } else {
                    self.shell_sel = None;
                }
                true
            }
            _ => false,
        }
    }

    /// 題の行の戻る・進むの矢印、パンくず、列の見出し、タブの押下を処理する。処理した場合に true を返す。
    /// パンくずはタブの名前の中に描くため、タブより先に見る。
    fn title_row_click(&mut self, col: u16, row: u16) -> bool {
        let in_rect = |r: Rect| hit_rect(r, col, row);
        if let Some((pane, fwd, _)) = self.nav_rects.iter().copied().find(|(_, _, r)| in_rect(*r)) {
            self.focus(pane);
            if fwd {
                self.pane_go_forward();
            } else {
                self.pane_go_back();
            }
            return true;
        }
        if let Some((pane, strip, _)) = self.crumb_rects.iter().copied().find(|(_, _, r)| in_rect(*r)) {
            self.focus(pane);
            let target = self.active_pane().map(|p| {
                let mut t = p.cwd.clone();
                for _ in 0..strip {
                    if let Some(parent) = t.parent() {
                        t = parent.to_path_buf();
                    }
                }
                t
            });
            if let (Some(t), Some(p)) = (target, self.active_pane_mut()) {
                if t != p.cwd {
                    let _ = p.jump_to(t);
                }
            }
            return true;
        }
        // 列の見出しを押下すると、押下した列で並べ替える。同じ列をもう一度押下すると逆順にする。
        if let Some((pane, key, _)) = self.sort_rects.iter().copied().find(|(_, _, r)| in_rect(*r)) {
            self.focus(pane);
            self.apply_sort_key(key);
            return true;
        }
        // タブは境界線より先に見る。端末のタブの行は、ファイルと端末の境界線の行に重なるためである。
        if let Some((pane, idx, _)) = self.tab_rects.iter().copied().find(|(_, _, r)| in_rect(*r)) {
            self.focus(pane);
            match pane {
                FocusedPane::Shell => self.shell.select(idx),
                _ => {
                    if let Some(t) = self.active_file_tabs_mut() {
                        t.select(idx);
                    }
                }
            }
            return true;
        }
        false
    }

    /// ペインの本文の押下で、フォーカスとカーソルを移し、ダブルクリックで開き、ファイルのドラッグを準備する。
    fn pane_body_click(&mut self, col: u16, row: u16) {
        match self.pane_under(col, row) {
            Some(FocusedPane::Shell) => {
                self.focus(FocusedPane::Shell);
                self.select_shell_leaf_at(col, row);
                // 端末の本文を押下した場合は、文字の選択の起点を置く。
                self.shell_sel = self
                    .shell_leaves
                    .iter()
                    .copied()
                    .find(|(_, _, _, inner)| hit_rect(*inner, col, row))
                    .map(|(tab, leaf, _, inner)| {
                        let a = grid_pos(inner, col, row);
                        ShellSel { tab, leaf, inner, anchor: a, end: a, ready: false }
                    });
            }
            Some(pane) => {
                self.focus(pane);
                self.cursor_to_row(pane, row);
                // 同じ行を続けて押下した場合はダブルクリックとして、Enter と同じく開く。
                let now = Instant::now();
                let is_double = self
                    .last_click
                    .map(|(t, r)| r == row && now.duration_since(t) < DOUBLE_CLICK)
                    .unwrap_or(false);
                if is_double {
                    self.last_click = None;
                    let _ = self.activate_selected();
                    return;
                }
                self.last_click = Some((now, row));
                // ドラッグになるかクリックのままかは、ボタンを離した時点で決める。
                let anchor = self.active_pane().map(|p| p.cursor).unwrap_or(0);
                let paths = self.target_paths();
                if !paths.is_empty() {
                    self.file_drag = Some(FileDrag {
                        from: pane,
                        paths,
                        over: Some(pane),
                        moved: false,
                        anchor,
                    });
                }
            }
            None => {}
        }
    }

    /// The zone under the pointer, if any. Later zones win, so a small button
    /// drawn on top of a wider row is reachable.
    pub(crate) fn zone_at(&self, col: u16, row: u16) -> Option<ZoneKind> {
        self.popup_zones
            .iter()
            .rev()
            .find(|z| {
                let r = z.rect;
                hit_rect(r, col, row)
            })
            .map(|z| z.kind)
    }

    /// Point the active popup's list cursor at `i`. A no-op for popups that have
    /// no cursor (confirm dialogs, notices).
    pub(crate) fn set_popup_cursor(&mut self, i: usize) {
        match &mut self.popup {
            Popup::GrepReplace(plan) => plan.cursor = i,
            Popup::ContextMenu { cursor, .. }
            | Popup::ColorPicker { cursor, .. }
            | Popup::SortPicker { cursor, .. }
            | Popup::Macros { cursor, .. }
            | Popup::GitLog { cursor, .. }
            | Popup::EncodingPicker { cursor, .. }
            | Popup::DirCompare { cursor, .. }
            | Popup::Archive { cursor, .. }
            | Popup::DiskUsage { cursor, .. }
            | Popup::Palette { cursor, .. }
            | Popup::DestPicker { cursor, .. }
            | Popup::FindResults { cursor, .. }
            | Popup::SshHosts { cursor, .. }
            | Popup::SshUsers { cursor, .. }
            | Popup::Snippets { cursor, .. }
            | Popup::RemoteBrowser { cursor, .. }
            | Popup::LocalDest { cursor, .. }
            | Popup::History { cursor, .. }
            | Popup::Shortcuts { cursor, .. } => *cursor = i,
            _ => {}
        }
    }

    /// Drive the on-screen popup with the mouse: the wheel scrolls, a click on a
    /// registered zone replays the keystroke it stands for so all the existing
    /// popup key handling does the real work.
    /// A click clean outside the popup closes it. Returns whether it did.
    ///
    /// What every menu on every desktop does, and what cian's own context menu
    /// already did — but only that one, and only in the classic view, so in the
    /// desktop views a popup could be clicked *past* and stayed open behind
    /// whatever the click had done instead.
    ///
    /// It closes and does nothing else: the click is spent on the dismissal
    /// rather than passed through to the listing underneath. A dialog asking
    /// whether to overwrite must never be answered by a click aimed somewhere
    /// else — which is why this sends Esc, the answer that is always "no".
    ///
    /// The editor panel is not one of these. It is a place to be, not a
    /// question to answer, and it has a ✕ and `:q` for leaving.
    fn click_dismissed_popup(&mut self, ev: MouseEvent) -> bool {
        if !matches!(ev.kind, MouseEventKind::Down(MouseButton::Left)) {
            return false;
        }
        if matches!(self.popup, Popup::None | Popup::Viewer { .. }) {
            return false;
        }
        // Where the popup is, as the frame that drew it left it. No frame, no
        // opinion — better to leave the popup alone than to guess.
        let Some(ink) = crate::render::popup_ink() else { return false };
        let (col, row) = (ev.column, ev.row);
        let inside = hit_rect(ink, col, row);
        if inside {
            return false;
        }
        // The menu keeps a stack of the levels it was opened through; a click
        // outside dismisses all of them, not one.
        self.menu_stack.clear();
        let esc = KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE);
        let _ = self.handle_popup_key(esc);
        true
    }

    pub(crate) fn handle_popup_mouse(&mut self, ev: MouseEvent) -> Result<()> {
        let (col, row) = (ev.column, ev.row);
        let synth = |code| KeyEvent::new(code, KeyModifiers::NONE);
        match ev.kind {
            // The wheel moves the cursor / scroll of whatever is open; every
            // list and scroll popup accepts Down/Up.
            MouseEventKind::ScrollDown => return self.handle_popup_key(synth(KeyCode::Down)),
            MouseEventKind::ScrollUp => return self.handle_popup_key(synth(KeyCode::Up)),
            // Hovering (or dragging over) a row highlights it, as the menu does.
            MouseEventKind::Moved | MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(ZoneKind::SelectRow(i)) = self.zone_at(col, row) {
                    self.set_popup_cursor(i);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => match self.zone_at(col, row) {
                Some(ZoneKind::SelectRow(i)) => {
                    self.set_popup_cursor(i);
                    return self.handle_popup_key(synth(KeyCode::Enter));
                }
                Some(ZoneKind::Char(c)) => return self.handle_popup_key(synth(KeyCode::Char(c))),
                Some(ZoneKind::Enter) => return self.handle_popup_key(synth(KeyCode::Enter)),
                Some(ZoneKind::Esc) => return self.handle_popup_key(synth(KeyCode::Esc)),
                // A click in dead space inside the popup does nothing; a click
                // right outside it is ignored too, so a mis-aimed click never
                // silently confirms a destructive dialog.
                None => {}
            },
            _ => {}
        }
        Ok(())
    }

    /// Act on the selected entry as Enter would: enter a directory, or read a
    /// file in the viewer. Inside an archive the rows are members, and Enter
    /// navigates or views them; on an archive file, Enter goes in.
    ///
    /// Enter reads rather than launching. Looking at a file is what one does
    /// with it a hundred times a day and handing it to another program is what
    /// one does occasionally — and the viewer can be left with Esc, while an
    /// application that opens by accident has to be found and closed.
    /// Ctrl+Enter is the launch, and `x` where a terminal keeps Ctrl.
    pub(crate) fn activate_selected(&mut self) -> Result<()> {
        if self.in_archive() {
            self.archive_activate();
            return Ok(());
        }
        // A remote pane navigates over the network. Without this, a double
        // click on a remote directory fell through to `Pane::enter_selected`,
        // which reads the row's path *on this disk* — and a server's
        // `/var/log` is not a directory here, so the click did nothing.
        if self.active_pane().map(|p| p.is_remote()).unwrap_or(false) {
            self.remote_pane_enter();
            return Ok(());
        }
        let sel = self.active_pane().and_then(|p| p.selected()).map(|e| (e.is_dir, e.path.clone()));
        match sel {
            Some((true, _)) => {
                if let Some(p) = self.active_pane_mut() {
                    p.enter_selected()?;
                }
            }
            Some((false, path)) if cian_core::archive::is_archive(&path) => {
                self.enter_archive(path, String::new());
            }
            // Enter reads it *here*: the same viewer, docked in the pane
            // whose listing it replaces, with everything it can do. F3 and
            // Shift+Tab open the same file over the whole window instead.
            Some((false, _)) => {
                let here = self.focused;
                self.look_inside();
                if matches!(self.popup, Popup::Viewer { .. }) {
                    self.viewer_dock = Some(here);
                    self.full_clear = true;
                }
            }
            None => {}
        }
        Ok(())
    }

    /// Resolve a finished drag.
    ///
    /// Dropping onto the other file pane transfers; onto the shell it types
    /// the paths, which is the closest thing to dragging a file into a
    /// terminal. Anything else — including a press and release in place, which
    /// is just a click — does nothing.
    pub(crate) fn finish_file_drag(&mut self, over: Option<FocusedPane>, mods: KeyModifiers) {
        let Some(drag) = self.file_drag.take() else { return };
        if !drag.moved {
            return;
        }
        let Some(target) = over else { return };
        if target == drag.from {
            return;
        }
        match target {
            FocusedPane::Shell => {
                let quoted: Vec<String> = drag
                    .paths
                    .iter()
                    .map(|p| {
                        let s = p.display().to_string();
                        // Quote only when needed, so the common case stays
                        // something you would have typed yourself.
                        if s.contains(' ') { format!("\"{}\"", s) } else { s }
                    })
                    .collect();
                let text = quoted.join(" ");
                self.focus(FocusedPane::Shell);
                let cwd = self.shell_cwd();
                self.shell.ensure(&cwd);
                match self.shell.active_session_mut() {
                    Some(s) => s.write_input(text.as_bytes()),
                    None => self.pending_shell_input = Some(text),
                }
                self.message = Some(if self.lang == Lang::Ja {
                    format!("{} 件のパスをシェルへ渡しました", drag.paths.len())
                } else {
                    format!("{} path(s) → shell", drag.paths.len())
                });
            }
            dest_pane => {
                let dest = match dest_pane {
                    FocusedPane::Left => self.left.active_ref().cwd.clone(),
                    FocusedPane::Right => self.right.active_ref().cwd.clone(),
                    FocusedPane::Shell => return,
                };
                // Shift means move, matching what every other file manager
                // does with a modifier on a drag.
                let op = if mods.contains(KeyModifiers::SHIFT) {
                    PendingOp::Move
                } else {
                    PendingOp::Copy
                };
                self.confirm_transfer(op, drag.paths, dest);
            }
        }
    }

    // ------- Transitions -------

    pub(crate) fn anim_enabled(&self) -> bool {
        !self.anim_dur.is_zero()
    }

    /// Toggle full-window zoom of the focused surface, animating between the
    /// surface's pane rect and the whole layout area.
    pub(crate) fn toggle_zoom(&mut self) {
        // The full area is the union of everything currently laid out; derived
        // rather than stored so it stays right at any window size. While
        // zoomed this is just the focused surface, which already fills it.
        let full = union_rect(
            union_rect(self.layout_rects.left, self.layout_rects.right),
            self.layout_rects.shell,
        );
        if self.zoomed {
            // Shrink back into where the surface came from. Taken from
            // `zoom_return` because `layout_rects` now describes the zoomed
            // layout; reading the focused pane's rect here would give the full
            // area again, making the transition a no-op.
            let back = self.zoom_return.take();
            self.zoomed = false;
            if let Some(back) = back {
                // A resize while zoomed can leave the remembered rect outside
                // the window; snapping is better than flying in from nowhere.
                let fits = back.x + back.width <= full.x + full.width
                    && back.y + back.height <= full.y + full.height;
                if fits && back.width > 0 && full.width > 0 {
                    self.start_anim(AnimKind::Zoom { from: full, to: back });
                }
            }
        } else {
            let pane_rect = match self.focused {
                FocusedPane::Left => self.layout_rects.left,
                FocusedPane::Right => self.layout_rects.right,
                FocusedPane::Shell => self.layout_rects.shell,
            };
            self.zoomed = true;
            self.zoom_return = Some(pane_rect);
            if pane_rect.width > 0 && full.width > 0 {
                self.start_anim(AnimKind::Zoom { from: pane_rect, to: full });
            }
        }
    }

    /// Maximize the active shell pane, or restore it, animating the pane out of
    /// (or back into) its slot the way full-window zoom animates.
    pub(crate) fn toggle_pane_zoom_animated(&mut self) {
        // The shell panel's inner area (inside its border).
        let s = self.layout_rects.shell;
        let full = Rect::new(
            s.x.saturating_add(1),
            s.y.saturating_add(1),
            s.width.saturating_sub(2),
            s.height.saturating_sub(2),
        );
        if self.shell.zoom_pane {
            // Restoring: shrink back into the slot stashed on the way in.
            let back = self.pane_zoom_return.take();
            self.shell.zoom_pane = false;
            if let Some(back) = back {
                if back != full && back.width > 0 {
                    self.start_anim(AnimKind::PaneZoom { from: full, to: back });
                }
            }
        } else {
            // Maximizing: grow from the active pane's current slot.
            let slot = self.active_shell_leaf_rect();
            self.shell.zoom_pane = true;
            if let Some(slot) = slot {
                self.pane_zoom_return = Some(slot);
                if slot != full && slot.width > 0 {
                    self.start_anim(AnimKind::PaneZoom { from: slot, to: full });
                }
            }
        }
    }

    /// The on-screen rect of the active shell split pane, from the last frame's
    /// captured leaf rects.
    pub(crate) fn active_shell_leaf_rect(&self) -> Option<Rect> {
        let tab = self.shell.active;
        let leaf = self.shell.tabs.get(tab).map(|t| t.active)?;
        self.shell_leaves.iter().find(|(t, l, _, _)| *t == tab && *l == leaf).map(|(_, _, r, _)| *r)
    }

    pub(crate) fn start_anim(&mut self, kind: AnimKind) {
        if !self.anim_enabled() {
            return;
        }
        self.anim = Some(Anim { kind, start: Instant::now(), dur: self.anim_dur });
    }

    /// What the renderer should override this frame.
    pub(crate) fn anim_override(&self) -> AnimOverride {
        match self.anim {
            Some(a) => match a.kind {
                AnimKind::Ratio { target, from, to } => {
                    let t = a.progress();
                    let r = (from as f32 + (to as f32 - from as f32) * t).round() as u16;
                    AnimOverride { ratio: Some((target, r)), freeze_pty: true, show_splits: false }
                }
                AnimKind::Zoom { .. } => {
                    AnimOverride { ratio: None, freeze_pty: true, show_splits: false }
                }
                AnimKind::PaneZoom { .. } => {
                    AnimOverride { ratio: None, freeze_pty: true, show_splits: true }
                }
            },
            None => AnimOverride::default(),
        }
    }

    /// Land the current transition now, applying any deferred work. Called
    /// when the timer expires and whenever the user presses a key, so input is
    /// never held up waiting for an animation.
    pub(crate) fn finish_anim(&mut self) {
        if self.anim.take().is_none() {
            return;
        }
        if let Some(close) = self.anim_then.take() {
            self.apply_pending_close(close);
        }
    }

    /// Perform a close that was deferred until its shrink animation finished.
    pub(crate) fn apply_pending_close(&mut self, close: PendingClose) {
        match close {
            PendingClose::ShellPane => {
                let empty = self.shell.close_active_pane();
                if empty {
                    let back = self.last_file_pane;
                    self.focus(back);
                }
            }
        }
    }

    /// Begin closing the active shell split pane, shrinking it away first.
    /// Falls back to closing immediately when animation is off or the pane is
    /// the only one in its tab (nothing to shrink into).
    pub(crate) fn close_shell_pane_animated(&mut self) {
        let parent = self
            .shell
            .tabs
            .get(self.shell.active)
            .and_then(|t| t.parent_of(t.active));
        match (self.anim_enabled(), parent) {
            (true, Some((p, is_first))) => {
                let stored = match self
                    .shell
                    .tabs
                    .get(self.shell.active)
                    .and_then(|t| t.nodes.get(p))
                    .and_then(|n| n.as_ref())
                {
                    Some(Node::Split { ratio, .. }) => *ratio,
                    _ => 50,
                };
                // Drive the closing child's share to nothing.
                let to = if is_first { 0 } else { 100 };
                self.anim_then = Some(PendingClose::ShellPane);
                self.start_anim(AnimKind::Ratio {
                    target: DividerTarget::ShellSplit { tab: self.shell.active, node: p },
                    from: stored,
                    to,
                });
            }
            _ => self.apply_pending_close(PendingClose::ShellPane),
        }
    }

    /// Briefly highlight `pane` to show an operation landed there.
    pub(crate) fn flash(&mut self, pane: FocusedPane) {
        self.flash = Some((pane, Instant::now()));
    }

    /// How lit `pane` currently is, 1.0 right after a flash fading to 0.0.
    /// Returns 0.0 once the flash has expired.
    pub(crate) fn flash_level(&self, pane: FocusedPane) -> f32 {
        let Some((p, at)) = self.flash else { return 0.0 };
        if p != pane {
            return 0.0;
        }
        let e = at.elapsed().as_secs_f32();
        if e >= FLASH_SECS {
            0.0
        } else {
            1.0 - e / FLASH_SECS
        }
    }

    /// Whether a flash is still running and the UI should keep repainting.
    pub(crate) fn flash_active(&self) -> bool {
        self.flash.map(|(_, at)| at.elapsed().as_secs_f32() < FLASH_SECS).unwrap_or(false)
    }

    /// Which `pane_bg` slot a file pane uses.
    pub(crate) fn bg_slot(pane: FocusedPane) -> Option<usize> {
        match pane {
            FocusedPane::Left => Some(0),
            FocusedPane::Right => Some(1),
            // The shell's background lives on the split pane itself.
            FocusedPane::Shell => None,
        }
    }

    /// Make the shell split pane under the pointer the active one.
    ///
    /// Without this, clicking a pane focuses the panel but leaves the previous
    /// pane active, so anything acting on "the active pane" targets the wrong
    /// half of a split.
    /// Copy the current shell selection's text to the clipboard, reading it
    /// from the pane's terminal grid.
    /// Put the surface a scrollbar belongs to at the point on it that was
    /// grabbed. The thumb's own height is taken off the track first, so
    /// dragging it to the bottom lands on the last page rather than a page
    /// past it.
    pub(crate) fn scroll_to_fraction(&mut self, what: crate::ScrollWhat, col: u16, row: u16) {
        let Some(t) = self.scroll_tracks.iter().copied().find(|t| t.what == what) else { return };
        let vertical = t.rect.height > 1;
        let (at, span) = if vertical {
            (row.saturating_sub(t.rect.y) as usize, t.rect.height as usize)
        } else {
            (col.saturating_sub(t.rect.x) as usize, t.rect.width as usize)
        };
        let max = t.total.saturating_sub(t.shown);
        let pos = if span <= 1 { 0 } else { at.min(span - 1) * max / (span - 1) };
        match what {
            crate::ScrollWhat::Pane(id) => {
                self.focus(id);
                if let Some(p) = self.active_pane_mut() {
                    p.scroll = pos.min(max);
                    // The cursor comes with it: a listing whose cursor is off
                    // screen answers the next keypress somewhere invisible.
                    p.cursor = p.cursor.clamp(p.scroll, (p.scroll + t.shown).saturating_sub(1));
                    p.cursor = p.cursor.min(p.entries.len().saturating_sub(1));
                }
            }
            crate::ScrollWhat::ViewerRows => {
                if let Popup::Viewer { scroll, line, .. } = &mut self.popup {
                    *scroll = pos;
                    *line = (*line).clamp(*scroll, (*scroll + t.shown).saturating_sub(1));
                }
                self.clamp_viewer_hscroll();
            }
            crate::ScrollWhat::ViewerCols => {
                if let Popup::Viewer { hscroll, .. } = &mut self.popup {
                    *hscroll = pos;
                }
            }
        }
    }

    pub(crate) fn copy_shell_selection(&mut self) {
        let Some(sel) = self.shell_sel else { return };
        let Some(session) = self
            .shell
            .tabs
            .get(sel.tab)
            .and_then(|t| t.nodes.get(sel.leaf))
            .and_then(|n| n.as_ref())
            .and_then(|n| match n {
                Node::Leaf { session, .. } => Some(session),
                _ => None,
            })
        else {
            return;
        };
        // Order the two ends so start is before end in reading order.
        let (a, b) = (sel.anchor, sel.end);
        let (start, endp) = if (a.0, a.1) <= (b.0, b.1) { (a, b) } else { (b, a) };
        // `contents_between` stops *before* its end column, while the
        // highlight covers the cell the pointer is on — so the last character
        // of a selection was shown as taken and then not copied. One past it
        // is what the eye was promised.
        let text = match session.parser().lock() {
            Ok(p) => p.screen().contents_between(
                start.0,
                start.1,
                endp.0,
                endp.1.saturating_add(1),
            ),
            Err(_) => return,
        };
        let text = text.trim_end_matches(['\n', ' ']).to_string();
        if text.is_empty() {
            return;
        }
        if let Some(cb) = self.clipboard.as_mut() {
            let _ = cb.set_text(text);
        }
        self.message = Some(tr(self.lang, "copied", "コピーしました").into());
    }

    pub(crate) fn select_shell_leaf_at(&mut self, col: u16, row: u16) {
        let hit = self.shell_leaves.iter().copied().find(|(_, _, r, _)| hit_rect(*r, col, row));
        if let Some((tab, leaf, _, _)) = hit {
            self.shell.active = tab;
            if let Some(t) = self.shell.tabs.get_mut(tab) {
                t.active = leaf;
            }
        }
    }

    pub(crate) fn cursor_to_row(&mut self, pane: FocusedPane, row: u16) {
        let rect = match pane {
            FocusedPane::Left => self.layout_rects.left,
            FocusedPane::Right => self.layout_rects.right,
            FocusedPane::Shell => return,
        };
        // The list starts two rows in: the top border, then the column header.
        let Some(offset) = row.checked_sub(rect.y + 2) else { return };
        if offset >= rect.height.saturating_sub(3) {
            return;
        }
        let Some(p) = self.active_pane_mut() else { return };
        // The window the listing is actually showing — the pane keeps it, so
        // this is a lookup rather than a guess. It used to be derived from
        // the cursor with a formula that assumed the cursor was on the last
        // visible row, which is what made a click land somewhere else and
        // then scroll the file to the bottom of the pane.
        let idx = p.scroll + offset as usize;
        if idx < p.entries.len() {
            p.cursor = idx;
        }
    }
}

/// 本文の桁 `rel` にある字を、行 `l` の字の番号で返す。タブと全角の字は複数の桁を占めるためである。
fn col_at_cell(view: &cian_core::viewer::View, l: usize, rel: usize) -> usize {
    let Some(text) = view.lines.get(l) else { return 0 };
    let mut drawn = 0usize;
    for (j, ch) in text.chars().enumerate() {
        let w = cian_core::textops::char_cols(ch, drawn);
        if rel < drawn + w {
            return j;
        }
        drawn += w;
    }
    vlen(view, l)
}
