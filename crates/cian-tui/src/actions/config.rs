//! 設定の読み直し・テーマの選択・タブ・終了の確認を扱う。

use super::*;

impl App {
    /// `init.lua` を読み直し、再起動の要らない設定（キー・オプション・SSH の接続先・開き方・配色）を反映する。
    /// 枠線の種類は起動時に1回だけ決まるため、変わった場合は再起動が要ることを表示する。
    pub(crate) fn reload_config(&mut self) {
        let config = cian_lua::load();
        let lang = self.lang;

        // タブの幅を反映してから、利用者のキーの割り当てを作り直す。操作の名前は起動時と同じように検査する。
        if let Some(w) = config.options.tab_width {
            cian_core::viewer::set_tab_width(w);
        }
        let mut keymap: HashMap<(char, KeyModifiers), Action> = HashMap::new();
        let mut problems: Vec<String> = config.errors.clone();
        for (spec, name) in &config.keymaps {
            let Some(k) = crate::theme::parse_key_spec(spec) else {
                problems.push(trf!(lang, "keymap: cannot read the key {spec:?}", "keymap: キーを読み取れません: {spec:?}"));
                continue;
            };
            match action_from_name(name) {
                Some(a) => {
                    keymap.insert(k, a);
                }
                None => problems.push(trf!(lang, "keymap: unknown action {name:?} (key {spec:?})", "keymap: {name:?} という操作はありません（キー {spec:?}）")),
            }
        }
        self.keymap = keymap;

        // macro.lua・count.lua・ショートカットも読み直し、`:reload` で変更を反映する。
        let (macros, macro_error) = crate::macro_run::load_macros();
        self.macros = macros;
        self.macro_error = macro_error;
        self.count_opts = crate::count::load_count_opts();
        self.shortcuts = ShortcutStore::load_or_default();
        // 書き間違いのある shortcuts.lua は、空として読み込まれる。
        // 理由を表示しないと、編集が反映されない原因を利用者が確かめられない。
        if let Some(p) = cian_lua::config_read_path("shortcuts.lua").filter(|p| p.exists()) {
            if let Err(e) = cian_lua::shortcuts::load(&p) {
                problems.push(format!("shortcuts.lua: {}", e));
            }
        }

        // 再起動せずに変えられるオプションを反映する。
        self.lang = Lang::from_opt(config.options.lang.as_deref());
        self.menu_lang = match config.options.menu_lang.as_deref() {
            Some(s) => Lang::from_opt(Some(s)),
            None => self.lang,
        };
        self.menu_lang_pinned = config.options.menu_lang.is_some();
        self.show_key_hints = config.options.key_hints.unwrap_or(true);
        self.anim_dur =
            Duration::from_millis(config.options.animation_ms.unwrap_or(DEFAULT_ANIM_MS));
        let show_hidden = config.options.show_hidden.unwrap_or(true);
        for tabs in [&mut self.left, &mut self.right] {
            for pane in tabs.all_mut() {
                pane.set_show_hidden(show_hidden);
            }
        }

        // 配色は動作中に変えられるため、すぐに反映する。
        // 枠線は画面全体の文字を決める値で、起動時に1回だけ設定するため、変更には再起動が要る。
        let (resolved, theme_errors) = resolve_theme(&config.theme, lang);
        problems.extend(theme_errors);
        let wear = resolved;
        set_theme(wear);
        self.theme_name = theme_name_of(&wear).unwrap_or("custom").to_string();
        let borders_changed =
            resolve_border_type(config.options.borders.as_deref()) != border_type();

        // SSH の接続先とファイルの開き方は、設定を丸ごと入れ替えて反映する。
        self.config = config;
        // AI の設定も作り直し、使えるかを調べ直す。接続先とモデルを `:reload` だけで変えられるようにするためである。
        self.ai = crate::ai_config_from(&self.config);
        self.spawn_ai_probe();

        if !problems.is_empty() {
            let mut lines = vec![tr(lang, "reloaded with issues:", "設定を再読み込みしました。次の問題があります:").to_string(), String::new()];
            let total = problems.len();
            lines.extend(problems.into_iter().take(10));
            if total > 10 {
                lines.push(crate::theme::tr_count(lang, total - 10));
            }
            self.open_popup(Popup::Notice { lines });
        } else if borders_changed {
            self.message = Some(tr(self.lang, "config reloaded. restart to apply the border change", "設定を再読み込みしました。枠線の変更は再起動後に反映されます").into());
        } else {
            self.message = Some(tr(self.lang, "config reloaded", "設定を再読み込みしました").into());
        }
    }

