//! ビューアのパネル（ドッキング・分割・タブ・フォーカス・マウス）の試験。

use super::*;

    /// Every popup goes through one door, and that door stands a live panel
    /// aside rather than writing over it.
    ///
    /// This fault was patched four separate times — the manual, the context
    /// menu, the switches, the operation queue — before anyone counted the
    /// places that raise a popup. There are ninety. The test walks a handful
    /// of the ones a hand can reach while a file is open beside the listing.
    #[test]
    fn a_popup_never_writes_over_an_open_panel() {
        for open in [
            ("the manual", "man"),
            ("the switches", "toggle"),
            ("the queue", "queue"),
            ("the sort picker", "sort"),
            ("bookmarks", "bookmark"),
        ] {
            let (label, verb) = open;
            let (_d, mut app) = viewer_on("alpha\nbravo\n");
            app.handle_key(code(KeyCode::F(12))).unwrap();
            app.handle_key(key('x')).unwrap();
            assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "{label}: edited");
            let dock = app.viewer_dock.expect("docked");
            app.focus(match dock {
                FocusedPane::Left => FocusedPane::Right,
                _ => FocusedPane::Left,
            });
            let _ = render(&mut app, 160, 30);

            run_cmd(&mut app, verb);
            if matches!(app.popup, Popup::Viewer { .. } | Popup::None) {
                // The verb refused for a reason of its own (nothing queued,
                // say). Nothing was displaced, so nothing was lost.
                continue;
            }
            assert!(
                app.viewer_return.is_some(),
                "{label} wrote over the panel instead of standing it aside",
            );
        }
    }

    /// The switches step aside for an open panel rather than over it — `T`
    /// reaches them from a listing while the panel is still what is in
    /// `self.popup`, so this ate the open file, unsaved edits and all.
    #[test]
    fn the_switches_do_not_eat_an_open_panel() {
        let (_d, mut app) = viewer_on("alpha\nbravo\n");
        app.handle_key(code(KeyCode::F(12))).unwrap();
        app.handle_key(key('x')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "edited");
        let dock = app.viewer_dock.expect("docked");
        app.focus(match dock {
            FocusedPane::Left => FocusedPane::Right,
            _ => FocusedPane::Left,
        });
        let _ = render(&mut app, 160, 30);

        app.handle_key(key('T')).unwrap();
        assert!(matches!(app.popup, Popup::Toggles { .. }), "the switches opened");
        assert!(app.viewer_return.is_some(), "and the file went aside, not away");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        match &app.popup {
            Popup::Viewer { dirty, .. } => assert!(*dirty, "the edits came back with it"),
            other => panic!("the panel should be back, got {other:?}"),
        }
    }

    /// A file open beside the listing is not thrown away by a question about
    /// the window.
    ///
    /// `self.popup` holds one thing, and a docked panel is in it — while the
    /// listing beside it still answers its own keys, by design. So `?` and `M`
    /// wrote straight over the open file, unsaved edits and all, while the ✕
    /// and `:q` both refused to close a dirty panel. Now the panel steps aside
    /// and comes back, the way the panel's own menu has always done.
    #[test]
    fn the_manual_and_the_menu_step_aside_rather_than_over_the_panel() {
        for (what, open) in [
            ("the manual", (|a: &mut App| a.handle_key(key('?')).unwrap()) as fn(&mut App)),
            ("the menu", |a: &mut App| a.handle_key(key('M')).unwrap()),
        ] {
            let (_d, mut app) = viewer_on("alpha\nbravo\n");
            // Dock it beside the listing, and dirty it, so what is at stake is
            // the same thing ✕ and `:q` refuse to discard.
            app.handle_key(code(KeyCode::F(12))).unwrap();
            app.handle_key(key('x')).unwrap();
            assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "edited: {what}");
            let dock = app.viewer_dock.expect("docked");
            let edited = viewer_lines(&app);
            // Focus the listing beside it — this is the state where the
            // listing's own keys run with the panel still in the popup slot.
            app.focus(match dock {
                FocusedPane::Left => FocusedPane::Right,
                _ => FocusedPane::Left,
            });
            let _ = render(&mut app, 160, 30);

            open(&mut app);
            assert!(
                !matches!(app.popup, Popup::None),
                "{what} opened",
            );
            assert!(
                app.viewer_return.is_some(),
                "{what} put the panel aside rather than over it",
            );

            // And closing it brings the file back, edits intact.
            app.handle_key(code(KeyCode::Esc)).unwrap();
            match &app.popup {
                Popup::Viewer { dirty, .. } => assert!(*dirty, "{what}: the edits survived"),
                other => panic!("{what}: the panel should be back, got {other:?}"),
            }
            assert_eq!(viewer_lines(&app), edited, "{what}: and it is the same buffer");
        }
    }

    /// A right-click inside the open file belongs to the file.
    ///
    /// The single-pane block claimed every click in the window — it asked only
    /// whether a panel was docked, never where the pointer was — and returned
    /// before the panel's own mouse handling ran. So a right-click in the
    /// editor opened the *pane's* menu, and took the file with it.
    #[test]
    fn a_right_click_in_the_docked_panel_opens_the_panels_own_menu() {
        let (_d, mut app) = viewer_on("alpha\nbravo\ncharlie\n");
        app.handle_key(code(KeyCode::F(12))).unwrap();
        let _ = render(&mut app, 160, 30);
        let f = app.viewer_frame;
        assert!(f.width > 0 && f.height > 0, "the panel was measured");

        app.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Right),
            column: f.x + f.width / 2,
            row: f.y + f.height / 2,
            modifiers: KeyModifiers::NONE,
        });
        assert!(
            matches!(app.popup, Popup::ContextMenu { .. }),
            "a menu opened, got {:?}",
            app.popup,
        );
        // The panel's menu, not the pane's: the panel's is the one that puts
        // the file aside rather than over it.
        assert!(
            app.viewer_return.is_some(),
            "it was the panel's own menu — the file is still there behind it",
        );
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "and Esc goes back to the file");
    }

    /// Tab crosses panes — but not out of a prompt, taking what was typed with
    /// it. The prompt row is only drawn for the pane the panel is docked in, so
    /// moving the focus made a half-typed search vanish.
    #[test]
    fn tab_does_not_walk_out_of_a_viewer_prompt() {
        let (_d, mut app) = viewer_on("alpha\nbravo\n");
        app.handle_key(key('/')).unwrap();
        for c in "brav".chars() {
            app.handle_key(key(c)).unwrap();
        }
        let focus_before = app.focused;
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, focus_before, "the focus stayed put");
        match &app.popup {
            Popup::Viewer { find_input: Some(q), .. } => assert_eq!(q, "brav", "and so did the query"),
            other => panic!("the search prompt should still be open, got {other:?}"),
        }
    }

    /// The tab strip: every open file named, and the mouse able to reach both
    /// the arrows and the names. Also that a menu opened from the viewer is
    /// drawn *over* it rather than instead of it.
    #[test]
    fn the_tab_strip_is_visible_and_clickable() {
        let d = tempfile::tempdir().unwrap();
        for n in ["alpha.txt", "beta.txt", "gamma.txt"] {
            std::fs::write(d.path().join(n), format!("{n}\n")).unwrap();
        }
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        for n in ["alpha.txt", "beta.txt", "gamma.txt"] {
            let path = app.active_pane().unwrap().entries.iter().find(|e| e.name == n).unwrap().path.clone();
            app.active_pane_mut().unwrap().marks.insert(path);
        }
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let screen = render(&mut app, 160, 30).join("\n");
        for n in ["alpha.txt", "beta.txt", "gamma.txt"] {
            assert!(screen.contains(n), "every open file is named in the strip:\n{screen}");
        }
        assert!(!app.viewer_tab_rects.is_empty(), "and each has somewhere to click");

        let shown = |app: &App| match &app.popup {
            Popup::Viewer { view, .. } => view.lines.join("\n"),
            other => panic!("not a viewer: {other:?}"),
        };
        let click = |app: &mut App, c: u16, r: u16| {
            app.handle_mouse(crossterm::event::MouseEvent {
                kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: c,
                row: r,
                modifiers: KeyModifiers::NONE,
            });
        };

        // Click the third tab by name.
        let (rect, _) = app.viewer_tab_rects[2];
        click(&mut app, rect.x + 1, rect.y);
        assert_eq!(shown(&app), "gamma.txt", "clicked straight to the third");

        // The arrows step, at their fixed columns.
        let f = app.viewer_frame;
        click(&mut app, f.x + 2, f.y);
        assert_eq!(shown(&app), "beta.txt", "◂ went back one");
        click(&mut app, f.x + 4, f.y);
        assert_eq!(shown(&app), "gamma.txt", "▸ went forward one");

        // A menu opened from the viewer keeps the file on screen behind it.
        let _ = render(&mut app, 160, 30);
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        let screen = render(&mut app, 160, 30).join("\n");
        assert!(screen.contains("gamma.txt"), "the file is still there:\n{screen}");
        assert!(
            screen.contains("Theme") || screen.contains("テーマ"),
            "with the menu over it:\n{screen}",
        );
    }

    /// The mouse reaches both halves of a split and both tab arrows. All of
    /// this is geometry, and the geometry used to be measured against a
    /// viewer that filled the screen even when it had half of it.
    #[test]
    fn the_mouse_reaches_the_other_half_and_the_tab_arrows() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "AAA\n").unwrap();
        std::fs::write(d.path().join("b.txt"), "BBB\n").unwrap();
        std::fs::write(d.path().join("c.txt"), "CCC\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        for n in ["a.txt", "b.txt", "c.txt"] {
            let path = app.active_pane().unwrap().entries.iter().find(|e| e.name == n).unwrap().path.clone();
            app.active_pane_mut().unwrap().marks.insert(path);
        }
        // Marked files open together; F12 gives the panel the window, which
        // is the geometry a split is measured against here.
        app.handle_key(code(KeyCode::Enter)).unwrap();
        app.handle_key(code(KeyCode::F(12))).unwrap();
        let shown = |app: &App| match &app.popup {
            Popup::Viewer { view, .. } => view.lines.join("\n"),
            other => panic!("not a viewer: {other:?}"),
        };
        let click = |app: &mut App, c: u16, r: u16| {
            app.handle_mouse(crossterm::event::MouseEvent {
                kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: c,
                row: r,
                modifiers: KeyModifiers::NONE,
            });
        };

        // The arrows step through the open files.
        let _ = render(&mut app, 160, 30);
        let f = app.viewer_frame;
        click(&mut app, f.x + 2, f.y);
        assert_eq!(shown(&app), "CCC", "◂ wrapped back to the last");
        click(&mut app, f.x + 4, f.y);
        assert_eq!(shown(&app), "AAA", "▸ came round again");

        // Split, then click the half the keyboard is not on.
        app.handle_key(KeyEvent::new(KeyCode::F(8), KeyModifiers::SHIFT)).unwrap();
        let _ = render(&mut app, 160, 30);
        let theirs = app.viewer_half_rects[1];
        assert!(theirs.width > 0, "the other half was measured");
        // Well inside it: its own left edge is the seam with the first half,
        // and a click on a seam is a resize.
        click(&mut app, theirs.x + 8, theirs.y + 3);
        assert_eq!(
            shown(&app),
            "BBB",
            "the keyboard crossed to the half that was clicked (halves {:?}, frame {:?}, dock {:?}, zoomed {})",
            app.viewer_half_rects,
            app.viewer_frame,
            app.viewer_dock,
            app.zoomed,
        );
        let theirs = app.viewer_half_rects[1];
        click(&mut app, theirs.x + 5, theirs.y + 3);
        assert_eq!(shown(&app), "AAA", "and back again");
    }

    /// A split must not draw anything but the viewer. It used to draw every
    /// popup as though it were one — so the menu, and worse the quit
    /// confirmation, were on screen and invisible, quietly taking the Enter
    /// that followed.
    #[test]
    fn a_split_does_not_swallow_the_dialogs_that_open_over_it() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "AAA\n").unwrap();
        std::fs::write(d.path().join("b.txt"), "BBB\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        for n in ["a.txt", "b.txt"] {
            let path = app.active_pane().unwrap().entries.iter().find(|e| e.name == n).unwrap().path.clone();
            app.active_pane_mut().unwrap().marks.insert(path);
        }
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 160, 30);
        app.handle_key(KeyEvent::new(KeyCode::F(8), KeyModifiers::SHIFT)).unwrap();

        // Shift+Enter opens the menu, and the menu is drawn.
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert!(matches!(app.popup, Popup::ContextMenu { .. }), "the menu opened");
        let screen = render(&mut app, 160, 30).join("\n");
        assert!(
            screen.contains("Theme") || screen.contains("テーマ"),
            "the menu is actually on screen:\n{screen}",
        );
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "and the file came back");

        // Closing every file leaves nothing of the split behind, so the next
        // dialog to open is visible.
        quit_viewer(&mut app);
        quit_viewer(&mut app);
        assert!(matches!(app.popup, Popup::None), "viewer gone: {:?}", app.popup);
        assert!(app.viewer_split.is_none(), "and so is the split");
        app.handle_key(key('q')).unwrap();
        let screen = render(&mut app, 160, 30).join("\n");
        assert!(!matches!(app.popup, Popup::None), "the quit confirmation opened");
        assert!(
            screen.contains("uit") || screen.contains("終了"),
            "and is on screen:\n{screen}",
        );
    }

    /// `:q` closes the file it was typed into, not the viewer. In a split it
    /// used to take the other half down with it — two files read together,
    /// one `:q`, and both were gone.
    #[test]
    fn q_in_a_split_closes_only_the_half_it_was_typed_into() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "AAA\n").unwrap();
        std::fs::write(d.path().join("b.txt"), "BBB\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        for n in ["a.txt", "b.txt"] {
            let path =
                app.active_pane().unwrap().entries.iter().find(|e| e.name == n).unwrap().path.clone();
            app.active_pane_mut().unwrap().marks.insert(path);
        }
        app.handle_key(code(KeyCode::F(3))).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::F(8), KeyModifiers::SHIFT)).unwrap();
        let shown = |app: &App| match &app.popup {
            Popup::Viewer { view, .. } => view.lines.join("\n"),
            other => panic!("not a viewer: {other:?}"),
        };
        assert_eq!(shown(&app), "AAA");

        // `:q` on the half in focus leaves the other one being read.
        for k in [':', 'q'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(app.viewer_split.is_none(), "the split is over");
        assert_eq!(shown(&app), "BBB", "the other half is what's left");

        // The second `:q` has nothing else open, so the viewer closes.
        for k in [':', 'q'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::None), "the last file closes the viewer");
    }

    /// The vim keys the viewer was missing: `*` searches the word under the
    /// cursor, `~` swaps its case, `>>` shifts a line by a tab stop, and `zz`
    /// puts the cursor's line in the middle of the window without moving it.
    #[test]
    fn star_tilde_shift_and_zz() {
        let (_d, mut app) = viewer_on("alpha beta\ngamma\nbeta again\n");
        app.handle_key(key('w')).unwrap(); // onto "beta"
        app.handle_key(key('*')).unwrap();
        match &app.popup {
            Popup::Viewer { find_query, line, .. } => {
                assert_eq!(find_query.as_deref(), Some("beta"), "the word under the cursor");
                assert_eq!(*line, 2, "and it jumped to the next one");
            }
            other => panic!("expected the viewer, got {other:?}"),
        }

        let (_d2, mut app2) = viewer_on("abc\n");
        app2.handle_key(key('~')).unwrap();
        assert_eq!(viewer_lines(&app2)[0], "Abc");
        app2.handle_key(key('~')).unwrap();
        assert_eq!(viewer_lines(&app2)[0], "ABc", "it walks along");

        app2.handle_key(key('>')).unwrap();
        app2.handle_key(key('>')).unwrap();
        assert!(viewer_lines(&app2)[0].starts_with("    "), "{:?}", viewer_lines(&app2));
        app2.handle_key(key('<')).unwrap();
        app2.handle_key(key('<')).unwrap();
        assert_eq!(viewer_lines(&app2)[0], "ABc", "and back");

        let (_d3, mut app3) =
            viewer_on(&(1..=200).map(|i| format!("l{i}\n")).collect::<String>());
        let _ = render(&mut app3, 100, 30);
        for k in ['1', '0', '0', 'G'] {
            app3.handle_key(key(k)).unwrap();
        }
        let _ = render(&mut app3, 100, 30);
        app3.handle_key(key('z')).unwrap();
        app3.handle_key(key('z')).unwrap();
        match &app3.popup {
            Popup::Viewer { line, scroll, .. } => {
                assert_eq!(*line, 99, "the cursor stayed");
                assert!(*scroll > 0 && *scroll < 99, "the line moved to the middle: {scroll}");
            }
            other => panic!("expected the viewer, got {other:?}"),
        }
    }

    /// `Enter` reads the file where its listing was — the *same* viewer,
    /// docked in that pane, with everything it can do. `F3` gives the same
    /// file the whole window; `:q` closes it and the listing is there again.
    #[test]
    fn enter_docks_the_panel_in_the_pane_and_f12_zooms_it() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "alpha\nbeta\n").unwrap();
        let body: String = (1..=200).map(|i| format!("line {i}\n")).collect();
        std::fs::write(d.path().join("b.log"), &body).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        cursor_on(&mut app, "b.log");

        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the viewer opened");
        assert_eq!(app.viewer_dock, Some(FocusedPane::Left), "docked in this pane");

        // It is drawn in the pane, not over the window: the other pane still
        // lists its files beside it.
        let rows = render(&mut app, 120, 30);
        let screen = rows.join("\n");
        assert!(screen.contains("line 1"), "the file is in the pane:\n{screen}");
        assert!(screen.contains("a.txt"), "and the other pane still lists files");
        assert!(app.viewer_frame.width < 70, "it takes the pane's width: {:?}", app.viewer_frame);

        // Everything the viewer can do, it can do here — vi motions and all.
        for k in ['1', '0', '0', 'G'] {
            app.handle_key(key(k)).unwrap();
        }
        match &app.popup {
            Popup::Viewer { line, .. } => assert_eq!(*line, 99, "100G in a docked file"),
            other => panic!("expected the viewer, got {other:?}"),
        }

        // Everything the panel has to say is along the foot of the window: its
        // keys on the hint bar, its mode and position on the status bar.
        let rows = render(&mut app, 120, 30);
        let bottom = rows[rows.len().saturating_sub(2)].clone();
        let status = rows[rows.len() - 1].clone();
        assert!(
            bottom.contains("search") || bottom.contains("検索"),
            "the file's hints are on the bottom bar: {bottom:?}",
        );
        assert!(status.contains("READ"), "the mode is on the status bar: {status:?}");
        assert!(status.contains("100:1"), "…and where the cursor is: {status:?}");
        // Not in the panel's own frame any more.
        let framed = rows.iter().take(rows.len() - 3).any(|r| r.contains("READ"));
        assert!(!framed, "the frame gave the badge up:\n{rows:#?}");

        // The `:` line is cian's own, so it has the width of the window.
        app.handle_key(key(':')).unwrap();
        let rows = render(&mut app, 120, 30);
        let prompt = rows[rows.len().saturating_sub(3)].clone();
        assert!(prompt.contains(":_"), "the prompt is on cian's prompt row: {prompt:?}");
        assert!(
            rows[rows.len() - 1].contains("COMMAND"),
            "and the mode says so: {:?}",
            rows[rows.len() - 1],
        );
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // Tab crosses to the listing beside it; the file stays.
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Right);
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the file is still open");
        app.handle_key(key('j')).unwrap();
        assert!(app.right.active_ref().cursor > 0, "j moved the listing's cursor");
        let rows = render(&mut app, 120, 30);
        let bottom = rows[rows.len().saturating_sub(2)].clone();
        assert!(
            !(bottom.contains("whole window") || bottom.contains("全画面へ")),
            "the file's hints stepped aside: {bottom:?}",
        );
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Left, "and back to the file");

        // F12 (and F3, which used to mean this) zooms the pane it is docked
        // in, so the panel fills the window without being a second mode.
        app.handle_key(code(KeyCode::F(12))).unwrap();
        assert!(app.zoomed, "the pane zoomed");
        assert_eq!(app.viewer_dock, Some(FocusedPane::Left), "still the same docked panel");
        let full = render(&mut app, 120, 30);
        assert!(full.iter().any(|r| r.contains("line 100")), "still the same place in it");
        assert!(app.viewer_frame.width > 100, "and it has the window now");
        app.handle_key(code(KeyCode::F(12))).unwrap();
        assert!(!app.zoomed, "and back to the pane");

        // `:q` closes it and the listing is back.
        for k in [':', 'q'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::None));
        let back = render(&mut app, 120, 30);
        assert!(back.iter().any(|r| r.contains("b.log")), "the listing is there");
    }

    /// The panel is one surface among the window's, not a dialog over them:
    /// a click on the listing beside it moves the focus there, `Shift+H` /
    /// `Shift+L` / `Shift+J` move it while reading, and `F3` reads a file in
    /// the *other* pane rather than opening a second kind of window.
    #[test]
    fn the_panel_gives_the_focus_up_to_a_click_and_to_shift_hjl() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "alpha\nbeta\n").unwrap();
        std::fs::write(d.path().join("b.txt"), "gamma\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let _ = render(&mut app, 120, 30);
        assert_eq!(app.viewer_dock, Some(FocusedPane::Left));

        // A click on the listing beside it takes the focus.
        let r = app.layout_rects.right;
        app.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: r.x + 3,
            row: r.y + 3,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.focused, FocusedPane::Right, "the click moved the focus");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the file is still open");

        // Shift+H comes back to it, Shift+J goes down to the shell.
        app.handle_key(KeyEvent::new(KeyCode::Char('H'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(app.focused, FocusedPane::Left);
        app.handle_key(KeyEvent::new(KeyCode::Char('J'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(app.focused, FocusedPane::Shell, "Shift+J while reading");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // …but not while editing: there `H` is a character.
        app.focus(FocusedPane::Left);
        app.handle_key(key('i')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(app.focused, FocusedPane::Left, "the editor kept the key");
        assert!(viewer_lines(&app)[0].contains('L'), "…and typed it: {:?}", viewer_lines(&app));
        app.handle_key(code(KeyCode::Esc)).unwrap();
        quit_viewer_discarding(&mut app);

        // `F3` reads the file under the cursor in the *other* pane.
        app.focus(FocusedPane::Left);
        cursor_on(&mut app, "b.txt");
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert_eq!(app.viewer_dock, Some(FocusedPane::Right), "opened over there");
        assert_eq!(app.focused, FocusedPane::Right, "and the focus followed it");
        assert_eq!(viewer_lines(&app), ["gamma"], "the file the cursor was on");
        let rows = render(&mut app, 120, 30);
        assert!(
            rows.iter().any(|r| r.contains("a.txt")),
            "the listing is still there, on the left:\n{rows:#?}",
        );
    }

    /// `F3` into a pane that is already reading something adds a tab there
    /// rather than replacing what is open — and it used to do nothing at all,
    /// because a leftover "F3 means full window" branch cleared the dock and
    /// returned before opening anything.
    #[test]
    fn f3_into_a_busy_pane_opens_another_tab() {
        let d = tempfile::tempdir().unwrap();
        for (n, b) in [("a.txt", "AAA\n"), ("b.txt", "BBB\n")] {
            std::fs::write(d.path().join(n), b).unwrap();
        }
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let go = |app: &mut App, n: &str| {
            app.focus(FocusedPane::Left);
            let at =
                app.active_pane().unwrap().entries.iter().position(|e| e.name == n).unwrap();
            app.active_pane_mut().unwrap().cursor = at;
            app.handle_key(code(KeyCode::F(3))).unwrap();
        };

        go(&mut app, "a.txt");
        assert_eq!(app.viewer_dock, Some(FocusedPane::Right));
        assert_eq!(viewer_lines(&app), ["AAA"]);

        go(&mut app, "b.txt");
        assert_eq!(viewer_lines(&app), ["BBB"], "the second one is what is being read");
        assert_eq!(app.viewer_tab_count(), 2, "and the first is still open, as a tab");
        assert_eq!(app.viewer_dock, Some(FocusedPane::Right), "in the same pane");

        // Shift+F2 steps back to the one that was there.
        app.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(viewer_lines(&app), ["AAA"], "the tab strip has both");
    }

    /// The borders resize while the panel is docked — with the mouse and
    /// with Ctrl+Shift+arrows. Both belong to the window's layout, so neither
    /// is the panel's to swallow.
    #[test]
    fn the_panes_still_resize_while_the_panel_is_open() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let _ = render(&mut app, 120, 30);
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the panel is open");
        let before = app.layout_rects.left.width;

        // Ctrl+Shift+Left narrows the left pane.
        app.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::CONTROL | KeyModifiers::SHIFT))
            .unwrap();
        let _ = render(&mut app, 120, 30);
        assert!(app.layout_rects.left.width < before, "the keyboard resized it");

        // And the seam between the panes can still be grabbed and dragged.
        // The seam between the two panes: tall and narrow. (The other one is
        // the horizontal seam above the shell.)
        let seam = app
            .dividers
            .iter()
            .find(|d| d.zone.width <= 2 && d.zone.height > 2)
            .map(|d| d.zone)
            .expect("a vertical seam to grab");
        let narrowed = app.layout_rects.left.width;
        app.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: seam.x,
            row: seam.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        assert!(
            app.drag.is_some(),
            "the border was grabbed rather than the panel (seam {seam:?}, dividers {:?})",
            app.dividers.iter().map(|d| d.zone).collect::<Vec<_>>(),
        );
        app.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Drag(crossterm::event::MouseButton::Left),
            column: seam.x + 12,
            row: seam.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        let _ = render(&mut app, 120, 30);
        assert!(app.layout_rects.left.width > narrowed, "and dragging moved it");
    }

    /// Clicking into a line of Japanese lands on the character that was
    /// clicked. A full-width character is one buffer character but two drawn
    /// columns; counting every character as one column put the cursor a
    /// character further left for every wide one before it, so a drag over a
    /// Japanese line selected somewhere else entirely.
    #[test]
    fn a_click_lands_where_it_was_aimed_on_a_wide_line() {
        let (_d, mut app) = viewer_on("あいうえお\nabcde\n");
        let _ = render(&mut app, 100, 30);
        let body = app.viewer_rect;
        let text_x = body.x + app.viewer_gutter;
        let click = |app: &mut App, cells: u16, kind| {
            app.handle_mouse(crossterm::event::MouseEvent {
                kind,
                column: text_x + cells,
                row: body.y,
                modifiers: KeyModifiers::NONE,
            });
        };
        use crossterm::event::{MouseButton, MouseEventKind};
        let at = |app: &App| match &app.popup {
            Popup::Viewer { col, .. } => *col,
            other => panic!("expected the panel, got {other:?}"),
        };

        // Cell 0 and 1 are both あ; cells 2 and 3 are い; 8 and 9 are お.
        for (cell, want) in [(0u16, 0usize), (1, 0), (2, 1), (3, 1), (8, 4), (9, 4)] {
            click(&mut app, cell, MouseEventKind::Down(MouseButton::Left));
            assert_eq!(at(&app), want, "cell {cell} is character {want}");
        }

        // And a drag from あ to う selects those three characters, not one.
        click(&mut app, 0, MouseEventKind::Down(MouseButton::Left));
        click(&mut app, 5, MouseEventKind::Drag(MouseButton::Left));
        match &app.popup {
            Popup::Viewer { anchor, line, col, visual: Some(ViewVisual::Char), .. } => {
                assert_eq!((*anchor, (*line, *col)), ((0, 0), (0, 2)), "あ through う");
            }
            other => panic!("expected a character selection, got {other:?}"),
        }
    }

    /// The wheel belongs to whatever the pointer is over. With the editor
    /// panel open it took every wheel event in the window, so a flick over
    /// the listing beside it moved the file's cursor instead.
    #[test]
    fn the_wheel_follows_the_pointer_not_the_focus() {
        let names: Vec<String> = (0..60).map(|i| format!("f{i:03}.txt")).collect();
        let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
        let (_d, mut app) = app_with(&refs);
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.viewer_dock, Some(FocusedPane::Left), "the panel is on the left");
        let _ = render(&mut app, 100, 40);

        let line_of = |app: &App| match &app.popup {
            Popup::Viewer { line, .. } => *line,
            other => panic!("expected the panel, got {other:?}"),
        };
        let before = line_of(&app);
        let right = app.layout_rects.right;
        app.handle_mouse(mouse(MouseEventKind::ScrollDown, right.x + 4, right.y + 4));
        assert_eq!(line_of(&app), before, "the file did not move");
        assert!(app.right.active_ref().cursor > 0, "the listing under the pointer did");
    }

    /// Every preset draws a readable Markdown preview — measured off the
    /// screen, with the content that raised it: Japanese paragraphs, headings
    /// with rules under them, inline code, links and a list.
    #[test]
    fn the_preview_reads_on_every_preset() {
        use crate::theme::{set_theme, theme_preset, ResolvedTheme};
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let md = "# Change Log\n\nAll notable changes to the \"crmaine\" extension will be documented.\n\n                  ## [Unreleased]\n\n## 0.6.5 — 外部システム参照\n\n                  RAG・Agent が「社内資料を読む」だけでなく、サーバ・実DB を見に行けるようにした版。\n\n                  ### 新機能: 外部システムの参照\n\n- サーバ参照（SSH）: `crmaine.servers` を設定すると\n\n> 引用\n";
        for name in [
            "solarized-dark", "nord", "tokyo-night", "dracula", "gruvbox-dark", "monokai-pro",
            "solarized-light", "github-light", "ayu-light", "bluloco-light", "gruvbox-light",
            "catppuccin-latte",
        ] {
            set_theme(theme_preset(name).unwrap());
            let d = tempfile::tempdir().unwrap();
            std::fs::write(d.path().join("a.md"), md).unwrap();
            let p = d.path().to_path_buf();
            let mut app = App::new(p.clone(), p, en_config()).unwrap();
            cursor_on(&mut app, "a.md");
            app.handle_key(code(KeyCode::Enter)).unwrap();
            app.handle_key(code(KeyCode::F(12))).unwrap();
            let buf = render_buf(&mut app, 110, 34);
            let f = app.viewer_frame;
            // The style grid has to cover every character; one that falls off
            // the end is drawn with no colour at all, which on some terminals
            // is indistinguishable from the background.
            if let Popup::Viewer { view, md_styles, .. } = &app.popup {
                for (i, l) in view.lines.iter().enumerate() {
                    let got = md_styles.get(i).map(|r| r.len()).unwrap_or(0);
                    assert!(got >= l.chars().count(), "{name}: row {i} has {got} styles for {} chars", l.chars().count());
                }
            }
            let mut worst = f32::MAX;
            let mut at = String::new();
            for y in f.y + 1..f.y + f.height - 1 {
                for x in f.x + 1..f.x + f.width - 1 {
                    let c = &buf[(x, y)];
                    if c.symbol().trim().is_empty() {
                        continue;
                    }
                    let cr = crate::render::contrast_ratio(c.fg, c.bg);
                    if cr < worst {
                        worst = cr;
                        at = format!("{:?} {:?} on {:?}", c.symbol(), c.fg, c.bg);
                    }
                }
            }
            // 4.0 rather than 3.0: body text at 3:1 passes a checklist and
            // is still hard to read, which is what "見にくい" meant.
            assert!(worst >= 4.0, "{name}: {at} is {worst:.2}:1");
        }
        set_theme(ResolvedTheme::DARK);
    }

    /// The wheel moves the view, both ways, and takes the cursor only when it
    /// would otherwise be left off screen.
    #[test]
    fn the_wheel_scrolls_the_panel_in_both_directions() {
        use crossterm::event::{MouseButton, MouseEventKind};
        let long: String = (0..40).map(|i| format!("word{i:02} ")).collect();
        let body = format!("{long}\n{}", "filler\n".repeat(60));
        let (_d, mut app) = viewer_on(&body);
        let _ = render(&mut app, 100, 30);
        let wheel = |app: &mut App, kind| {
            let r = app.viewer_rect;
            app.handle_mouse(crossterm::event::MouseEvent {
                kind,
                column: r.x + 4,
                row: r.y + 2,
                modifiers: KeyModifiers::NONE,
            });
        };
        let at = |app: &App| match &app.popup {
            Popup::Viewer { scroll, hscroll, line, .. } => (*scroll, *hscroll, *line),
            other => panic!("expected the panel, got {other:?}"),
        };

        // Down and back up.
        wheel(&mut app, MouseEventKind::ScrollDown);
        assert_eq!(at(&app).0, 3, "the view moved, three lines");
        assert!(at(&app).2 >= 3, "and the cursor came along rather than scrolling away");
        wheel(&mut app, MouseEventKind::ScrollUp);
        assert_eq!(at(&app).0, 0);

        // Sideways, for the terminals that report it.
        wheel(&mut app, MouseEventKind::ScrollRight);
        assert_eq!(at(&app).1, 3, "three columns right");
        wheel(&mut app, MouseEventKind::ScrollLeft);
        assert_eq!(at(&app).1, 0);

        // The wheel does not move the cursor while it stays in view: a flick
        // over a file should not change where typing would land.
        let before = at(&app).2;
        wheel(&mut app, MouseEventKind::ScrollDown);
        wheel(&mut app, MouseEventKind::ScrollUp);
        assert_eq!(at(&app).2, before, "the cursor stayed put");

        // A click still places it.
        app.handle_mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: app.viewer_rect.x + app.viewer_gutter + 2,
            row: app.viewer_rect.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(at(&app).2, at(&app).0 + 1, "the row that was clicked");
    }

    /// Both bars are drawn on the frame, and only when there is something off
    /// screen to report.
    #[test]
    fn the_panel_says_how_much_is_off_screen() {
        let bars = |app: &mut App| {
            let buf = render_buf(app, 100, 20);
            let f = app.viewer_frame;
            let right: String = (f.y..f.y + f.height)
                .map(|y| buf[(f.x + f.width - 1, y)].symbol().to_string())
                .collect();
            let bottom: String = (f.x..f.x + f.width)
                .map(|x| buf[(x, f.y + f.height - 1)].symbol().to_string())
                .collect();
            (right, bottom)
        };

        // A short, narrow file: nothing to say, so nothing is drawn.
        let (_d, mut app) = viewer_on("one\ntwo\n");
        let (right, bottom) = bars(&mut app);
        assert!(!right.contains('┃'), "no vertical bar: {right:?}");
        assert!(!bottom.contains('━'), "no horizontal bar: {bottom:?}");

        // Taller than the panel: a bar down the right border.
        let (_d, mut app) = viewer_on(&"line\n".repeat(200));
        let (right, _) = bars(&mut app);
        assert!(right.contains('┃'), "a vertical bar: {right:?}");

        // Wider than the panel: a bar along the bottom border.
        let long: String = (0..40).map(|i| format!("word{i:02} ")).collect();
        let (_d, mut app) = viewer_on(&format!("{long}\n"));
        let (_, bottom) = bars(&mut app);
        assert!(bottom.contains('━'), "a horizontal bar: {bottom:?}");
    }

    /// Tab crosses the window; Shift+Tab steps the tab strip of whatever has
    /// the focus. Between two listings, between a listing and a file open in
    /// the editor panel, and between two of those panels — one key, because
    /// they are all just "the other side".
    #[test]
    fn tab_crosses_the_window_and_shift_tab_walks_the_tabs() {
        let (_l, _r, mut app) = app_two_dirs(&["a.txt", "b.txt"], &["c.txt"]);
        let _ = render(&mut app, 120, 30);

        // Listing ↔ listing.
        assert_eq!(app.focused, FocusedPane::Left);
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Right);
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Left);

        // Shift+Tab is this pane's own tabs, not the other pane.
        app.handle_key(key('t')).unwrap(); // a second tab here — asks first
        app.handle_key(code(KeyCode::Enter)).unwrap(); // yes
        assert_eq!(app.left.tabs.len(), 2, "two tabs open");
        let before = app.left.active;
        app.handle_key(code(KeyCode::BackTab)).unwrap();
        assert_ne!(app.left.active, before, "Shift+Tab stepped the tab strip");
        assert_eq!(app.focused, FocusedPane::Left, "and left the focus where it was");

        // Listing ↔ editor panel.
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.viewer_dock, Some(FocusedPane::Left), "a file open on the left");
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Right, "crossed to the listing");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the file stayed open");
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Left, "and back into the panel");

        // Panel ↔ panel: open one on the other side too.
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Right);
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.viewer_dock, Some(FocusedPane::Right), "and one open here");
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Left, "Tab crosses between two panels too");

        // The shell is not on the Tab circuit: Shift+J is how you get there.
        app.handle_key(code(KeyCode::Tab)).unwrap();
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_ne!(app.focused, FocusedPane::Shell, "Tab never lands on the shell");
    }

    /// Focus follows the mouse to the panel as well as away from it. Clicking
    /// the panel from another pane used to do nothing at all: the panel's own
    /// mouse handling only runs for the focused pane, so the click was
    /// swallowed on the way in.
    #[test]
    fn clicking_the_docked_panel_focuses_it() {
        let (_d, mut app) = app_with(&["a.txt", "b.log"]);
        cursor_on(&mut app, "b.log");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.viewer_dock, Some(FocusedPane::Left), "docked on the left");
        let _ = render(&mut app, 120, 30);
        let frame = app.viewer_frame;

        let click = |app: &mut App, column: u16, row: u16| {
            app.handle_mouse(crossterm::event::MouseEvent {
                kind: crossterm::event::MouseEventKind::Down(
                    crossterm::event::MouseButton::Left,
                ),
                column,
                row,
                modifiers: KeyModifiers::NONE,
            });
        };

        // Away: the listing beside it takes the focus.
        let (right, shell) = (app.layout_rects.right, app.layout_rects.shell);
        click(&mut app, right.x + 4, right.y + 3);
        assert_eq!(app.focused, FocusedPane::Right, "the listing took it");

        // …and back. This is the direction that did not work.
        click(&mut app, frame.x + 4, frame.y + 3);
        assert_eq!(app.focused, FocusedPane::Left, "the panel took it back");

        // From the shell, too.
        click(&mut app, shell.x + 4, shell.y + 1);
        assert_eq!(app.focused, FocusedPane::Shell);
        click(&mut app, frame.x + 4, frame.y + 3);
        assert_eq!(app.focused, FocusedPane::Left, "and back from the shell");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the file is still open");
    }

    /// A menu opened from the docked panel leaves the file stashed behind it,
    /// and the stash was drawn over the whole window: opening the menu looked
    /// like the panel had maximised itself, and Esc "restored" it.
    #[test]
    fn the_menu_does_not_move_the_docked_panel() {
        let (_d, mut app) = app_with(&["a.txt", "b.log"]);
        cursor_on(&mut app, "b.log");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.viewer_dock, Some(FocusedPane::Left), "docked in this pane");
        let _ = render(&mut app, 120, 30);
        let docked_frame = app.viewer_frame;

        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert!(matches!(app.popup, Popup::ContextMenu { .. }), "the menu opened");
        assert!(app.viewer_return.is_some(), "with the file waiting behind it");

        // The panel stays where it was: the pane beside it still lists files,
        // which it cannot do if the panel has taken the window.
        let rows = render(&mut app, 120, 30);
        let screen = rows.join("\n");
        assert!(screen.contains("b.log"), "the file is still shown:\n{screen}");
        assert!(screen.contains("Name"), "the other pane's listing is intact:\n{screen}");
        assert!(screen.contains("a.txt"), "with its files on it:\n{screen}");

        // Esc puts the menu away and changes nothing else.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the file is back");
        let _ = render(&mut app, 120, 30);
        assert_eq!(app.viewer_frame, docked_frame, "in the same place it was");
    }

    /// `/` gets the same treatment as `:`: a prompt line above the hints, and
    /// the text gives up the row so nothing of the file is covered by it.
    #[test]
    fn the_viewer_search_prompt_sits_above_the_hints() {
        let (_d, mut app) = viewer_on("alpha\nbeta\ngamma\n");
        let before = render(&mut app, 100, 30);
        app.handle_key(key('/')).unwrap();
        app.handle_key(key('b')).unwrap();
        let rows = render(&mut app, 100, 30);
        let hints = rows[rows.len() - 2].clone();
        let prompt = rows[rows.len() - 3].clone();
        assert!(prompt.contains("/b_"), "what is being typed: {prompt:?}");
        assert!(
            hints.contains("search") || hints.contains("検索"),
            "the hints are still there: {hints:?}"
        );
        // The last line of the file must not be hidden behind the new row.
        assert!(before.iter().any(|r| r.contains("gamma")));
        assert!(rows.iter().any(|r| r.contains("gamma")), "the text kept its lines");
    }

    /// A text prompt must step aside for an open panel, not over it. Thirty-two
    /// places built one and assigned it straight into `self.popup`, which is
    /// the slot the docked panel is sitting in — so asking the AI for a command
    /// from the listing beside an edited file threw the file away.
    #[test]
    fn a_text_prompt_does_not_eat_an_open_panel() {
        let (_d, mut app) = viewer_on("alpha\nbravo\n");
        app.handle_key(code(KeyCode::F(12))).unwrap();
        app.handle_key(key('x')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "edited, unsaved");
        let dock = app.viewer_dock.expect("docked");
        app.focus(match dock {
            FocusedPane::Left => FocusedPane::Right,
            _ => FocusedPane::Left,
        });
        let _ = render(&mut app, 160, 30);

        // Any prompt will do; this one asks for the name to rename to.
        app.start_rename();
        assert!(matches!(app.popup, Popup::TextInput { .. }), "the prompt opened");
        assert!(app.viewer_return.is_some(), "and the file went aside, not away");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        match &app.popup {
            Popup::Viewer { dirty, .. } => assert!(*dirty, "the unsaved edit came back"),
            other => panic!("the file did not come back: {:?}", other),
        }
    }

    /// `:mirror` — the other pane makes the same *step*, and says so when it
 /// cannot (his call).
    /// **サーバを見ているペインの枠は、焦点があってもカーマイン。**
    ///
 /// ウィンドウ版で 壊れていた（焦点の3px枠がリモートの2px枠を覆って
    /// いて、リモートペインはたいてい焦点を持っているので実質いつもシアン
    /// だった）。端末版は焦点の分岐より後にリモートの分岐が来るので正しい。
    /// **正しいことを、正しいと書いておく。**
    /// **ウィンドウ版で打てるものは、端末版でも打てる**（依頼221の約束である）。
    ///
    /// ウィンドウ版の `:` はパネルが一つなので `:sort` も `:blame` も一覧から通る。端末版は
    /// ビューアの中の `:` にしか無く、43語が「ウィンドウ版では打てるのに端末では打てない」
    /// 状態だった。機能はどちらにもあるので、打つ場所のほうを揃える。
    #[test]
    fn the_listing_colon_reaches_the_viewers_verbs_too() {
        // ビューアの表と、ビューアが実際に答える語が食い違っていないこと。
        // 表は一覧の `:` を回す先を決めるので、誤りがあると「受けたのに何も
        // 起きない」になる。
        // **表そのものを除いてから探す。** viewer.rs の中で viewer.rs を
        // 探すと、表に誤った語を足してもその表自身に当たって緑のままになる
 // （変異テストで見た。`cellWidth` が自分を測って
        // いた件と同じ形）。
        let whole = concat!(include_str!("../viewer/mod.rs"), include_str!("../viewer/keys.rs"), include_str!("../viewer/tabs.rs"), include_str!("../viewer/textops.rs"), include_str!("../viewer/editing.rs"), include_str!("../viewer/saving.rs"), include_str!("../viewer/vimkeys.rs"), include_str!("../viewer/replacebar.rs"));
        let table_at = whole.find("pub(crate) const VIEWER_VERBS").expect("表がある");
        let table_end = whole[table_at..].find("\n];").expect("表の終わり") + table_at;
        let src = format!("{}{}", &whole[..table_at], &whole[table_end..]);
        for group in crate::viewer::VIEWER_VERBS {
            for verb in *group {
                assert!(
                    src.contains(&format!("\"{verb}\"")),
                    "VIEWER_VERBS の :{verb} を viewer.rs が答えていません",
                );
            }
        }

        let (_d, mut app) = viewer_on("c\nb\na\n");
        // 一覧の `:` から。ビューアは開いている。
        app.set_command_line("sort");
        app.mode = Mode::Command;
        app.run_command();
        assert_eq!(viewer_lines(&app), vec!["a", "b", "c"], "一覧の : からソートできた");

        // 開いていなければ、何が足りないかを言う（unknown command ではなく）。
        let (_d, mut app) = app_with(&["a.txt"]);
        run_cmd(&mut app, "sort");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("Enter"), "開き方を言う: {said:?}");
        assert!(!said.contains("unknown"), "unknown command とは言わない: {said:?}");

        // 機能はあったのに名前が無かったものである。ブランチビューは worker が
        // 走るので、ここで見るのは「仕事が始まったか」までである。中身は
        // `find_job` を回す別の検査の持ち場だ。
        run_cmd(&mut app, "branch");
        assert!(app.find_job.is_some(), ":branch がブランチビューを走らせる");
        let said = app.message.clone().unwrap_or_default();
        assert!(!said.contains("unknown"), "名前は通る: {said:?}");

        // 端末版に無いパネルは、無いと言う。
        run_cmd(&mut app, "settings");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("init.lua"), "どこで直すかを言う: {said:?}");
    }

