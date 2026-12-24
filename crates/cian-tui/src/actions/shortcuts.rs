//! ショートカット・パスのコピー・移動の履歴・絞り込みを扱う。

use super::*;

impl App {
    pub(crate) fn reopen_shortcuts(&mut self, path: Vec<usize>, cursor: usize) {
        let n = sc_level(&self.shortcuts.entries, &path).len();
        self.open_popup(Popup::Shortcuts {
            entries: self.shortcuts.entries.clone(),
            cursor: cursor.min(n.saturating_sub(1)),
            path,
        });
    }

    /// `path` のグループに足す、新しいショートカットの名前を尋ねる。`group` が true ならフォルダを作り、行き先は尋ねない。
    pub(crate) fn start_shortcut_add(&mut self, path: Vec<usize>, group: bool) {
        let title = if group {
            tr(self.lang, "new folder: name", "新規フォルダ：名前")
        } else {
            tr(self.lang, "new shortcut: name", "新規ショートカット：名前")
        };
        self.open_popup(text_input(
            title,
            tr(self.lang, "name:", "名前:"),
            String::new(),
            InputKind::ShortcutName { path, edit_idx: None, group },
        ));
    }

    pub(crate) fn start_shortcut_edit(&mut self, path: Vec<usize>, idx: usize) {
        let Some(s) = sc_level(&self.shortcuts.entries, &path).get(idx).cloned() else { return };
        let group = s.is_group();
        self.open_popup(text_input(
            tr(self.lang, "edit shortcut: name", "ショートカットの編集：名前"),
            tr(self.lang, "name:", "名前:"),
            s.name,
            InputKind::ShortcutName { path, edit_idx: Some(idx), group },
        ));
    }

