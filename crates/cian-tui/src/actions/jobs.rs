//! コピーなどの処理の実行・待ち行列・取り消し・やり直しを扱う。

use super::*;

impl App {
    /// Run a file operation on a worker thread, showing a progress popup —
    /// or, when one is already running, queue it to start automatically when
    /// the runner finishes (`:queue` lists and manages the line).
    pub(crate) fn start_op<F>(&mut self, label: &'static str, work: F)
    where
        F: FnMut(&mut cian_core::progress::Ctl) -> OpReport + Send + 'static,
    {
        // Transfers are the ops whose failures a retry can actually fix (a
        // network blip); local failures (permissions, missing files) are not
        // improved by trying again.
        let retries = if matches!(label, "uploading" | "downloading") { 2 } else { 0 };
        let queued = QueuedOp { label, work: Box::new(work), retries };
        if self.op_job.is_some() {
            self.op_queue.push_back(queued);
            self.message = Some(if self.lang == Lang::Ja {
                format!("キューに追加。{} 件待ち（:queue で一覧）", self.op_queue.len())
            } else {
                format!("queued. {} waiting (:queue to manage)", self.op_queue.len())
            });
            self.popup = Popup::None;
            return;
        }
        self.spawn_op(queued);
        self.popup = Popup::None;
    }

    /// Actually put a (possibly queued) op on its worker thread.
    pub(super) fn spawn_op(&mut self, mut op: QueuedOp) {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let worker_cancel = Arc::clone(&cancel);
        let worker_tx = tx.clone();
        let retries = op.retries;
        std::thread::spawn(move || {
            // Rate-limit the updates: a chunked copy calls back on every
            // megabyte, and forwarding all of that would flood the channel
            // and repaint far more often than a screen can show.
            let mut last = Instant::now() - Duration::from_secs(1);
            let mut on_progress = |p: &cian_core::progress::Progress| {
                if last.elapsed() >= Duration::from_millis(60) {
                    last = Instant::now();
                    let _ = worker_tx.send(OpMsg::Tick(p.clone()));
                }
            };
            let mut ctl = cian_core::progress::Ctl {
                cancel: &worker_cancel,
                on_progress: &mut on_progress,
            };
            let mut report = (op.work)(&mut ctl);
            // Auto-retry inside the worker: transfers re-run whole (uploads
            // overwrite, so a re-run converges), with a growing pause first.
            let mut attempt = 0u8;
            while attempt < retries
                && !report.errors.is_empty()
                && !worker_cancel.load(Ordering::Relaxed)
            {
                attempt += 1;
                std::thread::sleep(Duration::from_secs(2 * attempt as u64));
                if worker_cancel.load(Ordering::Relaxed) {
                    break;
                }
                report = (op.work)(&mut ctl);
            }
            let _ = tx.send(OpMsg::Done(report));
        });
        self.op_job = Some(OpJob {
            rx,
            cancel,
            label: op.label,
            latest: cian_core::progress::Progress::default(),
            started: Instant::now(),
            undo: None,
            last_progress: Instant::now(),
            cancel_requested: None,
        });
    }

    /// Start the next queued op, if the runner seat is free. Returns true if
    /// one was started.
    pub(crate) fn start_next_op(&mut self) -> bool {
        if self.op_job.is_some() {
            return false;
        }
        match self.op_queue.pop_front() {
            Some(op) => {
                self.spawn_op(op);
                true
            }
            None => {
                self.op_bar_hidden = false;
                false
            }
        }
    }

    /// `:nobom` — strip the UTF-8 byte-order mark from the marked files (or
    /// the cursor's), after a confirm. UTF-16 BOMs are left alone: without
    /// one, a UTF-16 file's byte order is guesswork.
    pub(crate) fn start_nobom(&mut self) {
        let targets: Vec<PathBuf> = self
            .active_pane()
            .map(|p| p.target_paths())
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.is_file())
            .collect();
        if targets.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        self.open_popup(Popup::ConfirmNoBom { targets });
    }