/// Every popup there is, checked for the two things a popup has to get right
/// in a window: it takes the file icons with it, and a click off it closes it.
///
/// Written as a sweep rather than as a case per popup because both answers come
/// from shared machinery — the one exit at the foot of `draw`, and the
/// rectangle each popup records when it clears the cells it is about to cover —
/// and shared machinery is exactly the kind that is right for fifty popups and
/// wrong for the fifty-first. The last test here reads the enum out of
/// `lib.rs`, so a popup added later cannot quietly skip the sweep.
mod every_popup_behaves {
    use super::*;

    /// The name to report a failure under, and the popup itself.
    fn all(dir: &std::path::Path) -> Vec<(&'static str, Popup)> {
        let mut v = confirm_popups(dir);
        v.extend(dialog_popups(dir));
        v.extend(list_popups(dir));
        v.extend(other_popups(dir));
        v.extend(more_popups(dir));
        v
    }

    /// 試す対象のポップアップのうち、1番目のまとまりを作る。
    fn confirm_popups(dir: &std::path::Path) -> Vec<(&'static str, Popup)> {
        let file = dir.join("a.txt");
        let files = vec![file.clone()];
        vec![
            ("ConfirmDelete", Popup::ConfirmDelete { targets: files.clone() }),
            (
                "ConfirmFetchDiff",
                Popup::ConfirmFetchDiff { name: "one.txt".into(), mb: 5.6 },
            ),
            ("OpQueue", Popup::OpQueue { cursor: 0 }),
            ("ConfirmNoBom", Popup::ConfirmNoBom { targets: files.clone() }),
            (
                "ConfirmZipAdd",
                Popup::ConfirmZipAdd {
                    archive: dir.join("a.zip"),
                    sub: String::new(),
                    sources: files.clone(),
                },
            ),
            (
                "ConfirmZipDelete",
                Popup::ConfirmZipDelete {
                    archive: dir.join("a.zip"),
                    members: vec!["a.txt".into()],
                    shown: vec!["a.txt".into()],
                },
            ),
            (
                "ConfirmTransfer",
                crate::transfer_popup(PendingOp::Copy, files.clone(), dir.to_path_buf()),
            ),
            (
                "ConfirmDiffCopy",
                Popup::ConfirmDiffCopy {
                    src: file.clone(),
                    dst: dir.join("b.txt"),
                    is_dir: false,
                    back: Box::new(Popup::None),
                },
            ),
            (
                "ConfirmShortcutDelete",
                Popup::ConfirmShortcutDelete {
                    path: Vec::new(),
                    idx: 0,
                    name: "here".into(),
                    back: Box::new(Popup::None),
                },
            ),
            (
                "ConfirmDirSync",
                Popup::ConfirmDirSync {
                    to_right: true,
                    ops: Vec::new(),
                    extra: 0,
                    back: Box::new(Popup::None),
                },
            ),
            (
                "ConfirmRemoteDelete",
                Popup::ConfirmRemoteDelete {
                    side: FocusedPane::Left,
                    path: "/tmp/a".into(),
                    name: "a".into(),
                    is_dir: false,
                },
            ),
            (
                "ConfirmRemoteMove",
                Popup::ConfirmRemoteMove {
                    plan: crate::RemoteMovePlan {
                        files: vec!["a.txt".into()],
                        src_target: None,
                        dst_target: None,
                        dst_dir: "/tmp".into(),
                    },
                    from: "host:/a".into(),
                    to: "host:/b".into(),
                },
            ),
            (
                "TextInput",
                text_input(" Rename ", "new name:", "a.txt".into(), InputKind::Rename { original: file.clone() }),
            ),
            ("Notice", Popup::Notice { lines: vec!["something happened".into()] }),
        ]
    }