    /// アプリ全体の配色の一覧を開く。引数の無い `:theme` とメニューから呼ぶ。
    /// カーソルは今の配色から始まり、動かすと配色をその場で試せる。
    pub(crate) fn start_theme_picker(&mut self) {
        let current = theme();
        let cursor = theme_name_of(&current)
            .and_then(|n| THEME_NAMES.iter().position(|&m| m == n))
            .unwrap_or(0);
        self.open_popup(Popup::ThemePicker { cursor, scope: ThemeScope::App { revert: current } });
    }

    /// ファイルのペイン1つの配色の一覧を開く。0 が左、1 が右である。
    /// 試した配色は選んだペインだけに反映し、ほかの部分の配色は変えない。
    pub(crate) fn start_pane_theme_picker(&mut self, side: usize) {
        let revert = self.pane_theme[side].clone();
        let cursor = revert
            .as_deref()
            .and_then(|n| THEME_NAMES.iter().position(|&m| m == n))
            .unwrap_or(0);
        self.open_popup(Popup::ThemePicker { cursor, scope: ThemeScope::Pane { side, revert } });
    }

    /// 一覧のカーソルを `delta` だけ動かし、選んだ配色を対象の範囲で試す。端まで進むと反対の端に戻る。
    pub(crate) fn theme_picker_move(&mut self, delta: isize) {
        if let Popup::ThemePicker { cursor, scope } = &mut self.popup {
            let n = THEME_NAMES.len() as isize;
            let c = (*cursor as isize + delta).rem_euclid(n) as usize;
            *cursor = c;
            let name = THEME_NAMES[c];
            match scope {
                ThemeScope::App { .. } => {
                    if let Some(t) = theme_preset(name) {
                        set_theme(t);
                    }
                }
                ThemeScope::Pane { side, .. } => self.pane_theme[*side] = Some(name.to_string()),
            }
        }
        // 配色を試すと、後ろのビューアの構文の色が合わなくなるため、計算した色を消す。
        self.drop_highlight_cache();
    }

    /// 試している配色に決め、一覧を閉じる。
    pub(crate) fn theme_picker_commit(&mut self) {
        if let Popup::ThemePicker { cursor, scope } = &self.popup {
            let name = THEME_NAMES[*cursor];
            match scope {
                ThemeScope::App { .. } => {
                    if let Some(t) = theme_preset(name) {
                        set_theme(t);
                    }
                    self.theme_name = name.to_string();
                    // 保存できたかどうかを `theme_said` で表示する。保存に失敗しても成功と表示すると、
                    // 次の起動で配色が元に戻る理由を、利用者が確かめられない。
                    let why = save_theme_pref(name);
                    self.message = Some(theme_said(self.lang, name, why));
                }
                ThemeScope::Pane { side, .. } => {
                    let s = *side;
                    self.pane_theme[s] = Some(name.to_string());
                    let which = if s == 0 { "left" } else { "right" };
                    self.message = Some(if self.lang == Lang::Ja {
                        format!("{which} ペインの配色: {name}")
                    } else {
                        format!("{which} pane theme: {name}")
                    });
                }
            }
        }
        self.popup = Popup::None;
        self.drop_highlight_cache();
        // ビューアから一覧を開いた場合は、元のファイルの表示に戻す。
        self.restore_viewer();
    }

    /// 計算して保存した構文の色を消す。構文の色は背景に合わせて計算するためである。
    /// 配色を変えた後も残すと、新しい背景で読みにくい色が使われる。
    pub(crate) fn drop_highlight_cache(&mut self) {
        let clear = |p: &mut Popup| {
            if let Popup::Viewer { hl, .. } = p {
                hl.clear();
            }
        };
        clear(&mut self.popup);
        for t in &mut self.viewer_tabs {
            clear(t);
        }
        if let Some(o) = self.viewer_split.as_deref_mut() {
            clear(o);
        }
        if let Some(v) = self.viewer_return.as_deref_mut() {
            clear(v);
        }
    }

    /// 配色の選択を取り消し、一覧を開く前の配色に戻す。
    pub(crate) fn theme_picker_cancel(&mut self) {
        if let Popup::ThemePicker { scope, .. } = &self.popup {
            match scope {
                ThemeScope::App { revert } => set_theme(*revert),
                ThemeScope::Pane { side, revert } => self.pane_theme[*side] = revert.clone(),
            }
        }
        self.popup = Popup::None;
        self.drop_highlight_cache();
        self.restore_viewer();
    }

