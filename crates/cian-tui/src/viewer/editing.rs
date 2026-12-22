//! エディタの編集（演算子・矩形の編集・挿入のキー・16進のエディタ）を扱う。

use super::*;

impl App {
    /// Keep the cursor line on screen after a jump.
    pub(super) fn scroll_viewer_to_cursor(&mut self) {
        let body_h = (self.viewer_rect.height as usize).max(1);
        if let Popup::Viewer { line, scroll, view, .. } = &mut self.popup {
            let n = view.lines.len();
            clamp_scroll(*line, scroll, body_h);
            *scroll = (*scroll).min(n.saturating_sub(body_h));
        }
        self.clamp_viewer_hscroll();
    }

    /// The "editing — …" status line, shared by every way into the editor.
    pub(super) fn entered_editing_message(&mut self) {
        self.message = Some(tr(
            self.lang,
            "editing. type to insert, Ctrl+S save, Esc leave",
            "編集中。入力で挿入, Ctrl+S 保存, Esc 終了",
        ).into());
    }

    /// vim's small change set from the viewer's normal mode: `x`, `dd`, `D`,
    /// `J`, `o`/`O`, `a`, `I` and `u` (undo), on an editable non-preview file.
    /// Returns true when the key was consumed.
    ///
    /// Two deliberate deviations, because existing bindings win: `A` stays
    /// append-at-end (`$` then `a`), and on non-editable
    /// views `d`/`u` keep their pager scrolling — here they are operator and
    /// undo, with Ctrl+d/Ctrl+u still scrolling as in vim.
    pub(super) fn viewer_edit_operator(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::CONTROL) || key.modifiers.contains(KeyModifiers::ALT)
        {
            return false;
        }
        let body_h = (self.viewer_rect.height as usize).max(1);
        let mut after = OpAfter::default();
        let Popup::Viewer {
            view,
            line,
            col,
            goal,
            scroll,
            visual,
            anchor,
            count,
            pending,
            dirty,
            editing,
            undo,
            redo,
            hl,
            block_eol,
            editable: true,
            preview: false,
            ..
        } = &mut self.popup
        else {
            return false;
        };
        // 16進の表示の行はダンプのため、テキストの演算子を適用しない。16進の編集は `i` で始める。
        if view.kind != cian_core::viewer::ViewKind::Text {
            return false;
        }
        if view.lines.is_empty() {
            view.lines.push(String::new());
        }
        // 演算子の後に別のキーが来た場合は、演算子を取り消してキーを通常どおり処理する。
        let was_pending = pending.take();
        // 最初の `d` は演算子を待つ状態にするだけである。
        if key.code == KeyCode::Char('d') && visual.is_none() && was_pending != Some('d') {
            *pending = Some('d');
            return true;
        }
        // `u` は最後の変更を取り消す。Ctrl+Z も同じ関数を使う。
        if key.code == KeyCode::Char('u') {
            if !undo_step(undo, redo, &mut view.lines, line, col, goal, dirty) {
                self.message = Some(tr(
                    self.lang,
                    "already at oldest change",
                    "これ以上戻れません",
                ).into());
                return true;
            }
        } else {
            let mut cx = OpCtx {
                lines: &mut view.lines, line, col, goal, visual, anchor, count, dirty, editing, undo, redo,
                block_eol: *block_eol,
            };
            if !cx.reshape(key.code, &mut after) && !cx.start_typing(key.code, &mut after) {
                return false;
            }
        }
        // 行の形が変わったため、構文の色を作り直し、カーソルを画面の中に戻す。
        hl.clear();
        let last = view.lines.len().saturating_sub(1);
        *line = (*line).min(last);
        clamp_scroll(*line, scroll, body_h);
        self.finish_edit_operator(after);
        true
    }

    /// 演算子の後で、置き換えの待ち・上書きの開始・切り取った文字のコピー・矩形の入力欄を処理する。
    fn finish_edit_operator(&mut self, after: OpAfter) {
        if let Some(n) = after.arm_replace {
            self.vim_replace = Some(n);
        }
        if after.start_replacing {
            if let Popup::Viewer { replacing, .. } = &mut self.popup {
                *replacing = true;
            }
        }
        // 切り取った文字はクリップボードにも入れる。`p` とほかのプログラムが貼り付けられるようにするためである。
        if let Some(text) = after.cut_text.filter(|t| !t.is_empty()) {
            if let Some(cb) = self.clipboard.as_mut() {
                let _ = cb.set_text(text.clone());
            }
            self.yank = Some(text);
        }
        if let Some(b) = after.block_prompt {
            let kind = b.kind;
            if let Popup::Viewer { block_input, .. } = &mut self.popup {
                *block_input = Some(Box::new(b));
            }
            self.message = Some(match kind {
                crate::BlockEdit::Insert => tr(self.lang,
                    "type the text to insert down the left edge, Enter to apply",
                    "左端に差し込む文字を入力、Enter で適用").into(),
                crate::BlockEdit::Append => tr(self.lang,
                    "type the text to append at the right edge, Enter to apply",
                    "右端に追記する文字を入力、Enter で適用").into(),
                crate::BlockEdit::LineStart => tr(self.lang,
                    "type the text to put at the start of every line, Enter to apply",
                    "各行の先頭に入れる文字を入力、Enter で適用").into(),
                crate::BlockEdit::LineEnd => tr(self.lang,
                    "type the text to put at the end of every line, Enter to apply",
                    "各行の末尾に付ける文字を入力、Enter で適用").into(),
                crate::BlockEdit::Replace => tr(self.lang,
                    "type what replaces the rectangle, Enter to apply",
                    "矩形を置き換える文字を入力、Enter で適用").into(),
            });
        }
        if after.entered_editing {
            self.entered_editing_message();
        }
    }

    /// Apply the rectangular edit whose text was just typed.
    pub(super) fn finish_block_edit(&mut self) {
        let Some(b) = (if let Popup::Viewer { block_input, .. } = &mut self.popup {
            block_input.take()
        } else {
            None
        }) else {
            return;
        };
        use cian_core::textops as tx;
        let rows = b.block.bottom - b.block.top + 1;
        if let Popup::Viewer { view, undo, redo, dirty, hl, line, col, .. } = &mut self.popup {
            push_viewer_undo(undo, redo, &view.lines, *line, *col);
            view.lines = match b.kind {
                crate::BlockEdit::Insert => tx::block_insert(&view.lines, b.block, &b.text),
                crate::BlockEdit::Append => tx::block_append(&view.lines, b.block, &b.text),
                crate::BlockEdit::Replace => tx::block_replace(&view.lines, b.block, &b.text),
                crate::BlockEdit::LineStart => {
                    tx::line_affix(&view.lines, b.block.top, b.block.bottom, &b.text, false)
                }
                crate::BlockEdit::LineEnd => {
                    tx::line_affix(&view.lines, b.block.top, b.block.bottom, &b.text, true)
                }
            };
            *line = b.block.top;
            *col = b.block.left;
            *dirty = true;
            hl.clear();
        }
        self.message = Some(if self.lang == Lang::Ja {
            format!("{} 行に適用しました", rows)
        } else {
            format!("applied to {rows} line(s)")
        });
    }

    /// The built-in plain-text editor: modeless while `editing` — printable keys
    /// insert, the usual editing/motion keys apply, Ctrl+S saves, Esc leaves.
    pub(super) fn handle_editor_key(&mut self, key: KeyEvent) -> Result<()> {
        if matches!(
            &self.popup,
            Popup::Viewer { view, .. } if view.kind == cian_core::viewer::ViewKind::Binary
        ) {
            return self.handle_hex_editor_key(key);
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && matches!(key.code, KeyCode::Char('s') | KeyCode::Char('S')) {
            self.save_viewer_file();
            return Ok(());
        }
        if key.code == KeyCode::Esc {
            self.editor_escape();
            return Ok(());
        }
        // Shift の選択・Ctrl の単語単位の移動・選択の置き換えは notepad の方式だけで処理する。
        if self.notepad_keys() && self.notepad_editor_key(key)? {
            return Ok(());
        }
        let overwrite = matches!(self.popup, Popup::Viewer { replacing: true, .. });
        // `jj` で編集を抜けるのは vim の方式だけである。notepad の方式では j を2つ入力する。
        let vi = !self.notepad_keys();
        let mut jj = false;
        let body_h = (self.viewer_rect.height as usize).max(1).saturating_sub(1).max(1);
        if let Popup::Viewer { view, line, col, scroll, goal, dirty, hl, .. } = &mut self.popup {
            // 編集すると構文の色が古くなるため、色を消す。編集を抜けると計算し直す。
            hl.clear();
            let lines = &mut view.lines;
            if lines.is_empty() {
                lines.push(String::new());
            }
            *line = (*line).min(lines.len().saturating_sub(1));
            *col = (*col).min(lines[*line].chars().count());
            match editor_type_key(lines, line, col, key.code, ctrl, overwrite, vi) {
                Some(hit_jj) => {
                    *dirty = *dirty || hit_jj.1;
                    jj = hit_jj.0;
                }
                None => editor_move_key(lines, line, col, key.code, body_h),
            }
            *goal = *col;
            // カーソルを画面の中に保つ。
            clamp_scroll(*line, scroll, body_h);
        }
        // `jj` は Esc と同じく編集を抜ける。Esc のキーを作って送ると notepad の処理も通るため、直接書く。
        if jj {
            self.leave_edit_mode();
        }
        Ok(())
    }

    /// 編集中の Esc を処理する。notepad の方式では選択を外し、選択が無ければ3回で閉じる。
    fn editor_escape(&mut self) {
        if !self.notepad_keys() {
            self.leave_edit_mode();
            return;
        }
        self.notepad_typing = false;
        let had = matches!(self.popup, Popup::Viewer { visual: Some(_), .. });
        if had {
            if let Popup::Viewer { visual, .. } = &mut self.popup {
                *visual = None;
            }
            // 選択を外した Esc は、閉じるための3回に数えない。
            self.viewer_escapes = 0;
            return;
        }
        // 1回で閉じると、反射で押す Esc が最も危ないキーになるため、3回で閉じる。
        self.viewer_way_out(3);
    }

    /// 編集モードを抜けて、上書きのモードも解除する。
    fn leave_edit_mode(&mut self) {
        if let Popup::Viewer { editing, replacing, .. } = &mut self.popup {
            *editing = false;
            *replacing = false;
        }
        self.message = Some(tr(self.lang, "left edit mode", "編集モード終了").into());
    }

    /// The hex editor: overwrite-only byte edits on a binary view. Hex digits
    /// rewrite the nibble under the cursor and advance; arrows/hjkl move by
    /// nibble and row; Ctrl+S saves (a `.bak` of the original is written
    /// first); u undoes; Esc leaves. No insert, no delete — offsets never
    /// shift, the file size cannot change, and that is what makes patching a
    /// binary safe enough to offer.
    pub(super) fn handle_hex_editor_key(&mut self, key: KeyEvent) -> Result<()> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && matches!(key.code, KeyCode::Char('s') | KeyCode::Char('S')) {
            self.save_viewer_file();
            return Ok(());
        }
        if key.code == KeyCode::Esc {
            if let Popup::Viewer { editing, .. } = &mut self.popup {
                *editing = false;
            }
            self.message = Some(tr(self.lang, "left hex edit", "hex編集終了").into());
            return Ok(());
        }
        let body_h = (self.viewer_rect.height as usize).max(1).saturating_sub(1).max(1);
        if let Popup::Viewer { view, line, col, scroll, dirty, undo, .. } = &mut self.popup {
            let total = view.raw_bytes().len();
            if total == 0 {
                return Ok(());
            }
            // The cursor walks nibbles: 2 per byte, 16 bytes per dump line.
            let last_byte = total - 1;
            let byte_of = |line: usize, nib: usize| (line * 16 + nib / 2).min(last_byte);
            // Recover the nibble index from the stored (line, col) pair; col
            // holds the nibble index directly (0..32) while hex-editing.
            let mut nib = (*col).min(31);
            let mut cur_byte = byte_of(*line, nib);

            match key.code {
                KeyCode::Char(c @ ('0'..='9' | 'a'..='f' | 'A'..='F')) if !ctrl => {
                    let val = c.to_digit(16).unwrap() as u8;
                    // One undo unit per visit; whole-buffer snapshots would be
                    // heavy here, so the hex path snapshots bytes on demand.
                    if undo.is_empty() {
                        undo.push(crate::ViewerSnap {
                            lines: Vec::new(),
                            line: *line,
                            col: *col,
                            bytes: Some(view.raw_bytes().to_vec()),
                        });
                    }
                    let old = view.raw_bytes()[cur_byte];
                    let new = if nib % 2 == 0 { (old & 0x0F) | (val << 4) } else { (old & 0xF0) | val };
                    view.hex_set_byte(cur_byte, new);
                    *dirty = true;
                    hex_next_nibble(line, &mut nib, cur_byte, last_byte);
                }
                KeyCode::Char('l') | KeyCode::Right => hex_next_nibble(line, &mut nib, cur_byte, last_byte),
                KeyCode::Char('h') | KeyCode::Left => {
                    if nib > 0 {
                        nib -= 1;
                    } else if *line > 0 {
                        *line -= 1;
                        nib = 31;
                    }
                }
                KeyCode::Char('j') | KeyCode::Down => {
                    if (*line + 1) * 16 < total {
                        *line += 1;
                    }
                }
                KeyCode::Char('k') | KeyCode::Up => *line = line.saturating_sub(1),
                KeyCode::PageDown => *line = (*line + body_h).min(total.saturating_sub(1) / 16),
                KeyCode::PageUp => *line = line.saturating_sub(body_h),
                KeyCode::Char('u') => {
                    if let Some(snap) = undo.pop() {
                        if let Some(bytes) = snap.bytes {
                            view.set_raw_bytes(bytes);
                            *line = snap.line;
                            nib = snap.col.min(31);
                            *dirty = false;
                        }
                    } else {
                        self.message = Some(tr(
                            self.lang,
                            "already at oldest change",
                            "これ以上戻れません",
                        ).into());
                        return Ok(());
                    }
                }
                _ => {}
            }
            // Clamp the line to the data and stash the nibble back in `col`.
            *line = (*line).min(total.saturating_sub(1) / 16);
            cur_byte = byte_of(*line, nib);
            let _ = cur_byte;
            *col = nib;
            clamp_scroll(*line, scroll, body_h);
        }
        Ok(())
    }
}

