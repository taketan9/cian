//! ビューアとエディタのキーを、モードごとの処理へ振り分ける。

use super::*;

impl App {
    /// Copy the viewer's selected lines (or the whole file when nothing is
    /// selected) to the clipboard.
    /// The vim-flavoured keymap for the F3 viewer: a cursor that moves with
    /// h/j/k/l and friends, and v / V / Ctrl-v visual selection with y/c to
    /// copy. The rendered body height (from `viewer_rect`) sizes the page moves
    /// and keeps the cursor on screen.
    /// Every viewer key goes through here so the keys of a *change* can be
    /// kept for `.` — which is what makes `.` work for anything, including a
    /// `cw` and everything typed after it.
    pub(crate) fn handle_viewer_key(&mut self, key: KeyEvent) -> Result<()> {
        if self.vim_replaying {
            return self.handle_viewer_key_inner(key);
        }
        let dirty_before = matches!(self.popup, Popup::Viewer { dirty: true, .. });
        // A run of the same "get me out" key only counts while it is
        // unbroken. Settled here, before the handler, because this is the one
        // place every key passes through exactly once — counting inside the
        // handler counted some of them twice, which is why the countdown read
        // 1, 2, 1.
        // In notepad style there is no mode for Esc to leave, so it is free to
        // mean what it means everywhere else in cian: three of them and the
        // file is gone. The `!editing` test alone never armed it there —
        // notepad is *always* editing — which left that grammar with no way out
        // by keyboard at all. Backspace is not offered as one: here it deletes.
        let way_out = if self.notepad_keys() {
            key.code == KeyCode::Esc
        } else {
            !matches!(self.popup, Popup::Viewer { editing: true, .. })
                && matches!(key.code, KeyCode::Esc | KeyCode::Backspace)
        };
        if !way_out || self.viewer_escape_key != Some(key.code) {
            self.viewer_escapes = 0;
            self.viewer_escape_key = way_out.then_some(key.code);
        }
        // A half-typed `Z` ends here, for the same reason the escape count is
        // settled here: this is the one place every key passes through exactly
        // once. Doing it inside the handler covered most keys and not `:`,
        // which opens the command line from somewhere further up and returns —
        // so `Z` `:` `Z` would have saved and closed the file. A guard that
        // holds for most keys is not a guard.
        if !matches!(key.code, KeyCode::Char('Z') | KeyCode::Char('Q')) {
            if let Popup::Viewer { pending: pending @ Some('Z'), .. } = &mut self.popup {
                *pending = None;
            }
        }
        let r = self.handle_viewer_key_inner(key);
        let editing = matches!(self.popup, Popup::Viewer { editing: true, .. });
        let op_pending = matches!(
            &self.popup,
            Popup::Viewer { pending: Some(p), .. } if matches!(p, 'd' | 'c')
        );
        let dirty_now = matches!(self.popup, Popup::Viewer { dirty: true, .. });
        if self.vim_recording.is_some() {
            self.viewer_record(key, false);
        } else if editing || op_pending || (dirty_now && !dirty_before) {
            // This key began a change.
            self.viewer_record(key, true);
        }
        // At rest again — nothing half-typed and not in the editor — so the
        // command is over and its keys are what `.` will replay.
        let at_rest = !editing
            && !op_pending
            && self.vim_obj.is_none()
            && self.vim_wait.is_none()
            && self.vim_mark_wait.is_none();
        if at_rest {
            self.viewer_end_record();
        }
        // Wherever the cursor ended up, follow it sideways. Every key comes
        // through here, which is the one place that is true — the vertical
        // clamp is written out at each of the half-dozen places that move the
        // cursor, and adding a seventh copy of it is how the seventh drifts.
        self.clamp_viewer_hscroll();
        r
    }

    /// Keep the cursor's column in view. Vertical scrolling is bounded by the
    /// buffer; this is bounded by the line the cursor is on, so it is worked
    /// out fresh rather than remembered.
    pub(crate) fn clamp_viewer_hscroll(&mut self) {
        let body_w = (self.viewer_rect.width as usize)
            .saturating_sub(self.viewer_gutter as usize)
            .max(1);
        if let Popup::Viewer { line, col, hscroll, view, editing, .. } = &mut self.popup {
            // The hex dump is drawn from the byte offset, not from the line's
            // characters; its columns are its own business.
            if view.kind == cian_core::viewer::ViewKind::Binary && *editing {
                return;
            }
            let (at, _) = view
                .lines
                .get(*line)
                .map(|l| cian_core::textops::col_span(l, *col))
                .unwrap_or((0, 0));
            if at < *hscroll {
                *hscroll = at;
            } else if at >= *hscroll + body_w {
                *hscroll = at + 1 - body_w;
            }
        }
    }