    /// 試す対象のポップアップのうち、2番目のまとまりを作る。
    fn dialog_popups(dir: &std::path::Path) -> Vec<(&'static str, Popup)> {
        let file = dir.join("a.txt");
        vec![
            (
                "Report",
                Popup::Report {
                    title: " Report ".into(),
                    lines: vec!["a line".into()],
                    scroll: 0,
                    back: Box::new(Popup::None),
                },
            ),
            (
                "Palette",
                Popup::Palette {
                    kind: crate::PaletteKind::Commands,
                    query: String::new(),
                    items: Vec::new(),
                    shown: Vec::new(),
                    cursor: 0,
                    scroll: 0,
                },
            ),
            (
                "DiskUsage",
                Popup::DiskUsage {
                    dir: dir.to_path_buf(),
                    entries: vec![cian_core::du::DuEntry {
                        name: "a.txt".into(),
                        path: file.clone(),
                        size: 1,
                        is_dir: false,
                    }],
                    total: 1,
                    cursor: 0,
                    scroll: 0,
                },
            ),
            ("Manual", Popup::Manual { lines: vec!["keys".into()], scroll: 0 }),
            (
                "ContextMenu",
                Popup::ContextMenu { items: vec![MenuItem::Quit], cursor: 0, at: (10, 6) },
            ),
            ("ColorPicker", Popup::ColorPicker { pane: FocusedPane::Left, cursor: 0 }),
            ("SortPicker", Popup::SortPicker { cursor: 0 }),
            ("Macros", Popup::Macros { cursor: 0, names: vec!["one".into()] }),
            (
                "GitLog",
                Popup::GitLog {
                    title: " git log ".into(),
                    dir: dir.to_path_buf(),
                    commits: vec![cian_core::git::Commit {
                        hash: "abc1234".into(),
                        date: "2026-08-19".into(),
                        author: "someone".into(),
                        subject: "a change".into(),
                    }],
                    cursor: 0,
                    scroll: 0,
                    vcs: crate::Vcs::Git,
                },
            ),
            ("EncodingPicker", Popup::EncodingPicker { cursor: 0, target: crate::EncTarget::Shell }),
            (
                "DirCompare",
                Popup::DirCompare {
                    left: "left".into(),
                    right: "right".into(),
                    left_root: dir.to_path_buf(),
                    right_root: dir.to_path_buf(),
                    entries: Vec::new(),
                    cursor: 0,
                    scroll: 0,
                    truncated: false,
                },
            ),
        ]
    }

