//! 保存・取り消し・クリップボード・貼り付け・Markdown のプレビューを扱う。

use super::*;

impl App {
    /// 編集した内容を、ファイルの元の文字コードでディスクに書き戻す。
    pub(crate) fn save_viewer_file(&mut self) {
        self.save_viewer_file_forced(false)
    }

    /// 開いた後にディスクのファイルが変わっていれば、保存を断る。ほかの人の編集を通知なしに消さないためである。
    /// `force`（`:w!`）の場合は、変わっていても上書きする。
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
            let made = if view.kind == cian_core::viewer::ViewKind::Binary {
                backup_binary(path, self.lang).map(|()| view.raw_bytes().to_vec())
            } else {
                viewer_text_bytes(view, self.lang)
            };
            match made {
                Ok(bytes) => (path.clone(), bytes),
                Err(msg) => {
                    self.message = Some(msg);
                    return;
                }
            }
        } else {
            return;
        };
        match std::fs::write(&path, bytes) {
            Ok(()) => self.after_viewer_save(&path),
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("保存できません: {}", e)
            } else {
                format!("save failed: {}", e)
            }),
        }
    }

    /// 保存の後に、未保存の印を消し、書庫やリモートへ書き戻し、保存した場所を表示する。
    fn after_viewer_save(&mut self, path: &std::path::Path) {
        // 書庫の中から開いたファイルは一時ファイルのため、書庫の中へ書き戻す。
        if let Some(err) = self.write_back_to_archive(path) {
            self.message = Some(err);
            return;
        }
        let fresh = cian_core::stamp::of(path);
        if let Popup::Viewer { dirty, source, view, stamp, .. } = &mut self.popup {
            *dirty = false;
            // プレビューの元の文を、ディスクの内容に合わせる。
            *source = view.lines.clone();
            // 次の保存は、開いた時ではなく今書いた時のファイルと比べる。
            *stamp = fresh;
        }
        self.message = Some(match self.arc_edits.get(path) {
            Some((a, m)) if self.lang == Lang::Ja => format!(
                "{} の中に保存しました: {m}",
                a.file_name().map(|s| s.to_string_lossy()).unwrap_or_default()
            ),
            Some((a, m)) => format!(
                "saved into {}: {m}",
                a.file_name().map(|s| s.to_string_lossy()).unwrap_or_default()
            ),
            None => trf!(self.lang, "saved: {}", "保存しました: {}", path.display()),
        });
        if let Some(t) = self.active_file_tabs_mut() {
            let _ = t.active_mut().reload();
        }
        // リモートのペインから開いたファイルは、編集した内容をサーバーへ送り返す。
        self.reupload_remote(path);
    }

    /// 開いているものを閉じ、アクティブなペインを `path` のフォルダへ移して、カーソルを合わせる。
    /// ビューアと画像のプレビューの Shift+Enter が使う。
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

    /// ビューアの Ctrl+n / Ctrl+N：grep の次または前の一致を直接開き、退避した結果の一覧のカーソルも合わせる。
    /// grep の結果から開いた場合だけ動作する。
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
            // 行番号を持つ（内容が一致した）次または前の結果へ進む。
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
            // `open_viewer_at` はダイアログを入れ替えるが、`find_return` は残す。
            self.open_viewer_at(&hit.path, &name, lineno.saturating_sub(1));
            self.message = Some(if self.lang == Lang::Ja {
                format!("{}  （Ctrl+n/N で次と前、Esc で一覧）", hit.rel.display())
            } else {
                format!("{}  (Ctrl+n/N next/prev · Esc list)", hit.rel.display())
            });
        }
    }

    /// Ctrl+Z / Ctrl+Y：`u` と `Ctrl+R` と同じ取り消しとやり直しを行う。
    /// モードを切り替えなくても使えるように、閲覧中・編集中・選択中のどれでも動作する。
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
                    // 行の数や内容が変わるため、古い色分けと、無い行を指すおそれのある選択を消す。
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

    /// Ctrl+C / Ctrl+X：選択した範囲をコピーまたは切り取る。
    /// 選択が無い場合はカーソルの行を対象にし、選択の操作をしなくても使えるようにする。
    pub(crate) fn viewer_clip_copy(&mut self, cut: bool) {
        if cut && !matches!(self.popup, Popup::Viewer { editable: true, .. }) {
            self.message =
                Some(tr(self.lang, "this file cannot be edited", "このファイルは編集できません").into());
            return;
        }
        // 選択が無い場合はカーソルの行を選択する。コピーと切り取りの対象を揃え、取った範囲を画面に示すためである。
        let made = if matches!(self.popup, Popup::Viewer { visual: None, .. }) {
            if let Popup::Viewer { visual, anchor, line, .. } = &mut self.popup {
                *anchor = (*line, 0);
                *visual = Some(ViewVisual::Line);
            }
            true
        } else {
            false
        };
        // コピーは選択を解除する。切り取りでは続く削除が選択を使うため、先に控えておく。
        let held = match &self.popup {
            Popup::Viewer { visual, .. } => *visual,
            _ => None,
        };
        self.copy_viewer_selection();
        if cut {
            if let Popup::Viewer { visual, .. } = &mut self.popup {
                *visual = held;
            }
            // メモ帳式の文字の選択は終わりの文字を含まず、`d` は含む。
            // `d` を使うとコピーより1文字多く消えるため、終わりを含まない削除を使う。
            if self.notepad_keys()
                && matches!(self.popup, Popup::Viewer { visual: Some(ViewVisual::Char), .. })
            {
                self.delete_viewer_selection();
                return;
            }
            // `d` の処理を直接呼び、行・文字・矩形の選択の削除と取り消しの記録を任せる。
            // キーの受付から入れ直すと、編集中は `d` が文字としてファイルに入力される。
            let _ = self.viewer_edit_operator(KeyEvent::new(
                KeyCode::Char('d'),
                KeyModifiers::NONE,
            ));
        } else if made {
            // コピーではファイルが変わらないため、対象を示す目的で付けた選択を解除する。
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
                    // 選択が無い場合は、ファイル全体をコピーする。
                    None => lines.join("\n"),
                    // 行の選択には末尾の改行を付ける。貼り付けのときに、行として入れるかを改行の有無で決めるためである。
                    Some(ViewVisual::Line) => {
                        let (a, b) = (anchor.0.min(*line), anchor.0.max(*line).min(n - 1));
                        lines[a..=b].join("\n") + "\n"
                    }
                    Some(ViewVisual::Char) => {
                        // 両端を前から後ろの順に並べ、間の文字を終わりの文字も含めて取り出す。
                        let (s, e) = order_pos((anchor.0, anchor.1), (*line, *col));
                        // メモ帳式では、終わりの位置が最後に選んだ文字の1つ後ろになる。1つ戻し、色の付いた範囲と同じ文字を取る。
                        match if notepad { back_one_char(lines, s, e) } else { Some(e) } {
                            Some(e) => viewer_charwise(lines, s, e),
                            None => String::new(),
                        }
                    }
                    // 矩形の計算を表示と `d` と共用し、色の付いた範囲と同じ文字を取る。文字数で数えると、全角の行でずれる。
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
        // コピーの後は選択を解除し、ビューアは開いたままにする。
        if let Popup::Viewer { visual, .. } = &mut self.popup {
            *visual = None;
        }
    }

    /// Markdown の整形した表示と元の文を切り替える。整形した表示でも、カーソル・選択・検索・マウスを使える。
    /// 表示の行の入れ替えは描画の処理が行い、切り替えではフラグとカーソルだけを変える。
    pub(crate) fn toggle_markdown_preview(&mut self) {
        let mut is_md = false;
        if let Popup::Viewer {
            preview, markdown: true, line, col, scroll, visual, md_map, md_seek, ..
        } = &mut self.popup
        {
            is_md = true;
            // 元の文の行番号で位置を引き継ぐ。整形した表示の行は描画のときに決まるため、行番号を `md_seek` に渡しておく。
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

    /// コピーした後の通知の文を返す。システムのクリップボードに入らなかった場合だけ、`p` で貼れることを書き足す。
    /// SSH の先などでクリップボードが無い環境では、cian の中のコピーを `p` で貼れるため、書き足さない。
    pub(super) fn copied_message(&self) -> String {
        if self.yank_on_clipboard || self.clipboard.is_none() {
            return tr(self.lang, "copied", "コピーしました").into();
        }
        tr(
            self.lang,
            "copied. the system clipboard refused it, so p pastes it from here",
            "コピーしました。システムのクリップボードには入りませんでしたが、p で貼り付けできます",
        )
        .into()
    }

    /// `text` を最後のコピーとして記録し、システムのクリップボードにも入れる。
    /// 入ったかどうかは `yank_on_clipboard` に記録し、貼り付けのときにどちらを使うかを決める。
    pub(crate) fn set_yank(&mut self, text: String) {
        self.yank_on_clipboard = match self.clipboard.as_mut() {
            Some(cb) => cb.set_text(text.clone()).is_ok(),
            None => false,
        };
        self.yank = Some(text);
    }

    pub(crate) fn paste_into_viewer(&mut self, before: bool) {
        // ほかのアプリでコピーした文も貼れるように、システムのクリップボードを先に使う。
        // クリップボードが無いか、前回のコピーが入らなかった場合は、古い内容を貼らないように cian の中のコピーを使う。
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

    /// `p` / `P` と同じ規則で、`text` をカーソルの位置に入れる。端末からの貼り付け（Cmd+V / Ctrl+V）も使う。
    /// 全文を1回の編集として入れるため、取り消しも描き直しも1回で済む。
    pub(crate) fn put_text_in_viewer(&mut self, text: &str, before: bool) {
        let text = text.replace("\r\n", "\n");
        // 改行で終わる文は行として入れる。コピーした行を、単語の途中ではなく別の行に貼るためである。
        // 編集中はカーソルの位置が基準のため、末尾の改行も文字として入れる。
        let editing = matches!(self.popup, Popup::Viewer { editing: true, .. });
        let linewise = !editing && text.ends_with('\n');
        let parts: Vec<String> = if linewise {
            text.trim_end_matches('\n').split('\n').map(str::to_string).collect()
        } else {
            text.split('\n').map(str::to_string).collect()
        };
        // バイナリには貼り付けない。画面の16進の表示に文字を入れると、表示を読み戻した誤った内容で保存される。
        // 16進の編集も、大きさを変えないように上書きだけを受け付ける。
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
            // 空のファイルでは、貼った文をファイルの先頭に置く。後ろに置くと、1行目に空行が残る。
            let blank_file = view.lines.len() == 1 && view.lines[0].is_empty();
            let at = (*line).min(view.lines.len() - 1);
            if linewise {
                let put = if before || blank_file { at } else { at + 1 };
                for (i, p) in parts.iter().enumerate() {
                    view.lines.insert(put + i, p.clone());
                }
                if blank_file {
                    view.lines.pop(); // 空のファイルを表していた空行を除く
                }
                *line = put;
                *col = 0;
                *goal = 0;
            } else {
                let chars: Vec<char> = view.lines[at].chars().collect();
                // `p` はカーソルの文字の後ろに、`P` は前に入れる。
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

/// 16進の編集で保存する前に、元のファイルを `.bak` を付けた名前でコピーする。バイナリは書き込んだ後に取り消せないためである。
fn backup_binary(path: &std::path::Path, lang: Lang) -> Result<(), String> {
    let bak = path.with_extension(format!(
        "{}bak",
        path.extension().map(|e| format!("{}.", e.to_string_lossy())).unwrap_or_default()
    ));
    std::fs::copy(path, &bak).map(|_| ()).map_err(|e| {
        if lang == Lang::Ja {
            format!("バックアップを作れないため、保存しません: {e}")
        } else {
            format!("backup failed, not saving: {e}")
        }
    })
}

/// ビューアの文を、開いた時の改行コード・末尾の改行・BOM・文字コードのまま、保存するバイト列にする。
/// 文字コードで表せない字がある場合は、保存せずに理由を返す。
fn viewer_text_bytes(view: &cian_core::viewer::View, lang: Lang) -> Result<Vec<u8>, String> {
    let sep = view.eol.as_str();
    let mut text = view.lines.join(sep);
    // 末尾の改行は、開いた時に有った場合だけ付ける。見ただけのファイルを git の差分に出さないためである。
    if view.trailing_eol {
        text.push_str(sep);
    }
    let mut bytes = Vec::new();
    // 保存では、開いた時の BOM を残す。BOM を外す操作は `:nobom` で行うためである。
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
        return Err(if lang == Lang::Ja {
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
    }
    bytes.extend_from_slice(&view.encoding.encode(&text));
    Ok(bytes)
}
