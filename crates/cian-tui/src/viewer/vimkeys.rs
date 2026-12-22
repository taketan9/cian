//! ビューアの vim のキー（回数・移動・演算子・マーク・ジャンプ）を扱う。

use super::*;

impl App {
    /// vi's operator grammar, ahead of every other key in the viewer.
    ///
    /// `{count}{d|c|y}{count}{motion}` and `{d|c|y}{i|a}{object}`, plus the
    /// `f` family and the motions on their own. Returns true when the key was
    /// part of a command and has been dealt with — everything else falls
    /// through to the keys the viewer had before.
    ///
    /// It lives in front because the operators claim letters the viewer used
    /// for its own features (`c`, `y`, `e`, `f`); those moved to the `:` line
    /// and the menu, where a file manager's features belong and a text
    /// editor's keys do not.
    pub(crate) fn viewer_vim_key(&mut self, key: KeyEvent) -> bool {
        let m = key.modifiers;
        if m.contains(KeyModifiers::CONTROL) || m.contains(KeyModifiers::ALT) {
            return false;
        }
        let KeyCode::Char(c) = key.code else { return false };
        // A `z` waiting for its second key owns it. Without this, `zt` never
        // scrolled: `t` is the start of a find-till motion, this ran first,
        // and the fold prefix below never saw it.
        if matches!(self.popup, Popup::Viewer { pending: Some('z' | 'g'), .. }) {
            return false;
        }
        // Not while something is being typed into. A selection is different:
        // `d`, `c` and `y` over one act on what is selected, which the viewer
        // handles — but `viw` and `va"` are the selection being *made*, and
        // this is the only place that knows what an object is. Without the
        // exception, `v` `i` `w` was read as "select, enter insert, type a
        // w", which put a `w` in the file.
        let ready = matches!(
            &self.popup,
            Popup::Viewer {
                editing: false,
                find_input: None,
                sub_input: None,
                block_input: None,
                sub_walk: None,
                ..
            }
        );
        let selecting = matches!(&self.popup, Popup::Viewer { visual: Some(_), .. });
        if !ready || (selecting && self.vim_obj.is_none() && !matches!(c, 'i' | 'a')) {
            return false;
        }

        // A `f`/`t` waiting for its character — as a motion on its own, or as
        // the tail of `df,`.
        if let Some(fkey) = self.vim_wait.take() {
            self.vim_last_find = Some((fkey, c));
            return self.viewer_run_motion(fkey, Some(c));
        }
        // `i` / `a` waiting for the object it belongs to.
        if let Some(around) = self.vim_obj.take() {
            return self.viewer_object_key(around, c, selecting);
        }

        let op = self.viewer_pending_op();
        // The count between the operator and its motion — the `2` of `d2w`.
        // `0` is a motion until a count has been started, and a digit after
        // that — the one ambiguity vi's counts have.
        if op.is_some() && c.is_ascii_digit() && (c != '0' || self.viewer_count_started()) {
            if let Popup::Viewer { count, .. } = &mut self.popup {
                let d = c as usize - '0' as usize;
                *count = Some(count.unwrap_or(0).saturating_mul(10) + d);
            }
            return true;
        }
        // Starting an operator. `dd`, `cc`, `yy` are the doubled forms.
        if matches!(c, 'd' | 'c' | 'y') {
            if op == Some(c) {
                let n = self.viewer_take_count().max(1);
                let (at, lines) = self.viewer_where();
                let last = (at.0 + n - 1).min(lines.len().saturating_sub(1));
                self.viewer_clear_op();
                self.viewer_apply_op(c, crate::vim::Span::Lines { first: at.0, last });
                return true;
            }
            if op.is_none() {
                if let Popup::Viewer { pending, .. } = &mut self.popup {
                    *pending = Some(c);
                }
                return true;
            }
        }
        // `i` / `a` begin a text object only while an operator waits; on their
        // own they are insert and append.
        if (op.is_some() || selecting) && matches!(c, 'i' | 'a') {
            self.vim_obj = Some(c);
            return true;
        }
        // The `f` family always wants a character next.
        if matches!(c, 'f' | 'F' | 't' | 'T') {
            self.vim_wait = Some(c);
            return true;
        }
        // `;` and `,` repeat the last one, forwards and backwards.
        if matches!(c, ';' | ',') {
            return self.viewer_repeat_find(c);
        }
        // With an operator waiting, this key has to be a motion or the command
        // is abandoned — vi's rule, and it stops a stray key from deleting
        // something.
        if op.is_some() {
            let handled = self.viewer_run_motion(c, None);
            if !handled {
                self.viewer_clear_op();
            }
            return true;
        }
        false
    }

