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
        let mut entered_editing = false;
        let mut consumed = false;
        let mut block_prompt: Option<crate::BlockInput> = None;
        // What a visual `d` / `x` took, set once the buffer borrow is over.
        let mut cut_text: Option<String> = None;
        let mut start_replacing = false;
        let mut arm_replace: Option<usize> = None;
        if let Popup::Viewer {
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
        {
            // The change set edits text. A binary view's "lines" are its hex
            // dump — text operators there would edit the rendering, not the
            // file. Hex editing has its own mode behind `i`.
            if view.kind != cian_core::viewer::ViewKind::Text {
                return false;
            }
            let lines = &mut view.lines;
            if lines.is_empty() {
                lines.push(String::new());
            }
            // An interrupted `dd` cancels the operator; the key then acts
            // normally (vim's behaviour for an abandoned operator).
            let was_pending = pending.take();
            let cnt = |count: &mut Option<usize>| count.take().unwrap_or(1).max(1);

            match key.code {
                // `~` — swap the case of the character under the cursor and
                // step over it, so holding it walks a word.
                KeyCode::Char('~') if visual.is_none() => {
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    let n = cnt(count);
                    let mut chars: Vec<char> = lines[*line].chars().collect();
                    for _ in 0..n {
                        let Some(c) = chars.get(*col).copied() else { break };
                        let swapped: String = if c.is_uppercase() {
                            c.to_lowercase().collect()
                        } else {
                            c.to_uppercase().collect()
                        };
                        // A case change can be more than one character (ß), so
                        // splice rather than assign.
                        chars.splice(*col..=*col, swapped.chars());
                        *col = (*col + swapped.chars().count()).min(chars.len());
                    }
                    lines[*line] = chars.into_iter().collect();
                    *goal = *col;
                    *dirty = true;
                    consumed = true;
                }
                // `>>` / `<<` — shift lines by one tab stop. In a `v`/`V`
                // selection a single `>` or `<` does the whole range, which is
                // the shape everyone actually uses it in.
                KeyCode::Char('>') | KeyCode::Char('<') => {
                    let out = key.code == KeyCode::Char('>');
                    let (from, to) = match visual.take() {
                        Some(_) => {
                            let (s, e) = crate::util::order_pos(*anchor, (*line, *col));
                            (s.0, e.0.min(lines.len() - 1))
                        }
                        None => {
                            let n = cnt(count);
                            (*line, (*line + n - 1).min(lines.len() - 1))
                        }
                    };
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    let width = cian_core::viewer::tab_width().max(1);
                    let pad = " ".repeat(width);
                    for l in lines[from..=to].iter_mut() {
                        if out {
                            if !l.is_empty() {
                                l.insert_str(0, &pad);
                            }
                        } else if l.starts_with('\t') {
                            // Take back one stop, whether it is a tab or spaces.
                            l.remove(0);
                        } else {
                            let take = l.chars().take(width).take_while(|c| *c == ' ').count();
                            l.drain(..take);
                        }
                    }
                    *line = from;
                    *col = 0;
                    *goal = 0;
                    *dirty = true;
                    consumed = true;
                }
                // dd — delete N whole lines. First d only arms the operator.
                KeyCode::Char('d') if visual.is_none() => {
                    if was_pending != Some('d') {
                        *pending = Some('d');
                        return true;
                    }
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    let n = cnt(count).min(lines.len() - *line);
                    lines.drain(*line..*line + n);
                    if lines.is_empty() {
                        lines.push(String::new());
                    }
                    *line = (*line).min(lines.len() - 1);
                    *col = 0;
                    *goal = 0;
                    *dirty = true;
                    consumed = true;
                }
                // d / x in visual mode — cut the selection. Cut, not just
                // delete: what was taken goes to the clipboard, so `p` puts it
                // back. It used to vanish, which made `x` then `p` paste
                // whatever had been copied before it.
                KeyCode::Char('d') | KeyCode::Char('x') if visual.is_some() => {
                    let mode = visual.take().unwrap();
                    cut_text = Some(match mode {
                        ViewVisual::Line => {
                            let (a, b) = (
                                anchor.0.min(*line),
                                anchor.0.max(*line).min(lines.len() - 1),
                            );
                            lines[a..=b].join("\n") + "\n"
                        }
                        ViewVisual::Char => {
                            let (s, e) = crate::util::order_pos(*anchor, (*line, *col));
                            crate::util::viewer_charwise(lines, s, e)
                        }
                        ViewVisual::Block => {
                            let b = cian_core::textops::Block::between(lines, *anchor, (*line, *col));
                            cian_core::textops::block_text(lines, b).join("\n")
                        }
                    });
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    let (s, e) = crate::util::order_pos(*anchor, (*line, *col));
                    match mode {
                        ViewVisual::Line => {
                            lines.drain(s.0..=e.0.min(lines.len() - 1));
                            if lines.is_empty() {
                                lines.push(String::new());
                            }
                            *line = s.0.min(lines.len() - 1);
                            *col = 0;
                        }
                        ViewVisual::Char => {
                            let head: String =
                                lines[s.0].chars().take(s.1).collect();
                            let tail: String =
                                lines[e.0.min(lines.len() - 1)].chars().skip(e.1 + 1).collect();
                            lines.drain(s.0..=e.0.min(lines.len() - 1));
                            lines.insert(s.0, head + &tail);
                            *line = s.0;
                            *col = s.1.min(lines[s.0].chars().count());
                        }
                        ViewVisual::Block => {
                            let b = cian_core::textops::Block::between(lines, *anchor, (*line, *col));
                            *lines = cian_core::textops::block_delete(lines, b);
                            *line = b.top;
                            *col = b.left;
                        }
                    }
                    *goal = *col;
                    *dirty = true;
                    consumed = true;
                }
                // I / A / c on a rectangle: type once, land on every line.
                KeyCode::Char(k @ ('I' | 'A' | 'c'))
                    if *visual == Some(ViewVisual::Block) =>
                {
                    let b = cian_core::textops::Block::between(lines, *anchor, (*line, *col));
                    // After `$` the rectangle is ragged: `A` appends to the
                    // end of each line rather than at a shared column, which
                    // is how the same text lands on the end of lines that are
                    // not the same length.
                    let kind = match (k, *block_eol) {
                        ('A', true) => crate::BlockEdit::LineEnd,
                        ('I', _) => crate::BlockEdit::Insert,
                        ('A', _) => crate::BlockEdit::Append,
                        _ => crate::BlockEdit::Replace,
                    };
                    *visual = None;
                    block_prompt = Some(crate::BlockInput { block: b, kind, text: String::new() });
                    consumed = true;
                }
                // …and on a line selection, where they mean the start of each
                // line and the end of each line. Vim reserves these for the
                // rectangle, but "put a comma on the end of all of these" is
                // asked for far more often than a column is, and V is the
                // easier selection to make.
                KeyCode::Char(k @ ('I' | 'A')) if *visual == Some(ViewVisual::Line) => {
                    let b = cian_core::textops::Block {
                        top: (*line).min(anchor.0),
                        bottom: (*line).max(anchor.0),
                        left: 0,
                        right: 0,
                    };
                    let kind = if k == 'I' {
                        crate::BlockEdit::LineStart
                    } else {
                        crate::BlockEdit::LineEnd
                    };
                    *visual = None;
                    block_prompt = Some(crate::BlockInput { block: b, kind, text: String::new() });
                    consumed = true;
                }
                // x — delete N characters under the cursor.
                KeyCode::Char('x') => {
                    let len = lines[*line].chars().count();
                    if *col < len {
                        push_viewer_undo(undo, redo, lines, *line, *col);
                        let n = cnt(count).min(len - *col);
                        let chs: Vec<char> = lines[*line].chars().collect();
                        lines[*line] =
                            chs[..*col].iter().chain(chs[*col + n..].iter()).collect();
                        let new_len = len - n;
                        *col = (*col).min(new_len.saturating_sub(1));
                        *goal = *col;
                        *dirty = true;
                    }
                    consumed = true;
                }
                // D — delete to the end of the line.
                KeyCode::Char('D') => {
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    let head: String = lines[*line].chars().take(*col).collect();
                    lines[*line] = head;
                    *col = (*col).min(lines[*line].chars().count().saturating_sub(1));
                    *goal = *col;
                    *dirty = true;
                    consumed = true;
                }

                // o / O — open a line below/above and start typing.
                KeyCode::Char('o') if visual.is_none() => {
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    lines.insert(*line + 1, String::new());
                    *line += 1;
                    (*col, *goal) = (0, 0);
                    (*editing, *dirty) = (true, true);
                    entered_editing = true;
                    consumed = true;
                }
                KeyCode::Char('O') => {
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    lines.insert(*line, String::new());
                    (*col, *goal) = (0, 0);
                    (*editing, *dirty) = (true, true);
                    entered_editing = true;
                    consumed = true;
                }
                // a — insert after the cursor (i's sibling; A stays Coding).
                KeyCode::Char('a') if visual.is_none() => {
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    *col = (*col + 1).min(lines[*line].chars().count());
                    *goal = *col;
                    *editing = true;
                    entered_editing = true;
                    consumed = true;
                }
                // A — append at the end of the line. It used to be the AI's
                // "explain this code", which moved to the menu; the key it
                // was borrowing goes back to vi.
                KeyCode::Char('A') if visual.is_none() => {
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    *col = lines[*line].chars().count();
                    *goal = *col;
                    *editing = true;
                    entered_editing = true;
                    consumed = true;
                }
                // C — change to the end of the line, which is `c$` with one
                // key. What it takes goes to the clipboard, as `d` and `x` do.
                KeyCode::Char('C') if visual.is_none() => {
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    let chs: Vec<char> = lines[*line].chars().collect();
                    cut_text = Some(chs[(*col).min(chs.len())..].iter().collect());
                    lines[*line] = chs[..(*col).min(chs.len())].iter().collect();
                    *editing = true;
                    entered_editing = true;
                    (*dirty, consumed) = (true, true);
                }
                // s — substitute: take the character under the cursor (or
                // `3s`, three of them) and type in its place.
                KeyCode::Char('s') if visual.is_none() => {
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    let n = cnt(count);
                    let mut chs: Vec<char> = lines[*line].chars().collect();
                    let end = (*col + n).min(chs.len());
                    if *col < chs.len() {
                        cut_text = Some(chs[*col..end].iter().collect());
                        chs.drain(*col..end);
                        lines[*line] = chs.into_iter().collect();
                    }
                    *editing = true;
                    entered_editing = true;
                    (*dirty, consumed) = (true, true);
                }
                // S — the line's contents, replaced. `cc` in one key.
                KeyCode::Char('S') if visual.is_none() => {
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    cut_text = Some(lines[*line].clone() + "\n");
                    // The indent stays: vi keeps it, and a line being retyped
                    // in code is nearly always retyped at the same depth.
                    let indent: String =
                        lines[*line].chars().take_while(|c| c.is_whitespace()).collect();
                    *col = indent.chars().count();
                    lines[*line] = indent;
                    *goal = *col;
                    *editing = true;
                    entered_editing = true;
                    (*dirty, consumed) = (true, true);
                }
                // r — stamp one character (or `3rx`, three) over what is
                // there. `r` used to open cian's own replace prompt; that is
                // `:r`, and the replace bar has taken the job besides.
                KeyCode::Char('r') if visual.is_none() => {
                    arm_replace = Some(cnt(count));
                    consumed = true;
                }
                // R — overwrite from here until Esc.
                KeyCode::Char('R') if visual.is_none() => {
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    *editing = true;
                    start_replacing = true;
                    entered_editing = true;
                    consumed = true;
                }
                // I — insert at the first non-blank of the line.
                KeyCode::Char('I') => {
                    push_viewer_undo(undo, redo, lines, *line, *col);
                    *col = lines[*line]
                        .chars()
                        .position(|c| !c.is_whitespace())
                        .unwrap_or(0);
                    *goal = *col;
                    *editing = true;
                    entered_editing = true;
                    consumed = true;
                }
                // u — undo the last change (Ctrl+u still scrolls). Ctrl+Z is
                // the same step under the name the rest of the world gives
                // it, and goes through the same function.
                KeyCode::Char('u') => {
                    if !undo_step(undo, redo, lines, line, col, goal, dirty) {
                        self.message = Some(tr(
                            self.lang,
                            "already at oldest change",
                            "これ以上戻れません",
                        ).into());
                        return true;
                    }
                    consumed = true;
                }
                _ => return false,
            }
            if consumed {
                // The buffer changed shape: stale highlight, cursor may be
                // off-screen.
                hl.clear();
                let last = view.lines.len().saturating_sub(1);
                *line = (*line).min(last);
                clamp_scroll(*line, scroll, body_h);
            }
        }
        // A cut is a copy that also removes: `p` has to find it, and so does
        // every other program, which is what `y` and Ctrl+X already promise.
        if let Some(n) = arm_replace {
            self.vim_replace = Some(n);
        }
        if start_replacing {
            if let Popup::Viewer { replacing, .. } = &mut self.popup {
                *replacing = true;
            }
        }
        if let Some(text) = cut_text.filter(|t| !t.is_empty()) {
            if let Some(cb) = self.clipboard.as_mut() {
                let _ = cb.set_text(text.clone());
            }
            self.yank = Some(text);
        }
        if let Some(b) = block_prompt {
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
        if entered_editing {
            self.entered_editing_message();
        }
        consumed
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
        // Notepad has no mode to leave, so Esc means the thing it means in
        // every other editor: drop the selection. With nothing selected it
        // falls through to the panel's own way out, which still refuses to
        // discard unsaved work.
        if key.code == KeyCode::Esc && self.notepad_keys() {
            self.notepad_typing = false;
            let had = matches!(self.popup, Popup::Viewer { visual: Some(_), .. });
            if had {
                if let Popup::Viewer { visual, .. } = &mut self.popup {
                    *visual = None;
                }
                // A press that did something is not a press asking to leave,
                // so it does not count toward the three.
                self.viewer_escapes = 0;
                return Ok(());
            }
            // Three in a row is the way out everywhere else in cian, and it is
            // what hands already know. One press closing the file would make
            // Esc the most dangerous key on the keyboard in the one grammar
            // where it is pressed by reflex.
            self.viewer_way_out(3);
            return Ok(());
        }
        if key.code == KeyCode::Esc {
            if let Popup::Viewer { editing, replacing, .. } = &mut self.popup {
                *editing = false;
                *replacing = false;
            }
            self.message = Some(tr(self.lang, "left edit mode", "編集モード終了").into());
            return Ok(());
        }
        // Everything below this line is notepad's: selection with Shift, word
        // steps with Ctrl, and a selection that a keystroke replaces. In vim
        // these keys belong to normal mode, which is reached by leaving the
        // editor rather than by holding a modifier.
        if self.notepad_keys() && self.notepad_editor_key(key)? {
            return Ok(());
        }
        let overwrite = matches!(self.popup, Popup::Viewer { replacing: true, .. });
        // `jj` is vim's mapping, so it applies where vim's grammar does.
        // Notepad has no mode to leave and typing two j's there means two j's.
        let vi = !self.notepad_keys();
        let mut jj = false;
        let body_h = (self.viewer_rect.height as usize).max(1).saturating_sub(1).max(1);
        if let Popup::Viewer { view, line, col, scroll, goal, dirty, hl, .. } = &mut self.popup {
            // Any edit invalidates the cached highlight; it recomputes on exit.
            hl.clear();
            let lines = &mut view.lines;
            if lines.is_empty() {
                lines.push(String::new());
            }
            let line_chars = |lines: &[String], l: usize| -> Vec<char> { lines[l].chars().collect() };
            let last_line = lines.len().saturating_sub(1);
            *line = (*line).min(last_line);
            let cur_len = lines[*line].chars().count();
            *col = (*col).min(cur_len);
            match key.code {
                KeyCode::Char(c) if !ctrl => {
                    let mut chs = line_chars(lines, *line);
                    // `R` overwrites; `i` pushes what is there to the right.
                    // Past the end of the line the two are the same thing,
                    // which is what vi does too.
                    if overwrite && *col < chs.len() {
                        chs[*col] = c;
                    } else {
                        chs.insert(*col, c);
                    }
                    lines[*line] = chs.into_iter().collect();
                    *col += 1;
                    *dirty = true;
                    // …unless those two characters were the way out.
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
                    *dirty = true;
                }
                KeyCode::Enter => {
                    let chs = line_chars(lines, *line);
                    let head: String = chs[..*col].iter().collect();
                    let tail: String = chs[*col..].iter().collect();
                    lines[*line] = head;
                    lines.insert(*line + 1, tail);
                    *line += 1;
                    *col = 0;
                    *dirty = true;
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
                    *dirty = true;
                }
                KeyCode::Delete => {
                    let chs = line_chars(lines, *line);
                    if *col < chs.len() {
                        let mut chs = chs;
                        chs.remove(*col);
                        lines[*line] = chs.into_iter().collect();
                        *dirty = true;
                    } else if *line + 1 < lines.len() {
                        let next = lines.remove(*line + 1);
                        lines[*line].push_str(&next);
                        *dirty = true;
                    }
                }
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
            *goal = *col;
            // Keep the cursor on screen (the render also follows it).
            clamp_scroll(*line, scroll, body_h);
        }
        // Exactly what Esc does above, said the other way. Written here rather
        // than by synthesising an Esc key, because a synthetic key would also
        // walk the notepad branch and the three-press way out.
        if jj {
            if let Popup::Viewer { editing, replacing, .. } = &mut self.popup {
                *editing = false;
                *replacing = false;
            }
            self.message = Some(tr(self.lang, "left edit mode", "編集モード終了").into());
        }
        Ok(())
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
                    // Advance to the next nibble, wrapping to the next row.
                    if nib < 31 && byte_of(*line, nib + 1) == *line * 16 + nib.div_ceil(2) {
                        nib += 1;
                    } else if cur_byte < last_byte {
                        *line += 1;
                        nib = 0;
                    }
                }
                KeyCode::Char('l') | KeyCode::Right => {
                    if nib < 31 && byte_of(*line, nib + 1) == *line * 16 + nib.div_ceil(2) {
                        nib += 1;
                    } else if cur_byte < last_byte {
                        *line += 1;
                        nib = 0;
                    }
                }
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
