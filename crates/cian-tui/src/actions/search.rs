//! 検索・grep の置換・Office で開く操作・マーク・ブランチの表示を扱う。

use super::*;

impl App {
    // ------- Recursive search -------
    pub(crate) fn start_find_prompt(&mut self) {
        self.open_popup(text_input(
                "find (recursive)",
                "name contains   (Ctrl+V paste, Ctrl+A select all):",
                String::new(),
                InputKind::FindRecursive,
            ));
    }

    /// The synced libraries from `init.lua`, as the core wants them.
    pub(super) fn sync_maps(&self) -> Vec<cian_core::office::SyncMap> {
        self.config
            .sharepoint
            .iter()
            .map(|(l, u)| cian_core::office::SyncMap {
                local: crate::expand_path(l),
                url: u.clone(),
            })
            .collect()
    }

    /// The file under the cursor, its document kind, and its address in the
    /// cloud — everything the two Office commands need, or a reason why not.
    pub(super) fn office_target(&self) -> Result<(std::path::PathBuf, cian_core::office::Doc, String), String> {
        let path = self
            .active_pane()
            .and_then(|p| p.selected())
            .filter(|e| !e.is_dir && !e.is_parent)
            .map(|e| e.path.clone())
            .ok_or_else(|| tr(self.lang, "select a document first", "先にドキュメントを選んでください").to_string())?;
        let doc = cian_core::office::classify(&path).ok_or_else(|| {
            tr(self.lang, "not an Office document", "Office のドキュメントではありません").to_string()
        })?;
        let maps = self.sync_maps();
        if maps.is_empty() {
            return Err(tr(self.lang, "no synced libraries configured. see cian.sharepoint{} in init.lua", "同期ライブラリが未設定です。init.lua の cian.sharepoint{} を参照").to_string());
        }
        let url = cian_core::office::cloud_url(&path, &maps).ok_or_else(|| {
            tr(self.lang,
               "that file is not inside a configured library",
               "そのファイルは設定済みライブラリの中にありません").to_string()
        })?;
        Ok((path, doc, url))
    }

    /// Whether the two Office entries would do anything here.
    pub(crate) fn office_target_ok(&self) -> bool {
        self.office_target().is_ok()
    }

