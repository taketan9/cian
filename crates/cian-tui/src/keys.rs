//! Keyboard handling: the top-level key router, popup and shell key handling,
//! the remappable-action dispatch, and split-resize. Split out of lib.rs as an
//! `impl App` block.
use super::*;

impl App {
    /// Grow or shrink a pane from the keyboard, moving the relevant divider in
    /// the arrow's direction (Right pushes the divider right, so the pane on
    /// its left grows, and so on). Which divider depends on where the focus is:
    ///
    /// - a file pane: Left/Right move the left|right split, Up/Down the
    ///   files|shell split;
    /// - the shell: the nearest split along that axis, and **the outer
    ///   divider along the same axis when the shell has none** — Up/Down the
    ///   files|shell split, Left/Right the left|right one.
    ///
    /// The fallback is one rule, not two. It used to exist for Up/Down only,
    /// so in a shell with no split half the key did nothing — and "nothing"
    /// from inside a panel reads as "this key is not for here", which is the
    /// wrong lesson: the key is about the window's layout wherever it is
 /// pressed. 「シェルパネルで Meta+Shift+矢印でウィンドウのサイズ変更が
    /// できなかった。ファイラパネルでは変更できるぞ」
    pub(crate) fn resize_split(&mut self, dir: KeyCode) {
        const STEP: i16 = 4;
        let clamp = |v: i16| v.clamp(MIN_SPLIT_PCT as i16, 100 - MIN_SPLIT_PCT as i16) as u16;
        // The files|shell divider is `main_pct` = height given to the files;
        // Down grows the files, Up grows the shell.
        let main = |s: &mut Self, delta: i16| s.main_pct = clamp(s.main_pct as i16 + delta);

        match self.focused {
            FocusedPane::Left | FocusedPane::Right => match dir {
                // `panes_pct` is the left pane's width: Right grows the left.
                KeyCode::Right => self.panes_pct = clamp(self.panes_pct as i16 + STEP),
                KeyCode::Left => self.panes_pct = clamp(self.panes_pct as i16 - STEP),
                KeyCode::Down => main(self, STEP),
                KeyCode::Up => main(self, -STEP),
                _ => {}
            },
            FocusedPane::Shell => {
                let active = self.shell.active;
                // Resolve which inner split (if any) the key targets before any
                // mutable borrow, so the fallback can touch `self.main_pct`.
                let want = match dir {
                    KeyCode::Left | KeyCode::Right => Some(SplitDir::LeftRight),
                    KeyCode::Up | KeyCode::Down => Some(SplitDir::TopBottom),
                    _ => None,
                };
                let node = want.and_then(|w| {
                    self.shell.tabs.get(active).and_then(|t| t.nearest_split(w))
                });
                let delta = match dir {
                    KeyCode::Right | KeyCode::Down => STEP,
                    KeyCode::Left | KeyCode::Up => -STEP,
                    _ => 0,
                };
                match node {
                    Some(n) => {
                        if let Some(t) = self.shell.tabs.get_mut(active) {
                            t.nudge_split(n, delta);
                        }
                    }
                    // No inner split along this axis: the outer divider along
                    // the same axis moves instead, so the key always means
                    // "make the thing I am looking at bigger".
                    None if matches!(dir, KeyCode::Up | KeyCode::Down) => main(self, delta),
                    None => self.panes_pct = clamp(self.panes_pct as i16 + delta),
                }
            }
        }
    }

    /// Apply a dragged border's new position to whichever split it divides.
    pub(crate) fn set_divider_ratio(&mut self, d: Divider, pct: u16) {
        match d.target {
            DividerTarget::Main => self.main_pct = pct,
            DividerTarget::Panes => self.panes_pct = pct,
            DividerTarget::ShellSplit { tab, node } => {
                if let Some(Node::Split { ratio, .. }) =
                    self.shell.tabs.get_mut(tab).and_then(|t| t.nodes.get_mut(node)).and_then(|n| n.as_mut())
                {
                    *ratio = pct;
                }
            }
        }
    }

    // ------- Key dispatch -------
    /// Handle a key, and — while `:keys` is on — say what the key actually
    /// was.
    ///
    /// A terminal sits between the keyboard and cian and is free to keep,
    /// rewrite or drop any combination it likes. When a binding "does not
    /// work", the first question is whether the keystroke arrived at all, and
    /// there was no way to answer it from inside cian. Reported after the key
    /// has been handled, so it is the last word rather than the first thing
    /// overwritten.
    /// One keystroke.
    ///
    /// This used to bracket the body with a before/after reading of the pane's
    /// directory, so that walking into a folder could go on the undo stack
    /// beside the file operations. That mixing is gone — `u` is for what
    /// happened to your files, `Alt+←` for where you have been — and with it
    /// the bracket.
    pub(crate) fn handle_key(&mut self, key: KeyEvent) -> Result<()> {
        // `:mirror` is measured here rather than at each place that moves a
        // pane: `jump_to` has a dozen callers (Enter, Backspace, `:cd`, a
        // bookmark, the jump list, the history, an archive leaving itself…)
        // and a follower that has to be remembered at each of them is a
        // follower that will be forgotten at the next one. One door, and it
        // is the same door the message freshness uses.
        let was = self.mirror_anchor();
        let r = self.handle_key_body(key);
        self.mirror_follow(was);
        r
    }

    fn handle_key_body(&mut self, key: KeyEvent) -> Result<()> {
        // Whether the message on screen is an answer to *this* keystroke.
        // Messages have no expiry — they sit there until something replaces
        // them — so anywhere that gives a message the floor has to know the
        // difference between news and a leftover, or it keeps the floor
        // forever. The viewer's footer does exactly that.
        // Cleared first, so "did this key raise a message" is a question about
        // whether one was *set* rather than whether the words changed. Pressing
        // a key that refuses twice has to say so twice; comparing the text made
        // the second refusal silent.
        let before = self.message.take();
        let r = self.handle_key_inner(key);
        self.message_fresh = self.message.is_some();
        if self.message.is_none() {
            self.message = before;
        }
        if !self.key_probe {
            return r;
        }
        {
            let mut mods: Vec<&str> = Vec::new();
            for (m, name) in [
                (KeyModifiers::CONTROL, "Ctrl"),
                (KeyModifiers::ALT, "Alt"),
                (KeyModifiers::SHIFT, "Shift"),
                (KeyModifiers::SUPER, "Super"),
            ] {
                if key.modifiers.contains(m) {
                    mods.push(name);
                }
            }
            let what = match key.code {
                KeyCode::Char(c) => format!("Char({c:?})"),
                other => format!("{other:?}"),
            };
            let mods = if mods.is_empty() {
                tr(self.lang, "no modifier", "修飾キーなし").to_string()
            } else {
                mods.join("+")
            };
            // **`:keys` ではない。** 止めるのは `:key`（もう一度）で、
            // `:keys` は「そんなコマンドはありません」と返る。キーを見に
            // 来た人に、出口として存在しない名を教えていた。151 個の verb を
 // 一つずつ叩いていて見つけた。
            self.message = Some(format!(
                "{}: {what}  {mods}   {}",
                tr(self.lang, "key", "キー"),
                tr(self.lang, "(:key again to stop)", "（もう一度 :key で止まります）"),
            ));
        }
        r
    }

    /// Is this keystroke a command rather than text?
    ///
    /// Only the file panes in normal mode and the viewer when it is not
    /// taking input. Everywhere else — the `:` line, a rename, a search box,
    /// the chat, the shell — what is typed is text and must arrive exactly as
    /// it was typed, full-width characters included.
    fn key_is_a_command(&self) -> bool {
        match &self.popup {
            Popup::None => {
                self.mode != Mode::Command
                    && self.mode != Mode::Filter
                    && self.focused != FocusedPane::Shell
            }
            Popup::Viewer { find_input, sub_input, block_input, editing, .. } => {
                find_input.is_none()
                    && sub_input.is_none()
                    && block_input.is_none()
                    && !*editing
            }
            _ => false,
        }
    }

    fn handle_key_inner(&mut self, key: KeyEvent) -> Result<()> {
        let key = self.fold_command_key(key);
        // 終わった作業を、キーを処理する前に取り込む。終わった作業の Esc 待ちが次のキーを消さないためである。
        self.poll_op_job();
        self.poll_diff_job();
        if self.busy_job_key(key) || self.window_key(key) {
            return Ok(());
        }
        // パネルとして置いたビューアがキーを受けるのは、置いたペインにフォーカスがある間だけである。
        let docked_elsewhere = matches!(self.popup, Popup::Viewer { .. })
            && self.viewer_dock.is_some_and(|p| p != self.focused);
        if !matches!(self.popup, Popup::None) && !docked_elsewhere {
            return self.handle_popup_key(key);
        }
        if self.global_key(key) {
            return Ok(());
        }
        if self.mode == Mode::Command {
            return self.handle_command_key(key);
        }
        if self.mode == Mode::Filter {
            return self.handle_filter_key(key);
        }
        if self.focused == FocusedPane::Shell {
            return self.handle_shell_key(key);
        }
        if self.mode == Mode::Visual {
            return self.handle_visual_key(key);
        }
        self.handle_normal_key(key)
    }

    /// コマンドとして読むキーの全角の記号を半角に直す。IME が `:` を `：` に変えて送るためである。
    /// IME でしか打てない字が届いた場合は、IME が入っていることを記録する。
    fn fold_command_key(&mut self, key: KeyEvent) -> KeyEvent {
        let KeyCode::Char(c) = key.code else { return key };
        if !self.key_is_a_command() {
            return key;
        }
        if c.is_ascii() {
            self.ime_warned = false;
        } else {
            self.note_ime_is_on();
        }
        match crate::util::fold_ime_key(c) {
            Some(a) => KeyEvent::new(KeyCode::Char(a), key.modifiers),
            None => key,
        }
    }

    /// 進行中のファイル操作と比較の間のキーを処理する。処理した場合に true を返す。
    /// 進捗の表示が出ている間は、Esc で中止し、`b` と Enter で表示を隠して作業を続ける。
    fn busy_job_key(&mut self, key: KeyEvent) -> bool {
        if self.op_job.is_some() && !self.op_bar_hidden {
            match key.code {
                KeyCode::Esc => self.cancel_op_job(),
                KeyCode::Char('b') | KeyCode::Enter => {
                    self.op_bar_hidden = true;
                    self.message = Some(tr(
                        self.lang,
                        "running in the background. :queue to manage",
                        "バックグラウンドで実行中。:queue で管理",
                    ).into());
                }
                _ => {}
            }
            return true;
        }
        if self.diff_job.is_some() {
            if key.code == KeyCode::Esc {
                if let Some(j) = &self.diff_job {
                    j.cancel.store(true, Ordering::Relaxed);
                }
            }
            return true;
        }
        false
    }

