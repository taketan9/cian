//! コピーなどの処理の実行・待ち行列・取り消し・やり直しを扱う。

use super::*;

impl App {
    /// ファイル操作を別スレッドで始める。ほかの操作が実行中の場合は待ち行列に入れ、終わった後に自動で始める。
    /// 待ち行列は `:queue` で確認し、取り消せる。
    pub(crate) fn start_op<F>(&mut self, label: &'static str, work: F)
    where
        F: FnMut(&mut cian_core::progress::Ctl) -> OpReport + Send + 'static,
    {
        // 自動の再試行は、サーバーとの送受信だけで行う。通信の一時的な失敗は再試行で成功する場合がある。
        // 権限の不足やファイルが無いなどの手元の失敗は、再試行しても結果が変わらない。
        let retries = if matches!(label, "uploading" | "downloading") { 2 } else { 0 };
        let queued = QueuedOp { label, work: Box::new(work), retries };
        if self.op_job.is_some() {
            self.op_queue.push_back(queued);
            self.message = Some(if self.lang == Lang::Ja {
                format!("キューに追加しました。{} 件待ちです（:queue で一覧）", self.op_queue.len())
            } else {
                format!("queued. {} waiting (:queue to manage)", self.op_queue.len())
            });
            self.popup = Popup::None;
            return;
        }
        self.spawn_op(queued);
        self.popup = Popup::None;
    }

    /// 操作を別スレッドで実行する。待ち行列から取り出した操作にも使う。
    pub(super) fn spawn_op(&mut self, mut op: QueuedOp) {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let worker_cancel = Arc::clone(&cancel);
        let worker_tx = tx.clone();
        let retries = op.retries;
        std::thread::spawn(move || {
            // 進み具合の通知は 60 ミリ秒に1回までにする。コピーは細かい単位で進み具合を通知するため、
            // 全部を送ると、画面に出せる回数を超えて描き直しが増える。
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
            // 失敗した場合は、待ち時間を2秒ずつ延ばしながら全体をやり直す。
            // 送受信は既存のファイルに上書きするため、やり直しても結果は同じになる。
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

    /// 実行中の操作が無ければ、待ち行列の次の操作を始める。始めた場合に true を返す。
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

    /// `:nobom` の処理。マークしたファイル（無ければカーソルのファイル）の UTF-8 の BOM を、確認の後に取り除く。
    /// UTF-16 の BOM は残す。取り除くと、バイトの並び順を判別できなくなる。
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

    /// `:queue` の処理。実行中の操作と、待っている操作の一覧を開く。
    pub(crate) fn start_op_queue(&mut self) {
        if self.op_job.is_none() && self.op_queue.is_empty() {
            self.message = Some(tr(
                self.lang,
                "no operations running or queued",
                "実行中・待機中の操作はありません",
            ).into());
            return;
        }
        // 代入ではなく `open_popup` で開く。一覧の横で開いているパネルを上書きせず、閉じた後に戻すためである。
        self.open_popup(Popup::OpQueue { cursor: 0 });
    }

    /// `:queue` の一覧での `x` の処理。0 行目は実行中の操作で、1回目は停止を頼む。
    /// 猶予の時間が過ぎても止まらない場合は、もう一度の `x` で切り離す。ほかの行は待ち行列から外す。
    pub(crate) fn op_queue_kill(&mut self, row: usize) {
        if row == 0 {
            let stuck_for = self
                .op_job
                .as_ref()
                .and_then(|j| j.cancel_requested)
                .map(|t| t.elapsed().as_secs());
            if self.op_job.is_none() {
                // 実行中の操作が無い行で `x` を押した場合も、理由を表示する。表示しないと、キーが反応しないように見える。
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

    /// 停止の要求に応答しない操作を切り離し、待ち行列の次へ進む。
    /// 切り離したスレッドは cian の終了まで残る場合があるため、メッセージで利用者に伝える。
    pub(crate) fn abandon_op(&mut self) {
        if let Some(job) = self.op_job.take() {
            job.cancel.store(true, Ordering::Relaxed);
            drop(job);
            self.message = Some(tr(
                self.lang,
                "⚠ abandoned. the stuck worker may linger until cian exits; continuing with the queue",
                "⚠ 強制終了しました。応答しない処理はしばらく残る場合があります。キューの次の操作へ進みます",
            ).into());
        }
        self.start_next_op();
    }

    /// `notify_min_secs` 秒以上かかった操作が終わったら、ベルとデスクトップの通知を出す。
    /// 通知には OSC 9 を使う。未対応の端末は無視し、画面の表示は崩れない。`notify` が false なら何も出さない。
    pub(crate) fn notify_task_done(&self, elapsed: Duration, summary: &str) {
        if !self.notify_runtime.or(self.config.options.notify).unwrap_or(true) {
            return;
        }
        let min = self.config.options.notify_min_secs.unwrap_or(5);
        if elapsed.as_secs() < min {
            return;
        }
        use std::io::Write;
        // 制御文字を取り除く。残すと、要約の途中で通知の制御文字列が終わってしまう。
        let clean: String = summary.chars().filter(|c| !c.is_control()).collect();
        let mut out = std::io::stdout();
        let _ = write!(out, "\x07\x1b]9;cian — {clean}\x07");
        let _ = out.flush();
    }

    /// 実行中の操作の進み具合と結果を受け取る。描き直しが要る場合に true を返す。
    pub(crate) fn poll_op_job(&mut self) -> bool {
        let Some(job) = &mut self.op_job else { return false };
        let mut changed = false;
        let mut finished = None;
        loop {
            match job.rx.try_recv() {
                Ok(OpMsg::Tick(p)) => {
                    // 処理した量が増えた場合だけ、進んだ時刻を更新する。同じ量の通知では、停滞の計測を続ける。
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
                // 結果を送らずにスレッドが終了した場合は、空の結果で終える。終えないと、操作がいつまでも実行中になる。
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    finished = Some(OpReport::default());
                    changed = true;
                    break;
                }
            }
        }
        if let Some(report) = finished {
            self.finish_op_job(report);
        }
        changed
    }

    /// 終わったファイル操作の後始末をする。取り消しの記録・一覧の読み直し・結果の表示を行い、次の操作を始める。
    fn finish_op_job(&mut self, report: OpReport) {
        let cancelled = self.op_job.as_ref().map(|j| j.cancel.load(Ordering::Relaxed));
        let label = self.op_job.as_ref().map(|j| j.label).unwrap_or("");
        let elapsed = self.op_job.as_ref().map(|j| j.started.elapsed()).unwrap_or_default();
        let undo = self.op_job.as_mut().and_then(|j| j.undo.take());
        self.op_job = None;
        // 取り消しは、中止もエラーも無く終わった場合だけ記録する。一部だけ終わった移動は取り消し方が決まらないためである。
        if cancelled == Some(false) && report.errors.is_empty() {
            if let Some(a) = undo {
                self.record_undo(a);
            }
        }
        self.reload_both();
        // 書庫のペインの一覧は作った一覧のため、`reload_both` とは別に作り直す。
        self.refresh_archive_panes();
        // リモートのペインへアップロードした場合は、一覧を取り直す。
        if let Some(side) = self.remote_refresh.take() {
            if let Some(cwd) = self.side_pane(side).remote_view().map(|(_, p)| p.to_string()) {
                self.remote_pane_ls_spawn(side, cwd);
            }
        }
        if let Some(p) = self.active_pane_mut() {
            p.clear_marks();
        }
        self.flash(self.focused);
        // Windows で拒否された操作は、まず `robocopy /B` を、`robocopy /B` も拒否されたら管理者での再起動を勧める。
        let refused = report.permission_denied && cfg!(windows);
        let backup_failed = label == "backup mode" && !report.errors.is_empty();
        let retry = (refused || backup_failed) && self.pending_elevation.is_some();
        if !retry {
            self.pending_elevation = None;
        }
        // 長い操作が終わったら、ベルとデスクトップの通知を出す。中止と、管理者の確認を待つ間は通知しない。
        if cancelled == Some(false) && !retry {
            let n = report.ok;
            // `hashing` は `errors` にハッシュ値を入れるため、失敗の数として数えない。
            let summary = if label == "hashing" || report.errors.is_empty() {
                trf!(self.lang, "{} finished. {n} item(s)", "{}: 完了しました（{n} 件）", crate::theme::tr_op_label(self.lang, label))
            } else {
                trf!(
                    self.lang,
                    "{} finished with {} problem(s)",
                    "{}: 終わりました（問題 {} 件）",
                    crate::theme::tr_op_label(self.lang, label),
                    report.errors.len()
                )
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
            // 管理者での再起動は、`robocopy /B` を試した後にだけ勧める。
            let how = if backup_failed { RetryHow::Elevate } else { RetryHow::Backup };
            let why = report.errors.first().cloned().unwrap_or_default();
            self.open_popup(crate::transfer_retry_popup(op, targets, dest, conflict, how, why));
        } else {
            self.show_op_report(&report);
            if label == "hashing" {
                self.copy_hash_digests(&report);
            }
        }
        // 実行枠が空いたので、待っている次の操作を始める。
        self.start_next_op();
    }

    /// ハッシュの計算が終わったら、ハッシュ値をクリップボードへコピーする。照合の欄へ貼り付けられるようにする。
    fn copy_hash_digests(&mut self, report: &OpReport) {
        let sums: Vec<String> = report
            .errors
            .iter()
            .filter_map(|l| l.split_whitespace().nth(1).map(str::to_string))
            .collect();
        if sums.is_empty() {
            return;
        }
        if let Some(cb) = self.clipboard.as_mut() {
            let _ = cb.set_text(sums.join("\n"));
        }
        if let Popup::Notice { lines } = &mut self.popup {
            lines.push(String::new());
            lines.push(tr(self.lang, "→ copied to the clipboard", "→ クリップボードにコピーしました").to_string());
        }
    }

    /// フォルダの中身が変わったペインを読み直す。読み直した場合に true を返す。
    /// cian 以外のプログラムが作ったファイル（ビルドやダウンロードなど）も、一覧に出すためである。
    pub(crate) fn poll_external_changes(&mut self) -> bool {
        if self.last_watch.elapsed() < WATCH_INTERVAL {
            return false;
        }
        self.last_watch = Instant::now();
        // ファイル操作の実行中は読み直さない。操作の終わりに読み直すため、書き込み中に読むのは無駄になる。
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

    /// 実行中の操作が、一定の時間まったく進んでいなければ true を返す。遅くても進んでいる場合は false を返す。
    pub(crate) fn op_stalled(&self) -> bool {
        self.op_job
            .as_ref()
            .map(|j| j.last_progress.elapsed().as_secs() >= OP_STALL_SECS)
            .unwrap_or(false)
    }

    /// 取り消せる操作を、`u` のために記録する。長く使ってもメモリが増え続けないよう、64件を上限とする。
    pub(crate) fn record_undo(&mut self, action: UndoAction) {
        const UNDO_CAP: usize = 64;
        // 新しい操作をした後は、取り消した操作のやり直しをできなくする。
        self.redo_stack.clear();
        self.undo_stack.push(action);
        if self.undo_stack.len() > UNDO_CAP {
            self.undo_stack.remove(0);
        }
    }

    /// `u` の処理。直前の操作（名前の変更・作成・移動・コピー）を取り消す。
    pub(crate) fn undo_last(&mut self) {
        let Some(action) = self.undo_stack.pop() else {
            self.message = Some(tr(self.lang, "nothing to undo", "取り消せる操作はありません").into());
            return;
        };
        // やり直しのために記録する。作成の取り消しは、同じ中身で作り直せないため記録しない。
        // コピーは元のファイルが残っていて、もう一度コピーできるため記録する。
        if !matches!(action, UndoAction::Created { .. }) {
            self.redo_stack.push(action.clone());
        }
        let msg = match action {
            UndoAction::Rename { from, to } => {
                if !to.exists() {
                    trf!(self.lang, "cannot undo rename: {} is gone", "名前を戻せません: {} がありません", to.display())
                } else if from.exists() {
                    trf!(self.lang, "cannot undo rename: {} already exists", "名前を戻せません: {} は既にあります", from.display())
                } else {
                    match std::fs::rename(&to, &from) {
                        Ok(()) => trf!(self.lang, "undo: renamed back to {}", "取り消し: 名前を {} に戻しました", from.display()),
                        Err(e) => trf!(self.lang, "undo failed: {}", "取り消しに失敗しました: {}", e),
                    }
                }
            }
            UndoAction::Created { path } => {
                use cian_core::ops::NotUndone;
                match cian_core::ops::undo_create(&path) {
                    Ok(()) => trf!(self.lang, "undo: {} moved to the trash", "取り消し: {} をゴミ箱へ移しました", path.display()),
                    Err(NotUndone::Refused(e)) => trf!(self.lang, "undo failed: {e}", "取り消しに失敗しました: {e}"),
                    Err(NotUndone::Trash(e)) => {
                        // ファイルは残っているため、もう一度取り消せるように記録へ戻す。
                        self.undo_stack.push(UndoAction::Created { path });
                        trf!(self.lang, "undo failed: {e:#}", "取り消しに失敗しました: {e:#}")
                    }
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
                    trf!(self.lang, "undo: moved {} back", "取り消し: {} 件を元の場所へ戻しました", ok)
                } else {
                    trf!(self.lang, "undo: moved {} back, {} could not be undone", "取り消し: {} 件を元の場所へ戻しました。{} 件は戻せません", ok, fail)
                }
            }
            UndoAction::Copied { srcs, dest, paths } => {
                // 今あるファイルだけを対象にする。一覧はコピーの前に作るため、書き込めなかったファイルも含む。
                let here: Vec<_> = paths.into_iter().filter(|p| p.exists()).collect();
                let r = cian_core::ops::delete_many(&here, cian_core::ops::DeleteMode::Trash);
                if r.errors.is_empty() {
                    trf!(self.lang, "undo: {} copied to the trash", "取り消し: コピーした {} 件をゴミ箱へ移しました", r.ok)
                } else {
                    // ゴミ箱へ移せなかったファイルを、取り消しの記録へ戻す。
                    // 戻さないと、利用者が権限を直した後に、もう一度取り消すことができない。
                    let left: Vec<_> = here.into_iter().filter(|p| p.exists()).collect();
                    let n = left.len();
                    if n > 0 {
                        // 一部のコピーが残っていて、やり直しの対象が決まらないため、やり直しの記録からも外す。
                        self.redo_stack.pop();
                        self.undo_stack.push(UndoAction::Copied { srcs, dest, paths: left });
                    }
                    trf!(self.lang, "undo: {} to the trash, {n} left. {}", "取り消し: {} 件をゴミ箱へ移しました。{n} 件は移せません: {}", r.ok, r.errors[0])
                }
            }
        };
        self.reload_both();
        self.message = Some(msg);
    }

    /// `Ctrl+Y` と `:redo` の処理。`u` で取り消した操作を、もう一度行う。
    pub(crate) fn redo_last(&mut self) {
        let Some(action) = self.redo_stack.pop() else {
            self.message = Some(tr(self.lang, "nothing to redo", "やり直す操作はありません").into());
            return;
        };
        // 取り消しの記録へ戻し、`u` と `Ctrl+Y` で同じ操作を行き来できるようにする。
        // `record_undo` を使うと、残りのやり直しの記録が消えるため、直接追加する。
        self.undo_stack.push(action.clone());
        let msg = match action {
            UndoAction::Rename { from, to } => match std::fs::rename(&from, &to) {
                Ok(()) => trf!(self.lang, "redo: renamed to {}", "やり直し: 名前を {} に変えました", to.display()),
                Err(e) => trf!(self.lang, "redo failed: {e}", "やり直しに失敗しました: {e}"),
            },
            UndoAction::Moved { pairs } => {
                let (mut ok, mut fail) = (0usize, 0usize);
                for (now, back) in pairs {
                    // `pairs` は（移動先, 元の場所）の組である。やり直しでは、元の場所から移動先へもう一度移す。
                    if let Some(parent) = now.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    match std::fs::rename(&back, &now) {
                        Ok(()) => ok += 1,
                        Err(_) => fail += 1,
                    }
                }
                if fail == 0 {
                    trf!(self.lang, "redo: moved {ok} again", "やり直し: {ok} 件を移動しました")
                } else {
                    trf!(self.lang, "redo: moved {ok} again, {fail} could not be redone", "やり直し: {ok} 件を移動しました。{fail} 件は移動できません")
                }
            }
            UndoAction::Copied { srcs, dest, .. } => {
                // 同じ名前のファイルがある場合は、ほかの操作で作られたものとみなし、上書きせずに飛ばす（`Skip`）。
                // 作るファイルの一覧はコピーの前に調べる。コピーの後では全部が存在し、次の `u` で取り消す対象が空になる。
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
                    trf!(self.lang, "redo: copied {ok} again", "やり直し: {ok} 件をコピーしました")
                } else {
                    trf!(self.lang, "redo: copied {ok} again, {fail} could not be redone", "やり直し: {ok} 件をコピーしました。{fail} 件はコピーできません")
                }
            }
            // 作成はやり直しの記録に入らないため、実行されない（`undo_last` を参照）。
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
        // 権限の不足で失敗した場合に、管理者の権限でのやり直しを勧めるために保存する。
        // 権限の不足でなければ、操作の終了の処理が消す。
        self.pending_elevation = Some((op, targets.clone(), dest.clone(), conflict));
        // 取り消しの内容は、転送の前に決める。転送の後では、コピーで増えたファイルと元からあるファイルを区別できない。
        // 移動の取り消しは元の場所へ戻し、コピーの取り消しは `copy_creates` が返す増えた分だけを取り除く。
        let undo = match op {
            PendingOp::Move => Some(UndoAction::Moved {
                pairs: targets
                    .iter()
                    .filter_map(|t| t.file_name().map(|n| (dest.join(n), t.clone())))
                    .collect(),
            }),
            // コピーで増えるファイルが無い場合は、取り消しを記録しない。
            PendingOp::Copy => match cian_core::ops::copy_creates(&targets, &dest) {
                made if made.is_empty() => None,
                // 元のパスとコピー先は、`Ctrl+Y` で同じコピーをやり直すために持つ。`paths` は取り消しの対象である。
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

    /// 失敗したコピーか移動を、cian がすでに持つ管理者の権限でやり直す。アクセス権は変えない（[`cian_core::backup`]）。
    /// 管理者で起動した cian には、管理者での再起動は効果が無い。進み具合は robocopy が終わるまで出ない。
    pub(crate) fn run_backup_transfer(&mut self) {
        let popup = std::mem::replace(&mut self.popup, Popup::None);
        let Popup::ConfirmRetry { op, targets, dest, conflict, .. } = popup else { return };
        let move_after = op == PendingOp::Move;
        let items = cian_core::backup::items_for(&targets, &dest);
        // `robocopy /B` も拒否された場合に管理者での再起動を勧められるよう、もう一度保存する。
        // 終了の処理が保存した内容を取り出しているため、保存し直さないと次のダイアログが出ない。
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

    /// 失敗したコピーか移動を、Windows の UAC で管理者に昇格した別のプロセスでやり直す。
    /// 転送は別のプロセスが行うため、進み具合は表示せず、終わりを待って結果だけを出す。
    pub(crate) fn run_elevated_transfer(&mut self) {
        let popup = std::mem::replace(&mut self.popup, Popup::None);
        let Popup::ConfirmRetry { op, targets, dest, .. } = popup else { return };
        let move_after = op == PendingOp::Move;
        let n = targets.len();
        // 管理者での再起動は最後の手段のため、保存した内容を消す。残すと、拒否されるたびに同じダイアログが出る。
        self.pending_elevation = None;
        let items: Vec<cian_core::elevate::CopyItem> = targets
            .into_iter()
            .map(|src| cian_core::elevate::CopyItem { src, dest_dir: dest.clone() })
            .collect();
        self.message = Some(tr(self.lang, "waiting for the administrator prompt…", "管理者の確認を待っています…").into());
        let lang = self.lang;
        self.start_op("elevating", move |_ctl| {
            let mut report = OpReport::default();
            match cian_core::elevate::elevated_copy(&items, move_after) {
                Ok(()) => {
                    report.ok = n;
                    report.note = Some(tr(lang, "as administrator", "管理者の権限で実行").into());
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
            let mut lines = vec![trf!(
                self.lang,
                "{} ok · {} skipped · {} errors",
                "成功 {} 件 · スキップ {} 件 · エラー {} 件",
                report.ok,
                report.skipped,
                report.errors.len()
            )];
            // OS のエラーの文だけでは対処が分からないため、利用者が次に行う操作を書き足す。
            if report.permission_denied {
                lines.push(String::new());
                lines.push(tr(self.lang, "permission denied. this location's ACL does not grant you access", "権限がありません。この場所のアクセス権に、利用者が含まれていません").into());
                if cfg!(windows) {
                    // 「管理者として実行」は勧めない。管理者で起動していても、共有フォルダのアクセス権に名前が無ければ拒否される。
                    // 管理者が持つバックアップの権限なら読み書きできるため、やり直しの `b` を案内する。
                    lines.push(tr(self.lang, "retry with `b` (backup mode) to read and write past it", "`b` を押下すると、管理者の権限で読み書きしてやり直します").into());
                    lines.push(tr(self.lang, "as administrator, without changing any permissions", "アクセス権は変えません").into());
                } else {
                    lines.push(tr(self.lang, "copy to a folder you can write to, or fix its permissions", "書き込めるディレクトリへコピーするか、アクセス権を直してください").into());
                }
                lines.push(String::new());
            }
            lines.extend(report.errors.iter().take(8).cloned());
            if report.errors.len() > 8 {
                lines.push(crate::theme::tr_count(self.lang, report.errors.len() - 8));
            }
            self.open_popup(Popup::Notice { lines });
        } else {
            let mut msg = trf!(self.lang, "done. {} ok · {} skipped", "完了しました。成功 {} 件 · スキップ {} 件", report.ok, report.skipped);
            if let Some(note) = &report.note {
                msg.push_str(&format!(" ({})", note));
            }
            self.message = Some(msg);
        }
    }
}