    /// `i` と `a` の後に続くテキストオブジェクトを処理する。演算子があれば適用し、選択中なら選択する。
    fn viewer_object_key(&mut self, around: char, c: char, selecting: bool) -> bool {
        let op = self.viewer_pending_op();
        let (at, lines) = self.viewer_where();
        let span = crate::vim::text_object(&lines, at, around == 'a', c);
        self.viewer_clear_op();
        match (op, span) {
            (Some(op), Some(span)) => {
                self.viewer_apply_op(op, span);
                true
            }
            // 演算子が無く選択中の場合（`viw`）は、オブジェクトの範囲を選択する。
            (None, Some(span)) if selecting => {
                if let Popup::Viewer { visual, anchor, line, col, goal, .. } = &mut self.popup {
                    match span {
                        crate::vim::Span::Lines { first, last } => {
                            *visual = Some(ViewVisual::Line);
                            *anchor = (first, 0);
                            *line = last;
                            *col = 0;
                        }
                        crate::vim::Span::Chars { start, end } => {
                            *visual = Some(ViewVisual::Char);
                            *anchor = start;
                            (*line, *col) = end;
                        }
                    }
                    *goal = *col;
                }
                true
            }
            // 演算子の無いオブジェクトと、オブジェクトの無い演算子は、何もせずに終える。
            _ => true,
        }
    }

    /// `;` と `,` で、直前の `f` と `t` の移動を前方と後方に繰り返す。
    fn viewer_repeat_find(&mut self, c: char) -> bool {
        let Some((fkey, arg)) = self.vim_last_find else { return false };
        let fkey = if c == ',' {
            match fkey {
                'f' => 'F',
                'F' => 'f',
                't' => 'T',
                _ => 't',
            }
        } else {
            fkey
        };
        self.viewer_run_motion(fkey, Some(arg))
    }

    /// Is a count already being typed? `0` is a motion until then.
    pub(super) fn viewer_count_started(&self) -> bool {
        matches!(&self.popup, Popup::Viewer { count: Some(_), .. })
    }

    /// The operator waiting for a motion, if any.
    pub(super) fn viewer_pending_op(&self) -> Option<char> {
        match &self.popup {
            Popup::Viewer { pending: Some(p), .. } if matches!(p, 'd' | 'c' | 'y') => Some(*p),
            _ => None,
        }
    }

    pub(super) fn viewer_clear_op(&mut self) {
        self.vim_obj = None;
        self.vim_wait = None;
        if let Popup::Viewer { pending, count, .. } = &mut self.popup {
            if matches!(pending, Some('d') | Some('c') | Some('y')) {
                *pending = None;
            }
            *count = None;
        }
    }

    pub(super) fn viewer_take_count(&mut self) -> usize {
        if let Popup::Viewer { count, .. } = &mut self.popup {
            count.take().unwrap_or(1).max(1)
        } else {
            1
        }
    }

    /// The cursor and the buffer, copied out so the borrow ends here.
    pub(super) fn viewer_where(&self) -> ((usize, usize), Vec<String>) {
        match &self.popup {
            Popup::Viewer { line, col, view, .. } => ((*line, *col), view.lines.clone()),
            _ => ((0, 0), Vec::new()),
        }
    }

