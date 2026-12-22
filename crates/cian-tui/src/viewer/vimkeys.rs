//! ビューアの vim のキー（回数・移動・演算子・マーク・ジャンプ）を扱う。

use super::*;

impl App {
    /// vi の演算子の書き方（`{回数}{d|c|y}{回数}{移動}`、`{d|c|y}{i|a}{対象}`、`f` の系統）を処理する。
    /// `c`・`y`・`f` などを演算子と移動に使うため、ほかのキーより先に呼ぶ。処理した場合は true を返す。
    pub(crate) fn viewer_vim_key(&mut self, key: KeyEvent) -> bool {
        let m = key.modifiers;
        if m.contains(KeyModifiers::CONTROL) || m.contains(KeyModifiers::ALT) {
            return false;
        }
        let KeyCode::Char(c) = key.code else { return false };
        // `z` か `g` の次のキーを待つ間は処理しない。先に読むと、`zt` の `t` が文字を探す移動になる。
        if matches!(self.popup, Popup::Viewer { pending: Some('z' | 'g'), .. }) {
            return false;
        }
        // 文字の入力中は処理しない。選択中の `d`・`c`・`y` はビューアの別の処理が受け持つ。
        // `viw` の `i` と `a` だけは、選択中でも処理する。処理しないと、入力の開始と読まれて `w` がファイルに入る。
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

        // `f` / `t` の後の文字を受け取る。単独の移動と、`df,` のような演算子の後の移動がある。
        if let Some(fkey) = self.vim_wait.take() {
            self.vim_last_find = Some((fkey, c));
            return self.viewer_run_motion(fkey, Some(c));
        }
        // `i` / `a` の後の、対象を表す文字を受け取る。
        if let Some(around) = self.vim_obj.take() {
            return self.viewer_object_key(around, c, selecting);
        }

        let op = self.viewer_pending_op();
        // 演算子と移動の間の回数（`d2w` の `2`）を読む。`0` は、回数の1桁目では行頭への移動として扱う。
        if op.is_some() && c.is_ascii_digit() && (c != '0' || self.viewer_count_started()) {
            if let Popup::Viewer { count, .. } = &mut self.popup {
                let d = c as usize - '0' as usize;
                *count = Some(count.unwrap_or(0).saturating_mul(10) + d);
            }
            return true;
        }
        // 演算子を始める。`dd`・`cc`・`yy` と重ねた場合は、行を対象にする。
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
        // `i` / `a` は、演算子の後か選択中だけ対象の指定になる。ほかの場合は入力の開始である。
        if (op.is_some() || selecting) && matches!(c, 'i' | 'a') {
            self.vim_obj = Some(c);
            return true;
        }
        // `f` の系統は、次に文字を1つ受け取る。
        if matches!(c, 'f' | 'F' | 't' | 'T') {
            self.vim_wait = Some(c);
            return true;
        }
        // `;` と `,` は、直前の文字の検索を同じ向きと逆の向きに繰り返す。
        if matches!(c, ';' | ',') {
            return self.viewer_repeat_find(c);
        }
        // 演算子の後のキーが移動でない場合は、演算子を取り消す。押し間違いで文字が消えるのを防ぐためである。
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

    /// 回数の入力が始まっているかを返す。始まる前の `0` は行頭への移動である。
    pub(super) fn viewer_count_started(&self) -> bool {
        matches!(&self.popup, Popup::Viewer { count: Some(_), .. })
    }

    /// 移動を待っている演算子があれば返す。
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

    /// カーソルの位置と全部の行をコピーして返す。借用を残さず、呼び出し元が続けて編集できるようにする。
    pub(super) fn viewer_where(&self) -> ((usize, usize), Vec<String>) {
        match &self.popup {
            Popup::Viewer { line, col, view, .. } => ((*line, *col), view.lines.clone()),
            _ => ((0, 0), Vec::new()),
        }
    }

    /// `key` を移動として実行する。演算子が待っていれば、移動した範囲を演算子に渡す。
    /// 移動のキーでない場合は false を返す。
    pub(super) fn viewer_run_motion(&mut self, key: char, arg: Option<char>) -> bool {
        let op = self.viewer_pending_op();
        let n = self.viewer_take_count();
        let (at, lines) = self.viewer_where();
        // 単語の上の `cw` は `ce` と同じに扱う。vi と同じく、単語の後ろの空白を残すためである。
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

    /// `span` の範囲を削除・変更・コピーする。`c` は削除した位置で入力を始める点だけが `d` と違う。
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
        // クリップボードにも入れる。入れないと、`p` が `dw` で消した文ではなく前のコピーを貼る。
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
                        // `cc` は行を空にして残す。元の位置に、代わりの文を入力するためである。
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

    /// コピーとして記録するために、`span` の範囲の文字列を返す。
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

    /// `:g <正規表現>` は一致した行を削除し、`:v <正規表現>` は一致した行だけを残す。
    /// ビューアの `:g/…/d` と同じ処理を使い、1回の取り消しで元に戻せる。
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

    /// `.`：直前の変更を繰り返す。結果ではなくキーを記録して再生する。
    /// 演算子・回数・移動と `c` で入力した文も含めて、キーを押した場合と同じ結果にするためである。
    pub(crate) fn viewer_repeat_change(&mut self) {
        let Some(keys) = self.vim_last_change.clone() else {
            self.message = Some(tr(self.lang, "nothing to repeat yet", "繰り返す変更がありません").into());
            return;
        };
        // 再生中のキーは記録しない。記録すると、`.` の内容が再生したキーで書き換わる。
        self.vim_replaying = true;
        for k in keys {
            let _ = self.handle_viewer_key_inner(k);
        }
        self.vim_replaying = false;
    }

    /// 変更のキーの記録を始めるか、続ける。
    pub(super) fn viewer_record(&mut self, key: KeyEvent, start: bool) {
        if start && self.vim_recording.is_none() {
            self.vim_recording = Some(Vec::new());
        }
        if let Some(rec) = self.vim_recording.as_mut() {
            rec.push(key);
        }
    }

    /// 変更が終わったら、記録したキーを `.` のために残す。
    pub(super) fn viewer_end_record(&mut self) {
        if let Some(rec) = self.vim_recording.take() {
            if !rec.is_empty() {
                self.vim_last_change = Some(rec);
            }
        }
    }

    /// `m{a-z}` で位置に印を付け、`'{a-z}` と `` `{a-z} `` で印へ移る。
    /// 印はファイルごとに持ち、別のファイルの行番号へ移動するのを防ぐ。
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
        // 対象か検索の文字を待つ間の引用符は、印のキーとして扱わない。扱うと、`ci'` の `'` が印への移動になる。
        if self.vim_obj.is_some() || self.vim_wait.is_some() {
            return false;
        }
        // `m`・`'`・`` ` `` の後の、印の名前を受け取る。
        if let Some(what) = self.vim_mark_wait.take() {
            if !c.is_ascii_alphabetic() {
                return true; // 名前が英字でない場合は、印の操作を取り消す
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
                                // `'a` は行の先頭へ、`` `a `` は印を付けた桁へ移る。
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

    /// 離れた位置へ移る前に、今の位置を記録する。`Ctrl+O` で前へ、`Ctrl+I` で後へたどれる。
    pub(crate) fn viewer_note_jump(&mut self) {
        let Popup::Viewer { path, line, col, .. } = &self.popup else { return };
        let here = (path.clone(), *line, *col);
        // 新しく移動した場合は、vi と同じく、`Ctrl+O` で戻った位置より後の記録を消す。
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

    /// `Ctrl+O` / `Ctrl+I`：記録した位置を前後にたどる。
    pub(crate) fn viewer_jump_list(&mut self, back: bool) {
        let Popup::Viewer { path, line, col, .. } = &self.popup else { return };
        let (path, here) = (path.clone(), (*line, *col));
        if back {
            if self.vim_jump_at == 0 {
                self.message = Some(tr(self.lang, "no older place", "これ以上戻れません").into());
                return;
            }
            // 最初に戻るときに今の位置を記録し、`Ctrl+I` で帰れるようにする。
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

    /// `J` と `gJ`：次の行を今の行につなぐ。`J` は間に空白を1つ入れ、`gJ` は入れない。
    /// vi と同じく、回数を付けた場合は回数分の行、選択中は選択した全部の行をつなぐ。
    pub(crate) fn viewer_join(&mut self, space: bool) {
        let n = self.viewer_take_count().max(2);
        if let Popup::Viewer { view, undo, redo, line, col, goal, dirty, hl, visual, anchor, .. } =
            &mut self.popup
        {
            let lines = &mut view.lines;
            // 選択中は選択した全部の行、ほかの場合は今の行から回数分の行を対象にする。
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
                    // つなぐ文字が無いため、空白も入れない。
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
