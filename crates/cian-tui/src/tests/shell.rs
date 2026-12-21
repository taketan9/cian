//! シェルの端末のペインの試験。

use super::*;

    #[test]
    fn the_macro_launcher_opens_and_starts_a_run() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // Start from a known-empty set (the dev machine may have a real macro.lua).
        app.macros.clear();
        app.macro_error = None;
        // No macros defined → `@` explains rather than opening an empty menu.
        app.handle_key(key('@')).unwrap();
        assert!(matches!(app.popup, Popup::None), "no empty menu");
        assert!(app.message.as_deref().unwrap_or("").contains("macro"));

        // Inject a couple of macros (as if loaded from macro.lua).
        app.macros = cian_lua::macros::parse(
            r#"return {
                { name = "First",  panes = { { cmd = "echo one" } } },
                { name = "Second", panes = { { cmd = "echo two" }, { dir = "down", cmd = "echo three" } } },
            }"#,
        )
        .unwrap();

        // `@` now opens the launcher listing both names.
        app.handle_key(key('@')).unwrap();
        match &app.popup {
            Popup::Macros { names, cursor } => {
                // Layout macros are tagged ▦ in the launcher (§ marks scripts).
                assert_eq!(names, &["▦ First".to_string(), "▦ Second".to_string()]);
                assert_eq!(*cursor, 0);
            }
            _ => panic!("launcher did not open"),
        }

        // Move to the second and run it: the run starts and focus moves to the shell.
        app.handle_key(key('j')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::None), "launcher closed on run");
        assert!(app.macro_run.is_some(), "a macro run is in progress");
        assert_eq!(app.focused, FocusedPane::Shell, "shell focused for the macro");
    }

    /// F10 asks before it closes a shell tab.
    ///
    /// It was the one key in cian that could end a running shell with nothing
    /// asked — while Shift+F10, which closes a single *pane* of that same tab,
    /// stopped to ask. The bigger loss was the quieter one.
    #[test]
    fn f10_asks_before_it_closes_a_shell_tab() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        app.handle_key(code(KeyCode::F(10))).unwrap();
        assert!(
            matches!(app.popup, Popup::ConfirmClose { target: CloseTarget::ShellTab }),
            "F10 asked first, got {:?}",
            app.popup,
        );
        // The dialog names what goes, and n backs out.
        let screen = render(&mut app, 100, 30).join("\n");
        let flat: String = screen.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(flat.contains("shelltab"), "the dialog says what closes:\n{screen}");
        app.handle_key(key('n')).unwrap();
        assert!(matches!(app.popup, Popup::None), "n kept the tab");
    }

    /// Nothing is ever drawn over a frame, whatever is in it. A wide
    /// character that will not fit before the border is left out — the border
    /// is the thing that has to be right, and half a character is not one.
    #[test]
    fn a_wide_character_never_eats_the_border() {
        // Names of every length around the pane's right edge, so one of them
        // lands with a full-width character straddling it.
        let names: Vec<String> = (1..=30).map(|n| format!("{}.txt", "あ".repeat(n))).collect();
        let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
        let (_d, mut app) = app_with(&refs);
        // Past the "starting up" splash, which is drawn over both panes.
        app.startup_at = std::time::Instant::now() - std::time::Duration::from_secs(30);
        let buf = render_buf(&mut app, 100, 40);
        for (name, r) in
            [("left", app.layout_rects.left), ("right", app.layout_rects.right)]
        {
            for y in r.y + 1..r.y + r.height - 1 {
                for (edge, x) in [("left", r.x), ("right", r.x + r.width - 1)] {
                    let sym = buf[(x, y)].symbol();
                    assert!(
                        sym == "│" || sym == "┃" || sym == "║",
                        "{name} pane's {edge} border at row {y} is {sym:?}",
                    );
                }
            }
        }

        // **The four corners too.** The loop above walks `r.y + 1 ..` — it
        // skips the border *rows* on purpose (a title lives on the top one),
        // and that gap is where the view switcher was rubbing out the right
        // pane's `╮`: right-aligned to the pane's last column, its label's
        // trailing space landed on the corner at every terminal width. The box
        // read as open at the top right and nothing said so.
        for (name, r) in
            [("left", app.layout_rects.left), ("right", app.layout_rects.right)]
        {
            for (which, x, y) in [
                ("top-left", r.x, r.y),
                ("top-right", r.x + r.width - 1, r.y),
                ("bottom-left", r.x, r.y + r.height - 1),
                ("bottom-right", r.x + r.width - 1, r.y + r.height - 1),
            ] {
                let sym = buf[(x, y)].symbol();
                assert!(
                    matches!(sym, "╭" | "╮" | "╰" | "╯" | "┌" | "┐" | "└" | "┘"
                                | "╔" | "╗" | "╚" | "╝"),
                    "{name} pane's {which} corner is {sym:?}",
                );
            }
        }

        // …and the shell panel, drawn by the terminal widget rather than by
        // cian, with wide characters running exactly to its edge and past it.
        let dir = tempfile::tempdir().unwrap();
        let sh = cian_pty::default_shell();
        let session = cian_pty::PtySession::new(dir.path(), &sh, 24, 80).unwrap();
        app.shell.tabs.push(ShellTab::new(session));
        app.shell.active = 0;
        app.preview_on = false;
        app.focus(FocusedPane::Shell);
        let _ = render(&mut app, 100, 40);
        let cols = app.shell.cols as usize;
        if let Some(s) = app.shell.active_session() {
            // Exactly to the edge, then one narrow character shifting the next
            // line so a wide one straddles it.
            let text =
                format!("{}\r\nx{}Z\r\n", "あ".repeat(cols / 2), "あ".repeat(cols / 2));
            s.parser().lock().unwrap().process(text.as_bytes());
        }
        let buf = render_buf(&mut app, 100, 40);
        let r = app.layout_rects.shell;
        for y in r.y + 1..r.y + r.height - 1 {
            for (edge, x) in [("left", r.x), ("right", r.x + r.width - 1)] {
                let sym = buf[(x, y)].symbol();
                assert!(
                    sym == "│" || sym == "┃" || sym == "║",
                    "shell's {edge} border at row {y} is {sym:?}",
                );
            }
        }
    }

    /// A picture still draws when the terminal has no image protocol — the
    /// half-block renderer is the fallback, and it has to actually run.
    #[test]
    fn an_image_previews_without_a_terminal_protocol() {
        let dir = tempfile::tempdir().unwrap();
        image::RgbImage::from_pixel(8, 8, image::Rgb([200, 40, 40]))
            .save(dir.path().join("shot.png"))
            .unwrap();
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let i = app
            .active_pane()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.name == "shot.png")
            .unwrap();
        app.active_pane_mut().unwrap().cursor = i;
        assert!(crate::preview::preview_target(&app).is_ok(), "an image is previewable");

        let buf = settled(&mut app, 100, 30);
        let sh = app.layout_rects.shell;
        let painted = (sh.y + 1..sh.y + sh.height - 1)
            .flat_map(|y| (sh.x + 1..sh.x + sh.width - 1).map(move |x| (x, y)))
            .filter(|(x, y)| !buf[(*x, *y)].symbol().trim().is_empty())
            .count();
        assert!(painted > 20, "the picture is drawn: {painted} cells");
    }

    /// The shell keeps what has gone past, with its colours, and can be
    /// scrolled back through it. The parser was built with a scrollback of
    /// zero, so a line leaving the top of the panel was simply gone.
    #[test]
    fn the_shell_can_be_scrolled_back_through_what_went_past() {
        let dir = tempfile::tempdir().unwrap();
        let sh = cian_pty::default_shell();
        let s = cian_pty::PtySession::new(dir.path(), &sh, 10, 80).unwrap();
        s.parser().lock().unwrap().process(
            (1..=200).map(|i| format!("line {i}\r\n")).collect::<String>().as_bytes(),
        );
        let seen = |s: &cian_pty::PtySession| s.parser().lock().unwrap().screen().contents();
        assert!(seen(&s).contains("line 200"), "the end is on screen");
        assert!(!seen(&s).contains("line 100"), "the middle is not");
        assert_eq!(s.scrollback_pos(), 0, "and it is live");

        // Back past the height of the screen — which used to panic, and is
        // why cian briefly kept a plain-text history of its own.
        assert_eq!(s.scroll_back(120), 120, "120 rows back");
        assert!(seen(&s).contains("line 72"), "which is up there:\n{}", seen(&s));
        assert!(!seen(&s).contains("line 200"), "the end has gone off the bottom");

        // Forward again, and to the end.
        s.scroll_back(-60);
        assert_eq!(s.scrollback_pos(), 60);
        s.scroll_to_bottom();
        assert_eq!(s.scrollback_pos(), 0);
        assert!(seen(&s).contains("line 200"), "back to live output");

        // It stops at both ends rather than running off them.
        s.scroll_back(-10);
        assert_eq!(s.scrollback_pos(), 0, "cannot scroll past the end");
        let far = s.scroll_back(isize::MAX / 2);
        assert!(far > 100 && far < 10_000, "clamped to what there is: {far}");
    }

    /// The wheel over the shell scrolls it, and typing comes back to the end
    /// — typing into a screen that is not the current one is how commands end
    /// up somewhere nobody was looking.
    #[test]
    fn the_wheel_scrolls_the_shell_and_typing_returns_to_it() {
        use crossterm::event::MouseEventKind;
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 30);
        let Some(s) = app.shell.active_session() else {
            return; // no shell on this machine; the unit test above covers it
        };
        s.parser().lock().unwrap().process(
            (1..=200).map(|i| format!("line {i}\r\n")).collect::<String>().as_bytes(),
        );
        let shell = app.layout_rects.shell;
        let wheel = |app: &mut App, kind| {
            app.handle_mouse(crossterm::event::MouseEvent {
                kind,
                column: shell.x + 4,
                row: shell.y + 2,
                modifiers: KeyModifiers::NONE,
            });
        };
        wheel(&mut app, MouseEventKind::ScrollUp);
        wheel(&mut app, MouseEventKind::ScrollUp);
        let at = app.shell.active_session().map(|s| s.scrollback_pos()).unwrap_or(0);
        assert_eq!(at, 6, "six rows back, three to a notch");

        // …and the wheel does not steal the focus: reading is not choosing
        // where to type.
        assert_ne!(app.focused, FocusedPane::Shell, "focus stayed on the listing");

        // Typing into the shell brings it back to live output.
        app.focus(FocusedPane::Shell);
        app.handle_key(key('x')).unwrap();
        assert_eq!(
            app.shell.active_session().map(|s| s.scrollback_pos()),
            Some(0),
            "typing returned to the end",
        );
    }

    /// The shell can be selected from the keyboard, not only with a drag.
    ///
    /// `Shift+←` / `Shift+→` grow a selection by a cell, starting at the
    /// shell's own cursor, and wrap across rows — see `next_cell` in `keys.rs`
    /// for why the wrapping is the part that matters, and
    /// `mod shell_selection_steps` beside it for the arithmetic.
    ///
    /// **The whole path cannot be driven from here.** There is no pty under a
    /// unit test, so the shell has no tabs, no panes and no on-screen rect —
    /// `app.shell.tabs` is empty — and a selection is a position inside a grid
    /// that does not exist. What this pins is the other half of the rule: the
    /// key only reaches the selection code when a full-screen program is *not*
    /// holding the screen. End to end it is `scripts/tui-drive.py`, which runs
    /// the real binary against a real shell.
    #[test]
    fn ctrl_c_copies_whatever_built_the_selection() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        let sel = ShellSel {
            tab: 0,
            leaf: 0,
            inner: Rect::new(0, 0, 20, 5),
            anchor: (2, 3),
            end: (2, 7),
            ready: true,
        };
        // A keyboard selection and a finished drag are the same thing to the
        // key that copies: `ready` is the only question it asks.
        app.shell_sel = Some(sel);
        assert!(app.shell_ctrl_c_copies(), "Ctrl+C copies it");
        app.shell_sel = Some(ShellSel { ready: false, ..sel });
        assert!(!app.shell_ctrl_c_copies(), "a bare click is still not a selection");
    }

    /// Ctrl+C in the shell copies when something is selected, and interrupts
    /// when nothing is. Selecting output and reaching for Ctrl+C used to kill
    /// whatever was running.
    ///
    /// The copy itself needs a live shell with text on it, so what is pinned
    /// here is the decision and what the other branch sends. The first version
    /// of this test asserted on the selection being cleared, which the handler
    /// does to *every* keypress on its first line — so it passed with the
    /// feature disabled, and the feature was in fact dead: the selection was
    /// already gone by the time the branch looked at it.
    #[test]
    fn ctrl_c_in_the_shell_copies_a_selection_and_otherwise_interrupts() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        let sel = ShellSel {
            tab: 0,
            leaf: 0,
            inner: Rect::new(0, 0, 20, 5),
            anchor: (0, 0),
            end: (0, 4),
            ready: true,
        };

        assert!(!app.shell_ctrl_c_copies(), "nothing selected: Ctrl+C interrupts");
        app.shell_sel = Some(sel);
        assert!(app.shell_ctrl_c_copies(), "a finished drag: Ctrl+C copies");
        // A press that never became a drag is not a selection.
        app.shell_sel = Some(ShellSel { ready: false, ..sel });
        assert!(!app.shell_ctrl_c_copies(), "a bare click is not a selection");

        // And what the interrupting branch actually sends.
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(
            crate::encode_key(ctrl_c, false),
            Some(vec![0x03]),
            "the other branch is the interrupt, not a letter",
        );
    }

    /// ステージが空のときは枠を開かず、何をすればよいかを言う。
    #[test]
    fn commit_with_nothing_staged_says_so_instead_of_opening_an_empty_box() {
        let d = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(d.path()).unwrap();
        let git_ok = std::process::Command::new("git")
            .arg("-C").arg(&dir).args(["init", "-q"]).status()
            .map(|s| s.success()).unwrap_or(false);
        if !git_ok {
            eprintln!("no git; skipping");
            return;
        }
        let mut app = App::new(dir.clone(), dir.clone(), en_config()).unwrap();
        app.start_commit();
        assert!(matches!(app.popup, Popup::None), "枠は開かない: {:?}", app.popup);
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("nothing staged"), "何をすればよいかを言う: {said:?}");
    }

    /// シェルパネルは、枠の中を毎回すべて塗る。
    /// 塗り残した桁には前のフレームの字が残り、PowerShell の出力が読めなくなる。
    #[test]
    fn the_shell_panel_paints_every_cell_it_covers() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let (w, h) = (100_u16, 40_u16);
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let (rows, cols) = (app.shell.rows, app.shell.cols);
        // 次に描く下敷きへ印を入れる。塗り残した桁は、この印のまま残る。
        {
            let buf = terminal.current_buffer_mut();
            for y in 0..h {
                for x in 0..w {
                    buf[(x, y)].set_symbol("Z");
                }
            }
        }
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        // パネルの枠の中は、案内文の行から下へ `rows` 行である。
        let top = (0..h)
            .find(|y| {
                (0..w).map(|x| buf[(x, *y)].symbol()).collect::<String>().contains("shell pane")
            })
            .expect("案内文の行が見つかりません");
        let mut left = Vec::new();
        for y in top..top.saturating_add(rows).min(h) {
            for x in 1..cols.saturating_add(1).min(w) {
                if buf[(x, y)].symbol() == "Z" {
                    left.push(format!("{x},{y}"));
                }
            }
        }
        assert!(
            left.is_empty(),
            "シェルパネルが {} 桁を塗り残しました（前のフレームの字が残ります）。最初の数か所: {}",
            left.len(),
            left.iter().take(8).cloned().collect::<Vec<_>>().join(" ")
        );
    }

    #[test]
    fn dragging_the_horizontal_seam_resizes_the_shell_panel() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);
        assert_eq!(app.main_pct, 60);

        drag_divider(&mut app, DividerTarget::Main, (50, 10));
        assert!(app.main_pct < 60, "shell should have grown, got {}", app.main_pct);

        let before = app.layout_rects.shell.height;
        let _ = render(&mut app, 100, 40);
        assert!(app.layout_rects.shell.height > before / 2, "shell rect should follow the drag");
    }

    #[test]
    fn the_os_group_is_absent_from_the_shell_menu() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        assert!(!items.contains(&MenuItem::OsMenu), "the OS group is file-pane only");
    }

    #[test]
    fn the_shell_menu_omits_file_operations() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.clip_targets(ClipOp::Copy);
        app.focus(FocusedPane::Shell);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        assert!(items.contains(&MenuItem::Paste));
        assert!(!items.contains(&MenuItem::Delete), "delete makes no sense in a PTY");
        assert!(!items.contains(&MenuItem::Rename));
    }

    #[test]
    fn every_context_menu_offers_the_manual() {
        let (_d, mut app) = app_with(&["a.txt"]);
        for pane in [FocusedPane::Left, FocusedPane::Right, FocusedPane::Shell] {
            app.focus(pane);
            app.open_context_menu(5, 5);
            let Popup::ContextMenu { items, .. } = &app.popup else {
                panic!("no menu for {:?}", pane)
            };
            assert_eq!(
                items.last(),
                Some(&MenuItem::Manual),
                "manual should be the last entry for {:?}",
                pane
            );
            app.popup = Popup::None;
        }
    }

    #[test]
    fn shell_can_reach_the_command_line() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        // Ctrl+Enter from the shell opens cian's `:` command line (typing `:`
        // there would just go to the terminal).
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL)).unwrap();
        assert_eq!(app.mode, Mode::Command);
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(app.mode, Mode::Normal);

        // The shell menu also offers it, for terminals that can't report Ctrl+Enter.
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        assert!(items.contains(&MenuItem::CommandInput), "shell menu offers Command…");
    }

    #[test]
    fn the_shell_menu_has_its_own_reduced_set() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        assert!(app.file_clip.is_none());
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        // Strip the optional launchers (present only when snippets/AI/macros are
        // configured in the ambient config dir) so the core set is stable.
        let core: Vec<MenuItem> = items
            .iter()
            .cloned()
            .filter(|i| !matches!(i, MenuItem::Snippets | MenuItem::AiMenu | MenuItem::Macros))
            .collect();
        // No SSH hosts configured here, so Transfer ▸ is omitted. The zones:
        // pane action (Paste), shell groups (Session / Window), the shared
        // connect + appearance blocks, then the footer.
        assert_eq!(
            core,
            vec![
                MenuItem::CommandInput,
                MenuItem::Paste,
                MenuItem::SessionMenu,
                MenuItem::WindowMenu,
                MenuItem::Ssh,
                MenuItem::RemotePane,
                MenuItem::Background,
                MenuItem::ThemePick,
                MenuItem::Lang,
                MenuItem::Quit,
                MenuItem::Manual
            ]
        );
    }

    #[test]
    fn explain_error_without_a_shell_reports_it() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // Force AI on (mock) so we get past the config gate to the shell check.
        app.ai = Some(cian_ai::AiConfig { auth_mode: "mock".into(), ..Default::default() });
        app.focus(FocusedPane::Shell);
        app.explain_shell_error();
        assert!(app.message.as_deref().unwrap_or("").contains("no shell"),
            "reports the absence of a shell: {:?}", app.message);
    }

    #[test]
    fn shell_window_submenu_offers_splits_tabs_and_zoom() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        app.open_context_menu(3, 3);
        // Drill into Window ▸.
        app.run_menu_item(MenuItem::WindowMenu).unwrap();
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no submenu") };
        assert!(items.contains(&MenuItem::ShellSplitLR));
        assert!(items.contains(&MenuItem::ShellSplitTB));
        assert!(items.contains(&MenuItem::ShellNewTab));
        assert!(items.contains(&MenuItem::ShellZoom));
        // A single (unsplit) tab offers "close tab", not "close split".
        assert!(items.contains(&MenuItem::ShellCloseTab));
        assert!(!items.contains(&MenuItem::ShellCloseSplit));
        assert!(items.contains(&MenuItem::Back));
    }

    /// …and with genuinely nothing chosen, it says so — about *something*,
    /// not about a file, because a folder is now one of the things it takes.
    #[test]
    fn an_empty_pane_has_nothing_to_upload() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.start_scp(ScpDir::Upload);
        assert!(matches!(app.popup, Popup::None));
        assert!(
            app.message.as_deref().unwrap().contains("select something"),
            "got {:?}",
            app.message,
        );
    }

    #[test]
    fn the_log_prompt_asks_for_a_folder_when_a_shell_exists() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // No shell yet → it declines rather than opening a prompt.
        app.start_log_prompt();
        assert!(matches!(app.popup, Popup::None));
        assert!(app.message.as_deref().unwrap().contains("no shell"));
    }

    #[test]
    fn union_rect_ignores_empty_inputs() {
        let a = Rect::new(0, 0, 10, 5);
        let b = Rect::new(10, 0, 10, 5);
        assert_eq!(union_rect(a, b), Rect::new(0, 0, 20, 5));
        assert_eq!(union_rect(a, Rect::new(0, 0, 0, 0)), a);
        assert_eq!(union_rect(Rect::new(0, 0, 0, 0), b), b);
    }

    #[test]
    fn zooming_the_shell_returns_to_the_shell_rect() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);
        app.focus(FocusedPane::Shell);
        let shell = app.layout_rects.shell;

        app.toggle_zoom();
        app.finish_anim();
        let _ = render(&mut app, 100, 40);
        app.toggle_zoom();

        let Some(Anim { kind: AnimKind::Zoom { to, .. }, .. }) = app.anim else {
            panic!("expected a zoom back")
        };
        assert_eq!(to, shell, "each surface returns to its own rect");
    }

    #[test]
    fn a_deferred_close_runs_when_its_transition_lands() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // Nothing to close, but the deferral machinery should still fire
        // exactly once and then clear itself.
        app.anim_then = Some(PendingClose::ShellPane);
        app.start_anim(AnimKind::Ratio {
            target: DividerTarget::Main,
            from: 50,
            to: 0,
        });
        assert!(app.anim.is_some());

        app.finish_anim();
        assert!(app.anim.is_none());
        assert!(app.anim_then.is_none(), "deferred work must be consumed");
    }

    /// Degenerate geometry must not panic (u16 underflow in seam maths).
    #[test]
    fn rendering_survives_a_tiny_terminal() {
        let (_d, mut app) = app_with(&["a.txt"]);
        for (w, h) in [(1u16, 1u16), (2, 2), (4, 3), (10, 4), (1, 40), (40, 1)] {
            let _ = render(&mut app, w, h);
        }
        // And with a popup open, which does its own rect maths.
        app.open_manual();
        for (w, h) in [(1u16, 1u16), (3, 3), (12, 5)] {
            let _ = render(&mut app, w, h);
        }
    }

    #[test]
    fn the_shell_menu_offers_a_background_color() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        assert!(
            items.contains(&MenuItem::Background),
            "the shell pane should be tintable too, got {:?}",
            items
        );
    }

    #[test]
    fn the_color_picker_tints_only_the_active_split_pane() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        app.run_menu_item(MenuItem::Background).unwrap();
        app.handle_key(key('j')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();

        // The file panes keep their own (unset) backgrounds.
        assert!(app.pane_bg[0].is_none() && app.pane_bg[1].is_none());
        // With no shell running there is no pane to color, and nothing panics.
        assert!(app.shell.active_pane_bg().is_none());
    }

    #[test]
    fn the_shell_hints_mention_pane_switching_only_when_split() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        // No panes yet: the key would do nothing, so it is not advertised.
        assert!(!key_hints(&app).iter().any(|(k, _)| *k == "S-F1/F2"));
    }

    /// The nearest thing to dragging a file into a terminal.
    #[test]
    fn dragging_onto_the_shell_types_the_paths() {
        let (_l, _r, mut app) = app_two_dirs(&["doc.txt"], &[]);
        let _ = render(&mut app, 100, 40);
        let (left, shell) = (app.layout_rects.left, app.layout_rects.shell);

        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), left.x + 5, left.y + 3));
        app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), shell.x + 5, shell.y + 2));
        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), shell.x + 5, shell.y + 2));

        assert_eq!(app.focused, FocusedPane::Shell);
        let queued = app.pending_shell_input.clone().unwrap_or_default();
        assert!(queued.contains("doc.txt"), "got {:?}", queued);
        assert!(!queued.ends_with('\n'), "paths are typed, not run");
    }

    #[test]
    fn identical_files_report_a_notice_not_an_empty_diff() {
        let (_l, _r, mut app) = two_panes_with("same\nlines\n", "same\nlines\n");
        app.handle_key(code(KeyCode::Char('='))).unwrap();
        match &app.popup {
            Popup::Notice { lines } => assert!(lines.iter().any(|l| l.contains("identical"))),
            other => panic!("expected an identical notice, got {:?}", other),
        }
    }

    #[test]
    fn an_empty_pane_reports_rather_than_opening_an_empty_diff() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        std::fs::write(r.path().join("b.txt"), "x").unwrap();
        let mut app =
            App::new(l.path().to_path_buf(), r.path().to_path_buf(), en_config())
                .unwrap();

        app.handle_key(code(KeyCode::Char('='))).unwrap();
        assert!(matches!(app.popup, Popup::None));
        assert!(app.message.as_deref().unwrap().contains("select a file"));
    }

    #[test]
    fn bang_runs_in_the_shell_with_substitutions() {
        let (d, mut app) = app_with(&["target file.txt"]);
        app.active_pane_mut().unwrap().cursor = 1; // the file (index 0 is `..`)
        run_cmd(&mut app, "!echo %f");
        assert_eq!(app.focused, FocusedPane::Shell, "hands over to the shell");
        // No shell spawned in tests, so the command is queued verbatim.
        let queued = app.pending_shell_input.clone().unwrap_or_default();
        assert!(queued.starts_with("echo "), "got {:?}", queued);
        // The filename has a space, so it must be quoted as one argument.
        assert!(queued.contains("target file.txt"), "the file path is substituted: {:?}", queued);
        assert!(queued.contains('\''), "quoted because of the space: {:?}", queued);
        let _ = d;
    }

    /// `:preview` borrows the shell panel for a cursor-follow preview: file
    /// contents while a file pane has focus, the real shell as soon as the
    /// shell takes focus — and the preview cache follows the cursor.
    #[test]
    fn preview_borrows_the_shell_panel_and_follows_the_cursor() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("hello.txt"), "alpha bravo preview-me\n").unwrap();
        std::fs::write(d.path().join("other.txt"), "charlie delta other-one\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "hello.txt").unwrap();
        }
        assert!(!app.preview_on, "preview is off out of the box");
        app.preview_on = true;
        let out = render(&mut app, 110, 36).join("\n");
        assert!(out.contains("⌥ preview"), "panel is labelled: {out}");
        assert!(out.contains("preview-me"), "shows the cursor file's text");
        assert!(!out.contains("other-one"), "not the other file");

        // Cursor moves → the preview follows.
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "other.txt").unwrap();
        }
        let out = render(&mut app, 110, 36).join("\n");
        assert!(out.contains("other-one"), "follows the cursor: {out}");

        // Shell focus gets the real shell back.
        app.focus(FocusedPane::Shell);
        let out = render(&mut app, 110, 36).join("\n");
        assert!(!out.contains("⌥ preview"), "shell focus shows the shell");

        // And off means off, whatever has focus (the toggle flips on → off).
        app.focus(FocusedPane::Left);
        app.toggle_preview();
        let out = render(&mut app, 110, 36).join("\n");
        assert!(!out.contains("⌥ preview"));
    }

    /// シェルのタブ行のクリック範囲も**桁で測る。**
    ///
    /// 実測（120桁の pty）: 「日本語」のタブは 3..10 桁に描かれるのに、字数で
    /// 測った当たり判定は 1..6 桁しかなく、**8・9・10 桁を叩くと隣のタブへ
    /// 飛んだ**。ファイルのペインの見出し行は既に `width_of` で測っていて、ここだけ
    /// 取り残されていた。
    #[test]
    fn a_japanese_shell_tab_is_clickable_where_it_is_drawn() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let dir = tempfile::tempdir().unwrap();
        let sh = cian_pty::default_shell();
        let session = cian_pty::PtySession::new(dir.path(), &sh, 24, 80).unwrap();
        app.shell.tabs.push(ShellTab::new(session));
        app.shell.active = 0;
        app.shell.rename_active("日本語".to_string());
        app.preview_on = false;
        app.focus(FocusedPane::Shell);
        let _ = render_buf(&mut app, 100, 30);
        let (_, _, rect) = app
            .tab_rects
            .iter()
            .find(|(p, i, _)| *p == FocusedPane::Shell && *i == 0)
            .copied()
            .expect("シェルのタブ0の当たり判定が無い");
        // " 日本語 " は 5字・8桁である。
        assert_eq!(rect.width, 8, "字数(5)ではなく桁数(8)で測ること");
    }

    #[test]
    fn from_the_shell_up_down_resizes_the_shell_area() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        assert_eq!(app.main_pct, 60);
        // With no inner split, Up grows the shell (files|shell divider up).
        app.handle_key(ctrl_shift(KeyCode::Up)).unwrap();
        assert!(app.main_pct < 60, "shell grew: {}", app.main_pct);
    }

    /// **All four arrows, not two.** With no inner split, Left/Right used to
 /// do nothing at all from the shell — reported as「シェル
    /// パネルで Meta+Shift+矢印でウィンドウのサイズ変更ができなかった」. The outer
    /// divider along the same axis is the answer, exactly as Up/Down already
    /// had it.
    #[test]
    fn from_the_shell_left_right_move_the_pane_divider_when_there_is_no_split() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        assert_eq!(app.panes_pct, 50);
        let main_before = app.main_pct;

        app.handle_key(ctrl_shift(KeyCode::Right)).unwrap();
        assert!(app.panes_pct > 50, "left pane grew: {}", app.panes_pct);
        let wider = app.panes_pct;
        app.handle_key(ctrl_shift(KeyCode::Left)).unwrap();
        assert!(app.panes_pct < wider, "and shrank back");
        // The other divider is not touched: one key, one axis.
        assert_eq!(app.main_pct, main_before, "files|shell stayed where it was");
    }

    /// Right-click Paste in the shell must send text to the terminal, not try
    /// to paste files as it does in a file pane.
    #[test]
    fn shell_paste_sends_text_not_files() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        app.file_clip = None;
        app.run_menu_item(MenuItem::Paste).unwrap();
        // Whatever the clipboard held, this took the shell text path — never
        // the file path, whose messages talk about "files".
        let msg = app.message.clone().unwrap_or_default();
        assert!(!msg.contains("files"), "should not paste files in the shell: {:?}", msg);
    }

    #[test]
    fn snippet_launcher_filters_and_confirms() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_path_buf();
        let mut cfg = en_config();
        cfg.snippets = vec![
            cian_lua::Snippet { name: "list".into(), cmd: "ls -la".into(), enter: true, confirm: false },
            cian_lua::Snippet { name: "danger".into(), cmd: "rm -rf x".into(), enter: true, confirm: true },
        ];
        let mut app = App::new(p.clone(), p, cfg).unwrap();

        // Ctrl+Shift+Enter opens it from a file pane...
        let cse = KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL | KeyModifiers::SHIFT);
        app.handle_key(cse).unwrap();
        assert!(matches!(app.popup, Popup::Snippets { .. }), "Ctrl+Shift+Enter opens the launcher");
        app.popup = Popup::None;

        // ...and also while the shell pane is focused (the whole point — a plain
        // key there would go to the terminal instead).
        app.focused = FocusedPane::Shell;
        app.handle_key(cse).unwrap();
        assert!(matches!(app.popup, Popup::Snippets { .. }), "opens from the shell too");
        app.popup = Popup::None;
        app.focused = FocusedPane::Left;

        // Opening lists all; typing filters by name/command.
        app.start_snippets();
        assert!(matches!(app.popup, Popup::Snippets { .. }), "launcher opens");
        assert_eq!(app.snippet_matches("").len(), 2);
        assert_eq!(app.snippet_matches("dang").len(), 1);
        assert_eq!(app.snippet_matches("ls").len(), 1, "matches command text too");

        // A plain snippet is delivered and the picker closes.
        app.send_snippet(0);
        assert!(!matches!(app.popup, Popup::ConfirmSnippet { .. }), "no confirm for a safe snippet");

        // A confirm-flagged snippet routes through the confirmation.
        app.send_snippet(1);
        match &app.popup {
            Popup::ConfirmSnippet { name, cmd, .. } => {
                assert_eq!(name, "danger");
                assert_eq!(cmd, "rm -rf x");
            }
            _ => panic!("destructive snippet must confirm"),
        }
    }

    /// **同じ名前を1行に二度出さない。** シェルの `command not found: xyz` に
    /// `xyz:` を被せていた。画面に出る言葉なので、読まないと気づけない。
    /// 逆に終了コードしか返さない相手では、何が失敗したのかがこの行にしか
    /// 無いので頭を残す。
    #[test]
    fn a_failed_filter_names_the_command_only_when_the_shell_did_not() {
        use crate::viewer::filter_failure;
        // シェルが名乗っている。頭は付けない
        assert_eq!(
            filter_failure("nosuch", "zsh:1: command not found: nosuch", false),
            "zsh:1: command not found: nosuch. nothing changed"
        );
        // 引数付きでも、見るのは最初の語
        assert_eq!(
            filter_failure("tr a-z A-Z", "tr: missing operand", true),
            "tr: missing operand。何も変えていません"
        );
        // 終了コードだけである。何が失敗したのかはここにしか無い
        assert_eq!(
            filter_failure("grep foo", "exit 1", true),
            "grep foo: exit 1。何も変えていません"
        );
    }

    /// Ordinary pastes must still be pastes — the drop path only claims text
    /// that is entirely real files, and never while something is being typed.
    #[test]
    fn a_drop_never_steals_an_ordinary_paste() {
        let (_l, _r, mut app) = app_two_dirs(&["a.txt"], &[]);
        assert!(!app.accept_drop("just some words"), "prose is a paste");

        // Even a real path, while a text field is open, belongs to the field.
        let real = _l.path().join("a.txt").display().to_string();
        app.start_rename();
        assert!(!app.accept_drop(&real), "a text field keeps its paste");
        app.popup = Popup::None;

        // And the shell keeps its own — dropping a file on a terminal to get
        // its path onto the command line predates cian.
        app.focus(FocusedPane::Shell);
        assert!(!app.accept_drop(&real), "the shell keeps its paste");
    }

    #[test]
    fn shell_panel_starts_empty_and_focusing_it_does_not_block() {
        let (_d, mut app) = app_with(&["a.txt"]);
        assert_eq!(app.shell.count(), 0);

        // Focusing the shell must return immediately, leaving the spawn in
        // flight rather than blocking the event loop on fork/exec.
        app.focus(FocusedPane::Shell);
        assert!(app.shell.is_starting(), "spawn should be pending, not resolved inline");

        // The placeholder renders without a session present.
        let out = render(&mut app, 100, 24).join("\n");
        assert!(out.contains("starting shell"), "expected placeholder; got:\n{}", out);
    }