    /// 試す対象のポップアップのうち、3番目のまとまりを作る。
    fn list_popups(dir: &std::path::Path) -> Vec<(&'static str, Popup)> {
        let file = dir.join("a.txt");
        let files = vec![file.clone()];
        vec![
            (
                "Diff",
                Popup::Diff {
                    left: "a.txt".into(),
                    right: "b.txt".into(),
                    left_path: file.clone(),
                    right_path: dir.join("b.txt"),
                    encoding: cian_core::viewer::TextEncoding::Utf8,
                    result: cian_core::diff::Diff {
                        rows: Vec::new(),
                        added: 0,
                        removed: 0,
                        changed: 0,
                        truncated: false,
                        binary: false,
                        identical: true,
                        too_large: false,
                    },
                    folded: Vec::new(),
                    fold: false,
                    scroll: 0,
                    find: None,
                    find_input: None,
                },
            ),
            (
                "Archive",
                Popup::Archive {
                    path: dir.join("a.zip"),
                    members: Vec::new(),
                    cursor: 0,
                    scroll: 0,
                },
            ),
            (
                "DestPicker",
                Popup::DestPicker { op: PendingOp::Copy, targets: files.clone(), cursor: 0 },
            ),
            (
                "FindResults",
                Popup::FindResults {
                    hits: vec![cian_core::search::Hit {
                        path: file.clone(),
                        rel: "a.txt".into(),
                        is_dir: false,
                        line: None,
                    }],
                    cursor: 0,
                    scroll: 0,
                },
            ),
            (
                "GrepReplace",
                Popup::GrepReplace(Box::new(crate::ReplacePlan {
                    changes: Vec::new(),
                    skipped: Vec::new(),
                    cursor: 0,
                    scroll: 0,
                    what: "a → b".into(),
                })),
            ),
            ("SshHosts", Popup::SshHosts { cursor: 0, filter: String::new() }),
            ("SshUsers", Popup::SshUsers { host: 0, cursor: 0 }),
            (
                "RemoteBrowser",
                Popup::RemoteBrowser {
                    label: "host".into(),
                    cwd: "/".into(),
                    entries: Vec::new(),
                    cursor: 0,
                    scroll: 0,
                    marked: Default::default(),
                    loading: false,
                    purpose: crate::BrowsePurpose::Download,
                },
            ),
            ("LocalDest", Popup::LocalDest { files: vec!["a.txt".into()], cursor: 0 }),
            (
                "ThemePicker",
                Popup::ThemePicker {
                    cursor: 0,
                    scope: crate::ThemeScope::App { revert: crate::theme::theme() },
                },
            ),
            ("Snippets", Popup::Snippets { cursor: 0, filter: String::new() }),
        ]
    }