    /// Run `key` as a motion: move the cursor, or hand the span it covers to
    /// the operator that is waiting. False when it is not a motion at all.
    pub(super) fn viewer_run_motion(&mut self, key: char, arg: Option<char>) -> bool {
        let op = self.viewer_pending_op();
        let n = self.viewer_take_count();
        let (at, lines) = self.viewer_where();
        // vi's one special case: `cw` on a word changes the word, not the
        // space after it — it behaves like `ce`. Everyone relies on it
        // without knowing it is a special case.
        let key = if op == Some('c')
            && key == 'w'
            && lines
                .get(at.0)
                .and_then(|l| l.chars().nth(at.1))
                .map(|c| !c.is_whitespace())
                .unwrap_or(false)
        {
            'e'
        } else {
            key
        };
        let Some(mo) = crate::vim::motion(&lines, at, key, arg, n) else {
            return false;
        };
        match op {
            Some(op) => {
                self.viewer_clear_op();
                self.viewer_apply_op(op, crate::vim::span_of(at, mo));
            }
            None => {
                if let Popup::Viewer { line, col, goal, view, .. } = &mut self.popup {
                    *line = mo.to.0.min(view.lines.len().saturating_sub(1));
                    let len = view.lines.get(*line).map(|l| l.chars().count()).unwrap_or(0);
                    *col = mo.to.1.min(len);
                    *goal = *col;
                }
            }
        }
        true
    }

    /// Delete, change or yank what `span` covers. `c` leaves the editor open
    /// where the text was, which is the whole difference between it and `d`.
    pub(super) fn viewer_apply_op(&mut self, op: char, span: crate::vim::Span) {
        use crate::vim::Span;
        let text = self.viewer_span_text(span);
        if op == 'y' {
            self.yank = Some(text.clone());
            if let Some(cb) = self.clipboard.as_mut() {
                let _ = cb.set_text(text);
            }
            self.message = Some(match span {
                Span::Lines { first, last } => {
                    let n = last - first + 1;
                    if self.lang == Lang::Ja {
                        format!("{n} 行コピー")
                    } else {
                        format!("yanked {n} line(s)")
                    }
                }
                Span::Chars { .. } => tr(self.lang, "yanked", "コピーしました").into(),
            });
            return;
        }
        if !matches!(self.popup, Popup::Viewer { editable: true, .. }) {
            self.message = Some(
                tr(self.lang, "this one is read-only", "これは読み取り専用です").into(),
            );
            return;
        }
        // The clipboard too, so `p` finds what `dw` just took rather than
        // whatever was copied before it.
        if let Some(cb) = self.clipboard.as_mut() {
            let _ = cb.set_text(text.clone());
        }
        self.yank = Some(text);
        let change = op == 'c';
        if let Popup::Viewer { view, undo, redo, line, col, goal, dirty, hl, .. } = &mut self.popup {
            let lines = &mut view.lines;
            if lines.is_empty() {
                lines.push(String::new());
            }
            push_viewer_undo(undo, redo, lines, *line, *col);
            match span {
                Span::Lines { first, last } => {
                    let last = last.min(lines.len() - 1);
                    if change {
                        // `cc` empties the lines rather than removing them:
                        // the point is to type a replacement where they were.
                        lines.drain(first..=last);
                        lines.insert(first, String::new());
                        *line = first;
                    } else {
                        lines.drain(first..=last);
                        if lines.is_empty() {
                            lines.push(String::new());
                        }
                        *line = first.min(lines.len() - 1);
                    }
                    *col = 0;
                }
                Span::Chars { start, end } => {
                    let (sl, sc) = start;
                    let (el, ec) = end;
                    let el = el.min(lines.len() - 1);
                    let head: String = lines[sl].chars().take(sc).collect();
                    let tail_from = ec.saturating_add(1);
                    let tail: String = lines[el].chars().skip(tail_from).collect();
                    lines[sl] = format!("{head}{tail}");
                    if el > sl {
                        lines.drain(sl + 1..=el);
                    }
                    *line = sl;
                    *col = sc;
                }
            }
            *goal = *col;
            *dirty = true;
            hl.clear();
        }
        if change {
            if let Popup::Viewer { editing, .. } = &mut self.popup {
                *editing = true;
            }
        }
    }

