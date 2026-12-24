//! 検索・grep の置換・Office で開く操作・マーク・ブランチの表示を扱う。

use super::*;

impl App {
    // ------- 階層を下る検索 -------
    pub(crate) fn start_find_prompt(&mut self) {
        self.open_popup(text_input(
                tr(self.lang, "find (recursive)", "ファイル検索（下の階層も含む）"),
                tr(self.lang, "name contains   (Ctrl+V paste, Ctrl+A select all):", "名前に含まれる文字   (Ctrl+V 貼り付け、Ctrl+A 全選択):"),
                String::new(),
                InputKind::FindRecursive,
            ));
    }

    /// `init.lua` の同期ライブラリの設定を、`cian-core` が受け取る形に変える。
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

    /// カーソルの下の文書のパス・種類・クラウドの URL を返す。
    /// Office の2つのコマンドが使えない場合は、理由を返す。
    pub(super) fn office_target(&self) -> Result<(std::path::PathBuf, cian_core::office::Doc, String), String> {
        let path = self
            .active_pane()
            .and_then(|p| p.selected())
            .filter(|e| !e.is_dir && !e.is_parent)
            .map(|e| e.path.clone())
            .ok_or_else(|| tr(self.lang, "select a document first", "先にドキュメントを選んでください").to_string())?;
        let doc = cian_core::office::classify(&path).ok_or_else(|| {
            tr(self.lang, "not an Office document", "Office の文書ではありません").to_string()
        })?;
        let maps = self.sync_maps();
        if maps.is_empty() {
            return Err(tr(self.lang, "no synced libraries configured. see cian.sharepoint{} in init.lua", "同期ライブラリが未設定です。init.lua の cian.sharepoint{} を参照").to_string());
        }
        let url = cian_core::office::cloud_url(&path, &maps).ok_or_else(|| {
            tr(self.lang,
               "that file is not inside a configured library",
               "このファイルは、設定済みのライブラリの中にありません").to_string()
        })?;
        Ok((path, doc, url))
    }

    /// Office の2つのコマンドを、カーソルの下のファイルに使えるかを返す。
    pub(crate) fn office_target_ok(&self) -> bool {
        self.office_target().is_ok()
    }

    /// `:office` の処理で、クラウド上の文書を Office のアプリで開く。
    /// 同期した手元のファイルではなく `ofe|u|` の URI を渡すのは、チェックアウトと共同編集を使うためである。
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

    /// `:officelink` の処理で、クラウド上の文書を指す `.url` のショートカットを作る。
    /// 手元の同期フォルダではなくライブラリを指すため、メールなどで受け取った人も開ける。
    pub(crate) fn write_office_link(&mut self) {
        let (path, _, url) = match self.office_target() {
            Ok(t) => t,
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // ウィンドウ版と同じく、文書と同じ場所に作る。
        let dest = path.parent().unwrap_or(&path);
        match cian_core::office::create_url_shortcut(dest, &stem, &url) {
            Ok(made) => {
                self.message = Some(format!("{}", made.display()));
                self.reload_both();
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("ショートカットを作成できません: {e}")
            } else {
                format!("could not write the shortcut: {e}")
            }),
        }
    }

