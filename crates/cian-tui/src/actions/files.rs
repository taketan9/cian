//! ファイルの操作（転送・削除・名前の変更・新規作成・検索）を始める。

use super::*;

impl App {
    /// クリップボードの文字を、改行も含めてシェルに送る。改行まで送るのは、コマンドを実行させるためである。
    /// 貼り付けの目印は付けない。対応していないプログラムでは、目印の `\x1b[200~` が文字として表示される。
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

    // ファイルの範囲選択である。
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

    // 転送や削除の前の確認である。
    pub(crate) fn start_transfer(&mut self, op: PendingOp) {
        // 書庫からのコピーは展開として扱う。移動は書庫の中のファイルの削除が要るため、断る。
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
        // 反対のペインで zip を開いている場合は、コピーしたファイルを zip に追加する。
        if let Some((archive, sub)) = self
            .opposite_pane_ref()
            .and_then(|p| p.archive_view())
            .map(|(a, s)| (a.to_path_buf(), s.to_string()))
        {
            if matches!(op, PendingOp::Move) {
                self.message = Some(tr(
                    self.lang,
                    "copy adds to the zip; move is not supported",
                    "zip へはコピー（追加）だけできます。移動はできません",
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
        // リモートのペインとの間では、手元のコピーではなく SFTP で転送する。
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

    /// コピーと移動の確認を開く。キー・メニュー・コマンド・ドラッグ・ドロップのすべてで使う。
    /// 上書きになるファイルを別々に調べると、調べ忘れた操作では、上書きの警告が出ないまま実行されるためである。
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
                tr(self.lang, "rename", "リネーム"),
                tr(self.lang, "new name:", "新しい名前:"),
                e.name.clone(),
                InputKind::Rename { original: e.path.clone() },
            ));
    }

    /// `:renamepattern` と右クリックで、印を付けたファイルかカーソルのファイルの名前をまとめて変える。
    /// パターンを尋ね、変更後の名前を一覧で確認してからディスクに反映する。
    pub(crate) fn start_bulk_rename(&mut self) {
        let targets = self.target_paths();
        if targets.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected to rename", "リネーム対象がありません").into());
            return;
        }
        self.open_popup(text_input(
            tr(self.lang, "bulk rename", "一括リネーム"),
            tr(self.lang, "pattern:  {name}_{n3}.{ext}   or   s/regex/replacement/gi", "パターン:  {name}_{n3}.{ext}   または   s/正規表現/置き換える文字/gi"),
            String::new(),
            InputKind::BulkRenamePattern { targets },
        ));
    }

    /// `targets` にパターンを当て、名前の変更の確認の一覧を作る。パターンを読めない場合は、一覧を開かずに理由を表示する。
    pub(crate) fn build_bulk_rename(&mut self, targets: &[PathBuf], pattern: &str) {
        let names: Vec<String> = targets
            .iter()
            .map(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
            .collect();
        let news = match cian_core::rename::plan_batch(pattern, &names, cian_core::rename::Numbering::default()) {
            Ok(v) => v,
            Err(e) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("改名のパターンを読めません: {}", e)
                } else {
                    format!("rename pattern: {}", e)
                });
                return;
            }
        };
        // 名前が変わる項目だけを載せる。空の名前と、パスの区切りを含む名前は除く。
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
                tr(self.lang, "new file", "新規ファイル"),
                tr(self.lang, "name:", "名前:"),
                String::new(),
                InputKind::NewFile { parent: p.cwd.clone() },
            ));
    }

    pub(crate) fn start_new_dir(&mut self) {
        let Some(p) = self.active_pane() else { return };
        self.open_popup(text_input(
                tr(self.lang, "new directory", "新規ディレクトリ"),
                tr(self.lang, "name:", "名前:"),
                String::new(),
                InputKind::NewDir { parent: p.cwd.clone() },
            ));
    }

    // 検索である。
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
