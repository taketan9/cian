//! 書庫の中・ビューア・文書を開く。

use super::*;

impl App {
    /// F3: show what is in the highlighted entry.
    ///
    /// One key for both because the question is the same — "what is in here" —
    /// and the answer's shape follows from the file: an archive lists its
    /// members, anything else is read.
    /// `F3` — read the file in the *other* pane.
    ///
    /// It used to mean "the same file, but over the whole window", which F12
    /// now does to any surface, panel included. Rather than leave the key
    /// meaning nothing, it takes the shape the two panes are for: the listing
    /// stays where it is and the file opens beside it — what `o` and
    /// `Shift+O` already say about a directory, said about a file.
    pub(crate) fn look_inside_other(&mut self) {
        let here = match self.focused {
            FocusedPane::Shell => self.last_file_pane,
            p => p,
        };
        let there = match here {
            FocusedPane::Left => FocusedPane::Right,
            _ => FocusedPane::Left,
        };
        // The file is the one under *this* pane's cursor; it is read over
        // there. If a file is already open over there, this one joins it as
        // another tab — replacing what someone is reading, unasked, is the
        // one thing this key must not do.
        self.focus(here);
        let joining = matches!(self.popup, Popup::Viewer { .. }) && self.viewer_dock == Some(there);
        let stashed = joining.then(|| std::mem::replace(&mut self.popup, Popup::None));
        self.look_inside();
        if matches!(self.popup, Popup::Viewer { .. }) {
            if let Some(old) = stashed {
                // The one that was there goes into the strip in front of the
                // new one, which is the one now being read.
                let at = self.viewer_tab_idx.min(self.viewer_tabs.len());
                self.viewer_tabs.insert(at, old);
                self.viewer_tab_idx = at + 1;
            }
            self.viewer_dock = Some(there);
            self.focus(there);
            self.full_clear = true;
        } else if let Some(old) = stashed {
            // Nothing opened — put back what was being read.
            self.popup = old;
        }
    }

