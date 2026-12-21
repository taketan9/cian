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

    /// Prompt for a new shortcut's name in the group at `path`. `group` makes a
    /// folder (name only, no target step).
    pub(crate) fn start_shortcut_add(&mut self, path: Vec<usize>, group: bool) {
        let title = if group { "new folder — name" } else { "new shortcut — name" };
        self.open_popup(text_input(
            title,
            "name:",
            String::new(),
            InputKind::ShortcutName { path, edit_idx: None, group },
        ));
    }

    pub(crate) fn start_shortcut_edit(&mut self, path: Vec<usize>, idx: usize) {
        let Some(s) = sc_level(&self.shortcuts.entries, &path).get(idx).cloned() else { return };
        let group = s.is_group();
        self.open_popup(text_input(
            "edit shortcut — name",
            "name:",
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
        // Groups are descended in the key handler, not executed.
        if entry.is_group() {
            return Ok(());
        }
        let target = entry.target_str().to_string();

        // URL?
        if target.starts_with("http://")
            || target.starts_with("https://")
            || target.starts_with("file://")
        {
            let _ = os_open(&target);
            self.message = Some(format!("◂ {}", entry.name));
            return Ok(());
        }

        let path = expand_tilde(Path::new(&target));

        // macOS .app bundles are technically directories. Always hand them to
        // `open` so the app launches instead of cd-ing into the package.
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

        // Plain directory → navigate.
        if path.is_dir() {
            if let Some(p) = self.active_pane_mut() {
                p.jump_to(path)?;
            }
            self.message = Some(format!("◂ {}", entry.name));
            return Ok(());
        }

        // File or other existing entity → OS default.
        if path.exists() {
            let _ = os_open(&path);
            self.message = Some(format!("◂ {}", entry.name));
            return Ok(());
        }

        // Fallback: hand off the raw string to the OS opener (e.g. unknown protocols).
        match os_open(&target) {
            Ok(()) => self.message = Some(format!("◂ {}", entry.name)),
            Err(e) => self.message = Some(shortcut_failed(self.lang, &e.to_string())),
        }
        Ok(())
    }

    // ------- History -------
    /// `Alt+←` / `Alt+h` — the browser's back arrow, over this pane's
    /// directory history. Says so when there is nowhere to go, rather than
    /// swallowing the key.
    pub(crate) fn pane_go_back(&mut self) {
        let moved = self.active_pane_mut().map(|p| p.go_back().unwrap_or(false)).unwrap_or(false);
        self.message = Some(if moved {
            let cwd = self.active_pane().map(|p| p.cwd.display().to_string()).unwrap_or_default();
            format!("◀ {cwd}")
        } else {
            tr(self.lang, "no earlier directory", "戻れる履歴がありません").into()
        });
    }

    /// `Alt+→` / `Alt+l` — forward again, undoing a back step.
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

    // ------- Incremental filter -------
    /// Start filtering, seeded with the pane's current filter so `/` reopens
    /// and edits an existing narrowing rather than discarding it.
    pub(crate) fn start_filter(&mut self) {
        self.filter_buffer = self.active_pane().map(|p| p.filter.clone()).unwrap_or_default();
        self.mode = Mode::Filter;
    }

    /// Push the buffer into the pane, narrowing the listing as the user types.
    pub(crate) fn apply_filter_buffer(&mut self) {
        let buf = self.filter_buffer.clone();
        if let Some(p) = self.active_pane_mut() {
            p.set_filter(buf);
        }
    }

    pub(crate) fn handle_filter_key(&mut self, key: KeyEvent) -> Result<()> {
        match key.code {
            // Esc abandons the narrowing entirely and restores the full list.
            KeyCode::Esc => {
                self.filter_buffer.clear();
                if let Some(p) = self.active_pane_mut() {
                    p.clear_filter();
                }
                self.mode = Mode::Normal;
            }
            // Enter keeps the filter applied and returns to normal keys, so the
            // narrowed list can be marked and operated on.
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
            // `//` opens the fuzzy finder. A slash cannot appear in a filename
            // on any platform — it is the separator on Unix and an illegal
            // character on Windows — and the filter matches names alone, so a
            // leading slash was input that could never match anything. It costs
            // nothing to give it a meaning, and the meaning writes itself: one
            // slash narrows what is here, two goes looking underneath.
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
