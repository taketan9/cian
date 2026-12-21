//! 保存・取り消し・クリップボード・貼り付け・Markdown のプレビューを扱う。

use super::*;

impl App {
    /// Write the edited buffer back to disk in the file's own encoding.
    pub(crate) fn save_viewer_file(&mut self) {
        self.save_viewer_file_forced(false)
    }

    /// The same, with `force` meaning "yes, even though it changed".
    ///
    /// **A save used to write regardless.** Everything about *how* to write
    /// was carried faithfully — the encoding, the byte-order mark, the line
    /// endings — and nothing asked whether the thing about to be written over
    /// was still the thing that had been read. Two people editing one file on
    /// a shared drive both saved, and the second erased the first without a
    /// word, because nothing had looked.
    ///
    /// Refused rather than merged: cian is not a merge tool, and guessing on
    /// top of somebody else's writing is worse than stopping. `:w!` is how to
    /// mean it anyway, which is the spelling the hands here already know.
    pub(crate) fn save_viewer_file_forced(&mut self, force: bool) {
        if !force {
            let clash = match &self.popup {
                Popup::Viewer { path, stamp: Some(st), .. } if !path.as_os_str().is_empty() => {
                    cian_core::stamp::changed(path, st).then(|| {
                        cian_core::stamp::describe(path, st)
                    })
                }
                _ => None,
            };
            if let Some(said) = clash {
                self.message = Some(match self.lang {
                    Lang::Ja => format!("{said}。上書きするなら :w!"),
                    _ => format!("{said}. :w! to overwrite anyway"),
                });
                return;
            }
        }
        self.write_viewer_file()
    }