/// 編集の演算子が書き換える、ビューアの状態への参照をまとめる。
struct OpCtx<'a> {
    lines: &'a mut Vec<String>,
    line: &'a mut usize,
    col: &'a mut usize,
    goal: &'a mut usize,
    visual: &'a mut Option<ViewVisual>,
    anchor: &'a mut (usize, usize),
    count: &'a mut Option<usize>,
    dirty: &'a mut bool,
    editing: &'a mut bool,
    undo: &'a mut Vec<ViewerSnap>,
    redo: &'a mut Vec<ViewerSnap>,
    block_eol: bool,
}

/// 演算子を処理した後に、ビューアの状態の外で行うことを表す。
#[derive(Default)]
struct OpAfter {
    entered_editing: bool,
    block_prompt: Option<crate::BlockInput>,
    cut_text: Option<String>,
    start_replacing: bool,
    arm_replace: Option<usize>,
}

impl OpCtx<'_> {
    /// 今の行とカーソルを、取り消しの1単位として記録する。
    fn undo_point(&mut self) {
        push_viewer_undo(self.undo, self.redo, self.lines, *self.line, *self.col);
    }

    /// 入力した回数を取り出す。回数が無ければ1を返す。
    fn times(&mut self) -> usize {
        self.count.take().unwrap_or(1).max(1)
    }

    /// 文字と行を書き換える演算子を処理する。処理した場合に true を返す。
    fn reshape(&mut self, code: KeyCode, after: &mut OpAfter) -> bool {
        match code {
            // `~` はカーソルの字の大文字と小文字を入れ替えて、次の字へ進む。
            KeyCode::Char('~') if self.visual.is_none() => self.swap_case(),
            // `>>` と `<<` は行を1段ずらす。選択中は `>` と `<` の1打で範囲全体をずらす。
            KeyCode::Char('>') | KeyCode::Char('<') => self.shift_lines(code == KeyCode::Char('>')),
            // `dd` は回数の分だけ行を消す。
            KeyCode::Char('d') if self.visual.is_none() => {
                self.undo_point();
                let n = self.times().min(self.lines.len() - *self.line);
                self.lines.drain(*self.line..*self.line + n);
                if self.lines.is_empty() {
                    self.lines.push(String::new());
                }
                *self.line = (*self.line).min(self.lines.len() - 1);
                (*self.col, *self.goal, *self.dirty) = (0, 0, true);
            }
            // 選択中の d と x は切り取りである。`p` で戻せるように、取った文字を記録する。
            KeyCode::Char('d') | KeyCode::Char('x') if self.visual.is_some() => {
                after.cut_text = Some(self.cut_visual());
            }
            KeyCode::Char(k @ ('I' | 'A' | 'c')) if *self.visual == Some(ViewVisual::Block) => {
                let b = cian_core::textops::Block::between(self.lines, *self.anchor, (*self.line, *self.col));
                // `$` の後の `A` は、各行の末尾に足す。長さの違う行の末尾に同じ文字を足すためである。
                let kind = match (k, self.block_eol) {
                    ('A', true) => crate::BlockEdit::LineEnd,
                    ('I', _) => crate::BlockEdit::Insert,
                    ('A', _) => crate::BlockEdit::Append,
                    _ => crate::BlockEdit::Replace,
                };
                *self.visual = None;
                after.block_prompt = Some(crate::BlockInput { block: b, kind, text: String::new() });
            }
            // 行の選択の I と A は、各行の先頭と末尾に文字を入れる。
            KeyCode::Char(k @ ('I' | 'A')) if *self.visual == Some(ViewVisual::Line) => {
                let b = cian_core::textops::Block {
                    top: (*self.line).min(self.anchor.0),
                    bottom: (*self.line).max(self.anchor.0),
                    left: 0,
                    right: 0,
                };
                let kind = if k == 'I' { crate::BlockEdit::LineStart } else { crate::BlockEdit::LineEnd };
                *self.visual = None;
                after.block_prompt = Some(crate::BlockInput { block: b, kind, text: String::new() });
            }
            // x はカーソルから回数の分だけ字を消す。
            KeyCode::Char('x') => {
                let len = self.lines[*self.line].chars().count();
                if *self.col < len {
                    self.undo_point();
                    let n = self.times().min(len - *self.col);
                    let chs: Vec<char> = self.lines[*self.line].chars().collect();
                    self.lines[*self.line] =
                        chs[..*self.col].iter().chain(chs[*self.col + n..].iter()).collect();
                    *self.col = (*self.col).min((len - n).saturating_sub(1));
                    *self.goal = *self.col;
                    *self.dirty = true;
                }
            }
            // D は行末まで消す。
            KeyCode::Char('D') => {
                self.undo_point();
                let head: String = self.lines[*self.line].chars().take(*self.col).collect();
                self.lines[*self.line] = head;
                *self.col = (*self.col).min(self.lines[*self.line].chars().count().saturating_sub(1));
                *self.goal = *self.col;
                *self.dirty = true;
            }
            _ => return false,
        }
        true
    }

    /// カーソルの字から回数の分だけ、大文字と小文字を入れ替える。
    fn swap_case(&mut self) {
        self.undo_point();
        let n = self.times();
        let mut chars: Vec<char> = self.lines[*self.line].chars().collect();
        for _ in 0..n {
            let Some(c) = chars.get(*self.col).copied() else { break };
            let swapped: String = if c.is_uppercase() {
                c.to_lowercase().collect()
            } else {
                c.to_uppercase().collect()
            };
            // 入れ替えると字数が変わる字（ß）があるため、置き換えではなく差し替える。
            chars.splice(*self.col..=*self.col, swapped.chars());
            *self.col = (*self.col + swapped.chars().count()).min(chars.len());
        }
        self.lines[*self.line] = chars.into_iter().collect();
        *self.goal = *self.col;
        *self.dirty = true;
    }

    /// 行をタブ幅の1段だけ右（`out`）か左へずらす。
    fn shift_lines(&mut self, out: bool) {
        let (from, to) = match self.visual.take() {
            Some(_) => {
                let (s, e) = crate::util::order_pos(*self.anchor, (*self.line, *self.col));
                (s.0, e.0.min(self.lines.len() - 1))
            }
            None => {
                let n = self.times();
                (*self.line, (*self.line + n - 1).min(self.lines.len() - 1))
            }
        };
        self.undo_point();
        let width = cian_core::viewer::tab_width().max(1);
        let pad = " ".repeat(width);
        for l in self.lines[from..=to].iter_mut() {
            if out {
                if !l.is_empty() {
                    l.insert_str(0, &pad);
                }
            } else if l.starts_with('\t') {
                l.remove(0);
            } else {
                let take = l.chars().take(width).take_while(|c| *c == ' ').count();
                l.drain(..take);
            }
        }
        (*self.line, *self.col, *self.goal, *self.dirty) = (from, 0, 0, true);
    }

    /// 選択した範囲を切り取り、取った文字を返す。
    fn cut_visual(&mut self) -> String {
        let mode = self.visual.take().unwrap();
        let lines = &mut *self.lines;
        let (anchor, here) = (*self.anchor, (*self.line, *self.col));
        let text = match mode {
            ViewVisual::Line => {
                let (a, b) = (anchor.0.min(here.0), anchor.0.max(here.0).min(lines.len() - 1));
                lines[a..=b].join("\n") + "\n"
            }
            ViewVisual::Char => {
                let (s, e) = crate::util::order_pos(anchor, here);
                crate::util::viewer_charwise(lines, s, e)
            }
            ViewVisual::Block => {
                let b = cian_core::textops::Block::between(lines, anchor, here);
                cian_core::textops::block_text(lines, b).join("\n")
            }
        };
        push_viewer_undo(self.undo, self.redo, lines, here.0, here.1);
        let (s, e) = crate::util::order_pos(anchor, here);
        match mode {
            ViewVisual::Line => {
                lines.drain(s.0..=e.0.min(lines.len() - 1));
                if lines.is_empty() {
                    lines.push(String::new());
                }
                (*self.line, *self.col) = (s.0.min(lines.len() - 1), 0);
            }
            ViewVisual::Char => {
                let head: String = lines[s.0].chars().take(s.1).collect();
                let tail: String = lines[e.0.min(lines.len() - 1)].chars().skip(e.1 + 1).collect();
                lines.drain(s.0..=e.0.min(lines.len() - 1));
                lines.insert(s.0, head + &tail);
                (*self.line, *self.col) = (s.0, s.1.min(lines[s.0].chars().count()));
            }
            ViewVisual::Block => {
                let b = cian_core::textops::Block::between(lines, anchor, here);
                *lines = cian_core::textops::block_delete(lines, b);
                (*self.line, *self.col) = (b.top, b.left);
            }
        }
        *self.goal = *self.col;
        *self.dirty = true;
        text
    }

    /// 行を開く・カーソルを動かすなどの後に入力を始める演算子を処理する。処理した場合に true を返す。
    fn start_typing(&mut self, code: KeyCode, after: &mut OpAfter) -> bool {
        let free = self.visual.is_none();
        match code {
            // `r` は次に打つ字で置き換える。回数の分だけ置き換える。
            KeyCode::Char('r') if free => {
                after.arm_replace = Some(self.times());
                return true;
            }
            KeyCode::Char('o') | KeyCode::Char('a') | KeyCode::Char('A') | KeyCode::Char('C')
            | KeyCode::Char('s') | KeyCode::Char('S') | KeyCode::Char('R')
                if free => {}
            KeyCode::Char('O') | KeyCode::Char('I') => {}
            _ => return false,
        }
        self.undo_point();
        let KeyCode::Char(k) = code else { return false };
        let row = *self.line;
        match k {
            // o と O は、下と上に行を開く。
            'o' => {
                self.lines.insert(row + 1, String::new());
                *self.line += 1;
                (*self.col, *self.goal, *self.dirty) = (0, 0, true);
            }
            'O' => {
                self.lines.insert(row, String::new());
                (*self.col, *self.goal, *self.dirty) = (0, 0, true);
            }
            'a' => {
                *self.col = (*self.col + 1).min(self.lines[row].chars().count());
                *self.goal = *self.col;
            }
            'A' => {
                *self.col = self.lines[row].chars().count();
                *self.goal = *self.col;
            }
            // C は行末までを切り取って入力を始める。
            'C' => {
                let chs: Vec<char> = self.lines[row].chars().collect();
                after.cut_text = Some(chs[(*self.col).min(chs.len())..].iter().collect());
                self.lines[row] = chs[..(*self.col).min(chs.len())].iter().collect();
                *self.dirty = true;
            }
            // s はカーソルから回数の分の字を切り取って入力を始める。
            's' => {
                let n = self.times();
                let mut chs: Vec<char> = self.lines[row].chars().collect();
                let end = (*self.col + n).min(chs.len());
                if *self.col < chs.len() {
                    after.cut_text = Some(chs[*self.col..end].iter().collect());
                    chs.drain(*self.col..end);
                    self.lines[row] = chs.into_iter().collect();
                }
                *self.dirty = true;
            }
            // S は行の中身を切り取り、字下げを残して入力を始める。
            'S' => {
                after.cut_text = Some(self.lines[row].clone() + "\n");
                let indent: String = self.lines[row].chars().take_while(|c| c.is_whitespace()).collect();
                *self.col = indent.chars().count();
                self.lines[row] = indent;
                *self.goal = *self.col;
                *self.dirty = true;
            }
            // R は Esc まで上書きする。
            'R' => after.start_replacing = true,
            // I は行の最初の空白でない字から入力を始める。
            _ => {
                *self.col = self.lines[row].chars().position(|c| !c.is_whitespace()).unwrap_or(0);
                *self.goal = *self.col;
            }
        }
        *self.editing = true;
        after.entered_editing = true;
        true
    }
}