    /// ビューアではファイル全体を選択し、一覧ではすべての項目をマークする。
    /// 同じ「すべて選択」の操作のため、手前にある方を対象にする。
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
                format!("{n} 行をすべて選択しました（y でコピー、Esc で解除）")
            } else {
                format!("all {n} line(s) selected. y copies, Esc clears")
            });
            return;
        }
        let mut n = 0usize;
        if let Some(p) = self.active_pane_mut() {
            // `..` はマークしない。マークすると、コピーや削除の対象に親ディレクトリが入るためである。
            for e in p.entries.iter().filter(|e| !e.is_parent) {
                p.marks.insert(e.path.clone());
                n += 1;
            }
        }
        self.message = Some(if self.lang == Lang::Ja {
            format!("{n} 件をマークしました（Space で個別解除、Esc で全解除）")
        } else {
            format!("{n} marked. Space unmarks one, Esc clears them")
        });
    }

    pub(crate) fn start_grep_prompt(&mut self) {
        self.open_popup(text_input(
                tr(self.lang, "grep (recursive)", "grep（下の階層も含む）"),
                tr(self.lang, "text inside files   (Ctrl+V paste, Ctrl+A select all):", "ファイルの中の文字   (Ctrl+V 貼り付け、Ctrl+A 全選択):"),
                String::new(),
                InputKind::GrepRecursive,
            ));
    }

    /// grep の結果で `r` を押下した場合に、置き換える文字を尋ねる。
    /// 検索の文字は結果を出したものを使う。入力し直すと、表示中の一覧と違う箇所を置き換えるおそれがあるためである。
    pub(crate) fn start_grep_replace(&mut self) -> Result<()> {
        let Some(job) = self.find_job.as_ref() else { return Ok(()) };
        if job.mode != cian_core::search::Mode::Content {
            self.message =
                Some(tr(self.lang, "replace works on a grep, not a name search", "置換は grep の結果でのみ使えます（名前の検索の結果では使えません）").into());
            return Ok(());
        }
        let pattern = job.query.clone();
        // 一致した行が複数あってもファイルは1つとし、grep が見つけた順に並べる。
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
            trf!(self.lang, "replace in {} file(s)", "{} 件のファイルで置換", paths.len()),
            trf!(self.lang, "replace {pattern:?} with   (blank = delete it):", "{pattern:?} を置き換える文字   (空欄 = 削除):"),
            String::new(),
            InputKind::GrepReplaceWith { paths, pattern },
        ));
        Ok(())
    }

    /// 一致したファイルを読み、変わる行の一覧を作って見せる。ファイルにはまだ書き込まない。
    pub(crate) fn build_grep_replace(&mut self, paths: Vec<PathBuf>, pattern: &str, with: &str) {
        // 検索の文字は grep と同じ `Matcher` で解釈する。
        // 別の書式として読み直すと、表示中の一覧と違う箇所に一致する場合がある。
        let matcher = match cian_core::search::Matcher::parse(pattern) {
            Ok(m) => m,
            Err(e) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("検索のパターンを読めません: {e}")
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
            // 1行に一致が複数ある場合は、すべてを置き換える。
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

    /// Enter の処理で、チェックした行を書き込み、結果を表示する。
    pub(crate) fn commit_grep_replace(&mut self) -> Result<()> {
        let Popup::GrepReplace(plan) = std::mem::replace(&mut self.popup, Popup::None) else {
            return Ok(());
        };
        if !plan.changes.iter().any(|c| c.picked) {
            self.message = Some(tr(self.lang, "nothing checked. nothing was written", "チェックが無いため、何も書き込んでいません").into());
            return Ok(());
        }
        let report = cian_core::grepedit::apply(&plan.changes);
        let mut msg = trf!(
            self.lang,
            "replaced {} line(s) in {} file(s)",
            "{} 行を置換しました（{} 件のファイル）",
            report.lines,
            report.files
        );
        if report.stale > 0 {
            msg.push_str(&trf!(
                self.lang,
                ". {} line(s) skipped: the file changed since the preview",
                "。確認の後にファイルが変わったため、{} 行を飛ばしました",
                report.stale
            ));
        }
        if let Some(first) = report.errors.first() {
            msg.push_str(&trf!(self.lang, ". {first}", "。{first}"));
            if report.errors.len() > 1 {
                msg.push_str(&trf!(self.lang, " (+{} more)", "（他 {} 件）", report.errors.len() - 1));
            }
        }
        self.message = Some(msg);
        self.reload_both();
        Ok(())
    }

    /// アクティブなペインのディレクトリより下を、別のスレッドで検索する。
    pub(crate) fn start_find(&mut self, needle: &str, mode: cian_core::search::Mode) {
        self.begin_find(needle, mode, None);
    }

    /// アクティブなペインに、下の階層のファイルをすべて平らに並べる（ブランチ表示）。
    /// 空の名前で検索し、結果をダイアログではなくペインに入れる。
    pub(crate) fn start_branch_view(&mut self) {
        let label = tr(self.lang, "branch", "ブランチ").to_string();
        self.begin_find("", cian_core::search::Mode::Name, Some(label));
    }

    /// [`Self::start_find`] と [`Self::start_branch_view`] が共用する、検索のスレッドを始める処理である。
    /// `to_pane` がある場合は、結果をダイアログにためておき、終わった時点でペインに移す。
    pub(super) fn begin_find(&mut self, needle: &str, mode: cian_core::search::Mode, to_pane: Option<String>) {
        self.find_return = None; // 新しい検索を始めると、控えていた前の結果は使わない。
        let Some(root) = self.cwd() else { return };
        // `/re/` は正規表現、ほかは文字どおりの部分一致として読む。
        // 誤った正規表現は理由を表示して止め、意図と違う検索をしない。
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

    /// 検索の結果をペインに平らに並べ、通常のカーソル・マーク・ファイル操作の対象にする。
    /// `files_only` を外すとディレクトリも残す。どちらも1つのパスを1行にする。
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
            // 中身の grep は一致した行ごとに結果を返すため、ファイルごとに1行へまとめる。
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

    /// `b` の処理で、アクティブなペインのブランチ表示を切り替える。
    pub(crate) fn toggle_branch_view(&mut self) {
        if self.active_pane().map(|p| p.is_flat()).unwrap_or(false) {
            if let Some(p) = self.active_pane_mut() {
                let _ = p.leave_flat();
            }
            return;
        }
        self.start_branch_view();
    }

    /// 検索のスレッドから届いた結果を受け取る。画面の描き直しが必要な場合に true を返す。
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
        // ブランチ表示では、検索が終わった時点で、たまった結果をペインに移してダイアログを閉じる。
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
            // ブランチ表示にはファイルだけを並べ、ディレクトリは入れない。
            self.panelize_active(label, &hits, true);
            changed = true;
        }
        changed
    }

    /// 選んだ結果へ移る。ディレクトリなら中に入り、ファイルなら名前にカーソルを置く。
    pub(crate) fn open_find_hit(&mut self) -> Result<()> {
        let Popup::FindResults { hits, cursor, .. } = &self.popup else { return Ok(()) };
        let Some(hit) = hits.get(*cursor).cloned() else { return Ok(()) };

        // 中身の一致は、一致した行をビューアで開く。Esc で一覧に戻り、続けて結果を見られるように、一覧を控える。
        // 名前の一致は、ファイルのあるディレクトリへ移るだけにする。
        if let Some((lineno, _)) = &hit.line {
            let results = std::mem::replace(&mut self.popup, Popup::None);
            self.find_return = Some(Box::new(results));
            self.stop_find(); // 検索を止める。届いた結果は控えの一覧に入っている。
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

    // ------- 入力したパスへの移動 -------
    pub(crate) fn start_jump_path(&mut self) {
        // 今のディレクトリを初めから入れておく。近くへ移ることが多く、入力の形式の見本にもなるためである。
        let here = self.active_pane().map(|p| p.cwd.display().to_string()).unwrap_or_default();
        self.open_popup(text_input(
                tr(self.lang, "go to path", "パスへ移動"),
                tr(self.lang, "directory to enter, or file to open:", "移動するディレクトリか、開くファイル:"),
                here,
                InputKind::JumpPath,
            ));
    }

    /// 入力したパスがディレクトリなら中に入り、ファイルなら関連付けたアプリで開く。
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
        // ファイルのあるディレクトリでカーソルを置いてから、Enter と同じ処理で開く。
        // `init.lua` の `on_open` も呼ばれる。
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

    /// カーソルの下の項目の横に、右クリックと同じメニューを開く。
    pub(crate) fn open_menu_at_cursor(&mut self) {
        let rect = match self.focused {
            FocusedPane::Left => self.layout_rects.left,
            FocusedPane::Right => self.layout_rects.right,
            FocusedPane::Shell => self.layout_rects.shell,
        };
        if rect.width == 0 || rect.height == 0 {
            return;
        }
        // 対象の項目の横に出るように、メニューの位置をカーソルの行に合わせる。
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

    // ------- キー一覧 -------
    pub(crate) fn open_manual(&mut self) {
        // ペインの横に開いているビューアは閉じず、キー一覧を閉じると元に戻る（`stash_viewer` を参照）。
        self.open_popup(Popup::Manual { lines: manual_lines(&self.keymap, self.menu_lang), scroll: 0 });
    }
}