    pub(crate) fn confirm_nobom(&mut self) -> Result<()> {
        let Popup::ConfirmNoBom { targets } = std::mem::replace(&mut self.popup, Popup::None)
        else {
            return Ok(());
        };
        let (mut stripped, mut none, mut utf16, mut failed) = (0usize, 0usize, 0usize, 0usize);
        for t in &targets {
            match cian_core::ops::strip_utf8_bom(t) {
                Ok(Some(true)) => stripped += 1,
                Ok(Some(false)) => none += 1,
                Ok(None) => utf16 += 1,
                Err(_) => failed += 1,
            }
        }
        let mut parts = if self.lang == Lang::Ja {
            vec![format!("BOM除去 {} 件", stripped)]
        } else {
            vec![format!("stripped {} BOM(s)", stripped)]
        };
        if none > 0 {
            parts.push(if self.lang == Lang::Ja { format!("BOMなし {}", none) } else { format!("{} had none", none) });
        }
        if utf16 > 0 {
            parts.push(if self.lang == Lang::Ja {
                format!("UTF-16 のためスキップ {}", utf16)
            } else {
                format!("{} UTF-16 (kept — load-bearing)", utf16)
            });
        }
        if failed > 0 {
            parts.push(if self.lang == Lang::Ja { format!("失敗 {}", failed) } else { format!("{} failed", failed) });
        }
        self.message = Some(parts.join(" — "));
        self.reload_both();
        if let Some(p) = self.active_pane_mut() {
            p.clear_marks();
        }
        Ok(())
    }

    /// `:queue` — the running operation and the line behind it.
    pub(crate) fn start_op_queue(&mut self) {
        if self.op_job.is_none() && self.op_queue.is_empty() {
            self.message = Some(tr(
                self.lang,
                "no operations running or queued",
                "実行中・待機中の操作はありません",
            ).into());
            return;
        }
        // A panel open beside the listing steps aside rather than being
        // written over — `:queue` is reached from a listing while the panel is
        // still what is in `self.popup`. Fourth instance of this; the fix
        // belongs in a setter, not at each call site. See `stash_viewer`.
        self.open_popup(Popup::OpQueue { cursor: 0 });
    }

    /// `x` in the queue popup. Row 0 = the running op: first press asks it to
    /// stop; once the grace period passes with the worker still deaf, the
    /// same key abandons it. Other rows just leave the line.
    pub(crate) fn op_queue_kill(&mut self, row: usize) {
        if row == 0 {
            let stuck_for = self
                .op_job
                .as_ref()
                .and_then(|j| j.cancel_requested)
                .map(|t| t.elapsed().as_secs());
            if self.op_job.is_none() {
                // The row is drawn as "(nothing running)" and `x` on it did
                // nothing and said nothing — the same silent refusal the
                // switches had.
                self.message = Some(tr(
                    self.lang,
                    "nothing is running. x on a queued line removes it",
                    "実行中の操作はありません。待機行の x で取り消せます",
                ).into());
                return;
            }
            match stuck_for {
                None => self.cancel_op_job(),
                Some(s) if s >= OP_ABANDON_GRACE_SECS => self.abandon_op(),
                Some(_) => {
                    self.message = Some(tr(
                        self.lang,
                        "stop already requested. press x again shortly to abandon",
                        "停止を要求しました。少し待って、もう一度 x で強制終了します",
                    ).into());
                }
            }
            return;
        }
        let i = row - 1;
        if i < self.op_queue.len() {
            self.op_queue.remove(i);
            self.message = Some(tr(self.lang, "removed from the queue", "キューから外しました").into());
        }
    }

    /// Give up on a worker that is ignoring its cancel flag (wedged in a
    /// syscall): orphan the thread and let the queue move on. The thread may
    /// linger until the process exits — said out loud rather than hidden.
    pub(crate) fn abandon_op(&mut self) {
        if let Some(job) = self.op_job.take() {
            job.cancel.store(true, Ordering::Relaxed);
            drop(job);
            self.message = Some(tr(
                self.lang,
                "⚠ abandoned. the stuck worker may linger until cian exits; continuing with the queue",
                "⚠ 強制終了しました。応答しない処理はしばらく残る場合があります。キューは続けます",
            ).into());
        }
        self.start_next_op();
    }

