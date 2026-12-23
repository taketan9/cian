//! 差分とフォルダの比較、比較からのコピーと同期を扱う。

use super::*;

impl App {
    /// 左のペインのカーソルのファイルと、右のペインのカーソルのファイルを比べる。
    /// フォーカスの位置では決めない。フォーカスのある側を基準にすると、結果の左右が入れ替わる場合がある。
    pub(crate) fn open_diff(&mut self) {
        // `..` の行は比べる対象にせず、何も選んでいない場合と同じに扱う。
        let pick = |t: &PaneTabs| t.active_ref().selected().filter(|e| !e.is_parent).cloned();
        let (Some(a), Some(b)) = (pick(&self.left), pick(&self.right)) else {
            self.message = Some(tr(self.lang, "select a file (or a folder) in each pane to compare", "比較するには各ペインでファイル（またはディレクトリ）を選んでください").into());
            return;
        };
        // サーバーのファイルは、手元に取得してから比べ、差分を閉じたときに消す。
        // サーバーのパスは手元のディスクに無く、そのまま読むと開けないためである。
        if self.remote_targets.iter().any(|t| t.is_some()) && self.start_remote_diff(&a, &b) {
            return;
        }
        // フォルダ同士は中の階層まで比べ、ファイル同士は行ごとに比べる。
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

    /// 2つのパスの差分を開く。サーバーから取得したコピーの比較にも使う。
    /// 一時ファイルの名前では利用者が見分けられないため、表示には元の名前を使う。
    pub(crate) fn open_diff_paths(
        &mut self,
        left: &std::path::Path,
        right: &std::path::Path,
        lname: &str,
        rname: &str,
    ) {
        /// 画面に表示する名前と、実際に読むパスである。サーバーから取得したコピーでは、2つが違う。
        struct Named {
            path: std::path::PathBuf,
            name: String,
        }
        let a = Named { path: left.to_path_buf(), name: lname.to_string() };
        let b = Named { path: right.to_path_buf(), name: rname.to_string() };
        match cian_core::diff::diff_files(&a.path, &b.path) {
            Ok(result) => {
                // 内容が同じ場合は、空の差分ではなく、同一であることを通知で示す。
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
                    // 初めは同じ行を折りたたむ。ほとんど同じファイルでは、折りたたまないと差分の無い画面が開く。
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

    /// 2つのフォルダを別のスレッドで比べ、終わると違うパスの一覧を開く。Esc で中止できる。
    pub(crate) fn start_dir_compare(&mut self, left: PathBuf, right: PathBuf, ln: String, rn: String) {
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        let worker_cancel = Arc::clone(&cancel);
        let (l, r) = (left.clone(), right.clone());
        std::thread::spawn(move || {
            // 進み具合の送信を、1秒に約30回までに抑える。大きいフォルダでは通知が多すぎるためである。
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

    /// 比較の進み具合を受け取り、終わった場合は結果の画面を開く。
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
            // 同じ内容のフォルダでは、通知の画面を開く。状態行だけに出すと、利用者が結果を見落とすためである。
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

    /// 両方のペインで、選んだ項目のあるフォルダを開いてカーソルを合わせ、比較の画面を閉じる。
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

    /// 開いているファイルかフォルダの比較を、コピーと保存のために文字だけの形で返す。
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

    /// 開いている比較を、左右に並べた HTML の報告にして返す。比較を開いていない場合は None を返す。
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

    /// 開いている比較を、左右に並べた Markdown の表にして返す。比較を開いていない場合は None を返す。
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

    /// 差分の表示を、検索の語に一致する次か前の行へ動かす。大文字と小文字は区別しない。
    /// `from_here` が true の場合は、今の行も対象にする。検索を決定した直後に使う。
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
            None => self.message = Some(tr(self.lang, "no more matches", "一致する行がありません").into()),
        }
    }

    /// 比較の結果をクリップボードにコピーする。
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

    /// ファイル名を尋ね、比較の結果をアクティブなペインのフォルダに保存する。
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

    /// フォルダの比較の `>` と `<` で、選んだ項目を反対側の同じ相対パスにコピーする。`to_right` は左から右を表す。
    /// ファイルもフォルダも扱い、足りない親のフォルダを作る。既にある項目は、確認してから上書きする。
    pub(crate) fn dir_compare_copy(&mut self, to_right: bool) {
        let Popup::DirCompare { entries, cursor, left_root, right_root, .. } = &self.popup else {
            return;
        };
        use cian_core::dirdiff::Status;
        let Some(e) = entries.get(*cursor) else { return };
        // コピー元の側に項目が無い場合は、コピーできない。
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

    /// フォルダの比較の `]` と `[` で、階層の全体を片方向に合わせる。件数の確認の後に、別のスレッドでコピーする。
    /// 削除はしない。コピー先だけにある項目は、件数を表示して残す。
    pub(crate) fn dir_compare_sync(&mut self, to_right: bool) {
        use cian_core::dirdiff::Status;
        let Popup::DirCompare { entries, left_root, right_root, .. } = &self.popup else {
            return;
        };
        let (from_root, into_root) =
            if to_right { (left_root, right_root) } else { (right_root, left_root) };
        // コピー元の側だけにある項目の状態を、向きから決める。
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
            // `copy_one` はコピー先のフォルダの中に置くため、同じ相対パスの親のフォルダを渡す。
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

    /// 確認の後に、同期のコピーを別のスレッドで順に実行する。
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
            // `ops` は消費せずに借りる。やり直せる処理と型が共通で、2回呼ばれても動く形が要るためである。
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

    /// フォルダの同期を取り消した場合に、比較の画面へ戻す。
    pub(crate) fn cancel_dir_sync(&mut self) {
        if let Popup::ConfirmDirSync { back, .. } =
            std::mem::replace(&mut self.popup, Popup::None)
        {
            self.popup = *back;
        }
    }

    /// ファイルの差分の `>` と `<` で、片方のファイルをもう片方に上書きする。両方とも既にあるため、毎回確認する。
    pub(crate) fn diff_copy(&mut self, to_right: bool) {
        let Popup::Diff { left_path, right_path, .. } = &self.popup else { return };
        let (src, dst) = if to_right {
            (left_path.clone(), right_path.clone())
        } else {
            (right_path.clone(), left_path.clone())
        };
        self.begin_diff_copy(src, dst, false);
    }

    /// `src` を `dst` にコピーする。`dst` が無い場合は、失うものが無いためすぐにコピーする。
    /// `dst` がある場合は、比較の画面を保存し、上書きの確認を出す。
    pub(super) fn begin_diff_copy(&mut self, src: PathBuf, dst: PathBuf, is_dir: bool) {
        if dst.exists() {
            let back = std::mem::replace(&mut self.popup, Popup::None);
            self.open_popup(Popup::ConfirmDiffCopy { src, dst, is_dir, back: Box::new(back) });
        } else {
            self.perform_diff_copy(&src, &dst, is_dir);
            self.after_diff_copy(&dst);
        }
    }

    /// 上書きの確認の後に、比較の画面を戻してコピーし、比較の内容を新しくする。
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

    /// 上書きを取り消した場合に、比較の画面へ戻す。
    pub(crate) fn cancel_diff_copy(&mut self) {
        if let Popup::ConfirmDiffCopy { back, .. } =
            std::mem::replace(&mut self.popup, Popup::None)
        {
            self.popup = *back;
        }
    }

    /// `ops::copy_one` でコピーし、結果を状態行に表示する。
    /// 片側だけにある深いパスもコピーできるように、先に親のフォルダを作る。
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

    /// コピーの後に比較の画面を新しくする。フォルダの比較では同じになった項目を消し、ファイルの差分は閉じる。
    /// コピー先が一覧に出ている場合があるため、両方のペインを読み直す。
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
        // どちらのペインにコピーした場合も反映されるように、両方の一覧を読み直す。
        let _ = self.left.active_mut().reload();
        let _ = self.right.active_mut().reload();
    }

    /// 今の差分の画面を保存し、文字コードを選ぶ一覧を開く。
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
