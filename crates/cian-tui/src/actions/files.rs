//! ファイルの操作（転送・削除・名前の変更・新規作成・検索）を始める。

use super::*;

impl App {
    /// Send the clipboard's text to the shell, as typing it would. Raw, with
    /// newlines: pasting a command line into a shell is meant to run it, and
    /// this does not know whether the child enabled bracketed paste, so it
    /// adds no wrapper (a stray `\x1b[200~` would otherwise print as garbage).
    pub(crate) fn paste_text_to_shell(&mut self) {
        match self.clipboard_text() {
            Some(t) => {
                if let Some(s) = self.shell.active_session_mut() {
                    s.write_input(t.as_bytes());
                } else {
                    self.message = Some(tr(self.lang, "no shell to paste into", "貼り付け先のシェルがありません").into());
                }
            }
            None => self.message = Some(tr(self.lang, "clipboard has no text", "クリップボードにテキストがありません").into()),
        }
    }

    // ------- Visual mode -------
    pub(crate) fn visual_start(&mut self) {
        if let Some(p) = self.active_pane() {
            self.visual_anchor = Some(p.cursor);
            self.mode = Mode::Visual;
        }
    }

    pub(crate) fn visual_commit(&mut self) {
        let anchor = match self.visual_anchor.take() {
            Some(a) => a,
            None => { self.mode = Mode::Normal; return; }
        };
        if let Some(p) = self.active_pane_mut() {
            let cur = p.cursor;
            let (a, b) = if anchor <= cur { (anchor, cur) } else { (cur, anchor) };
            for i in a..=b { p.set_mark_at(i); }
        }
        self.mode = Mode::Normal;
    }

    pub(crate) fn visual_cancel_and_clear_all(&mut self) {
        self.visual_anchor = None;
        if let Some(p) = self.active_pane_mut() { p.clear_marks(); }
        self.mode = Mode::Normal;
    }

    // ------- Confirmation flows -------
    pub(crate) fn start_transfer(&mut self, op: PendingOp) {
        // Copying out of an archive is an extraction; moving would mean
        // deleting members, which waits for the zip-write phase.
        if self.in_archive() {
            if matches!(op, PendingOp::Move) {
                self.message = Some(tr(
                    self.lang,
                    "an archive cannot be moved out of. copy extracts instead",
                    "アーカイブ内から移動はできません。コピーで展開してください",
                ).into());
                return;
            }
            if let Some(dest) = self.opposite_pane_cwd() {
                self.archive_copy_out(dest);
            }
            return;
        }
        // Copying toward a pane that is browsing a zip adds the files to it.
        if let Some((archive, sub)) = self
            .opposite_pane_ref()
            .and_then(|p| p.archive_view())
            .map(|(a, s)| (a.to_path_buf(), s.to_string()))
        {
            if matches!(op, PendingOp::Move) {
                self.message = Some(tr(
                    self.lang,
                    "copy adds to the zip; move is not supported",
                    "zipへはコピー（追加）だけです。移動はできません",
                ).into());
                return;
            }
            if !self.require_zip_writable(&archive) {
                return;
            }
            let sources = self.target_paths();
            if sources.is_empty() {
                self.message = Some(tr(self.lang, "nothing to operate on", "操作する対象がありません").into());
                return;
            }
            self.open_popup(Popup::ConfirmZipAdd { archive, sub, sources });
            return;
        }
        // Copying to/from a remote pane is an SFTP transfer, not a local copy.
        if self.try_remote_pane_transfer(matches!(op, PendingOp::Move)) {
            return;
        }
        let Some(dest) = self.opposite_pane_cwd() else { return };
        let targets = match self.active_pane() {
            Some(p) => p.target_paths(),
            None => return,
        };
        if targets.is_empty() { self.message = Some(tr(self.lang, "nothing to operate on", "操作する対象がありません").into()); return; }
        self.confirm_transfer(op, targets, dest);
    }

    /// The one way a copy/move confirmation is opened.
    ///
    /// It exists so the collision list is worked out in exactly one place. Six
    /// keys and menu items reach this popup (`c`, `m`, `:cp`, `:mv`, a drag
    /// between panes, a drop from the desktop); a `clashes` field each of them
    /// filled in for itself would be six chances for one of them to pass an
    /// empty list and quietly promise "nothing here will be overwritten".
    pub(crate) fn confirm_transfer(&mut self, op: PendingOp, targets: Vec<PathBuf>, dest: PathBuf) {
        let popup = transfer_popup(op, targets, dest);
        self.open_popup(popup);
    }

