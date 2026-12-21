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
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);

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

        // Undo, for a grammar with no `i` to hang it on.
        //
        // vim takes one snapshot when insert is entered, so a whole typing
        // session walks back as a unit. Notepad never enters insert — it is
        // always in it — so nothing was taking a snapshot at all, and Ctrl+Z
        // had no history to walk. It was not that undo was missing; it was
        // that nothing was being remembered for it.
        //
        // A run of plain characters coalesces into one step, the way every
        // other editor does it. Anything that is not a plain character ends the
        // run and is a step of its own, so a line break, a delete and a paste
        // each come back on their own press.
        if types_over {
            let plain = matches!(key.code, KeyCode::Char(_));
            let selected = matches!(self.popup, Popup::Viewer { visual: Some(_), .. });
            // A selection about to be replaced is snapshotted by the delete
            // below, which would otherwise make "select, type" two steps.
            if !selected && (!plain || !self.notepad_typing) {
                if let Popup::Viewer { view, undo, redo, line, col, .. } = &mut self.popup {
                    push_viewer_undo(undo, redo, &view.lines, *line, *col);
                }
            }
            self.notepad_typing = plain;
        } else {
            // Moving, selecting or saving ends the run: what is typed next is a
            // separate thought and comes back separately.
            self.notepad_typing = false;
        }

        if types_over && matches!(self.popup, Popup::Viewer { visual: Some(_), .. }) {
            self.delete_viewer_selection();
            // Backspace and Delete have now done their whole job: what they
            // were asked to remove is gone. Letting them through as well would
            // eat a second character, the one that moved under the caret.
            if matches!(key.code, KeyCode::Backspace | KeyCode::Delete) {
                return Ok(true);
            }
        }

        // Shift and a motion select; the same motion without it moves. The
        // anchor is planted on the first Shift+key of a run and kept until a
        // plain motion drops the selection.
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
            return Ok(false);
        }
        if shift {
            // Alt as well makes it a rectangle, which is where VS Code and
            // Notepad++ put column select and so where hands look for it.
            //
            // A block keeps vi's reckoning rather than the half-open one the
            // character-wise selection above got: what matters is that the
            // highlight, the copy and the cut agree with each other, and all
            // three already read the rectangle the same way. Matching another
            // editor's keystroke *count* is not worth six call sites of
            // off-by-one — the eye stops pressing when the highlight covers
            // what it wanted, and it covers what will be taken.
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
            // Moving without Shift lets go, as it does everywhere else.
            *visual = None;
        }
        // Ctrl and a sideways arrow steps a word, which is the one motion the
        // shared editor below does not have. Everything else it does.
        if ctrl && matches!(key.code, KeyCode::Left | KeyCode::Right) {
            let forward = key.code == KeyCode::Right;
            self.notepad_word_step(forward);
            return Ok(true);
        }
        Ok(false)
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
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);

        // `r` waiting for the character to stamp in. First, because that
        // character is whatever was typed — `rd` must not be read as a delete.
        if let Some(n) = self.vim_replace.take() {
            let KeyCode::Char(c) = key.code else { return Ok(()) };
            if ctrl || alt {
                return Ok(());
            }
            if let Popup::Viewer { view, undo, redo, line, col, dirty, hl, .. } = &mut self.popup {
                let mut chs: Vec<char> = view.lines[*line].chars().collect();
                // vi refuses rather than half-doing it when the run would run
                // off the end of the line.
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
            return Ok(());
        }
        // The replace bar owns the keyboard while it is open: the letters are
        // the pattern, and the actions are on keys that letters cannot be.
        if matches!(self.popup, Popup::Viewer { replace: Some(_), .. }) {
            return self.replace_bar_key(key);
        }
        // While typing a `/` search, keys build the query; Enter runs it.
        if matches!(self.popup, Popup::Viewer { find_input: Some(_), .. }) {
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
                        // Validate a `/re/` pattern now, at the prompt, where
                        // the error can point at what was typed.
                        if let Err(e) = cian_core::search::Matcher::parse(&q) {
                            self.message = Some(e);
                            return Ok(());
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
            return Ok(());
        }

        // Ctrl+S saves from normal mode too. It used to live only inside the
        // insert-mode handler, so a change made with `dd` or `:s` could not be
        // written without first entering insert mode for no reason.
        if ctrl && matches!(key.code, KeyCode::Char('s') | KeyCode::Char('S'))
            && matches!(self.popup, Popup::Viewer { editable: true, .. })
        {
            self.save_viewer_file();
            return Ok(());
        }
        // The keys every editor made from the same seven: save, copy, cut,
        // paste, undo, redo, select all. Ahead of the mode dispatch below, so
        // they mean the same thing while reading, while editing and over a
        // selection — a key you have to change modes to use is a key you do
        // not reach for.
        //
        // Ctrl+V used to start a rectangular selection here, as it does in
        // vim. It keeps Ctrl+Q — which vim provides for exactly this reason,
        // terminals having taken Ctrl+V long before cian did — plus Alt+v and
        // `:block`, so nothing was lost by handing the key to paste.
        //
        // The hex editor keeps its own: a paste of text into a hex dump would
        // edit the rendering rather than the file.
        // …and not while a prompt is taking text over the top of it. These
        // reached the file from inside the `:` command line and the
        // rectangular-edit box, so Ctrl+V pasted into the document behind the
        // prompt rather than into it. The bracketed-paste route already had the
        // rule right and said so; this one disagreed with it.
        if ctrl
            && !self.viewer_prompt_is_open()
            && matches!(
                &self.popup,
                Popup::Viewer { view, .. } if view.kind == cian_core::viewer::ViewKind::Text
            )
        {
            match key.code {
                KeyCode::Char('c') | KeyCode::Char('C') => {
                    self.viewer_clip_copy(false);
                    return Ok(());
                }
                KeyCode::Char('x') | KeyCode::Char('X') => {
                    self.viewer_clip_copy(true);
                    return Ok(());
                }
                KeyCode::Char('v') | KeyCode::Char('V') => {
                    if matches!(self.popup, Popup::Viewer { editable: true, .. }) {
                        self.paste_into_viewer(false);
                    } else {
                        self.message = Some(
                            tr(self.lang, "this file cannot be edited", "このファイルは編集できません")
                                .into(),
                        );
                    }
                    return Ok(());
                }
                KeyCode::Char('z') | KeyCode::Char('Z') => {
                    self.viewer_undo();
                    return Ok(());
                }
                // Ctrl+R is vim's own redo; Ctrl+Y is the one the rest of the
                // world uses. In vim Ctrl+Y scrolls a line, which cian's
                // viewer has never done — nothing is displaced by taking it.
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Char('r') | KeyCode::Char('R') => {
                    self.viewer_redo();
                    return Ok(());
                }
                KeyCode::Char('a') | KeyCode::Char('A') => {
                    self.mark_all();
                    return Ok(());
                }
                // Ctrl+H is replace everywhere outside vi; `:replace` is the
                // same thing for a terminal that keeps Ctrl to itself.
                KeyCode::Char('h') | KeyCode::Char('H') => {
                    self.start_replace_bar();
                    return Ok(());
                }
                _ => {}
            }
        }
        // Typing the text for a rectangular edit.
        if matches!(self.popup, Popup::Viewer { block_input: Some(_), .. }) {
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
            return Ok(());
        }
        // A confirm-each-one replace owns the keyboard while it walks.
        if matches!(self.popup, Popup::Viewer { sub_walk: Some(_), .. }) {
            return self.sub_walk_key(key);
        }
        // While typing `:s/old/new/`, keys build the command; Enter runs it.
        if matches!(self.popup, Popup::Viewer { sub_input: Some(_), .. }) {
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
            return Ok(());
        }
        // `:` opens the command line. It used to arrive with `s/` already
        // typed, to show the shape of a replace — but the same prompt takes a
        // dozen word commands (`outline`, `ws`, `sort`, `crlf`…) and every one
        // of them had to begin by deleting two characters nobody asked for.
        // The shape lives in the hint under the prompt instead.
        //
        // It works in the Markdown preview too, so `:outline` is reachable
        // without dropping to the source first.
        // On every file, not only the ones that can be edited: `:q` is how the
        // viewer closes now, and a document that cannot be written is exactly
        // as much in need of being closed as one that can. The commands that
        // *write* check for themselves.
        //
        // But not while the editor is taking text. After `i`, `a`, `o`, `c`,
        // `s` or `R` the keyboard belongs to the file, and a colon is a colon —
        // a YAML key, a Rust path, a time of day. vi opens its command line
        // from normal mode only, and so does this: Esc first, then `:`. The hex
        // editor is exempt because it types hex digits rather than text, so a
        // colon there could only ever have been the command line.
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
            return Ok(());
        }
        // While editing, the built-in plain-text editor owns every key — bar
        // the ones it could never want. An F-key is not text in any mode, and
        // neither editor handles one: everything below this line that answers
        // to an F-key was simply dead while typing. F12 zoomed the pane, F2
        // walked the open files, Shift+F8/9/10 split the panel — until you
        // pressed `i`, and then they did nothing at all, with no way to tell
        // why. They cost nothing to let past.
        // Shift+Enter joins them: it opens the panel's menu, and the editor has
        // no use for it that plain Enter does not already serve.
        //
        // Worth knowing where it does not arrive: a terminal has to report the
        // Shift on an Enter for this to be distinguishable at all, and plenty
        // do not (iTerm2 without the kitty protocol, macOS Terminal). There the
        // key stays a newline, which is the harmless failure — `:keys` says
        // what a terminal is actually sending.
        let window_key =
            matches!(key.code, KeyCode::F(_)) || (key.code == KeyCode::Enter && shift);
        if !window_key && matches!(self.popup, Popup::Viewer { editing: true, .. }) {
            return self.handle_editor_key(key);
        }

        // `ZZ` saves and closes, `ZQ` closes without saving: the two ways out
        // of vim that hands reach for before they reach for `:`. `Z` on its own
        // commands nothing in vim, so holding it as a prefix displaces nothing —
        // and anything that is not the second half clears it below.
        if !ctrl && matches!(key.code, KeyCode::Char('Z' | 'Q')) {
            let armed = matches!(self.popup, Popup::Viewer { pending: Some('Z'), .. });
            let c = match key.code {
                KeyCode::Char(c) => c,
                _ => unreachable!(),
            };
            if !armed {
                if c == 'Z' {
                    if let Popup::Viewer { pending, .. } = &mut self.popup {
                        *pending = Some('Z');
                    }
                    return Ok(());
                }
                // A bare `Q` is not ours; let the rest of the chain have it.
            } else {
                if let Popup::Viewer { pending, .. } = &mut self.popup {
                    *pending = None;
                }
                match c {
                    'Z' => {
                        self.save_viewer_file();
                        // Only if it took. A save that failed has already said
                        // so, and closing on top of that would throw the work
                        // away and the message with it.
                        if !matches!(self.popup, Popup::Viewer { dirty: true, .. }) {
                            self.close_viewer_file();
                        }
                    }
                    // `ZQ` is "leave, and I mean it" — the door that does not
                    // ask, which is the whole of what ZQ means.
                    _ => self.close_viewer_file(),
                }
                return Ok(());
            }
        }
        // `]c` / `[c` — the next and previous difference, vimdiff's own keys,
        // while a comparison is running.
        if !ctrl && key.code == KeyCode::Char('c') && self.viewer_diff.is_some() {
            let armed = match &self.popup {
                Popup::Viewer { pending: Some(p), .. } if matches!(p, ']' | '[') => Some(*p),
                _ => None,
            };
            if let Some(p) = armed {
                if let Popup::Viewer { pending, .. } = &mut self.popup {
                    *pending = None;
                }
                self.viewer_diff_step(p == ']');
                return Ok(());
            }
        }
        // F12 zooms the pane the panel is docked in — the same zoom the
        // listings and the shell have, applied to the surface the panel is
        // drawn on. F3 used to do it too, and no longer does: one key for
        // "fill the window" is enough, and F3 belongs to the listings, where
        // it opens a file in the *other* pane.
        if matches!(key.code, KeyCode::F(12)) && self.viewer_dock.is_some() {
            self.toggle_zoom();
            // Landed at once rather than eased: the zoom animation grows an
            // empty rectangle while the panel is still drawn at its old size,
            // which reads as a flicker rather than as motion.
            self.finish_anim();
            self.full_clear = true;
            return Ok(());
        }
        // Shift+H / Shift+L / Shift+J move the focus, as they do between the
        // listings — but only while reading. In the editor, and while a
        // selection is up, `H` and `L` belong to the file.
        //
        // The capital letter is the signal, not the Shift bit. cian reads a
        // letter's case as its shift everywhere — terminals do not report the
        // modifier for letters reliably, and the window build strips it for
        // exactly that reason — and this one line asked for the bit instead.
        // So it worked in a terminal and did nothing at all in the window,
        // which is how it was reported.
        if self.viewer_dock.is_some()
            && self.viewer_split.is_none()
            && matches!(
                self.popup,
                Popup::Viewer {
                    editing: false,
                    visual: None,
                    find_input: None,
                    sub_input: None,
                    // …and with nothing half-typed. `gJ` is vi's join, and its
                    // `J` is the file's however the letter is spelled: a key
                    // that means one thing on its own and another after `g`
                    // has to see the `g` first.
                    pending: None,
                    count: None,
                    ..
                }
            )
        {
            // H / L / J are the window's, as they are from a listing: left
            // pane, right pane, the shell below. vi's `J` — join — is `gJ`
            // (which is vi's own spelling for the no-space form) and
            // `:combine`, since a two-key sequence and a command are things
            // no terminal and no other binding can take away.
            let to = match key.code {
                KeyCode::Char('H') => Some(FocusedPane::Left),
                KeyCode::Char('L') => Some(FocusedPane::Right),
                KeyCode::Char('J') => Some(FocusedPane::Shell),
                _ => None,
            };
            if let Some(to) = to {
                self.focus(to);
                return Ok(());
            }
        }
        // Marks: `ma` here, `'a` back. Ahead of the grammar, which would read
        // the `a` of `ma` as a text object.
        if self.viewer_mark_key(key) {
            return Ok(());
        }
        // Ctrl+O / Ctrl+I walk back and forward through the places a jump
        // came from.
        if ctrl && matches!(key.code, KeyCode::Char('o') | KeyCode::Char('i')) {
            self.viewer_jump_list(key.code == KeyCode::Char('o'));
            return Ok(());
        }
        // `.` repeats the last change — the keys of it, replayed.
        if !ctrl && !alt && key.code == KeyCode::Char('.')
            && matches!(self.popup, Popup::Viewer { editing: false, .. })
        {
            self.viewer_repeat_change();
            return Ok(());
        }
        // vi's grammar, ahead of the keys it shares letters with: `i` is
        // insert on its own and the start of a text object after an operator,
        // and only the grammar knows which of the two this is.
        if self.viewer_vim_key(key) {
            return Ok(());
        }
        // `i` enters the editor on an editable text file. A Markdown preview
        // drops to its source first, since edits belong on the raw file.
        if !ctrl && !alt && key.code == KeyCode::Char('i')
            && matches!(self.popup, Popup::Viewer { editable: true, .. })
        {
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
                    // The hex editor stores the nibble index in `col`.
                    *col = 0;
                } else {
                    // One insert session = one undo unit (vim's coarse model).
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
            return Ok(());
        }
        // Tab used to step to the next difference while comparing. It crosses
        // to the other pane now, like everywhere else in the window; `]c` and
        // `[c` step the differences either way, which is what vimdiff calls
        // them and what the `?` list has always shown first.
        // `z` folds: `za` toggles the one at the cursor, `zR` opens every fold,
        // `zM` closes them all. Same prefix trick as the brackets, and for the
        // same reason it has to come before the edit operators — which
        // claim `a` and would otherwise swallow both halves.
        // Space is the one-handed way to fold: it is what the eye reaches for
        // over a collapsed outline, and it was doing nothing here.
        if !ctrl && !alt && key.code == KeyCode::Char(' ')
            && matches!(self.popup, Popup::Viewer { editing: false, sub_walk: None, .. })
        {
            self.toggle_viewer_fold(None);
            return Ok(());
        }
        // `g` is a prefix, not a jump: `gg` is the top of the file (vi's own
        // spelling — a bare `g` used to do it, which meant every `gJ` and
        // `gg` typed by habit landed somewhere unexpected), and `gJ` joins
        // without the space `J` adds.
        if !ctrl && !alt && matches!(self.popup, Popup::Viewer { editing: false, sub_walk: None, .. })
        {
            let armed_g = matches!(self.popup, Popup::Viewer { pending: Some('g'), .. });
            if armed_g {
                if let Popup::Viewer { pending, .. } = &mut self.popup {
                    *pending = None;
                }
                match key.code {
                    KeyCode::Char('g') => {
                        // `gg` is the top; `5gg` is line 5.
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
                    KeyCode::Char('J') => self.viewer_join(false),
                    // `ge` / `gE` — back to the end of the previous word.
                    KeyCode::Char(k @ ('e' | 'E')) => {
                        let big = k == 'E';
                        if let Popup::Viewer { view, line, col, goal, .. } = &mut self.popup {
                            let (bl, bc) =
                                crate::util::viewer_word_back_big(&view.lines, *line, *col, big);
                            let (el, ec) = if (bl, bc) == (*line, *col) {
                                (*line, *col)
                            } else {
                                // The start of the previous word, then its end
                                // — which is the character before this word.
                                crate::util::viewer_word_back_big(&view.lines, bl, bc, big)
                            };
                            let (nl, nc) =
                                crate::util::viewer_word_end_big(&view.lines, el, ec, big);
                            if (nl, nc) < (*line, *col) {
                                (*line, *col, *goal) = (nl, nc, nc);
                            } else {
                                (*line, *col, *goal) = (bl, bc, bc);
                            }
                        }
                    }
                    // Anything else after `g` is not a command; vi drops it.
                    _ => {}
                }
                return Ok(());
            }
            if key.code == KeyCode::Char('g')
                && !matches!(self.popup, Popup::Viewer { pending: Some(_), .. })
            {
                if let Popup::Viewer { pending, .. } = &mut self.popup {
                    *pending = Some('g');
                }
                return Ok(());
            }
        }
        if !ctrl && matches!(key.code, KeyCode::Char('z' | 'a' | 'A' | 'R' | 'M' | 't' | 'b')) {
            let c = match key.code {
                KeyCode::Char(c) => c,
                _ => unreachable!(),
            };
            let armed = matches!(self.popup, Popup::Viewer { pending: Some('z'), .. });
            // `b` and `t` only mean anything here after `z`; on their own they
            // are the word motion and (for now) nothing.
            if !armed && matches!(c, 'b' | 't') {
                // fall through to the motion handler
            } else if c == 'z' && !armed {
                if let Popup::Viewer { pending, .. } = &mut self.popup {
                    *pending = Some('z');
                }
                return Ok(());
            }
            if armed {
                if let Popup::Viewer { pending, .. } = &mut self.popup {
                    *pending = None;
                }
                match c {
                    // zz / zt / zb — the cursor line to the middle, the top or
                    // the bottom of the window, without moving the cursor.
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
                    // `zA` is the whole file as one switch: anything still
                    // open means "close it all", everything closed means
                    // "open it all". One key instead of remembering which of
                    // zR and zM is which.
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
                return Ok(());
            }
        }
        // Splits, on the keys the shell panel already uses for its own: the
        // reflex is the same and so should be the reach.
        if shift && matches!(key.code, KeyCode::F(8) | KeyCode::F(9) | KeyCode::F(10)) {
            match key.code {
                KeyCode::F(8) => self.split_viewer(true),
                KeyCode::F(9) => self.split_viewer(false),
                _ => self.close_viewer_split(),
            }
            return Ok(());
        }
        // Shift+H / Shift+L cross between the two halves — the same keys that
        // cross between the file panes.
        if self.viewer_split.is_some()
            && matches!(key.code, KeyCode::Char('H') | KeyCode::Char('L'))
        {
            let want = key.code == KeyCode::Char('L');
            if self.viewer_split_focus != want {
                self.swap_viewer_split();
            }
            return Ok(());
        }
        // F2 / Shift+F2 walk the open files, as they do in the shell panel.
        if matches!(key.code, KeyCode::F(2)) {
            self.viewer_switch_tab(!shift);
            return Ok(());
        }
        // `]]` / `[[` step to the next / previous outline entry — vim's section
        // motion, over the shape the outline column is showing. Doubled, like
        // vim, so a single bracket stays free.
        //
        // Ahead of the edit operators: they clear the pending key on every
        // keystroke, which would eat the first bracket of the pair.
        if !ctrl && matches!(key.code, KeyCode::Char(']') | KeyCode::Char('[')) {
            let c = if key.code == KeyCode::Char(']') { ']' } else { '[' };
            let mut empty = false;
            // Arm it and wait for the second half — `]` alone means nothing.
            if let Popup::Viewer { pending, shape, line, col, goal, md_map, view, .. } = &mut self.popup {
                if *pending == Some(c) {
                    *pending = None;
                    let items = shape.as_deref().map(|s| s.items.as_slice()).unwrap_or(&[]);
                    // The comparison happens in the file's line numbers and the
                    // jump lands in the screen's, which are the same thing only
                    // when the Markdown preview is off.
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
            return Ok(());
        }
        // The vim change set (x, dd, o, u, …) works from normal mode on an
        // editable file; a consumed key stops here.
        if self.viewer_edit_operator(key) {
            return Ok(());
        }



        // Shift+Enter opens the viewer's menu — the keyboard's version of the
        // right-click, as it is in the file panes. Revealing the file in the
        // pane, which used to be here, is an item in it.
        if key.code == KeyCode::Enter && shift {
            let (c, r) = (self.viewer_rect.x + 4, self.viewer_rect.y + 2);
            self.open_viewer_menu(c, r);
            return Ok(());
        }
        // `y` copies the selection. (`c` used to as well; it is the change
        // operator now, and copy has never been what `c` means in vi.)
        if !ctrl && key.code == KeyCode::Char('y')
            && matches!(self.popup, Popup::Viewer { visual: Some(_), .. })
        {
            self.copy_viewer_selection();
            return Ok(());
        }
        // `p` / `P` paste, where vi puts them: after the cursor and before it.
        // The Markdown preview, which used to hold `p`, moved to Ctrl+E and
        // `:preview` — paste is the more general key and belongs on the
        // more general finger.
        if !ctrl && !alt && matches!(key.code, KeyCode::Char('p') | KeyCode::Char('P'))
            && matches!(self.popup, Popup::Viewer { editable: true, editing: false, .. })
        {
            self.paste_into_viewer(key.code == KeyCode::Char('P'));
            return Ok(());
        }
        // Ctrl+E toggles the Markdown preview. `:preview` does the same, and
        // is the one that works on a terminal keeping Ctrl for itself.
        if ctrl && key.code == KeyCode::Char('e') {
            self.toggle_markdown_preview();
            return Ok(());
        }
        // `m` opens any mermaid blocks as a real diagram in the browser (the
        // terminal shows the readable flow; this is the crisp picture).
        if false {
            self.open_mermaid_in_browser();
            return Ok(());
        }
        // `=` compares the two halves, in place. Both stay editable and the
        // marks follow every edit — the difference between reading a diff and
        // working inside one.
        if !ctrl && !alt && key.code == KeyCode::Char('=') {
            self.toggle_viewer_diff();
            return Ok(());
        }
        // `?` here answers "what can I do in this window", not "what can cian
        // do" — the whole manual buries the one in the other.
        if !ctrl && !alt && key.code == KeyCode::Char('?') {
            // As a scrolling report, not a notice: the viewer's keys do not
            // fit a fixed block, and half a key list is worse than none. The
            // file itself waits behind it and comes back on Esc.
            let lines = crate::viewer_manual_lines(self.lang);
            let back = std::mem::replace(&mut self.popup, Popup::None);
            self.open_popup(Popup::Report {
                title: tr(self.lang, " the viewer ", " ビューア ").to_string(),
                lines,
                scroll: 0,
                back: Box::new(back),
            });
            return Ok(());
        }
        // `/`, `f` and `Shift+F` all open the search prompt (the pane's own
        // find keys, so the reflex carries over into the viewer and preview).
        if !ctrl && key.code == KeyCode::Char('/') {
            if let Popup::Viewer { find_input, .. } = &mut self.popup {
                *find_input = Some(String::new());
            }
            return Ok(());
        }
        // Ctrl+n / Ctrl+N step to the next / previous grep hit's preview,
        // without returning to the results list.
        if ctrl && matches!(key.code, KeyCode::Char('n') | KeyCode::Char('N')) {
            let forward = key.code == KeyCode::Char('n') && !shift;
            self.viewer_grep_step(forward);
            return Ok(());
        }
        // n / N jump to the next / previous match of the in-file search.
        if !ctrl && matches!(key.code, KeyCode::Char('n') | KeyCode::Char('N')) {
            let forward = key.code == KeyCode::Char('n');
            self.viewer_search_jump(forward);
            return Ok(());
        }
        // Esc abandons a half-typed command — the `48` of `48G`, the `d` of
        // `dd` — before it means anything else. vi does the same, and it is
        // the way out of "what have I pressed?" now that the prompt row shows
        // what that is.
        if key.code == KeyCode::Esc {
            if let Popup::Viewer { count, pending, .. } = &mut self.popup {
                if count.is_some() || pending.is_some() {
                    *count = None;
                    *pending = None;
                    return Ok(());
                }
            }
        }
        // `*` / `#` — search for the word under the cursor, forward or back.
        // The word is taken literally, so a name full of `.` or `(` is not
        // read as a pattern.
        if !ctrl && !alt && matches!(key.code, KeyCode::Char('*') | KeyCode::Char('#')) {
            let forward = key.code == KeyCode::Char('*');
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
            return Ok(());
        }
        // The places worth being able to come back from: a jump to a line, and
        // a search landing. Noted before the cursor moves.
        if !ctrl && !alt
            && matches!(key.code, KeyCode::Char('G') | KeyCode::Char('n') | KeyCode::Char('N'))
            && matches!(self.popup, Popup::Viewer { editing: false, .. })
        {
            self.viewer_note_jump();
        }
        // A numeric prefix builds a count for the next motion (vim's `42G`).
        if !ctrl {
            if let KeyCode::Char(c @ '0'..='9') = key.code {
                if let Popup::Viewer { count, .. } = &mut self.popup {
                    if c != '0' || count.is_some() {
                        let d = c as usize - '0' as usize;
                        *count = Some(count.unwrap_or(0).saturating_mul(10) + d);
                        return Ok(());
                    }
                }
            }
        }

        let body_h = (self.viewer_rect.height as usize).max(1);
        let half = (body_h / 2).max(1);
        let mut say_how_to_close = false;
        if let Popup::Viewer {
            view, scroll, line, col, goal, visual, anchor, count, find_query, block_eol, ..
        } = &mut self.popup
        {
            let cnt = count.take();
            // How many times a motion repeats: the count, or once.
            let times = cnt.unwrap_or(1).max(1);
            let n = view.lines.len();
            let last = n.saturating_sub(1);
            // Move the cursor to a line, landing at the goal column (clamped).
            let to_line = |ln: usize, line: &mut usize, col: &mut usize, goal: usize| {
                *line = ln.min(last);
                let len = vlen(view, *line);
                *col = if goal == usize::MAX { len } else { goal.min(len) };
            };
            // A fresh rectangle is a column one until `$` says otherwise.
            *block_eol = false;
            let start_visual = |mode: ViewVisual, visual: &mut Option<ViewVisual>, anchor: &mut (usize, usize), line: usize, col: usize| {
                if *visual == Some(mode) {
                    *visual = None; // pressing the same key again leaves visual
                } else {
                    if visual.is_none() {
                        *anchor = (line, col);
                    }
                    *visual = Some(mode);
                }
            };

            // Modifier+arrow selects like an editor and the motion arm below
            // extends it: Alt+arrow is block-wise (a rectangle), Shift+arrow is
            // character-wise. Both begin at the cursor; a plain arrow keeps vim's
            // behaviour. Home/End/PageUp/Dn extend the same way.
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

            match (ctrl, key.code) {
                (false, KeyCode::Esc) => {
                    // Esc peels state off one layer at a time — a half-typed
                    // command (handled above), a visual selection, an active
                    // search and its highlights — and then stops. It does not
                    // close the file: in vi that is `:q`, and a key that
                    // sometimes means "never mind" and sometimes means "put
                    // this away" is a key you cannot press quickly. The ✕ in
                    // the corner is the mouse's way out.
                    if visual.is_some() {
                        *visual = None;
                    } else if find_query.is_some() {
                        *find_query = None;
                    } else {
                        say_how_to_close = true;
                    }
                }
                // Backspace is the other key a hand reaches for to back out
                // of something, and it has nothing else to do while reading.
                (false, KeyCode::Backspace) => say_how_to_close = true,
                // Alt+v too, since a terminal that keeps Ctrl+V usually keeps
                // Ctrl+Q as well. Ahead of plain `v`, which this match would
                // otherwise claim first. `:block` is the one route nothing can
                // intercept.
                (false, KeyCode::Char('v')) if alt => {
                    start_visual(ViewVisual::Block, visual, anchor, *line, *col)
                }
                (false, KeyCode::Char('v')) => start_visual(ViewVisual::Char, visual, anchor, *line, *col),
                (false, KeyCode::Char('V')) => start_visual(ViewVisual::Line, visual, anchor, *line, *col),
                // Ctrl+Q is vim's own synonym for Ctrl+V, and is the key here
                // now: Ctrl+V pastes, as it does everywhere else. vim provides
                // Ctrl+Q for exactly this situation — terminals have been
                // taking Ctrl+V for far longer than cian has.
                (true, KeyCode::Char('q')) => {
                    start_visual(ViewVisual::Block, visual, anchor, *line, *col)
                }

                (false, KeyCode::Char('o')) if visual.is_some() => {
                    // Swap the cursor and the anchor.
                    let a = *anchor;
                    *anchor = (*line, *col);
                    *line = a.0;
                    *col = a.1;
                    *goal = *col;
                }

                // Vertical motion keeps the goal column. A count repeats the
                // motion, as it does in vi: `3j`, `5}`, `2Ctrl-d`.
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
                // `gg` is the top, `5gg` is line 5 — the other half of `G`.
                (false, KeyCode::Char('g')) => {
                    to_line(cnt.map(|c| c.saturating_sub(1)).unwrap_or(0), line, col, *goal)
                }
                // `G` goes to the bottom, or to line N when a count was typed.
                (false, KeyCode::Char('G')) => {
                    let target = cnt.map(|c| c.saturating_sub(1)).unwrap_or(last);
                    to_line(target, line, col, *goal);
                }
                // `%` jumps to the matching bracket.
                (false, KeyCode::Char('%')) => {
                    if let Some((nl, nc)) = viewer_match_bracket(view, *line, *col) {
                        *line = nl;
                        *col = nc;
                        *goal = nc;
                    }
                }
                // `{` / `}` jump between paragraph (blank-line) boundaries.
                (false, KeyCode::Char('{')) => {
                    for _ in 0..times {
                        *line = viewer_paragraph(view, *line, false);
                    }
                    *col = 0;
                    *goal = 0;
                }
                (false, KeyCode::Char('}')) => {
                    for _ in 0..times {
                        *line = viewer_paragraph(view, *line, true);
                    }
                    *col = 0;
                    *goal = 0;
                }

                // Horizontal motion resets the goal to the real column.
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
                    // In a rectangle, `$` means "to the end of every line",
                    // not "to this column" — which is what makes `$A` able to
                    // put the same text on the end of lines of different
                    // lengths. Any other motion takes it back to a column.
                    *block_eol = matches!(visual, Some(ViewVisual::Block));
                }
                // A word stops at punctuation; a WORD runs to the next space.
                (false, KeyCode::Char(k @ ('w' | 'W'))) => {
                    let big = k == 'W';
                    for _ in 0..times {
                        let (nl, nc) = crate::util::viewer_word_forward_big(
                            &view.lines, *line, *col, last, big,
                        );
                        *line = nl;
                        *col = nc;
                    }
                    *goal = *col;
                }
                (false, KeyCode::Char(k @ ('e' | 'E'))) => {
                    let big = k == 'E';
                    for _ in 0..times {
                        let (nl, nc) =
                            crate::util::viewer_word_end_big(&view.lines, *line, *col, big);
                        *line = nl;
                        *col = nc;
                    }
                    *goal = *col;
                }
                (false, KeyCode::Char(k @ ('b' | 'B'))) => {
                    let big = k == 'B';
                    for _ in 0..times {
                        let (nl, nc) =
                            crate::util::viewer_word_back_big(&view.lines, *line, *col, big);
                        *line = nl;
                        *col = nc;
                    }
                    *goal = *col;
                }
                _ => {}
            }

            // Keep the cursor on screen.
            *line = (*line).min(last);
            clamp_scroll(*line, scroll, body_h);
            *scroll = (*scroll).min(n.saturating_sub(body_h));
        }
        if say_how_to_close {
            self.viewer_way_out(3);
        }
        Ok(())
    }
}