    /// Drain worker updates. Returns true if the UI should repaint.
    /// Ring the terminal bell and post a desktop notification when a job that
    /// ran at least `notify_min_secs` finishes — the "I started a big copy and
    /// walked away" case. Silent for quick jobs and when `notify` is off.
    ///
    /// OSC 9 (`ESC ] 9 ; text BEL`) is the notification escape both Windows
    /// Terminal and iTerm2 understand; terminals that don't just ignore it. The
    /// sequences are out-of-band, so they don't disturb the drawn UI.
    pub(crate) fn notify_task_done(&self, elapsed: Duration, summary: &str) {
        if !self.notify_runtime.or(self.config.options.notify).unwrap_or(true) {
            return;
        }
        let min = self.config.options.notify_min_secs.unwrap_or(5);
        if elapsed.as_secs() < min {
            return;
        }
        use std::io::Write;
        // Drop control chars so the summary can't break out of the sequence.
        let clean: String = summary.chars().filter(|c| !c.is_control()).collect();
        let mut out = std::io::stdout();
        let _ = write!(out, "\x07\x1b]9;cian — {clean}\x07");
        let _ = out.flush();
    }

    pub(crate) fn poll_op_job(&mut self) -> bool {
        let Some(job) = &mut self.op_job else { return false };
        let mut changed = false;
        let mut finished = None;
        loop {
            match job.rx.try_recv() {
                Ok(OpMsg::Tick(p)) => {
                    // Bytes moving is the liveness signal; a tick with the
                    // same count keeps the stall clock running.
                    if p.bytes_done != job.latest.bytes_done || p.files_done != job.latest.files_done {
                        job.last_progress = Instant::now();
                    }
                    job.latest = p;
                    changed = true;
                }
                Ok(OpMsg::Done(r)) => {
                    finished = Some(r);
                    changed = true;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                // The worker vanished without reporting; do not wait forever.
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    finished = Some(OpReport::default());
                    changed = true;
                    break;
                }
            }
        }
        if let Some(report) = finished {
            let cancelled = self.op_job.as_ref().map(|j| j.cancel.load(Ordering::Relaxed));
            let label = self.op_job.as_ref().map(|j| j.label).unwrap_or("");
            let elapsed = self.op_job.as_ref().map(|j| j.started.elapsed()).unwrap_or_default();
            let undo = self.op_job.as_mut().and_then(|j| j.undo.take());
            self.op_job = None;
            // Record the undo only when the op finished cleanly (a partial move
            // with conflicts/errors would make undo ambiguous).
            if cancelled == Some(false) && report.errors.is_empty() {
                if let Some(a) = undo {
                    self.record_undo(a);
                }
            }
            self.reload_both();
            // An archive pane's listing is synthetic too: re-list it so a zip
            // op (add/delete/rename) shows its result.
            self.refresh_archive_panes();
            // A remote pane isn't touched by reload_both (its listing is
            // synthetic); re-fetch it if an upload just landed files on it.
            if let Some(side) = self.remote_refresh.take() {
                if let Some(cwd) = self.side_pane(side).remote_view().map(|(_, p)| p.to_string()) {
                    self.remote_pane_ls_spawn(side, cwd);
                }
            }
            if let Some(p) = self.active_pane_mut() {
                p.clear_marks();
            }
            self.flash(self.focused);
            // A refused copy/move is the one failure on Windows with a real
            // way out, and there are two of them in sequence.
            //
            // **First `robocopy /B`** — the administrator's backup privileges,
            // which is what an ACL that does not name you actually calls for
            // and what a cian already started as administrator can spend right
            // now. **Then, only if that was refused too**, a new elevated
            // process: the one thing it fixes is cian not being administrator
            // at all, which is precisely what robocopy will have just said.
            //
            // Offered in that order rather than side by side, because a dialog
            // raised by a failure has one job — say what happened, and offer
            // the thing most likely to help. A second answer on a letter is a
            // key only somebody who already knows will press.
            let refused = report.permission_denied && cfg!(windows);
            let backup_failed = label == "backup mode" && !report.errors.is_empty();
            let retry = (refused || backup_failed) && self.pending_elevation.is_some();
            if !retry {
                self.pending_elevation = None;
            }
            // A long job that finished while you were reading mail elsewhere is
            // exactly what the bell/desktop notification is for. Not for a
            // cancel, and not while we still need an elevation confirm.
            if cancelled == Some(false) && !retry {
                let n = report.ok;
                // `hashing` repurposes `errors` to carry the digests, so it is
                // never a failure count there.
                let summary = if label == "hashing" || report.errors.is_empty() {
                    format!("{label} finished — {n} item(s)")
                } else {
                    format!("{label} finished with {} problem(s)", report.errors.len())
                };
                self.notify_task_done(elapsed, &summary);
            }
            if cancelled == Some(true) {
                self.pending_elevation = None;
                self.message = Some(if self.lang == Lang::Ja {
                    format!("中止しました。止めるまでに {} 件が終わっています", report.ok)
                } else {
                    format!("cancelled. {} done before stopping", report.ok)
                });
            } else if retry {
                let (op, targets, dest, conflict) = self.pending_elevation.take().unwrap();
                // The second offer only exists because the first was tried.
                let how = if backup_failed { RetryHow::Elevate } else { RetryHow::Backup };
                let why = report.errors.first().cloned().unwrap_or_default();
                self.open_popup(crate::transfer_retry_popup(op, targets, dest, conflict, how, why));
            } else {
                self.show_op_report(&report);
                // A checksum is worth pasting into a verify field, so put the
                // digest(s) straight onto the clipboard when hashing finishes.
                if label == "hashing" {
                    let sums: Vec<String> = report
                        .errors
                        .iter()
                        .filter_map(|l| l.split_whitespace().nth(1).map(str::to_string))
                        .collect();
                    if !sums.is_empty() {
                        if let Some(cb) = self.clipboard.as_mut() {
                            let _ = cb.set_text(sums.join("\n"));
                        }
                        if let Popup::Notice { lines } = &mut self.popup {
                            lines.push(String::new());
                            lines.push("→ copied to the clipboard".to_string());
                        }
                    }
                }
            }
            // The runner seat is free: pull the next queued op in.
            self.start_next_op();
        }
        changed
    }