    /// 試す対象のポップアップのうち、4番目のまとまりを作る。
    fn other_popups(dir: &std::path::Path) -> Vec<(&'static str, Popup)> {
        let file = dir.join("a.txt");
        let files = vec![file.clone()];
        vec![
            (
                "ConfirmSnippet",
                Popup::ConfirmSnippet { name: "s".into(), cmd: "ls".into(), enter: false },
            ),
            ("Search", Popup::Search { buffer: "a".into() }),
            ("History", Popup::History { entries: vec![dir.to_path_buf()], cursor: 0 }),
            (
                "Shortcuts",
                Popup::Shortcuts {
                    entries: vec![crate::Shortcut {
                        name: "here".into(),
                        target: Some(dir.display().to_string()),
                        children: None,
                    }],
                    cursor: 0,
                    path: Vec::new(),
                },
            ),
            ("ConfirmQuit", Popup::ConfirmQuit),
            (
                "ConfirmClose",
                Popup::ConfirmClose { target: crate::CloseTarget::FileTab(FocusedPane::Left) },
            ),
            ("ConfirmNewTab", Popup::ConfirmNewTab { side: FocusedPane::Left }),
            ("AiShellConfirm", Popup::AiShellConfirm { command: "ls -la".into(), description: "list them".into() }),
            (
                "AiChat",
                Popup::AiChat {
                    input: String::new(),
                    log: vec![ChatMsg::you("hello")],
                    scroll: 0,
                    pending: true,
                    sel: None,
                    mode: ChatMode::Ai,
                    skin: ChatSkin::of(ChatMode::Ai),
                },
            ),
            ("AiHistory", Popup::AiHistory { cursor: 0 }),
            ("Toggles", Popup::Toggles { cursor: 0 }),
            (
                "ConfirmRetry",
                Popup::ConfirmRetry {
                    op: PendingOp::Copy,
                    targets: files.clone(),
                    dest: dir.to_path_buf(),
                    conflict: Conflict::Skip,
                    how: crate::RetryHow::Backup,
                    why: "Access is denied (os error 5)".into(),
                },
            ),
            (
                "CommitMessage",
                Popup::CommitMessage {
                    buffer: "a change".into(),
                    stat: "1 file".into(),
                    dir: dir.to_path_buf(),
                    editing: false,
                    drafted: true,
                },
            ),
            (
                "RenameReview",
                Popup::RenameReview {
                    items: vec![crate::RenameItem {
                        path: file.clone(),
                        old: "a.txt".into(),
                        new: "b.txt".into(),
                        selected: true,
                    }],
                    cursor: 0,
                    scroll: 0,
                },
            ),
            (
                "ConfirmDiscard",
                Popup::ConfirmDiscard { targets: files.clone(), dir: dir.to_path_buf() },
            ),
        ]
    }