/// 文字の入力・TAB・改行・削除のキーで行を書き換える。処理した場合は（`jj` で抜けたか、変更したか）を返す。
fn editor_type_key(lines: &mut Vec<String>, line: &mut usize, col: &mut usize, code: KeyCode, ctrl: bool, overwrite: bool, vi: bool) -> Option<(bool, bool)> {
    let line_chars = |lines: &[String], l: usize| -> Vec<char> { lines[l].chars().collect() };
    let mut jj = false;
    let mut changed = true;
    match code {
        KeyCode::Char(c) if !ctrl => {
            let mut chs = line_chars(lines, *line);
            // `R` は上書きし、`i` は右へ押し出す。行末より後ろでは同じ動作になる。
            if overwrite && *col < chs.len() {
                chs[*col] = c;
            } else {
                chs.insert(*col, c);
            }
            lines[*line] = chs.into_iter().collect();
            *col += 1;
            // 直前の2字が `jj` なら、2字を消して編集を抜ける。
            if vi && *col >= 2 {
                let chs = line_chars(lines, *line);
                let pair: String = chs[*col - 2..*col].iter().collect();
                if JJ_ESCAPES.contains(&pair.as_str()) {
                    let mut chs = chs;
                    chs.drain(*col - 2..*col);
                    lines[*line] = chs.into_iter().collect();
                    *col -= 2;
                    jj = true;
                }
            }
        }
        KeyCode::Tab => {
            let mut chs = line_chars(lines, *line);
            for _ in 0..4 {
                chs.insert(*col, ' ');
                *col += 1;
            }
            lines[*line] = chs.into_iter().collect();
        }
        KeyCode::Enter => {
            let chs = line_chars(lines, *line);
            let head: String = chs[..*col].iter().collect();
            let tail: String = chs[*col..].iter().collect();
            lines[*line] = head;
            lines.insert(*line + 1, tail);
            *line += 1;
            *col = 0;
        }
        KeyCode::Backspace => {
            if *col > 0 {
                let mut chs = line_chars(lines, *line);
                chs.remove(*col - 1);
                lines[*line] = chs.into_iter().collect();
                *col -= 1;
            } else if *line > 0 {
                let cur = lines.remove(*line);
                *line -= 1;
                *col = lines[*line].chars().count();
                lines[*line].push_str(&cur);
            }
        }
        KeyCode::Delete => {
            let chs = line_chars(lines, *line);
            if *col < chs.len() {
                let mut chs = chs;
                chs.remove(*col);
                lines[*line] = chs.into_iter().collect();
            } else if *line + 1 < lines.len() {
                let next = lines.remove(*line + 1);
                lines[*line].push_str(&next);
            } else {
                changed = false;
            }
        }
        _ => return None,
    }
    Some((jj, changed))
}