    /// `:office` — hand the *cloud* copy to the desktop application.
    ///
    /// Not the synced local file: opening that gets a copy to reconcile later,
    /// while the `ofe|u|` URI is what makes check-out and co-authoring work.
    pub(crate) fn open_in_office(&mut self) {
        let (_, doc, url) = match self.office_target() {
            Ok(t) => t,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let Some(uri) = cian_core::office::app_uri(doc, &url) else {
            self.message = Some(tr(self.lang,
                "a PDF has no Office application to hand it to",
                "PDF に渡せる Office アプリはありません").into());
            return;
        };
        match crate::os_open(std::path::Path::new(&uri)) {
            Ok(()) => self.message = Some(format!("{}: {}", doc.label(), url)),
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("開けません: {e}")
            } else {
                format!("could not open: {e}")
            }),
        }
    }

    /// `:officelink` — write a `.url` shortcut to the cloud copy.
    ///
    /// The thing to paste into a mail or a ticket: it points at the library
    /// rather than at one machine's sync folder, so it still works for whoever
    /// receives it.
    pub(crate) fn write_office_link(&mut self) {
        let (path, _, url) = match self.office_target() {
            Ok(t) => t,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dest = self
            .opposite_pane_cwd()
            .or_else(|| path.parent().map(|p| p.to_path_buf()))
            .unwrap_or_default()
            .join(format!("{stem}.url"));
        match std::fs::write(&dest, cian_core::office::url_shortcut(&url)) {
            Ok(()) => {
                self.message = Some(format!("{}", dest.display()));
                self.reload_both();
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("ショートカットを作成できません: {e}")
            } else {
                format!("could not write the shortcut: {e}")
            }),
        }
    }

    /// Mark everything here — or, in the viewer, select the whole file.
    ///
    /// One action for both, because "select all" is one idea and which of the
    /// two it means is simply which one is in front of you.
    pub(crate) fn mark_all(&mut self) {
        if matches!(self.popup, Popup::Viewer { .. }) {
            let mut n = 0usize;
            if let Popup::Viewer { view, visual, anchor, line, col, goal, .. } = &mut self.popup {
                n = view.lines.len();
                if n == 0 {
                    return;
                }
                *anchor = (0, 0);
                *line = n - 1;
                *col = 0;
                *goal = 0;
                *visual = Some(ViewVisual::Line);
            }
            self.message = Some(if self.lang == Lang::Ja {
                format!("{n} 行すべて選択（y でコピー、Esc で解除）")
            } else {
                format!("all {n} line(s) selected. y copies, Esc clears")
            });
            return;
        }
        let mut n = 0usize;
        if let Some(p) = self.active_pane_mut() {
            // `..` is not a file; marking it would put the parent directory
            // into every operation the marks are for.
            for e in p.entries.iter().filter(|e| !e.is_parent) {
                p.marks.insert(e.path.clone());
                n += 1;
            }
        }
        self.message = Some(if self.lang == Lang::Ja {
            format!("{n} 件マーク（Space で個別解除、Esc で全解除）")
        } else {
            format!("{n} marked. Space unmarks one, Esc clears them")
        });
    }

    pub(crate) fn start_grep_prompt(&mut self) {
        self.open_popup(text_input(
                "grep (recursive)",
                "text inside files   (Ctrl+V paste, Ctrl+A select all):",
                String::new(),
                InputKind::GrepRecursive,
            ));
    }

    /// `r` in the grep results: ask what the matched text should become.
    ///
    /// The pattern is not asked for again — it is the one that produced the
    /// list on screen, and re-typing it is the easiest way to replace
    /// something other than what you are looking at.
    pub(crate) fn start_grep_replace(&mut self) -> Result<()> {
        let Some(job) = self.find_job.as_ref() else { return Ok(()) };
        if job.mode != cian_core::search::Mode::Content {
            self.message =
                Some(tr(self.lang, "replace works on a grep, not a name search", "置換は grep の結果にだけできます（名前で探した結果では使えません）").into());
            return Ok(());
        }
        let pattern = job.query.clone();
        // One entry per file, in the order the grep reached them: a file with
        // twenty matching lines is still one file to open and rewrite.
        let mut paths: Vec<PathBuf> = Vec::new();
        if let Popup::FindResults { hits, .. } = &self.popup {
            for h in hits {
                if !h.is_dir && !paths.contains(&h.path) {
                    paths.push(h.path.clone());
                }
            }
        }
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing to replace in", "置換対象がありません").into());
            return Ok(());
        }
        self.stop_find();
        self.open_popup(text_input(
            format!("replace in {} file(s)", paths.len()),
            format!("replace {pattern:?} with   (blank = delete it):"),
            String::new(),
            InputKind::GrepReplaceWith { paths, pattern },
        ));
        Ok(())
    }

    /// Build the preview: read every matched file and work out the exact lines
    /// that would change. Still nothing written.
    pub(crate) fn build_grep_replace(&mut self, paths: Vec<PathBuf>, pattern: &str, with: &str) {
        // The grep already decided what `pattern` means — a bare needle is a
        // case-insensitive substring, `/re/` a regex — so reuse its matcher
        // rather than re-parsing through `s/old/new/` and risking a different
        // answer to the one the user is looking at.
        let matcher = match cian_core::search::Matcher::parse(pattern) {
            Ok(m) => m,
            Err(e) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("検索の書き方が読めません: {e}")
                } else {
                    format!("bad pattern: {e}")
                });
                return;
            }
        };
        let sub = cian_core::substitute::Substitution {
            matcher,
            replacement: cian_core::substitute::unescape(with),
            confirm: false,
            // Every occurrence: a grep hit is a line, and replacing only the
            // first match on a line that has three is never what was meant.
            global: true,
        };
        let (changes, skipped) = cian_core::grepedit::plan(&paths, &sub);
        if changes.is_empty() {
            self.popup = Popup::None;
            self.message = Some(match (skipped.len(), self.lang == Lang::Ja) {
                (0, true) => format!("変わる行がありません。{pattern:?} に一致する行は同じままです"),
                (0, false) => format!("nothing to change: no line becomes different from {pattern:?}"),
                (n, true) => format!("変わる行がありません（{n} 件は読めませんでした）"),
                (n, false) => format!("nothing to change ({n} file(s) unreadable)"),
            });
            return;
        }
        let what = format!("{pattern} → {}", if with.is_empty() { "(nothing)" } else { with });
        self.open_popup(Popup::GrepReplace(Box::new(crate::ReplacePlan {
            changes,
            skipped,
            cursor: 0,
            scroll: 0,
            what,
        })));
    }

    /// Enter on the preview: write the checked lines and report what happened.
    pub(crate) fn commit_grep_replace(&mut self) -> Result<()> {
        let Popup::GrepReplace(plan) = std::mem::replace(&mut self.popup, Popup::None) else {
            return Ok(());
        };
        if !plan.changes.iter().any(|c| c.picked) {
            self.message = Some(tr(self.lang, "nothing checked. nothing was written", "チェックが無いので何も書いていません").into());
            return Ok(());
        }
        let report = cian_core::grepedit::apply(&plan.changes);
        let mut msg = format!("replaced {} line(s) in {} file(s)", report.lines, report.files);
        if report.stale > 0 {
            msg.push_str(&format!(
                " — {} line(s) skipped: the file changed since the preview",
                report.stale
            ));
        }
        if let Some(first) = report.errors.first() {
            msg.push_str(&format!(" — {first}"));
            if report.errors.len() > 1 {
                msg.push_str(&format!(" (+{} more)", report.errors.len() - 1));
            }
        }
        self.message = Some(msg);
        self.reload_both();
        Ok(())
    }

    /// Walk the tree below the focused pane on a worker thread.
    pub(crate) fn start_find(&mut self, needle: &str, mode: cian_core::search::Mode) {
        self.begin_find(needle, mode, None);
    }

    /// Flatten the focused pane's whole subtree into that pane — "branch view".
    /// It reuses the search walker (an empty name query matches everything) and
    /// routes the result into the pane instead of a popup. Pressing it again on
    /// a flat pane leaves the view (handled by the caller).
    pub(crate) fn start_branch_view(&mut self) {
        let label = tr(self.lang, "branch", "ブランチ").to_string();
        self.begin_find("", cian_core::search::Mode::Name, Some(label));
    }

    /// Shared worker spawn for [`start_find`] and [`start_branch_view`]. With
    /// `to_pane` set, the streamed hits accumulate in the (hidden) results popup
    /// and are panelized into the active pane when the walk completes.
    pub(super) fn begin_find(&mut self, needle: &str, mode: cian_core::search::Mode, to_pane: Option<String>) {
        self.find_return = None; // a fresh search invalidates any stashed list
        let Some(root) = self.cwd() else { return };
        // `/re/` compiles to a regex; anything else is a literal substring. A
        // bad pattern stops here with its reason — searching for the wrong
        // thing silently would be worse.
        let mut query = match cian_core::search::Query::parse(needle, mode) {
            Ok(q) => q,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        query.include_hidden =
            self.active_pane().map(|p| p.show_hidden).unwrap_or(false);
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let worker_cancel = Arc::clone(&cancel);
        let worker_root = root.clone();
        std::thread::spawn(move || {
            let mut on_hit = |h: cian_core::search::Hit| {
                let _ = tx.send(FindMsg::Hit(h));
            };
            let outcome =
                cian_core::search::search(&worker_root, &query, &worker_cancel, &mut on_hit);
            let _ = tx.send(FindMsg::Done(outcome));
        });
        self.find_job = Some(FindJob {
            rx,
            cancel,
            root_label: root
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| root.display().to_string()),
            query: needle.to_string(),
            mode,
            done: None,
            to_pane,
        });
        self.open_popup(Popup::FindResults { hits: Vec::new(), cursor: 0, scroll: 0 });
    }

    /// Load a set of search hits into the active pane as a flat listing so the
    /// normal cursor, marks and file operations act on them. Shared by branch
    /// view (all files) and "panelize" from the grep results (`files_only`
    /// off — keep whatever matched, one row per path).
    pub(crate) fn panelize_active(
        &mut self,
        label: String,
        hits: &[cian_core::search::Hit],
        files_only: bool,
    ) {
        let mut seen = std::collections::HashSet::new();
        let mut entries = Vec::new();
        for h in hits {
            if files_only && h.is_dir {
                continue;
            }
            // One row per file: a content grep reports every matching line.
            if !seen.insert(h.path.clone()) {
                continue;
            }
            entries.push(cian_core::Entry::flat(&h.rel, h.path.clone(), h.is_dir));
        }
        if entries.is_empty() {
            self.message = Some(tr(self.lang, "nothing to show", "表示するものがありません").into());
            return;
        }
        let n = entries.len();
        if let Some(t) = self.active_file_tabs_mut() {
            t.active_mut().enter_flat(label, entries);
        }
        self.message = Some(format!("{} {}", n, tr(self.lang, "entries", "件")));
    }

    /// `b`: toggle branch view for the focused pane.
    pub(crate) fn toggle_branch_view(&mut self) {
        if self.active_pane().map(|p| p.is_flat()).unwrap_or(false) {
            if let Some(p) = self.active_pane_mut() {
                let _ = p.leave_flat();
            }
            return;
        }
        self.start_branch_view();
    }

    /// Collect whatever the search has produced. Returns true to repaint.
    pub(crate) fn poll_find_job(&mut self) -> bool {
        let Some(job) = &mut self.find_job else { return false };
        let mut changed = false;
        let mut batch = Vec::new();
        loop {
            match job.rx.try_recv() {
                Ok(FindMsg::Hit(h)) => batch.push(h),
                Ok(FindMsg::Done(o)) => {
                    job.done = Some(o);
                    changed = true;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    if job.done.is_none() {
                        job.done = Some(cian_core::search::Outcome::Complete);
                        changed = true;
                    }
                    break;
                }
            }
        }
        if !batch.is_empty() {
            changed = true;
            if let Popup::FindResults { hits, .. } = &mut self.popup {
                hits.extend(batch);
            }
        }
        // A branch view routes its walk into the pane, not the popup: once the
        // walk finishes, panelize the accumulated hits and drop the popup.
        let finished_to_pane = self
            .find_job
            .as_ref()
            .map(|j| j.done.is_some() && j.to_pane.is_some())
            .unwrap_or(false);
        if finished_to_pane {
            let label = self.find_job.as_ref().and_then(|j| j.to_pane.clone()).unwrap_or_default();
            let hits = match std::mem::replace(&mut self.popup, Popup::None) {
                Popup::FindResults { hits, .. } => hits,
                other => {
                    self.popup = other;
                    Vec::new()
                }
            };
            self.stop_find();
            // Branch view lists files only — a flat listing of folders is not
            // what "flatten the tree" means.
            self.panelize_active(label, &hits, true);
            changed = true;
        }
        changed
    }

    /// Go to the highlighted result: into the directory, or onto the file.
    pub(crate) fn open_find_hit(&mut self) -> Result<()> {
        let Popup::FindResults { hits, cursor, .. } = &self.popup else { return Ok(()) };
        let Some(hit) = hits.get(*cursor).cloned() else { return Ok(()) };

        // A grep hit (content match) opens the viewer right on the matched
        // line — the whole reason you grepped. The results list is stashed so
        // Esc from the viewer returns to it, for scanning hit after hit. A name
        // match just navigates to the file.
        if let Some((lineno, _)) = &hit.line {
            let results = std::mem::replace(&mut self.popup, Popup::None);
            self.find_return = Some(Box::new(results));
            self.stop_find(); // freeze the list; the stash already holds the hits
            let name = hit
                .path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| hit.rel.display().to_string());
            self.open_viewer_at(&hit.path, &name, lineno.saturating_sub(1));
            self.message = Some(tr(self.lang, "Esc → back to results", "Esc で結果一覧へ戻ります").into());
            return Ok(());
        }
        self.popup = Popup::None;
        self.stop_find();

        let (dir, name) = if hit.is_dir {
            (hit.path.clone(), None)
        } else {
            match hit.path.parent() {
                Some(p) => (p.to_path_buf(), Some(hit.path.clone())),
                None => return Ok(()),
            }
        };
        if let Some(p) = self.active_pane_mut() {
            p.jump_to(dir)?;
            if let Some(target) = name {
                if let Some(i) = p.entries.iter().position(|e| e.path == target) {
                    p.cursor = i;
                }
            }
        }
        self.message = Some(format!("→ {}", hit.rel.display()));
        Ok(())
    }

    pub(crate) fn stop_find(&mut self) {
        if let Some(job) = self.find_job.take() {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    // ------- Jump to a typed path -------
    pub(crate) fn start_jump_path(&mut self) {
        // Seed with the current directory: most jumps are edits of where you
        // already are, and it doubles as a reminder of the expected form.
        let here = self.active_pane().map(|p| p.cwd.display().to_string()).unwrap_or_default();
        self.open_popup(text_input(
                "go to path",
                "directory to enter, or file to open:",
                here,
                InputKind::JumpPath,
            ));
    }

    /// Enter a typed directory, or open a typed file with its usual program.
    pub(crate) fn finish_jump_path(&mut self, raw: &str) -> Result<()> {
        let raw = raw.trim();
        if raw.is_empty() {
            self.message = Some(tr(self.lang, "cancelled", "中止しました").into());
            return Ok(());
        }
        let path = expand_path(raw);
        if !path.exists() {
            self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("そのようなパスはありません: {}", path.display())
        } else {
            format!("no such path: {}", path.display())
        });
            return Ok(());
        }
        if path.is_dir() {
            if let Some(p) = self.active_pane_mut() {
                p.jump_to(path.clone())?;
            }
            self.message = Some(format!("→ {}", path.display()));
            return Ok(());
        }
        // A file: put the cursor on it in its own directory, then open it the
        // same way Enter would — including any init.lua on_open handler.
        if let Some(parent) = path.parent().map(|p| p.to_path_buf()) {
            if let Some(p) = self.active_pane_mut() {
                let _ = p.jump_to(parent);
                if let Some(i) = p.entries.iter().position(|e| e.path == path) {
                    p.cursor = i;
                }
            }
        }
        self.open_externally();
        Ok(())
    }

    /// Open the context menu beside the highlighted entry, as though it had
    /// been right-clicked.
    pub(crate) fn open_menu_at_cursor(&mut self) {
        let rect = match self.focused {
            FocusedPane::Left => self.layout_rects.left,
            FocusedPane::Right => self.layout_rects.right,
            FocusedPane::Shell => self.layout_rects.shell,
        };
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        // Anchor on the cursor's row so the menu appears next to what it acts
        // on, the same as a right-click would.
        let view_h = rect.height.saturating_sub(2);
        let offset = self
            .active_pane()
            .map(|p| {
                let first = p.cursor.saturating_sub(view_h.saturating_sub(1) as usize);
                (p.cursor - first) as u16
            })
            .unwrap_or(0);
        let row = (rect.y + 1 + offset).min(rect.y + rect.height.saturating_sub(1));
        self.open_context_menu(rect.x + 4, row);
    }

    // ------- Manual -------
    pub(crate) fn open_manual(&mut self) {
        // Reading the keys is a question about the window, not a request to
        // close whatever is open in it. A panel docked beside the listing steps
        // aside and comes back when the manual does. See `stash_viewer`.
        self.open_popup(Popup::Manual { lines: manual_lines(&self.keymap, self.menu_lang), scroll: 0 });
    }
}
