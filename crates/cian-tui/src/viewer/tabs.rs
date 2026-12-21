//! ビューアのタブ・分割・差分の表示・検索の移動を扱う。

use super::*;

impl App {
    /// The way out for a hand that just wants the file gone: `n` presses of
    /// the same key in a row does what `:q!` does.
    ///
    /// One press must not — that is why Esc stopped closing at all, and why
    /// a file with unsaved edits in it is worth protecting from a stray
    /// keystroke. Three in a row is not a stray keystroke.
    pub(crate) fn viewer_way_out(&mut self, n: u8) {
        // Silently: the presses in between say nothing. A running count along
        // the bottom of the window, raised by a key pressed in error, is noise
        // on the one occasion it is least wanted — and the ways out are in `?`
        // and on the ✕ in the corner.
        self.viewer_escapes = self.viewer_escapes.saturating_add(1);
        if self.viewer_escapes >= n {
            self.viewer_escapes = 0;
            // Three presses show intent, which is why this way out exists at
            // all — but they do not show intent to *lose* anything, and the
            // hand that finds itself pressing Esc repeatedly is usually the one
            // least sure of what is going on. With unsaved work in the file the
            // third press asks; with none it just goes, because a question with
            // one answer is not worth asking.
            if matches!(self.popup, Popup::Viewer { dirty: true, .. }) {
                self.open_popup(Popup::ConfirmClose { target: crate::CloseTarget::ViewerFile });
                return;
            }
            self.close_viewer_file();
        }
    }

    /// Close the file being read — not the viewer.
    ///
    /// With other files open, in the tab strip or in the other half of a
    /// split, this closes *that one*: the rest are still being read and may
    /// hold unsaved edits. Only the last file closes the viewer itself. Every
    /// way out goes through here — `q`, Esc, `:q`, `:q!`, `:wq` — because a
    /// `:q` that closed the whole viewer took the other half of the split
    /// down with it.
    pub(crate) fn close_viewer_file(&mut self) {
        if !self.viewer_tabs.is_empty() || self.viewer_split.is_some() {
            self.close_viewer_tab();
            return;
        }
        // A docked file leaves the pane it was sitting in; the listing under
        // it never went anywhere.
        self.viewer_dock = None;
        // The last file: the viewer is done, so nothing of it may be left
        // behind. A stale split half would go on hijacking the screen from
        // whatever opened next.
        self.viewer_split = None;
        self.viewer_split_focus = false;
        // If this viewer was opened from a grep hit, go back to the results
        // list so the next hit is one keystroke away; otherwise just close.
        match self.find_return.take() {
            Some(back) => self.popup = *back,
            None => self.popup = Popup::None,
        }
    }

    /// Shift+F8 / Shift+F9: read two files at once, side by side or stacked.
    ///
    /// The other half shows the next open file, or a second view of this one
    /// when it is the only file open — which is the case for a long
    /// configuration file whose top and bottom have to be read together.
    pub(crate) fn split_viewer(&mut self, left_right: bool) {
        if !matches!(self.popup, Popup::Viewer { .. }) {
            return;
        }
        if self.viewer_split.is_some() {
            // Already split: this just changes which way round.
            self.viewer_split_lr = left_right;
            return;
        }
        let other = if self.viewer_tabs.is_empty() {
            self.popup.clone()
        } else {
            // The next tab along, taken out of the strip: it is on screen now,
            // so it is not one of the ones waiting behind.
            let n = self.viewer_tab_count();
            let cur = self.viewer_tab_idx.min(n - 1);
            let mut all = self.viewer_all_tabs();
            let next = (cur + 1) % all.len();
            let other = all.remove(next);
            let back = if next < cur { cur - 1 } else { cur };
            self.viewer_make_active(&mut all, back);
            other
        };
        self.viewer_split = Some(Box::new(other));
        self.viewer_split_lr = left_right;
        self.viewer_split_focus = false;
        self.full_clear = true;
        self.message = Some(tr(self.lang,
            "split. Shift+H/L crosses over, Shift+F10 closes it",
            "分割しました。Shift+H/L で行き来、Shift+F10 で解除します").into());
    }