/// 矢印・Home・End・PageUp・PageDown でカーソルを移す。
fn editor_move_key(lines: &[String], line: &mut usize, col: &mut usize, code: KeyCode, body_h: usize) {
    let last_line = lines.len().saturating_sub(1);
    let cur_len = lines[*line].chars().count();
    match code {
        KeyCode::Left => {
            if *col > 0 {
                *col -= 1;
            } else if *line > 0 {
                *line -= 1;
                *col = lines[*line].chars().count();
            }
        }
        KeyCode::Right => {
            if *col < cur_len {
                *col += 1;
            } else if *line < last_line {
                *line += 1;
                *col = 0;
            }
        }
        KeyCode::Up => {
            if *line > 0 {
                *line -= 1;
                *col = (*col).min(lines[*line].chars().count());
            }
        }
        KeyCode::Down => {
            if *line < last_line {
                *line += 1;
                *col = (*col).min(lines[*line].chars().count());
            }
        }
        KeyCode::Home => *col = 0,
        KeyCode::End => *col = cur_len,
        KeyCode::PageUp => {
            *line = line.saturating_sub(body_h);
            *col = (*col).min(lines[*line].chars().count());
        }
        KeyCode::PageDown => {
            *line = (*line + body_h).min(last_line);
            *col = (*col).min(lines[*line].chars().count());
        }
        _ => {}
    }
}

/// hex の編集で、カーソルを次の半バイトへ進める。行の末尾では次の行の先頭へ移る。
fn hex_next_nibble(line: &mut usize, nib: &mut usize, cur_byte: usize, last_byte: usize) {
    let byte_of = |line: usize, nib: usize| (line * 16 + nib / 2).min(last_byte);
    if *nib < 31 && byte_of(*line, *nib + 1) == *line * 16 + nib.div_ceil(2) {
        *nib += 1;
    } else if cur_byte < last_byte {
        *line += 1;
        *nib = 0;
    }
}
