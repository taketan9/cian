//! 置換のバーと、新しいファイル・名前を付けて保存・外部のエディタ・Mermaid を扱う。

use super::*;

impl App {
    /// `:r` — replace what the last search found, without typing the pattern
    /// a second time. The prompt arrives as `s/<what you searched for>/`, so
    /// all that is left is the replacement, and the `c` flag that walks the
    /// hits one at a time.
    ///
    /// It used to be the bare `r`, which is vi's replace-one-character. The
    /// replace bar seeds itself from the last search as well, so the key went
    /// back to vi without taking anything with it.
    pub(crate) fn start_search_replace(&mut self) {
        if !matches!(self.popup, Popup::Viewer { editable: true, .. }) {
            return;
        }
        let q = if let Popup::Viewer { find_query, .. } = &self.popup {
            find_query.clone().filter(|q| !q.is_empty())
        } else {
            None
        };
        match q {
            Some(q) => {
                // The delimiter has to be one the pattern does not contain,
                // or the prompt would arrive already broken — `/re/` patterns
                // are full of slashes by definition.
                let d = ['/', '#', '@', '!', '%', ',']
                    .into_iter()
                    .find(|c| !q.contains(*c))
                    .unwrap_or('/');
                if let Popup::Viewer { sub_input, .. } = &mut self.popup {
                    *sub_input = Some(format!("s{d}{q}{d}"));
                }
                self.message = Some(tr(self.lang,
                    "type the replacement. add c before Enter to confirm each one",
                    "置換後の文字を入力してください。末尾に c を足すと1件ずつ確認します").into());
            }
            None => {
                self.message = Some(tr(self.lang,
                    "search with / first, then :r replaces what it found",
                    "先に / で検索してから :r で置換").into());
            }
        }
    }

    /// Ctrl+H / `:replace` — the replace bar. Two fields and three switches,
    /// on the line `:` and `/` already use, with the file still in view: what
    /// makes replace usable is watching each match land, which a dialog over
    /// the text cannot do.
    pub(crate) fn start_replace_bar(&mut self) {
        if !matches!(self.popup, Popup::Viewer { editable: true, .. }) {
            self.message = Some(
                tr(self.lang, "this file cannot be edited", "このファイルは編集できません").into(),
            );
            return;
        }
        // Carry the last search over as the thing to replace: it is nearly
        // always what was just looked for.
        let seed = match &self.popup {
            Popup::Viewer { find_query: Some(q), .. } => q.clone(),
            _ => String::new(),
        };
        if let Popup::Viewer { replace, editing, visual, .. } = &mut self.popup {
            *editing = false;
            *visual = None;
            *replace = Some(Box::new(crate::ReplaceBar { find: seed, ..Default::default() }));
        }
    }

