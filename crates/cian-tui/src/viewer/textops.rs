//! 文字コードの選び直し・折りたたみ・シェルのフィルタ・置換（:s）を扱う。

use super::*;

impl App {
    /// Apply (or cancel, with `None`) an encoding-picker choice to whatever it
    /// targeted, then close it — restoring a stashed viewer when it came from F3.
    pub(crate) fn finish_encoding_pick(&mut self, chosen: Option<cian_core::viewer::TextEncoding>) {
        let target = match std::mem::replace(&mut self.popup, Popup::None) {
            Popup::EncodingPicker { target, .. } => target,
            other => {
                self.popup = other;
                return;
            }
        };
        match target {
            EncTarget::Shell => {
                if let Some(enc) = chosen {
                    if let Some(s) = self.shell.active_session() {
                        s.set_encoding(enc);
                        self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("シェルの文字コード: {}", enc.label())
        } else {
            format!("shell encoding: {}", enc.label())
        });
                    }
                }
            }
            EncTarget::Viewer(mut viewer) => {
                if let Some(enc) = chosen {
                    if let Popup::Viewer { view, visual, source, hl, .. } = viewer.as_mut() {
                        view.redecode(enc);
                        // Keep the preview's source in step with the new decode,
                        // and drop the highlight cache so it recomputes.
                        *source = view.lines.clone();
                        hl.clear();
                        *visual = None;
                        self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("文字コード: {}", enc.label())
        } else {
            format!("encoding: {}", enc.label())
        });
                    }
                }
                self.popup = *viewer;
            }
            EncTarget::Diff(mut diff) => {
                if let (Some(enc), Popup::Diff { left_path, right_path, result, folded, encoding, scroll, .. }) =
                    (chosen, diff.as_mut())
                {
                    match cian_core::diff::diff_files_with_encoding(left_path, right_path, enc) {
                        Ok(d) => {
                            *folded = cian_core::diff::fold(&d.rows, cian_core::diff::CONTEXT);
                            *result = d;
                            *encoding = enc;
                            *scroll = 0;
                            self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("文字コード: {}", enc.label())
        } else {
            format!("encoding: {}", enc.label())
        });
                        }
                        Err(e) => self.message = Some(if self.lang == Lang::Ja {
                            format!("差分を取り直せません: {}", e)
                        } else {
                            format!("re-diff failed: {}", e)
                        }),
                    }
                }
                self.popup = *diff;
            }
        }
    }

    /// Shift+Enter in the viewer: close it and move the active pane to the
    /// viewed file's directory, cursor on the file.
    pub(crate) fn viewer_reveal_in_pane(&mut self) {
        let path = if let Popup::Viewer { path, .. } = &self.popup {
            path.clone()
        } else {
            return;
        };
        self.reveal_path_in_pane(&path);
    }

    /// Open or close a fold. `at` names the heading line; `None` means the one
    /// the cursor is on or, failing that, the heading it sits under — so `za`
    /// in the middle of a function closes that function.
    pub(crate) fn toggle_viewer_fold(&mut self, at: Option<usize>) {
        let mut nothing = true;
        if let Popup::Viewer { shape, view, line, col, goal, visual, .. } = &mut self.popup {
            let total = view.lines.len();
            if let Some(sh) = shape.as_deref_mut() {
                let head = at
                    .or_else(|| sh.items.iter().rev().find(|i| i.line <= *line).map(|i| i.line))
                    .filter(|h| sh.extent_at(*h, total).is_some());
                if let Some(head) = head {
                    nothing = false;
                    if !sh.folds.remove(&head) {
                        sh.folds.insert(head);
                        // The cursor cannot stay inside something it can no
                        // longer see; it lands on the heading that closed.
                        if *line > head {
                            *line = head;
                            *col = 0;
                            *goal = 0;
                            *visual = None;
                        }
                    }
                }
            }
        }
        if nothing {
            self.message = Some(tr(self.lang, "nothing to fold here", "ここには折りたためるものがありません").into());
        }
    }

    /// `zR` / `zM`: open every fold, or close every one that has anything in it.
    pub(crate) fn fold_all(&mut self, close: bool) {
        let mut n = 0usize;
        if let Popup::Viewer { shape, view, line, col, goal, visual, .. } = &mut self.popup {
            let total = view.lines.len();
            let Some(sh) = shape.as_deref_mut() else { return };
            sh.folds.clear();
            if close {
                let heads: Vec<usize> = sh
                    .items
                    .iter()
                    .map(|i| i.line)
                    .filter(|l| sh.extent_at(*l, total).is_some())
                    .collect();
                n = heads.len();
                sh.folds.extend(heads);
                if let Some(h) = sh.enclosing_fold(*line, total) {
                    *line = h;
                    *col = 0;
                    *goal = 0;
                    *visual = None;
                }
            }
        }
        self.message = Some(if close {
            format!("{n} fold(s) closed")
        } else {
            tr(self.lang, "all folds open", "折りたたみを全部展開").into()
        });
    }

    /// `:%!cmd` — hand a stretch of the file to a program and take what it
    /// gives back.
    ///
    /// **The bytes go out in the file's own encoding and come back read the
    /// same way.** A Shift_JIS file handed to `sort` on a Windows machine has
    /// to arrive as Shift_JIS: the tools there expect their code page, and
    /// re-encoding on the way in would hand them mojibake to sort. UTF-16 is
    /// the one exception — almost nothing reads it on stdin — so those go out
    /// as UTF-8 and are read back as UTF-8.
    ///
    /// **A command that fails changes nothing.** Its exit code is what says
    /// so, and its complaint goes to the status line; an empty stdout from a
    /// failed command would otherwise empty the file, which is the one way a
    /// filter can lose work that cannot be told apart from "it worked".
    ///
    /// The shell is the one the panel below uses, so a pipe typed here does
    /// what the same pipe does down there.
    pub(crate) fn filter_through_shell(&mut self, scope: FilterScope, line: &str) {
        if matches!(self.popup, Popup::Viewer { editable: false, .. }) {
            self.message = Some(
                tr(self.lang, "this one is read-only", "これは読み取り専用です").into(),
            );
            return;
        }
        // Which lines, and the bytes to send.
        let Popup::Viewer { view, line: at, anchor, visual, .. } = &self.popup else { return };
        let total = view.lines.len();
        if total == 0 {
            return;
        }
        let range = match scope {
            FilterScope::All => (0, total - 1),
            FilterScope::Line => (*at, *at),
            FilterScope::Selection => {
                if visual.is_none() {
                    self.message = Some(
                        tr(self.lang, "nothing is selected. v or V first", "選択がありません。先に v か V").into(),
                    );
                    return;
                }
                (anchor.0.min(*at), anchor.0.max(*at).min(total - 1))
            }
        };
        let text = view.lines[range.0..=range.1].join("\n") + "\n";
        // UTF-16 is the exception: nothing reads it on a pipe.
        let enc = match view.encoding {
            cian_core::viewer::TextEncoding::Utf16Le | cian_core::viewer::TextEncoding::Utf16Be => {
                cian_core::viewer::TextEncoding::Utf8
            }
            other => other,
        };
        let input = enc.encode(&text);

        let shell = cian_pty::split_command(
            &self.config.options.shell.clone().unwrap_or_else(cian_pty::default_shell),
        );
        let cwd = self.shell_cwd();
        let done = match cian_core::proc::shell_filter(&shell, line, &input, &cwd) {
            Ok(d) => d,
            Err(e) => {
                self.message = Some(format!("{line}: {e}"));
                return;
            }
        };
        if done.code != 0 {
            // The file is untouched, and the reason is the command's own.
            let why = if done.err.is_empty() {
                format!("exit {}", done.code)
            } else {
                done.err.lines().next().unwrap_or_default().to_string()
            };
            self.message = Some(filter_failure(line, &why, self.lang == Lang::Ja));
            return;
        }
        let out = enc.decode(&done.out);
        let mut new_lines: Vec<String> = out.split('\n').map(str::to_string).collect();
        // A command's output ends in a newline; that is the end of the last
        // line, not an empty line after it.
        if new_lines.last().is_some_and(|l| l.is_empty()) {
            new_lines.pop();
        }
        self.replace_viewer_lines(range, new_lines, line);
    }

    /// Put `new_lines` where `range` was, as one undo step.
    pub(super) fn replace_viewer_lines(&mut self, range: (usize, usize), new_lines: Vec<String>, verb: &str) {
        let now = match &mut self.popup {
            Popup::Viewer { view, undo, redo, dirty, hl, line, visual, .. } => {
                push_viewer_undo(undo, redo, &view.lines, *line, 0);
                let mut out = view.lines[..range.0].to_vec();
                let n = new_lines.len();
                out.extend(new_lines);
                out.extend_from_slice(&view.lines[range.1 + 1..]);
                view.lines = out;
                *line = (*line).min(view.lines.len().saturating_sub(1));
                *visual = None;
                *dirty = true;
                hl.clear();
                n
            }
            _ => return,
        };
        let took = range.1 - range.0 + 1;
        self.message = Some(if self.lang == Lang::Ja {
            format!("{verb}: {took} 行 → {now} 行")
        } else {
            format!("{verb}: {took} line(s) → {now}")
        });
    }

    /// Run a `:s/old/new/flags` typed at the viewer's replace prompt.
    /// Run a `:s/old/new/flags` typed at the viewer's replace prompt.
    ///
    /// Without `c` every replacement lands at once, as one undo step. With
    /// `c` the hits are walked one at a time — see [`Self::sub_walk_key`].
    /// A visual selection limits the range, which is how "just this block"
    /// is expressed without a separate syntax.
    pub(crate) fn run_substitute(&mut self, cmd: &str) {
        let cmd = cmd.trim();
        if cmd.is_empty() {
            return;
        }
        // vi's filter: a stretch of the file handed to a program, and replaced
        // by what it says back. Three ranges, the ones a hand types.
        if let Some((scope, line)) = split_filter(cmd) {
            self.filter_through_shell(scope, line);
            return;
        }
        // The same prompt carries the line-ending conversions: they are the
        // other thing people open replace for, and `s/\r//` cannot express
        // them (the viewer's lines never hold the ending).
        let eol = match cmd {
            "lf" => Some(cian_core::viewer::Eol::Lf),
            "crlf" => Some(cian_core::viewer::Eol::Crlf),
            "cr" => Some(cian_core::viewer::Eol::Cr),
            _ => None,
        };
        // The line-transform verbs. Each acts on a v/V selection when there is
        // one, else the whole buffer, and lands as one undo step.
        let words: Vec<&str> = cmd.split_whitespace().collect();
        let arg_usize = |i: usize, d: usize| words.get(i).and_then(|w| w.parse().ok()).unwrap_or(d);
        use cian_core::textops as tx;
        let transform: Option<LineTransform> = match words.first().copied() {
            Some("sort") => Some(Box::new(|l: &[String]| tx::sort(l, false))),
            Some("rsort") => Some(Box::new(|l: &[String]| tx::sort(l, true))),
            Some("uniq") => Some(Box::new(tx::uniq)),
            Some("han") => Some(Box::new(|l: &[String]| {
                l.iter().map(|s| tx::to_halfwidth(s)).collect()
            })),
            Some("zen") => Some(Box::new(|l: &[String]| {
                l.iter().map(|s| tx::to_fullwidth(s)).collect()
            })),
            // `expand` converts the indent only, which is what protects the
            // tabs inside a tab-separated file. `expand all` is the other
            // thing people want, and has to be asked for by name because it
            // destroys those separators.
            Some("expand") => {
                let all = words.get(1) == Some(&"all");
                let w = arg_usize(if all { 2 } else { 1 }, cian_core::viewer::tab_width());
                Some(Box::new(move |l: &[String]| {
                    if all {
                        tx::expand_all_tabs(l, w)
                    } else {
                        tx::expand_tabs(l, w)
                    }
                }))
            }
            Some("unexpand") => {
                let w = arg_usize(1, cian_core::viewer::tab_width());
                Some(Box::new(move |l: &[String]| tx::unexpand_tabs(l, w)))
            }
            Some("reindent") => {
                let w = arg_usize(1, 2);
                Some(Box::new(move |l: &[String]| tx::reindent(l, w)))
            }
            _ => None,
        };
        if let Some(f) = transform {
            self.apply_line_transform(&f, words[0]);
            return;
        }
        // vi's own file commands. They exist here because Ctrl+S is not a key
        // every terminal is willing to hand over — iTerm2 keeps Ctrl+F for its
        // find bar and macOS takes Ctrl+Q for zoom — and a viewer you can edit
        // but cannot save is worse than one you cannot edit.
        match words.first().copied().unwrap_or("") {
            // `:w!` — write it even though it changed underneath. Only the
            // bang differs, so it is parsed here rather than as its own verb.
            "w!" | "write!" | "wq!" | "x!" => {
                self.save_viewer_file_forced(true);
                if matches!(words.first().copied(), Some("wq!") | Some("x!")) {
                    self.close_viewer_file();
                }
                return;
            }
            "w" | "write" | "saveas" | "wa" => {
                // `:w <name>` writes it there and adopts the name — which is
                // how a file that started empty gets one.
                let rest = words[1..].join(" ");
                if !rest.is_empty() {
                    self.save_viewer_file_as(&rest);
                    return;
                }
                if matches!(&self.popup, Popup::Viewer { path, .. } if path.as_os_str().is_empty()) {
                    self.message = Some(
                        tr(
                            self.lang,
                            "this file has no name yet. :w <name>",
                            "まだ名前がありません。:w <名前>",
                        )
                        .into(),
                    );
                    return;
                }
                if matches!(self.popup, Popup::Viewer { editable: false, .. }) {
                    self.message = Some(
                        tr(
                            self.lang,
                            "this one is read-only. it is shown as text, not held as it is",
                            "これは読み取り専用です（テキストとして表示しているだけ）",
                        )
                        .into(),
                    );
                    return;
                }
                self.save_viewer_file();
                return;
            }
            "wq" | "x" => {
                self.save_viewer_file();
                // Only close if the save actually took: a failed write that
                // silently shut the file would lose the edit.
                if matches!(self.popup, Popup::Viewer { dirty: false, .. }) {
                    self.close_viewer_file();
                }
                return;
            }
            "q" => {
                if matches!(self.popup, Popup::Viewer { dirty: true, .. }) {
                    self.message = Some(tr(self.lang, "unsaved changes. :w to save, :q! to discard", "未保存の変更があります。:w で保存、:q! で破棄").into());
                } else {
                    self.close_viewer_file();
                }
                return;
            }
            "q!" => {
                self.close_viewer_file();
                return;
            }
            // What used to be `S`, `A`, `B`, `e`, `E`, `m` — vi's letters,
            // handed back. Each is also on the right-click menu.
            "summary" | "summarise" | "summarize" => {
                self.summarize_viewer();
                return;
            }
            "blame" => {
                self.toggle_viewer_blame();
                return;
            }
            "enc" | "encoding" => {
                self.start_viewer_encoding_pick();
                return;
            }
            "mermaid" | "diagram" => {
                self.open_mermaid_in_browser();
                return;
            }
            // From here `:edit` means *this* file, not the one under the
            // pane's cursor.
            // The slash is part of the pattern: `:g/re/d`, `:v/re/d`. Matching
            // on the bare letter made this a catch-all for *every* verb
            // beginning with g or v, and without a slash it returned in
            // silence — so `:version` in the panel did nothing at all, which
            // is precisely what the arm below was added to stop. `:image` goes
            // the same way.
            _ if cmd.starts_with("g/") || cmd.starts_with("v/") => {
                // `:g/re/d` deletes every line that matches, `:v/re/d` every
                // line that does not — the two halves of a log triage, and
                // one undo step either way.
                if let Some(rest) = cmd.strip_prefix('g').or_else(|| cmd.strip_prefix('v')) {
                    let keep_matching = cmd.starts_with('v');
                    let Some(spec) = rest.strip_prefix('/') else { return };
                    let Some((pat, action)) = spec.rsplit_once('/') else {
                        self.message = Some(
                            tr(self.lang, "usage: :g/pattern/d", "使い方: :g/パターン/d").into(),
                        );
                        return;
                    };
                    if action.trim() != "d" {
                        self.message = Some(
                            tr(self.lang, "the action must be d. :g/pattern/d deletes every matching line", "使えるのは d だけです。:g/パターン/d で一致した行を削除します").into(),
                        );
                        return;
                    }
                    self.viewer_global_delete(pat, keep_matching);
                    return;
                }
            }
            "edit" | "e" => {
                self.edit_viewer_file_externally();
                return;
            }
            // Undo and redo by name, for the terminal that hands over no
            // Ctrl combination at all — which is more of them than one would
            // think, and the reason every Ctrl key here has a `:` twin.
            "r" => {
                self.start_search_replace();
                return;
            }
            // `:combine` joins the next line onto this one with a space;
            // `:combine!` without one, as vi's own `:join!` does. A count
            // takes that many lines, a selection takes all of it. It is a
            // command rather than `J`, which is the window's key for the
            // shell below.
            "combine" | "combine!" | "join" | "join!" => {
                let space = !words[0].ends_with('!');
                if let Some(n) = words.get(1).and_then(|w| w.parse::<usize>().ok()) {
                    if let Popup::Viewer { count, .. } = &mut self.popup {
                        *count = Some(n);
                    }
                }
                self.viewer_join(space);
                return;
            }
            "replace" | "rep" => {
                self.start_replace_bar();
                return;
            }
            // Which build is this? The panel has its own `:` line, so a
            // command that only existed on the panes' one simply did nothing
            // here — which is the worst answer to "am I running the fix".
            "version" | "about" => {
                self.show_version();
                return;
            }
            // The editor's own grammar, switched from inside the editor.
            //
            // These lived only on the file pane's command line, which is the
            // one place you are *not* when you want them: reaching for
            // notepad keys happens while a file is open and behaving the way
            // your hands do not expect. Typing `:notepad` here fell through
            // to the substitute parser and came back complaining that 'n'
            // cannot separate the parts of a replacement.
            "notepad" | "plain" | "vimkey" | "editstyle" => {
                self.edit_style_command(words.first().copied().unwrap_or(""), words.get(1).copied().unwrap_or(""));
                return;
            }
            "undo" | "u" => {
                self.viewer_undo();
                return;
            }
            "redo" => {
                self.viewer_redo();
                return;
            }
            // The block selection, for terminals that keep Ctrl+Q to
            // themselves.
            "block" => {
                if let Popup::Viewer { visual, anchor, line, col, .. } = &mut self.popup {
                    *anchor = (*line, *col);
                    *visual = Some(ViewVisual::Block);
                }
                return;
            }
            _ => {}
        }
        // The Markdown preview, by name — the key that used to do it (`p`)
        // now pastes, and Ctrl+E is not a key every terminal will hand over.
        if matches!(cmd, "preview" | "source" | "md" | "render") {
            self.toggle_markdown_preview();
            return;
        }
        // `outline` flips the shape column. Like `ws` it only changes what is
        // drawn, so it is not an undo step.
        if cmd == "outline" {
            if let Popup::Viewer { shape, .. } = &mut self.popup {
                let Some(sh) = shape.as_deref_mut() else {
                    self.message = Some(tr(self.lang,
                        "no outline rules for this kind of file",
                        "この種類のファイルにはアウトラインの規則がありません").into());
                    return;
                };
                sh.shown = !sh.shown;
                let on = sh.shown;
                self.message = Some(if on {
                    tr(self.lang, "outline shown", "アウトラインを表示").into()
                } else {
                    tr(self.lang, "outline hidden", "アウトラインを非表示").into()
                });
            }
            return;
        }
        // `ws` flips the invisible-character marks. It reads the buffer
        // rather than changing it, so it is not an undo step.
        // `ruler` flips the column scale and the crosshair.
        if matches!(cmd, "ruler" | "cross") {
            self.show_ruler = !self.show_ruler;
            self.message = Some(if self.show_ruler {
                tr(self.lang, "ruler and crosshair on", "ルーラーと十字を表示").into()
            } else {
                tr(self.lang, "ruler and crosshair off", "ルーラーと十字を非表示").into()
            });
            return;
        }
        if cmd == "ws" {
            self.show_ws = !self.show_ws;
            self.message = Some(if self.show_ws {
                tr(self.lang, "showing spaces, tabs and ideographic spaces",
                              "空白・TAB・全角スペースを表示").into()
            } else {
                tr(self.lang, "hiding whitespace marks", "空白の表示をやめました").into()
            });
            return;
        }
        if let Some(want) = eol {
            let changed = if let Popup::Viewer { view, dirty, .. } = &mut self.popup {
                let was = view.eol;
                view.eol = want;
                *dirty = *dirty || was != want;
                was != want
            } else {
                false
            };
            self.message = Some(match (changed, self.lang == Lang::Ja) {
                (true, true) => format!("改行コード → {}（Ctrl+S で書き込みます）", want.label()),
                (true, false) => format!("line endings → {} (Ctrl+S to write)", want.label()),
                (false, true) => format!("すでに {} です", want.label()),
                (false, false) => format!("already {}", want.label()),
            });
            return;
        }
        // Everything the viewer knows has been tried, so what is left is a
        // replacement — if it looks like one. A replacement is `s` and then a
        // delimiter, or the bare `/old/new/` the prompt offers, and in both
        // cases the delimiter is punctuation.
        //
        // Without this test every unknown command was handed to the
        // substitute parser, which read the second letter as the delimiter and
        // answered accordingly: `:notepad` came back with "'n' cannot separate
        // the parts". An unknown command should say it does not know the
        // command.
        let body = cmd.strip_prefix('s').unwrap_or(cmd);
        let is_substitute = body
            .chars()
            .next()
            .is_some_and(|d| !d.is_alphanumeric() && !d.is_whitespace());
        if !is_substitute {
            let verb = cmd.split_whitespace().next().unwrap_or(cmd);
            self.message = Some(match self.lang {
                Lang::En => format!("✖ no such command here: :{verb}. ? lists what this panel takes"),
                Lang::Ja => format!("✖ ここでは使えないコマンドです: :{verb}。? でこの画面のキー一覧"),
            });
            return;
        }
        let sub = match cian_core::substitute::parse(cmd.trim()) {
            Ok(s) => s,
            Err(e) => {
                self.message = Some(format!("✖ {e}"));
                return;
            }
        };
        // A visual selection is the range; otherwise the whole file.
        let range = if let Popup::Viewer { visual: Some(_), anchor, line, .. } = &self.popup {
            let (a, b) = (anchor.0.min(*line), anchor.0.max(*line));
            Some((a, b))
        } else {
            None
        };
        let Popup::Viewer { view, .. } = &self.popup else { return };
        let hits = cian_core::substitute::find(&sub, &view.lines, range);
        if hits.is_empty() {
            self.message = Some(tr(self.lang, "no matches", "該当なし").into());
            return;
        }
        if sub.confirm {
            // Land on the first hit and hand the keyboard to the walk.
            let first = hits[0].line;
            if let Popup::Viewer { sub_walk, line, col, visual, .. } = &mut self.popup {
                *visual = None;
                *line = first;
                *col = hits[0].start;
                *sub_walk = Some(Box::new(crate::SubWalk { hits, idx: 0, replaced: 0, skipped: 0 }));
            }
            self.scroll_viewer_to_cursor();
            return;
        }
        let n = hits.len();
        self.apply_substitution(&hits);
        self.message = Some(if self.lang == Lang::Ja {
            format!("{} 件置換しました", n)
        } else {
            format!("replaced {} occurrence(s)", n)
        });
    }

    /// Run a whole-line transform over the selection (or the whole file) as
    /// one undo step. Sorting and de-duplicating change the line count, so a
    /// selection is spliced back rather than assigned in place.
    pub(super) fn apply_line_transform(&mut self, f: &dyn Fn(&[String]) -> Vec<String>, verb: &str) {
        let range = if let Popup::Viewer { visual: Some(_), anchor, line, .. } = &self.popup {
            Some((anchor.0.min(*line), anchor.0.max(*line)))
        } else {
            None
        };
        let mut before = 0usize;
        let mut after = 0usize;
        let mut untouched = false;
        if let Popup::Viewer { view, undo, redo, dirty, hl, line, visual, .. } = &mut self.popup {
            push_viewer_undo(undo, redo, &view.lines, *line, 0);
            before = view.lines.len();
            let was = view.lines.clone();
            view.lines = match range {
                Some((lo, hi)) => {
                    let hi = hi.min(view.lines.len().saturating_sub(1));
                    let mut out = view.lines[..lo].to_vec();
                    out.extend(f(&view.lines[lo..=hi]));
                    out.extend_from_slice(&view.lines[hi + 1..]);
                    out
                }
                None => f(&view.lines),
            };
            after = view.lines.len();
            // A verb that finds nothing to do looks exactly like a verb that
            // did not run — `:expand` on a file whose tabs are all mid-line
            // being the case that prompted this.
            untouched = was == view.lines;
            *line = (*line).min(after.saturating_sub(1));
            *visual = None;
            *dirty = true;
            hl.clear();
        }
        let scope = match range {
            Some(_) => tr(self.lang, "selection", "選択範囲"),
            None => tr(self.lang, "whole file", "ファイル全体"),
        };
        self.message = Some(if untouched {
            if self.lang == Lang::Ja {
                format!("{verb}: {scope} に変わるものがありませんでした")
            } else {
                format!("{verb}: {scope}. nothing to change")
            }
        } else if before == after {
            format!("{verb}: {scope}")
        } else if self.lang == Lang::Ja {
            format!("{verb}: {scope}. {} 行 → {} 行", before, after)
        } else {
            format!("{verb}: {scope}. {before} lines → {after}")
        });
    }

    /// Apply `hits` to the buffer as one undo step.
    pub(super) fn apply_substitution(&mut self, hits: &[cian_core::substitute::Hit]) {
        if let Popup::Viewer { view, undo, redo, dirty, hl, line, visual, .. } = &mut self.popup {
            push_viewer_undo(undo, redo, &view.lines, *line, 0);
            view.lines = cian_core::substitute::apply(&view.lines, hits);
            *line = (*line).min(view.lines.len().saturating_sub(1));
            *visual = None;
            *dirty = true;
            hl.clear();
        }
    }

    /// The confirm-each-one walk: `y` replaces, `n` skips, `a` takes all that
    /// remain, `q`/Esc stops. Each acceptance is applied straight away so the
    /// change is visible while deciding the next one; the later hits on that
    /// same line shift by the length difference.
    pub(super) fn sub_walk_key(&mut self, key: KeyEvent) -> Result<()> {
        let answer = match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') => 'y',
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Char(' ') => 'n',
            KeyCode::Char('a') | KeyCode::Char('A') => 'a',
            KeyCode::Char('q') | KeyCode::Esc => 'q',
            _ => return Ok(()),
        };
        let Popup::Viewer { sub_walk: Some(w), .. } = &self.popup else { return Ok(()) };
        let (hits, idx, replaced, skipped) =
            (w.hits.clone(), w.idx, w.replaced, w.skipped);

        if answer == 'q' {
            self.finish_sub_walk(replaced, skipped, true);
            return Ok(());
        }
        if answer == 'a' {
            // Everything from here on, in one go.
            let rest: Vec<_> = hits[idx..].to_vec();
            let n = rest.len();
            self.apply_substitution(&rest);
            self.finish_sub_walk(replaced + n, skipped, false);
            return Ok(());
        }

        let mut hits = hits;
        let mut replaced = replaced;
        let mut skipped = skipped;
        if answer == 'y' {
            let hit = hits[idx].clone();
            self.apply_substitution(std::slice::from_ref(&hit));
            replaced += 1;
            // The line just changed length; every later hit on it moves.
            let delta = hit.to.chars().count() as isize - hit.from.chars().count() as isize;
            for h in hits.iter_mut().skip(idx + 1).filter(|h| h.line == hit.line) {
                h.start = (h.start as isize + delta).max(0) as usize;
                h.end = (h.end as isize + delta).max(0) as usize;
            }
        } else {
            skipped += 1;
        }
        let next = idx + 1;
        if next >= hits.len() {
            self.finish_sub_walk(replaced, skipped, false);
            return Ok(());
        }
        let (nl, nc) = (hits[next].line, hits[next].start);
        if let Popup::Viewer { sub_walk, line, col, .. } = &mut self.popup {
            *line = nl;
            *col = nc;
            *sub_walk = Some(Box::new(crate::SubWalk { hits, idx: next, replaced, skipped }));
        }
        self.scroll_viewer_to_cursor();
        Ok(())
    }

    /// End a confirm walk and report what it did.
    pub(super) fn finish_sub_walk(&mut self, replaced: usize, skipped: usize, stopped: bool) {
        if let Popup::Viewer { sub_walk, .. } = &mut self.popup {
            *sub_walk = None;
        }
        let ja = self.lang == Lang::Ja;
        let head = if stopped {
            if ja { "中断 — " } else { "stopped — " }
        } else {
            ""
        };
        self.message = Some(if ja {
            format!("{head}{replaced} 件置換, {skipped} 件スキップ")
        } else {
            format!("{head}replaced {replaced}, skipped {skipped}")
        });
    }
}
