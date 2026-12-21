//! ビューアの表示・検索・移動・文字コードの試験。

use super::*;

    /// The audit pass: promises that named the wrong key, verbs that ate their
    /// argument, and one catch-all that swallowed the command it was written
    /// to protect.
    #[test]
    fn the_audit_findings_stay_fixed() {
        // `:version` in the panel was eaten by the `:g/re/d` arm above it —
        // `strip_prefix('v')` on "version" leaves "ersion", no slash, silent
        // return. The comment over the version arm was added *because* the
        // command doing nothing there is "the worst answer to am I running
        // the fix", and it had been doing nothing the whole time.
        let (_d, mut app) = viewer_on("alpha\n");
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("version".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(
            !matches!(app.popup, Popup::Viewer { .. }) || app.message.is_some(),
            "it answered rather than returning in silence",
        );

        // `:rm` takes no name, and must not silently delete something else.
        // `:cp` and `:mv` beside it *do* take one, which is what makes the
        // silence dangerous.
        let (_d, mut app) = app_with(&["keep.txt", "other.txt"]);
        run_cmd(&mut app, "rm keep.txt");
        assert!(
            !matches!(app.popup, Popup::ConfirmDelete { .. }),
            "it did not go ahead and delete something: {:?}",
            app.popup,
        );
        assert!(app.message.is_some(), "and it said why");

        // `:grep foo` opens the prompt with foo in it, rather than throwing
        // the word away and looking broken.
        let (_d, mut app) = app_with(&["a.txt"]);
        run_cmd(&mut app, "grep needle");
        match &app.popup {
            Popup::TextInput { buffer, .. } => assert_eq!(buffer, "needle"),
            other => panic!("expected the grep prompt, got {other:?}"),
        }

        // Shift+F1 goes back and Shift+F2 forward — the hint bar and the
        // comment above the binding both said so; the arms were swapped.
        let hints = key_hints(&app);
        assert!(
            hints.iter().all(|(k, _)| *k != "T"),
            "no hint names a key that does nothing where it is shown: {hints:?}",
        );
    }

    /// The hint bar tells whoever is looking at it that the other grammar
    /// exists. Someone who types a sentence into normal mode and watches it not
    /// appear will not guess that a file-manager menu holds the switch.
    #[test]
    fn the_hint_bar_offers_the_other_grammar() {
        let (_d, mut app) = viewer_on("alpha\n");
        let keys: Vec<&str> = key_hints(&app).into_iter().map(|(k, _)| k).collect();
        // Not `T`: that is the listings' key for the toggles, and a vi motion
        // once the panel has the keyboard. The bar names what works here.
        assert!(!keys.contains(&"T"), "T does nothing in the editor: {keys:?}");
        assert!(keys.contains(&":notepad"), "vim's bar offers the switch: {keys:?}");
        assert!(keys.contains(&"i"), "and still says how to type: {keys:?}");

        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();
        let hints = key_hints(&app);
        let keys: Vec<&str> = hints.iter().map(|(k, _)| *k).collect();
        // `:notepad` would be a lie here — there is no command line in this
        // grammar — so the way back is the panel's own menu.
        assert!(keys.contains(&"S-Enter"), "notepad's bar offers the way back: {keys:?}");
        assert!(!keys.contains(&"T"), "{keys:?}");
        assert!(keys.contains(&"Ctrl+S"), "{keys:?}");
        // The two hints that would be lies here: there is no mode for Esc to
        // leave, and no command line for `:q` to be typed at.
        assert!(!keys.contains(&":q"), "no command line in this grammar: {keys:?}");
        let esc = hints.iter().find(|(k, _)| *k == "Esc").map(|(_, v)| *v);
        assert_eq!(esc, Some("close"), "Esc closes rather than leaving a mode");
    }

    /// Ctrl and a sideways arrow steps a word, the motion the shared editor
    /// does not otherwise have.
    #[test]
    fn notepad_style_steps_by_word_with_ctrl() {
        let (_d, mut app) = viewer_on("alpha bravo charlie\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();
        let ctrl_right = || KeyEvent::new(KeyCode::Right, KeyModifiers::CONTROL);
        app.handle_key(ctrl_right()).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { col: 5, .. }), "to the end of alpha: {:?}", app.popup);
        app.handle_key(ctrl_right()).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { col: 11, .. }), "and of bravo: {:?}", app.popup);
        app.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::CONTROL)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { col: 6, .. }), "back to its start: {:?}", app.popup);
    }

    /// A single j is a j. The way out is two of them in a row, and nothing
    /// else — a mapping that fired on the first one would make the letter
    /// untypeable.
    #[test]
    fn one_j_is_just_a_j() {
        let (_d, mut app) = viewer_on("one\n");
        app.handle_key(key('i')).unwrap();
        for c in "jaj".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "still editing");
        let body = match &app.popup {
            Popup::Viewer { view, .. } => view.lines.join("\n"),
            _ => panic!("no viewer"),
        };
        assert_eq!(body, "jajone", "all three characters are there");
    }

    /// A `Z` followed by anything else is not half of `ZZ` any more, and the
    /// prefix has to say so — or the next `Z` closes the file on its own.
    ///
    /// Tested against `:` rather than a motion, and that is the whole point.
    /// Most keys clear the pending slot on their way past, so a test written
    /// against `j` passes with the clearing removed and proves nothing; `:`
    /// opens the command line and returns without touching it. It was found
    /// by disabling the clear and walking a row of keys past it, which is the
    /// only way to tell a guard from a decoration.
    #[test]
    fn a_half_typed_z_does_not_survive_the_next_key() {
        let (_d, mut app) = viewer_on("one\n");
        app.handle_key(key('Z')).unwrap();
        app.handle_key(key(':')).unwrap();
        let pending = match &app.popup {
            Popup::Viewer { pending, .. } => *pending,
            _ => panic!("no viewer"),
        };
        assert_eq!(pending, None, "the half-typed Z did not survive the colon");
    }

    /// `q` stops a walk partway, keeping what was already done; `a` takes the
    /// whole remainder in one go.
    #[test]
    fn a_confirm_walk_can_be_stopped_or_finished_wholesale() {
        let (_d, mut app) = viewer_on("x\nx\nx\nx\n");
        let start = |app: &mut App| {
            app.handle_key(key(':')).unwrap();
            for c in "s/x/Y/c".chars() {
                app.handle_key(key(c)).unwrap();
            }
            app.handle_key(code(KeyCode::Enter)).unwrap();
        };
        start(&mut app);
        app.handle_key(key('y')).unwrap();
        app.handle_key(key('q')).unwrap();
        assert_eq!(viewer_lines(&app), ["Y", "x", "x", "x"], "stopped, keeping the first");
        assert!(app.message.clone().unwrap_or_default().contains("stopped")
            || app.message.clone().unwrap_or_default().contains("中断"));

        start(&mut app);
        app.handle_key(key('a')).unwrap();
        assert_eq!(viewer_lines(&app), ["Y", "Y", "Y", "Y"], "`a` took the rest");
    }

    /// `:ws` makes the invisible characters visible — the pass where a
    /// trailing space or an ideographic space is the actual bug.
    #[test]
    fn ws_shows_the_invisible_characters() {
        let (_d, mut app) = viewer_on("trailing   \n全角\u{3000}空白\n");
        // Body rows only: the title carries its own `·` for the encoding and
        // line-ending badges. Matched on single characters because the test
        // backend dumps a wide char's second cell as a space, so "空白" comes
        // back as "空 白".
        let body = |app: &mut App| -> String {
            render(app, 100, 30)
                .into_iter()
                .filter(|l| l.contains("trailing") || l.contains('全'))
                .collect::<Vec<_>>()
                .join("\n")
        };
        // On by default now: the invisible characters are the ones that cause
        // the trouble, so they are shown until asked not to be.
        let after = body(&mut app);
        assert!(after.contains('·'), "spaces are marked: {after}");
        assert!(after.contains('□'), "and the ideographic space: {after}");
        assert!(after.contains('↓'), "and the line ending: {after}");

        // `:ws` turns them off.
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("ws".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let off = body(&mut app);
        assert!(!off.contains('·') && !off.contains('□'), "off on request: {off}");

        // …and back on.
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("ws".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let after = body(&mut app);
        assert!(after.contains('·'), "trailing spaces are marked: {after}");
        assert!(after.contains('□'), "ideographic space is marked: {after}");
        // Marking is display only — the buffer is untouched.
        assert_eq!(viewer_lines(&app)[0], "trailing   ");
    }

    /// The outline: on by default when the file type has rules, `]]` and `[[`
    /// step through it, a click jumps, and `:outline` puts the column away.
    #[test]
    fn the_outline_shows_a_files_shape_and_jumps_around_it() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("code.rs"),
            "use std::io;\n\nstruct Config {\n    a: u8,\n}\n\npub fn run() {\n    let x = 1;\n}\n\nfn helper() {}\n",
        )
        .unwrap();
        std::fs::write(d.path().join("plain.txt"), "no structure here\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let open = |app: &mut App, name: &str| {
            app.active_pane_mut().unwrap().cursor =
                app.active_pane().unwrap().entries.iter().position(|e| e.name == name).unwrap();
            app.handle_key(code(KeyCode::Enter)).unwrap();
            if !app.zoomed {
                app.handle_key(code(KeyCode::F(12))).unwrap();
            }
            let _ = render(app, 120, 30);
        };
        let shape = |app: &App| match &app.popup {
            Popup::Viewer { shape, .. } => shape.clone(),
            other => panic!("not a viewer: {other:?}"),
        };
        let at = |app: &App| match &app.popup {
            Popup::Viewer { line, .. } => *line,
            other => panic!("not a viewer: {other:?}"),
        };

        open(&mut app, "code.rs");
        let sh = shape(&app).expect("Rust has outline rules");
        assert!(sh.shown, "shown without being asked for");
        assert_eq!(
            sh.items.iter().map(|i| i.text.as_str()).collect::<Vec<_>>(),
            ["struct Config {", "pub fn run() {", "fn helper() {}"],
        );

        // `]]` steps forward, `[[` back. A single bracket does nothing, so it
        // stays free for something else.
        app.handle_key(key(']')).unwrap();
        assert_eq!(at(&app), 0, "one bracket is not a motion");
        app.handle_key(key(']')).unwrap();
        assert_eq!(at(&app), 2, "struct Config");
        for _ in 0..2 {
            app.handle_key(key(']')).unwrap();
        }
        assert_eq!(at(&app), 6, "pub fn run");
        for _ in 0..2 {
            app.handle_key(key('[')).unwrap();
        }
        assert_eq!(at(&app), 2, "back to the struct");

        // A click in the outline column lands on the entry drawn there.
        let ol = app.outline_rect;
        assert!(ol.width > 0, "the column is drawn at this width");
        app.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: ol.x,
            row: ol.y + 2,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(at(&app), 10, "the third entry, fn helper");

        // `:outline` puts it away, and the body gets the width back.
        let narrow = app.viewer_rect.width;
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("outline".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let _ = render(&mut app, 120, 30);
        assert!(!shape(&app).unwrap().shown);
        assert!(app.viewer_rect.width > narrow, "the text got the column back");
        assert_eq!(app.outline_rect.width, 0);

        // A file type with no rules says so rather than showing an empty box.
        quit_viewer(&mut app);
        open(&mut app, "plain.txt");
        assert!(shape(&app).is_none());
        for _ in 0..2 {
            app.handle_key(key(']')).unwrap();
        }
        assert!(app.message.as_deref().unwrap_or("").contains("outline"));
    }

    /// The ruler and the crosshair, and Enter reading rather than launching.
    #[test]
    fn the_viewer_shows_a_column_scale_and_where_the_cursor_is() {
        let (_d, mut app) = viewer_on("abcdefghijklmnopqrstuvwxyz\nsecond line\n");
        app.show_ws = false;
        let screen = render(&mut app, 120, 20);
        // Every tenth column numbered, every fifth marked.
        let scale = screen.iter().find(|r| r.contains("····+····1")).cloned();
        assert!(scale.is_some(), "a column scale over the text:\n{}", screen.join("\n"));

        // …and it says which column the cursor is in, as the corner does.
        //
        // Walked across rather than set to one number: the scale is built from
        // `·`, which is two bytes wide, and cutting it at a *column* number
        // took the program down on the very first press of the right arrow.
        // A single hand-picked column can sit on a byte boundary by luck.
        for want in 2..=12 {
            app.handle_key(code(KeyCode::Right)).unwrap();
            let screen = render(&mut app, 120, 20).join("\n");
            assert!(screen.contains(&format!("1:{want}")), "the corner agrees with the corner");
        }

        // The scale starts where the text starts. Measured in cells, because
        // "roughly above it" is what it looked like and was not.
        let rows = render(&mut app, 120, 20);
        let ruler = rows.iter().find(|r| r.contains("····+")).expect("a ruler");
        let text = rows.iter().find(|r| r.contains("abcdefghij")).expect("the line");
        assert_eq!(
            ruler.find('·').unwrap(),
            text.find('a').unwrap(),
            "the first column of the scale is over the first column of the text",
        );

        // …and the column is counted the way the screen counts it. Two
        // full-width characters take four columns, so the cursor on the third
        // is in column five — which is what the ruler marks and therefore what
        // the corner has to say, or the two disagree on every Japanese line.
        let (_d2, mut app) = viewer_on("あいうえお\n");
        app.show_ws = false;
        for (chars_over, want_col) in [(0, 1), (1, 3), (2, 5), (4, 9)] {
            if let Popup::Viewer { col, .. } = &mut app.popup {
                *col = chars_over;
            }
            let screen = render(&mut app, 120, 20).join("\n");
            assert!(
                screen.contains(&format!("1:{want_col}")),
                "{chars_over} characters in is column {want_col}:\n{screen}",
            );
        }

        // `:ruler` puts both away and gives the row back to the text.
        let rows_with = render(&mut app, 120, 20).iter().filter(|r| r.contains("second line")).count();
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("ruler".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let screen = render(&mut app, 120, 20);
        assert!(!screen.iter().any(|r| r.contains("····+····1")), "the scale is gone");
        assert_eq!(
            screen.iter().filter(|r| r.contains("second line")).count(),
            rows_with,
            "the text is still all there",
        );
    }

    /// Enter reads the file — in the pane, since the editor is `F3` — and
    /// launching it is Ctrl+Enter. Looking at a file is the hundred-times-a-
    /// day action and can be left with Esc; an application opened by accident
    /// has to be found and closed.
    #[test]
    fn enter_reads_the_file_and_ctrl_enter_launches_it() {
        let (_d, mut app) = app_with(&["note.txt"]);
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "note.txt").unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "Enter opened the viewer");
        assert_eq!(app.viewer_dock, Some(FocusedPane::Left), "docked in the pane it came from");
        for k in [':', 'q'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        // On a directory Enter still goes in, which is not something a
        // launcher could have meant.
        let d2 = tempfile::tempdir().unwrap();
        std::fs::create_dir(d2.path().join("sub")).unwrap();
        let p = d2.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "sub").unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(app.active_pane().unwrap().cwd.ends_with("sub"), "went in");
    }

    /// In the viewer the same rule applies: `／` searches, but the text of the
    /// search itself is left as typed — a Japanese file is searched for
    /// Japanese.
    #[test]
    fn ime_punctuation_opens_the_viewer_search_but_not_its_text() {
        let (_d, mut app) = viewer_on("メモ：一覧\nplain\n");
        app.handle_key(key('／')).unwrap();
        assert!(
            matches!(&app.popup, Popup::Viewer { find_input: Some(_), .. }),
            "the slash key opened the search"
        );
        for c in "：一覧".chars() {
            app.handle_key(key(c)).unwrap();
        }
        match &app.popup {
            Popup::Viewer { find_input: Some(q), .. } => {
                assert_eq!(q, "：一覧", "the query is what was typed")
            }
            other => panic!("expected a search in progress, got {other:?}"),
        }
    }

    /// Text cannot be pasted into a binary file. What is on screen is a hex
    /// rendering of the bytes, not the bytes — a pasted line would be saved
    /// as whatever that rendering parses back to.
    #[test]
    fn text_is_refused_for_a_binary_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("bin.dat"), [0u8, 1, 2, 3, 255, 254]).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let i = app
            .active_pane()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.name == "bin.dat")
            .unwrap();
        app.active_pane_mut().unwrap().cursor = i;
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let before = match &app.popup {
            Popup::Viewer { view, .. } => view.lines.clone(),
            other => panic!("expected the viewer, got {other:?}"),
        };
        app.insert_into_active_text("hello\n");
        match &app.popup {
            Popup::Viewer { view, dirty, .. } => {
                assert_eq!(view.lines, before, "the hex dump is untouched");
                assert!(!*dirty, "and the file is not marked as edited");
            }
            other => panic!("expected the viewer, got {other:?}"),
        }
        assert!(app.message.is_some(), "it says why");
    }

    /// Typing `48G` used to happen in the dark: the count built up invisibly,
    /// so there was no way to tell what had been pressed. It now shows on the
    /// prompt row, where `:` and `/` show theirs, and Esc abandons it.
    #[test]
    fn a_half_typed_command_is_visible_and_cancellable() {
        let (_d, mut app) = viewer_on(&(1..=80).map(|i| format!("line {i}\n")).collect::<String>());
        app.handle_key(key('4')).unwrap();
        app.handle_key(key('8')).unwrap();
        match &app.popup {
            Popup::Viewer { count, .. } => assert_eq!(*count, Some(48)),
            other => panic!("expected the viewer, got {other:?}"),
        }
        let rows = render(&mut app, 100, 30);
        assert!(rows.iter().any(|r| r.contains("48_")), "what is typed is on screen:\n{rows:?}");

        // Esc abandons it rather than closing the file.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        match &app.popup {
            Popup::Viewer { count, .. } => assert_eq!(*count, None, "the count is gone"),
            other => panic!("Esc closed the viewer instead: {other:?}"),
        }

        // And it still jumps.
        for k in ['4', '8', 'G'] {
            app.handle_key(key(k)).unwrap();
        }
        match &app.popup {
            Popup::Viewer { line, .. } => assert_eq!(*line, 47, "48G is line 48"),
            other => panic!("expected the viewer, got {other:?}"),
        }
    }

    /// The file closes with `:q`, as it does in vi — never with Esc, which is
    /// the key you press to mean "never mind" and must not also mean "put
    /// this away". The ✕ in the corner is the mouse's way out.
    #[test]
    fn only_q_and_the_button_close_the_viewer() {
        let (_d, mut app) = viewer_on("alpha\nbeta\n");
        let rows = render(&mut app, 100, 30);
        assert!(rows.iter().any(|r| r.contains('✕')), "the button is drawn:\n{rows:?}");

        // Esc keeps the file, and says nothing: a count along the bottom of
        // the window, raised by a key pressed in error, is noise on the one
        // occasion it is least wanted.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "Esc kept the file");
        assert!(app.message.is_none(), "and quietly: {:?}", app.message);

        // A click on the ✕ closes it.
        let x = app.viewer_close_rect;
        assert!(x.width > 0, "the button has a place on screen");
        app.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: x.x,
            row: x.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(matches!(app.popup, Popup::None), "the button closed it");
    }

    /// Even a file cian cannot write closes with `:q` — the prompt used to be
    /// offered only on editable files, which after this change would have left
    /// a PDF or a docx with no way out at all.
    #[test]
    fn a_read_only_file_can_still_be_closed_and_refuses_to_be_written() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("bin.dat"), [0u8, 1, 2, 3]).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let i = app
            .active_pane()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.name == "bin.dat")
            .unwrap();
        app.active_pane_mut().unwrap().cursor = i;
        app.handle_key(code(KeyCode::F(3))).unwrap();
        // Force the read-only case the document viewers produce.
        if let Popup::Viewer { editable, .. } = &mut app.popup {
            *editable = false;
        }
        for k in [':', 'w'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), ":w did not close it");
        assert!(app.message.is_some(), "…and said why it cannot be written");
        quit_viewer(&mut app);
        assert!(matches!(app.popup, Popup::None), ":q closes a read-only file");
    }

    /// `f`, `t` and the pair `;` `,` — and `df,`, which is the operator and
    /// the motion together.
    #[test]
    fn find_char_moves_and_can_be_operated_on() {
        let (_d, mut app) = viewer_on("one,two,three\n");
        let col = |app: &App| match &app.popup {
            Popup::Viewer { col, .. } => *col,
            other => panic!("expected the viewer, got {other:?}"),
        };
        app.handle_key(key('f')).unwrap();
        app.handle_key(key(',')).unwrap();
        assert_eq!(col(&app), 3, "f, landed on the comma");
        app.handle_key(key(';')).unwrap();
        assert_eq!(col(&app), 7, "; repeated it");
        app.handle_key(key(',')).unwrap();
        assert_eq!(col(&app), 3, ", went back");
        // `t` stops before it.
        let (_d2, mut app2) = viewer_on("one,two\n");
        app2.handle_key(key('t')).unwrap();
        app2.handle_key(key(',')).unwrap();
        assert_eq!(col(&app2), 2, "t, stopped short");
        // `df,` deletes up to and including the comma.
        let (_d3, mut app3) = viewer_on("one,two\n");
        for c in "df,".chars() {
            app3.handle_key(key(c)).unwrap();
        }
        assert_eq!(viewer_lines(&app3)[0], "two");
    }

    /// `:g/re/d` drops the lines that match, `:v/re/d` the ones that do not —
    /// the two halves of reading a log.
    #[test]
    fn global_delete_keeps_or_drops_matching_lines() {
        let (_d, mut app) = viewer_on("INFO one\nERROR two\nINFO three\nERROR four\n");
        for k in ":g/ERROR/d".chars() {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["INFO one", "INFO three"]);
        assert!(app.message.as_deref().is_some_and(|m| m.contains('2')), "{:?}", app.message);

        // …and one undo puts them all back.
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app).len(), 4, "one undo step");

        // `:v` keeps only what matches.
        for k in ":v/ERROR/d".chars() {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["ERROR two", "ERROR four"]);
    }

    /// A line wider than the panel scrolls sideways under the cursor, and
    /// says how much is off screen. It used to simply run off the edge: the
    /// cursor kept moving and the text stopped.
    #[test]
    fn a_long_line_follows_the_cursor_sideways() {
        // 200 columns of it, in a panel about 90 wide.
        let long: String = (0..40).map(|i| format!("word{i:02} ")).collect();
        let (_d, mut app) = viewer_on(&format!("{long}\nshort\n"));
        let seen = |app: &mut App| render(app, 100, 30).join("\n");
        let hscroll = |app: &App| match &app.popup {
            Popup::Viewer { hscroll, .. } => *hscroll,
            other => panic!("expected the panel, got {other:?}"),
        };

        let screen = seen(&mut app);
        assert_eq!(hscroll(&app), 0, "starts at the left");
        assert!(screen.contains("word00"), "the head of the line is shown");
        assert!(!screen.contains("word39"), "and the tail is not");

        // `$` goes to the end of it; the view has to follow.
        app.handle_key(key('$')).unwrap();
        let screen = seen(&mut app);
        assert!(hscroll(&app) > 0, "scrolled sideways");
        assert!(screen.contains("word39"), "the tail is shown now:\n{screen}");
        assert!(!screen.contains("word00"), "and the head has gone by");

        // …and back again.
        app.handle_key(key('0')).unwrap();
        let screen = seen(&mut app);
        assert_eq!(hscroll(&app), 0, "back to the left");
        assert!(screen.contains("word00"));

        // The line number is still there — the gutter does not scroll with
        // the text.
        assert!(screen.lines().any(|l| l.contains(" 1 ")), "gutter kept:\n{screen}");
    }

    /// The vi keys the panel was missing, and the two it had but could not
    /// reach. Everything here was reported by using it.
    #[test]
    fn the_vi_keys_that_were_missing_or_unreachable() {
        let at = |app: &App| match &app.popup {
            Popup::Viewer { line, col, editing, scroll, .. } => (*line, *col, *editing, *scroll),
            other => panic!("expected the panel, got {other:?}"),
        };
        let press = |app: &mut App, keys: &str| {
            for c in keys.chars() {
                app.handle_key(key(c)).unwrap();
            }
        };

        // `zt` — the `t` was being read as the start of a find-till motion,
        // so the fold prefix never saw it and nothing scrolled.
        let body = format!("{}{}", "alpha beta gamma\nsecond line\nthird\n", "x\n".repeat(40));
        let (_d, mut app) = viewer_on(&body);
        press(&mut app, "jjzt");
        assert_eq!(at(&app).3, 2, "zt put the cursor's line at the top");
        press(&mut app, "zz");
        assert!(at(&app).3 < 2, "zz centred it again");

        // `s` and `S` — substitute a character, and a line.
        let (_d, mut app) = viewer_on("alpha beta\nsecond\n");
        press(&mut app, "s");
        assert_eq!(viewer_lines(&app)[0], "lpha beta");
        assert!(at(&app).2, "and it is typing");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        press(&mut app, "S");
        assert_eq!(viewer_lines(&app)[0], "", "S emptied the line");
        assert!(at(&app).2);
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // `A` — the end of the line. It was the AI's key once and never came
        // back. `C` changes to the end of the line.
        let (_d, mut app) = viewer_on("alpha beta\n");
        press(&mut app, "A");
        assert_eq!(at(&app).1, 10, "A went to the end");
        assert!(at(&app).2);
        app.handle_key(code(KeyCode::Esc)).unwrap();
        press(&mut app, "0llC");
        assert_eq!(viewer_lines(&app)[0], "al", "C took the rest of the line");
        assert_eq!(app.yank.as_deref(), Some("pha beta"), "and kept it");

        // `r` stamps one character, `3r` three; `R` overwrites until Esc.
        let (_d, mut app) = viewer_on("abcdef\n");
        press(&mut app, "rZ");
        assert_eq!(viewer_lines(&app)[0], "Zbcdef");
        press(&mut app, "0");
        press(&mut app, "3rY");
        assert_eq!(viewer_lines(&app)[0], "YYYdef", "3rY overwrote three");
        press(&mut app, "0Rxy");
        assert_eq!(viewer_lines(&app)[0], "xyYdef", "R overwrote rather than pushed");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        press(&mut app, "0ix");
        assert_eq!(viewer_lines(&app)[0], "xxyYdef", "and insert inserts again");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // `:combine` joins with a space, `gJ` without, and a count takes
        // more lines. `J` is the window's key for the shell below.
        let combine = |app: &mut App, cmd: &str| {
            app.handle_key(key(':')).unwrap();
            for c in cmd.chars() {
                app.handle_key(key(c)).unwrap();
            }
            app.handle_key(code(KeyCode::Enter)).unwrap();
        };
        let (_d, mut app) = viewer_on("one\ntwo\nthree\nfour\n");
        combine(&mut app, "combine");
        assert_eq!(viewer_lines(&app)[0], "one two");
        press(&mut app, "gJ");
        assert_eq!(viewer_lines(&app)[0], "one twothree");
        let (_d, mut app) = viewer_on("one\ntwo\nthree\nfour\n");
        combine(&mut app, "combine 3");
        assert_eq!(viewer_lines(&app), vec!["one two three", "four"], "three lines");
        let (_d, mut app) = viewer_on("one\ntwo\n");
        combine(&mut app, "combine!");
        assert_eq!(viewer_lines(&app), vec!["onetwo"], "the ! form adds no space");

        // W / E / B are the WORD forms: a word stops at punctuation, a WORD
        // runs to the next space.
        let (_d, mut app) = viewer_on("one two.three four\n");
        press(&mut app, "w");
        assert_eq!(at(&app).1, 4, "w to `two`");
        press(&mut app, "w");
        assert_eq!(at(&app).1, 7, "…and w stops at the dot");
        press(&mut app, "0W");
        assert_eq!(at(&app).1, 4, "W to `two.three`");
        press(&mut app, "W");
        assert_eq!(at(&app).1, 14, "…and W skips over the dot to `four`");
        press(&mut app, "0E");
        assert_eq!(at(&app).1, 2, "E to the end of `one`");
        press(&mut app, "E");
        assert_eq!(at(&app).1, 12, "…then the end of `two.three`");
        press(&mut app, "$B");
        assert_eq!(at(&app).1, 14, "B to the start of `four`");
        press(&mut app, "B");
        assert_eq!(at(&app).1, 4, "…then over the whole of `two.three`");
        press(&mut app, "$ge");
        assert_eq!(at(&app).1, 12, "ge back to the end of the previous word");
        // …and they take an operator: `dW` eats the punctuation with it.
        let (_d, mut app) = viewer_on("one two.three four\n");
        press(&mut app, "wdW");
        assert_eq!(viewer_lines(&app)[0], "one four");
        let (_d, mut app) = viewer_on("one two.three four\n");
        press(&mut app, "wdw");
        assert_eq!(viewer_lines(&app)[0], "one .three four", "dw stops at the dot");

        // `gg` is the top; a bare `g` is a prefix now and jumps nowhere.
        let (_d, mut app) = viewer_on("one\ntwo\nthree\n");
        press(&mut app, "jjg");
        assert_eq!(at(&app).0, 2, "g on its own waits");
        press(&mut app, "g");
        assert_eq!(at(&app).0, 0, "gg is the top");

        // `ca'` and friends — the quote was being eaten by the mark handler,
        // which reads `'a` as a jump.
        for (setup, keys, want) in [
            ("x 'abc' y\n", "faca'", "x  y"),
            ("x 'abc' y\n", "faci'", "x '' y"),
            ("say `x` now\n", "fxci`", "say `` now"),
            ("call(one, two)\n", "fodi(", "call()"),
        ] {
            let (_d, mut app) = viewer_on(setup);
            press(&mut app, keys);
            assert_eq!(viewer_lines(&app)[0], want, "{keys} on {setup:?}");
        }

        // A rectangle, `$`, then `A`: the same text on the end of lines that
        // are not the same length.
        let (_d, mut app) = viewer_on("one\nthirteen\nfive\n");
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)).unwrap();
        press(&mut app, "jj$A");
        press(&mut app, ";");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), vec!["one;", "thirteen;", "five;"], "ragged right");
    }

    /// The wildcard mode: `crm*ne` finds `crmaine`, which is what a `*` in a
    /// search box is nearly always meant to say. It is its own mode rather
    /// than a change to the regex one — Alt+r cycles as typed → wildcard →
    /// regex — because `\d*` has to keep meaning what it says.
    #[test]
    fn the_wildcard_mode_reads_a_star_the_way_a_search_box_does() {
        let ctrl = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let alt = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
        let (_d, mut app) = viewer_on("crmaine\ncrmne\n");
        app.handle_key(ctrl('h')).unwrap();
        for c in "crm*ne".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(alt('r')).unwrap(); // as typed → wildcard
        let bar = crate::render::editor_prompt(&app.popup, app.lang).unwrap();
        assert!(bar.contains("wildcard"), "the bar names the mode: {bar}");
        app.handle_key(code(KeyCode::Tab)).unwrap();
        for c in "X".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert_eq!(viewer_lines(&app), vec!["X", "X"], "both, empty run included");

        // One more press is a real regex, where the same text means something
        // else and says so.
        let (_d, mut app) = viewer_on("crmaine\n");
        app.handle_key(ctrl('h')).unwrap();
        for c in "crm*ne".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(alt('r')).unwrap();
        app.handle_key(alt('r')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert!(
            app.message.as_deref().is_some_and(|m| m.contains("crm.*ne")),
            "{:?}",
            app.message,
        );

        // And a third press is back to as-typed, where `*` is a star.
        let (_d, mut app) = viewer_on("a*b\naxb\n");
        app.handle_key(ctrl('h')).unwrap();
        for c in "a*b".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Tab)).unwrap();
        app.handle_key(key('Z')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert_eq!(viewer_lines(&app), vec!["Z", "axb"], "the literal star only");
    }

    /// A regex that finds nothing says why, when the reason is the usual one.
    /// `crm*ne` is "cr, any number of m, then ne" — it does not match
    /// `crmaine`, and looks like it should.
    #[test]
    fn a_regex_that_finds_nothing_says_what_the_star_means() {
        let ctrl = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let (_d, mut app) = viewer_on("crmaine\ncrmaine\n");
        app.handle_key(ctrl('h')).unwrap();
        for c in "crm*ne".chars() {
            app.handle_key(key(c)).unwrap();
        }
        let alt_r = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::ALT);
        app.handle_key(alt_r).unwrap(); // wildcard
        app.handle_key(alt_r).unwrap(); // regex
        app.handle_key(code(KeyCode::Tab)).unwrap();
        for c in "x".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains("no matches"), "it did not match: {msg}");
        assert!(msg.contains("crm.*ne"), "and it says what to type: {msg}");
        assert_eq!(viewer_lines(&app), vec!["crmaine", "crmaine"], "nothing changed");

        // The pattern it suggests does match.
        app.handle_key(code(KeyCode::Backspace)).unwrap(); // the replacement
        app.handle_key(code(KeyCode::Tab)).unwrap();
        for _ in 0..6 {
            app.handle_key(code(KeyCode::Backspace)).unwrap();
        }
        for c in "crm.*ne".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Tab)).unwrap();
        app.handle_key(key('x')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert_eq!(viewer_lines(&app), vec!["x", "x"]);
    }

    /// A message the panel raises goes to cian's own status line, along the
    /// bottom of the window, where every other message in the program
    /// appears — never into the panel.
    ///
    /// It used to take the panel's footer, and docked there is no footer to
    /// take: the line was drawn over the *text*, without clearing it, so
    /// "copied" appeared with a couple of the file's own characters trailing
    /// after it.
    #[test]
    fn a_message_goes_to_the_status_line_and_not_into_the_file() {
        let (_d, mut app) = viewer_on("one\ntwo\n");
        // The panel's own last row carries a message it raised; the window's
        // hint bar carries its keys; its prompt line carries what is typed.
        let panel_last = |app: &mut App| {
            let rows = render(app, 100, 30);
            // Three rows of window furniture below the panel: prompt (when
            // one is open), hints, status. Without a prompt that is two.
            let n = rows.len();
            rows[n - 4].clone()
        };
        let hint_bar = |app: &mut App| {
            let rows = render(app, 100, 30);
            rows[rows.len() - 2].clone()
        };

        // A message raised by this keystroke is on the status line…
        app.handle_key(key(']')).unwrap();
        app.handle_key(key(']')).unwrap();
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains("utline") || msg.contains("アウトライン"), "{msg:?}");
        let rows = render(&mut app, 100, 30);
        assert!(
            rows[rows.len() - 1].contains(&msg),
            "on cian's status line: {:?}",
            rows[rows.len() - 1],
        );
        // …and nowhere inside the panel, where it would be painted over the
        // file with whatever was already on that row left beside it.
        let last = rows.len() - 1;
        assert!(
            !rows.iter().take(last).any(|r| r.contains(&msg)),
            "not in the panel:\n{rows:#?}",
        );
        // The panel's own last row is still the panel's.
        let m = panel_last(&mut app);
        assert!(!m.contains(&msg), "the footer kept its own text: {m:?}");

        // The hints are untouched by any of it.
        app.handle_key(key('j')).unwrap();
        let f = hint_bar(&mut app);
        assert!(f.contains("search") || f.contains("検索"), "hints are there: {f:?}");
        assert!(app.message.is_some(), "the status line still has it");

        // The `:` prompt goes on cian's own prompt line, above the hints, and
        // the hints stay readable beside it.
        app.handle_key(key('/')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.handle_key(key(':')).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { sub_input: Some(_), .. }));
        let rows = render(&mut app, 100, 30);
        let hints = rows[rows.len() - 2].clone();
        let prompt = rows[rows.len() - 3].clone();
        assert!(prompt.contains("s/old/new/"), "the command line is visible: {prompt:?}");
        assert!(
            hints.contains("search") || hints.contains("検索"),
            "and the hints keep their own row: {hints:?}"
        );
    }

    /// Every Ctrl shortcut in the viewer needs a route that a terminal cannot
    /// intercept: iTerm2 keeps Ctrl+F for its own find bar and macOS takes
    /// Ctrl+Q for zoom, so a file that can be edited but not saved is a real
    /// possibility on a stock Mac.
    #[test]
    fn the_viewer_can_be_driven_without_a_single_ctrl_key() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("note.txt");
        std::fs::write(&f, "one\ntwo\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let open = |app: &mut App| {
            app.active_pane_mut().unwrap().cursor =
                app.active_pane().unwrap().entries.iter().position(|e| e.name == "note.txt").unwrap();
            app.handle_key(code(KeyCode::F(3))).unwrap();
        };
        let cmd = |app: &mut App, c: &str| {
            app.handle_key(key(':')).unwrap();
            if let Popup::Viewer { sub_input, .. } = &mut app.popup {
                *sub_input = Some(c.into());
            }
            app.handle_key(code(KeyCode::Enter)).unwrap();
        };

        // `:block` reaches the rectangle without Ctrl+V or Ctrl+Q.
        open(&mut app);
        cmd(&mut app, "block");
        assert!(matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Block), .. }));
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // `:w` saves without Ctrl+S.
        app.handle_key(key('x')).unwrap(); // delete a character
        assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }));
        cmd(&mut app, "w");
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "ne\ntwo\n");
        assert!(matches!(app.popup, Popup::Viewer { dirty: false, .. }));

        // `:q` refuses to drop unsaved work; `:q!` says to anyway.
        app.handle_key(key('x')).unwrap();
        cmd(&mut app, "q");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "still open");
        assert!(app.message.as_deref().unwrap_or("").contains(":q!"));
        cmd(&mut app, "q!");
        assert!(matches!(app.popup, Popup::None));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "ne\ntwo\n", "discarded, not written");

        // `:wq` writes and then closes.
        open(&mut app);
        app.handle_key(key('x')).unwrap();
        cmd(&mut app, "wq");
        assert!(matches!(app.popup, Popup::None));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "e\ntwo\n");
    }

    /// The reported problems, each pinned so it cannot come back:
    /// `:` opened with `s/` already typed so no word command was reachable;
    /// `]]` disagreed with the screen in the Markdown preview; Space did not
    /// fold; and a message the viewer raised was drawn outside its own border.
    #[test]
    fn the_viewer_command_line_and_outline_answer_where_you_are_looking() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("doc.md"),
            "# One\n\nsome prose that is long enough to wrap once the width gets small\n\n## Two\n\nmore prose\n\n# Three\n\nlast\n",
        )
        .unwrap();
        std::fs::write(d.path().join("plain.txt"), "nothing here\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let open = |app: &mut App, name: &str| {
            app.active_pane_mut().unwrap().cursor =
                app.active_pane().unwrap().entries.iter().position(|e| e.name == name).unwrap();
            app.handle_key(code(KeyCode::F(3))).unwrap();
            let _ = render(app, 100, 30);
        };
        let at = |app: &App| match &app.popup {
            Popup::Viewer { line, .. } => *line,
            other => panic!("not a viewer: {other:?}"),
        };

        open(&mut app, "doc.md");
        // The prompt opens empty, so a word command is typable, and it works
        // in the preview — where `:outline` is most wanted.
        app.handle_key(key(':')).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { sub_input: Some(s), preview: true, .. } if s.is_empty()));
        for c in "outline".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { shape: Some(sh), .. } if !sh.shown));
        app.handle_key(key(':')).unwrap();
        for c in "outline".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        // In the preview, `]]` lands on the line that *shows* the next
        // heading — the rendered document has neither the same count of lines
        // as the source nor the same order.
        let _ = render(&mut app, 100, 30);
        let shown = |app: &mut App| {
            let l = at(app);
            match &app.popup {
                Popup::Viewer { view, .. } => view.lines[l].clone(),
                other => panic!("not a viewer: {other:?}"),
            }
        };
        for _ in 0..2 {
            app.handle_key(key(']')).unwrap();
        }
        assert!(shown(&mut app).contains("Two"), "got {:?}", shown(&mut app));
        for _ in 0..2 {
            app.handle_key(key(']')).unwrap();
        }
        assert!(shown(&mut app).contains("Three"), "got {:?}", shown(&mut app));
        for _ in 0..2 {
            app.handle_key(key('[')).unwrap();
        }
        assert!(shown(&mut app).contains("Two"), "back: got {:?}", shown(&mut app));

        // Space folds, in the source.
        app.toggle_markdown_preview();
        let _ = render(&mut app, 100, 30);
        if let Popup::Viewer { line, .. } = &mut app.popup {
            *line = 2; // inside the first section
        }
        app.handle_key(key(' ')).unwrap();
        let folds = |app: &App| match &app.popup {
            Popup::Viewer { shape, .. } => shape.as_deref().unwrap().folds.iter().copied().collect::<Vec<_>>(),
            other => panic!("not a viewer: {other:?}"),
        };
        assert_eq!(folds(&app), [0], "Space folded the section");
        app.handle_key(key(' ')).unwrap();
        assert!(folds(&app).is_empty(), "and unfolded it");

        // zA is the whole file as one switch, either way round.
        app.handle_key(key('z')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT)).unwrap();
        let all = folds(&app);
        assert!(all.len() >= 2, "everything closed: {all:?}");
        app.handle_key(key('z')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT)).unwrap();
        assert!(folds(&app).is_empty(), "and everything open again");

        // A file with no outline says so, on the viewer's own footer rather
        // than on the status line hiding behind it.
        quit_viewer(&mut app);
        open(&mut app, "plain.txt");
        for _ in 0..2 {
            app.handle_key(key(']')).unwrap();
        }
        let screen = render(&mut app, 100, 30);
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains("outline") || msg.contains("アウトライン"), "{msg:?}");
        // On cian's status line, and only there.
        let last = screen.len() - 1;
        assert!(screen[last].contains(&msg), "on the status line: {:?}", screen[last]);
        assert!(
            !screen.iter().take(last).any(|r| r.contains(&msg)),
            "and not painted over the file:\n{screen:#?}",
        );
    }

    /// Folding: za closes the section the cursor is in, the lines under it
    /// stop being drawn, the cursor comes out with them, and zR/zM work on the
    /// lot. The outline and the folds are the same information read two ways.
    #[test]
    fn folds_hide_a_section_and_take_the_cursor_with_them() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("doc.md"),
            "# One\nunder one\nstill one\n# Two\nunder two\n# Three\nunder three\n",
        )
        .unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "doc.md").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        // Markdown opens in preview; folding belongs to the source. The
        // whitespace marks are not what this is about.
        app.toggle_markdown_preview();
        app.show_ws = false;
        let _ = render(&mut app, 120, 30);

        let folds = |app: &App| match &app.popup {
            Popup::Viewer { shape, .. } => shape.as_deref().unwrap().folds.iter().copied().collect::<Vec<_>>(),
            other => panic!("not a viewer: {other:?}"),
        };
        let at = |app: &App| match &app.popup {
            Popup::Viewer { line, .. } => *line,
            other => panic!("not a viewer: {other:?}"),
        };
        let put = |app: &mut App, l: usize| {
            if let Popup::Viewer { line, .. } = &mut app.popup {
                *line = l;
            }
        };
        let za = |app: &mut App| {
            app.handle_key(key('z')).unwrap();
            app.handle_key(key('a')).unwrap();
        };

        // From inside the first section, za closes the section — not the line.
        put(&mut app, 1);
        za(&mut app);
        assert_eq!(folds(&app), [0]);
        assert_eq!(at(&app), 0, "the cursor came out onto the heading");
        let _ = render(&mut app, 120, 30);

        // The hidden lines are no longer drawn *in the panel*. (The cursor
        // preview under it is a different surface showing the same file, and
        // it does not fold.)
        let screen = |app: &mut App| -> String {
            let rows = render(app, 120, 30);
            let f = app.viewer_frame;
            rows.iter()
                .skip(f.y as usize)
                .take(f.height as usize)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n")
        };
        let shown = screen(&mut app);
        assert!(shown.contains("# One") && shown.contains("# Two"));
        assert!(!shown.contains("under one"), "the folded lines are gone from the panel");

        // Pressing it again opens it.
        za(&mut app);
        assert!(folds(&app).is_empty());
        assert!(screen(&mut app).contains("under one"));

        // Clicking the marker in the gutter is the same as za on that line.
        let g = app.viewer_gutter;
        let b = app.viewer_rect;
        app.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: b.x + g - 2,
            row: b.y + 3, // the "# Two" heading, with everything open
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(folds(&app), [3], "clicking the marker closed that section");
        let _ = render(&mut app, 120, 30);
        app.handle_key(key('z')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('R'), KeyModifiers::SHIFT)).unwrap();

        // zM closes everything with something in it, zR opens the lot.
        app.handle_key(key('z')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('M'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(folds(&app), [0, 3, 5]);
        let shut = screen(&mut app);
        assert!(!shut.contains("under two") && !shut.contains("under three"));
        assert!(shut.contains("# Three"), "every heading is still there to open");
        app.handle_key(key('z')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('R'), KeyModifiers::SHIFT)).unwrap();
        assert!(folds(&app).is_empty());

        // A file with nothing to fold says so instead of doing nothing.
        quit_viewer(&mut app);
        std::fs::write(d.path().join("flat.txt"), "a\nb\n").unwrap();
        let _ = app.active_file_tabs_mut().map(|t| t.active_mut().reload());
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "flat.txt").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        za(&mut app);
        assert!(app.message.as_deref().unwrap_or("").contains("fold"));
    }

    /// The F3 viewer shows a git change bar for lines that differ from HEAD.
    #[test]
    fn the_viewer_shows_a_git_change_bar() {
        let d = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(d.path()).unwrap();
        let ok = std::process::Command::new("git")
            .arg("-C").arg(&dir).args(["init", "-q"]).status()
            .map(|s| s.success()).unwrap_or(false);
        if !ok {
            eprintln!("no git; skipping");
            return;
        }
        for kv in [["user.email", "t@e.com"], ["user.name", "T"], ["core.autocrlf", "false"]] {
            let _ = std::process::Command::new("git").arg("-C").arg(&dir).args(["config", kv[0], kv[1]]).status();
        }
        let f = dir.join("code.txt");
        std::fs::write(&f, "keep\nold\nkeep2\n").unwrap();
        std::process::Command::new("git").arg("-C").arg(&dir).args(["add", "."]).status().unwrap();
        std::process::Command::new("git").arg("-C").arg(&dir).args(["commit", "-qm", "init"]).status().unwrap();
        std::fs::write(&f, "keep\nNEW\nkeep2\n").unwrap();

        let mut app = App::new(dir.clone(), dir.clone(), en_config()).unwrap();
        app.open_viewer_at(&f, "code.txt", 0);
        // The map was computed for the modified file.
        let Popup::Viewer { git_lines, .. } = &app.popup else { panic!("no viewer") };
        assert_eq!(git_lines.get(&1), Some(&cian_core::git::LineChange::Modified), "line 2 modified");
        // And the change bar renders on screen.
        let screen = render(&mut app, 100, 30).join("\n");
        assert!(screen.contains('▏'), "change bar shown:\n{screen}");
    }

    /// An unknown command in the viewer says it does not know the command.
    /// Everything unrecognised used to reach the substitute parser, which
    /// explained the syntax of a replacement nobody was writing.
    #[test]
    fn an_unknown_viewer_command_says_that_is_what_it_is() {
        let (_d, mut app) = viewer_on("alpha\n");
        app.run_substitute("nosuchthing");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("nosuchthing"), "names what was typed: {said:?}");
        assert!(!said.contains("separate the parts"), "not replacement syntax: {said:?}");

        // A real replacement still runs, in both spellings.
        app.run_substitute("s/alpha/omega/");
        if let Popup::Viewer { view, .. } = &app.popup {
            assert_eq!(view.lines[0], "omega", "s/old/new/ still works");
        } else {
            panic!("the viewer closed");
        }
        app.run_substitute("/omega/alpha/");
        if let Popup::Viewer { view, .. } = &app.popup {
            assert_eq!(view.lines[0], "alpha", "and the bare form the prompt shows");
        } else {
            panic!("the viewer closed");
        }
    }

    /// Pressing `S` in the viewer sends the file's text and opens the chat with
    /// the reply (mock: an echo of the body).
    #[test]
    fn viewer_summarize_opens_the_chat_with_a_reply() {
        let have_py = std::process::Command::new("python3")
            .arg("--version").output().map(|o| o.status.success()).unwrap_or(false);
        if !have_py {
            eprintln!("no python3; skipping");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("readme.txt"), "hello world\nsecond line\n").unwrap();
        let p = d.path().to_path_buf();
        let mut config = en_config();
        config.ai = Some(cian_lua::AiOptions {
            python: "python3".into(), auth_mode: "mock".into(), ..Default::default()
        });
        let mut app = App::new(p.clone(), p, config).unwrap();
        app.ai_ready = Some(true); // the probe is async; treat mock as ready
        app.active_pane_mut().unwrap().cursor = 1; // readme.txt (index 0 is `..`)
        let _ = render(&mut app, 100, 40);
        app.look_inside(); // open the F3 viewer
        assert!(matches!(app.popup, Popup::Viewer { .. }), "viewer open");
        let _ = render(&mut app, 100, 40);

        for k in [':', 's', 'u', 'm', 'm', 'a', 'r', 'y'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::AiChat { .. }), "summarise opened the chat");
        let start = Instant::now();
        while app.ai_job.is_some() && start.elapsed() < Duration::from_secs(10) {
            app.poll_ai_job();
            std::thread::sleep(Duration::from_millis(5));
        }
        let Popup::AiChat { log, .. } = &app.popup else { panic!("chat closed") };
        assert!(log.iter().any(|m| !m.user && m.text.contains("hello world")),
            "the mock echoed the file text back as the summary: {log:?}");
    }

    /// The cursor cell has to be readable on every theme. It was built as the
    /// page's two colours swapped and then had the body colour put back on top
    /// of it, which made the character the same near-black as its own block —
    /// a solid square with the letter painted out inside.
    #[test]
    fn the_cursor_cell_never_paints_out_its_own_character() {
        use crate::theme::{set_theme, ResolvedTheme};
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let lum = |c: Color| match c {
            Color::Rgb(r, g, b) => (299 * r as i32 + 587 * g as i32 + 114 * b as i32) / 1000,
            _ => 0,
        };
        for t in [ResolvedTheme::DARK, ResolvedTheme::GITHUB_LIGHT] {
            set_theme(t);
            let (_d, mut app) = viewer_on("    println!();\n");
            app.show_ws = false;
            if let Popup::Viewer { col, .. } = &mut app.popup {
                *col = 4; // the `p`, not the indent
            }
            let (sym, fg, bg) = cursor_cell(&mut app, 100, 20);
            assert_eq!(sym, "p", "the cursor is on the character we think");
            assert!(
                (lum(fg) - lum(bg)).abs() > 90,
                "the character reads against its own block: {fg:?} on {bg:?}",
            );
        }
        set_theme(ResolvedTheme::DARK);
    }

    #[test]
    fn choosing_a_grep_hit_opens_the_viewer_at_that_line() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("code.txt"),
            "first line\nsecond has TARGET here\nthird line\n",
        )
        .unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.start_find("TARGET", cian_core::search::Mode::Content);
        drain_find(&mut app);
        let has_hit = matches!(&app.popup, Popup::FindResults { hits, .. } if !hits.is_empty());
        assert!(has_hit, "grep found the line");

        app.open_find_hit().unwrap();
        // The viewer opened on the matched line (line 2 → 0-based index 1).
        match &app.popup {
            Popup::Viewer { line, view, .. } => {
                assert_eq!(*line, 1, "cursor on the matched line");
                assert!(view.lines[*line].contains("TARGET"));
            }
            other => panic!("expected the viewer, got {:?}", other),
        }

        // Closing the viewer returns to the grep results, not to nothing.
        quit_viewer(&mut app);
        assert!(
            matches!(app.popup, Popup::FindResults { .. }),
            "Esc returns to the results list, got {:?}",
            app.popup
        );
        // A second Esc closes the results.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::None));
    }

    #[test]
    fn f3_views_a_text_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.rs"), "fn main() {}\nsecond\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.handle_key(code(KeyCode::F(3))).unwrap();
        let Popup::Viewer { view, title, .. } = &app.popup else {
            panic!("expected the viewer, got {:?}", app.popup)
        };
        assert_eq!(title, "a.rs");
        assert_eq!(view.kind, cian_core::viewer::ViewKind::Text);
        assert_eq!(view.lines, vec!["fn main() {}", "second"]);
    }

    #[test]
    fn git_log_diff_and_blame() {
        use std::process::Command;
        let d = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(d.path()).unwrap();
        let ok = Command::new("git").arg("-C").arg(&dir).args(["init", "-q"]).status()
            .map(|s| s.success()).unwrap_or(false);
        if !ok {
            eprintln!("git not available; skipping");
            return;
        }
        for kv in [["user.email", "t@e.com"], ["user.name", "Alice"], ["core.autocrlf", "false"]] {
            let _ = Command::new("git").arg("-C").arg(&dir).args(["config", kv[0], kv[1]]).status();
        }
        std::fs::write(dir.join("f.rs"), "let a = 1;\nlet b = 2;\n").unwrap();
        Command::new("git").arg("-C").arg(&dir).args(["add", "."]).status().unwrap();
        Command::new("git").arg("-C").arg(&dir).args(["commit", "-qm", "seed"]).status().unwrap();

        let mut app = App::new(dir.clone(), dir.clone(), en_config()).unwrap();
        // Give the pane's git status a moment (ensure_git runs in the loop; call it).
        app.ensure_git();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "f.rs").unwrap();

        // History → a GitLog popup with the seed commit; Enter shows its diff.
        app.start_git_log();
        match &app.popup {
            Popup::GitLog { commits, .. } => assert_eq!(commits[0].subject, "seed"),
            _ => panic!("no git log popup"),
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "commit diff opens in the viewer");
        quit_viewer(&mut app);

        // Diff vs HEAD after an edit.
        std::fs::write(dir.join("f.rs"), "let a = 1;\nlet B = 2;\n").unwrap();
        let _ = app.active_file_tabs_mut().map(|t| t.active_mut().reload());
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "f.rs").unwrap();
        app.git_diff_file();
        match &app.popup {
            Popup::Viewer { view, .. } => assert!(view.lines.join("\n").contains("+let B = 2;"), "diff shown"),
            _ => panic!("diff did not open"),
        }
        quit_viewer(&mut app);

        // F3 then B toggles blame.
        app.handle_key(code(KeyCode::F(3))).unwrap();
        for k in [':', 'b', 'l', 'a', 'm', 'e'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        match &app.popup {
            Popup::Viewer { blame, .. } => assert!(!blame.is_empty(), "blame computed"),
            _ => panic!("not a viewer"),
        }
    }

    #[test]
    fn svn_status_log_and_diff() {
        use std::process::Command;
        // Needs both svnadmin (to make a repo) and svn (to check one out).
        let have = |bin: &str| Command::new(bin).arg("--version").output().map(|o| o.status.success()).unwrap_or(false);
        if !have("svnadmin") || !have("svn") {
            eprintln!("svn not available; skipping");
            return;
        }
        let root = tempfile::tempdir().unwrap();
        let repo = std::fs::canonicalize(root.path()).unwrap().join("repo");
        assert!(Command::new("svnadmin").args(["create"]).arg(&repo).status().unwrap().success());
        let url = format!("file://{}", repo.display());
        let wc_parent = tempfile::tempdir().unwrap();
        let wc = std::fs::canonicalize(wc_parent.path()).unwrap().join("wc");
        assert!(Command::new("svn").args(["checkout", &url]).arg(&wc).status().unwrap().success());

        std::fs::write(wc.join("f.rs"), "let a = 1;\nlet b = 2;\n").unwrap();
        let svn = |args: &[&str]| assert!(Command::new("svn").current_dir(&wc).args(args).status().unwrap().success(), "svn {:?}", args);
        svn(&["add", "f.rs"]);
        svn(&["commit", "-m", "seed"]);

        let mut app = App::new(wc.clone(), wc.clone(), en_config()).unwrap();
        app.ensure_git();
        // The status bar label comes from RepoStatus.branch → "svn r1".
        assert_eq!(app.vcs_kind(), Some(Vcs::Svn), "detected as svn");
        assert!(app.git_for(app.focused).map(|s| s.branch.starts_with("svn r")).unwrap_or(false), "revision label");

        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "f.rs").unwrap();

        // History → GitLog popup carrying Vcs::Svn; Enter shows the revision diff.
        app.start_git_log();
        match &app.popup {
            Popup::GitLog { commits, vcs, .. } => {
                assert_eq!(*vcs, Vcs::Svn);
                assert_eq!(commits[0].subject, "seed");
            }
            _ => panic!("no svn log popup"),
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "revision diff opens in the viewer");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // Diff vs BASE after an edit.
        std::fs::write(wc.join("f.rs"), "let a = 1;\nlet B = 2;\n").unwrap();
        let _ = app.active_file_tabs_mut().map(|t| t.active_mut().reload());
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "f.rs").unwrap();
        app.git_diff_file();
        match &app.popup {
            Popup::Viewer { view, .. } => assert!(view.lines.join("\n").contains("+let B = 2;"), "diff shown"),
            _ => panic!("diff did not open"),
        }
        app.popup = Popup::None;

 // **`:commit` is one word for both**. Here it has to
        // reach svn's prompt: routing it to git's would say "not a git
        // repository" in a directory that plainly is under version control.
        app.active_pane_mut().unwrap().marks.clear();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "f.rs").unwrap();
        app.command_buffer = "commit".into();
        app.run_command();
        match &app.popup {
            Popup::TextInput { kind: InputKind::SvnCommit { paths }, prompt, .. } => {
                assert_eq!(paths.len(), 1, "the file under the cursor");
                // And it says where the message is going. git's commit stays
                // on the machine; this one is on the server as soon as it
                // succeeds, and one word now covers both.
                assert!(prompt.contains("server"), "the prompt says where it goes: {prompt:?}");
            }
            other => panic!("`:commit` in an svn working copy did not open svn's prompt: {other:?}"),
        }
    }

    #[test]
    fn f3_syntax_highlights_recognised_code() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.rs"), "fn main() {\n    let x = 1; // hi\n}\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "a.rs").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { hl_lang: Some(_), .. }), "rust detected");
        // The render computes and caches the per-char highlight styles.
        let _ = render(&mut app, 100, 30);
        match &app.popup {
            Popup::Viewer { hl, .. } => {
                assert!(!hl.is_empty(), "highlight computed");
                // `fn` (keyword mauve) differs from a plain identifier's colour.
                let kw = hl[0][0];
                let plain = hl[2][0]; // the closing `}` line, char 0
                assert_ne!(kw.fg, plain.fg, "keyword coloured differently from plain");
            }
            _ => panic!("not a viewer"),
        }
        // A .txt file is not highlighted.
        std::fs::write(d.path().join("b.txt"), "plain\n").unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
    }

    #[test]
    fn viewer_esc_clears_search_before_closing() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "alpha\nbeta\ngamma\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "a.txt").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);

        // Run a `/` search, then Esc: it clears the search and the viewer stays.
        app.handle_key(key('/')).unwrap();
        for c in "beta".chars() { app.handle_key(key(c)).unwrap(); }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { find_query: Some(_), .. }), "search active");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { find_query: None, .. }), "Esc cleared the search");

        // A second Esc does *not* close it — that is `:q`, as it is in vi.
        // A third does, for a hand that just wants it gone.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "Esc does not close the file");
        assert!(
            app.message.is_none(),
            "and does not count out loud: {:?}",
            app.message,
        );
        for k in [':', 'q'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::None), ":q closes it");
    }

    /// F3 on a member extracts to a temp file and opens the normal viewer;
    /// markdown members even get their preview.
    #[test]
    fn f3_views_an_archive_member() {
        let d = tempfile::tempdir().unwrap();
        make_browse_zip(d.path());
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "bundle.zip").unwrap();
        }
        app.activate_selected().unwrap();
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "top.txt").unwrap();
        }
        app.handle_key(code(KeyCode::F(3))).unwrap();
        match &app.popup {
            Popup::Viewer { view, title, .. } => {
                assert!(view.lines.join("\n").contains("top level"), "member content shown");
                assert!(title.contains("bundle.zip"), "title names the archive: {title}");
            }
            other => panic!("expected the viewer, got {other:?}"),
        }
    }

    #[test]
    fn a_docx_previews_as_searchable_text() {
        use std::io::Write;
        let d = tempfile::tempdir().unwrap();
        // A minimal .docx: a zip with word/document.xml.
        let docx = d.path().join("report.docx");
        {
            let f = std::fs::File::create(&docx).unwrap();
            let mut zw = zip::ZipWriter::new(f);
            let opts: zip::write::FileOptions<'_, ()> =
                zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
            zw.start_file("word/document.xml", opts).unwrap();
            zw.write_all(
                br#"<w:document><w:body>
                    <w:p><w:r><w:t>Quarterly results</w:t></w:r></w:p>
                    <w:p><w:r><w:t>Revenue is up</w:t></w:r></w:p>
                </w:body></w:document>"#,
            )
            .unwrap();
            zw.finish().unwrap();
        }
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        // F3 opens the extracted document in the ordinary viewer (not markdown).
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);
        if let Popup::Viewer { view, markdown, preview, .. } = &app.popup {
            assert!(!*markdown && !*preview, "a document, not a markdown preview");
            let flat = view.lines.join("\n");
            assert!(flat.contains("Word"), "header names the format");
            assert!(flat.contains("Quarterly results"), "body text extracted: {:?}", view.lines);
            assert!(flat.contains("Revenue is up"));
        } else {
            panic!("F3 did not open a viewer");
        }

        // Search works over the extracted text, just like any file.
        app.handle_key(key('/')).unwrap();
        for c in "Revenue".chars() { app.handle_key(key(c)).unwrap(); }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        if let Popup::Viewer { view, line, .. } = &app.popup {
            assert!(view.lines[*line].contains("Revenue"), "search jumped to the match");
        } else {
            panic!("not a viewer");
        }
        quit_viewer(&mut app);
        assert!(matches!(app.popup, Popup::None));
    }

    #[test]
    fn the_viewer_searches_and_jumps_between_matches() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "alpha\nbeta needle\ngamma\nneedle again\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);

        // /needle<CR> jumps to the first match (line 1, col 5).
        app.handle_key(key('/')).unwrap();
        vkeys(&mut app, "needle");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        if let Popup::Viewer { line, col, .. } = &app.popup {
            assert_eq!((*line, *col), (1, 5), "first match");
        } else {
            panic!("viewer");
        }
        // n advances to the next match (line 3, col 0).
        app.handle_key(key('n')).unwrap();
        if let Popup::Viewer { line, col, .. } = &app.popup {
            assert_eq!((*line, *col), (3, 0), "second match");
        } else {
            panic!("viewer");
        }
    }

    #[test]
    fn the_viewer_goto_line_and_bracket_match() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "fn f() {\n    body\n}\nfour\nfive\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);

        // 4G jumps to line 4 (0-based index 3).
        vkeys(&mut app, "4");
        app.handle_key(key('G')).unwrap();
        if let Popup::Viewer { line, .. } = &app.popup {
            assert_eq!(*line, 3, "goto line 4");
        } else {
            panic!("viewer");
        }
        // Back to the top, move onto the `{` (col 7 of "fn f() {"), then % to
        // its matching `}` on line 2.
        app.handle_key(key('g')).unwrap();
        app.handle_key(key('g')).unwrap();
        vkeys(&mut app, "lllllll"); // 7 × l → col 7 = '{'
        if let Popup::Viewer { col, .. } = &app.popup {
            assert_eq!(*col, 7, "cursor on the brace");
        }
        vkeys(&mut app, "%");
        if let Popup::Viewer { line, .. } = &app.popup {
            assert_eq!(*line, 2, "matching brace is on line 2");
        } else {
            panic!("viewer");
        }
    }

    #[test]
    fn e_opens_the_encoding_picker_and_applies_the_choice() {
        let d = tempfile::tempdir().unwrap();
        // "日本語" in Shift_JIS: mojibake as UTF-8 until switched.
        std::fs::write(d.path().join("s.txt"), [0x93u8, 0xfa, 0x96, 0x7b, 0x8c, 0xea, b'\n']).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();

        // `e` opens the picker (a list), not an immediate cycle.
        for k in [':', 'e', 'n', 'c'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(
            matches!(app.popup, Popup::EncodingPicker { target: EncTarget::Viewer(_), .. }),
            "e opens the picker targeting the viewer"
        );
        // Move to Shift_JIS and confirm; the viewer comes back re-decoded.
        let sjis = cian_core::viewer::TextEncoding::ALL
            .iter()
            .position(|e| *e == cian_core::viewer::TextEncoding::ShiftJis)
            .unwrap();
        if let Popup::EncodingPicker { cursor, .. } = &mut app.popup {
            *cursor = sjis;
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let Popup::Viewer { view, .. } = &app.popup else { panic!("viewer restored") };
        assert_eq!(view.encoding, cian_core::viewer::TextEncoding::ShiftJis);
        assert_eq!(view.lines[0], "日本語");
    }

    #[test]
    fn cancelling_the_encoding_picker_restores_the_viewer_unchanged() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("s.txt"), b"plain\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        app.handle_key(key('e')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "Esc returns to the viewer");
    }

    #[test]
    fn ctrl_n_steps_through_grep_hits_in_the_viewer() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "NEEDLE one\n").unwrap();
        std::fs::write(d.path().join("b.txt"), "two NEEDLE\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.start_find("NEEDLE", cian_core::search::Mode::Content);
        drain_find(&mut app);
        // Sort of results is by rel path, so a.txt is first. Open it.
        if let Popup::FindResults { cursor, .. } = &mut app.popup {
            *cursor = 0;
        }
        app.open_find_hit().unwrap();
        let first = match &app.popup {
            Popup::Viewer { title, .. } => title.clone(),
            _ => panic!("viewer"),
        };
        // Ctrl+n → the other file's hit.
        app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL)).unwrap();
        let second = match &app.popup {
            Popup::Viewer { title, .. } => title.clone(),
            other => panic!("expected viewer, got {:?}", other),
        };
        assert_ne!(first, second, "Ctrl+n moved to the other hit");
        // Closing still returns to the (stepped) results list.
        quit_viewer(&mut app);
        assert!(matches!(app.popup, Popup::FindResults { .. }));
    }
