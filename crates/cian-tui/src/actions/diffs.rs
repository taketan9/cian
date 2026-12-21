//! 差分とフォルダの比較、比較からのコピーと同期を扱う。

use super::*;

impl App {
    /// Compare the file under the left pane's cursor with the right pane's.
    ///
    /// Deliberately not "the focused pane against the other one": the whole
    /// gesture is to put A on the left and B on the right, and which pane the
    /// cursor happens to be in at the moment of pressing the key should not
    /// silently swap the two sides of the result.
    pub(crate) fn open_diff(&mut self) {
        // The `..` row is never a comparison subject; treat it as no selection.
        let pick = |t: &PaneTabs| t.active_ref().selected().filter(|e| !e.is_parent).cloned();
        let (Some(a), Some(b)) = (pick(&self.left), pick(&self.right)) else {
            self.message = Some(tr(self.lang, "select a file (or a folder) in each pane to compare", "比較するには各ペインでファイル（またはディレクトリ）を選んでください").into());
            return;
        };
 // **サーバのものは落としてから比べる**。パスをそのまま
        // 読んでいたころは、サーバの中のパスが手元に無く「開けません」で終わって
        // いた。落として比べ、閉じたら消す。読むだけなので書き戻しは無い。
        if self.remote_targets.iter().any(|t| t.is_some()) && self.start_remote_diff(&a, &b) {
            return;
        }
        // Two directories: a recursive tree comparison. Two files: a line diff.
        if a.is_dir && b.is_dir {
            self.start_dir_compare(a.path.clone(), b.path.clone(), a.name.clone(), b.name.clone());
            return;
        }
        if a.is_dir || b.is_dir {
            self.message = Some(tr(self.lang, "compare two files, or two folders. not one of each", "ファイル同士かディレクトリ同士で比較してください（混ぜられません）").into());
            return;
        }
        self.open_diff_paths(&a.path, &b.path, &a.name, &b.name);
    }

