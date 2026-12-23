//! 表示や動作のオン・オフを切り替えるメニューである（`T` と `:toggle`）。各行に現在の状態を表示する。
//! 切り替えてもメニューを閉じない。続けて複数の設定を変えられるようにするためである。

use super::*;

/// 切り替えのメニューの1項目である。
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum ToggleId {
    /// ペインに隠しファイルを表示する。
    Dotfiles,
    /// キー入力を、タブの中のすべてのシェルのペインへ送る。
    Sync,
    /// 時間のかかる処理が終わったときに、ベルとデスクトップの通知を出す。
    Notify,
    /// SFTP の転送の後にファイルを読み直し、チェックサムを照合する。
    Verify,
    /// カーソル位置のファイルを、シェルのパネルの場所にプレビューする。
    Preview,
    /// 一括処理が、クラウド上にだけあるファイルも読む。読むとダウンロードが始まる。
    ReadCloud,
    /// 画面の言語（英語と日本語）を切り替える。
    Lang,
    /// 内蔵エディタのキー操作（vim と notepad）を切り替える。
    EditStyle,
}

impl App {
    /// 切り替えのメニューを開く（`T` と `:toggles`）。
    pub(crate) fn start_toggles(&mut self) {
        // `self.popup` へ直接代入せず、`open_popup` で開く。一覧の横に開いたパネルを退避させるためである。
        // 直接代入すると、パネルで編集中のファイルが未保存の変更ごと失われる（`stash_viewer` を参照）。
        self.open_popup(Popup::Toggles { cursor: 0 });
    }

    /// メニューに出す行を `(id, 名前, 状態の文字, オンか)` で返す。
    /// オンの行は強調色で描き、状態を見分けられるようにする。
    pub(crate) fn toggle_rows(&self) -> Vec<(ToggleId, String, String, bool)> {
        let ja = self.lang == Lang::Ja;
        let onoff = |b: bool| {
            if b {
                tr(self.lang, "on", "ON").to_string()
            } else {
                tr(self.lang, "off", "OFF").to_string()
            }
        };
        let dotfiles = self.active_pane().map(|p| p.show_hidden).unwrap_or(false);
        let sync = self.shell.is_broadcasting();
        let notify = self.notify_runtime.or(self.config.options.notify).unwrap_or(true);
        let verify = self.verify_runtime.or(self.config.options.verify_transfers).unwrap_or(false);
        vec![
            (ToggleId::Dotfiles, tr(self.lang, "Dotfiles", "隠しファイル").into(), onoff(dotfiles), dotfiles),
            (ToggleId::Sync, tr(self.lang, "Input sync (all shells)", "シンクロ入力（全シェル）").into(), onoff(sync), sync),
            (ToggleId::Notify, tr(self.lang, "Task-done notification", "完了通知").into(), onoff(notify), notify),
            (ToggleId::Verify, tr(self.lang, "Verify transfers", "転送後ベリファイ").into(), onoff(verify), verify),
            (
                ToggleId::Preview,
                tr(self.lang, "Cursor preview (shell panel)", "カーソル追従プレビュー").into(),
                onoff(self.preview_on),
                self.preview_on,
            ),
            (
                ToggleId::ReadCloud,
                // ☁ はラベルの先頭に置かない。先頭に置くと、絵文字の幅だけ字の始まりが右へずれ、
                // メニューの左端がほかの行とそろわなくなる。
                tr(self.lang, "Read ☁ cloud-only files", "クラウド上（☁）のファイルも読む").into(),
                onoff(cian_core::cloud::include()),
                cian_core::cloud::include(),
            ),
            (
                ToggleId::Lang,
                tr(self.lang, "Language", "言語").into(),
                if ja { "日本語".into() } else { "English".into() },
                ja,
            ),
            // 2つの値はどちらも「オフ」ではないため、オン・オフではなく名前で状態を示す。
            // 強調色は vim のときに付ける。
            (
                ToggleId::EditStyle,
                tr(self.lang, "Editor keys", "エディタのキー操作").into(),
                match self.edit_style {
                    crate::EditStyle::Vim => tr(self.lang, "vim", "vim").to_string(),
                    crate::EditStyle::Notepad => {
                        tr(self.lang, "notepad", "notepad").to_string()
                    }
                },
                self.edit_style == crate::EditStyle::Vim,
            ),
        ]
    }

    /// メニューのカーソルを `delta` だけ動かす。先頭と末尾を超えない。
    pub(crate) fn toggles_move(&mut self, delta: isize) {
        let n = self.toggle_rows().len();
        if let Popup::Toggles { cursor } = &mut self.popup {
            if n > 0 {
                *cursor = (*cursor as isize + delta).clamp(0, n as isize - 1) as usize;
            }
        }
    }