    /// The text `span` covers, for the yank register.
    pub(super) fn viewer_span_text(&self, span: crate::vim::Span) -> String {
        use crate::vim::Span;
        let Popup::Viewer { view, .. } = &self.popup else { return String::new() };
        let lines = &view.lines;
        match span {
            Span::Lines { first, last } => {
                let last = last.min(lines.len().saturating_sub(1));
                let mut s = lines[first..=last].join("\n");
                s.push('\n');
                s
            }
            Span::Chars { start, end } => {
                let (sl, sc) = start;
                let (el, ec) = end;
                let el = el.min(lines.len().saturating_sub(1));
                if sl == el {
                    lines[sl].chars().skip(sc).take(ec.saturating_sub(sc) + 1).collect()
                } else {
                    let mut out: String = lines[sl].chars().skip(sc).collect();
                    for l in lines.iter().take(el).skip(sl + 1) {
                        out.push('\n');
                        out.push_str(l);
                    }
                    out.push('\n');
                    out.extend(lines[el].chars().take(ec + 1));
                    out
                }
            }
        }
    }

    /// `:g/re/d` — drop every line that matches (or, for `:v`, every line
    /// that does not). One undo step, and it says how many went.
    /// `:g <正規表現>` / `:v <正規表現>`：一致した行を消す／一致した行だけ
    /// 残す。ウィンドウ版が名前で持っているもので、ビューアの中の `g/…/d` と同じ仕事である。
    pub(crate) fn viewer_line_filter(&mut self, pattern: &str, keep: bool) {
        if pattern.trim().is_empty() {
            self.message = Some(
                tr(
                    self.lang,
                    "usage: :g <regex> deletes the lines it matches (:v keeps only those)",
                    "使い方: :g <正規表現> で一致した行を削除（:v は一致した行だけ残す）",
                )
                .into(),
            );
            return;
        }
        self.viewer_global_delete(pattern.trim(), keep);
    }

    pub(crate) fn viewer_global_delete(&mut self, pattern: &str, invert: bool) {
        if pattern.is_empty() {
            self.message = Some(tr(self.lang, "no pattern", "パターンがありません").into());
            return;
        }
        let matcher = match cian_core::search::Matcher::parse(pattern) {
            Ok(m) => m,
            Err(e) => {
                self.message = Some(e.to_string());
                return;
            }
        };
        if !matches!(self.popup, Popup::Viewer { editable: true, .. }) {
            self.message =
                Some(tr(self.lang, "this one is read-only", "これは読み取り専用です").into());
            return;
        }
        let mut gone = 0usize;
        if let Popup::Viewer { view, undo, redo, line, col, goal, dirty, hl, .. } = &mut self.popup {
            push_viewer_undo(undo, redo, &view.lines, *line, *col);
            let before = view.lines.len();
            view.lines.retain(|l| matcher.find_ranges(l).is_empty() != invert);
            gone = before - view.lines.len();
            if view.lines.is_empty() {
                view.lines.push(String::new());
            }
            *line = (*line).min(view.lines.len() - 1);
            *col = 0;
            *goal = 0;
            if gone > 0 {
                *dirty = true;
                hl.clear();
            }
        }
        self.message = Some(if self.lang == Lang::Ja {
            format!("{gone} 行削除")
        } else {
            format!("{gone} line(s) deleted")
        });
    }