    /// 2つのパスの差分を開く。`open_diff` の後半で、**落としてきた複製でも同じ**
    /// 見せる名前だけは元のものを渡す（一時ファイルの名前は人に意味が無い）。
    pub(crate) fn open_diff_paths(
        &mut self,
        left: &std::path::Path,
        right: &std::path::Path,
        lname: &str,
        rname: &str,
    ) {
        /// 見せる名前と、実際に読むパスである。落としてきた複製では二つが食い違う。
        struct Named {
            path: std::path::PathBuf,
            name: String,
        }
        let a = Named { path: left.to_path_buf(), name: lname.to_string() };
        let b = Named { path: right.to_path_buf(), name: rname.to_string() };
        match cian_core::diff::diff_files(&a.path, &b.path) {
            Ok(result) => {
                // Identical files get a clear notice rather than a diff of
                // nothing — the same feedback the folder compare now gives.
                if !result.rows.iter().any(|r| r.is_difference()) {
                    self.open_popup(Popup::Notice {
                        lines: vec![
                            tr(self.lang, "The two files are identical", "2つのファイルは同一です").to_string(),
                            String::new(),
                            format!("{}  ↔  {}", a.name, b.name),
                        ],
                    });
                    return;
                }
                let folded = cian_core::diff::fold(&result.rows, cian_core::diff::CONTEXT);
                self.open_popup(Popup::Diff {
                    left: a.name.clone(),
                    right: b.name.clone(),
                    left_path: a.path.clone(),
                    right_path: b.path.clone(),
                    encoding: cian_core::viewer::TextEncoding::Utf8,
                    result,
                    folded,
                    // Folded to begin with: the differences are what was asked
                    // for, and on two near-identical files the unfolded view
                    // opens on a screen of agreement.
                    fold: true,
                    scroll: 0,
                    find: None,
                    find_input: None,
                });
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("比較できません: {}", e)
            } else {
                format!("cannot compare: {}", e)
            }),
        }
    }

    /// Compare two directory trees on a worker thread, showing the differing
    /// paths when it finishes. Esc cancels a long walk.
    pub(crate) fn start_dir_compare(&mut self, left: PathBuf, right: PathBuf, ln: String, rn: String) {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let worker_cancel = Arc::clone(&cancel);
        let (l, r) = (left.clone(), right.clone());
        std::thread::spawn(move || {
            // Rate-limit the ticks: the core already reports every 16 entries,
            // but a huge tree still produces plenty; forward at most ~30/s.
            let mut last = Instant::now() - Duration::from_secs(1);
            let mut on_progress = |p: &cian_core::progress::Progress| {
                if last.elapsed() >= Duration::from_millis(33) {
                    last = Instant::now();
                    let _ = tx.send(DiffMsg::Tick(p.clone()));
                }
            };
            let diff = cian_core::dirdiff::compare(&l, &r, &worker_cancel, &mut on_progress);
            let _ = tx.send(DiffMsg::Done(diff));
        });
        self.diff_job = Some(DiffJob {
            rx,
            cancel,
            left_root: left,
            right_root: right,
            left: ln,
            right: rn,
            latest: cian_core::progress::Progress::default(),
            label: "comparing folders",
            started: Instant::now(),
        });
    }

    /// Drain progress and install the result when the worker finishes.
    pub(crate) fn poll_diff_job(&mut self) -> bool {
        let Some(job) = &mut self.diff_job else { return false };
        let mut done = None;
        let mut changed = false;
        loop {
            match job.rx.try_recv() {
                Ok(DiffMsg::Tick(p)) => {
                    job.latest = p;
                    changed = true;
                }
                Ok(DiffMsg::Done(d)) => {
                    done = Some(d);
                    changed = true;
                    break;
                }
                Err(_) => break,
            }
        }
        let Some(diff) = done else { return changed };
        let job = self.diff_job.take().unwrap();
        if diff.cancelled {
            self.message = Some(tr(self.lang, "comparison cancelled", "比較を中止しました").into());
            return true;
        }
        if diff.is_identical() {
            // A clear notice, not just a status line — the compare felt
            // unresponsive when identical folders only whispered a message.
            self.open_popup(Popup::Notice {
                lines: vec![
                    tr(self.lang, "The two folders are identical", "2つのディレクトリは同一です").to_string(),
                    String::new(),
                    format!("{}  ↔  {}", job.left, job.right),
                ],
            });
            return true;
        }
        self.open_popup(Popup::DirCompare {
            left: job.left,
            right: job.right,
            left_root: job.left_root,
            right_root: job.right_root,
            entries: diff.entries,
            cursor: 0,
            scroll: 0,
            truncated: diff.truncated,
        });
        true
    }

    /// Jump both panes to the highlighted diff entry (whichever side has it),
    /// putting the cursor on it, and close the comparison.
    pub(crate) fn dir_compare_goto(&mut self) {
        let Popup::DirCompare { entries, cursor, left_root, right_root, .. } = &self.popup else {
            return;
        };
        let Some(e) = entries.get(*cursor) else { return };
        use cian_core::dirdiff::Status;
        let rel = e.rel.clone();
        let (status, lr, rr) = (e.status, left_root.clone(), right_root.clone());
        self.popup = Popup::None;
        let go = |pane: &mut PaneTabs, root: &Path, rel: &Path| {
            let full = root.join(rel);
            let dir = if full.is_dir() { full.clone() } else { full.parent().map(|p| p.to_path_buf()).unwrap_or(full.clone()) };
            let p = pane.active_mut();
            if p.jump_to(dir).is_ok() {
                if let Some(i) = p.entries.iter().position(|x| x.path == full) {
                    p.cursor = i;
                }
            }
        };
        if status != Status::OnlyRight {
            go(&mut self.left, &lr, &rel);
        }
        if status != Status::OnlyLeft {
            go(&mut self.right, &rr, &rel);
        }
        self.message = Some(format!("→ {}", rel.display()));
    }

    /// The open diff (file or folder) rendered as plain text, for copy/save.
    pub(crate) fn diff_as_text(&self) -> Option<String> {
        use cian_core::diff::Row;
        match &self.popup {
            Popup::Diff { left, right, result, .. } => {
                let mut out = format!("--- {}\n+++ {}\n", left, right);
                if result.binary {
                    out.push_str(if result.identical {
                        "(binary files, identical)\n"
                    } else {
                        "(binary files differ)\n"
                    });
                    return Some(out);
                }
                for r in &result.rows {
                    match r {
                        Row::Same { left: l, .. } => out.push_str(&format!("  {}\n", l.text)),
                        Row::Removed { left: l } => out.push_str(&format!("- {}\n", l.text)),
                        Row::Added { right: rr } => out.push_str(&format!("+ {}\n", rr.text)),
                        Row::Changed { left: l, right: rr } => {
                            out.push_str(&format!("- {}\n+ {}\n", l.text, rr.text));
                        }
                        Row::Skipped { lines } => out.push_str(&format!("  … {} identical lines\n", lines)),
                    }
                }
                Some(out)
            }
            Popup::DirCompare { left, right, entries, .. } => {
                use cian_core::dirdiff::Status;
                let mut out = format!("# compare  {}  ↔  {}\n", left, right);
                for e in entries {
                    let mark = match e.status {
                        Status::OnlyLeft => "-",
                        Status::OnlyRight => "+",
                        Status::Differ => "~",
                    };
                    out.push_str(&format!("{} {}\n", mark, e.rel.display()));
                }
                Some(out)
            }
            _ => None,
        }
    }

    /// The comparison on screen as a WinMerge-style HTML report (side by side),
    /// or `None` if no comparison is open.
    pub(crate) fn diff_as_html(&self) -> Option<String> {
        match &self.popup {
            Popup::Diff { left, right, result, .. } => {
                Some(cian_core::diff::to_html(result, left, right))
            }
            Popup::DirCompare { left, right, entries, truncated, .. } => {
                Some(cian_core::dirdiff::to_html(entries, left, right, *truncated))
            }
            _ => None,
        }
    }

    /// The comparison on screen as a side-by-side Markdown table, or `None`.
    pub(crate) fn diff_as_markdown(&self) -> Option<String> {
        match &self.popup {
            Popup::Diff { left, right, result, .. } => {
                Some(cian_core::diff::to_markdown(result, left, right))
            }
            Popup::DirCompare { left, right, entries, truncated, .. } => {
                Some(cian_core::dirdiff::to_markdown(entries, left, right, *truncated))
            }
            _ => None,
        }
    }

    /// Move the diff view to the next/previous row whose text matches the
    /// active search (case-insensitive). `from_here` includes the current row
    /// (used right after confirming a search).
    pub(crate) fn diff_search_jump(&mut self, forward: bool, from_here: bool) {
        use cian_core::diff::Row;
        let Popup::Diff { result, folded, fold, scroll, find, .. } = &mut self.popup else { return };
        let Some(q) = find.as_ref().map(|s| s.to_lowercase()) else { return };
        let rows: &[Row] = if *fold { folded } else { &result.rows };
        let hit = |r: &Row| -> bool {
            let txt = |o: Option<&cian_core::diff::Line>| o.map(|l| l.text.to_lowercase()).unwrap_or_default();
            match r {
                Row::Same { left, right } => txt(Some(left)).contains(&q) || txt(Some(right)).contains(&q),
                Row::Changed { left, right } => txt(Some(left)).contains(&q) || txt(Some(right)).contains(&q),
                Row::Removed { left } => txt(Some(left)).contains(&q),
                Row::Added { right } => txt(Some(right)).contains(&q),
                Row::Skipped { .. } => false,
            }
        };
        let n = rows.len();
        if n == 0 {
            return;
        }
        let found = if forward {
            let start = if from_here { *scroll } else { *scroll + 1 };
            (start..n).find(|&i| hit(&rows[i]))
        } else {
            (0..*scroll).rev().find(|&i| hit(&rows[i]))
        };
        match found {
            Some(i) => *scroll = i,
            None => self.message = Some(tr(self.lang, "no more matches", "一致なし").into()),
        }
    }

    /// Copy the diff/compare result to the clipboard.
    pub(crate) fn copy_diff(&mut self) {
        let Some(text) = self.diff_as_text() else { return };
        match self.clipboard.as_mut() {
            Some(cb) => {
                let _ = cb.set_text(text);
                self.message = Some(tr(self.lang, "◂ diff copied", "◂ 差分をコピーしました").into());
            }
            None => self.message = Some(tr(self.lang, "clipboard unavailable", "クリップボードを利用できません").into()),
        }
    }

    /// Prompt for a filename and save the diff/compare result into the active
    /// pane's directory.
    pub(crate) fn start_diff_save_as(&mut self) {
        let Some(text) = self.diff_as_text() else { return };
        let html = self.diff_as_html().unwrap_or_default();
        let md = self.diff_as_markdown().unwrap_or_default();
        self.open_popup(text_input(
            tr(self.lang, "save comparison as", "比較結果を保存"),
            tr(self.lang,
                ".html / .md = side by side; .txt = plain  (in the active pane):",
                ".html / .md = 左右並び、.txt = プレーン（アクティブペインに保存）:"),
            "diff.html".to_string(),
            InputKind::DiffSaveAs { text, html, md },
        ));
    }

    /// `>` / `<` in the folder compare: copy the highlighted entry across to the
    /// other tree at the same relative path. `to_right` copies left→right.
    /// A file or a whole directory; creates missing parent folders; confirms
    /// before overwriting an existing target.
    pub(crate) fn dir_compare_copy(&mut self, to_right: bool) {
        let Popup::DirCompare { entries, cursor, left_root, right_root, .. } = &self.popup else {
            return;
        };
        use cian_core::dirdiff::Status;
        let Some(e) = entries.get(*cursor) else { return };
        // The source must exist on the side we copy *from*.
        let missing_source = (to_right && e.status == Status::OnlyRight)
            || (!to_right && e.status == Status::OnlyLeft);
        if missing_source {
            self.message = Some(
                tr(self.lang, "nothing to copy on that side", "その側にコピー元がありません").into(),
            );
            return;
        }
        let (from_root, into_root) =
            if to_right { (left_root, right_root) } else { (right_root, left_root) };
        let src = from_root.join(&e.rel);
        let dst = into_root.join(&e.rel);
        let is_dir = e.is_dir;
        self.begin_diff_copy(src, dst, is_dir);
    }

    /// `]` / `[` in the folder compare: one-way sync the whole tree. `to_right`
    /// makes the right match the left — copying every path the left has that the
    /// right lacks or differs on. It never deletes, so anything that exists only
    /// on the destination is reported but left in place. Confirms first, listing
    /// the counts; the copy then runs on the worker (progress + done bell).
    pub(crate) fn dir_compare_sync(&mut self, to_right: bool) {
        use cian_core::dirdiff::Status;
        let Popup::DirCompare { entries, left_root, right_root, .. } = &self.popup else {
            return;
        };
        let (from_root, into_root) =
            if to_right { (left_root, right_root) } else { (right_root, left_root) };
        // The status that means "source-only" for this direction.
        let source_only = if to_right { Status::OnlyLeft } else { Status::OnlyRight };
        let dest_only = if to_right { Status::OnlyRight } else { Status::OnlyLeft };
        let mut ops = Vec::new();
        let mut extra = 0usize;
        for e in entries {
            match e.status {
                s if s == source_only => {}
                Status::Differ => {}
                s if s == dest_only => {
                    extra += 1;
                    continue;
                }
                _ => continue,
            }
            let src = from_root.join(&e.rel);
            // copy_one places the source under a destination *directory* at the
            // same relative parent, matching the per-entry copy.
            let dst_parent = into_root.join(&e.rel);
            let Some(dest_dir) = dst_parent.parent().map(Path::to_path_buf) else { continue };
            ops.push((src, dest_dir, e.is_dir));
        }
        if ops.is_empty() {
            self.message = Some(tr(
                self.lang,
                "already in sync in that direction",
                "その向きでは既に同期済みです",
            ).into());
            return;
        }
        let back = std::mem::replace(&mut self.popup, Popup::None);
        self.open_popup(Popup::ConfirmDirSync { to_right, ops, extra, back: Box::new(back) });
    }

    /// Confirmed folder sync: run every queued copy on the worker thread.
    pub(crate) fn confirm_dir_sync(&mut self) {
        let Popup::ConfirmDirSync { ops, .. } =
            std::mem::replace(&mut self.popup, Popup::None)
        else {
            return;
        };
        let total = ops.len();
        self.start_op("syncing", move |ctl| {
            let mut report = OpReport::default();
            let mut p = cian_core::progress::Progress {
                files_total: total,
                ..Default::default()
            };
            // Borrowed, not consumed: op closures are FnMut so a retryable
            // transfer can run twice (this one has no retries, but the bound
            // is shared).
            for (src, dest_dir, _is_dir) in ops.iter() {
                if ctl.cancel.load(Ordering::Relaxed) {
                    break;
                }
                p.current = src.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                (ctl.on_progress)(&p);
                if let Err(e) = std::fs::create_dir_all(dest_dir) {
                    report.note_error(format!("{}: {}", dest_dir.display(), e));
                } else {
                    match cian_core::ops::copy_one(src, dest_dir, Conflict::Overwrite) {
                        Ok(_) => report.ok += 1,
                        Err(e) => report.note_error(format!("{}: {}", src.display(), e)),
                    }
                }
                p.files_done += 1;
            }
            report
        });
    }

    /// Cancelled folder sync: put the comparison back.
    pub(crate) fn cancel_dir_sync(&mut self) {
        if let Popup::ConfirmDirSync { back, .. } =
            std::mem::replace(&mut self.popup, Popup::None)
        {
            self.popup = *back;
        }
    }

    /// `>` / `<` in the file diff: copy one side's file over the other. Always an
    /// overwrite (both files exist), so it always confirms.
    pub(crate) fn diff_copy(&mut self, to_right: bool) {
        let Popup::Diff { left_path, right_path, .. } = &self.popup else { return };
        let (src, dst) = if to_right {
            (left_path.clone(), right_path.clone())
        } else {
            (right_path.clone(), left_path.clone())
        };
        self.begin_diff_copy(src, dst, false);
    }

    /// Shared entry point: copy `src` onto `dst`. Copies straight away when the
    /// destination does not exist (nothing is lost); otherwise stashes the
    /// comparison popup and asks before overwriting.
    pub(super) fn begin_diff_copy(&mut self, src: PathBuf, dst: PathBuf, is_dir: bool) {
        if dst.exists() {
            let back = std::mem::replace(&mut self.popup, Popup::None);
            self.open_popup(Popup::ConfirmDiffCopy { src, dst, is_dir, back: Box::new(back) });
        } else {
            self.perform_diff_copy(&src, &dst, is_dir);
            self.after_diff_copy(&dst);
        }
    }

    /// Confirmed overwrite: restore the comparison, do the copy, refresh it.
    pub(crate) fn confirm_diff_copy(&mut self) {
        let Popup::ConfirmDiffCopy { src, dst, is_dir, back } =
            std::mem::replace(&mut self.popup, Popup::None)
        else {
            return;
        };
        self.popup = *back;
        self.perform_diff_copy(&src, &dst, is_dir);
        self.after_diff_copy(&dst);
    }

    /// Cancelled overwrite: just put the comparison back.
    pub(crate) fn cancel_diff_copy(&mut self) {
        if let Popup::ConfirmDiffCopy { back, .. } =
            std::mem::replace(&mut self.popup, Popup::None)
        {
            self.popup = *back;
        }
    }

    /// Do the copy, reporting success/failure to the status line. Uses
    /// `ops::copy_one` (a file or a whole directory), creating the destination's
    /// parent directories first so a deep only-on-one-side path lands.
    pub(super) fn perform_diff_copy(&mut self, src: &Path, dst: &Path, _is_dir: bool) {
        let Some(dest_dir) = dst.parent() else {
            self.message = Some(tr(self.lang, "bad destination", "宛先が不正です").into());
            return;
        };
        if let Err(e) = std::fs::create_dir_all(dest_dir) {
            self.message = Some(copy_failed(self.lang, &e.to_string()));
            return;
        }
        match cian_core::ops::copy_one(src, dest_dir, Conflict::Overwrite) {
            Ok(_) => {
                let name = src.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                self.message = Some(format!("◂ copied {} → {}", name, dst.display()));
            }
            Err(e) => self.message = Some(copy_failed(self.lang, &e.to_string())),
        }
    }

    /// After a successful copy-across, refresh the comparison so it reflects the
    /// now-reconciled state: the folder compare drops the entry (both sides
    /// match now); the file diff closes (the two files are identical). Both
    /// panes are reloaded in case the copy landed in a visible directory.
    pub(super) fn after_diff_copy(&mut self, _dst: &Path) {
        match &mut self.popup {
            Popup::DirCompare { entries, cursor, .. } => {
                if *cursor < entries.len() {
                    entries.remove(*cursor);
                }
                if !entries.is_empty() {
                    *cursor = (*cursor).min(entries.len() - 1);
                } else {
                    self.popup = Popup::None;
                    self.message = Some(
                        tr(self.lang, "folders reconciled", "ディレクトリを同期しました").into(),
                    );
                }
            }
            Popup::Diff { .. } => {
                self.popup = Popup::None;
            }
            _ => {}
        }
        self.invalidate_git();
        // Reload both listings — the copy may have landed in either pane.
        let _ = self.left.active_mut().reload();
        let _ = self.right.active_mut().reload();
    }

    /// Stash the current file diff and open the encoding picker for it.
    pub(crate) fn open_diff_encoding_picker(&mut self) {
        if !matches!(self.popup, Popup::Diff { .. }) {
            return;
        }
        let cur = if let Popup::Diff { encoding, .. } = &self.popup {
            cian_core::viewer::TextEncoding::ALL.iter().position(|e| e == encoding).unwrap_or(0)
        } else {
            0
        };
        let diff = std::mem::replace(&mut self.popup, Popup::None);
        self.open_popup(Popup::EncodingPicker { cursor: cur, target: EncTarget::Diff(Box::new(diff)) });
    }
}