    /// 選択中の設定を切り替える。メニューは開いたままにする。
    pub(crate) fn toggles_apply(&mut self) {
        let cursor = match self.popup {
            Popup::Toggles { cursor } => cursor,
            _ => return,
        };
        let Some((id, ..)) = self.toggle_rows().into_iter().nth(cursor) else { return };
        match id {
            ToggleId::Dotfiles => self.toggle_hidden(),
            ToggleId::Sync => {
                let was = self.shell.is_broadcasting();
                let on = self.shell.toggle_broadcast();
                self.message = Some(if on {
                    tr(self.lang, "⇄ input synchronize ON", "⇄ シンクロ入力 ON").into()
                } else if !was {
                    // シェルのペインが1つしか無いと、`toggle_broadcast` はオンにならない。
                    // 理由を表示しないと、キーが動作しなかった場合と区別できない。
                    tr(
                        self.lang,
                        "input sync needs two or more shell panes. Shift+F8 / Shift+F9 to split one",
                        "シンクロ入力にはシェルペインが2つ以上必要です。Shift+F8 / Shift+F9 で分割",
                    )
                    .into()
                } else {
                    tr(self.lang, "input synchronize off", "シンクロ入力 OFF").into()
                });
            }
            // 通知と照合の切り替えも、結果をメッセージで表示する。
            // 行の状態の文字が変わるだけでは、切り替わったことを見落とすためである。
            ToggleId::Notify => {
                let cur = self.notify_runtime.or(self.config.options.notify).unwrap_or(true);
                self.notify_runtime = Some(!cur);
                self.message = Some(if !cur {
                    tr(
                        self.lang,
                        "task-done notification ON. a bell and a toast when a long job finishes",
                        "完了通知 ON。時間のかかる処理が終わったら通知します",
                    )
                    .into()
                } else {
                    tr(self.lang, "task-done notification off", "完了通知 OFF").into()
                });
            }
            ToggleId::Verify => {
                let cur =
                    self.verify_runtime.or(self.config.options.verify_transfers).unwrap_or(false);
                self.verify_runtime = Some(!cur);
                self.message = Some(if !cur {
                    tr(
                        self.lang,
                        "verify transfers ON. files are re-read and checksummed after an upload",
                        "転送後ベリファイ ON。転送後に読み直してチェックサムを照合します",
                    )
                    .into()
                } else {
                    tr(self.lang, "verify transfers off", "転送後ベリファイ OFF").into()
                });
            }
            ToggleId::Preview => {
                self.toggle_preview();
                // プレビューはシェルのパネルの場所に描く。パネルが無い場合は、オンにしても表示されない理由を伝える。
                if self.preview_on && !self.has_shell_panel() {
                    self.message = Some(
                        tr(
                            self.lang,
                            "preview on. but it draws in the shell panel, which is not open here (Shift+J)",
                            "プレビュー ON。ただし表示先のシェルパネルが開いていません（Shift+J）",
                        )
                        .into(),
                    );
                }
            }
            ToggleId::ReadCloud => {
                let on = !cian_core::cloud::include();
                cian_core::cloud::set_include(on);
                self.message = Some(if on {
                    tr(self.lang,
                       "⚠ sweeps will now download cloud-only files",
                       "⚠ 一括処理がクラウド上のファイルをダウンロードします").into()
                } else {
                    tr(self.lang, "sweeps skip cloud-only files", "一括処理はクラウド上のファイルをスキップします").into()
                });
            }
            // メニューも含めて、画面全体の言語を切り替える（`MenuItem::Lang` を参照）。
            ToggleId::Lang => {
                self.lang = self.lang.toggled();
                if !self.menu_lang_pinned {
                    self.menu_lang = self.lang;
                }
            }
            ToggleId::EditStyle => self.flip_edit_style(),
        }
    }

    /// エディタのキー操作をもう一方へ切り替え、切り替えた後の種類を表示する。`T` とパネルのメニューと
    /// `:vim`・`:notepad` が共用する。エディタの中では `T` が移動や文字の入力になり、`T` では切り替えられない。
    pub(crate) fn flip_edit_style(&mut self) {
        self.set_edit_style(match self.edit_style {
            crate::EditStyle::Vim => crate::EditStyle::Notepad,
            crate::EditStyle::Notepad => crate::EditStyle::Vim,
        });
    }

    /// `:notepad` と `:editstyle vim|notepad` を実行する。引数が無い場合は、もう一方へ切り替える。
    /// ファイルのペインとエディタのコマンド行が共用し、受け付ける書き方の食い違いを防ぐ。
    pub(crate) fn edit_style_command(&mut self, verb: &str, arg: &str) {
        if verb == "notepad" || verb == "plain" {
            self.set_edit_style(crate::EditStyle::Notepad);
            return;
        }
        match arg {
            "vim" | "vi" => self.set_edit_style(crate::EditStyle::Vim),
            "notepad" | "plain" => self.set_edit_style(crate::EditStyle::Notepad),
            "" => self.flip_edit_style(),
            other => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("editstyle は vim か notepad です。{other:?} は扱えません")
                } else {
                    format!("editstyle: vim | notepad (got {other:?})")
                })
            }
        }
    }

    pub(crate) fn set_edit_style(&mut self, to: crate::EditStyle) {
        self.edit_style = to;
        // 開いているファイルにも、すぐに新しいキー操作を適用する。notepad は常に入力を受け付けるため、
        // vim のノーマルモードだったパネルは、切り替えた直後から文字を入力できる。
        self.sync_every_edit_style();
        self.message = Some(match self.edit_style {
            crate::EditStyle::Vim => tr(
                self.lang,
                "editor: vim keys. i to type, Esc to stop",
                "エディタ: vim キー操作。i で入力、Esc で抜ける",
            )
            .into(),
            crate::EditStyle::Notepad => tr(
                self.lang,
                "editor: notepad keys. just type; Shift+arrows select",
                "エディタ: notepad。そのまま入力、Shift+矢印で選択",
            )
            .into(),
        });
    }
}
