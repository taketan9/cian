//! 設定の読み直し・テーマの選択・タブ・終了の確認を扱う。

use super::*;

impl App {
    /// Re-read `init.lua` and apply everything that can change without a
    /// restart: keymaps, options, SSH hosts and open handlers. The colour theme
    /// and border style are installed once at startup (into set-once globals),
    /// so a change to those is reported as needing a restart rather than being
    /// silently ignored.
    pub(crate) fn reload_config(&mut self) {
        let config = cian_lua::load();

        // Rebuild the user keymap, validating action names as at startup.
        if let Some(w) = config.options.tab_width {
            cian_core::viewer::set_tab_width(w);
        }
        let mut keymap: HashMap<(char, KeyModifiers), Action> = HashMap::new();
        let mut problems: Vec<String> = config.errors.clone();
        for (spec, name) in &config.keymaps {
            let Some(k) = crate::theme::parse_key_spec(spec) else {
                problems.push(format!("keymap: cannot read the key {spec:?}"));
                continue;
            };
            match action_from_name(name) {
                Some(a) => {
                    keymap.insert(k, a);
                }
                None => problems.push(format!("keymap: unknown action {name:?} (key {spec:?})")),
            }
        }
        self.keymap = keymap;

        // Re-read macro.lua, count.lua and shortcuts too, so `:reload` picks them up.
        let (macros, macro_error) = crate::macro_run::load_macros();
        self.macros = macros;
        self.macro_error = macro_error;
        self.count_opts = crate::count::load_count_opts();
        self.shortcuts = ShortcutStore::load_or_default();
        // A hand-edited shortcuts.lua that fails to parse is otherwise loaded as
        // "empty" in silence — surface it so an edit that "isn't reflected" is
        // explained rather than swallowed.
        if let Some(p) = cian_lua::config_read_path("shortcuts.lua").filter(|p| p.exists()) {
            if let Err(e) = cian_lua::shortcuts::load(&p) {
                problems.push(format!("shortcuts.lua: {}", e));
            }
        }

        // Live-applicable options.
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

        // The theme can be swapped live, so apply whatever the file now resolves
        // to. Borders still live in a set-once global (they change the glyphs the
        // whole frame is built from), so those still need a restart.
        let (resolved, theme_errors) = resolve_theme(&config.theme);
        problems.extend(theme_errors);
        let wear = resolved;
        set_theme(wear);
        self.theme_name = theme_name_of(&wear).unwrap_or("custom").to_string();
        let borders_changed =
            resolve_border_type(config.options.borders.as_deref()) != border_type();

        // ssh hosts and on_open handlers come along with the replaced config.
        self.config = config;
        // Rebuild the AI request config too, and re-probe availability, so
        // endpoint/model/api_base_url can be tuned with `:reload` alone.
        self.ai = crate::ai_config_from(&self.config);
        self.spawn_ai_probe();

        if !problems.is_empty() {
            let mut lines = vec!["reloaded with issues:".to_string(), String::new()];
            let total = problems.len();
            lines.extend(problems.into_iter().take(10));
            if total > 10 {
                lines.push(format!("... and {} more", total - 10));
            }
            self.open_popup(Popup::Notice { lines });
        } else if borders_changed {
            self.message = Some(tr(self.lang, "config reloaded. restart to apply the border change", "設定を再読み込みしました。枠線の変更は再起動後に反映されます").into());
        } else {
            self.message = Some(tr(self.lang, "config reloaded", "設定を再読み込みしました").into());
        }
    }

    /// Open the whole-app theme gallery (`:theme` with no argument, or the menu).
    /// The cursor starts on the active theme; moving it previews each preset live.
    pub(crate) fn start_theme_picker(&mut self) {
        let current = theme();
        let cursor = theme_name_of(&current)
            .and_then(|n| THEME_NAMES.iter().position(|&m| m == n))
            .unwrap_or(0);
        self.open_popup(Popup::ThemePicker { cursor, scope: ThemeScope::App { revert: current } });
    }

