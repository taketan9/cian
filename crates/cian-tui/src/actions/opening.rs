//! 書庫の中・ビューア・文書を開く。

use super::*;

impl App {
    /// `F3` の処理で、カーソルの下のファイルを反対のペインで開く。
    /// 一覧を残したまま、隣で中身を読めるようにするためである。
    pub(crate) fn look_inside_other(&mut self) {
        let here = match self.focused {
            FocusedPane::Shell => self.last_file_pane,
            p => p,
        };
        let there = match here {
            FocusedPane::Left => FocusedPane::Right,
            _ => FocusedPane::Left,
        };
        // 開くファイルは、一覧のペインのカーソルの下にあるものである。反対側で別のファイルを開いている場合は、
        // タブとして加える。置き換えると、利用者が読んでいるファイルが断りなく閉じるためである。
        self.focus(here);
        let joining = matches!(self.popup, Popup::Viewer { .. }) && self.viewer_dock == Some(there);
        let stashed = joining.then(|| std::mem::replace(&mut self.popup, Popup::None));
        self.look_inside();
        if matches!(self.popup, Popup::Viewer { .. }) {
            if let Some(old) = stashed {
                // 先に開いていたファイルを、新しく開いたファイルの前のタブに入れる。
                let at = self.viewer_tab_idx.min(self.viewer_tabs.len());
                self.viewer_tabs.insert(at, old);
                self.viewer_tab_idx = at + 1;
            }
            self.viewer_dock = Some(there);
            self.focus(there);
            self.full_clear = true;
        } else if let Some(old) = stashed {
            // 何も開けない場合は、読んでいたファイルを元に戻す。
            self.popup = old;
        }
    }