    pub(crate) fn copy_paths_to_clipboard(&mut self) {
        let paths = match self.active_pane() {
            Some(p) => p.target_paths(),
            None => return,
        };
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing to copy", "コピーする対象がありません").into());
            return;
        }
        let Some(cb) = self.clipboard.as_mut() else {
            self.message = Some(tr(self.lang, "clipboard unavailable", "クリップボードを利用できません").into());
            return;
        };
        let text = paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
        match cb.set_text(text) {
            Ok(()) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("◂ {} 件のパスをクリップボードにコピーしました", paths.len())
                } else {
                    format!("◂ copied {} path(s) to clipboard", paths.len())
                })
            }
            Err(e) => self.message = Some(clipboard_failed(self.lang, &e.to_string())),
        }
    }

    pub(crate) fn copy_file_refs_to_clipboard(&mut self) {
        let paths = match self.active_pane() {
            Some(p) => p.target_paths(),
            None => return,
        };
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing to copy", "コピーする対象がありません").into());
            return;
        }
        match os_clipboard_file_refs(&paths) {
            Ok(()) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("◂ {} 件のファイル参照をクリップボードにコピーしました", paths.len())
                } else {
                    format!("◂ copied {} file ref(s) to clipboard", paths.len())
                })
            }
            Err(e) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("ファイル参照をコピーできません: {}", e)
                } else {
                    format!("file-ref clipboard failed: {}", e)
                })
            }
        }
    }

    pub(crate) fn copy_shortcut_target_to_clipboard(&mut self, path: &[usize], idx: usize) {
        let Some(entry) = sc_level(&self.shortcuts.entries, path).get(idx).cloned() else { return };
        let target = entry.target_str().to_string();
        let Some(cb) = self.clipboard.as_mut() else {
            self.message = Some(tr(self.lang, "clipboard unavailable", "クリップボードを利用できません").into());
            return;
        };
        match cb.set_text(target.clone()) {
            Ok(()) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("◂ コピーしました: {}", truncate(&target, 50))
                } else {
                    format!("◂ copied: {}", truncate(&target, 50))
                })
            }
            Err(e) => self.message = Some(clipboard_failed(self.lang, &e.to_string())),
        }
    }

    pub(crate) fn execute_shortcut(&mut self, path: &[usize], idx: usize) -> Result<()> {
        let Some(entry) = sc_level(&self.shortcuts.entries, path).get(idx).cloned() else { return Ok(()) };
        // グループはキーの処理が中へ入るため、実行しない。
        if entry.is_group() {
            return Ok(());
        }
        let target = entry.target_str().to_string();

        // URL は OS の既定のアプリに渡す。
        if target.starts_with("http://")
            || target.starts_with("https://")
            || target.starts_with("file://")
        {
            let _ = os_open(&target);
            self.message = Some(format!("◂ {}", entry.name));
            return Ok(());
        }

        let path = expand_tilde(Path::new(&target));

        // 拡張子が `.app` のものはフォルダとして扱われるが、中へ移動せず OS に渡してアプリを起動する。
        let is_app_bundle = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("app"))
            .unwrap_or(false);
        if is_app_bundle && path.exists() {
            match os_open(&path) {
                Ok(()) => self.message = Some(format!("◂ {}", entry.name)),
                Err(e) => self.message = Some(shortcut_failed(self.lang, &e.to_string())),
            }
            return Ok(());
        }

        // 普通のフォルダなら、ペインで開く。
        if path.is_dir() {
            if let Some(p) = self.active_pane_mut() {
                p.jump_to(path)?;
            }
            self.message = Some(format!("◂ {}", entry.name));
            return Ok(());
        }

        // ファイルなど実在するものは、OS の既定のアプリで開く。
        if path.exists() {
            let _ = os_open(&path);
            self.message = Some(format!("◂ {}", entry.name));
            return Ok(());
        }

        // どれにも当てはまらない場合は、cian が扱わない形式の URL などのため、文字列のまま OS に渡す。
        match os_open(&target) {
            Ok(()) => self.message = Some(format!("◂ {}", entry.name)),
            Err(e) => self.message = Some(shortcut_failed(self.lang, &e.to_string())),
        }
        Ok(())
    }

    // `Alt+←` / `Alt+h` で、ペインのフォルダの履歴を1つ戻る。戻る先が無い場合は、状態行でそう伝える。
    pub(crate) fn pane_go_back(&mut self) {
        let moved = self.active_pane_mut().map(|p| p.go_back().unwrap_or(false)).unwrap_or(false);
        self.message = Some(if moved {
            let cwd = self.active_pane().map(|p| p.cwd.display().to_string()).unwrap_or_default();
            format!("◀ {cwd}")
        } else {
            tr(self.lang, "no earlier directory", "戻れる履歴がありません").into()
        });
    }

    /// `Alt+→` / `Alt+l` で、戻った分を1つ進める。
    pub(crate) fn pane_go_forward(&mut self) {
        let moved = self.active_pane_mut().map(|p| p.go_forward().unwrap_or(false)).unwrap_or(false);
        self.message = Some(if moved {
            let cwd = self.active_pane().map(|p| p.cwd.display().to_string()).unwrap_or_default();
            format!("▶ {cwd}")
        } else {
            tr(self.lang, "nothing to go forward to", "進める履歴がありません").into()
        });
    }

    pub(crate) fn start_history(&mut self) {
        let entries = self.active_pane().map(|p| p.history.clone()).unwrap_or_default();
        if entries.is_empty() {
            self.message = Some(tr(self.lang, "no history yet", "履歴がまだありません").into());
            return;
        }
        self.open_popup(Popup::History { entries, cursor: 0 });
    }

    pub(crate) fn finish_history(&mut self) -> Result<()> {
        let popup = std::mem::replace(&mut self.popup, Popup::None);
        let (entries, cursor) = if let Popup::History { entries, cursor } = popup {
            (entries, cursor)
        } else { return Ok(()) };
        let Some(target) = entries.get(cursor).cloned() else { return Ok(()) };
        if let Some(p) = self.active_pane_mut() {
            p.jump_to(target)?;
        }
        Ok(())
    }

    // 絞り込みを始める。ペインの今の絞り込みを入力欄に入れ、`/` で続きから直せるようにする。
    pub(crate) fn start_filter(&mut self) {
        self.filter_buffer = self.active_pane().map(|p| p.filter.clone()).unwrap_or_default();
        self.mode = Mode::Filter;
    }

    /// 入力欄の字をペインに渡し、入力のたびに一覧を絞り込む。
    pub(crate) fn apply_filter_buffer(&mut self) {
        let buf = self.filter_buffer.clone();
        if let Some(p) = self.active_pane_mut() {
            p.set_filter(buf);
        }
    }

    pub(crate) fn handle_filter_key(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            // Esc は絞り込みをやめ、全部の一覧に戻す。
            KeyCode::Esc => {
                self.filter_buffer.clear();
                if let Some(p) = self.active_pane_mut() {
                    p.clear_filter();
                }
                self.mode = Mode::Normal;
            }
            // Enter は絞り込みを残して通常のキーに戻る。絞り込んだ一覧に、マークや操作をするためである。
            KeyCode::Enter => self.mode = Mode::Normal,
            KeyCode::Backspace => {
                self.filter_buffer.pop();
                self.apply_filter_buffer();
            }
            KeyCode::Up => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(-1); }
            }
            KeyCode::Down => {
                if let Some(p) = self.active_pane_mut() { p.move_cursor(1); }
            }
            // 空の入力欄で `/` をもう1度押すと、下の階層まで探すファイル検索を開く。
            // ファイル名に `/` は使えず、絞り込みの字としては何にも一致しないため、別の動作に割り当てている。
            KeyCode::Char('/') if self.filter_buffer.is_empty() => {
                self.filter_buffer.clear();
                if let Some(p) = self.active_pane_mut() {
                    p.clear_filter();
                }
                self.mode = Mode::Normal;
                self.start_file_finder();
            }
            KeyCode::Char(c) => {
                self.filter_buffer.push(c);
                self.apply_filter_buffer();
            }
            _ => {}
        }
        Ok(())
    }
}