    /// Open the gallery targeting a single file pane (0 = left, 1 = right). The
    /// preview recolors just that pane; the rest of the app keeps its theme.
    pub(crate) fn start_pane_theme_picker(&mut self, side: usize) {
        let revert = self.pane_theme[side].clone();
        let cursor = revert
            .as_deref()
            .and_then(|n| THEME_NAMES.iter().position(|&m| m == n))
            .unwrap_or(0);
        self.open_popup(Popup::ThemePicker { cursor, scope: ThemeScope::Pane { side, revert } });
    }

    /// Move the gallery cursor by `delta` (wrapping) and preview that preset,
    /// applying it to whichever target the gallery drives.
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
        // The gallery previews live, so the colours behind it are already wrong.
        self.drop_highlight_cache();
    }

    /// Keep the previewed theme and close the gallery.
    pub(crate) fn theme_picker_commit(&mut self) {
        if let Popup::ThemePicker { cursor, scope } = &self.popup {
            let name = THEME_NAMES[*cursor];
            match scope {
                ThemeScope::App { .. } => {
                    if let Some(t) = theme_preset(name) {
                        set_theme(t);
                    }
                    self.theme_name = name.to_string();
                    // 「(saved)」と言い切らない。書けていないのに書けたと
 // 言うのがいちばん高くつく。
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
        // Back to the file it was picked over, if it was picked from there.
        self.restore_viewer();
    }

    /// Throw away the cached syntax colours.
    ///
    /// They are worked out against the page they will be drawn on, so a change
    /// of theme makes every one of them wrong until they are computed again —
    /// and the gallery previews live, so this happens on every keypress in it.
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

    /// Cancel the gallery: restore whatever the target had when it opened.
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

    /// Clear a pane's theme override so it follows the app theme again (the `x`
    /// key in a pane-scoped gallery). A no-op for the app-scoped gallery.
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

    /// `:theme <name>` — switch directly, no gallery.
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

    // ------- Quit confirmation -------
    pub(crate) fn start_quit_confirm(&mut self) {
        self.open_popup(Popup::ConfirmQuit);
    }

    /// Ask before opening another tab in this pane.
    ///
    /// F9 opened one on the spot, and a new tab looks almost exactly like the
    /// old one — same directory, same listing — so nothing on screen says a
    /// tab has appeared until there are several. Asking costs one keystroke
    /// and makes the tab something that was decided rather than something that
    /// happened.
    pub(crate) fn ask_new_tab(&mut self) {
        let side = match self.focused {
            FocusedPane::Shell => self.last_file_pane,
            p => p,
        };
        self.open_popup(Popup::ConfirmNewTab { side });
    }

    /// Open the tab that [`ask_new_tab`](Self::ask_new_tab) asked about.
    pub(crate) fn open_new_tab(&mut self, side: FocusedPane) -> Result<()> {
        let tabs = match side {
            FocusedPane::Left => &mut self.left,
            FocusedPane::Right => &mut self.right,
            FocusedPane::Shell => return Ok(()),
        };
        tabs.add_clone()
    }

    /// Perform a confirmed close (shell split pane or file tab).
    pub(crate) fn execute_close(&mut self, target: CloseTarget) {
        match target {
            // Shrink the pane away first; the removal happens when the
            // transition lands (or immediately if animation is off).
            CloseTarget::ShellPane => self.close_shell_pane_animated(),
            CloseTarget::ViewerFile => {
                // Put the panel back before closing it: `close_viewer_file`
                // works on what is in `popup`, and the dialog was standing
                // where the panel had been.
                self.restore_viewer();
                self.close_viewer_file();
            }
            CloseTarget::ShellTab => {
                // The last tab taking the shell with it hands the focus back to
                // the listing it was called from, rather than to nothing.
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