/// Who the advice about terminals is for. Not the window: it has no terminal,
/// and it sets none of the variables a good terminal sets — so it looked like
/// the worst one, and said so on every start.
mod advice_is_for_terminals {
    use super::*;

    #[test]
    fn only_the_legacy_windows_console_is_told_about_itself() {
        // (on Windows, host says it is a modern terminal)
        assert!(wants_terminal_advice(true, false), "the case it exists for");
        assert!(!wants_terminal_advice(true, true), "Windows Terminal is fine");
        assert!(!wants_terminal_advice(false, false), "not a Windows problem");
    }

    /// **The environment alone answered this wrongly.** Windows 11 hands a
    /// console off to Windows Terminal without setting `WT_SESSION`, so a
    /// real Windows Terminal was being told it was the legacy console and
    /// sent to run `wt cian-tui` (seen in the virtual machine:
    /// `WT_SESSION`, `WT_PROFILE_ID` and `TERM_PROGRAM` were all empty).
    /// The window class is what actually distinguishes them.
    #[test]
    fn the_window_class_says_which_console_is_drawing() {
        use crate::theme::host_is_legacy;
        assert!(host_is_legacy("ConsoleWindowClass"), "the one that cannot");
        assert!(
            !host_is_legacy("PseudoConsoleWindow"),
            "a pseudoconsole: Windows Terminal, an editor panel, ssh"
        );
        assert!(
            !host_is_legacy("CASCADIA_HOSTING_WINDOW_CLASS"),
            "Windows Terminal drawing it directly"
        );
    }

}