    /// Reload any pane whose directory changed underneath it.
    ///
    /// cian only ever reloaded after its own actions, so a file created by
    /// something else — a build, a download, a colleague's sync — simply never
    /// appeared. Returns true if anything was refreshed.
    pub(crate) fn poll_external_changes(&mut self) -> bool {
        if self.last_watch.elapsed() < WATCH_INTERVAL {
            return false;
        }
        self.last_watch = Instant::now();
        // Not while an operation runs: it will reload at the end anyway, and
        // re-reading a directory being written to would just fight it.
        if self.op_job.is_some() {
            return false;
        }
        let mut changed = false;
        for tabs in [&mut self.left, &mut self.right] {
            let pane = tabs.active_mut();
            if pane.is_stale() {
                let _ = pane.reload();
                changed = true;
            }
        }
        changed
    }

    pub(crate) fn cancel_op_job(&mut self) {
        if let Some(job) = &mut self.op_job {
            job.cancel.store(true, Ordering::Relaxed);
            if job.cancel_requested.is_none() {
                job.cancel_requested = Some(Instant::now());
            }
            self.message = Some(tr(self.lang, "stopping…", "停止中…").into());
        }
    }

    /// True when the running op has made no byte progress for a while — the
    /// "is it stuck?" light. Slow-but-moving transfers never trip it.
    pub(crate) fn op_stalled(&self) -> bool {
        self.op_job
            .as_ref()
            .map(|j| j.last_progress.elapsed().as_secs() >= OP_STALL_SECS)
            .unwrap_or(false)
    }

    /// Remember a reversible operation for `u`. The stack is capped so a long
    /// session cannot grow it without bound.
    pub(crate) fn record_undo(&mut self, action: UndoAction) {
        const UNDO_CAP: usize = 64;
        // Doing something new is where a redo chain ends.
        self.redo_stack.clear();
        self.undo_stack.push(action);
        if self.undo_stack.len() > UNDO_CAP {
            self.undo_stack.remove(0);
        }
    }