    /// 試す対象のポップアップのうち、5番目のまとまりを作る。
    fn more_popups(dir: &std::path::Path) -> Vec<(&'static str, Popup)> {
        let file = dir.join("a.txt");
        vec![
            (
                "DupeReview",
                Popup::DupeReview {
                    items: vec![crate::DupeItem {
                        path: file.clone(),
                        group: 0,
                        keeper: true,
                        selected: false,
                    }],
                    cursor: 0,
                    scroll: 0,
                },
            ),
        ]
    }

    /// The two the sweep cannot build here, and why.
    ///
    /// Both are opened by a key in tests of their own — see
    /// `f3_on_an_image_opens_the_half_block_preview` and the viewer's tests —
    /// and both are checked below through that door instead.
    const OPENED_WITH_A_KEY: &[&str] = &["ImageView", "Viewer"];

    fn a_pane_of_files() -> (tempfile::TempDir, App) {
        let (d, mut app) = app_with(&["a.txt", "b.txt", "c.txt"]);
        // A server to be in the middle of picking a login for. Without one the
        // SSH popups have nothing to draw and draw nothing — which is a state
        // the keys already recover from (any key closes it), and not the state
        // this sweep is asking about.
        app.config.ssh_hosts = vec![cian_lua::SshHost {
            name: "box".into(),
            host: "box.example".into(),
            users: vec![cian_lua::SshUser::plain("taro")],
            port: None,
            notes: None,
        }];
        (d, app)
    }