    /// Shift+F10: back to one file, keeping the one being read.
    pub(crate) fn close_viewer_split(&mut self) {
        let Some(other) = self.viewer_split.take() else { return };
        // The half not in focus goes back to the tab strip rather than being
        // thrown away — it may hold unsaved edits.
        let keep_other = self.viewer_split_focus;
        let (shown, stashed) = if keep_other {
            (*other, std::mem::replace(&mut self.popup, Popup::None))
        } else {
            (std::mem::replace(&mut self.popup, Popup::None), *other)
        };
        self.popup = shown;
        let at = self.viewer_tab_idx.min(self.viewer_tabs.len());
        self.viewer_tabs.insert(at, stashed);
        self.viewer_split_focus = false;
        self.full_clear = true;
        self.message = Some(tr(self.lang, "one file again", "分割を解除しました").into());
    }

    /// Point the keyboard at the other half.
    pub(crate) fn swap_viewer_split(&mut self) {
        let Some(other) = self.viewer_split.as_mut() else { return };
        std::mem::swap(&mut self.popup, other.as_mut());
        self.viewer_split_focus = !self.viewer_split_focus;
    }

    /// How many files the viewer has open, the active one included.
    pub(crate) fn viewer_tab_count(&self) -> usize {
        self.viewer_tabs.len() + usize::from(matches!(self.popup, Popup::Viewer { .. }))
    }

    /// Every open viewer in order, with the active one put back where it
    /// belongs. Taking `self.popup` out is what makes the ordering work: the
    /// active tab is not in the list while it is on screen.
    pub(super) fn viewer_all_tabs(&mut self) -> Vec<Popup> {
        let mut all = std::mem::take(&mut self.viewer_tabs);
        let at = self.viewer_tab_idx.min(all.len());
        all.insert(at, std::mem::replace(&mut self.popup, Popup::None));
        all
    }

    pub(super) fn viewer_make_active(&mut self, all: &mut Vec<Popup>, idx: usize) {
        let idx = idx.min(all.len().saturating_sub(1));
        self.popup = all.remove(idx);
        self.viewer_tabs = std::mem::take(all);
        self.viewer_tab_idx = idx;
    }

    /// F2 / Shift+F2: the next or previous open file, wrapping — the same keys
    /// the shell panel uses for its tabs.
    pub(crate) fn viewer_switch_tab(&mut self, forward: bool) {
        let n = self.viewer_tab_count();
        if n < 2 {
            return;
        }
        let cur = self.viewer_tab_idx.min(n - 1);
        let next = if forward { (cur + 1) % n } else { (cur + n - 1) % n };
        let mut all = self.viewer_all_tabs();
        self.viewer_make_active(&mut all, next);
        self.viewer_note_tab();
    }

    /// `=` in a split: mark what differs between the two halves, or stop.
    pub(crate) fn toggle_viewer_diff(&mut self) {
        if self.viewer_diff.take().is_some() {
            self.message = Some(tr(self.lang, "comparison off", "差分表示を解除").into());
            return;
        }
        if self.viewer_split.is_none() {
            self.message = Some(tr(self.lang, "split first. Shift+F8 puts two files side by side", "先に分割してください。Shift+F8 で2つ並びます").into());
            return;
        }
        self.recompute_viewer_diff();
        let n = self
            .viewer_diff
            .as_deref()
            .map(|d| d.mine.iter().filter(|m| **m != cian_core::diff::Mark::Same).count())
            .unwrap_or(0);
        self.message = Some(if self.lang == Lang::Ja {
            format!("差分 {n} 行（Tab / Shift+Tab で移動、= で解除）")
        } else {
            format!("{n} line(s) differ. Tab / Shift+Tab to step, = to stop")
        });
    }

    /// Work the marks out again. Cheap enough to do whenever either buffer has
    /// moved on, which is what keeps the comparison honest while editing.
    pub(crate) fn recompute_viewer_diff(&mut self) {
        let lines_of = |p: &Popup| match p {
            Popup::Viewer { view, .. } => Some(view.lines.clone()),
            _ => None,
        };
        let (Some(a), Some(b)) = (
            lines_of(&self.popup),
            self.viewer_split.as_deref().and_then(lines_of),
        ) else {
            self.viewer_diff = None;
            return;
        };
        let fp = (crate::content_key(&a), crate::content_key(&b));
        let (mine, theirs) = cian_core::diff::marks(&a, &b);
        self.viewer_diff = Some(Box::new(crate::ViewerDiff { mine, theirs, fp }));
    }