    /// `u` — reverse the last thing done: a rename, a create, a move, or a
    /// step into another directory.
    pub(crate) fn undo_last(&mut self) {
        let Some(action) = self.undo_stack.pop() else {
            self.message = Some(tr(self.lang, "nothing to undo", "取り消せる操作はありません").into());
            return;
        };
        // What `Ctrl+Y` would put back. A file that was *created* is the one
        // thing that cannot be: undoing it removed it, and nothing here
        // remembers what was inside. A copy is not in that position — its
        // sources are untouched — so it goes on like the rest.
        if !matches!(action, UndoAction::Created { .. }) {
            self.redo_stack.push(action.clone());
        }
        let msg = match action {
            UndoAction::Rename { from, to } => {
                if !to.exists() {
                    format!("cannot undo rename: {} is gone", to.display())
                } else if from.exists() {
                    format!("cannot undo rename: {} already exists", from.display())
                } else {
                    match std::fs::rename(&to, &from) {
                        Ok(()) => format!("undo: renamed back to {}", from.display()),
                        Err(e) => format!("undo failed: {}", e),
                    }
                }
            }
            UndoAction::Created { path } => {
                let r = if path.is_dir() {
                    std::fs::remove_dir(&path) // only if empty — a filled dir stays
                } else {
                    std::fs::remove_file(&path)
                };
                match r {
                    Ok(()) => format!("undo: removed {}", path.display()),
                    Err(e) => format!("undo failed: {}", e),
                }
            }
            UndoAction::Moved { pairs } => {
                let (mut ok, mut fail) = (0usize, 0usize);
                for (now, back) in pairs {
                    if !now.exists() || back.exists() {
                        fail += 1;
                        continue;
                    }
                    if let Some(parent) = back.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match std::fs::rename(&now, &back) {
                        Ok(()) => ok += 1,
                        Err(_) => fail += 1,
                    }
                }
                if fail == 0 {
                    format!("undo: moved {} back", ok)
                } else {
                    format!("undo: moved {} back, {} could not be undone", ok, fail)
                }
            }
            UndoAction::Copied { srcs, dest, paths } => {
                // Only what is still there: the list was drawn up before the
                // copy ran, so a file it never managed to write is on it.
                let here: Vec<_> = paths.into_iter().filter(|p| p.exists()).collect();
                let r = cian_core::ops::delete_many(&here, cian_core::ops::DeleteMode::Trash);
                if r.errors.is_empty() {
                    format!("undo: {} copied to the trash", r.ok)
                } else {
                    // Put back what could not be taken. The step was popped
                    // before it ran, so stopping here would spend the only
                    // chance to undo this copy on an attempt that did nothing
                    // — and the usual cause (a permission the OS is
                    // withholding) is one the person can fix and try again.
                    let left: Vec<_> = here.into_iter().filter(|p| p.exists()).collect();
                    let n = left.len();
                    if n > 0 {
                        // Off the redo stack too: half of it is still on disk,
                        // so "do it again" is no longer a thing with one
                        // meaning.
                        self.redo_stack.pop();
                        self.undo_stack.push(UndoAction::Copied { srcs, dest, paths: left });
                    }
                    format!("undo: {} to the trash, {n} left — {}", r.ok, r.errors[0])
                }
            }
        };
        self.reload_both();
        self.message = Some(msg);
    }