    #[test]
    fn every_one_of_them_says_where_it_is() {
        // The theme picker restores the theme it was opened on when it is
        // dismissed, and the theme is global: dismissing one here while the
        // contrast tests are painting under another is how a frame ends up
        // half in one theme and half in the other. Same lock they take.
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let was = crate::theme::theme();
        let (_d, mut app) = a_pane_of_files();
        let dir = app.active_pane().unwrap().cwd.clone();
        for (name, popup) in all(&dir) {
            app.popup = popup;
            let _ = render(&mut app, 140, 40);
            assert!(
                crate::render::popup_ink().is_some(),
                "{name} drew without saying what it covers, so a click cannot be outside it",
            );
        }
        crate::theme::set_theme(was);
    }

    #[test]
    fn a_click_off_any_of_them_closes_it() {
        // The theme picker restores the theme it was opened on when it is
        // dismissed, and the theme is global: dismissing one here while the
        // contrast tests are painting under another is how a frame ends up
        // half in one theme and half in the other. Same lock they take.
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let was = crate::theme::theme();
        for icons in [false, true] {
            let (_d, mut app) = a_pane_of_files();
            let dir = app.active_pane().unwrap().cwd.clone();
            for (name, popup) in all(&dir) {
                app.popup = popup;
                let _ = render(&mut app, 140, 40);
                let before = std::mem::discriminant(&app.popup);
                app.handle_mouse(MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Left),
                    column: 139,
                    row: 39,
                    modifiers: KeyModifiers::NONE,
                });
                assert_ne!(
                    std::mem::discriminant(&app.popup),
                    before,
                    "icon_view={icons}: {name} is still open after a click off it",
                );
            }
        }
        crate::theme::set_theme(was);
    }

    #[test]
    fn the_picture_popup_too() {
        let (d, mut app) = a_pane_of_files();
        let mut img = image::RgbImage::new(40, 20);
        for px in img.pixels_mut() {
            *px = image::Rgb([200, 40, 40]);
        }
        img.save(d.path().join("pic.png")).unwrap();
        app.reload_both();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "pic.png").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert!(matches!(app.popup, Popup::ImageView { .. }));
        let _ = render(&mut app, 140, 40);
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 139,
            row: 39,
            modifiers: KeyModifiers::NONE,
        });
        assert!(matches!(app.popup, Popup::None), "a click off it closes it");
    }

    /// The editor panel is the one popup that does *not* close on an outside
    /// click, on purpose: it is a place to be rather than a question to answer.
    #[test]
    fn the_editor_panel_keeps_its_file() {
        let (_d, mut app) = a_pane_of_files();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "{:?}", app.popup);
        let _ = render(&mut app, 140, 40);
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 139,
            row: 39,
            modifiers: KeyModifiers::NONE,
        });
        assert!(matches!(app.popup, Popup::Viewer { .. }), "and it stays open");
    }

    /// A popup added later has to be added to the sweep as well. Read out of
    /// the enum itself, so forgetting is a failing test rather than a gap.
    #[test]
    fn the_sweep_covers_every_variant_there_is() {
        let src = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs"),
        )
        .unwrap();
        // Windows checks the source out with CRLF, and a test that reads its
        // own source has to read it the way it is on disk rather than the way
        // it was written. This is what the Windows job is for.
        let src = src.replace("\r\n", "\n");
        let body = src
            .split_once("\nenum Popup {")
            .expect("the enum is where it was")
            .1
            .split_once("\n}\n")
            .unwrap()
            .0;
        let mut depth = 0i32;
        let mut variants = Vec::new();
        for line in body.lines() {
            let s = line.trim();
            if depth == 0 && !s.starts_with("//") && !s.starts_with('#') {
                if let Some(name) = s.split(['{', '(', ',']).next() {
                    let name = name.trim();
                    if !name.is_empty()
                        && name.chars().next().unwrap().is_ascii_uppercase()
                        && name.chars().all(|c| c.is_ascii_alphanumeric())
                    {
                        variants.push(name.to_string());
                    }
                }
            }
            depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
        }
        let d = tempfile::tempdir().unwrap();
        let covered: Vec<&str> = all(d.path()).iter().map(|(n, _)| *n).collect();
        let missing: Vec<&String> = variants
            .iter()
            .filter(|v| *v != "None")
            .filter(|v| !covered.contains(&v.as_str()) && !OPENED_WITH_A_KEY.contains(&v.as_str()))
            .collect();
        assert!(missing.is_empty(), "popups the sweep never sees: {missing:?}");
        assert!(variants.len() > 50, "the enum was parsed, not merely searched: {}", variants.len());
    }
}