    /// 文字の大きさ・反対側への移動・ファイルの切り替え・ペインの大きさのキーを処理する。処理した場合に true を返す。
    fn window_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let editing = matches!(self.popup, Popup::Viewer { editing: true, .. });
        // Ctrl+- と Ctrl++ は、どこからでも端末の文字の大きさを1段変える。
        if ctrl
            && matches!(
                key.code,
                KeyCode::Char('-') | KeyCode::Char('+') | KeyCode::Char('=') | KeyCode::Char('_')
            )
            && !editing
        {
            let bigger = matches!(key.code, KeyCode::Char('+') | KeyCode::Char('='));
            self.font_step(if bigger { 1 } else { -1 });
            return true;
        }
        // Tab は反対側の一覧かエディタへ移る。端末・編集中・入力欄では Tab を文字として残す。
        if key.code == KeyCode::Tab
            && !ctrl
            && !alt
            && matches!(self.popup, Popup::None | Popup::Viewer { .. })
            && !editing
            && !self.viewer_prompt_is_open()
            && self.focused != FocusedPane::Shell
            && self.mode != Mode::Command
            && self.mode != Mode::Filter
        {
            // 浮かせたパネルはウィンドウを覆うため、移る先が無い。
            let floating =
                matches!(self.popup, Popup::Viewer { .. }) && self.viewer_dock.is_none();
            if !floating {
                self.focus(match self.focused {
                    FocusedPane::Left => FocusedPane::Right,
                    _ => FocusedPane::Left,
                });
                return true;
            }
        }
        // Shift+Tab は、フォーカスのあるパネルで開いているファイルを切り替える。
        if key.code == KeyCode::BackTab
            && !ctrl
            && !alt
            && matches!(self.popup, Popup::Viewer { .. })
            && !editing
            && !self.viewer_prompt_is_open()
            && self.viewer_dock == Some(self.focused)
        {
            self.viewer_switch_tab(true);
            return true;
        }
        // Ctrl+Shift+矢印でペインの大きさを変える。ウィンドウの配置の操作のため、エディタより先に見る。
        if ctrl
            && key.modifiers.contains(KeyModifiers::SHIFT)
            && matches!(key.code, KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down)
        {
            self.resize_split(key.code);
            return true;
        }
        false
    }

    /// キーの説明書・スニペット・拡大のキーを、どのペインからでも処理する。処理した場合に true を返す。
    fn global_key(&mut self, key: KeyEvent) -> bool {
        // Ctrl+. と `?` は説明書を開く。文字を入力している場面では `?` を文字として残す。
        if self.key_is_a_command()
            && ((key.code == KeyCode::Char('.') && key.modifiers.contains(KeyModifiers::CONTROL))
                || (key.code == KeyCode::Char('?') && !key.modifiers.contains(KeyModifiers::CONTROL)))
        {
            self.open_manual();
            return true;
        }
        // Ctrl+Shift+Enter は、端末にフォーカスがある間もスニペットの一覧を開く。
        if key.code == KeyCode::Enter
            && key.modifiers.contains(KeyModifiers::CONTROL)
            && key.modifiers.contains(KeyModifiers::SHIFT)
        {
            self.start_snippets();
            return true;
        }
        // F12 は拡大し、Shift+F12 は端末の分割の1つだけを拡大する。端末で全画面のアプリが動く間は、アプリへ渡す。
        if key.code == KeyCode::F(12) {
            let shell_fullscreen =
                self.focused == FocusedPane::Shell && self.shell.active_modes().0;
            if key.modifiers.contains(KeyModifiers::SHIFT) {
                if self.focused == FocusedPane::Shell && !shell_fullscreen {
                    self.toggle_pane_zoom_animated();
                    return true;
                }
            } else if !shell_fullscreen {
                self.toggle_zoom();
                return true;
            }
        }
        false
    }

    pub(crate) fn handle_popup_key(&mut self, key: KeyEvent) -> Result<()> {
        // Every popup with a keymap of its own handles the key. The rest — the
        // confirm and notice dialogs — fall through to the one keymap they
        // share. Mirrors how `draw_popup` dispatches the same set.
        match self.popup {
            Popup::Palette { .. } => self.palette_key(key),
            Popup::AiChat { .. } => self.ai_chat_key(key),
            Popup::AiHistory { .. } => self.ai_history_key(key),
            Popup::Toggles { .. } => self.toggles_key(key),
            Popup::OpQueue { .. } => self.op_queue_key(key),
            Popup::ContextMenu { .. } => self.context_menu_key(key),
            Popup::SshHosts { .. } => self.ssh_hosts_key(key),
            Popup::SshUsers { .. } => self.ssh_users_key(key),
            Popup::Snippets { .. } => self.snippets_key(key),
            Popup::RemoteBrowser { .. } => self.remote_browser_key(key),
            Popup::LocalDest { .. } => self.local_dest_key(key),
            Popup::ThemePicker { .. } => self.theme_picker_key(key),
            Popup::FindResults { .. } => self.find_results_key(key),
            Popup::GrepReplace(_) => self.grep_replace_key(key),
            Popup::DestPicker { .. } => self.dest_picker_key(key),
            Popup::ImageView { .. } => self.image_view_key(key),
            Popup::DirCompare { .. } => self.dir_compare_key(key),
            Popup::Diff { .. } => self.diff_key(key),
            Popup::DiskUsage { .. } => self.disk_usage_key(key),
            Popup::Archive { .. } => self.archive_key(key),
            Popup::GitLog { .. } => self.git_log_key(key),
            Popup::Macros { .. } => self.macros_key(key),
            Popup::SortPicker { .. } => self.sort_picker_key(key),
            Popup::ColorPicker { .. } => self.color_picker_key(key),
            Popup::Manual { .. } => self.manual_key(key),
            Popup::Report { .. } => self.report_key(key),
            Popup::Shortcuts { .. } => self.shortcuts_key(key),
            Popup::ConfirmClose { .. } => self.confirm_close_key(key),
            Popup::ConfirmNewTab { .. } => self.confirm_new_tab_key(key),
            Popup::ConfirmRetry { .. } => self.confirm_retry_key(key),
            Popup::AiShellConfirm { .. } => self.ai_shell_confirm_key(key),
            Popup::CommitMessage { .. } => self.commit_message_key(key),
            Popup::DupeReview { .. } => self.dupe_review_key(key),
            Popup::RenameReview { .. } => self.rename_review_key(key),
            Popup::TextInput { .. } => self.text_input_key(key),
            Popup::Search { .. } => self.search_key(key),
            Popup::Viewer { .. } => self.handle_viewer_key(key),
            Popup::Notice { .. } => self.notice_key(key),
            Popup::EncodingPicker { .. } => self.encoding_picker_key(key),
            Popup::History { .. } => self.history_key(key),
            _ => self.confirm_dialog_key(key),
        }
    }

    /// The confirm and notice dialogs: they differ only in their wording,
    /// so they share one y / n / Enter keymap rather than each repeating it.
    fn confirm_dialog_key(&mut self, key: KeyEvent) -> Result<()> {
        if matches!(self.popup, Popup::ConfirmQuit) {
            match key.code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    self.popup = Popup::None;
                    self.should_quit = true;
                }
                KeyCode::Char('n') | KeyCode::Esc => { self.popup = Popup::None; }
                _ => {}
            }
            return Ok(());
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('n') => {
                // A cancelled copy-across restores the comparison it came from;
                // everything else just closes.
                if matches!(self.popup, Popup::ConfirmDiffCopy { .. }) {
                    self.cancel_diff_copy();
                } else if matches!(self.popup, Popup::ConfirmShortcutDelete { .. }) {
                    self.cancel_shortcut_delete();
                } else if matches!(self.popup, Popup::ConfirmDirSync { .. }) {
                    self.cancel_dir_sync();
                } else {
                    self.popup = Popup::None;
                }
                Ok(())
            }
            // Enter is the same as `y` here: the plain "yes" everyone reaches
            // for. (Overwrite/permanent stays on its own key so it is never
            // the accidental default.)
            KeyCode::Char('y') | KeyCode::Enter => match &self.popup {
                // 「大きいけど落とすか」に はい。承知を立てて、同じ2つで
                // やり直す（`start_remote_diff`）。
                Popup::ConfirmFetchDiff { .. } => {
                    self.dismiss_to_viewer();
                    if let Some((a, b)) = self.diff_fetch_pending.take() {
                        self.diff_fetch_agreed = true;
                        self.start_remote_diff(&a, &b);
                    }
                    Ok(())
                }
                Popup::ConfirmDelete { .. } => self.finish_delete(DeleteMode::Trash),
                Popup::ConfirmZipAdd { .. } => self.confirm_zip_add(),
                Popup::ConfirmZipDelete { .. } => self.confirm_zip_delete(),
                Popup::ConfirmNoBom { .. } => self.confirm_nobom(),
                Popup::ConfirmTransfer { .. } => self.finish_transfer(Conflict::Skip),
                Popup::ConfirmDiscard { .. } => { self.git_discard(); Ok(()) }
                Popup::ConfirmDiffCopy { .. } => { self.confirm_diff_copy(); Ok(()) }
                Popup::ConfirmShortcutDelete { .. } => { self.confirm_shortcut_delete(); Ok(()) }
                Popup::ConfirmDirSync { .. } => { self.confirm_dir_sync(); Ok(()) }
                Popup::ConfirmRemoteDelete { .. } => { self.confirm_remote_delete(); Ok(()) }
                Popup::ConfirmRemoteMove { .. } => { self.confirm_remote_move(); Ok(()) }
                Popup::ConfirmSnippet { cmd, enter, .. } => {
                    let (cmd, enter) = (cmd.clone(), *enter);
                    self.popup = Popup::None;
                    self.deliver_snippet(&cmd, enter);
                    Ok(())
                }
                Popup::Notice { .. } => {
                    self.popup = Popup::None;
                    self.restore_viewer();
                    Ok(())
                }
                _ => Ok(()),
            },
            // `a` is the "I really mean it" variant: overwrite for transfers,
            // unrecoverable delete instead of a trip through the trash.
            KeyCode::Char('a') => match &self.popup {
                Popup::ConfirmDelete { .. } => self.finish_delete(DeleteMode::Permanent),
                Popup::ConfirmTransfer { .. } => self.finish_transfer(Conflict::Overwrite),
                _ => Ok(()),
            },
            // A single-item move/copy can be renamed on the way: `r` opens an
            // editable name seeded with the destination filename.
            KeyCode::Char('r') => {
                if let Popup::ConfirmTransfer { op, targets, dest, .. } = &self.popup {
                    if targets.len() == 1 {
                        let op = *op;
                        let src = targets[0].clone();
                        let dest = dest.clone();
                        let name =
                            src.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                        self.open_popup(text_input(
                            match op { PendingOp::Move => "move as", PendingOp::Copy => "copy as" },
                            "new name in the destination:",
                            name,
                            InputKind::TransferAs { op, src, dest_dir: dest },
                        ));
                    } else {
                        self.message = Some(tr(self.lang, "rename applies to a single item", "リネームは1件ずつです").into());
                    }
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn text_input_key(&mut self, key: KeyEvent) -> Result<()> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // クリップボードと Esc は、入力欄を借りる前に処理する。どちらも `App` 全体を使うためである。
        if ctrl && matches!(key.code, KeyCode::Char('v') | KeyCode::Char('V')) {
            self.text_input_paste();
            return Ok(());
        }
        if ctrl {
            match key.code {
                KeyCode::Char('c') | KeyCode::Char('C') => return self.input_copy(false),
                KeyCode::Char('x') | KeyCode::Char('X') => return self.input_copy(true),
                KeyCode::Char('v') | KeyCode::Char('V') => return self.input_paste(),
                _ => {}
            }
        }
        if key.code == KeyCode::Esc {
            self.text_input_escape();
            return Ok(());
        }
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let Popup::TextInput { buffer, cursor, select_all, kind, .. } = &mut self.popup else {
            return Ok(());
        };
        let multiline = kind.is_multiline();
        let len = buffer.chars().count();
        // 移動とコピーのほかの操作は、全選択した文字を置き換える。
        let selected = std::mem::take(select_all);
        let newline = (key.code == KeyCode::Enter && (shift || alt))
            || (key.code == KeyCode::Char('j') && ctrl);
        match key.code {
            // 複数行の欄では、Shift+Enter・Alt+Enter・Ctrl+J で改行を入れる。Enter だけなら確定する。
            KeyCode::Enter | KeyCode::Char('j') if multiline && newline => {
                if selected {
                    buffer.clear();
                    *cursor = 0;
                }
                insert_char_at(buffer, cursor, '\n');
                Ok(())
            }
            KeyCode::Enter => { self.finish_text_input()}
            KeyCode::Left => { *cursor = cursor.saturating_sub(1); Ok(())}
            KeyCode::Right => { *cursor = (*cursor + 1).min(len); Ok(())}
            KeyCode::Home => { *cursor = 0; Ok(())}
            KeyCode::End => { *cursor = len; Ok(())}
            // Ctrl+A はデスクトップの入力欄と同じく全選択である。行頭へは Home で移る。
            KeyCode::Char('a') | KeyCode::Char('A') if ctrl => {
                *select_all = len > 0;
                *cursor = len;
                Ok(())
            }
            KeyCode::Backspace | KeyCode::Delete if selected => {
                buffer.clear();
                *cursor = 0;
                Ok(())
            }
            KeyCode::Backspace => { backspace_at(buffer, cursor); Ok(())}
            KeyCode::Delete => { delete_at(buffer, cursor); Ok(())}
            // Ctrl と字の組み合わせは、字を入力しない。
            KeyCode::Char(_) if ctrl => Ok(()),
            KeyCode::Char(c) => {
                if selected {
                    buffer.clear();
                    *cursor = 0;
                }
                insert_char_at(buffer, cursor, c);
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// クリップボードの文字を、入力欄のカーソルの位置へ貼り付ける。末尾の改行は除く。
    fn text_input_paste(&mut self) {
        let text = self.clipboard_text();
        if let Popup::TextInput { buffer, cursor, .. } = &mut self.popup {
            match text {
                Some(t) => insert_str_at(buffer, cursor, t.trim_end_matches(['\r', '\n'])),
                None => self.message = Some(tr(self.lang, "clipboard has no text", "クリップボードにテキストがありません").into()),
            }
        }
    }

    /// 入力欄を閉じ、入力欄を開く前の画面へ戻る。コマンドの手直しの欄は、元のコマンドの確認へ戻る。
    fn text_input_escape(&mut self) {
        let back = match &self.popup {
            Popup::TextInput {
                kind: InputKind::AiShellRefine { description, rejected },
                ..
            } => Popup::AiShellConfirm {
                command: rejected.clone(),
                description: description.clone(),
            },
            // ほかの欄は、欄の下にあったパネルへ戻る。空にすると、未保存の編集ごとファイルが消えるためである。
            _ => {
                self.dismiss_to_viewer();
                return;
            }
        };
        self.popup = back;
    }

    /// `Ctrl+C` / `Ctrl+X` in a text field. Copies the selection, or the whole
    /// line when nothing is selected — an address bar people mean to copy is
    /// almost never half an address.
    fn input_copy(&mut self, cut: bool) -> Result<()> {
        let Popup::TextInput { buffer, cursor, select_all, .. } = &mut self.popup else {
            return Ok(());
        };
        if buffer.is_empty() {
            return Ok(());
        }
        let text = buffer.clone();
        if cut {
            buffer.clear();
            *cursor = 0;
            *select_all = false;
        }
        if let Some(cb) = self.clipboard.as_mut() {
            let _ = cb.set_text(text);
        }
        Ok(())
    }

    /// `Ctrl+V`. Replaces the selection, or inserts at the caret.
    fn input_paste(&mut self) -> Result<()> {
        let Some(text) = self.clipboard_text() else { return Ok(()) };
        // One line: a field is one line, and a pasted newline would otherwise
        // arrive as an invisible character that breaks the path silently.
        let text: String = text.lines().next().unwrap_or_default().to_string();
        let Popup::TextInput { buffer, cursor, select_all, .. } = &mut self.popup else {
            return Ok(());
        };
        if std::mem::take(select_all) {
            buffer.clear();
            *cursor = 0;
        }
        for c in text.chars() {
            insert_char_at(buffer, cursor, c);
        }
        Ok(())
    }

    fn search_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::Search { buffer } = &mut self.popup else { return Ok(()) };
            match key.code {
                KeyCode::Esc => {
                    self.popup = Popup::None;
                    self.mode = Mode::Normal;
                    Ok(())
                }
                KeyCode::Enter => { self.finish_search(); Ok(())}
                KeyCode::Backspace => { buffer.pop(); Ok(())}
                // Up/Down walk the matches while the box is still open, so
                // several files with the same substring can be visited without
                // closing and reopening the search.
                KeyCode::Down | KeyCode::Up => {
                    let forward = key.code == KeyCode::Down;
                    let q = buffer.trim().to_string();
                    if !q.is_empty() {
                        self.last_search_query = Some(q);
                        self.jump_to_next_match(forward);
                    }
                    Ok(())
                }
                // Without this guard every Ctrl+<key> typed its bare letter, so
                // Ctrl+V put a "v" in the search box. The text-input field has
                // carried the same guard, and the same comment, for as long.
                KeyCode::Char(_) if key.modifiers.contains(KeyModifiers::CONTROL) => Ok(()),
                KeyCode::Char(c) => { buffer.push(c); Ok(())}
                _ => Ok(()),
            }
    }

        /// A notice (op results, attributes, checksums, wc…) can be copied
        /// whole with `y`, so a hash or a path can be lifted out of it.
    fn notice_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::Notice { lines } = &self.popup else { return Ok(()) };
            match key.code {
                KeyCode::Char('y') | KeyCode::Char('c') => {
                    let text = lines.join("\n");
                    if let Some(cb) = self.clipboard.as_mut() {
                        let _ = cb.set_text(text);
                    }
                    self.message = Some(tr(self.lang, "copied", "コピーしました").into());
                    self.popup = Popup::None;
                    self.restore_viewer();
                    Ok(())
                }
                KeyCode::Enter | KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('q') => {
                    self.popup = Popup::None;
                    // Back to the file, when the notice was raised over one —
                    // `?` in the viewer being the case that matters.
                    self.restore_viewer();
                    Ok(())
                }
                _ => Ok(()),
            }
    }

    fn encoding_picker_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::EncodingPicker { cursor, .. } = &mut self.popup else { return Ok(()) };
            let n = cian_core::viewer::TextEncoding::ALL.len();
            match key.code {
                KeyCode::Char('j') | KeyCode::Down => {
                    *cursor = (*cursor + 1) % n;
                    Ok(())
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    *cursor = (*cursor + n - 1) % n;
                    Ok(())
                }
                KeyCode::Esc | KeyCode::Char('q') => {
                    // Cancel: restore a stashed viewer unchanged, else just close.
                    self.finish_encoding_pick(None);
                    Ok(())
                }
                KeyCode::Enter => {
                    let enc = cian_core::viewer::TextEncoding::ALL[*cursor];
                    self.finish_encoding_pick(Some(enc));
                    Ok(())
                }
                _ => Ok(()),
            }
    }

    fn history_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::History { cursor, entries } = &mut self.popup else { return Ok(()) };
            match key.code {
                KeyCode::Esc => { self.popup = Popup::None; Ok(())}
                KeyCode::Enter => { self.finish_history()}
                KeyCode::Char('j') | KeyCode::Down => {
                    if *cursor + 1 < entries.len() { *cursor += 1; }
                    Ok(())
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    if *cursor > 0 { *cursor -= 1; }
                    Ok(())
                }
                // `a` bookmarks the highlighted path as a shortcut: the target
                // is filled in for you, and you just type a name.
                KeyCode::Char('a') => {
                    let target = entries.get(*cursor).map(|p| p.display().to_string());
                    self.popup = Popup::None;
                    if let Some(t) = target {
                        self.pending_shortcut_target = Some(t);
                        self.start_shortcut_add(Vec::new(), false);
                    }
                    Ok(())
                }
                _ => Ok(()),
            }
    }

        /// The fuzzy picker (command palette / jump): type to filter, move with
        /// arrows or Ctrl+n/p, Enter runs/jumps, Esc closes.
    fn palette_key(&mut self, key: KeyEvent) -> Result<()> {
            let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
            match key.code {
                KeyCode::Esc => self.popup = Popup::None,
                KeyCode::Enter => self.palette_accept(),
                KeyCode::Down => self.palette_move(1),
                KeyCode::Up => self.palette_move(-1),
                KeyCode::Char('n') if ctrl => self.palette_move(1),
                KeyCode::Char('p') if ctrl => self.palette_move(-1),
                KeyCode::PageDown => self.palette_move(10),
                KeyCode::PageUp => self.palette_move(-10),
                KeyCode::Backspace => {
                    if let Popup::Palette { query, .. } = &mut self.popup {
                        query.pop();
                    }
                    self.palette_refilter();
                }
                KeyCode::Char(c) if !ctrl => {
                    if let Popup::Palette { query, .. } = &mut self.popup {
                        query.push(c);
                    }
                    self.palette_refilter();
                }
                _ => {}
            }
        Ok(())
    }

    fn ai_chat_key(&mut self, key: KeyEvent) -> Result<()> {
            let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
            let alt = key.modifiers.contains(KeyModifiers::ALT);
            let shift = key.modifiers.contains(KeyModifiers::SHIFT);
            match key.code {
                KeyCode::Esc => {
                    // A streaming answer: first Esc stops it (and leaves the chat
                    // open); a second Esc then closes. Otherwise close, keeping the
                    // conversation recoverable from the history picker.
                    if !self.cancel_ai_pending() {
                        self.archive_current_ai_chat();
                        self.popup = Popup::None;
                        // Back to the file the question was about, if it was
                        // asked from the viewer.
                        self.restore_viewer();
                    }
                }
                // Ctrl+R opens the conversation history; Ctrl+N starts a fresh
                // one (tucking the current away first).
                KeyCode::Char('r') if ctrl => self.open_ai_history(),
                KeyCode::Char('n') if ctrl => self.new_ai_chat(),
                // Shift+Enter inserts a newline (multi-line questions); plain
                // Enter sends. Alt+Enter and Ctrl+J do the same, as fallbacks for
                // terminals that don't report Shift with Enter (macOS Terminal;
                // iTerm2 needs the kitty protocol, Windows console reports it).
                KeyCode::Enter if shift || alt => {
                    if let Popup::AiChat { input, sel, .. } = &mut self.popup {
                        input.push('\n');
                        *sel = None;
                    }
                }
                KeyCode::Char('j') if ctrl => {
                    if let Popup::AiChat { input, sel, .. } = &mut self.popup {
                        input.push('\n');
                        *sel = None;
                    }
                }
                KeyCode::Enter => self.send_ai_message(),
                KeyCode::PageUp | KeyCode::Up => {
                    if let Popup::AiChat { scroll, .. } = &mut self.popup {
                        *scroll = scroll.saturating_sub(3);
                    }
                }
                KeyCode::PageDown | KeyCode::Down => {
                    if let Popup::AiChat { scroll, .. } = &mut self.popup {
                        *scroll = scroll.saturating_add(3);
                    }
                }
                KeyCode::Char('u') if ctrl => {
                    if let Popup::AiChat { input, .. } = &mut self.popup {
                        input.clear();
                    }
                }
                // Ctrl+V pastes whatever is on the clipboard: a screenshot
                // becomes an attachment, text becomes text. One key, because
                // "paste" is one idea — the user should not have to know which
                // kind of thing they copied.
                KeyCode::Char('v') if ctrl => self.paste_into_chat(),
                // Alt+V is the same paste, for terminals that swallow Ctrl+V
                // to do their own (Windows Terminal binds it by default, and
                // then the key never reaches us).
                KeyCode::Char('v') if alt => self.paste_into_chat(),
                // Ctrl+Y copies the current selection, or the last reply if none.
                KeyCode::Char('y') if ctrl => self.copy_ai_text(),
                KeyCode::Char('c') if ctrl => self.copy_ai_text(),
                KeyCode::Char(_) if ctrl => {}
                KeyCode::Backspace => {
                    if let Popup::AiChat { input, sel, .. } = &mut self.popup {
                        input.pop();
                        *sel = None;
                    }
                }
                KeyCode::Char(c) => {
                    if let Popup::AiChat { input, sel, .. } = &mut self.popup {
                        input.push(c);
                        *sel = None; // typing dismisses a selection
                    }
                }
                _ => {}
            }
        Ok(())
    }

    fn ai_history_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::AiHistory { cursor } = &mut self.popup else { return Ok(()) };
            let n = self.ai_history.len();
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.popup = Popup::None,
                KeyCode::Char('j') | KeyCode::Down => {
                    if n > 0 { *cursor = (*cursor + 1).min(n - 1); }
                }
                KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
                KeyCode::Char('g') | KeyCode::Home => *cursor = 0,
                KeyCode::Char('G') | KeyCode::End => *cursor = n.saturating_sub(1),
                KeyCode::Enter | KeyCode::Char('l') => {
                    let i = *cursor;
                    self.load_ai_conversation(i);
                }
                KeyCode::Char('d') | KeyCode::Char('x') => {
                    let i = *cursor;
                    self.delete_ai_conversation(i);
                    // Keep the cursor in range after a removal.
                    if let Popup::AiHistory { cursor } = &mut self.popup {
                        let len = self.ai_history.len();
                        *cursor = (*cursor).min(len.saturating_sub(1));
                    }
                }
                _ => {}
            }
        Ok(())
    }

    /// The `:queue` popup: j/k move, x stops/removes (x again abandons a
    /// deaf worker), Esc closes. Rows shift under it as ops finish; the
    /// cursor is clamped at render time by the row count.
    fn op_queue_key(&mut self, key: KeyEvent) -> Result<()> {
        let rows = 1 + self.op_queue.len();
        let Popup::OpQueue { cursor } = &mut self.popup else { return Ok(()) };
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => self.dismiss_to_viewer(),
            KeyCode::Char('j') | KeyCode::Down => *cursor = (*cursor + 1).min(rows.saturating_sub(1)),
            KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
            KeyCode::Char('x') | KeyCode::Delete => {
                let row = *cursor;
                self.op_queue_kill(row);
            }
            _ => {}
        }
        Ok(())
    }

    fn toggles_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::Toggles { .. } = &self.popup else { return Ok(()) };
            match key.code {
                // Back to whatever the switches were raised over, the way
                // the manual and the menu both go back.
                KeyCode::Esc | KeyCode::Char('q') => self.dismiss_to_viewer(),
                KeyCode::Char('j') | KeyCode::Down => self.toggles_move(1),
                KeyCode::Char('k') | KeyCode::Up => self.toggles_move(-1),
                // Enter / Space flip the highlighted switch, keeping the menu up.
                KeyCode::Enter | KeyCode::Char(' ') => self.toggles_apply(),
                _ => {}
            }
        Ok(())
    }

    fn context_menu_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::ContextMenu { items, cursor, .. } = &mut self.popup else { return Ok(()) };
            let n = items.len();
            match key.code {
                // Esc / q / ← climb out of a submenu, or close at the top.
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Left | KeyCode::Char('h') => {
                    self.menu_back()
                }
                KeyCode::Char('j') | KeyCode::Down => *cursor = (*cursor + 1) % n,
                KeyCode::Char('k') | KeyCode::Up => *cursor = (*cursor + n - 1) % n,
                // → / l drills into a group.
                KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                    let item = items[*cursor];
                    if key.code != KeyCode::Enter && !item.is_group() {
                        return Ok(()); // →/l only acts on groups
                    }
                    return self.run_menu_item(item);
                }
                _ => {}
            }
        Ok(())
    }

    fn ssh_hosts_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::SshHosts { cursor, filter } = &mut self.popup else { return Ok(()) };
            match key.code {
                // Cancelling the picker abandons any transfer being set up, so
                // a later plain :ssh does not get routed into SFTP.
                KeyCode::Esc => {
                    self.popup = Popup::None;
                    self.scp_dir = None;
                }
                KeyCode::Down => *cursor += 1,
                KeyCode::Up => *cursor = cursor.saturating_sub(1),
                // F2: skip the configured list and type server/user/password by
                // hand (#2). Works for both a plain login and a transfer.
                KeyCode::F(2) => {
                    self.start_manual_ssh();
                    return Ok(());
                }
                KeyCode::Backspace => {
                    filter.pop();
                    *cursor = 0;
                }
                KeyCode::Enter => {
                    let (cursor, filter) = (*cursor, filter.clone());
                    let picked = self.ssh_matches(&filter).get(cursor).map(|(i, _)| *i);
                    if let Some(i) = picked {
                        // A host with one user needs no second stage.
                        let users = self.config.ssh_hosts[i].users.clone();
                        if users.len() == 1 {
                            let only = users[0].name.clone();
                            self.popup = Popup::None;
                            if self.scp_dir.is_some() {
                                self.scp_after_pick(i, &only);
                            } else {
                                self.ssh_connect(i, &only);
                            }
                        } else {
                            self.open_popup(Popup::SshUsers { host: i, cursor: 0 });
                        }
                    }
                }
                // Typing filters; there is no other use for plain characters
                // here, so no modifier is needed to start searching.
                KeyCode::Char(c) => {
                    filter.push(c);
                    *cursor = 0;
                }
                _ => {}
            }
            // Keep the cursor inside the filtered list.
            if let Popup::SshHosts { cursor, filter } = &mut self.popup {
                let n = self.config.ssh_hosts.iter().filter(|h| {
                    let needle = filter.to_lowercase();
                    needle.is_empty()
                        || h.name.to_lowercase().contains(&needle)
                        || h.host.to_lowercase().contains(&needle)
                }).count();
                *cursor = (*cursor).min(n.saturating_sub(1));
            }
        Ok(())
    }

    fn ssh_users_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::SshUsers { host, cursor } = &mut self.popup else { return Ok(()) };
            let n = self.config.ssh_hosts.get(*host).map(|h| h.users.len()).unwrap_or(0);
            if n == 0 {
                self.popup = Popup::None;
                return Ok(());
            }
            match key.code {
                // Esc steps back to the host list rather than closing outright.
                KeyCode::Esc => self.open_popup(Popup::SshHosts { cursor: 0, filter: String::new() }),
                KeyCode::Char('j') | KeyCode::Down => *cursor = (*cursor + 1) % n,
                KeyCode::Char('k') | KeyCode::Up => *cursor = (*cursor + n - 1) % n,
                KeyCode::Enter => {
                    let (h, c) = (*host, *cursor);
                    let user = self.config.ssh_hosts[h].users[c].name.clone();
                    self.popup = Popup::None;
                    if self.scp_dir.is_some() {
                        self.scp_after_pick(h, &user);
                    } else {
                        self.ssh_connect(h, &user);
                    }
                }
                _ => {}
            }
        Ok(())
    }

    fn snippets_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::Snippets { cursor, filter } = &mut self.popup else { return Ok(()) };
            match key.code {
                KeyCode::Esc => self.popup = Popup::None,
                KeyCode::Down => *cursor += 1,
                KeyCode::Up => *cursor = cursor.saturating_sub(1),
                KeyCode::Backspace => { filter.pop(); *cursor = 0; }
                KeyCode::Enter => {
                    let (cursor, filter) = (*cursor, filter.clone());
                    if let Some(i) = self.snippet_matches(&filter).get(cursor).map(|(i, _)| *i) {
                        // send_snippet either opens a confirm (leave it up) or
                        // delivers to the shell (the picker has done its job).
                        self.send_snippet(i);
                        if matches!(self.popup, Popup::Snippets { .. }) {
                            self.popup = Popup::None;
                        }
                    }
                }
                // Typing filters the list.
                KeyCode::Char(c) => { filter.push(c); *cursor = 0; }
                _ => {}
            }
            // Keep the cursor inside the filtered list. Count via `config`
            // (a disjoint field) so it does not clash with the `popup` borrow.
            if let Popup::Snippets { cursor, filter } = &mut self.popup {
                let needle = filter.to_lowercase();
                let n = self.config.snippets.iter().filter(|s| {
                    needle.is_empty()
                        || s.name.to_lowercase().contains(&needle)
                        || s.cmd.to_lowercase().contains(&needle)
                }).count();
                *cursor = (*cursor).min(n.saturating_sub(1));
            }
        Ok(())
    }

    fn remote_browser_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::RemoteBrowser { entries, cursor, purpose, .. } = &mut self.popup else { return Ok(()) };
            let n = entries.len();
            let uploading = *purpose == BrowsePurpose::Upload;
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    self.popup = Popup::None;
                    self.scp_target = None;
                    self.scp_pending = None;
                    self.remote_ls = None;
                }
                KeyCode::Char('j') | KeyCode::Down => { if n > 0 { *cursor = (*cursor + 1).min(n - 1); } }
                KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
                KeyCode::Char('g') | KeyCode::Home => *cursor = 0,
                KeyCode::Char('G') | KeyCode::End => *cursor = n.saturating_sub(1),
                // A server directory can be thousands of names long, and
                // walking one a line at a time is not walking, it is waiting.
                KeyCode::PageDown | KeyCode::Char('f') => {
                    if n > 0 {
                        *cursor = (*cursor + 10).min(n - 1);
                    }
                }
                KeyCode::PageUp | KeyCode::Char('b') => *cursor = cursor.saturating_sub(10),
                KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => self.remote_browser_enter(),
                // Space marks a file to fetch — only meaningful when downloading.
                KeyCode::Char(' ') if !uploading => self.remote_browser_mark(),
                KeyCode::Char('-') | KeyCode::Backspace | KeyCode::Char('h') | KeyCode::Left => {
                    self.remote_browser_parent()
                }
                // `d` fetches the marked files; `u` drops the pending uploads here.
                KeyCode::Char('d') if !uploading => self.remote_browser_download(),
                KeyCode::Char('u') if uploading => self.remote_browser_upload_here(),
                _ => {}
            }
        Ok(())
    }

    fn local_dest_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::LocalDest { cursor, .. } = &mut self.popup else { return Ok(()) };
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => { self.popup = Popup::None; self.scp_target = None; }
                KeyCode::Char('j') | KeyCode::Down => *cursor = (*cursor + 1).min(3),
                KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
                KeyCode::Enter => {
                    let c = *cursor;
                    self.local_dest_pick(c);
                }
                _ => {}
            }
        Ok(())
    }

    fn theme_picker_key(&mut self, key: KeyEvent) -> Result<()> {
            match key.code {
                // Esc / q restore the theme we opened with; Enter keeps the
                // previewed one. j/k (and arrows) move and preview live.
                KeyCode::Esc | KeyCode::Char('q') => self.theme_picker_cancel(),
                KeyCode::Enter | KeyCode::Char('l') => self.theme_picker_commit(),
                KeyCode::Char('j') | KeyCode::Down => self.theme_picker_move(1),
                KeyCode::Char('k') | KeyCode::Up => self.theme_picker_move(-1),
                // Pane-scoped only: drop the override, follow the app theme.
                KeyCode::Char('x') => self.theme_picker_clear_pane(),
                _ => {}
            }
        Ok(())
    }

    fn find_results_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::FindResults { hits, cursor, .. } = &mut self.popup else { return Ok(()) };
            let n = hits.len();
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    self.popup = Popup::None;
                    self.stop_find();
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    if n > 0 {
                        *cursor = (*cursor + 1).min(n - 1);
                    }
                }
                KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
                KeyCode::Char('d') | KeyCode::PageDown => {
                    if n > 0 {
                        *cursor = (*cursor + 10).min(n - 1);
                    }
                }
                KeyCode::Char('u') | KeyCode::PageUp => *cursor = cursor.saturating_sub(10),
                KeyCode::Char('g') | KeyCode::Home => *cursor = 0,
                KeyCode::Char('G') | KeyCode::End => *cursor = n.saturating_sub(1),
                KeyCode::Enter => return self.open_find_hit(),
                // `r` replaces across everything the grep found — the bulk half
                // of the viewer's `:s`. Only for a content grep: a name search
                // matched filenames, and rewriting those is what `R` is for.
                KeyCode::Char('r') => return self.start_grep_replace(),
                // `p` panelizes: load the matches into the pane as a flat listing
                // so they can be marked and bulk-operated on, not just jumped to.
                KeyCode::Char('p') => {
                    let hits = if let Popup::FindResults { hits, .. } = &self.popup {
                        hits.clone()
                    } else {
                        Vec::new()
                    };
                    let label = self
                        .find_job
                        .as_ref()
                        .map(|j| match j.mode {
                            cian_core::search::Mode::Content => format!("grep: {}", j.query),
                            cian_core::search::Mode::Name => format!("find: {}", j.query),
                        })
                        .unwrap_or_else(|| tr(self.lang, "results", "検索結果").to_string());
                    self.popup = Popup::None;
                    self.stop_find();
                    self.panelize_active(label, &hits, false);
                }
                _ => {}
            }
        Ok(())
    }

    /// The grep-replace preview: walk the list, uncheck what the pattern got
    /// wrong, then Enter to write. Nothing has been written yet at this point,
    /// so Esc is always free.
    fn grep_replace_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::GrepReplace(plan) = &mut self.popup else { return Ok(()) };
        let n = plan.changes.len();
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.popup = Popup::None;
                self.message = Some(tr(self.lang, "replace cancelled. nothing was written", "置換を取り消しました。書き込みはしていません").into());
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if n > 0 {
                    plan.cursor = (plan.cursor + 1).min(n - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => plan.cursor = plan.cursor.saturating_sub(1),
            KeyCode::Char('d') | KeyCode::PageDown => {
                if n > 0 {
                    plan.cursor = (plan.cursor + 10).min(n - 1);
                }
            }
            KeyCode::Char('u') | KeyCode::PageUp => plan.cursor = plan.cursor.saturating_sub(10),
            KeyCode::Char('g') | KeyCode::Home => plan.cursor = 0,
            KeyCode::Char('G') | KeyCode::End => plan.cursor = n.saturating_sub(1),
            KeyCode::Char(' ') => {
                if let Some(c) = plan.changes.get_mut(plan.cursor) {
                    c.picked = !c.picked;
                }
                if n > 0 {
                    plan.cursor = (plan.cursor + 1).min(n - 1);
                }
            }
            // `a` flips the lot: off when everything is on, on otherwise, so
            // one key both clears the list and puts it back.
            KeyCode::Char('a') => {
                let all_on = plan.changes.iter().all(|c| c.picked);
                for c in &mut plan.changes {
                    c.picked = !all_on;
                }
            }
            // `f` unchecks the rest of the file under the cursor — the usual
            // shape of "not this one, it's generated".
            KeyCode::Char('f') => {
                let Some(path) = plan.changes.get(plan.cursor).map(|c| c.path.clone()) else {
                    return Ok(());
                };
                let on = plan.changes.iter().any(|c| c.path == path && c.picked);
                for c in plan.changes.iter_mut().filter(|c| c.path == path) {
                    c.picked = !on;
                }
            }
            KeyCode::Enter => return self.commit_grep_replace(),
            _ => {}
        }
        Ok(())
    }

    fn dest_picker_key(&mut self, key: KeyEvent) -> Result<()> {
            let n = self.dest_choices().len();
            let Popup::DestPicker { cursor, .. } = &mut self.popup else { return Ok(()) };
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.popup = Popup::None,
                KeyCode::Char('j') | KeyCode::Down => {
                    if n > 0 {
                        *cursor = (*cursor + 1).min(n - 1);
                    }
                }
                KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
                // Somewhere not in the list yet.
                KeyCode::Char('n') => {
                    let Popup::DestPicker { op, targets, .. } =
                        std::mem::replace(&mut self.popup, Popup::None)
                    else {
                        return Ok(());
                    };
                    self.open_popup(text_input(
                "destination",
                "copy/move to which directory:",
                self
                            .opposite_pane_cwd()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default(),
                InputKind::DestPath { op, targets },
            ));
                }
                KeyCode::Enter => {
                    let c = *cursor;
                    let Popup::DestPicker { op, targets, .. } =
                        std::mem::replace(&mut self.popup, Popup::None)
                    else {
                        return Ok(());
                    };
                    if let Some((_, dest)) = self.dest_choices().into_iter().nth(c) {
                        self.confirm_transfer(op, targets, dest);
                    }
                }
                _ => {}
            }
        Ok(())
    }

        /// The image preview: Esc/q close, Shift+Enter reveals it in the pane,
        /// `E` opens it in the external editor.
    fn image_view_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::ImageView { path, title, .. } = &self.popup else { return Ok(()) };
            let shift = key.modifiers.contains(KeyModifiers::SHIFT);
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.popup = Popup::None,
                KeyCode::Enter if shift => {
                    let path = path.clone();
                    self.popup = Popup::None;
                    self.reveal_path_in_pane(&path);
                }
                KeyCode::Char('E') => {
                    self.pending_edit = Some(crate::edit::PendingEdit {
                        path: path.clone(),
                        kind: crate::edit::EditKind::File {
                            title: title.clone(),
                            reopen_viewer: false,
                        },
                    });
                    self.popup = Popup::None;
                }
                _ => {}
            }
        Ok(())
    }

    fn dir_compare_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::DirCompare { entries, cursor, scroll, .. } = &mut self.popup else { return Ok(()) };
            let n = entries.len();
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.popup = Popup::None,
                KeyCode::Char('j') | KeyCode::Down => {
                    if n > 0 { *cursor = (*cursor + 1).min(n - 1); }
                }
                KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
                KeyCode::Char('d') | KeyCode::PageDown => *cursor = (*cursor + 20).min(n.saturating_sub(1)),
                KeyCode::Char('u') | KeyCode::PageUp => *cursor = cursor.saturating_sub(20),
                KeyCode::Char('g') | KeyCode::Home => *cursor = 0,
                KeyCode::Char('G') | KeyCode::End => *cursor = n.saturating_sub(1),
                // Jump both panes to the highlighted difference.
                KeyCode::Enter => self.dir_compare_goto(),
                // c/p copy the list; w saves it to the active pane.
                KeyCode::Char('c') | KeyCode::Char('p') => self.copy_diff(),
                KeyCode::Char('w') => self.start_diff_save_as(),
                // >/< copy the highlighted entry across to the other tree.
                KeyCode::Char('>') | KeyCode::Char('.') => self.dir_compare_copy(true),
                KeyCode::Char('<') | KeyCode::Char(',') => self.dir_compare_copy(false),
                // ]/[ sync the whole tree one way (make the other side match).
                KeyCode::Char(']') => self.dir_compare_sync(true),
                KeyCode::Char('[') => self.dir_compare_sync(false),
                _ => { let _ = scroll; }
            }
        Ok(())
    }

    fn diff_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::Diff { result, folded, fold, scroll, find, find_input, .. } = &mut self.popup else { return Ok(()) };
            // While typing a `/` search, keys build the query.
            if let Some(buf) = find_input {
                match key.code {
                    KeyCode::Esc => { *find_input = None; }
                    KeyCode::Enter => {
                        let q = buf.trim().to_string();
                        *find_input = None;
                        *find = if q.is_empty() { None } else { Some(q) };
                        self.diff_search_jump(true, true);
                    }
                    KeyCode::Backspace => { buf.pop(); }
                    KeyCode::Char(c) => buf.push(c),
                    _ => {}
                }
                return Ok(());
            }
            let rows: &[cian_core::diff::Row] = if *fold { folded } else { &result.rows };
            let last = rows.len().saturating_sub(1);
            let searching = find.is_some();
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => {
                    // Esc clears an active search first, then closes.
                    if find.is_some() { *find = None; } else { self.popup = Popup::None; }
                }
                KeyCode::Char('j') | KeyCode::Down => *scroll = (*scroll + 1).min(last),
                KeyCode::Char('k') | KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Char('d') | KeyCode::PageDown => *scroll = (*scroll + 20).min(last),
                KeyCode::Char('u') | KeyCode::PageUp => *scroll = scroll.saturating_sub(20),
                KeyCode::Char('g') | KeyCode::Home => *scroll = 0,
                KeyCode::Char('G') | KeyCode::End => *scroll = last,
                // `/` searches the diff text; n/N step matches while a search is
                // active, otherwise they step between differences (the default).
                KeyCode::Char('/') => { *find_input = Some(String::new()); }
                KeyCode::Char('n') if searching => self.diff_search_jump(true, false),
                KeyCode::Char('N') if searching => self.diff_search_jump(false, false),
                KeyCode::Char('n') => {
                    if let Some(i) =
                        rows.iter().enumerate().skip(*scroll + 1).find(|(_, r)| r.is_difference())
                    {
                        *scroll = i.0;
                    }
                }
                KeyCode::Char('N') => {
                    if let Some(i) = rows[..*scroll].iter().rposition(|r| r.is_difference()) {
                        *scroll = i;
                    }
                }
                KeyCode::Char('f') => {
                    *fold = !*fold;
                    // The row lists differ in length, so a kept offset would
                    // land somewhere unrelated.
                    *scroll = 0;
                }
                // c/p copy the diff as text; w saves it; e switches encoding.
                KeyCode::Char('c') | KeyCode::Char('p') => self.copy_diff(),
                KeyCode::Char('w') => self.start_diff_save_as(),
                KeyCode::Char('e') => self.open_diff_encoding_picker(),
                // x asks Carmine to explain what changed and why.
                KeyCode::Char('x') => self.explain_diff(),
                // >/< copy one side's file over the other (confirms).
                KeyCode::Char('>') | KeyCode::Char('.') => self.diff_copy(true),
                KeyCode::Char('<') | KeyCode::Char(',') => self.diff_copy(false),
                _ => {}
            }
        Ok(())
    }

    fn disk_usage_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::DiskUsage { entries, cursor, scroll, .. } = &mut self.popup else { return Ok(()) };
            let n = entries.len();
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.popup = Popup::None,
                KeyCode::Char('j') | KeyCode::Down => {
                    if n > 0 { *cursor = (*cursor + 1).min(n - 1); }
                }
                KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
                KeyCode::Char('d') | KeyCode::PageDown => *cursor = (*cursor + 15).min(n.saturating_sub(1)),
                KeyCode::Char('u') | KeyCode::PageUp => *cursor = cursor.saturating_sub(15),
                KeyCode::Char('g') | KeyCode::Home => *cursor = 0,
                KeyCode::Char('G') | KeyCode::End => *cursor = n.saturating_sub(1),
                // Enter/l/→ drill into a folder; -/←/Backspace climb up.
                KeyCode::Enter | KeyCode::Char('l') | KeyCode::Right => self.du_enter(),
                KeyCode::Char('-') | KeyCode::Backspace | KeyCode::Left => self.du_parent(),
                _ => { let _ = scroll; }
            }
        Ok(())
    }

    fn archive_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::Archive { members, cursor, .. } = &mut self.popup else { return Ok(()) };
            let n = members.len();
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.popup = Popup::None,
                KeyCode::Char('j') | KeyCode::Down => {
                    if n > 0 {
                        *cursor = (*cursor + 1).min(n - 1);
                    }
                }
                KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
                KeyCode::Char('g') | KeyCode::Home => *cursor = 0,
                KeyCode::Char('G') | KeyCode::End => *cursor = n.saturating_sub(1),
                KeyCode::Char('a') => self.extract_from_archive(true),
                KeyCode::Enter => self.extract_from_archive(false),
                _ => {}
            }
        Ok(())
    }

    fn git_log_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::GitLog { commits, cursor, scroll, dir, vcs, .. } = &mut self.popup else { return Ok(()) };
            let n = commits.len().max(1);
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.popup = Popup::None,
                KeyCode::Char('j') | KeyCode::Down => *cursor = (*cursor + 1).min(n - 1),
                KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
                KeyCode::Char('g') | KeyCode::Home => *cursor = 0,
                KeyCode::Char('G') | KeyCode::End => *cursor = n - 1,
                KeyCode::Enter => {
                    let hash = commits.get(*cursor).map(|c| c.hash.clone());
                    let dir = dir.clone();
                    let vcs = *vcs;
                    if let Some(h) = hash {
                        self.git_show_commit(&h, &dir, vcs);
                    }
                }
                _ => {
                    let _ = scroll;
                }
            }
        Ok(())
    }

    fn macros_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::Macros { cursor, names } = &mut self.popup else { return Ok(()) };
            let n = names.len().max(1);
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.popup = Popup::None,
                KeyCode::Char('j') | KeyCode::Down => *cursor = (*cursor + 1) % n,
                KeyCode::Char('k') | KeyCode::Up => *cursor = (*cursor + n - 1) % n,
                KeyCode::Enter => {
                    let idx = *cursor;
                    self.run_macro(idx);
                }
                _ => {}
            }
        Ok(())
    }

    fn sort_picker_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::SortPicker { cursor } = &mut self.popup else { return Ok(()) };
            let n = SortKey::ALL.len();
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.popup = Popup::None,
                KeyCode::Char('j') | KeyCode::Down => *cursor = (*cursor + 1) % n,
                KeyCode::Char('k') | KeyCode::Up => *cursor = (*cursor + n - 1) % n,
                KeyCode::Enter => {
                    let key = SortKey::ALL[*cursor];
                    self.popup = Popup::None;
                    self.apply_sort_key(key);
                }
                // Direct picks, so the picker is skippable once memorised.
                KeyCode::Char('n') => { self.popup = Popup::None; self.apply_sort_key(SortKey::Name); }
                KeyCode::Char('s') => { self.popup = Popup::None; self.apply_sort_key(SortKey::Size); }
                KeyCode::Char('d') => { self.popup = Popup::None; self.apply_sort_key(SortKey::Modified); }
                KeyCode::Char('e') => { self.popup = Popup::None; self.apply_sort_key(SortKey::Extension); }
                _ => {}
            }
        Ok(())
    }

    fn color_picker_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::ColorPicker { pane, cursor } = &mut self.popup else { return Ok(()) };
            let n = pane_bg_presets().len();
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => self.popup = Popup::None,
                KeyCode::Char('j') | KeyCode::Down => *cursor = (*cursor + 1) % n,
                KeyCode::Char('k') | KeyCode::Up => *cursor = (*cursor + n - 1) % n,
                KeyCode::Enter => {
                    let (pane, idx) = (*pane, *cursor);
                    let color = pane_bg_presets()[idx].1;
                    match pane {
                        // Only the split pane that was clicked, not the panel.
                        FocusedPane::Shell => self.shell.set_active_pane_bg(color),
                        _ => {
                            if let Some(slot) = Self::bg_slot(pane) {
                                self.pane_bg[slot] = color;
                            }
                        }
                    }
                    self.popup = Popup::None;
                }
                _ => {}
            }
        Ok(())
    }

    fn manual_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::Manual { scroll, .. } = &mut self.popup else { return Ok(()) };
            // The renderer clamps `scroll` to the last full page each frame, so
            // overshooting here is safe — and necessary, because the entries
            // are wrapped to the popup's width and only the renderer knows how
            // many rows that came to. `G` used to stop at the count of
            // unwrapped entries, which is short of the end whenever anything
            // wrapped.
            let last = usize::MAX;
            match key.code {
                // Back to whatever the manual was raised over — the panel, when
                // it was opened beside one. `menu_back` does the same for the
                // menu; this was the one way out that did not.
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q') => self.dismiss_to_viewer(),
                KeyCode::Char('j') | KeyCode::Down => *scroll = (*scroll + 1).min(last),
                KeyCode::Char('k') | KeyCode::Up => *scroll = scroll.saturating_sub(1),
                KeyCode::Char('d') | KeyCode::PageDown => *scroll = (*scroll + 10).min(last),
                KeyCode::Char('u') | KeyCode::PageUp => *scroll = scroll.saturating_sub(10),
                KeyCode::Char('g') | KeyCode::Home => *scroll = 0,
                KeyCode::Char('G') | KeyCode::End => *scroll = last,
                _ => {}
            }
        Ok(())
    }

    /// A scrolling report reads like the manual, except Esc puts back whatever
    /// it was raised over (the file being viewed, for the viewer's `?`).
    fn report_key(&mut self, key: KeyEvent) -> Result<()> {
        if matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) {
            if let Popup::Report { back, .. } = &mut self.popup {
                let back = std::mem::replace(&mut **back, Popup::None);
                self.popup = back;
            }
            return Ok(());
        }
        let Popup::Report { lines, scroll, .. } = &mut self.popup else { return Ok(()) };
        let last = lines.len().saturating_sub(1);
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => *scroll = (*scroll + 1).min(last),
            KeyCode::Char('k') | KeyCode::Up => *scroll = scroll.saturating_sub(1),
            KeyCode::Char('d') | KeyCode::PageDown => *scroll = (*scroll + 10).min(last),
            KeyCode::Char('u') | KeyCode::PageUp => *scroll = scroll.saturating_sub(10),
            KeyCode::Char('g') | KeyCode::Home => *scroll = 0,
            KeyCode::Char('G') | KeyCode::End => *scroll = last,
            _ => {}
        }
        Ok(())
    }

    fn shortcuts_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::Shortcuts { cursor, entries, path } = &mut self.popup else { return Ok(()) };
            let level = sc_level(entries, path);
            let n = level.len();
            let cur_is_group = level.get(*cursor).map(|s| s.is_group()).unwrap_or(false);
            match key.code {
                // Esc / q / ← climb out of a group, or close at the top.
                KeyCode::Esc | KeyCode::Char('q') | KeyCode::Left | KeyCode::Char('h') => {
                    if path.pop().is_some() {
                        *cursor = 0;
                    } else {
                        self.popup = Popup::None;
                    }
                }
                // Enter/→ descend into a group; Enter on a leaf runs it.
                KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => {
                    if n == 0 {
                        return Ok(());
                    }
                    if cur_is_group {
                        path.push(*cursor);
                        *cursor = 0;
                    } else if key.code == KeyCode::Enter {
                        let (p, idx) = (path.clone(), *cursor);
                        self.popup = Popup::None;
                        return self.execute_shortcut(&p, idx);
                    }
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    if n > 0 && *cursor + 1 < n {
                        *cursor += 1;
                    }
                }
                KeyCode::Char('k') | KeyCode::Up => {
                    *cursor = cursor.saturating_sub(1);
                }
                // `a` adds a shortcut in this group; `A` adds a subfolder. The
                // uppercase char is the signal — the SHIFT modifier bit is not
                // reliably reported for letters across terminals.
                KeyCode::Char('a') => {
                    let p = path.clone();
                    self.popup = Popup::None;
                    self.start_shortcut_add(p, false);
                }
                KeyCode::Char('A') => {
                    let p = path.clone();
                    self.popup = Popup::None;
                    self.start_shortcut_add(p, true);
                }
                KeyCode::Char('d') => {
                    if n > 0 {
                        let (p, idx) = (path.clone(), *cursor);
                        let name = crate::sc_level(&self.shortcuts.entries, &p)
                            .get(idx)
                            .map(|s| s.name.clone())
                            .unwrap_or_default();
                        let back = std::mem::replace(&mut self.popup, Popup::None);
                        self.open_popup(Popup::ConfirmShortcutDelete {
                            path: p,
                            idx,
                            name,
                            back: Box::new(back),
                        });
                    }
                }
                KeyCode::Char('r') => {
                    if n > 0 {
                        let (p, idx) = (path.clone(), *cursor);
                        self.popup = Popup::None;
                        self.start_shortcut_edit(p, idx);
                    }
                }
                KeyCode::Char('p') if n > 0 && !cur_is_group => {
                    let (p, idx) = (path.clone(), *cursor);
                    self.copy_shortcut_target_to_clipboard(&p, idx);
                }
                _ => {}
            }
        Ok(())
    }

    fn confirm_close_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::ConfirmClose { target } = &self.popup else { return Ok(()) };
            let target = *target;
            match key.code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    self.popup = Popup::None;
                    self.execute_close(target);
                }
                // Backing out goes back to the panel when the dialog was
                // raised over one, rather than to nothing.
                KeyCode::Char('n') | KeyCode::Esc => self.dismiss_to_viewer(),
                _ => {}
            }
        Ok(())
    }

    fn confirm_new_tab_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::ConfirmNewTab { side } = self.popup else { return Ok(()) };
        match key.code {
            KeyCode::Char('y') | KeyCode::Enter => {
                self.popup = Popup::None;
                self.open_new_tab(side)?;
            }
            KeyCode::Char('n') | KeyCode::Esc => self.popup = Popup::None,
            _ => {}
        }
        Ok(())
    }

    /// One question, one Yes.
    ///
    /// Which retry `Enter` runs is decided by the popup, not by which letter
    /// the hand finds: the first offer is `robocopy /B`, and elevation is only
    /// ever on screen after that has been tried and refused. A dialog raised
    /// by a failure should need no vocabulary.
    fn confirm_retry_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::ConfirmRetry { how, .. } = &self.popup else { return Ok(()) };
        let how = *how;
        match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => match how {
                RetryHow::Backup => self.run_backup_transfer(),
                RetryHow::Elevate => self.run_elevated_transfer(),
            },
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => self.popup = Popup::None,
            _ => {}
        }
        Ok(())
    }

    fn ai_shell_confirm_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::AiShellConfirm { command, .. } = &self.popup else { return Ok(()) };
            match key.code {
                KeyCode::Char('y') | KeyCode::Enter => {
                    let cmd = command.clone();
                    self.popup = Popup::None;
                    self.insert_ai_command_at_prompt(&cmd);
                }
                // `r` — not right, try again with direction. The third answer
                // to a proposed command, next to yes and no: the one that was
                // missing was "close, but".
                KeyCode::Char('r') | KeyCode::Char('R') => self.start_ai_shell_refine_prompt(),
                KeyCode::Char('n') | KeyCode::Esc => self.popup = Popup::None,
                _ => {}
            }
        Ok(())
    }

    fn commit_message_key(&mut self, key: KeyEvent) -> Result<()> {
        let Popup::CommitMessage { buffer, editing, .. } = &mut self.popup else { return Ok(()) };
            if *editing {
                // Typing mode: edit the message freely; Esc returns to preview.
                match key.code {
                    KeyCode::Esc => *editing = false,
                    KeyCode::Enter => buffer.push('\n'),
                    KeyCode::Backspace => { buffer.pop(); }
                    KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                        buffer.push(c);
                    }
                    _ => {}
                }
                return Ok(());
            }
            // Preview mode: commit, edit, or cancel.
            match key.code {
                KeyCode::Enter | KeyCode::Char('c') => self.commit_with_drafted_message(),
                KeyCode::Char('e') => {
                    if let Popup::CommitMessage { editing, .. } = &mut self.popup {
                        *editing = true;
                    }
                }
                KeyCode::Esc | KeyCode::Char('n') => self.popup = Popup::None,
                _ => {}
            }
        Ok(())
    }

    fn dupe_review_key(&mut self, key: KeyEvent) -> Result<()> {
        if matches!(key.code, KeyCode::Enter | KeyCode::Char('d')) {
            self.confirm_review_deletion();
            return Ok(());
        }
        if let Popup::DupeReview { items, cursor, .. } = &mut self.popup {
            review_list_key(items, cursor, key.code);
        }
        self.review_list_exit(key.code);
        Ok(())
    }

    fn rename_review_key(&mut self, key: KeyEvent) -> Result<()> {
        // Enter/r renames the checked files.
        if matches!(key.code, KeyCode::Enter | KeyCode::Char('r')) {
            self.apply_rename_plan();
            return Ok(());
        }
        if let Popup::RenameReview { items, cursor, .. } = &mut self.popup {
            review_list_key(items, cursor, key.code);
        }
        self.review_list_exit(key.code);
        Ok(())
    }

    /// Esc and `q` leave a review list without carrying anything out. Kept
    /// apart from `review_list_key` because closing needs the whole app, not
    /// just the rows — a docked panel underneath has to come back.
    fn review_list_exit(&mut self, code: KeyCode) {
        if matches!(code, KeyCode::Esc | KeyCode::Char('q')) {
            self.dismiss_to_viewer();
        }
    }

    pub(crate) fn handle_command_key(&mut self, key: KeyEvent) -> Result<()> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // Paths are what get typed here, and they are the thing most worth
        // pasting rather than retyping. Ctrl+V mirrors the text-input prompt.
        if ctrl && matches!(key.code, KeyCode::Char('v') | KeyCode::Char('V')) {
            if let Some(t) = self.clipboard_text() {
                self.insert_into_active_text(&t);
            } else {
                self.message = Some(tr(self.lang, "clipboard has no text", "クリップボードにテキストがありません").into());
            }
            return Ok(());
        }
        match key.code {
            KeyCode::Esc => {
                self.command_buffer.clear();
                self.command_cursor = 0;
                self.command_hist_at = None;
                self.mode = Mode::Normal;
            }
            KeyCode::Enter => self.run_command(),
            KeyCode::Backspace => {
                crate::backspace_at(&mut self.command_buffer, &mut self.command_cursor)
            }
            KeyCode::Delete => {
                crate::delete_at(&mut self.command_buffer, &mut self.command_cursor)
            }
            // **Where the caret goes.** Before the `:` line could scroll, there was nowhere for
            // it to go: a path typed with a typo in the middle had to be
            // backspaced away to reach the mistake.
            KeyCode::Left => self.command_cursor = self.command_cursor.saturating_sub(1),
            KeyCode::Right => {
                self.command_cursor =
                    (self.command_cursor + 1).min(self.command_buffer.chars().count())
            }
            KeyCode::Home => self.command_cursor = 0,
            KeyCode::End => self.command_cursor = self.command_buffer.chars().count(),
            KeyCode::Char('a') | KeyCode::Char('A') if ctrl => self.command_cursor = 0,
            KeyCode::Char('e') | KeyCode::Char('E') if ctrl => {
                self.command_cursor = self.command_buffer.chars().count()
            }
            // The lines already run, newest first — vi's ↑, and every shell's.
            KeyCode::Up => self.walk_command_history(-1),
            KeyCode::Down => self.walk_command_history(1),
            // Finish the verb, or the path under the caret.
            KeyCode::Tab => self.complete_command(),
            // Clear the line, as in any readline prompt.
            KeyCode::Char('u') | KeyCode::Char('U') if ctrl => {
                self.command_buffer.clear();
                self.command_cursor = 0;
            }
            // Otherwise a bare Ctrl+<key> would type its letter into the line.
            KeyCode::Char(_) if ctrl => {}
            KeyCode::Char(c) => {
                crate::insert_char_at(&mut self.command_buffer, &mut self.command_cursor, c)
            }
            _ => {}
        }
        Ok(())
    }

    /// Insert pasted or typed text into whichever text field currently has the
    /// focus. Used by Ctrl+V and by a terminal bracketed-paste event, so a
    /// paste lands in the same place a keystroke would.
    ///
    /// Newlines are stripped: a path copied from `pwd`, a browser, or another
    /// pane carries a trailing one, and a bracketed paste of several lines
    /// would otherwise smuggle an Enter into a single-line prompt.
    pub(crate) fn insert_into_active_text(&mut self, text: &str) {
        // The viewer is the one field where newlines are the point: a paste
        // into a file is lines. Everywhere else is a one-line field, so they
        // are stripped below.
        if matches!(self.popup, Popup::Viewer { .. }) {
            if text.is_empty() {
                return;
            }
            // …unless a prompt is open over it. Typing a search and pasting
            // the term is one gesture; it must not land in the file, which is
            // both a surprise and an edit.
            let one_line: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
            if let Popup::Viewer { find_input, sub_input, block_input, replace, .. } = &mut self.popup {
                // The replace bar was the prompt this list forgot, and it is
                // the one people paste into most: pasting the term to search
                // for went into the *file* instead, as a line-wise `p`. Into
                // whichever of its two fields the caret is in.
                if let Some(r) = replace.as_mut() {
                    if r.in_with {
                        r.with.push_str(&one_line);
                    } else {
                        r.find.push_str(&one_line);
                    }
                    return;
                }
                if let Some(q) = find_input.as_mut() {
                    q.push_str(&one_line);
                    return;
                }
                if let Some(c) = sub_input.as_mut() {
                    c.push_str(&one_line);
                    return;
                }
                if let Some(b) = block_input.as_mut() {
                    b.text.push_str(&one_line);
                    return;
                }
            }
            // Into the editor at the cursor; into a file being read, where `p`
            // would put it. Either way it is one edit, not one per character.
            let at_cursor = matches!(self.popup, Popup::Viewer { editing: true, .. });
            self.put_text_in_viewer(text, at_cursor);
            return;
        }
        let clean: String = text.chars().filter(|c| *c != '\n' && *c != '\r').collect();
        if clean.is_empty() {
            return;
        }
        match &mut self.popup {
            Popup::TextInput { buffer, cursor, .. } => {
                insert_str_at(buffer, cursor, &clean);
                return;
            }
            Popup::Search { buffer } => {
                buffer.push_str(&clean);
                return;
            }
            Popup::SshHosts { filter, .. } => {
                filter.push_str(&clean);
                return;
            }
            Popup::AiChat { input, .. } => {
                input.push_str(&clean);
                return;
            }
            _ => {}
        }
        match self.mode {
            Mode::Command => {
                crate::insert_str_at(&mut self.command_buffer, &mut self.command_cursor, &clean)
            }
            Mode::Filter => {
                self.filter_buffer.push_str(&clean);
                self.apply_filter_buffer();
            }
            // A paste into the shell belongs to whatever is running there —
            // the prompt, or a full-screen editor. The original text is sent,
            // newlines and all, since a multi-line paste into a shell is a
            // deliberate thing. The raw bytes go through unwrapped: this does
            // not track whether the child turned on bracketed paste, and a
            // `\x1b[200~` wrapper sent to a program that did not would show up
            // as literal garbage.
            _ if self.focused == FocusedPane::Shell => {
                if self.shell.is_broadcasting() {
                    self.shell.write_all_panes(text.as_bytes());
                } else if let Some(s) = self.shell.active_session_mut() {
                    s.write_input(text.as_bytes());
                }
            }
            _ => {}
        }
    }

    /// Does Ctrl+C copy here rather than interrupt? A finished drag-selection
    /// decides, and nothing else does — a shell you cannot stop is worse than
    /// one you cannot copy from.
    pub(crate) fn shell_ctrl_c_copies(&self) -> bool {
        self.shell_ctrl_c_copies_with(self.shell_sel)
    }

    fn shell_ctrl_c_copies_with(&self, sel: Option<ShellSel>) -> bool {
        sel.is_some_and(|s| s.ready)
    }

    /// `Shift+←` / `Shift+→` in the shell: grow the selection by one cell.
    ///
    /// **The shell could only be selected with a mouse.** Dragging is fine when
    /// the hand is already there and useless when it is not — and the thing
    /// being selected out of a shell is usually a path or an error message,
    /// which is to say something you have just been reading with your hands on
    /// the keys.
    ///
    /// It starts where the shell's own cursor is, which is where the eye is,
    /// and **wraps across rows**: `Shift+←` at column 0 goes to the end of the
    /// row above. That is what the key does in every editor, and it is what
    /// makes this reach the output at all — the cursor sits at a prompt on the
    /// bottom row, so a selection that stopped at the left edge could never
    /// touch the line you wanted. `Shift+↑` / `Shift+↓` are not available for
    /// the vertical version: they walk the scrollback, which they have done
    /// since before this existed.
    ///
    /// `Ctrl+C` copies what this builds — the same rule as a drag, since
    /// [`ShellSel::ready`] is what that key asks about and this sets it.
    fn extend_shell_selection(&mut self, forward: bool) {
        let tab = self.shell.active;
        let Some(leaf) = self.shell.active_leaf_id() else { return };
        // The pane's terminal area on screen, from what the last frame laid
        // out — the same table a click is resolved against, so keyboard and
        // mouse selections describe cells the same way.
        let Some(inner) =
            self.shell_leaves.iter().find(|(t, l, ..)| *t == tab && *l == leaf).map(|(.., i)| *i)
        else {
            return;
        };
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        // Where to start when there is nothing to grow: the shell's own
        // cursor. Read from the live screen, so it is the cell that is
        // blinking rather than wherever the last click happened to be.
        let sel = match self.shell_sel {
            // A different pane's selection is not this one's to extend.
            Some(s) if s.tab == tab && s.leaf == leaf => s,
            _ => {
                let at = self.shell_cursor_cell().unwrap_or((0, 0));
                let at = (at.0.min(inner.height - 1), at.1.min(inner.width - 1));
                ShellSel { tab, leaf, inner, anchor: at, end: at, ready: false }
            }
        };
        // The rect is re-read each time: a split or a resize moves it, and a
        // highlight drawn against a stale one lands on the wrong cells.
        let mut sel = ShellSel { inner, ..sel };
        sel.end = next_cell(inner, sel.end, forward);
        sel.ready = true;
        self.shell_sel = Some(sel);
        self.message = Some(tr(
            self.lang,
            "selecting. Ctrl+C copies, Esc clears",
            "選択中。Ctrl+C でコピー、Esc で解除",
        ).into());
    }

    /// The live cursor, as a `(row, col)` inside the pane's grid.
    fn shell_cursor_cell(&self) -> Option<(u16, u16)> {
        let session = self.shell.active_session()?;
        let p = session.parser().lock().ok()?;
        Some(p.screen().cursor_position())
    }

    pub(crate) fn handle_shell_key(&mut self, key: KeyEvent) -> Result<()> {
        // キーを押下すると選択の強調を外す。下の Ctrl+C が選択の有無を見るため、捨てずに取り出しておく。
        let selection = self.shell_sel.take();
        let (alt_screen, app_cursor) = self.shell.active_modes();
        // Shift+←→ は選択を1桁広げる。全画面のアプリが動く間は、アプリへ渡す。
        if !alt_screen
            && key.modifiers.contains(KeyModifiers::SHIFT)
            && matches!(key.code, KeyCode::Left | KeyCode::Right)
        {
            self.shell_sel = selection;
            self.extend_shell_selection(key.code == KeyCode::Right);
            return Ok(());
        }
        if self.debug_keys {
            self.message = Some(format!(
                "key={:?} mods={:?} alt_screen={}",
                key.code, key.modifiers, alt_screen
            ));
        }
        if !alt_screen && self.shell_scrollback_key(key) {
            return Ok(());
        }
        // ほかのキーを打つと、最新の出力の位置へ戻る。見ていない画面へ入力しないためである。
        if let Some(s) = self.shell.active_session() {
            if s.scrollback_pos() != 0 {
                s.scroll_to_bottom();
            }
        }
        // Esc はファイルのペインへ戻る。選択がある場合は、まず選択だけを外す。全画面のアプリが動く間は、アプリへ渡す。
        if key.code == KeyCode::Esc && !alt_screen {
            if selection.is_some_and(|s| s.ready) {
                self.message =
                    Some(tr(self.lang, "selection cleared", "選択を解除しました").into());
                return Ok(());
            }
            self.focus(self.last_file_pane);
            return Ok(());
        }
        if !alt_screen && (self.shell_enter_key(key) || self.shell_fkey(key)) {
            return Ok(());
        }
        // 選択がある間の Ctrl+C はコピーし、選択が無ければ割り込みとして送る。
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
            && selection.is_some_and(|s| s.ready)
        {
            debug_assert!(self.shell_ctrl_c_copies_with(selection));
            // コピーは `shell_sel` から読むため、取り出した選択を戻してからコピーする。
            self.shell_sel = selection;
            self.copy_shell_selection();
            self.shell_sel = None;
            return Ok(());
        }
        // Ctrl+V は端末へ貼り付ける。ウィンドウ版では貼り付けのイベントが届かないため、キーでも受ける。
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('v') | KeyCode::Char('V'))
        {
            self.paste_from_clipboard();
            return Ok(());
        }
        // ほかのキーは端末へ送る。シンクロ入力の間は、タブの全ペインへ送る。
        if let Some(bytes) = encode_key(key, app_cursor) {
            if self.shell.is_broadcasting() {
                self.shell.write_all_panes(&bytes);
            } else if let Some(s) = self.shell.active_session_mut() {
                s.write_input(&bytes);
            }
        }
        Ok(())
    }

    /// Shift+PageUp・PageDown・↑↓・Home・End で、端末の過去の出力をさかのぼる。処理した場合に true を返す。
    fn shell_scrollback_key(&mut self, key: KeyEvent) -> bool {
        if !key.modifiers.contains(KeyModifiers::SHIFT) {
            return false;
        }
        let page = (self.layout_rects.shell.height as isize - 2).max(1);
        let by = match key.code {
            KeyCode::PageUp => page,
            KeyCode::PageDown => -page,
            KeyCode::Up => 1,
            KeyCode::Down => -1,
            KeyCode::Home => isize::MAX / 2,
            KeyCode::End => isize::MIN / 2,
            _ => return false,
        };
        let at = self.shell.active_session().map(|s| s.scroll_back(by)).unwrap_or(0);
        self.message = Some(if at == 0 {
            tr(self.lang, "live output", "最新の出力").into()
        } else if self.lang == Lang::Ja {
            format!("{at} 行さかのぼり中。何か入力すると戻ります")
        } else {
            format!("{at} lines back. typing returns to the end")
        });
        true
    }

    /// 端末で Ctrl+Enter はコマンドの行を開き、Shift+Enter はメニューを開く。処理した場合に true を返す。
    fn shell_enter_key(&mut self, key: KeyEvent) -> bool {
        if key.code != KeyCode::Enter {
            return false;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && !key.modifiers.contains(KeyModifiers::SHIFT) {
            self.enter_command_mode();
            return true;
        }
        if key.modifiers.contains(KeyModifiers::SHIFT) {
            self.open_menu_at_cursor();
            return true;
        }
        false
    }

    /// 端末のタブと分割を F キーで操作する。Ctrl は IME や OS が取ることがあるため、F キーを使う。
    fn shell_fkey(&mut self, key: KeyEvent) -> bool {
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            // Shift+F1 は前の分割へ、Shift+F2 は次の分割へ移る。
            KeyCode::F(1) if shift => self.shell.prev_pane(),
            KeyCode::F(2) if shift => self.shell.next_pane(),
            // Shift+F8 は左右に、Shift+F9 は上下に分割する。
            KeyCode::F(8) if shift => {
                let cwd = self.shell_cwd();
                self.shell.split_active(&cwd, SplitDir::LeftRight);
            }
            KeyCode::F(9) if shift => {
                let cwd = self.shell_cwd();
                self.shell.split_active(&cwd, SplitDir::TopBottom);
            }
            KeyCode::F(10) if shift => {
                self.open_popup(Popup::ConfirmClose { target: CloseTarget::ShellPane });
            }
            KeyCode::F(n @ 1..=8) if !shift => self.shell.select((n - 1) as usize),
            KeyCode::F(9) if !shift => {
                let cwd = self.shell_cwd();
                self.shell.new_tab(&cwd);
            }
            KeyCode::F(10) if !shift => {
                self.open_popup(Popup::ConfirmClose { target: CloseTarget::ShellTab });
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn handle_visual_key(&mut self, mut key: KeyEvent) -> Result<()> {
        normalize_jp_key(&mut key);
        // `gg` works here too, so `gg` then visual then `G` selects everything.
        if self.pending_g {
            self.pending_g = false;
            if matches!(key.code, KeyCode::Char('g')) {
                if let Some(p) = self.active_pane_mut() { p.cursor = 0; }
                return Ok(());
            }
        }
        match key.code {
            KeyCode::Esc => self.visual_cancel_and_clear_all(),
            KeyCode::Enter | KeyCode::Char('v') => self.visual_commit(),
            KeyCode::Char('j') | KeyCode::Down => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(1); }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(-1); }
            }
            // Stretch the selection over the whole listing in one keystroke.
            KeyCode::Char('a') => self.visual_select_all(),
            KeyCode::Char('g') => self.pending_g = true,
            KeyCode::Char('G') | KeyCode::End => {
                if let Some(p) = self.active_pane_mut() {
                    if !p.entries.is_empty() { p.cursor = p.entries.len() - 1; }
                }
            }
            KeyCode::Home => {
                if let Some(p) = self.active_pane_mut() { p.cursor = 0; }
            }
            KeyCode::Char('D') | KeyCode::PageDown => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(10); }
            }
            KeyCode::Char('U') | KeyCode::PageUp => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(-10); }
            }
            _ => {}
        }
        Ok(())
    }

    /// Anchor at the top and put the cursor at the bottom, so the whole
    /// listing is selected and Enter marks it.
    pub(crate) fn visual_select_all(&mut self) {
        let last = match self.active_pane() {
            Some(p) if !p.entries.is_empty() => p.entries.len() - 1,
            _ => return,
        };
        self.visual_anchor = Some(0);
        if let Some(p) = self.active_pane_mut() {
            p.cursor = last;
        }
    }

    pub(crate) fn handle_normal_key(&mut self, mut key: KeyEvent) -> Result<()> {
        // 全角英数の入力を ASCII に直す。IME を切らずにコマンドを使えるようにするためである。
        normalize_jp_key(&mut key);
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // `gg` で先頭へ移る。ほかのキーは通常どおり処理する。
        if self.pending_g {
            self.pending_g = false;
            if matches!(key.code, KeyCode::Char('g')) && !ctrl {
                if let Some(p) = self.active_pane_mut() { p.cursor = 0; }
                return Ok(());
            }
        }
        // 利用者が割り当てたキーだけを、既定の処理より先に見る。Shift は大文字の字が持つため、照合に使わない。
        if let KeyCode::Char(c) = key.code {
            let mods = key.modifiers & (KeyModifiers::CONTROL | KeyModifiers::ALT);
            if let Some(action) = self.keymap.get(&(c, mods)).copied() {
                return self.execute_action(action);
            }
        }
        // リモートのペインは、ローカルのキーより先に自分のキーを処理する。
        if self.active_pane().map(|p| p.is_remote()).unwrap_or(false) && self.remote_pane_key(key) {
            return Ok(());
        }
        if self.normal_pane_key(key)? || self.normal_tool_key(key) || self.normal_mark_key(key) {
            return Ok(());
        }
        self.normal_move_key(key)
    }

    /// リモートのペインで、移動・転送・サーバ上の書き込みのキーを処理する。処理した場合に true を返す。
    fn remote_pane_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            // ←→ はペインの切り替えに使うため、リモートのペインのキーとしては扱わない。
            KeyCode::Enter | KeyCode::Char('l') => self.remote_pane_enter(),
            KeyCode::Char('-') | KeyCode::Backspace => self.remote_pane_parent(),
            KeyCode::Esc | KeyCode::Char('q') => self.leave_remote_pane(),
            // `c` は境界を越えてコピーし、`m` は移動する。
            KeyCode::Char('c') if !ctrl => { self.try_remote_pane_transfer(false); }
            KeyCode::Char('m') if !ctrl => { self.try_remote_pane_transfer(true); }
            KeyCode::Char('A') if !ctrl => self.remote_pane_mkdir(),
            KeyCode::Char('a') if !ctrl => self.remote_pane_touch(),
            KeyCode::Char('r') if !ctrl => self.remote_pane_rename(),
            KeyCode::Char('d') if !ctrl => self.remote_pane_delete(),
            KeyCode::Char('x' | 'b' | '=') if !ctrl => {
                self.message = Some(tr(
                    self.lang,
                    "remote pane: not available (c copy, m move, A/a/r/d write)",
                    "リモートペインではできません（c コピー, m 移動, A/a/r/d 書込）",
                ).into());
            }
            // j/k・マーク・絞り込み・並べ替えは、取得した一覧に対して通常どおり処理する。
            _ => return false,
        }
        true
    }

    /// 履歴の移動・終了・コマンド・ペインの移動・タブのキーを処理する。処理した場合に true を返す。
    fn normal_pane_key(&mut self, key: KeyEvent) -> Result<bool> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match (ctrl, shift, key.code) {
            // Alt と矢印は、修飾の無い `h`・`l`・←・→ より先に見る。
            (_, _, KeyCode::Left) if alt => self.pane_go_back(),
            (_, _, KeyCode::Right) if alt => self.pane_go_forward(),
            (_, _, KeyCode::Char('h')) if alt => self.pane_go_back(),
            (_, _, KeyCode::Char('l')) if alt => self.pane_go_forward(),
            // 書庫の中の `l` は、キーの説明の行が示すとおり中へ入る。
            (false, _, KeyCode::Char('l')) if self.in_archive() => {
                self.execute_action(Action::EnterDir)?;
            }
            (false, _, KeyCode::Char('q')) => self.start_quit_confirm(),
            // 記号のキーは Shift を問わない。kitty の方式の端末は `:` に Shift を付けて送るためである。
            (false, _, KeyCode::Char(':')) => {
                self.mode = Mode::Command;
                self.command_buffer.clear();
                self.command_cursor = 0;
                self.command_hist_at = None;
            }
            // Esc は、枝の表示と検索の一覧ではまず元のディレクトリへ戻り、それ以外ではマークと絞り込みを外す。
            (false, _, KeyCode::Esc) => {
                if self.active_pane().map(|p| p.is_flat()).unwrap_or(false) {
                    if let Some(p) = self.active_pane_mut() {
                        let _ = p.leave_flat();
                    }
                } else if let Some(p) = self.active_pane_mut() {
                    p.clear_marks();
                    p.clear_filter();
                }
            }
            // ペインの移動は Shift + H/J/K/L、端末が Ctrl を渡す場合は Ctrl + h/j/k/l でも行う。
            (false, _, KeyCode::Char('H')) => self.focus_direction('h'),
            (false, _, KeyCode::Char('J')) => self.focus_direction('j'),
            (false, _, KeyCode::Char('K')) => self.focus_direction('k'),
            (false, _, KeyCode::Char('L')) => self.focus_direction('l'),
            (true, _, KeyCode::Char('h')) => self.focus_direction('h'),
            (true, _, KeyCode::Char('j')) => self.focus_direction('j'),
            (true, _, KeyCode::Char('k')) => self.focus_direction('k'),
            (true, _, KeyCode::Char('l')) => self.focus_direction('l'),
            (_, _, KeyCode::BackTab) => {
                if let Some(t) = self.active_file_tabs_mut() { t.next_tab(); }
            }
            // `t` で新しいタブを開く前に確認する。字のキーは押し間違えやすいためである。
            (false, false, KeyCode::Char('t')) => self.ask_new_tab(),
            (false, false, KeyCode::Char('w')) => {
                if let Some(t) = self.active_file_tabs_mut() { t.close_active(); }
            }
            // F キーのタブの操作は、端末のパネルと同じである。
            (false, _, KeyCode::F(9)) => self.ask_new_tab(),
            (false, _, KeyCode::F(1)) => {
                if let Some(t) = self.active_file_tabs_mut() { t.prev_tab(); }
            }
            (false, _, KeyCode::F(2)) => {
                if let Some(t) = self.active_file_tabs_mut() { t.next_tab(); }
            }
            (false, _, KeyCode::F(10)) => {
                self.open_popup(Popup::ConfirmClose { target: CloseTarget::FileTab(self.focused) });
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// 検索・絞り込み・パレット・並べ替えなど、一覧やパネルを開くキーを処理する。処理した場合に true を返す。
    fn normal_tool_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match (ctrl, shift, key.code) {
            (false, false, KeyCode::Char('f')) => self.start_search(),
            (false, _, KeyCode::Char('/')) => self.start_filter(),
            (false, true, KeyCode::Char('F')) => self.start_find_prompt(),
            (true, _, KeyCode::Char('a')) => self.mark_all(),
            // Ctrl+G は Ctrl+F と同じ grep である。
            (true, _, KeyCode::Char('f')) | (true, _, KeyCode::Char('g')) => {
                self.start_grep_prompt()
            }
            // Ctrl+Shift+P は Ctrl+P より先に見る。端末によって大文字か Shift 付きの小文字で届くためである。
            (true, _, KeyCode::Char('P')) | (true, true, KeyCode::Char('p')) => {
                self.start_command_palette()
            }
            (true, false, KeyCode::Char('p')) => self.start_file_finder(),
            // Ctrl+, は kitty の方式の端末でだけ届くため、`C` もパレットを開く。
            (true, _, KeyCode::Char(',')) => self.start_command_palette(),
            (false, _, KeyCode::Char('C')) => self.start_command_palette(),
            (false, _, KeyCode::Char('Z')) => self.start_fuzzy_jump(),
            (false, _, KeyCode::Char('T')) => self.start_toggles(),
            (false, _, KeyCode::Char(',')) => self.start_sort_picker(),
            (false, false, KeyCode::Char('z')) => self.start_jump_path(),
            (false, false, KeyCode::Char('b')) => self.toggle_branch_view(),
            // F3 は反対のペインで、Enter は同じペインで中を表示する。
            (false, false, KeyCode::F(3)) => self.look_inside_other(),
            (false, _, KeyCode::Char('=')) => self.open_diff(),
            // F5 は、ディレクトリを変えずに中身が変わったファイルのために一覧を読み直す。
            (false, false, KeyCode::F(5)) => {
                self.reload_both();
                self.message = Some(tr(self.lang, "refreshed", "更新しました").into());
            }
            (true, _, KeyCode::Char('r')) => self.redo_last(),
            // `M` と Shift+Enter は右クリックと同じメニューを開く。Shift+Enter を区別できない端末では `M` を使う。
            (false, _, KeyCode::Char('M')) => self.open_menu_at_cursor(),
            (false, true, KeyCode::Enter) => self.open_menu_at_cursor(),
            (false, true, KeyCode::Char('S')) => self.start_ssh(),
            (false, _, KeyCode::Char('n')) => self.jump_to_next_match(true),
            (false, _, KeyCode::Char('N')) => self.jump_to_next_match(false),
            (false, false, KeyCode::Char('h')) => self.start_history(),
            (false, false, KeyCode::Char('s')) => self.start_shortcuts(),
            (false, _, KeyCode::Char('@')) => self.start_macros(),
            _ => return false,
        }
        true
    }

    /// カーソルの大きな移動・マーク・転送・クリップボード・削除・取り消し・作成のキーを処理する。
    fn normal_mark_key(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match (ctrl, shift, key.code) {
            (false, false, KeyCode::Char('g')) => { self.pending_g = true; }
            (false, _, KeyCode::Char('G')) => {
                if let Some(p) = self.active_pane_mut() {
                    if !p.entries.is_empty() { p.cursor = p.entries.len() - 1; }
                }
            }
            (false, _, KeyCode::Char('U')) => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(-10); }
            }
            (false, _, KeyCode::Char('D')) => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(10); }
            }
            // p はパスの文字列を、P はファイルそのものをクリップボードへコピーする。
            (false, false, KeyCode::Char('p')) => self.copy_paths_to_clipboard(),
            (false, true, KeyCode::Char('P')) => self.copy_file_refs_to_clipboard(),
            (false, false, KeyCode::Char(' ')) => {
                if let Some(p) = self.active_pane_mut() {
                    let i = p.cursor; p.toggle_mark_at(i); p.move_cursor(1);
                }
            }
            (false, true, KeyCode::Char(' ')) => {
                if let Some(p) = self.active_pane_mut() {
                    let i = p.cursor; p.toggle_mark_at(i); p.move_cursor(-1);
                }
            }
            (false, false, KeyCode::Char('v')) => self.visual_start(),
            (false, true, KeyCode::Char('V')) => {
                if let Some(p) = self.active_pane_mut() {
                    for i in 0..p.entries.len() { p.toggle_mark_at(i); }
                }
            }
            // `c` と `m` は反対のペインへコピーと移動をし、`y` は Ctrl+V と同じく貼り付ける。
            (false, false, KeyCode::Char('c')) => self.start_transfer(PendingOp::Copy),
            (false, false, KeyCode::Char('m')) => self.start_transfer(PendingOp::Move),
            (false, false, KeyCode::Char('y')) => { let _ = self.paste_clip(); }
            // ファイルのクリップボードである。端末では Ctrl+C と Ctrl+V を端末の意味のまま残す。
            (true, false, KeyCode::Char('c')) => self.clip_targets(ClipOp::Copy),
            (true, false, KeyCode::Char('x')) => self.clip_targets(ClipOp::Cut),
            (true, false, KeyCode::Char('v')) => { let _ = self.paste_clip(); }
            (false, false, KeyCode::Char('d')) => self.start_delete(),
            // 取り消しは `u` と Ctrl+Z で行う。raw モードでは Ctrl+Z がサスペンドにならずキーとして届く。
            (false, false, KeyCode::Char('u')) => self.undo_last(),
            (true, false, KeyCode::Char('z')) => self.undo_last(),
            (true, true, KeyCode::Char('Z')) => self.redo_last(),
            (true, _, KeyCode::Char('y')) => self.redo_last(),
            (false, false, KeyCode::Char('r')) => self.start_rename(),
            (false, false, KeyCode::Char('a')) => self.start_new_file(),
            (false, true, KeyCode::Char('A')) => self.start_new_dir(),
            _ => return false,
        }
        true
    }

    /// カーソルの移動・親へ戻る・ペインの切り替え・開く・ディレクトリの同期のキーを処理する。
    fn normal_move_key(&mut self, key: KeyEvent) -> Result<()> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match (ctrl, shift, key.code) {
            (false, false, KeyCode::Char('j')) | (_, _, KeyCode::Down) => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(1); }
            }
            (false, false, KeyCode::Char('k')) | (_, _, KeyCode::Up) => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(-1); }
            }
            // ←→ はペインを移る。親へ戻るのは Backspace と、init.lua で `parent` に割り当てたキーである。
            (_, _, KeyCode::Backspace) => self.normal_backspace()?,
            (_, _, KeyCode::Left) => self.focus(FocusedPane::Left),
            (_, _, KeyCode::Right) => self.focus(FocusedPane::Right),
            // Ctrl+Enter は、ディレクトリを反対のペインで開き、ファイルを OS の関連付けで開く。
            (true, false, KeyCode::Enter) => {
                let on_dir = self
                    .active_pane()
                    .and_then(|p| p.selected())
                    .map(|e| e.is_dir)
                    .unwrap_or(true);
                if on_dir {
                    self.open_in_other_pane(false)?;
                } else {
                    self.open_externally();
                }
            }
            // `o` は反対のペインのディレクトリを今のペインへ移し、`O` は今のペインのディレクトリを反対のペインへ移す。
            (false, false, KeyCode::Char('o')) => { self.sync_active_from_other()?; }
            (false, true, KeyCode::Char('O')) => { self.sync_other_from_active()?; }
            // Enter はダブルクリックと同じ処理である。書庫は OS で開かずに中へ入る。
            (false, _, KeyCode::Enter) => self.activate_selected()?,
            _ => {}
        }
        Ok(())
    }

    /// Backspace で、絞り込み・書庫・検索の一覧・ディレクトリの順に1段ずつ戻る。
    fn normal_backspace(&mut self) -> Result<()> {
        if self.active_pane().map(|p| !p.filter.is_empty()).unwrap_or(false) {
            if let Some(p) = self.active_pane_mut() {
                p.clear_filter();
            }
            self.filter_buffer.clear();
        } else if self.in_archive() {
            self.archive_go_up();
        } else if self.active_pane().map(|p| p.is_flat()).unwrap_or(false) {
            // 検索の一覧には親が無いため、一覧を作った元のディレクトリへ戻る。
            if let Some(p) = self.active_pane_mut() {
                let _ = p.leave_flat();
            }
        } else if let Some(p) = self.active_pane_mut() { p.go_parent()?; }
        Ok(())
    }

    /// Run a remappable action (dispatched from a user keymap override). The
    /// bodies mirror the default key handlers exactly so behaviour is identical
    /// whether triggered by a default key or a user-bound one.
    pub(crate) fn execute_action(&mut self, action: Action) -> Result<()> {
        match action {
            Action::CursorDown => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(1); }
            }
            Action::CursorUp => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(-1); }
            }
            Action::CursorTop => {
                if let Some(p) = self.active_pane_mut() { p.cursor = 0; }
            }
            Action::CursorBottom => {
                if let Some(p) = self.active_pane_mut() {
                    if !p.entries.is_empty() { p.cursor = p.entries.len() - 1; }
                }
            }
            Action::PageUp => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(-10); }
            }
            Action::PageDown => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(10); }
            }
            Action::Parent => {
                if self.in_archive() {
                    self.archive_go_up();
                } else if let Some(p) = self.active_pane_mut() { p.go_parent()?; }
            }
            Action::EnterDir => {
                if self.in_archive() {
                    // Inside an archive `l` behaves like Enter on directories.
                    let on_dir = self
                        .active_pane()
                        .and_then(|p| p.selected())
                        .map(|e| e.is_dir)
                        .unwrap_or(false);
                    if on_dir {
                        self.archive_activate();
                    }
                } else if let Some(p) = self.active_pane_mut() {
                    let is_dir = p.selected().map(|e| e.is_dir).unwrap_or(false);
                    if is_dir { p.enter_selected()?; }
                }
            }
            _ => return self.execute_command_action(action),
        }
        Ok(())
    }

    /// カーソルの移動と出入りのほかの、割り当てできる操作を実行する。
    fn execute_command_action(&mut self, action: Action) -> Result<()> {
        match action {
            Action::Quit => self.start_quit_confirm(),
            Action::Search => self.start_search(),
            Action::SearchNext => self.jump_to_next_match(true),
            Action::SearchPrev => self.jump_to_next_match(false),
            Action::History => self.start_history(),
            Action::Shortcuts => self.start_shortcuts(),
            Action::Copy => self.start_transfer(PendingOp::Copy),
            Action::Move => self.start_transfer(PendingOp::Move),
            Action::Paste => { let _ = self.paste_clip(); }
            Action::Cut => self.clip_targets(ClipOp::Cut),
            Action::Delete => self.start_delete(),
            Action::Rename => self.start_rename(),
            Action::NewFile => self.start_new_file(),
            Action::NewDir => self.start_new_dir(),
            Action::OpenOther => self.open_in_other_pane(false)?,
            Action::OpenOtherTab => self.open_in_other_pane(true)?,
            Action::SyncFromOther => self.sync_active_from_other()?,
            Action::SyncToOther => self.sync_other_from_active()?,
            Action::OpenExternal => self.open_externally(),
            Action::CopyPath => self.copy_paths_to_clipboard(),
            Action::CopyFileRef => self.copy_file_refs_to_clipboard(),
            Action::MarkDown => {
                if let Some(p) = self.active_pane_mut() {
                    let i = p.cursor; p.toggle_mark_at(i); p.move_cursor(1);
                }
            }
            Action::MarkUp => {
                if let Some(p) = self.active_pane_mut() {
                    let i = p.cursor; p.toggle_mark_at(i); p.move_cursor(-1);
                }
            }
            Action::InvertMarks => {
                if let Some(p) = self.active_pane_mut() {
                    for i in 0..p.entries.len() { p.toggle_mark_at(i); }
                }
            }
            Action::MarkAll => self.mark_all(),
            Action::Visual => self.visual_start(),
            Action::Command => self.enter_command_mode(),
            Action::Filter => self.start_filter(),
            Action::FindRecursive => self.start_find_prompt(),
            Action::GrepRecursive => self.start_grep_prompt(),
            Action::Sort => self.start_sort_picker(),
            Action::JumpPath => self.start_jump_path(),
            Action::View => self.look_inside(),
            Action::Diff => self.open_diff(),
            Action::Refresh => {
                self.reload_both();
                self.message = Some(tr(self.lang, "refreshed", "更新しました").into());
            }
            Action::Menu => self.open_menu_at_cursor(),
            Action::Ssh => self.start_ssh(),
            Action::NewTab => self.ask_new_tab(),
            Action::CloseTab => {
                if let Some(t) = self.active_file_tabs_mut() {
                    t.close_active();
                }
            }
            Action::Manual => self.open_manual(),
            Action::Nop => {}
            // カーソルの移動と出入りは `execute_action` が処理する。
            _ => {}
        }
        Ok(())
    }
}