    /// `Ctrl+Y` / `:redo` — do again what `u` just undid.
    pub(crate) fn redo_last(&mut self) {
        let Some(action) = self.redo_stack.pop() else {
            self.message = Some(tr(self.lang, "nothing to redo", "やり直す操作はありません").into());
            return;
        };
        // Back onto the undo stack, so the two keys walk the same chain in
        // either direction. Not through `record_undo`, which would empty the
        // redo stack it was just taken from.
        self.undo_stack.push(action.clone());
        let msg = match action {
            UndoAction::Rename { from, to } => match std::fs::rename(&from, &to) {
                Ok(()) => format!("redo: renamed to {}", to.display()),
                Err(e) => format!("redo failed: {e}"),
            },
            UndoAction::Moved { pairs } => {
                let (mut ok, mut fail) = (0usize, 0usize);
                for (now, back) in pairs {
                    // `pairs` reads "it is at `now`, it was at `back`", so a
                    // redo is the move from `back` to `now` again.
                    if let Some(parent) = now.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match std::fs::rename(&back, &now) {
                        Ok(()) => ok += 1,
                        Err(_) => fail += 1,
                    }
                }
                if fail == 0 {
                    format!("redo: moved {ok} again")
                } else {
                    format!("redo: moved {ok} again, {fail} could not be redone")
                }
            }
            UndoAction::Copied { srcs, dest, .. } => {
                // The sources never moved, so doing it again is doing it. Skip
                // is the conflict rule on purpose: undo took only what this
                // copy created, so anything wearing one of those names now is
                // somebody else's and is not this key's to write over.
                // Worked out **before** the copy, exactly as the first one did.
                // Afterwards every destination exists and `copy_creates` — which
                // answers "what is not there yet" — would come back empty, and
                // the `u` that follows would have nothing to take back.
                let made = cian_core::ops::copy_creates(&srcs, &dest);
                let (mut ok, mut fail) = (0usize, 0usize);
                for src in &srcs {
                    match cian_core::ops::copy_one(src, &dest, cian_core::ops::Conflict::Skip) {
                        Ok(_) => ok += 1,
                        Err(_) => fail += 1,
                    }
                }
                if let Some(UndoAction::Copied { paths, .. }) = self.undo_stack.last_mut() {
                    *paths = made;
                }
                if fail == 0 {
                    format!("redo: copied {ok} again")
                } else {
                    format!("redo: copied {ok} again, {fail} could not be redone")
                }
            }
            // Never pushed to the redo stack — see `undo_last`.
            UndoAction::Created { .. } => String::new(),
        };
        self.reload_both();
        self.message = Some(msg);
    }

    pub(crate) fn finish_transfer(&mut self, conflict: Conflict) -> Result<()> {
        let popup = std::mem::replace(&mut self.popup, Popup::None);
        let Popup::ConfirmTransfer { op, targets, dest, .. } = popup else { return Ok(()) };
        self.remember_dest(&dest);
        let label = match op {
            PendingOp::Copy => "copying",
            PendingOp::Move => "moving",
        };
        // Remembered so a permission failure can offer an elevated retry; the
        // op-completion handler clears this unless it actually hit that wall.
        self.pending_elevation = Some((op, targets.clone(), dest.clone(), conflict));
        // Both can be undone, and both are worked out before the transfer
        // runs — afterwards the destination looks the same either way. A move
        // ends each target at dest/<name> and undo moves it back; a copy is
        // additive, so undo removes what it added and `copy_creates` decides
        // what that is (and leaves out anything that was already there).
        let undo = match op {
            PendingOp::Move => Some(UndoAction::Moved {
                pairs: targets
                    .iter()
                    .filter_map(|t| t.file_name().map(|n| (dest.join(n), t.clone())))
                    .collect(),
            }),
            // Nothing here is this copy's to take back.
            PendingOp::Copy => match cian_core::ops::copy_creates(&targets, &dest) {
                made if made.is_empty() => None,
                // The sources and the destination ride along so `Ctrl+Y` can
                // run the same copy again; `paths` stays the list of what to
                // take back.
                made => Some(UndoAction::Copied {
                    srcs: targets.clone(),
                    dest: dest.clone(),
                    paths: made,
                }),
            },
        };
        self.start_op(label, move |ctl| match op {
            PendingOp::Copy => cian_core::progress::copy_many(&targets, &dest, conflict, ctl),
            PendingOp::Move => cian_core::progress::move_many(&targets, &dest, conflict, ctl),
        });
        if let Some(job) = self.op_job.as_mut() {
            job.undo = undo;
        }
        Ok(())
    }