    pub(crate) fn start_delete(&mut self) {
        if self.in_archive() {
            self.archive_delete();
            return;
        }
        let targets = match self.active_pane() {
            Some(p) => p.target_paths(),
            None => return,
        };
        if targets.is_empty() { self.message = Some(tr(self.lang, "nothing to delete", "削除する対象がありません").into()); return; }
        self.open_popup(Popup::ConfirmDelete { targets });
    }

    pub(crate) fn start_rename(&mut self) {
        if self.in_archive() {
            self.archive_rename_start();
            return;
        }
        let Some(p) = self.active_pane() else { return };
        let Some(e) = p.selected() else { return };
        self.open_popup(text_input(
                "rename",
                "new name:",
                e.name.clone(),
                InputKind::Rename { original: e.path.clone() },
            ));
    }

    /// `:renamepattern` / right-click: pattern-based bulk rename of the marked files
    /// (or the one under the cursor). Prompts for the pattern; the proposed
    /// names are shown for review (the same checklist the AI rename uses)
    /// before anything touches disk.
    pub(crate) fn start_bulk_rename(&mut self) {
        let targets = self.target_paths();
        if targets.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected to rename", "リネーム対象がありません").into());
            return;
        }
        self.open_popup(text_input(
            "bulk rename",
            "pattern:  {name}_{n3}.{ext}   or   s/regex/replacement/gi",
            String::new(),
            InputKind::BulkRenamePattern { targets },
        ));
    }

    /// Build the rename review from a bulk pattern applied to `targets`. Reports
    /// a bad pattern rather than opening an empty review.
    pub(crate) fn build_bulk_rename(&mut self, targets: &[PathBuf], pattern: &str) {
        let names: Vec<String> = targets
            .iter()
            .map(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
            .collect();
        let news = match cian_core::rename::plan_batch(pattern, &names, cian_core::rename::Numbering::default()) {
            Ok(v) => v,
            Err(e) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("名前の変換が読めません: {}", e)
                } else {
                    format!("rename pattern: {}", e)
                });
                return;
            }
        };
        // Only offer entries that actually change to a non-empty, path-free name.
        let items: Vec<RenameItem> = targets
            .iter()
            .zip(names.iter())
            .zip(news.iter())
            .filter(|((_, old), new)| new.as_str() != old.as_str() && !new.is_empty() && !new.contains('/') && !new.contains('\\'))
            .map(|((path, old), new)| RenameItem {
                path: path.clone(),
                old: old.clone(),
                new: new.clone(),
                selected: true,
            })
            .collect();
        if items.is_empty() {
            self.message = Some(tr(self.lang, "the pattern changed no names", "パターンで変わる名前がありません").into());
            return;
        }
        self.open_popup(Popup::RenameReview { items, cursor: 0, scroll: 0 });
    }

    pub(crate) fn start_new_file(&mut self) {
        let Some(p) = self.active_pane() else { return };
        self.open_popup(text_input(
                "new file",
                "name:",
                String::new(),
                InputKind::NewFile { parent: p.cwd.clone() },
            ));
    }

    pub(crate) fn start_new_dir(&mut self) {
        let Some(p) = self.active_pane() else { return };
        self.open_popup(text_input(
                "new directory",
                "name:",
                String::new(),
                InputKind::NewDir { parent: p.cwd.clone() },
            ));
    }

    // ------- Search -------
    pub(crate) fn start_search(&mut self) {
        self.open_popup(Popup::Search { buffer: String::new() });
        self.mode = Mode::Search;
    }

    pub(crate) fn finish_search(&mut self) {
        let popup = std::mem::replace(&mut self.popup, Popup::None);
        let buffer = if let Popup::Search { buffer } = popup { buffer } else { return };
        self.mode = Mode::Normal;
        let q = buffer.trim().to_string();
        if q.is_empty() { return; }
        self.last_search_query = Some(q.clone());
        let ql = q.to_lowercase();
        if let Some(p) = self.active_pane_mut() {
            if let Some(i) = p.entries.iter().position(|e| e.name.to_lowercase().contains(&ql)) {
                p.cursor = i;
            } else {
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("パターンが見つかりません: {}", q)
        } else {
            format!("pattern not found: {}", q)
        });
            }
        }
    }
}
