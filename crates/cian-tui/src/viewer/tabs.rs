//! ビューアのタブ・分割・差分の表示・検索の移動を扱う。

use super::*;

impl App {
    /// 同じキーを続けて `n` 回押した場合に、開いているファイルを閉じる。
    /// 1回で閉じると、押し間違いで未保存の編集を失うためである。
    pub(crate) fn viewer_way_out(&mut self, n: u8) {
        // 途中の回数は表示しない。押し間違いのたびに表示が出ると、作業の妨げになるためである。
        self.viewer_escapes = self.viewer_escapes.saturating_add(1);
        if self.viewer_escapes >= n {
            self.viewer_escapes = 0;
            // 未保存の変更がある場合は、閉じる前に確認を出す。続けて押しても、変更を失ってよいとは限らないためである。
            // 変更が無い場合は、確認せずに閉じる。
            if matches!(self.popup, Popup::Viewer { dirty: true, .. }) {
                self.open_popup(Popup::ConfirmClose { target: crate::CloseTarget::ViewerFile });
                return;
            }
            self.close_viewer_file();
        }
    }

    /// 開いているファイルを1つ閉じる。ほかのタブか分割の片方にファイルが残る間は、ビューアを閉じない。
    /// 閉じる操作は、すべて `close_viewer_file` を通す。通さずにビューアごと閉じると、ほかの未保存の編集を失う。
    pub(crate) fn close_viewer_file(&mut self) {
        if !self.viewer_tabs.is_empty() || self.viewer_split.is_some() {
            self.close_viewer_tab();
            return;
        }
        // ペインの中に開いていた場合は、ペインを一覧の表示に戻す。
        self.viewer_dock = None;
        // 最後のファイルを閉じるため、分割の記録も消す。残すと、次に開いた画面に前の分割が表示される。
        self.viewer_split = None;
        self.viewer_split_focus = false;
        // grep の結果から開いた場合は、結果の一覧に戻す。次の一致をすぐに開けるようにするためである。
        match self.find_return.take() {
            Some(back) => self.popup = *back,
            None => self.popup = Popup::None,
        }
    }

    /// Shift+F8 と Shift+F9 で、2つのファイルを左右か上下に並べる。
    /// もう片方には次のタブのファイルを出す。1つしか開いていない場合は同じファイルを出し、離れた箇所を同時に読めるようにする。
    pub(crate) fn split_viewer(&mut self, left_right: bool) {
        if !matches!(self.popup, Popup::Viewer { .. }) {
            return;
        }
        if self.viewer_split.is_some() {
            // 既に分割している場合は、並べる向きだけを変える。
            self.viewer_split_lr = left_right;
            return;
        }
        let other = if self.viewer_tabs.is_empty() {
            self.popup.clone()
        } else {
            // 次のタブのファイルを、タブの一覧から取り出してもう片方に出す。画面に出ている間は、待っているタブに数えない。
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

    /// Shift+F10 で分割をやめ、左か上に出ていたファイルだけを表示する。
    pub(crate) fn close_viewer_split(&mut self) {
        let Some(other) = self.viewer_split.take() else { return };
        // 表示しない側は、未保存の編集がある場合があるため、閉じずにタブの一覧へ戻す。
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

    /// キー入力を受ける側を、分割のもう片方に切り替える。
    pub(crate) fn swap_viewer_split(&mut self) {
        let Some(other) = self.viewer_split.as_mut() else { return };
        std::mem::swap(&mut self.popup, other.as_mut());
        self.viewer_split_focus = !self.viewer_split_focus;
    }

    /// ビューアが開いているファイルの数を、表示中のファイルも含めて返す。
    pub(crate) fn viewer_tab_count(&self) -> usize {
        self.viewer_tabs.len() + usize::from(matches!(self.popup, Popup::Viewer { .. }))
    }

    /// 開いているファイルを、並び順ですべて取り出す。
    /// 表示中のファイルは一覧に入っていないため、`self.popup` から取り出して元の順番に差し込む。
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

    /// F2 と Shift+F2 で、次か前のファイルに切り替える。端まで進むと反対の端に戻る。シェルのタブと同じキーである。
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

    /// 分割の表示の `=` で、左右の違う行に付ける印を切り替える。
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

    /// 違う行の印を計算し直す。編集で内容が変わるたびに呼び、印と本文がずれないようにする。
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

    /// `]c` と `[c` で、フォーカスのある側の、違いのある次か前の行へ移動する。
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

    /// `i` 番目のファイルを表示する。タブのクリックで使う。
    pub(crate) fn viewer_goto_tab(&mut self, i: usize) {
        let n = self.viewer_tab_count();
        if n < 2 || i >= n || i == self.viewer_tab_idx {
            return;
        }
        let mut all = self.viewer_all_tabs();
        self.viewer_make_active(&mut all, i);
        self.viewer_note_tab();
    }

    /// 表示中のファイルを閉じ、次のファイルを表示する。
    pub(crate) fn close_viewer_tab(&mut self) {
        if self.viewer_tabs.is_empty() {
            // 待っているタブが無く分割のもう片方が残る場合は、もう片方のファイルを表示する。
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

    /// 印を付けたファイルをすべてタブで開き、最初のファイルを表示する。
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

    /// 検索の語に一致する次か前の位置へカーソルを動かし、画面に入るまで表示を動かす。端まで進むと反対の端に戻る。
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