    /// Redo the remembered copy/move using the administrator privileges this
    /// process **already holds**, reading and writing past the ACL without
    /// changing it. See [`cian_core::backup`].
    ///
    /// The other half of [`Self::run_elevated_transfer`], and the half that
    /// was missing: starting a second elevated process does nothing for
    /// somebody who started cian as administrator in the first place — same
    /// token, same ACL, same refusal. This is the answer to that, and it is
    /// what Explorer is doing when it asks every time and leaves the folder's
    /// permissions untouched.
    ///
    /// Runs on a worker like any other transfer, but robocopy reports only at
    /// the end, so the bar has no interior — the same bargain the elevated
    /// retry makes.
    pub(crate) fn run_backup_transfer(&mut self) {
        let popup = std::mem::replace(&mut self.popup, Popup::None);
        let Popup::ConfirmRetry { op, targets, dest, conflict, .. } = popup else { return };
        let move_after = op == PendingOp::Move;
        let items = cian_core::backup::items_for(&targets, &dest);
        // **Armed again for the offer after this one.** The op-done handler
        // takes this when it raises a retry, so by the time we get here it is
        // empty — and without putting it back, a robocopy that is refused too
        // has nothing to build the elevation offer out of. That second dialog
        // was unreachable, which is the quietest kind of wrong: code nobody
        // has seen on screen is code nobody can see is broken.
        self.pending_elevation = Some((op, targets, dest, conflict));
        self.message = Some(tr(
            self.lang,
            "retrying with the administrator's backup privileges…",
            "管理者の権限で読み書きしてやり直しています…",
        ).into());
        self.start_op("backup mode", move |_ctl| {
            cian_core::backup::backup_copy(&items, move_after, conflict)
        });
    }

    /// Redo the remembered copy/move with administrator rights (Windows UAC).
    /// The elevated process runs the transfer itself, so there is no in-app
    /// progress — cian just waits on the worker and reports the outcome.
    pub(crate) fn run_elevated_transfer(&mut self) {
        let popup = std::mem::replace(&mut self.popup, Popup::None);
        let Popup::ConfirmRetry { op, targets, dest, .. } = popup else { return };
        let move_after = op == PendingOp::Move;
        let n = targets.len();
        // The last offer there is. Left armed, a refused elevation would raise
        // the same dialog again, for ever.
        self.pending_elevation = None;
        let items: Vec<cian_core::elevate::CopyItem> = targets
            .into_iter()
            .map(|src| cian_core::elevate::CopyItem { src, dest_dir: dest.clone() })
            .collect();
        self.message = Some(tr(self.lang, "waiting for the administrator prompt…", "管理者の確認を待っています…").into());
        self.start_op("elevating", move |_ctl| {
            let mut report = OpReport::default();
            match cian_core::elevate::elevated_copy(&items, move_after) {
                Ok(()) => {
                    report.ok = n;
                    report.note = Some("as administrator".into());
                }
                Err(e) => report.note_error(e.to_string()),
            }
            report
        });
    }

    pub(crate) fn finish_delete(&mut self, mode: DeleteMode) -> Result<()> {
        let popup = std::mem::replace(&mut self.popup, Popup::None);
        let Popup::ConfirmDelete { targets } = popup else { return Ok(()) };
        if cian_core::log::enabled() {
            cian_core::log::log(&format!("delete {:?}: {} target(s)", mode, targets.len()));
        }
        self.start_op("deleting", move |ctl| {
            cian_core::progress::delete_many(&targets, mode, ctl)
        });
        Ok(())
    }

    pub(crate) fn show_op_report(&mut self, report: &OpReport) {
        if !report.errors.is_empty() {
            let mut lines = vec![format!(
                "{} ok · {} skipped · {} errors", report.ok, report.skipped, report.errors.len()
            )];
            // Turn the raw "Access is denied (os error 5)" into something that
            // says what to do about it.
            if report.permission_denied {
                lines.push(String::new());
                lines.push("Permission denied — this location's ACL does not grant you access.".into());
                if cfg!(windows) {
                    // **Not "run as administrator".** That was the advice for
                    // years and it is empty for the case that actually turns
                    // up: somebody already running as administrator, on a
                    // share whose ACL simply does not name them. What being an
                    // administrator gets you here is the backup privilege, and
                    // `b` on the retry is how to spend it.
                    lines.push("Retry with `b` (backup mode) to read and write past it".into());
                    lines.push("as administrator, without changing any permissions.".into());
                } else {
                    lines.push("Copy to a folder you can write to, or fix its permissions.".into());
                }
                lines.push(String::new());
            }
            lines.extend(report.errors.iter().take(8).cloned());
            if report.errors.len() > 8 {
                lines.push(format!("... and {} more", report.errors.len() - 8));
            }
            self.open_popup(Popup::Notice { lines });
        } else {
            let mut msg = format!("done — {} ok · {} skipped", report.ok, report.skipped);
            if let Some(note) = &report.note {
                msg.push_str(&format!(" ({})", note));
            }
            self.message = Some(msg);
        }
    }
}