/// One cell along the grid, in reading order, wrapping at the row ends.
///
/// The whole of `Shift+←` / `Shift+→` in the shell that can be wrong: the
/// wrapping. A version that stopped at column 0 compiles, passes any test that
/// only walks along one row, and is useless in practice — the shell's cursor
/// sits at a prompt on the bottom row, so a selection that cannot climb can
/// never reach the output you wanted to copy.
///
/// Clamped at both ends of the grid rather than wrapping around it: running
/// off the bottom-right and reappearing top-left is not what anybody meant.
fn next_cell(inner: Rect, at: (u16, u16), forward: bool) -> (u16, u16) {
    let (r, c) = at;
    if forward {
        if c + 1 < inner.width {
            (r, c + 1)
        } else if r + 1 < inner.height {
            (r + 1, 0)
        } else {
            (r, c)
        }
    } else if c > 0 {
        (r, c - 1)
    } else if r > 0 {
        (r - 1, inner.width.saturating_sub(1))
    } else {
        (r, c)
    }
}

#[cfg(test)]
mod shell_selection_steps {
    use super::*;

    fn grid() -> Rect {
        Rect::new(0, 0, 8, 3)
    }

    #[test]
    fn it_walks_along_a_row() {
        assert_eq!(next_cell(grid(), (1, 2), true), (1, 3));
        assert_eq!(next_cell(grid(), (1, 2), false), (1, 1));
    }

    /// The half that matters: the shell's cursor is at a prompt on the bottom
    /// row, so reaching the output above it means going left past column 0.
    #[test]
    fn it_wraps_between_rows() {
        assert_eq!(next_cell(grid(), (2, 0), false), (1, 7), "left off the row start climbs");
        assert_eq!(next_cell(grid(), (0, 7), true), (1, 0), "right off the row end descends");
    }

    /// And stops at the two ends rather than looping around to the other one.
    #[test]
    fn it_stops_at_the_corners() {
        assert_eq!(next_cell(grid(), (0, 0), false), (0, 0));
        assert_eq!(next_cell(grid(), (2, 7), true), (2, 7));
    }
}