/// Shift+H / Shift+L / Shift+J in the editor panel, and where they stop.
mod the_panel_moves_the_focus_like_a_listing_does {
    use super::*;

    fn docked(app: &mut App) {
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(app.viewer_dock.is_some(), "the file opened in its pane");
        assert!(matches!(app.popup, Popup::Viewer { editing: false, .. }), "and in read mode");
    }

    fn shift(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::SHIFT)
    }

    #[test]
    fn reading_a_file_docked_in_a_pane_they_move_the_focus() {
        let (_d, mut app) = app_with(&["a.txt"]);
        docked(&mut app);
        app.handle_key(shift('L')).unwrap();
        assert_eq!(app.focused, FocusedPane::Right, "Shift+L crosses to the other listing");
        app.handle_key(shift('H')).unwrap();
        assert_eq!(app.focused, FocusedPane::Left);
        app.handle_key(shift('J')).unwrap();
        assert_eq!(app.focused, FocusedPane::Shell, "and Shift+J goes down to the shell");
    }

    /// …and the file is still open behind the focus, not closed by moving away.
    #[test]
    fn and_the_file_stays_open() {
        let (_d, mut app) = app_with(&["a.txt"]);
        docked(&mut app);
        app.handle_key(shift('L')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "still open: {:?}", app.popup);
    }

    /// In a split panel the same keys cross between the two halves — that is
    /// the one place they cannot also move the focus.
    #[test]
    fn but_in_a_split_they_belong_to_the_split() {
        let (_d, mut app) = app_with(&["a.txt"]);
        docked(&mut app);
        app.split_viewer(true);
        assert!(app.viewer_split.is_some());
        app.handle_key(shift('L')).unwrap();
        assert_eq!(app.focused, FocusedPane::Left, "the focus stayed in the panel");
    }

    /// While typing, `H` and `L` are letters.
    #[test]
    fn and_while_editing_they_are_letters() {
        let (_d, mut app) = app_with(&["a.txt"]);
        docked(&mut app);
        app.handle_key(key('i')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "typing now");
        app.handle_key(shift('L')).unwrap();
        assert_eq!(app.focused, FocusedPane::Left, "the focus did not move");
    }
}

/// The keys as the *window* sends them: a capital letter, and no Shift bit.
///
/// cian reads a letter's case as its shift — terminals do not report the
/// modifier for letters reliably, and the window build strips it deliberately
/// for that reason. One guard in the editor panel asked for the bit instead,
/// so Shift+H did nothing at all in the window while working in a terminal.
mod the_panel_answers_a_capital_letter {
    use super::*;

    /// `Char('H')` with no modifiers — exactly what the window build produces.
    fn windowed(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }

    fn docked(app: &mut App) {
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(app.viewer_dock.is_some());
    }

    #[test]
    fn shift_l_crosses_to_the_other_listing() {
        let (_d, mut app) = app_with(&["a.txt"]);
        docked(&mut app);
        app.handle_key(windowed('L')).unwrap();
        assert_eq!(app.focused, FocusedPane::Right);
    }

    #[test]
    fn shift_h_comes_back() {
        let (_d, mut app) = app_with(&["a.txt"]);
        docked(&mut app);
        app.handle_key(windowed('L')).unwrap();
        app.handle_key(windowed('H')).unwrap();
        assert_eq!(app.focused, FocusedPane::Left);
    }

    #[test]
    fn shift_j_goes_down_to_the_shell() {
        let (_d, mut app) = app_with(&["a.txt"]);
        docked(&mut app);
        app.handle_key(windowed('J')).unwrap();
        assert_eq!(app.focused, FocusedPane::Shell);
    }

    /// …and a letter that means something else after `g` still does. `gJ` is
    /// vi's join; the focus keys must see the `g` first.
    #[test]
    fn but_a_pending_operator_keeps_its_letter() {
        let (d, mut app) = app_with(&["a.txt"]);
        std::fs::write(d.path().join("a.txt"), b"one\ntwo\n").unwrap();
        app.reload_both();
        docked(&mut app);
        app.handle_key(key('g')).unwrap();
        app.handle_key(windowed('J')).unwrap();
        assert_eq!(app.focused, FocusedPane::Left, "the focus did not move");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "still in the file");
    }

    /// The terminal's spelling of the same keystroke still works.
    #[test]
    fn and_the_terminals_spelling_too() {
        let (_d, mut app) = app_with(&["a.txt"]);
        docked(&mut app);
        app.handle_key(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(app.focused, FocusedPane::Right);
    }
}