    /// `.` — do the last change again.
    ///
    /// The keys are replayed rather than the *effect* re-applied: vi's `.`
    /// means "that command, here", and a command is what was typed — the
    /// operator, its count, its motion, and for `c` everything typed into the
    /// editor before Esc. Replaying the keys gets all of that for free and
    /// cannot drift from what the keys actually do.
    pub(crate) fn viewer_repeat_change(&mut self) {
        let Some(keys) = self.vim_last_change.clone() else {
            self.message = Some(tr(self.lang, "nothing to repeat yet", "繰り返す変更がありません").into());
            return;
        };
        // Not recorded again while it runs, or `.` would rewrite itself with
        // its own replay.
        self.vim_replaying = true;
        for k in keys {
            let _ = self.handle_viewer_key_inner(k);
        }
        self.vim_replaying = false;
    }

    /// Start (or continue) recording the keys of a change.
    pub(super) fn viewer_record(&mut self, key: KeyEvent, start: bool) {
        if start && self.vim_recording.is_none() {
            self.vim_recording = Some(Vec::new());
        }
        if let Some(rec) = self.vim_recording.as_mut() {
            rec.push(key);
        }
    }

    /// The change is over: keep its keys for `.`.
    pub(super) fn viewer_end_record(&mut self) {
        if let Some(rec) = self.vim_recording.take() {
            if !rec.is_empty() {
                self.vim_last_change = Some(rec);
            }
        }
    }

    /// `m{a-z}` sets a mark, `'{a-z}` and `` `{a-z} `` jump to it.
    ///
    /// Per file: a mark set in one file is not somewhere to land in another,
    /// and silently jumping to line 200 of a different document is worse than
    /// saying there is no such mark here.
    pub(super) fn viewer_mark_key(&mut self, key: KeyEvent) -> bool {
        let KeyCode::Char(c) = key.code else { return false };
        if key.modifiers.contains(KeyModifiers::CONTROL)
            || key.modifiers.contains(KeyModifiers::ALT)
        {
            return false;
        }
        let ready = matches!(
            &self.popup,
            Popup::Viewer { editing: false, find_input: None, sub_input: None, .. }
        );
        if !ready {
            return false;
        }
        // …and not when the quote is a text object rather than a mark: `ci'`
        // ends in the same character `'a` begins with, and the operator
        // waiting for an object is what tells the two apart. This ran first,
        // so every `ca'` and `di\`` was read as a half-typed mark jump.
        if self.vim_obj.is_some() || self.vim_wait.is_some() {
            return false;
        }
        // Waiting for the letter after `m`, `'` or a backtick.
        if let Some(what) = self.vim_mark_wait.take() {
            if !c.is_ascii_alphabetic() {
                return true; // an abandoned mark command, not a stray edit
            }
            let path = match &self.popup {
                Popup::Viewer { path, .. } => path.clone(),
                _ => return true,
            };
            match what {
                'm' => {
                    if let Popup::Viewer { line, col, .. } = &self.popup {
                        self.vim_marks.insert((path, c), (*line, *col));
                    }
                    self.message =
                        Some(if self.lang == Lang::Ja { format!("マーク {c}") } else { format!("mark {c}") });
                }
                _ => {
                    let exact = what == '`';
                    match self.vim_marks.get(&(path, c)).copied() {
                        Some((l, col)) => {
                            self.viewer_note_jump();
                            if let Popup::Viewer { line, col: cc, goal, view, .. } = &mut self.popup {
                                *line = l.min(view.lines.len().saturating_sub(1));
                                let len =
                                    view.lines.get(*line).map(|s| s.chars().count()).unwrap_or(0);
                                // `'a` is the line, backtick-a the exact spot.
                                *cc = if exact { col.min(len) } else { 0 };
                                *goal = *cc;
                            }
                        }
                        None => {
                            self.message = Some(if self.lang == Lang::Ja {
                                format!("マーク {c} はこのファイルにありません")
                            } else {
                                format!("no mark {c} in this file")
                            })
                        }
                    }
                }
            }
            return true;
        }
        if matches!(c, 'm' | '\'' | '`') {
            self.vim_mark_wait = Some(c);
            return true;
        }
        false
    }

