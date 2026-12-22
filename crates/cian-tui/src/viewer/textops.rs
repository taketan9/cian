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
        // vi のフィルタである。範囲の行をプログラムに渡し、プログラムの出力で置き換える。
        if let Some((scope, line)) = split_filter(cmd) {
            self.filter_through_shell(scope, line);
            return;
        }
        let words: Vec<&str> = cmd.split_whitespace().collect();
        if self.viewer_transform_command(&words)
            || self.viewer_write_command(&words)
            || self.viewer_ex_command(cmd, &words)
            || self.viewer_toggle_command(cmd)
            || self.viewer_eol_command(cmd)
        {
            return;
        }
        self.substitute_in_viewer(cmd);
    }

    /// 行を並べ替える・整える語を、選択した行か全体に適用する。適用した場合に true を返す。
    fn viewer_transform_command(&mut self, words: &[&str]) -> bool {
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
            // `expand` は行頭の TAB だけを変換する。`expand all` は区切りの TAB も変換するため、名前で頼ませる。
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
        let Some(f) = transform else { return false };
        self.apply_line_transform(&f, words[0]);
        true
    }

    /// `:w`・`:wq`・`:q` などの保存と終了の語を実行する。Ctrl+S を渡さない端末のために置く。
    fn viewer_write_command(&mut self, words: &[&str]) -> bool {
        match words.first().copied().unwrap_or("") {
            // `:w!` は、ファイルが外で変わっていても書き込む。
            "w!" | "write!" | "wq!" | "x!" => {
                self.save_viewer_file_forced(true);
                if matches!(words.first().copied(), Some("wq!") | Some("x!")) {
                    self.close_viewer_file();
                }
            }
            "w" | "write" | "saveas" | "wa" => self.viewer_write_verb(words),
            "wq" | "x" => {
                self.save_viewer_file();
                // 保存に失敗した場合は閉じない。閉じると編集が失われるためである。
                if matches!(self.popup, Popup::Viewer { dirty: false, .. }) {
                    self.close_viewer_file();
                }
            }
            "q" => {
                if matches!(self.popup, Popup::Viewer { dirty: true, .. }) {
                    self.message = Some(tr(self.lang, "unsaved changes. :w to save, :q! to discard", "未保存の変更があります。:w で保存、:q! で破棄").into());
                } else {
                    self.close_viewer_file();
                }
            }
            "q!" => self.close_viewer_file(),
            _ => return false,
        }
        true
    }

    /// `:w` を実行する。名前を添えた場合は、名前の場所へ書き込み、以後は添えた名前で扱う。
    fn viewer_write_verb(&mut self, words: &[&str]) {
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
    }

    /// 要約・blame・文字コード・編集の方式・取り消しなど、ビューアの名前つきの操作を実行する。
    fn viewer_ex_command(&mut self, cmd: &str, words: &[&str]) -> bool {
        match words.first().copied().unwrap_or("") {
            "summary" | "summarise" | "summarize" => self.summarize_viewer(),
            "blame" => self.toggle_viewer_blame(),
            "enc" | "encoding" => self.start_viewer_encoding_pick(),
            "mermaid" | "diagram" => self.open_mermaid_in_browser(),
            // 斜線までを照合する。`g` と `v` の字だけで照合すると `:version` も受けてしまうためである。
            _ if cmd.starts_with("g/") || cmd.starts_with("v/") => {
                return self.viewer_global_command(cmd);
            }
            // ビューアの `:edit` は、ペインのカーソルの下のファイルではなく開いているファイルを編集する。
            "edit" | "e" => self.edit_viewer_file_externally(),
            "r" => self.start_search_replace(),
            // `:combine` は次の行を空白を挟んで連結し、`:combine!` は空白を挟まない。回数を添えると、回数の行数を連結する。
            "combine" | "combine!" | "join" | "join!" => {
                let space = !words[0].ends_with('!');
                if let Some(n) = words.get(1).and_then(|w| w.parse::<usize>().ok()) {
                    if let Popup::Viewer { count, .. } = &mut self.popup {
                        *count = Some(n);
                    }
                }
                self.viewer_join(space);
            }
            "replace" | "rep" => self.start_replace_bar(),
            "version" | "about" => self.show_version(),
            // 編集の方式を、ファイルを開いたまま切り替える。
            "notepad" | "plain" | "vimkey" | "editstyle" => {
                self.edit_style_command(words.first().copied().unwrap_or(""), words.get(1).copied().unwrap_or(""));
            }
            "undo" | "u" => self.viewer_undo(),
            "redo" => self.viewer_redo(),
            // 矩形の選択を始める。Ctrl+Q を渡さない端末のために置く。
            "block" => {
                if let Popup::Viewer { visual, anchor, line, col, .. } = &mut self.popup {
                    *anchor = (*line, *col);
                    *visual = Some(ViewVisual::Block);
                }
            }
            _ => return false,
        }
        true
    }

    /// `:g/re/d` は一致した行を、`:v/re/d` は一致しない行を、1回の取り消しの単位で削除する。
    fn viewer_global_command(&mut self, cmd: &str) -> bool {
        let Some(rest) = cmd.strip_prefix('g').or_else(|| cmd.strip_prefix('v')) else { return false };
        let keep_matching = cmd.starts_with('v');
        let Some(spec) = rest.strip_prefix('/') else { return true };
        let Some((pat, action)) = spec.rsplit_once('/') else {
            self.message = Some(
                tr(self.lang, "usage: :g/pattern/d", "使い方: :g/パターン/d").into(),
            );
            return true;
        };
        if action.trim() != "d" {
            self.message = Some(
                tr(self.lang, "the action must be d. :g/pattern/d deletes every matching line", "使えるのは d だけです。:g/パターン/d で一致した行を削除します").into(),
            );
            return true;
        }
        self.viewer_global_delete(pat, keep_matching);
        true
    }

    /// プレビュー・アウトライン・ルーラー・空白の表示を切り替える。表示だけを変えるため、取り消しの単位にしない。
    fn viewer_toggle_command(&mut self, cmd: &str) -> bool {
        if matches!(cmd, "preview" | "source" | "md" | "render") {
            self.toggle_markdown_preview();
            return true;
        }
        if cmd == "outline" {
            if let Popup::Viewer { shape, .. } = &mut self.popup {
                let Some(sh) = shape.as_deref_mut() else {
                    self.message = Some(tr(self.lang,
                        "no outline rules for this kind of file",
                        "この種類のファイルにはアウトラインの規則がありません").into());
                    return true;
                };
                sh.shown = !sh.shown;
                let on = sh.shown;
                self.message = Some(if on {
                    tr(self.lang, "outline shown", "アウトラインを表示").into()
                } else {
                    tr(self.lang, "outline hidden", "アウトラインを非表示").into()
                });
            }
            return true;
        }
        if matches!(cmd, "ruler" | "cross") {
            self.show_ruler = !self.show_ruler;
            self.message = Some(if self.show_ruler {
                tr(self.lang, "ruler and crosshair on", "ルーラーと十字を表示").into()
            } else {
                tr(self.lang, "ruler and crosshair off", "ルーラーと十字を非表示").into()
            });
            return true;
        }
        if cmd == "ws" {
            self.show_ws = !self.show_ws;
            self.message = Some(if self.show_ws {
                tr(self.lang, "showing spaces, tabs and ideographic spaces",
                              "空白・TAB・全角スペースを表示").into()
            } else {
                tr(self.lang, "hiding whitespace marks", "空白の表示をやめました").into()
            });
            return true;
        }
        false
    }

    /// `lf`・`crlf`・`cr` で改行コードを変える。ビューアの行は改行を持たないため、置換では変えられない。
    fn viewer_eol_command(&mut self, cmd: &str) -> bool {
        let want = match cmd {
            "lf" => cian_core::viewer::Eol::Lf,
            "crlf" => cian_core::viewer::Eol::Crlf,
            "cr" => cian_core::viewer::Eol::Cr,
            _ => return false,
        };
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
        true
    }

    /// `s/old/new/flags` で置換する。`c` を付けた場合は、一致を1件ずつ確かめる。
    /// 区切りが記号でない語は置換として読まず、使えないコマンドとして通知する。
    fn substitute_in_viewer(&mut self, cmd: &str) {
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
        // 選択がある場合は選択した行を、無い場合はファイル全体を置換する。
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
            // 最初の一致へ移り、キーを1件ずつの確認へ渡す。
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