    pub(super) fn replace_bar_key(&mut self, key: KeyEvent) -> Result<()> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Esc => {
                if let Popup::Viewer { replace, .. } = &mut self.popup {
                    *replace = None;
                }
            }
            // Tab moves between the two fields. It cannot cross to the other
            // pane from here, and there is nothing else it could sensibly do
            // with two boxes on screen.
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Down | KeyCode::Up => {
                if let Popup::Viewer { replace: Some(r), .. } = &mut self.popup {
                    r.in_with = !r.in_with;
                }
            }
            // Enter replaces the next match and stops on it; Shift+Enter does
            // the lot. Both are asked for often enough that neither could be
            // the only one.
            KeyCode::Enter if shift => self.replace_bar_run(true),
            KeyCode::Enter => self.replace_bar_run(false),
            // Alt, not Ctrl: a letter has to stay a letter in a text field,
            // and Alt is the modifier that reaches cian on the terminals Ctrl
            // does not. Alt+n steps to the next match without replacing it.
            KeyCode::Char(c) if alt => {
                let mut find_only = false;
                if let Popup::Viewer { replace: Some(r), .. } = &mut self.popup {
                    match c.to_ascii_lowercase() {
                        // One key cycling three states: as typed →
                        // wildcard → regex. Two switches for one question
                        // would let both be on at once, which means nothing.
                        'r' => {
                            r.pattern = match r.pattern {
                                Pat::Plain => Pat::Wildcard,
                                Pat::Wildcard => Pat::Regex,
                                Pat::Regex => Pat::Plain,
                            }
                        }
                        'c' => r.case_sensitive = !r.case_sensitive,
                        'w' => r.word = !r.word,
                        'n' => find_only = true,
                        _ => {}
                    }
                }
                if find_only {
                    self.replace_bar_find_next();
                }
            }
            KeyCode::Backspace => {
                if let Popup::Viewer { replace: Some(r), .. } = &mut self.popup {
                    let f = if r.in_with { &mut r.with } else { &mut r.find };
                    f.pop();
                }
            }
            KeyCode::Char(c) if !ctrl => {
                if let Popup::Viewer { replace: Some(r), .. } = &mut self.popup {
                    let f = if r.in_with { &mut r.with } else { &mut r.find };
                    f.push(c);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The substitution the bar currently describes, or the reason it is not
    /// one yet — reported where it was typed rather than swallowed.
    pub(super) fn replace_bar_sub(&mut self) -> Option<cian_core::substitute::Substitution> {
        let Popup::Viewer { replace: Some(r), .. } = &self.popup else { return None };
        match cian_core::substitute::from_fields(
            &r.find,
            &r.with,
            r.pattern,
            r.case_sensitive,
            r.word,
        ) {
            Ok(s) => Some(s),
            Err(e) => {
                self.message = Some(e);
                None
            }
        }
    }

    /// "no matches", plus the one thing that is usually wrong when a regex
    /// finds nothing: `*` repeats the character before it. Someone who typed
    /// `crm*ne` looking for `crmaine` gets told what to type instead, rather
    /// than being left to conclude that replace is broken.
    pub(super) fn say_no_matches(&mut self) {
        let hint = match &self.popup {
            Popup::Viewer { replace: Some(r), .. } if r.pattern == Pat::Regex => {
                cian_core::substitute::star_hint(&r.find)
            }
            _ => None,
        };
        self.message = Some(match hint {
            Some(fixed) if self.lang == Lang::Ja => format!(
                "該当なし。正規表現の * は「直前の文字の繰り返し」です。任意の文字列なら {fixed}"
            ),
            Some(fixed) => format!(
                "no matches. in a regex `*` repeats the character before it; for any text, {fixed}"
            ),
            None => tr(self.lang, "no matches", "該当なし").into(),
        });
    }

    /// Alt+n — land on the next match without changing it.
    pub(super) fn replace_bar_find_next(&mut self) {
        let Some(sub) = self.replace_bar_sub() else { return };
        let Popup::Viewer { view, line, col, .. } = &self.popup else { return };
        let hits = cian_core::substitute::find(&sub, &view.lines, None);
        let (l, c) = (*line, *col);
        let next = hits
            .iter()
            .find(|h| h.line > l || (h.line == l && h.start > c))
            .or_else(|| hits.first())
            .cloned();
        match next {
            Some(h) => {
                if let Popup::Viewer { line, col, goal, .. } = &mut self.popup {
                    *line = h.line;
                    *col = h.start;
                    *goal = h.start;
                }
                self.scroll_viewer_to_cursor();
            }
            None => self.say_no_matches(),
        }
    }

    /// Enter (this one, then the next) and Shift+Enter (all of them).
    pub(super) fn replace_bar_run(&mut self, all: bool) {
        let Some(sub) = self.replace_bar_sub() else { return };
        let Popup::Viewer { view, line, col, .. } = &self.popup else { return };
        let hits = cian_core::substitute::find(&sub, &view.lines, None);
        if hits.is_empty() {
            self.say_no_matches();
            return;
        }
        if all {
            let n = hits.len();
            self.apply_substitution(&hits);
            self.message = Some(if self.lang == Lang::Ja {
                format!("{n} 件置換しました")
            } else {
                format!("replaced {n} occurrence(s)")
            });
            return;
        }
        // One at a time: the match at or after the cursor, then leave the
        // cursor on what replaced it so the next Enter carries on down the
        // file rather than starting over.
        let (l, c) = (*line, *col);
        let hit = hits
            .iter()
            .find(|h| h.line > l || (h.line == l && h.start >= c))
            .or_else(|| hits.first())
            .cloned();
        let Some(hit) = hit else { return };
        let to_len = hit.to.chars().count();
        let (hl, hs) = (hit.line, hit.start);
        self.apply_substitution(std::slice::from_ref(&hit));
        if let Popup::Viewer { line, col, goal, .. } = &mut self.popup {
            *line = hl;
            *col = hs + to_len;
            *goal = *col;
        }
        self.scroll_viewer_to_cursor();
        let left = hits.len() - 1;
        self.message = Some(if self.lang == Lang::Ja {
            format!("1 件置換（残り {left} 件、Enter で次へ）")
        } else {
            format!("replaced one. {left} left, Enter for the next")
        });
    }

    /// `:new` — an empty file to type into, with no name yet, docked in the
    /// pane you were looking at. `:w <name>` gives it one.
    ///
    /// It used to be what Shift+Tab did with nothing to step back into.
    /// Shift+Tab is the tab strip now, and a new file is a thing you ask for
    /// rather than something you arrive at by pressing a key twice.
    pub(crate) fn open_scratch_viewer(&mut self) {
        let mut view = cian_core::viewer::View::from_text(String::new(), 0, false);
        // **これから書くファイルは、改行で終わらせる。**
        //
        // 「末尾の改行は元のまま」は*ディスクから来たファイル*の規則で、
        // 新規には元が無い。無いものを根拠に「足さない」と決めると、
        // cian で作ったファイルだけ最後の行に改行が付かないことになる。
        // POSIX のテキストファイルも vim の既定もこちら側だ。
        view.trailing_eol = true;
        // One empty line rather than none: the cursor has to be somewhere, and
        // "a file with nothing in it" is a file with one blank line.
        if view.lines.is_empty() {
            view.lines.push(String::new());
        }
        self.popup = Popup::Viewer {
            title: tr(self.lang, "untitled", "無題").to_string(),
            // No path: `:w` asks for a name rather than writing somewhere it
            // was never told about.
            path: PathBuf::new(),
            // …and nothing on disk to have changed under it.
            stamp: None,
            view: Box::new(view),
            scroll: 0,
            line: 0,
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
            git_lines: Default::default(),
            markdown: false,
            preview: false,
            source: Vec::new(),
            md_styles: Vec::new(),
            md_map: Vec::new(),
            md_width: 0,
            md_gen: 0,
            md_seek: None,
            blame: Vec::new(),
            hl_lang: None,
            hl: Vec::new(),
            editable: true,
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
        self.full_clear = true;
        self.message = Some(
            tr(
                self.lang,
                // A scratch file in notepad style is already taking text, so
                // the half of this about `i` would be a lie there.
                if self.notepad_keys() {
                    "empty file. type away, Ctrl+S to save it somewhere"
                } else {
                    "empty file. i to type, :w <name> to save it somewhere"
                },
                if self.notepad_keys() {
                    "空のファイル。そのまま入力、Ctrl+S で保存"
                } else {
                    "空のファイル。i で入力、:w <名前> で保存"
                },
            )
            .into(),
        );
        // Docked where you were, like anything else opened from a listing.
        if self.focused != FocusedPane::Shell {
            self.viewer_dock = Some(self.focused);
        }
    }

    /// `:w <name>` — write this buffer to `name` and go on editing *it*.
    ///
    /// The name is taken relative to the pane you came from, because that is
    /// the folder you were looking at when you started typing.
    pub(crate) fn save_viewer_file_as(&mut self, name: &str) {
        // The folder you were looking at — the active pane's, then the last
        // file pane's. Never the process's own directory: that is wherever
        // cian happened to be started from, which is nobody's intention.
        let base = self
            .active_pane()
            .map(|p| p.cwd.clone())
            .or_else(|| self.last_file_pane_cwd())
            .unwrap_or_default();
        let want = crate::expand_path(name);
        let path = if want.is_absolute() { want } else { base.join(want) };
        if path.is_dir() {
            self.message = Some(if self.lang == Lang::Ja {
                format!("{} はフォルダです", path.display())
            } else {
                format!("{} is a folder", path.display())
            });
            return;
        }
        if let Some(parent) = path.parent() {
            if !parent.exists() {
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("そのようなディレクトリはありません: {}", parent.display())
        } else {
            format!("no such folder: {}", parent.display())
        });
                return;
            }
        }
        // Adopt the name first, then save through the ordinary path so the
        // encoding, the line ending and the BOM are written the way that one
        // writes them.
        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.to_string());
        if let Popup::Viewer { path: p, title: t, editable, .. } = &mut self.popup {
            *p = path.clone();
            *t = title;
            *editable = true;
        } else {
            return;
        }
        self.save_viewer_file();
        // A new file changes what the pane is showing.
        self.reload_both();
        self.note_recent_file(&path);
    }

