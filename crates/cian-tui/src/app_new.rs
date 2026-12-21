//! App を作る（設定からペイン・シェル・テーマ・保存した状態を組み立てる）。

use crate::*;

impl App {
    pub fn new(left: PathBuf, right: PathBuf, config: Config) -> Result<Self> {
        // Build the keymap from user overrides (invalid action names are
        // validated and reported separately in `run`).
        let mut keymap: HashMap<(char, KeyModifiers), Action> = HashMap::new();
        for (spec, name) in &config.keymaps {
            if let (Some(k), Some(a)) = (crate::theme::parse_key_spec(spec), action_from_name(name)) {
                keymap.insert(k, a);
            }
        }
        let shell_cmd = config
            .options
            .shell
            .clone()
            .unwrap_or_else(cian_pty::default_shell);
        // Honour the show_hidden option on the initial panes (it defaults to
        // true, cian's long-standing behaviour).
        let show_hidden = config.options.show_hidden.unwrap_or(true);
        // both panes usually open on the same folder (no arguments, a
        // fresh session) — read it once. Two different folders are read side
        // by side; each read is mostly waiting on stat.
        let same = std::fs::canonicalize(&left).ok().is_some_and(|l| std::fs::canonicalize(&right).ok() == Some(l));
        let (mut left_pane, mut right_pane) = if same {
            let l = Pane::new(left)?;
            let r = l.clone();
            (l, r)
        } else {
            let (l, r) = std::thread::scope(|s| {
                let h = s.spawn(|| Pane::new(right));
                let l = Pane::new(left);
                (l, h.join().unwrap_or_else(|_| Err(anyhow::anyhow!(tr(Lang::from_opt(config.options.lang.as_deref()), "the pane failed to load", "ペインの処理が異常終了しました")))))
            });
            (l?, r?)
        };
        left_pane.set_show_hidden(show_hidden);
        right_pane.set_show_hidden(show_hidden);
        let (macros, macro_error) = macro_run::load_macros();
        let count_opts = count::load_count_opts();
        Ok(Self {
            left: PaneTabs::single(left_pane),
            right: PaneTabs::single(right_pane),
            shell: ShellPane::new(shell_cmd),
            focused: FocusedPane::Left,
            mode: Mode::Normal,
            command_buffer: String::new(),
            command_cursor: 0,
            mirror: false,
            command_history: Vec::new(),
            command_hist_at: None,
            command_draft: String::new(),
            filter_buffer: String::new(),
            message: None,
            last_file_pane: FocusedPane::Left,
            should_quit: false,
            visual_anchor: None,
            clipboard: arboard::Clipboard::new().ok(),
            popup: Popup::None,
            layout_rects: LayoutRects::default(),
            main_pct: 60,
            panes_pct: 50,
            dividers: Vec::new(),
            shell_leaves: Vec::new(),
            last_click: None,
            shell_sel: None,
            tab_rects: Vec::new(),
            menu_rect: Rect::new(0, 0, 0, 0),
            menu_stack: Vec::new(),
            viewer_tabs: Vec::new(),
            viewer_tab_idx: 0,
            viewer_split: None,
            viewer_split_lr: true,
            viewer_split_focus: false,
            viewer_return: None,
            viewer_diff: None,
            yank: None,
            arc_edits: std::collections::HashMap::new(),
            key_probe: false,
            message_fresh: false,
            kbd_enhanced: false,
            ime_warned: false,
            notepad_typing: false,
            // Vim unless a machine says otherwise. cian's editor is vi-shaped
            // and the person who reached for cian in the first place is very
            // likely to want that; the other grammar is for the colleague they
            // hand it to.
            edit_style: config
                .options
                .edit_style
                .as_deref()
                .and_then(EditStyle::from_name)
                .unwrap_or(EditStyle::Vim),
            viewer_frame: Rect::new(0, 0, 0, 0),
            viewer_rect: Rect::new(0, 0, 0, 0),
            outline_rect: Rect::new(0, 0, 0, 0),
            viewer_tab_rects: Vec::new(),
            viewer_close_rect: Rect::new(0, 0, 0, 0),
            vim_marks: std::collections::HashMap::new(),
            vim_jumps: Vec::new(),
            vim_jump_at: 0,
            vim_last_change: None,
            vim_mark_wait: None,
            vim_replaying: false,
            font_level: config.font.as_ref().map(|f| f.start).unwrap_or(0),
            viewer_dock: None,
            vim_recording: None,
            vim_obj: None,
            vim_wait: None,
            vim_last_find: None,
            vim_replace: None,
            preview_wanted: None,
            preview_decode: None,
            scroll_tracks: Vec::new(),
            scroll_drag: None,
            viewer_escapes: 0,
            viewer_escape_key: None,
            yank_on_clipboard: false,
            viewer_half_rects: [Rect::new(0, 0, 0, 0); 2],
            viewer_gutter: 0,
            popup_zones: Vec::new(),
            pending_elevation: None,
            pane_zoom_return: None,
            started: Instant::now(),
            scp_dir: None,
            remote_targets: [None, None],
            remote_mut: None,
            remote_pane_ls: None,
            remote_view: None,
            remote_diff: None,
            diff_fetch_agreed: false,
            diff_fetch_pending: None,
            diff_temps: Vec::new(),
            notify_runtime: None,
            verify_runtime: None,
            recent_files: Vec::new(),
            remote_edits: std::collections::HashMap::new(),
            remote_refresh: None,
            scp_pending: None,
            scp_upload_modes: Vec::new(),
            scp_target: None,
            remote_ls: None,
            drag: None,
            file_drag: None,
            dest_history: Vec::new(),
            file_clip: None,
            flash: None,
            anim: None,
            anim_then: None,
            last_pulse: Instant::now(),
            blank_said: 0,
            popup_shape: None,
            bottom_lines: None,
            anim_dur: Duration::from_millis(
                config.options.animation_ms.unwrap_or(DEFAULT_ANIM_MS),
            ),
            show_key_hints: config.options.key_hints.unwrap_or(true),
            // `theme::install` has already set the active theme from the config.
            transfer_limit: config.options.transfer_limit.as_deref().and_then(parse_rate),
            theme_name: theme_name_of(&theme()).unwrap_or("custom").to_string(),
            lang: Lang::from_opt(config.options.lang.as_deref()),
            menu_lang: match config.options.menu_lang.as_deref() {
                Some(s) => Lang::from_opt(Some(s)),
                None => Lang::from_opt(config.options.lang.as_deref()),
            },
            menu_lang_pinned: config.options.menu_lang.is_some(),
            git: [None, None],
            disk: [None, None],
            ai: ai_config_from(&config),
            ai_ready: None,
            ai_probe: None,
            startup_at: Instant::now(),
            ai_job: None,
            ime_on: None,
            ai_history: Vec::new(),
            ai_rect: Rect::new(0, 0, 0, 0),
            rename_rect: Rect::new(0, 0, 0, 0),
            dupe_rect: Rect::new(0, 0, 0, 0),
            dupes_job: None,
            ai_scroll: 0,
            ai_lines: Vec::new(),
            chat_attachments: Vec::new(),
            chat_prior: Vec::new(),
            sort_rects: Vec::new(),
            crumb_rects: Vec::new(),
            nav_rects: Vec::new(),
            gfx_picker: None,
            img_proto: None,
            gfx_failed: false,
            show_ws: true,
            show_ruler: true,
            // **Off unless asked for, in both front ends.** The window has
            // said so from the start ("reading every file the cursor passes
            // over is a lot of disk for a feature you want on the ten seconds
            // you are looking for something"), and this said the opposite —
            // so the same init.lua, with nothing written in it, gave two
            // different windows. his call: match the window.
            // `:preview` and the T menu turn it on, and `cian.set_option
            // ("preview", true)` makes that the default again.
            preview_on: config.options.preview.unwrap_or(false),
            preview: None,
            preview_gfx: None,
            full_clear: false,
            full_repaint: false,
            archive_cache: None,
            zoom_return: None,
            pending_shell_input: None,
            pending_shortcut_target: None,
            pending_auth: None,
            op_job: None,
            op_queue: std::collections::VecDeque::new(),
            op_bar_hidden: false,
            find_job: None,
            find_return: None,
            diff_job: None,
            last_watch: Instant::now(),
            pane_bg: [None, None],
            pane_theme: [None, None],
            last_search_query: None,
            shortcuts: ShortcutStore::load_or_default(),
            macros,
            macro_error,
            macro_run: None,
            count_opts,
            count_job: None,
            du_job: None,
            file_scan: None,
            pending_edit: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            pending_g: false,
            zoomed: false,
            debug_keys: std::env::var("CIAN_DEBUG_KEYS").is_ok(),
            config,
            keymap,
        })
    }
}