    /// Remove what a notepad-style selection covers, leaving the caret where
    /// the selection began.
    ///
    /// Written out rather than handed to vi's `d`, because the two grammars do
    /// not mean the same thing by a selection. vi's caret sits *on* a
    /// character and its visual range includes it; a notepad caret sits
    /// *between* two characters and the range stops short of the one it is in
    /// front of. Five Shift+Rights over "alpha bravo" select five characters
    /// here and six there, so borrowing `d` ate the space as well.
    ///
    /// It does not yank, which is the other difference: someone who copies a
    /// paragraph, then selects a word and types over it, still expects the
    /// paragraph when they paste. Replacing is not cutting.
    pub(super) fn delete_viewer_selection(&mut self) {
        // A rectangle and a run of whole lines mean the same thing in both
        // grammars — only the character-wise caret disagrees — so those go
        // through vi's `d`, which already knows how to take them out. The
        // clipboard is lifted out of reach for the duration for the same
        // reason as below: replacing is not cutting.
        if matches!(
            self.popup,
            Popup::Viewer { visual: Some(ViewVisual::Block | ViewVisual::Line), .. }
        ) {
            let held = self.clipboard.take();
            let yank = self.yank.clone();
            let _ = self.viewer_edit_operator(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE));
            self.clipboard = held;
            self.yank = yank;
            if let Popup::Viewer { visual, editing, editable, .. } = &mut self.popup {
                *visual = None;
                *editing = *editable;
            }
            return;
        }
        let Popup::Viewer { anchor, line, col, .. } = &self.popup else { return };
        // Whichever way round it was dragged, work on it forwards.
        let (a, b) = ((anchor.0, anchor.1), (*line, *col));
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        if start == end {
            return;
        }
        if let Popup::Viewer { view, undo, redo, line, col, goal, dirty, hl, visual, editing, editable, .. } =
            &mut self.popup
        {
            push_viewer_undo(undo, redo, &view.lines, *line, *col);
            let lines = &mut view.lines;
            let last = lines.len().saturating_sub(1);
            let (sl, sc) = (start.0.min(last), start.1);
            let (el, ec) = (end.0.min(last), end.1);
            if sl == el {
                let chs: Vec<char> = lines[sl].chars().collect();
                let sc = sc.min(chs.len());
                let ec = ec.min(chs.len());
                lines[sl] = chs[..sc].iter().chain(chs[ec..].iter()).collect();
            } else {
                let head: String = lines[sl].chars().take(sc).collect();
                let tail: String = lines[el].chars().skip(ec).collect();
                lines[sl] = head + &tail;
                lines.drain(sl + 1..=el);
            }
            if lines.is_empty() {
                lines.push(String::new());
            }
            (*line, *col, *goal) = (sl, sc, sc);
            *dirty = true;
            hl.clear();
            *visual = None;
            // Straight back to taking text — there is no other state here.
            *editing = *editable;
        }
    }

    /// The keys notepad style adds to the editor: selection with Shift, word
    /// steps with Ctrl, and a selection that the next keystroke replaces.
    ///
    /// Returns whether the key was dealt with. Everything it declines falls
    /// through to the shared editor below, which is where typing, Enter,
    /// Backspace and the plain arrows already live — those mean the same thing
    /// in both grammars and are not duplicated here.
    pub(super) fn notepad_editor_key(&mut self, key: KeyEvent) -> Result<bool> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);

        // No Ctrl+W. Everywhere this grammar borrows its keys from, Ctrl+W
        // closes the *window* — and on Windows the terminal takes it before
        // cian ever sees it, so the binding would have been both a surprise
        // and an unreliable one. Esc three times is the way out, the ✕ is the
        // mouse's, and the panel's menu holds Save and "Close without saving".
        //
        // Ctrl+F is find, the name it has outside vi. `/` is a character here.
        if ctrl && matches!(key.code, KeyCode::Char('f') | KeyCode::Char('F')) {
            if let Popup::Viewer { find_input, .. } = &mut self.popup {
                *find_input = Some(String::new());
            }
            return Ok(true);
        }

        // A keystroke that produces text replaces what is selected, which is
        // what every editor outside vi does and what makes select-then-type
        // work at all. Done before the key is handled, so the shared editor
        // below then acts on a buffer with the selection already gone.
        let types_over = matches!(
            key.code,
            KeyCode::Char(_) | KeyCode::Enter | KeyCode::Tab | KeyCode::Backspace | KeyCode::Delete
        ) && !ctrl;
        self.notepad_undo_point(key, types_over);

        if types_over && matches!(self.popup, Popup::Viewer { visual: Some(_), .. }) {
            self.delete_viewer_selection();
            // Backspace and Delete have now done their whole job: what they
            // were asked to remove is gone. Letting them through as well would
            // eat a second character, the one that moved under the caret.
            if matches!(key.code, KeyCode::Backspace | KeyCode::Delete) {
                return Ok(true);
            }
        }
        Ok(self.notepad_motion_key(key))
    }

    /// notepad の方式で、取り消しの区切りを記録する。続けて入力した字は1回の取り消しにまとめる。
    /// 字のほかの入力は、それぞれ1回の取り消しにする。notepad の方式には挿入を始めるキーが無いためである。
    fn notepad_undo_point(&mut self, key: KeyEvent, types_over: bool) {
        if !types_over {
            // 移動・選択・保存で、続けて入力した字のまとまりを終える。
            self.notepad_typing = false;
            return;
        }
        let plain = matches!(key.code, KeyCode::Char(_));
        let selected = matches!(self.popup, Popup::Viewer { visual: Some(_), .. });
        // 選択を置き換える場合は、選択の削除が取り消しを記録するため、入力の側では記録しない。
        if !selected && (!plain || !self.notepad_typing) {
            if let Popup::Viewer { view, undo, redo, line, col, .. } = &mut self.popup {
                push_viewer_undo(undo, redo, &view.lines, *line, *col);
            }
        }
        self.notepad_typing = plain;
    }

    /// notepad の方式で、Shift と移動のキーで選択し、Ctrl と左右の矢印で単語単位に移る。処理を終えた場合に true を返す。
    fn notepad_motion_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let motion = matches!(
            key.code,
            KeyCode::Left
                | KeyCode::Right
                | KeyCode::Up
                | KeyCode::Down
                | KeyCode::Home
                | KeyCode::End
                | KeyCode::PageUp
                | KeyCode::PageDown
        );
        if !motion {
            return false;
        }
        if shift {
            // Alt も押した場合は矩形で選択する。始点は、同じ種類の選択が続く間は動かさない。
            let want = if alt { ViewVisual::Block } else { ViewVisual::Char };
            let restart = !matches!(
                &self.popup,
                Popup::Viewer { visual: Some(v), .. } if *v == want
            );
            if restart {
                if let Popup::Viewer { visual, anchor, line, col, .. } = &mut self.popup {
                    *anchor = (*line, *col);
                    *visual = Some(want);
                }
            }
        } else if let Popup::Viewer { visual, .. } = &mut self.popup {
            // Shift を押さずに移ると、選択を外す。
            *visual = None;
        }
        // Ctrl と左右の矢印は単語単位に移る。ほかの移動は共通の編集の処理が行う。
        if ctrl && matches!(key.code, KeyCode::Left | KeyCode::Right) {
            let forward = key.code == KeyCode::Right;
            self.notepad_word_step(forward);
            return true;
        }
        false
    }

    /// Move the caret one word left or right, the way Ctrl+arrow does outside
    /// vi: to the far side of the run of word characters next to the caret,
    /// skipping the whitespace in between, stopping at the ends of the line.
    pub(super) fn notepad_word_step(&mut self, forward: bool) {
        let body_h = (self.viewer_rect.height as usize).max(1).saturating_sub(1).max(1);
        if let Popup::Viewer { view, line, col, goal, scroll, .. } = &mut self.popup {
            let chars: Vec<char> = view.lines.get(*line).map(|l| l.chars().collect()).unwrap_or_default();
            let word = |c: char| c.is_alphanumeric() || c == '_';
            if forward {
                let mut i = *col;
                while i < chars.len() && !word(chars[i]) {
                    i += 1;
                }
                while i < chars.len() && word(chars[i]) {
                    i += 1;
                }
                if i == *col && *line + 1 < view.lines.len() {
                    // Already at the end: over the line break, as Ctrl+Right
                    // does rather than stopping dead.
                    *line += 1;
                    *col = 0;
                } else {
                    *col = i;
                }
            } else {
                let mut i = *col;
                while i > 0 && !word(chars[i - 1]) {
                    i -= 1;
                }
                while i > 0 && word(chars[i - 1]) {
                    i -= 1;
                }
                if i == *col && *line > 0 {
                    *line -= 1;
                    *col = view.lines[*line].chars().count();
                } else {
                    *col = i;
                }
            }
            *goal = *col;
            clamp_scroll(*line, scroll, body_h);
        }
    }

    /// Bring an open panel into line with the current [`EditStyle`].
    ///
    /// Notepad has no mode to be out of: an editable file is always taking
    /// text, which is the whole of what "not modal" means here. Vim starts
    /// where vi starts — reading, waiting for `i`.
    ///
    /// Called when a file opens and when the switch is flipped, because
    /// flipping it while a file is open is exactly when people reach for it:
    /// the editor is not behaving the way their hands expect, and the fix has
    /// to apply to the file in front of them rather than to the next one.
    ///
    /// The hex editor answers to neither grammar — it types hex digits into
    /// fixed offsets — so it is left alone.
    pub(crate) fn sync_edit_style(&mut self) {
        let notepad = self.edit_style == crate::EditStyle::Notepad;
        if let Popup::Viewer { editing, editable, replacing, view, .. } = &mut self.popup {
            if view.kind == cian_core::viewer::ViewKind::Binary {
                return;
            }
            if notepad {
                // A file that cannot be written stays being read: there is
                // nothing to type into it whatever the grammar.
                *editing = *editable;
            } else {
                *editing = false;
                *replacing = false;
            }
        }
    }

    /// Whether the editor is answering to notepad keys right now.
    ///
    /// The panel has to be what is open for the question to mean anything —
    /// the style is a property of the person, the behaviour is a property of
    /// the person *and* a file being in front of them.
    pub(crate) fn notepad_keys(&self) -> bool {
        self.edit_style == crate::EditStyle::Notepad
            && matches!(
                &self.popup,
                Popup::Viewer { view, .. }
                    if view.kind != cian_core::viewer::ViewKind::Binary
            )
    }

    /// Whether one of the panel's prompts is taking text: the `/` search, the
    /// `:` command line, the text for a rectangular edit, the replace bar, or
    /// the confirm-each-one walk.
    ///
    /// Deliberately *not* `editing`. The seven keys every editor shares — copy,
    /// cut, paste, undo, redo, select-all, replace — are meant to reach the file
    /// while it is being typed into; that is the point of the block that checks
    /// this. Inside a prompt they are not: the text being typed there belongs to
    /// the prompt, and a paste that lands in the file behind it is an edit
    /// nobody asked for and a surprise to undo.
    pub(crate) fn viewer_prompt_is_open(&self) -> bool {
        matches!(
            &self.popup,
            Popup::Viewer { find_input, sub_input, block_input, replace, sub_walk, .. }
                if find_input.is_some()
                    || sub_input.is_some()
                    || block_input.is_some()
                    || replace.is_some()
                    || sub_walk.is_some()
        )
    }

    pub(super) fn handle_viewer_key_inner(&mut self, key: KeyEvent) -> Result<()> {
        if self.viewer_prompt_key(key)? {
            return Ok(());
        }
        if self.viewer_editor_route(key)? {
            return Ok(());
        }
        if self.viewer_prefix_key(key) {
            return Ok(());
        }
        if self.viewer_window_command_key(key) || self.viewer_search_key(key) {
            return Ok(());
        }
        self.viewer_motion_key(key);
        Ok(())
    }

    /// 入力欄・置換バー・確認つき置換が開いている間のキーを処理し、処理した場合に true を返す。
    fn viewer_prompt_key(&mut self, key: KeyEvent) -> Result<bool> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // `r` の後の1字は、コマンドではなく置き換える字として読む。
        if let Some(n) = self.vim_replace.take() {
            self.viewer_replace_chars(key, n);
            return Ok(true);
        }
        if matches!(self.popup, Popup::Viewer { replace: Some(_), .. }) {
            self.replace_bar_key(key)?;
            return Ok(true);
        }
        if matches!(self.popup, Popup::Viewer { find_input: Some(_), .. }) {
            self.viewer_find_input_key(key);
            return Ok(true);
        }
        // Ctrl+S は挿入モードに入らずに保存する。
        if ctrl && matches!(key.code, KeyCode::Char('s') | KeyCode::Char('S'))
            && matches!(self.popup, Popup::Viewer { editable: true, .. })
        {
            self.save_viewer_file();
            return Ok(true);
        }
        if self.viewer_ctrl_edit_key(key) {
            return Ok(true);
        }
        if matches!(self.popup, Popup::Viewer { block_input: Some(_), .. }) {
            self.viewer_block_input_key(key);
            return Ok(true);
        }
        if matches!(self.popup, Popup::Viewer { sub_walk: Some(_), .. }) {
            self.sub_walk_key(key)?;
            return Ok(true);
        }
        if matches!(self.popup, Popup::Viewer { sub_input: Some(_), .. }) {
            self.viewer_sub_input_key(key);
            return Ok(true);
        }
        Ok(false)
    }

    /// `r` に続けて打った字で、カーソルから回数分の字を置き換える。
    fn viewer_replace_chars(&mut self, key: KeyEvent, n: usize) {
        let KeyCode::Char(c) = key.code else { return };
        if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
            return;
        }
        if let Popup::Viewer { view, undo, redo, line, col, dirty, hl, .. } = &mut self.popup {
            let mut chs: Vec<char> = view.lines[*line].chars().collect();
            // 行末を越える場合は何も置き換えない。vi が半端な置き換えを断るためである。
            if *col + n <= chs.len() {
                push_viewer_undo(undo, redo, &view.lines, *line, *col);
                for ch in chs.iter_mut().skip(*col).take(n) {
                    *ch = c;
                }
                view.lines[*line] = chs.into_iter().collect();
                *col += n - 1;
                *dirty = true;
                hl.clear();
            }
        }
    }

    /// `/` の検索欄に字を入力し、Enter で検索を実行する。
    fn viewer_find_input_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                if let Popup::Viewer { find_input, .. } = &mut self.popup {
                    *find_input = None;
                }
            }
            KeyCode::Enter => {
                let q = if let Popup::Viewer { find_input, .. } = &mut self.popup {
                    find_input.take().unwrap_or_default()
                } else {
                    String::new()
                };
                if !q.is_empty() {
                    // `/re/` の書き間違いは、入力した場でエラーとして表示する。
                    if let Err(e) = cian_core::search::Matcher::parse(&q) {
                        self.message = Some(e);
                        return;
                    }
                    if let Popup::Viewer { find_query, .. } = &mut self.popup {
                        *find_query = Some(q);
                    }
                    self.viewer_search_jump(true);
                }
            }
            KeyCode::Backspace => {
                if let Popup::Viewer { find_input: Some(s), .. } = &mut self.popup {
                    s.pop();
                }
            }
            KeyCode::Char(c) if !ctrl => {
                if let Popup::Viewer { find_input: Some(s), .. } = &mut self.popup {
                    s.push(c);
                }
            }
            _ => {}
        }
    }

    /// コピー・切り取り・貼り付け・取り消し・やり直し・全選択・置換の Ctrl キーを処理する。
    /// 入力欄が開いている間と16進表示では処理しない。入力中の字がファイルへ入るのを防ぐためである。
    fn viewer_ctrl_edit_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if !ctrl
            || self.viewer_prompt_is_open()
            || !matches!(
                &self.popup,
                Popup::Viewer { view, .. } if view.kind == cian_core::viewer::ViewKind::Text
            )
        {
            return false;
        }
        match key.code {
            KeyCode::Char('c') | KeyCode::Char('C') => self.viewer_clip_copy(false),
            KeyCode::Char('x') | KeyCode::Char('X') => self.viewer_clip_copy(true),
            KeyCode::Char('v') | KeyCode::Char('V') => {
                if matches!(self.popup, Popup::Viewer { editable: true, .. }) {
                    self.paste_into_viewer(false);
                } else {
                    self.message = Some(
                        tr(self.lang, "this file cannot be edited", "このファイルは編集できません")
                            .into(),
                    );
                }
            }
            KeyCode::Char('z') | KeyCode::Char('Z') => self.viewer_undo(),
            // Ctrl+R は vim のやり直し、Ctrl+Y はほかのエディタのやり直しである。
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Char('r') | KeyCode::Char('R') => {
                self.viewer_redo()
            }
            KeyCode::Char('a') | KeyCode::Char('A') => self.mark_all(),
            KeyCode::Char('h') | KeyCode::Char('H') => self.start_replace_bar(),
            _ => return false,
        }
        true
    }

    /// 矩形の編集で入れる文字を入力し、Enter で矩形へ反映する。
    fn viewer_block_input_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                if let Popup::Viewer { block_input, .. } = &mut self.popup {
                    *block_input = None;
                }
            }
            KeyCode::Enter => self.finish_block_edit(),
            KeyCode::Backspace => {
                if let Popup::Viewer { block_input: Some(b), .. } = &mut self.popup {
                    b.text.pop();
                }
            }
            KeyCode::Char(c) if !ctrl => {
                if let Popup::Viewer { block_input: Some(b), .. } = &mut self.popup {
                    b.text.push(c);
                }
            }
            _ => {}
        }
    }

    /// `:` のコマンド欄に字を入力し、Enter でコマンドを実行する。
    fn viewer_sub_input_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => {
                if let Popup::Viewer { sub_input, .. } = &mut self.popup {
                    *sub_input = None;
                }
            }
            KeyCode::Enter => {
                let cmd = if let Popup::Viewer { sub_input, .. } = &mut self.popup {
                    sub_input.take().unwrap_or_default()
                } else {
                    String::new()
                };
                self.run_substitute(&cmd);
            }
            KeyCode::Backspace => {
                if let Popup::Viewer { sub_input: Some(s), .. } = &mut self.popup {
                    s.pop();
                }
            }
            KeyCode::Char(c) if !ctrl => {
                if let Popup::Viewer { sub_input: Some(s), .. } = &mut self.popup {
                    s.push(c);
                }
            }
            _ => {}
        }
    }

    /// `:` でコマンド欄を開き、編集中のキーをエディタへ渡す。処理した場合に true を返す。
    fn viewer_editor_route(&mut self, key: KeyEvent) -> Result<bool> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        // 文字を入力している間の `:` は文字として扱う。16進の編集では `:` を入力しないため、コマンド欄を開く。
        let typing_text = matches!(
            &self.popup,
            Popup::Viewer { editing: true, view, .. }
                if view.kind != cian_core::viewer::ViewKind::Binary
        );
        if !ctrl && !alt && !typing_text && key.code == KeyCode::Char(':')
            && matches!(self.popup, Popup::Viewer { .. })
        {
            if let Popup::Viewer { sub_input, .. } = &mut self.popup {
                *sub_input = Some(String::new());
            }
            return Ok(true);
        }
        // 編集中も F キーと Shift+Enter はパネルの操作として通す。エディタはどちらも使わないためである。
        let window_key =
            matches!(key.code, KeyCode::F(_)) || (key.code == KeyCode::Enter && shift);
        if !window_key && matches!(self.popup, Popup::Viewer { editing: true, .. }) {
            self.handle_editor_key(key)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// 2打で1つのコマンドになるキーと、編集の開始と、印のキーを処理する。処理した場合に true を返す。
    fn viewer_prefix_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if self.viewer_zz_key(key) || self.viewer_diff_step_key(key) {
            return true;
        }
        // F12 はパネルのあるペインを拡大する。拡大の動きは省いて、すぐに描き直す。
        if matches!(key.code, KeyCode::F(12)) && self.viewer_dock.is_some() {
            self.toggle_zoom();
            self.finish_anim();
            self.full_clear = true;
            return true;
        }
        if self.viewer_focus_key(key) {
            return true;
        }
        // 印の `ma` は文法より先に見る。文法が `a` をテキストオブジェクトとして読むためである。
        if self.viewer_mark_key(key) {
            return true;
        }
        if ctrl && matches!(key.code, KeyCode::Char('o') | KeyCode::Char('i')) {
            self.viewer_jump_list(key.code == KeyCode::Char('o'));
            return true;
        }
        if !ctrl && !alt && key.code == KeyCode::Char('.')
            && matches!(self.popup, Popup::Viewer { editing: false, .. })
        {
            self.viewer_repeat_change();
            return true;
        }
        // vi の文法は `i` より先に見る。演算子の後の `i` はテキストオブジェクトの始まりのためである。
        if self.viewer_vim_key(key) || self.viewer_enter_editor(key) {
            return true;
        }
        // Space はカーソル位置の折りたたみを切り替える。
        if !ctrl && !alt && key.code == KeyCode::Char(' ')
            && matches!(self.popup, Popup::Viewer { editing: false, sub_walk: None, .. })
        {
            self.toggle_viewer_fold(None);
            return true;
        }
        self.viewer_g_prefix(key) || self.viewer_z_prefix(key)
    }

    /// `ZZ` で保存して閉じ、`ZQ` で保存せずに閉じる。
    fn viewer_zz_key(&mut self, key: KeyEvent) -> bool {
        let KeyCode::Char(c @ ('Z' | 'Q')) = key.code else { return false };
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return false;
        }
        let armed = matches!(self.popup, Popup::Viewer { pending: Some('Z'), .. });
        if !armed {
            if c == 'Z' {
                if let Popup::Viewer { pending, .. } = &mut self.popup {
                    *pending = Some('Z');
                }
                return true;
            }
            // 単独の `Q` は扱わず、後の処理へ渡す。
            return false;
        }
        if let Popup::Viewer { pending, .. } = &mut self.popup {
            *pending = None;
        }
        if c == 'Z' {
            self.save_viewer_file();
            // 保存に失敗した場合は閉じない。閉じると編集の内容と失敗の通知が消えるためである。
            if !matches!(self.popup, Popup::Viewer { dirty: true, .. }) {
                self.close_viewer_file();
            }
        } else {
            self.close_viewer_file();
        }
        true
    }

    /// 比較中の `]c` と `[c` で、次と前の差分へ移る。
    fn viewer_diff_step_key(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            || key.code != KeyCode::Char('c')
            || self.viewer_diff.is_none()
        {
            return false;
        }
        let armed = match &self.popup {
            Popup::Viewer { pending: Some(p), .. } if matches!(p, ']' | '[') => Some(*p),
            _ => None,
        };
        let Some(p) = armed else { return false };
        if let Popup::Viewer { pending, .. } = &mut self.popup {
            *pending = None;
        }
        self.viewer_diff_step(p == ']');
        true
    }

    /// 読んでいる間の Shift+H / Shift+L / Shift+J で、左右のペインと端末へ移る。
    /// 大文字かどうかで判定する。ウィンドウ版は字の Shift の情報を外して送るためである。
    fn viewer_focus_key(&mut self, key: KeyEvent) -> bool {
        // 入力途中の `g` や回数がある間は移らない。`gJ` の `J` はファイルの結合に使うためである。
        let reading = matches!(
            self.popup,
            Popup::Viewer {
                editing: false,
                visual: None,
                find_input: None,
                sub_input: None,
                pending: None,
                count: None,
                ..
            }
        );
        if self.viewer_dock.is_none() || self.viewer_split.is_some() || !reading {
            return false;
        }
        let to = match key.code {
            KeyCode::Char('H') => FocusedPane::Left,
            KeyCode::Char('L') => FocusedPane::Right,
            KeyCode::Char('J') => FocusedPane::Shell,
            _ => return false,
        };
        self.focus(to);
        true
    }

    /// 編集できるテキストで `i` を押下した場合に、エディタを開始する。
    /// Markdown のプレビュー中は、元のテキストの表示へ戻してから開始する。
    fn viewer_enter_editor(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            || key.code != KeyCode::Char('i')
            || !matches!(self.popup, Popup::Viewer { editable: true, .. })
        {
            return false;
        }
        let mut binary = false;
        if let Popup::Viewer { preview, editing, line, col, scroll, visual, view, undo, redo, .. } =
            &mut self.popup
        {
            if *preview {
                *preview = false;
                (*line, *col, *scroll, *visual) = (0, 0, 0, None);
            }
            binary = view.kind == cian_core::viewer::ViewKind::Binary;
            if binary {
                // 16進の編集では、`col` に半バイトの位置を入れる。
                *col = 0;
            } else {
                // 1回の挿入を、取り消しの1単位にする。
                push_viewer_undo(undo, redo, &view.lines, *line, *col);
            }
            *editing = true;
        }
        if binary {
            self.message = Some(tr(
                self.lang,
                "hex edit. 0-9a-f overwrites, Ctrl+S saves (.bak kept), Esc leaves",
                "hex編集。0-9a-f で上書き、Ctrl+S 保存（.bak を残す）、Esc で終了",
            ).into());
        } else {
            self.entered_editing_message();
        }
        true
    }

    /// `g` を前置きとして受け、`gg`・`gJ`・`ge`・`gE` を実行する。処理した場合に true を返す。
    fn viewer_g_prefix(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            || !matches!(self.popup, Popup::Viewer { editing: false, sub_walk: None, .. })
        {
            return false;
        }
        let armed_g = matches!(self.popup, Popup::Viewer { pending: Some('g'), .. });
        if armed_g {
            if let Popup::Viewer { pending, .. } = &mut self.popup {
                *pending = None;
            }
            match key.code {
                KeyCode::Char('g') => self.viewer_goto_counted_line(),
                KeyCode::Char('J') => self.viewer_join(false),
                KeyCode::Char(k @ ('e' | 'E')) => self.viewer_word_end_back(k == 'E'),
                // `g` の後のほかの字は、vi と同じく何もしない。
                _ => {}
            }
            return true;
        }
        if key.code == KeyCode::Char('g')
            && !matches!(self.popup, Popup::Viewer { pending: Some(_), .. })
        {
            if let Popup::Viewer { pending, .. } = &mut self.popup {
                *pending = Some('g');
            }
            return true;
        }
        false
    }

    /// `gg` で先頭の行へ、`5gg` で5行目へ移る。
    fn viewer_goto_counted_line(&mut self) {
        let n = match &mut self.popup {
            Popup::Viewer { count, .. } => count.take(),
            _ => None,
        };
        if let Popup::Viewer { line, col, goal, view, .. } = &mut self.popup {
            *line = n
                .map(|c| c.saturating_sub(1))
                .unwrap_or(0)
                .min(view.lines.len().saturating_sub(1));
            (*col, *goal) = (0, 0);
        }
        self.scroll_viewer_to_cursor();
    }

    /// `ge` と `gE` で、前の語の末尾へ戻る。
    fn viewer_word_end_back(&mut self, big: bool) {
        if let Popup::Viewer { view, line, col, goal, .. } = &mut self.popup {
            let (bl, bc) = crate::util::viewer_word_back_big(&view.lines, *line, *col, big);
            let (el, ec) = if (bl, bc) == (*line, *col) {
                (*line, *col)
            } else {
                // 前の語の先頭から、さらに1語戻った位置を求める。
                crate::util::viewer_word_back_big(&view.lines, bl, bc, big)
            };
            let (nl, nc) = crate::util::viewer_word_end_big(&view.lines, el, ec, big);
            if (nl, nc) < (*line, *col) {
                (*line, *col, *goal) = (nl, nc, nc);
            } else {
                (*line, *col, *goal) = (bl, bc, bc);
            }
        }
    }

    /// `z` を前置きとして受け、表示位置の調整と折りたたみを実行する。処理した場合に true を返す。
    fn viewer_z_prefix(&mut self, key: KeyEvent) -> bool {
        let KeyCode::Char(c @ ('z' | 'a' | 'A' | 'R' | 'M' | 't' | 'b')) = key.code else {
            return false;
        };
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return false;
        }
        let armed = matches!(self.popup, Popup::Viewer { pending: Some('z'), .. });
        if c == 'z' && !armed {
            if let Popup::Viewer { pending, .. } = &mut self.popup {
                *pending = Some('z');
            }
            return true;
        }
        if !armed {
            return false;
        }
        if let Popup::Viewer { pending, .. } = &mut self.popup {
            *pending = None;
        }
        match c {
            // zz / zt / zb は、カーソルを動かさずにカーソル行を中央・上端・下端へ表示する。
            'z' | 't' | 'b' => {
                let body = (self.viewer_rect.height as usize).max(1);
                if let Popup::Viewer { scroll, line, .. } = &mut self.popup {
                    *scroll = match c {
                        't' => *line,
                        'b' => line.saturating_sub(body.saturating_sub(1)),
                        _ => line.saturating_sub(body / 2),
                    };
                }
            }
            'a' => self.toggle_viewer_fold(None),
            // `zA` は、開いた折りたたみが1つでもあればすべて閉じ、無ければすべて開く。
            'A' => {
                let any_open = if let Popup::Viewer { shape, view, .. } = &self.popup {
                    match shape.as_deref() {
                        Some(sh) => sh
                            .items
                            .iter()
                            .filter(|i| sh.extent_at(i.line, view.lines.len()).is_some())
                            .any(|i| !sh.folds.contains(&i.line)),
                        None => false,
                    }
                } else {
                    false
                };
                self.fold_all(any_open);
            }
            'R' => self.fold_all(false),
            'M' => self.fold_all(true),
            _ => {}
        }
        true
    }

    /// 分割・ファイルの切り替え・見出しの移動・編集の演算子・メニュー・貼り付けのキーを処理する。
    fn viewer_window_command_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        // 分割は、端末のパネルと同じ Shift+F8 / F9 / F10 で操作する。
        if shift && matches!(key.code, KeyCode::F(8) | KeyCode::F(9) | KeyCode::F(10)) {
            match key.code {
                KeyCode::F(8) => self.split_viewer(true),
                KeyCode::F(9) => self.split_viewer(false),
                _ => self.close_viewer_split(),
            }
            return true;
        }
        if self.viewer_split.is_some()
            && matches!(key.code, KeyCode::Char('H') | KeyCode::Char('L'))
        {
            let want = key.code == KeyCode::Char('L');
            if self.viewer_split_focus != want {
                self.swap_viewer_split();
            }
            return true;
        }
        if matches!(key.code, KeyCode::F(2)) {
            self.viewer_switch_tab(!shift);
            return true;
        }
        // `]]` と `[[` は、編集の演算子より先に見る。演算子が1打目の括弧を消すためである。
        if self.viewer_outline_step_key(key) || self.viewer_edit_operator(key) {
            return true;
        }
        if key.code == KeyCode::Enter && shift {
            let (c, r) = (self.viewer_rect.x + 4, self.viewer_rect.y + 2);
            self.open_viewer_menu(c, r);
            return true;
        }
        if !ctrl && key.code == KeyCode::Char('y')
            && matches!(self.popup, Popup::Viewer { visual: Some(_), .. })
        {
            self.copy_viewer_selection();
            return true;
        }
        // `p` はカーソルの後へ、`P` はカーソルの前へ貼り付ける。
        if !ctrl && !alt && matches!(key.code, KeyCode::Char('p') | KeyCode::Char('P'))
            && matches!(self.popup, Popup::Viewer { editable: true, editing: false, .. })
        {
            self.paste_into_viewer(key.code == KeyCode::Char('P'));
            return true;
        }
        if ctrl && key.code == KeyCode::Char('e') {
            self.toggle_markdown_preview();
            return true;
        }
        if false {
            self.open_mermaid_in_browser();
            return true;
        }
        // `=` は分割した左右を比較する。比較中も両方を編集できる。
        if !ctrl && !alt && key.code == KeyCode::Char('=') {
            self.toggle_viewer_diff();
            return true;
        }
        false
    }

    /// `]]` と `[[` で、アウトラインの次と前の項目へ移る。
    fn viewer_outline_step_key(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            || !matches!(key.code, KeyCode::Char(']') | KeyCode::Char('['))
        {
            return false;
        }
        let c = if key.code == KeyCode::Char(']') { ']' } else { '[' };
        let mut empty = false;
        if let Popup::Viewer { pending, shape, line, col, goal, md_map, view, .. } = &mut self.popup {
            if *pending == Some(c) {
                *pending = None;
                let items = shape.as_deref().map(|s| s.items.as_slice()).unwrap_or(&[]);
                // 比べるのはファイルの行番号で、移る先は画面の行番号である。
                let here = crate::render::src_line(md_map, *line);
                if items.is_empty() {
                    empty = true;
                } else if let Some(t) = if c == ']' {
                    items.iter().find(|i| i.line > here).map(|i| i.line)
                } else {
                    items.iter().rev().find(|i| i.line < here).map(|i| i.line)
                } {
                    *line = crate::render::disp_line(md_map, &view.lines, t);
                    *col = 0;
                    *goal = 0;
                }
            } else {
                *pending = Some(c);
            }
        }
        if empty {
            self.message = Some(tr(self.lang,
                "no outline for this kind of file",
                "この種類のファイルにはアウトラインがありません").into());
        }
        true
    }

    /// 一覧・検索・入力途中のコマンドの取り消し・回数のキーを処理する。処理した場合に true を返す。
    fn viewer_search_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        if !ctrl && !alt && key.code == KeyCode::Char('?') {
            self.open_viewer_key_report();
            return true;
        }
        if !ctrl && key.code == KeyCode::Char('/') {
            if let Popup::Viewer { find_input, .. } = &mut self.popup {
                *find_input = Some(String::new());
            }
            return true;
        }
        // Ctrl+n / Ctrl+N は、検索結果の一覧へ戻らずに次と前の該当箇所を表示する。
        if ctrl && matches!(key.code, KeyCode::Char('n') | KeyCode::Char('N')) {
            self.viewer_grep_step(key.code == KeyCode::Char('n') && !shift);
            return true;
        }
        if !ctrl && matches!(key.code, KeyCode::Char('n') | KeyCode::Char('N')) {
            self.viewer_search_jump(key.code == KeyCode::Char('n'));
            return true;
        }
        // Esc は、入力途中の回数と前置きを先に取り消す。
        if key.code == KeyCode::Esc {
            if let Popup::Viewer { count, pending, .. } = &mut self.popup {
                if count.is_some() || pending.is_some() {
                    *count = None;
                    *pending = None;
                    return true;
                }
            }
        }
        if !ctrl && !alt && matches!(key.code, KeyCode::Char('*') | KeyCode::Char('#')) {
            self.viewer_search_word(key.code == KeyCode::Char('*'));
            return true;
        }
        // 行への移動と検索の前に、戻る先として今の位置を記録する。
        if !ctrl && !alt
            && matches!(key.code, KeyCode::Char('G') | KeyCode::Char('n') | KeyCode::Char('N'))
            && matches!(self.popup, Popup::Viewer { editing: false, .. })
        {
            self.viewer_note_jump();
        }
        // 数字は次の移動の回数として溜める（vim の `42G`）。
        if !ctrl {
            if let KeyCode::Char(c @ '0'..='9') = key.code {
                if let Popup::Viewer { count, .. } = &mut self.popup {
                    if c != '0' || count.is_some() {
                        let d = c as usize - '0' as usize;
                        *count = Some(count.unwrap_or(0).saturating_mul(10) + d);
                        return true;
                    }
                }
            }
        }
        false
    }

    /// ビューアのキーの一覧を、スクロールできる報告として表示する。Esc で元のファイルへ戻る。
    fn open_viewer_key_report(&mut self) {
        let lines = crate::viewer_manual_lines(self.lang);
        let back = std::mem::replace(&mut self.popup, Popup::None);
        self.open_popup(Popup::Report {
            title: tr(self.lang, " the viewer ", " ビューア ").to_string(),
            lines,
            scroll: 0,
            back: Box::new(back),
        });
    }

    /// `*` と `#` で、カーソル位置の語を字のまま前と後ろへ検索する。
    fn viewer_search_word(&mut self, forward: bool) {
        let word = if let Popup::Viewer { view, line, col, .. } = &self.popup {
            crate::util::word_under_cursor(view.lines.get(*line).map(String::as_str).unwrap_or(""), *col)
        } else {
            None
        };
        match word {
            Some(w) => {
                if let Popup::Viewer { find_query, .. } = &mut self.popup {
                    *find_query = Some(w);
                }
                self.viewer_search_jump(forward);
            }
            None => {
                self.message =
                    Some(tr(self.lang, "no word under the cursor", "カーソル位置に語がありません").into())
            }
        }
    }

    /// 読む間のキーで、選択の開始とカーソルの移動を行い、カーソルを画面の中に保つ。
    fn viewer_motion_key(&mut self, key: KeyEvent) {
        let body_h = (self.viewer_rect.height as usize).max(1);
        let (handled, cnt, say_how_to_close) = self.viewer_selection_key(key);
        if !handled && !self.viewer_vertical_motion(key, cnt, body_h) {
            self.viewer_horizontal_motion(key, cnt);
        }
        if let Popup::Viewer { view, scroll, line, .. } = &mut self.popup {
            let n = view.lines.len();
            *line = (*line).min(n.saturating_sub(1));
            clamp_scroll(*line, scroll, body_h);
            *scroll = (*scroll).min(n.saturating_sub(body_h));
        }
        if say_how_to_close {
            self.viewer_way_out(3);
        }
    }

    /// 回数を取り出し、選択の開始・解除と Esc を処理する。
    /// 返す値は、処理したかどうか・回数・閉じ方を通知するかどうかである。
    fn viewer_selection_key(&mut self, key: KeyEvent) -> (bool, Option<usize>, bool) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let Popup::Viewer { line, col, goal, visual, anchor, count, find_query, block_eol, .. } =
            &mut self.popup
        else {
            return (true, None, false);
        };
        let cnt = count.take();
        // 新しい矩形は、`$` を押下するまで列で区切る。
        *block_eol = false;
        let start_visual = |mode: ViewVisual, visual: &mut Option<ViewVisual>, anchor: &mut (usize, usize), line: usize, col: usize| {
            if *visual == Some(mode) {
                *visual = None;
            } else {
                if visual.is_none() {
                    *anchor = (line, col);
                }
                *visual = Some(mode);
            }
        };
        // Alt と矢印で矩形の選択、Shift と矢印で字の選択を、カーソルの位置から始める。
        let is_arrow = matches!(
            key.code,
            KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down
                | KeyCode::Home | KeyCode::End | KeyCode::PageUp | KeyCode::PageDown
        );
        if is_arrow {
            if alt {
                if visual.is_none() {
                    *anchor = (*line, *col);
                }
                *visual = Some(ViewVisual::Block);
            } else if shift && visual.is_none() {
                *anchor = (*line, *col);
                *visual = Some(ViewVisual::Char);
            }
        }
        let mut say_how_to_close = false;
        match (ctrl, key.code) {
            // Esc は選択と検索の強調を1段ずつ外し、ファイルは閉じない。閉じるのは `:q` である。
            (false, KeyCode::Esc) => {
                if visual.is_some() {
                    *visual = None;
                } else if find_query.is_some() {
                    *find_query = None;
                } else {
                    say_how_to_close = true;
                }
            }
            (false, KeyCode::Backspace) => say_how_to_close = true,
            // Alt+v と Ctrl+Q は矩形の選択を始める。Ctrl+V は貼り付けに使うためである。
            (false, KeyCode::Char('v')) if alt => {
                start_visual(ViewVisual::Block, visual, anchor, *line, *col)
            }
            (false, KeyCode::Char('v')) => start_visual(ViewVisual::Char, visual, anchor, *line, *col),
            (false, KeyCode::Char('V')) => start_visual(ViewVisual::Line, visual, anchor, *line, *col),
            (true, KeyCode::Char('q')) => {
                start_visual(ViewVisual::Block, visual, anchor, *line, *col)
            }
            // `o` は選択の起点とカーソルを入れ替える。
            (false, KeyCode::Char('o')) if visual.is_some() => {
                let a = *anchor;
                *anchor = (*line, *col);
                *line = a.0;
                *col = a.1;
                *goal = *col;
            }
            _ => return (false, cnt, false),
        }
        (true, cnt, say_how_to_close)
    }

    /// 縦の移動を、回数の分だけ行う。縦の移動では目標の列を保つ。処理した場合に true を返す。
    fn viewer_vertical_motion(&mut self, key: KeyEvent, cnt: Option<usize>, body_h: usize) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let half = (body_h / 2).max(1);
        let Popup::Viewer { view, line, col, goal, .. } = &mut self.popup else { return true };
        let times = cnt.unwrap_or(1).max(1);
        let last = view.lines.len().saturating_sub(1);
        // 指定の行へ移り、目標の列（行の長さで切り詰める）に置く。
        let to_line = |ln: usize, line: &mut usize, col: &mut usize, goal: usize| {
            *line = ln.min(last);
            let len = vlen(view, *line);
            *col = if goal == usize::MAX { len } else { goal.min(len) };
        };
        match (ctrl, key.code) {
            (false, KeyCode::Char('j')) | (_, KeyCode::Down) => to_line(*line + times, line, col, *goal),
            (false, KeyCode::Char('k')) | (_, KeyCode::Up) => to_line(line.saturating_sub(times), line, col, *goal),
            (false, KeyCode::Char('d')) | (true, KeyCode::Char('d')) | (_, KeyCode::PageDown) => {
                to_line(*line + half * times, line, col, *goal)
            }
            (false, KeyCode::Char('u')) | (true, KeyCode::Char('u')) | (_, KeyCode::PageUp) => {
                to_line(line.saturating_sub(half * times), line, col, *goal)
            }
            (true, KeyCode::Char('f')) => to_line(*line + body_h * times, line, col, *goal),
            (true, KeyCode::Char('b')) => to_line(line.saturating_sub(body_h * times), line, col, *goal),
            (false, KeyCode::Char('g')) => {
                to_line(cnt.map(|c| c.saturating_sub(1)).unwrap_or(0), line, col, *goal)
            }
            // `G` は末尾の行へ、回数がある場合は回数の番号の行へ移る。
            (false, KeyCode::Char('G')) => {
                let target = cnt.map(|c| c.saturating_sub(1)).unwrap_or(last);
                to_line(target, line, col, *goal);
            }
            (false, KeyCode::Char('%')) => {
                if let Some((nl, nc)) = viewer_match_bracket(view, *line, *col) {
                    *line = nl;
                    *col = nc;
                    *goal = nc;
                }
            }
            // `{` と `}` は、空行で区切った段落の境目へ移る。
            (false, KeyCode::Char(k @ ('{' | '}'))) => {
                for _ in 0..times {
                    *line = viewer_paragraph(view, *line, k == '}');
                }
                *col = 0;
                *goal = 0;
            }
            _ => return false,
        }
        true
    }

    /// 横の移動と語の移動を、回数の分だけ行う。横の移動では目標の列を今の列にする。
    fn viewer_horizontal_motion(&mut self, key: KeyEvent, cnt: Option<usize>) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let Popup::Viewer { view, line, col, goal, visual, block_eol, .. } = &mut self.popup else {
            return;
        };
        let times = cnt.unwrap_or(1).max(1);
        let last = view.lines.len().saturating_sub(1);
        match (ctrl, key.code) {
            (false, KeyCode::Char('h')) | (_, KeyCode::Left) => {
                *col = col.saturating_sub(times);
                *goal = *col;
            }
            (false, KeyCode::Char('l')) | (_, KeyCode::Right) => {
                *col = (*col + times).min(vlen(view, *line));
                *goal = *col;
            }
            (false, KeyCode::Char('0')) | (_, KeyCode::Home) => {
                *col = 0;
                *goal = 0;
            }
            (false, KeyCode::Char('$')) | (_, KeyCode::End) => {
                *col = vlen(view, *line);
                *goal = usize::MAX;
                // 矩形の選択中の `$` は、各行の末尾までを選ぶ。長さの違う行の末尾へ `$A` で同じ文字を足すためである。
                *block_eol = matches!(visual, Some(ViewVisual::Block));
            }
            // word は記号で止まり、WORD は次の空白まで進む。
            (false, KeyCode::Char(k @ ('w' | 'W' | 'e' | 'E' | 'b' | 'B'))) => {
                let big = k.is_ascii_uppercase();
                for _ in 0..times {
                    let (nl, nc) = match k.to_ascii_lowercase() {
                        'w' => crate::util::viewer_word_forward_big(&view.lines, *line, *col, last, big),
                        'e' => crate::util::viewer_word_end_big(&view.lines, *line, *col, big),
                        _ => crate::util::viewer_word_back_big(&view.lines, *line, *col, big),
                    };
                    *line = nl;
                    *col = nc;
                }
                *goal = *col;
            }
            _ => {}
        }
    }
}