    /// Remember where the cursor is, before a jump that could be hard to find
    /// the way back from. `Ctrl+O` walks back through these, `Ctrl+I` forward.
    pub(crate) fn viewer_note_jump(&mut self) {
        let Popup::Viewer { path, line, col, .. } = &self.popup else { return };
        let here = (path.clone(), *line, *col);
        // A new jump discards anything Ctrl+O had walked back past, as vi does.
        self.vim_jumps.truncate(self.vim_jump_at);
        if self.vim_jumps.last() == Some(&here) {
            return;
        }
        self.vim_jumps.push(here);
        const KEEP: usize = 100;
        if self.vim_jumps.len() > KEEP {
            self.vim_jumps.remove(0);
        }
        self.vim_jump_at = self.vim_jumps.len();
    }

    /// `Ctrl+O` / `Ctrl+I` — back and forward through those places.
    pub(crate) fn viewer_jump_list(&mut self, back: bool) {
        let Popup::Viewer { path, line, col, .. } = &self.popup else { return };
        let (path, here) = (path.clone(), (*line, *col));
        if back {
            if self.vim_jump_at == 0 {
                self.message = Some(tr(self.lang, "no older place", "これ以上戻れません").into());
                return;
            }
            // Stepping back for the first time keeps where we are, so Ctrl+I
            // has somewhere to return to.
            if self.vim_jump_at == self.vim_jumps.len() {
                self.vim_jumps.push((path.clone(), here.0, here.1));
            }
            self.vim_jump_at -= 1;
        } else {
            if self.vim_jump_at + 1 >= self.vim_jumps.len() {
                self.message = Some(tr(self.lang, "no newer place", "これ以上進めません").into());
                return;
            }
            self.vim_jump_at += 1;
        }
        let Some((p, l, c)) = self.vim_jumps.get(self.vim_jump_at).cloned() else { return };
        if p != path {
            self.message = Some(tr(self.lang, "that place is in another file", "別のファイルの位置です").into());
            return;
        }
        if let Popup::Viewer { line, col, goal, view, .. } = &mut self.popup {
            *line = l.min(view.lines.len().saturating_sub(1));
            let len = view.lines.get(*line).map(|s| s.chars().count()).unwrap_or(0);
            *col = c.min(len);
            *goal = *col;
        }
    }

    /// `J` and `gJ` — the next line pulled up onto this one, with a single
    /// space between them or with nothing at all. A count joins that many
    /// lines, and a `V` selection joins all of them, as vi does.
    pub(crate) fn viewer_join(&mut self, space: bool) {
        let n = self.viewer_take_count().max(2);
        if let Popup::Viewer { view, undo, redo, line, col, goal, dirty, hl, visual, anchor, .. } =
            &mut self.popup
        {
            let lines = &mut view.lines;
            // Over a selection it is every line of it; otherwise this line
            // and the next (or the next `n`).
            let (first, last) = match visual {
                Some(_) => (anchor.0.min(*line), anchor.0.max(*line)),
                None => (*line, (*line + n - 1).min(lines.len().saturating_sub(1))),
            };
            if last <= first || first >= lines.len() {
                *visual = None;
                return;
            }
            push_viewer_undo(undo, redo, lines, *line, *col);
            let last = last.min(lines.len() - 1);
            let mut out = lines[first].trim_end().to_string();
            for l in lines[first + 1..=last].iter() {
                let tail = l.trim_start();
                *col = out.chars().count();
                if out.is_empty() {
                    out = tail.to_string();
                } else if tail.is_empty() {
                    // Nothing to add, and nothing to separate it from.
                } else if space {
                    out.push(' ');
                    out.push_str(tail);
                } else {
                    out.push_str(tail);
                }
            }
            lines.drain(first + 1..=last);
            lines[first] = out;
            *line = first;
            *goal = *col;
            *visual = None;
            *dirty = true;
            hl.clear();
        }
    }
}