    /// `:enc` — pick the encoding this file is decoded with. Only in source
    /// mode; the rendered preview owns `view.lines`.
    pub(crate) fn start_viewer_encoding_pick(&mut self) {
        if matches!(self.popup, Popup::Viewer { preview: true, .. }) {
            self.message =
                Some(tr(self.lang, ":preview shows the source first", "先に :preview でソース表示に").into());
            return;
        }
        if !matches!(self.popup, Popup::Viewer { .. }) {
            return;
        }
        let cur = if let Popup::Viewer { view, .. } = &self.popup {
            cian_core::viewer::TextEncoding::ALL
                .iter()
                .position(|enc| *enc == view.encoding)
                .unwrap_or(0)
        } else {
            0
        };
        let viewer = std::mem::replace(&mut self.popup, Popup::None);
        self.popup =
            Popup::EncodingPicker { cursor: cur, target: EncTarget::Viewer(Box::new(viewer)) };
    }

    /// `:edit` from the viewer — hand the file to `$VISUAL` / `$EDITOR`.
    pub(crate) fn edit_viewer_file_externally(&mut self) {
        if !matches!(self.popup, Popup::Viewer { .. }) {
            return;
        }
        self.edit_viewed_file();
        self.popup = Popup::None;
    }

    /// `m` in the viewer: write the document's mermaid blocks into a self-
    /// contained HTML page and open it in the OS default browser, so the actual
    /// diagram is rendered (the terminal only shows the readable flow). Uses a
    /// local `mermaid.min.js` (config dir / beside the exe) when present so it
    /// works offline; otherwise the CDN, so it just works when online.
    pub(crate) fn open_mermaid_in_browser(&mut self) {
        let Popup::Viewer { source, .. } = &self.popup else { return };
        let blocks = cian_core::mermaid::extract_blocks(source);
        if blocks.is_empty() {
            self.message = Some(tr(self.lang, "no mermaid blocks here", "mermaid ブロックがありません").into());
            return;
        }
        let dir = std::env::temp_dir().join("cian-mermaid");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.message = Some(if self.lang == Lang::Ja {
                format!("作業用のフォルダを作成できません: {e}")
            } else {
                format!("cannot create temp dir: {e}")
            });
            return;
        }
        // Prefer a local mermaid.min.js (offline); copy it next to the page.
        let local = cian_lua::config_read_path("mermaid.min.js").filter(|p| p.exists());
        let script = match &local {
            Some(js) => {
                let _ = std::fs::copy(js, dir.join("mermaid.min.js"));
                "<script src=\"mermaid.min.js\"></script>\n<script>mermaid.initialize({startOnLoad:true});</script>"
                    .to_string()
            }
            None => "<script type=\"module\">import mermaid from \"https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs\";mermaid.initialize({startOnLoad:true});</script>".to_string(),
        };
        let html = cian_core::mermaid::page(&blocks, &script);
        let page = dir.join("diagram.html");
        if let Err(e) = std::fs::write(&page, html) {
            self.message = Some(if self.lang == Lang::Ja {
                format!("ページを書き出せません: {e}")
            } else {
                format!("cannot write page: {e}")
            });
            return;
        }
        match os_open(&page) {
            Ok(()) => {
                let how = if local.is_some() { "offline" } else { "via CDN" };
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("mermaid を {} 件ブラウザで開きました（{how}）", blocks.len())
        } else {
            format!("opened {} mermaid block(s) in the browser ({how})", blocks.len())
        });
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("開けません: {e}")
            } else {
                format!("open failed: {e}")
            }),
        }
    }
}