    pub(crate) fn look_inside(&mut self) {
        // On a remote pane, fetch the file first and view the local copy.
        if self.active_pane().map(|p| p.is_remote()).unwrap_or(false) {
            self.remote_pane_view();
            return;
        }
        // Inside an archive, F3 on a member extracts it to a temp file and
        // opens the normal viewer on that.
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
        // Marked files open together, as tabs. Having marked them is the way
        // of saying "these ones", and opening the first and forgetting the
        // rest answers a question that was not asked.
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
            // A ceiling, because each one is read into memory as it opens.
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
                // Named like an archive but unreadable as one: fall through to
                // the viewer rather than refusing outright.
                Err(e) => self.message = Some(if self.lang == Lang::Ja {
                    format!("書庫として読めません: {}", e)
                } else {
                    format!("not a readable archive: {}", e)
                }),
            }
        }
        self.open_viewer_at(&entry.path, &entry.name, 0);
    }

    /// Open the F3 viewer on `path`, with the cursor on `line0` (0-based). Used
    /// by F3 (line 0) and by "open a grep hit at its line".
    pub(crate) fn open_viewer_at(&mut self, path: &Path, title: &str, line0: usize) {
        // **通常ファイル以外は、読む前に断る。** 端末版の閲覧は画面を
        // 描く側で読むので、名前付きパイプを開くと**そこで止まる**
        // （書く側が現れるまで返らない）。断る理由は、何であるかを言う
        // ものにする。「ありません」は誤りであった（所見 S5・S6）。
        if let Some(what) = cian_core::attrs::special(path) {
            use cian_core::attrs::Special;
            if what != Special::Directory {
                self.message = Some(special_reason(self.lang, path, what));
                return;
            }
        }
        // Remember it for the recent-files finder (skip the remote temp copies).
        self.note_recent_file(path);
        // Images preview as half-block cells rather than a hex dump.
        if cian_core::image::is_image(path) {
            self.open_popup(Popup::ImageView {
                path: path.to_path_buf(),
                title: title.to_string(),
                shown: None,
                error: None,
            });
            return;
        }
        // Office/PDF documents are extracted to text first (fully in-process, no
        // external converter), then shown in the ordinary viewer so search,
        // selection and copy all work over them.
        if cian_core::office::classify(path).is_some() {
            self.open_document_viewer(path, title, line0);
            return;
        }
        match cian_core::viewer::view_file(path) {
            Ok(view) => {
                // The change gutter: which lines differ from the VCS base. Best
                // effort — git first, then svn; empty when the file is not
                // version-controlled or is unchanged.
                let git_lines = path
                    .parent()
                    .and_then(|dir| {
                        cian_core::git::line_changes(dir, path)
                            .or_else(|| cian_core::svn::line_changes(dir, path))
                    })
                    .unwrap_or_default();
                let last = view.lines.len().saturating_sub(1);
                let line = line0.min(last);
                // Markdown files open in rendered preview; `p` toggles the source.
                let markdown = matches!(
                    path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref(),
                    Some("md") | Some("markdown") | Some("mkd") | Some("mdown")
                );
                let source = view.lines.clone();
                // A truncated view (file over VIEW_LIMIT) must never be
                // editable: saving would write back only the visible 4MB and
                // silently destroy the rest of the file. Binary files edit as
                // hex (overwrite-only), under the same truncation rule.
                // Nor one that did not decode cleanly: EUC-JP (old AIX settings and
                // logs) reads as U+FFFD, and `:w` wrote the U+FFFD back — every
 // Japanese byte replaced. The window refuses these
                // already ("neither UTF-8 nor Shift_JIS").
                let misread = matches!(view.kind, cian_core::viewer::ViewKind::Text)
                    && view.lines.iter().any(|l| l.contains('\u{FFFD}'));
                let editable = matches!(
                    view.kind,
                    cian_core::viewer::ViewKind::Text | cian_core::viewer::ViewKind::Binary
                ) && !view.truncated
                    && !misread;
                // Highlight recognised code (Markdown keeps its rendered preview).
                let hl_lang = (!markdown && editable)
                    .then(|| cian_core::highlight::detect(path))
                    .flatten();
                // Read the file's shape from the source, not from `view.lines`
                // — for Markdown those are about to become the rendered
                // preview, whose headings have had their `#` marks taken off.
                let shape = crate::Shape::read(path, &source, None);
                self.popup = Popup::Viewer {
                    title: title.to_string(),
                    path: path.to_path_buf(),
                    stamp: cian_core::stamp::of(path),
                    view: Box::new(view),
                    scroll: line.saturating_sub(4), // show a little context above
                    line,
                    col: 0,
                    goal: 0,
                    visual: None,
                    anchor: (0, 0),
                    find_input: None,
                    sub_input: None,
                    block_input: None,
                    shape,
                    sub_walk: None,
                    find_query: None,
                    count: None,
                    pending: None,
                    git_lines,
                    markdown,
                    preview: markdown,
                    source,
                    md_styles: Vec::new(),
                    md_map: Vec::new(),
                    md_width: 0,
                    md_gen: 0,
                    md_seek: None,
                    blame: Vec::new(),
                    hl_lang,
                    hl: Vec::new(),
                    // A real text file (not a hex dump) can be edited in place.
                    editable,
                    editing: false,
                    dirty: false,
                    undo: Vec::new(),
                    hscroll: 0,
                    block_eol: false,
                    replacing: false,
                    replace: None,
                    redo: Vec::new(),
                };
                // Notepad has no mode to be out of: an editable file opens
                // already taking text. Vim opens where vi opens.
                self.sync_edit_style();
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("閲覧できません: {}", e)
            } else {
                format!("cannot view: {}", e)
            }),
        }
    }

    /// Open an Office/PDF document as extracted text in the viewer.
    pub(crate) fn open_document_viewer(&mut self, path: &Path, title: &str, line0: usize) {
        let total_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        match cian_core::office::extract(path) {
            Ok((doc, mut lines)) => {
                // A one-line header naming the format, and — for the legacy
                // binary formats — an honest note that the text is approximate.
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
                let source = view.lines.clone();
                self.popup = Popup::Viewer {
                    title: format!("{}  ·  {}", title, doc.label()),
                    path: path.to_path_buf(),
                    stamp: cian_core::stamp::of(path),
                    view: Box::new(view),
                    scroll: line.saturating_sub(4),
                    line,
                    col: 0,
                    goal: 0,
                    visual: None,
                    anchor: (0, 0),
                    find_input: None,
                    sub_input: None,
                    block_input: None,
                    shape: None,
                    sub_walk: None,
                    find_query: None,
                    count: None,
                    pending: None,
                    git_lines: std::collections::HashMap::new(),
                    markdown: false,
                    preview: false,
                    source,
                    md_styles: Vec::new(),
                    md_map: Vec::new(),
                    md_width: 0,
                    md_gen: 0,
                    md_seek: None,
                    blame: Vec::new(),
                    hl_lang: None,
                    hl: Vec::new(),
                    // Extracted document text is not the file on disk; read-only.
                    editable: false,
                    editing: false,
                    dirty: false,
                    undo: Vec::new(),
                    hscroll: 0,
                    block_eol: false,
                    replacing: false,
                    replace: None,
                    redo: Vec::new(),
                };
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