    /// ペインだけの配色を消し、アプリ全体の配色に従わせる。ペインの一覧の `x` で呼び、全体の一覧では何もしない。
    pub(crate) fn theme_picker_clear_pane(&mut self) {
        if let Popup::ThemePicker { scope: ThemeScope::Pane { side, .. }, .. } = &self.popup {
            let s = *side;
            self.pane_theme[s] = None;
            let which = if s == 0 { "left" } else { "right" };
            self.message = Some(if self.lang == Lang::Ja {
                format!("{which} ペインは全体の配色に従います")
            } else {
                format!("{which} pane follows the app theme")
            });
            self.popup = Popup::None;
        }
    }

    /// `:theme <名前>` で、一覧を開かずに配色を切り替える。
    pub(crate) fn set_theme_by_name(&mut self, name: &str) {
        match theme_preset(name) {
            Some(t) => {
                set_theme(t);
                self.theme_name = theme_name_of(&t).unwrap_or("custom").to_string();
                let why = save_theme_pref(&self.theme_name);
                self.message = Some(theme_said(self.lang, &self.theme_name, why));
                self.drop_highlight_cache();
            }
            None => {
                self.message =
                    Some(if self.lang == Lang::Ja {
                        format!("{name:?} という配色はありません。:theme だけを実行すると一覧が出ます")
                    } else {
                        format!("unknown theme {name:?}. :theme with no argument lists them")
                    });
            }
        }
    }

    // 終了の確認である。
    pub(crate) fn start_quit_confirm(&mut self) {
        self.open_popup(Popup::ConfirmQuit);
    }

    /// ペインに新しいタブを開く前に確認する。新しいタブは元のタブと同じフォルダを表示する。
    /// 確認が無いと、F9 を押し間違えてタブが増えたことを、利用者が画面から見分けられない。
    pub(crate) fn ask_new_tab(&mut self) {
        let side = match self.focused {
            FocusedPane::Shell => self.last_file_pane,
            p => p,
        };
        self.open_popup(Popup::ConfirmNewTab { side });
    }

    /// [`ask_new_tab`](Self::ask_new_tab) の確認の後に、タブを開く。
    pub(crate) fn open_new_tab(&mut self, side: FocusedPane) -> Result<()> {
        let tabs = match side {
            FocusedPane::Left => &mut self.left,
            FocusedPane::Right => &mut self.right,
            FocusedPane::Shell => return Ok(()),
        };
        tabs.add_clone()
    }

    /// 確認の後に、対象のペイン・タブ・ファイルを閉じる。
    pub(crate) fn execute_close(&mut self, target: CloseTarget) {
        match target {
            // ペインを縮めてから閉じる。アニメーションが無効の場合は、すぐに閉じる。
            CloseTarget::ShellPane => self.close_shell_pane_animated(),
            CloseTarget::ViewerFile => {
                // 閉じる前に、ビューアを `popup` に戻す。`close_viewer_file` は `popup` の中身を閉じるため、
                // 戻さないと、ビューアの代わりに確認のダイアログが対象になる。
                self.restore_viewer();
                self.close_viewer_file();
            }
            CloseTarget::ShellTab => {
                // 最後のタブを閉じてシェルが空になった場合は、フォーカスを元の一覧に戻す。
                if self.shell.close_active() {
                    self.focus(self.last_file_pane);
                }
            }
            CloseTarget::FileTab(pane) => {
                let tabs = match pane {
                    FocusedPane::Left => &mut self.left,
                    FocusedPane::Right => &mut self.right,
                    FocusedPane::Shell => return,
                };
                tabs.close_active();
            }
        }
    }

    pub(crate) fn jump_to_next_match(&mut self, forward: bool) {
        let Some(query) = self.last_search_query.clone() else {
            self.message = Some(tr(self.lang, "no previous search", "直前の検索がありません").into());
            return;
        };
        let ql = query.to_lowercase();
        let Some(p) = self.active_pane_mut() else { return };
        let n = p.entries.len();
        if n == 0 { return; }
        let start = p.cursor;
        let mut i = if forward { (start + 1) % n } else { (start + n - 1) % n };
        for _ in 0..n {
            if p.entries[i].name.to_lowercase().contains(&ql) {
                p.cursor = i;
                return;
            }
            i = if forward { (i + 1) % n } else { (i + n - 1) % n };
        }
        self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("パターンが見つかりません: {}", query)
        } else {
            format!("pattern not found: {}", query)
        });
    }
}