    /// カーソルの下のファイルの中身を表示する。書庫は中のファイルの一覧を、ほかはビューアを開く。
    pub(crate) fn look_inside(&mut self) {
        // リモートのペインでは、先にファイルを取得し、手元のコピーを表示する。
        if self.active_pane().map(|p| p.is_remote()).unwrap_or(false) {
            self.remote_pane_view();
            return;
        }
        // 書庫の中では、選んだファイルを一時ファイルに展開し、通常のビューアで開く。
        if let Some((archive, sub)) = self
            .active_pane()
            .and_then(|p| p.archive_view())
            .map(|(a, s)| (a.to_path_buf(), s.to_string()))
        {
            match self.active_pane().and_then(|p| p.selected()).cloned() {
                Some(e) if e.is_parent || e.is_dir => {
                    self.message = Some(tr(self.lang, "that is a directory. Enter to go in", "ディレクトリです。Enter で入れます").into());
                }
                Some(e) => self.archive_view_member(&archive, &format!("{}{}", sub, e.name)),
                None => self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into()),
            }
            return;
        }
        // マークしたファイルが2つ以上ある場合は、すべてをタブで開く。
        // 先頭だけを開くと、利用者が選んだ残りのファイルが無視されるためである。
        let marked: Vec<PathBuf> = self
            .active_pane()
            .map(|p| {
                p.entries
                    .iter()
                    .filter(|e| !e.is_dir && !e.is_parent && p.marks.contains(&e.path))
                    .map(|e| e.path.clone())
                    .collect()
            })
            .unwrap_or_default();
        if marked.len() > 1 {
            // 開くたびに1つずつメモリへ読み込むため、件数に上限を置く。
            const MAX_TABS: usize = 12;
            let shown = marked.len().min(MAX_TABS);
            self.open_viewer_tabs(&marked[..shown]);
            if marked.len() > shown {
                self.message = Some(if self.lang == Lang::Ja {
                    format!(
                        "{} 件のうち {shown} 件を開きました。閲覧できるのは {MAX_TABS} 件までです",
                        marked.len()
                    )
                } else {
                    format!(
                        "{shown} of {} opened. the viewer holds {MAX_TABS}",
                        marked.len()
                    )
                });
            }
            return;
        }
        let Some(entry) = self.active_pane().and_then(|p| p.selected().cloned()) else {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        };
        if entry.is_dir {
            self.message = Some(tr(self.lang, "that is a directory. Enter to go in", "ディレクトリです。Enter で入れます").into());
            return;
        }
        if cian_core::archive::is_archive(&entry.path) {
            match cian_core::archive::list(&entry.path) {
                Ok(members) => {
                    self.open_popup(Popup::Archive {
                        path: entry.path,
                        members,
                        cursor: 0,
                        scroll: 0,
                    });
                    return;
                }
                // 拡張子は書庫でも中身を読めない場合は、開くのを断らずに通常のビューアへ進む。
                Err(e) => self.message = Some(if self.lang == Lang::Ja {
                    format!("書庫として読めません: {}", e)
                } else {
                    format!("not a readable archive: {}", e)
                }),
            }
        }
        self.open_viewer_at(&entry.path, &entry.name, 0);
    }

    /// `path` をビューアで開き、カーソルを `line0`（0 始まり）の行に置く。
    /// `F3` は 0 行目を、検索結果を開く処理は一致した行を渡す。
    pub(crate) fn open_viewer_at(&mut self, path: &Path, title: &str, line0: usize) {
        // 通常のファイル以外は読む前に断る。名前付きパイプは書く側が現れるまで返らず、画面を描く処理が止まるためである。
        // 画面には「ありません」ではなく、パイプやデバイスなどの種類を表示する。
        if let Some(what) = cian_core::attrs::special(path) {
            use cian_core::attrs::Special;
            if what != Special::Directory {
                self.message = Some(special_reason(self.lang, path, what));
                return;
            }
        }
        // 最近開いたファイルの一覧に記録する（リモートから取得した一時のコピーは除く）。
        self.note_recent_file(path);
        // 画像は16進の表示にせず、半角ブロックの文字で描く。
        if cian_core::image::is_image(path) {
            self.open_popup(Popup::ImageView {
                path: path.to_path_buf(),
                title: title.to_string(),
                shown: None,
                error: None,
            });
            return;
        }
        // Office と PDF の文書は、外部の変換ツールを使わずに文字を取り出し、通常のビューアで表示する。
        // 検索・選択・コピーが、テキストのファイルと同じ操作でできるようにするためである。
        if cian_core::office::classify(path).is_some() {
            self.open_document_viewer(path, title, line0);
            return;
        }
        match cian_core::viewer::view_file(path) {
            Ok(view) => {
                // 行番号の脇に印を出すため、版管理の基準と違う行を求める。git、svn の順に調べる。
                // 版管理の対象でない場合と、変更が無い場合は空になる。
                let git_lines = path
                    .parent()
                    .and_then(|dir| {
                        cian_core::git::line_changes(dir, path)
                            .or_else(|| cian_core::svn::line_changes(dir, path))
                    })
                    .unwrap_or_default();
                let last = view.lines.len().saturating_sub(1);
                let line = line0.min(last);
                // Markdown は整形したプレビューで開く。`p` で原文と切り替わる。
                let markdown = matches!(
                    path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref(),
                    Some("md") | Some("markdown") | Some("mkd") | Some("mdown")
                );
                let source = view.lines.clone();
                // `VIEW_LIMIT` で切れた表示と、U+FFFD を含む表示（EUC-JP など）は編集させない。
                // `:w` で保存すると、切れた表示は表示していない残りが、U+FFFD の表示は読めなかった文字が失われるためである。
                let misread = matches!(view.kind, cian_core::viewer::ViewKind::Text)
                    && view.lines.iter().any(|l| l.contains('\u{FFFD}'));
                let editable = matches!(
                    view.kind,
                    cian_core::viewer::ViewKind::Text | cian_core::viewer::ViewKind::Binary
                ) && !view.truncated
                    && !misread;
                // 言語を判別できたコードに色を付ける。Markdown は整形したプレビューのままにする。
                let hl_lang = (!markdown && editable)
                    .then(|| cian_core::highlight::detect(path))
                    .flatten();
                // ファイルの構造は `view.lines` ではなく原文から読む。
                // Markdown の `view.lines` は整形したプレビューに置き換わり、見出しの `#` が消えるためである。
                let shape = crate::Shape::read(path, &source, None);
                let mut open = ViewerOpen::new(title.to_string(), view);
                open.path = path.to_path_buf();
                open.stamp = cian_core::stamp::of(path);
                // 開いた行の上にも、前の文脈を少し表示する。
                open.scroll = line.saturating_sub(4);
                open.line = line;
                open.shape = shape;
                open.git_lines = git_lines;
                open.markdown = markdown;
                open.source = source;
                open.hl_lang = hl_lang;
                // テキストは文字のまま、バイナリは16進の上書きで、ビューアの中で編集できる。
                open.editable = editable;
                self.popup = open.into_popup();
                // notepad の操作では、編集できるファイルを入力できる状態で開く。vim の操作ではノーマルモードで開く。
                self.sync_edit_style();
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("閲覧できません: {}", e)
            } else {
                format!("cannot view: {}", e)
            }),
        }
    }

    /// Office と PDF の文書から文字を取り出し、ビューアで開く。
    pub(crate) fn open_document_viewer(&mut self, path: &Path, title: &str, line0: usize) {
        let total_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        match cian_core::office::extract(path) {
            Ok((doc, mut lines)) => {
                // 先頭に形式の名前を1行入れる。旧バイナリ形式では、文字の抽出が簡易であることも書く。
                let mut header = vec![format!("── {} ──", doc.label())];
                if doc.is_best_effort() {
                    header.push(tr(
                        self.lang,
                        "(legacy binary. best-effort text; re-save as the modern format for a faithful view)",
                        "(旧バイナリ形式。テキスト抽出は簡易です。正確な表示には新形式で保存し直してください)",
                    ).to_string());
                }
                header.push(String::new());
                lines.splice(0..0, header);

                let text = lines.join("\n");
                let view = cian_core::viewer::View::from_text(text, total_bytes, false);
                let last = view.lines.len().saturating_sub(1);
                let line = line0.min(last);
                
                let mut open = ViewerOpen::new(format!("{}  ·  {}", title, doc.label()), view);
                open.path = path.to_path_buf();
                open.stamp = cian_core::stamp::of(path);
                open.scroll = line.saturating_sub(4);
                open.line = line;
                // 取り出した文書の文字はディスク上のファイルではないため、編集できないままにする。
                self.popup = open.into_popup();
                self.sync_edit_style();
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("文書を読み込めません: {}", e)
            } else {
                format!("cannot read document: {}", e)
            }),
        }
    }
}