    pub(super) fn write_viewer_file(&mut self) {
        let (path, bytes) = if let Popup::Viewer { path, view, .. } = &self.popup {
            if view.kind == cian_core::viewer::ViewKind::Binary {
                // Hex edits write the raw bytes back — after keeping a `.bak`
                // of the original, because a binary has no undo once written.
                let bak = path.with_extension(format!(
                    "{}bak",
                    path.extension().map(|e| format!("{}.", e.to_string_lossy())).unwrap_or_default()
                ));
                if let Err(e) = std::fs::copy(path, &bak) {
                    self.message = Some(if self.lang == Lang::Ja {
                        format!("控えを作れないので保存しません: {e}")
                    } else {
                        format!("backup failed, not saving: {e}")
                    });
                    return;
                }
                (path.clone(), view.raw_bytes().to_vec())
            } else {
                // Written back with the line ending the file arrived with:
                // opening a CRLF file to read it must not quietly convert it.
                //
                // **末尾の改行も「元のまま」。** ここは `+ sep` で必ず足して
                // いて、改行で終わっていないファイルを開いて保存しただけで
                // 1バイト増えていた。ウィンドウ版（`grepedit::write_text`）は元の
                // ままなので、同じファイルを2つの前端で保存すると結果が違った
                // （「元のまま」に揃える）。vim の
                // 既定は足すほうだが、**見ただけのファイルが git の差分に出る**
                // ほうが会社では高くつく。
                let sep = view.eol.as_str();
                let mut text = view.lines.join(sep);
                if view.trailing_eol {
                    text.push_str(sep);
                }
                let mut bytes = Vec::new();
                // …and with the byte-order mark it arrived with. Dropping one
                // is a real edit to the file — it is exactly what `:nobom`
                // exists to do on purpose — so a save must not do it by
                // accident.
                if view.bom {
                    bytes.extend_from_slice(match view.encoding {
                        cian_core::viewer::TextEncoding::Utf8 => &[0xEF, 0xBB, 0xBF][..],
                        cian_core::viewer::TextEncoding::Utf16Le => &[0xFF, 0xFE][..],
                        cian_core::viewer::TextEncoding::Utf16Be => &[0xFE, 0xFF][..],
                        cian_core::viewer::TextEncoding::ShiftJis => &[][..],
                    });
                }
                let lost = view.encoding.cannot_hold(&text);
                if !lost.is_empty() {
                    // Not `&#128512;` in the file and "saved" on the screen.
                    self.message = Some(if self.lang == Lang::Ja {
                        format!(
                            "保存しません。Shift_JIS に {} がありません",
                            lost.iter().collect::<String>()
                        )
                    } else {
                        format!(
                            "not saved: Shift_JIS has no {}",
                            lost.iter().collect::<String>()
                        )
                    });
                    return;
                }
                bytes.extend_from_slice(&view.encoding.encode(&text));
                (path.clone(), bytes)
            }
        } else {
            return;
        };
        match std::fs::write(&path, bytes) {
            Ok(()) => {
                // A member opened from inside an archive is a temp file; the
                // save the user asked for is into the archive.
                if let Some(err) = self.write_back_to_archive(&path) {
                    self.message = Some(err);
                    return;
                }
                let fresh = cian_core::stamp::of(&path);
                if let Popup::Viewer { dirty, source, view, stamp, .. } = &mut self.popup {
                    *dirty = false;
                    // Keep the preview's source copy in step with what's on disk.
                    *source = view.lines.clone();
                    // …and the stamp, so the next save compares against what
                    // we just wrote rather than against what we opened.
                    *stamp = fresh;
                }
                self.message = Some(match self.arc_edits.get(&path) {
                    Some((a, m)) if self.lang == Lang::Ja => format!(
                        "{} の中に保存しました: {m}",
                        a.file_name().map(|s| s.to_string_lossy()).unwrap_or_default()
                    ),
                    Some((a, m)) => format!(
                        "saved into {}: {m}",
                        a.file_name().map(|s| s.to_string_lossy()).unwrap_or_default()
                    ),
                    None => format!("saved: {}", path.display()),
                });
                if let Some(t) = self.active_file_tabs_mut() {
                    let _ = t.active_mut().reload();
                }
                // If this file was opened from a remote pane, push the edit back.
                self.reupload_remote(&path);
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("保存できません: {}", e)
            } else {
                format!("save failed: {}", e)
            }),
        }
    }

    /// Close whatever is open, jump the active pane to `path`'s folder, and put
    /// the cursor on it. Shared by the viewer and image preview's Shift+Enter.
    pub(crate) fn reveal_path_in_pane(&mut self, path: &std::path::Path) {
        let Some(dir) = path.parent().map(|p| p.to_path_buf()) else { return };
        self.popup = Popup::None;
        self.find_return = None;
        self.stop_find();
        if let Some(p) = self.active_pane_mut() {
            if p.jump_to(dir).is_ok() {
                if let Some(i) = p.entries.iter().position(|e| e.path == path) {
                    p.cursor = i;
                }
            }
        }
        self.message = Some(format!("→ {}", path.display()));
    }

    /// Ctrl+n / Ctrl+N in the viewer: preview the next/previous grep hit
    /// directly, keeping the stashed results in step. A no-op unless the viewer
    /// was opened from a grep result.
    pub(crate) fn viewer_grep_step(&mut self, forward: bool) {
        let hit = {
            let Some(back) = self.find_return.as_mut() else {
                self.message = Some(tr(self.lang, "not viewing a grep hit", "grep の該当箇所を表示していません").into());
                return;
            };
            let Popup::FindResults { hits, cursor, .. } = back.as_mut() else { return };
            let n = hits.len();
            if n == 0 {
                return;
            }
            // Step to the next/previous hit that has a line (a content match).
            let mut idx = *cursor;
            let mut found = None;
            for _ in 0..n {
                idx = if forward { (idx + 1) % n } else { (idx + n - 1) % n };
                if hits[idx].line.is_some() {
                    found = Some(idx);
                    break;
                }
            }
            match found {
                Some(i) => {
                    *cursor = i;
                    hits[i].clone()
                }
                None => return,
            }
        };
        if let Some((lineno, _)) = &hit.line {
            let name = hit
                .path
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| hit.rel.display().to_string());
            // open_viewer_at replaces the popup but leaves `find_return` intact.
            self.open_viewer_at(&hit.path, &name, lineno.saturating_sub(1));
            self.message = Some(if self.lang == Lang::Ja {
                format!("{}  （Ctrl+n/N で次と前、Esc で一覧）", hit.rel.display())
            } else {
                format!("{}  (Ctrl+n/N next/prev · Esc list)", hit.rel.display())
            });
        }
    }

    /// Ctrl+Z / Ctrl+Y — the same two steps `u` and `Ctrl+R` take, under the
    /// names the rest of the world uses for them. Both work while reading,
    /// while editing and over a selection, because "put that back" is not a
    /// thing anyone wants to change modes for.
    pub(crate) fn viewer_undo(&mut self) {
        self.viewer_history_step(true);
    }

    pub(crate) fn viewer_redo(&mut self) {
        self.viewer_history_step(false);
    }

    pub(super) fn viewer_history_step(&mut self, back: bool) {
        let mut moved = false;
        if let Popup::Viewer {
            view, undo, redo, line, col, goal, dirty, hl, visual, editable: true, ..
        } = &mut self.popup
        {
            if view.kind == cian_core::viewer::ViewKind::Text {
                let step = if back { undo_step } else { redo_step };
                moved = step(undo, redo, &mut view.lines, line, col, goal, dirty);
                if moved {
                    // The buffer changed shape under it: the highlight is
                    // stale and a selection describes lines that may be gone.
                    hl.clear();
                    *visual = None;
                }
            }
        }
        self.scroll_viewer_to_cursor();
        if !moved {
            self.message = Some(if back {
                tr(self.lang, "already at oldest change", "これ以上戻れません")
            } else {
                tr(self.lang, "already at newest change", "これ以上進めません")
            }
            .into());
        }
    }

    /// Ctrl+C / Ctrl+X over the file. With a selection they take it; without
    /// one they take the line the cursor is on, which is what every editor
    /// with these keys does and what makes them usable without first
    /// selecting anything.
    pub(crate) fn viewer_clip_copy(&mut self, cut: bool) {
        if cut && !matches!(self.popup, Popup::Viewer { editable: true, .. }) {
            self.message =
                Some(tr(self.lang, "this file cannot be edited", "このファイルは編集できません").into());
            return;
        }
        // No selection: make one over this line, so copy and cut both have
        // something to act on and the highlight shows what was taken.
        let made = if matches!(self.popup, Popup::Viewer { visual: None, .. }) {
            if let Popup::Viewer { visual, anchor, line, .. } = &mut self.popup {
                *anchor = (*line, 0);
                *visual = Some(ViewVisual::Line);
            }
            true
        } else {
            false
        };
        // A copy ends the visual gesture, which for a cut is one step too
        // early: the delete that follows is the half that needs it.
        let held = match &self.popup {
            Popup::Viewer { visual, .. } => *visual,
            _ => None,
        };
        self.copy_viewer_selection();
        if cut {
            if let Popup::Viewer { visual, .. } = &mut self.popup {
                *visual = held;
            }
            // Notepad's char-wise selection is half-open, and `d` is not — so
            // the cut takes its own exclusive delete, the same one that runs
            // when a keystroke replaces a selection. Otherwise Ctrl+X removed
            // one character more than Ctrl+C had just copied.
            if self.notepad_keys()
                && matches!(self.popup, Popup::Viewer { visual: Some(ViewVisual::Char), .. })
            {
                self.delete_viewer_selection();
                return;
            }
            // `d` over the selection: that delete knows about line-, char- and
            // block-wise selections, and about the undo step each of them owes.
            //
            // Handed to the operator directly, not fed back into the top of the
            // dispatcher. Going in at the top meant going past the layers above
            // it — including the one that gives every key to the editor while
            // it is taking text — so a Ctrl+X pressed in insert mode came back
            // round as a plain `d` and was *typed into the file*. The copy
            // happened, the cut never did, and the file grew a letter. The `d`
            // is an implementation detail of the cut; it has no business being
            // re-read as input.
            let _ = self.viewer_edit_operator(KeyEvent::new(
                KeyCode::Char('d'),
                KeyModifiers::NONE,
            ));
        } else if made {
            // A copy leaves the file as it was, so the selection it borrowed
            // goes away again.
            if let Popup::Viewer { visual, .. } = &mut self.popup {
                *visual = None;
            }
        }
    }

    pub(crate) fn copy_viewer_selection(&mut self) {
        let notepad = self.notepad_keys();
        let text = if let Popup::Viewer { view, line, col, visual, anchor, .. } = &self.popup {
            let lines = &view.lines;
            let n = lines.len();
            if n == 0 {
                String::new()
            } else {
                match visual {
                    // No selection: copy the whole file, as before.
                    None => lines.join("\n"),
                    // With the trailing newline, because whole lines were
                    // taken: it is what tells a paste to put them back as
                    // whole lines, and what every other program expects of a
                    // line copied to the clipboard.
                    Some(ViewVisual::Line) => {
                        let (a, b) = (anchor.0.min(*line), anchor.0.max(*line).min(n - 1));
                        lines[a..=b].join("\n") + "\n"
                    }
                    Some(ViewVisual::Char) => {
                        // Order the two endpoints, then take an inclusive
                        // char-wise span across the lines between them.
                        let (s, e) = order_pos((anchor.0, anchor.1), (*line, *col));
                        // …except that notepad's far end is one *past* the
                        // last selected character, where vi's is the last one
                        // itself. Stepped back so a copy takes exactly what
                        // was highlighted. See `delete_viewer_selection`.
                        match if notepad { back_one_char(lines, s, e) } else { Some(e) } {
                            Some(e) => viewer_charwise(lines, s, e),
                            None => String::new(),
                        }
                    }
                    // Through the block itself, so a copy takes exactly what
                    // the highlight showed and `d` would have cut — this used
                    // to count characters while they counted columns.
                    Some(ViewVisual::Block) => {
                        let b = cian_core::textops::Block::between(lines, *anchor, (*line, *col));
                        cian_core::textops::block_text(lines, b).join("\n")
                    }
                }
            }
        } else {
            return;
        };
        if text.is_empty() {
            self.message = Some(tr(self.lang, "nothing to copy", "コピーする対象がありません").into());
            return;
        }
        self.set_yank(text);
        self.message = Some(self.copied_message());
        // A copy ends the visual gesture; leave the viewer open.
        if let Popup::Viewer { visual, .. } = &mut self.popup {
            *visual = None;
        }
    }

    /// Toggle the rendered Markdown preview.
    ///
    /// The preview is a *full* viewer — cursor, visual selection, `/` search
    /// and the mouse all work over the rendered document — so this only flips
    /// the flag and resets the cursor; the render swaps `view.lines` in and
    /// out around it.
    pub(crate) fn toggle_markdown_preview(&mut self) {
        let mut is_md = false;
        if let Popup::Viewer {
            preview, markdown: true, line, col, scroll, visual, md_map, md_seek, ..
        } = &mut self.popup
        {
            is_md = true;
            // Where you were, in the file's own line numbers — the one thing
            // both sides agree on. Going back to the source that is the
            // answer; going into the preview it is a wish, granted by the
            // render once it has built the map between the two.
            let src = crate::render::src_line(md_map, *line);
            *preview = !*preview;
            let on = *preview;
            (*col, *visual) = (0, None);
            if on {
                *md_seek = Some(src);
            } else {
                *line = src;
                *scroll = src.saturating_sub(scroll_margin(*scroll, src));
            }
            self.message = Some(if on {
                tr(self.lang, "markdown: preview", "Markdown: プレビュー").into()
            } else {
                tr(self.lang, "markdown: source", "Markdown: ソース").into()
            });
        }
        if !is_md {
            self.message = Some(tr(self.lang,
                "not a Markdown file. there is nothing to preview",
                "Markdown ではないのでプレビューはありません").into());
        }
    }

    /// `p` / `P`: put the clipboard into the buffer, after the cursor or
    /// before it.
    ///
    /// Text that ends in a newline came from whole lines, so it goes back as
    /// whole lines — below the cursor for `p`, above it for `P`. That is vi's
    /// distinction, and the one that makes "copy these three lines, paste them
    /// there" land where meant rather than in the middle of a word.
    /// "copied", and — only when there is a clipboard that *refused* it — what
    /// that means. A machine with no clipboard service at all (a headless
    /// box, a bare SSH session) is not having a problem: `p` pastes from
    /// cian's own copy there and always has.
    pub(super) fn copied_message(&self) -> String {
        if self.yank_on_clipboard || self.clipboard.is_none() {
            return tr(self.lang, "copied", "コピーしました").into();
        }
        tr(
            self.lang,
            "copied. the system clipboard refused it, so p pastes it from here",
            "コピーしました。システムのクリップボードには入りませんでしたが p で貼れます",
        )
        .into()
    }

    /// Remember `text` as what was last copied, and offer it to the system
    /// clipboard. Whether the clipboard took it is remembered too — see
    /// `yank_on_clipboard`.
    pub(crate) fn set_yank(&mut self, text: String) {
        self.yank_on_clipboard = match self.clipboard.as_mut() {
            Some(cb) => cb.set_text(text.clone()).is_ok(),
            None => false,
        };
        self.yank = Some(text);
    }

    pub(crate) fn paste_into_viewer(&mut self, before: bool) {
        // The system clipboard first, so something copied in another program
        // pastes here; cian's own yank when there is none, so copy-and-paste
        // within a file still works where no clipboard service exists.
        //
        // …unless the clipboard refused what was last copied here, in which
        // case it is holding something older and cian's own copy is the one
        // that was asked for.
        let from_os = self
            .clipboard_text()
            .filter(|t| !t.is_empty())
            .filter(|_| self.yank_on_clipboard || self.yank.is_none());
        let Some(text) = from_os.or_else(|| self.yank.clone()) else {
            self.message = Some(tr(self.lang,
                "nothing has been copied yet",
                "まだ何もコピーしていません").into());
            return;
        };
        self.put_text_in_viewer(&text, before);
    }

    /// Put `text` into the file at the cursor, as `p` / `P` would.
    ///
    /// Also where a terminal paste lands (Cmd/Ctrl+V): it arrives as one event
    /// carrying the whole text, and going through here means one edit and one
    /// repaint rather than the text being typed in a character at a time.
    pub(crate) fn put_text_in_viewer(&mut self, text: &str, before: bool) {
        let text = text.replace("\r\n", "\n");
        // Whole lines or a run of characters? `p` on a copied *line* puts it on
        // its own line, which is the distinction that makes vi's paste land
        // where meant. In the editor there is no such question: the caret is
        // what everything is relative to, and a trailing newline is a line
        // break to type, not an instruction to push whole lines above.
        let editing = matches!(self.popup, Popup::Viewer { editing: true, .. });
        let linewise = !editing && text.ends_with('\n');
        let parts: Vec<String> = if linewise {
            text.trim_end_matches('\n').split('\n').map(str::to_string).collect()
        } else {
            text.split('\n').map(str::to_string).collect()
        };
        // Not into a binary file. What is on screen there is a hex *rendering*
        // of the bytes, not the bytes; text pushed into it would be saved as
        // whatever that rendering parses back to. Hex editing is overwrite-
        // only for the same reason — the size must not change.
        if matches!(&self.popup, Popup::Viewer { view, .. } if view.kind == cian_core::viewer::ViewKind::Binary)
        {
            self.message = Some(
                tr(
                    self.lang,
                    "a binary file takes hex edits, not pasted text",
                    "バイナリファイルには貼り付けできません（16進で上書き編集）",
                )
                .into(),
            );
            return;
        }
        let mut n = 0usize;
        if let Popup::Viewer { view, undo, redo, dirty, hl, line, col, goal, .. } = &mut self.popup {
            push_viewer_undo(undo, redo, &view.lines, *line, *col);
            if view.lines.is_empty() {
                view.lines.push(String::new());
            }
            // A file with nothing in it has no line to paste *after*: the text
            // becomes the file, rather than landing under a blank first line.
            let blank_file = view.lines.len() == 1 && view.lines[0].is_empty();
            let at = (*line).min(view.lines.len() - 1);
            if linewise {
                let put = if before || blank_file { at } else { at + 1 };
                for (i, p) in parts.iter().enumerate() {
                    view.lines.insert(put + i, p.clone());
                }
                if blank_file {
                    view.lines.pop(); // the line that was standing in for nothing
                }
                *line = put;
                *col = 0;
                *goal = 0;
            } else {
                let chars: Vec<char> = view.lines[at].chars().collect();
                // `p` goes after the character the cursor is on; `P` at it.
                let cut = (*col + usize::from(!before && !chars.is_empty())).min(chars.len());
                let head: String = chars[..cut].iter().collect();
                let tail: String = chars[cut..].iter().collect();
                if parts.len() == 1 {
                    view.lines[at] = format!("{head}{}{tail}", parts[0]);
                    *col = cut + parts[0].chars().count();
                } else {
                    view.lines[at] = format!("{head}{}", parts[0]);
                    for (i, p) in parts[1..].iter().enumerate() {
                        view.lines.insert(at + 1 + i, p.clone());
                    }
                    let last = at + parts.len() - 1;
                    let end = view.lines[last].chars().count();
                    view.lines[last].push_str(&tail);
                    *line = last;
                    *col = end;
                }
                *goal = *col;
            }
            n = parts.len();
            *dirty = true;
            hl.clear();
        }
        self.message = Some(if self.lang == Lang::Ja {
            format!("{n} 行を貼り付けました")
        } else {
            format!("pasted {n} line(s)")
        });
    }
}