    /// `]c` / `[c`: the next or previous line that differs, in this half.
    pub(crate) fn viewer_diff_step(&mut self, forward: bool) {
        let Some(d) = self.viewer_diff.as_deref() else {
            self.message = Some(tr(self.lang, "no comparison. = starts one", "差分表示していません。= で開始").into());
            return;
        };
        let marks = d.mine.clone();
        let mut moved = None;
        if let Popup::Viewer { line, col, goal, .. } = &mut self.popup {
            let here = *line;
            let found = if forward {
                (here + 1..marks.len()).find(|i| marks[*i] != cian_core::diff::Mark::Same)
            } else {
                (0..here).rev().find(|i| marks[*i] != cian_core::diff::Mark::Same)
            };
            if let Some(t) = found {
                *line = t;
                *col = 0;
                *goal = 0;
                moved = Some(t);
            }
        }
        if moved.is_none() {
            self.message = Some(tr(self.lang, "no more differences that way", "その方向に差分はありません").into());
        }
    }

    /// Show the `i`-th open file — the tab strip's click.
    pub(crate) fn viewer_goto_tab(&mut self, i: usize) {
        let n = self.viewer_tab_count();
        if n < 2 || i >= n || i == self.viewer_tab_idx {
            return;
        }
        let mut all = self.viewer_all_tabs();
        self.viewer_make_active(&mut all, i);
        self.viewer_note_tab();
    }

    /// Close the file on screen and show the next one along.
    pub(crate) fn close_viewer_tab(&mut self) {
        if self.viewer_tabs.is_empty() {
            // Nothing waiting, but the other half of a split is still on
            // screen: that one becomes the file being read.
            if let Some(other) = self.viewer_split.take() {
                self.popup = *other;
                self.viewer_split_focus = false;
                self.full_clear = true;
                return;
            }
            self.popup = Popup::None;
            return;
        }
        let mut all = self.viewer_all_tabs();
        let at = self.viewer_tab_idx.min(all.len().saturating_sub(1));
        all.remove(at);
        let next = at.min(all.len().saturating_sub(1));
        self.viewer_make_active(&mut all, next);
        self.viewer_note_tab();
    }

    pub(super) fn viewer_note_tab(&mut self) {
        let n = self.viewer_tab_count();
        let i = self.viewer_tab_idx + 1;
        let name = if let Popup::Viewer { title, .. } = &self.popup {
            title.clone()
        } else {
            String::new()
        };
        self.message = Some(format!("{name}   [{i}/{n}]"));
    }

    /// Open every marked file at once, as tabs. The first is on screen and the
    /// rest are a keystroke away, which is the point of having marked them.
    pub(crate) fn open_viewer_tabs(&mut self, paths: &[std::path::PathBuf]) {
        let mut all: Vec<Popup> = Vec::new();
        for p in paths {
            let title = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            self.open_viewer_at(p, &title, 0);
            if matches!(self.popup, Popup::Viewer { .. }) {
                all.push(std::mem::replace(&mut self.popup, Popup::None));
            }
        }
        if all.is_empty() {
            return;
        }
        self.viewer_make_active(&mut all, 0);
        if self.viewer_tab_count() > 1 {
            self.viewer_note_tab();
        }
    }

    /// Jump the viewer cursor to the next/previous match of the active search,
    /// scrolling it into view. Wraps around the file.
    pub(crate) fn viewer_search_jump(&mut self, forward: bool) {
        let body_h = (self.viewer_rect.height as usize).max(1);
        let mut no_query = false;
        let mut not_found = false;
        if let Popup::Viewer { view, scroll, line, col, goal, find_query, .. } = &mut self.popup {
            match find_query.clone() {
                None => no_query = true,
                Some(q) => match viewer_find(view, (*line, *col), &q, forward) {
                    Some((nl, nc)) => {
                        *line = nl;
                        *col = nc;
                        *goal = nc;
                        let n = view.lines.len();
                        clamp_scroll(*line, scroll, body_h);
                        *scroll = (*scroll).min(n.saturating_sub(body_h));
                    }
                    None => not_found = true,
                },
            }
        }
        if no_query {
            self.message = Some(tr(self.lang, "no search. press / first", "検索していません。先に / を押してください").into());
        } else if not_found {
            self.message = Some(tr(self.lang, "no match", "一致しません").into());
        }
    }
}
