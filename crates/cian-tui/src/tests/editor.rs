//! エディタの編集（vim の演算子・挿入・取り消し・保存）の試験。

use super::*;

    /// Notepad style: a file opens already taking text, and every letter is a
    /// letter — `j` types a j, `:` types a colon. Vim style is untouched.
    #[test]
    fn notepad_style_types_where_vim_style_navigates() {
        // Vim, the default: `j` moves down and `:` opens the command line.
        let (_d, mut app) = viewer_on("alpha\nbravo\n");
        assert_eq!(app.edit_style, EditStyle::Vim, "vim is the default");
        assert!(matches!(app.popup, Popup::Viewer { editing: false, .. }), "opens reading");
        app.handle_key(key('j')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { line: 1, .. }), "j moved down");
        assert_eq!(viewer_lines(&app), vec!["alpha".to_string(), "bravo".into()], "and typed nothing");

        // Notepad: the same keys are text.
        let (_d, mut app) = viewer_on("alpha\nbravo\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "opens taking text");
        for c in "j:x".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert_eq!(
            viewer_lines(&app).first().map(String::as_str),
            Some("j:xalpha"),
            "every one of them was a character: {:?}",
            viewer_lines(&app),
        );
        assert!(
            matches!(&app.popup, Popup::Viewer { sub_input: None, .. }),
            "and no command line opened",
        );
    }

    /// Shift and an arrow select; the same arrow without it lets go. Typing
    /// over the selection replaces it — and leaves the clipboard alone, which
    /// is what separates replacing from cutting.
    #[test]
    fn notepad_style_selects_with_shift_and_types_over_the_selection() {
        let (_d, mut app) = viewer_on("alpha bravo\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();
        app.yank = Some("something copied earlier".into());

        let shift_right = || KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT);
        for _ in 0..5 {
            app.handle_key(shift_right()).unwrap();
        }
        assert!(
            matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Char), .. }),
            "five Shift+Rights selected: {:?}",
            app.popup,
        );

        // Typing replaces what was selected.
        app.handle_key(key('X')).unwrap();
        assert_eq!(
            viewer_lines(&app).first().map(String::as_str),
            Some("X bravo"),
            "the selection was replaced: {:?}",
            viewer_lines(&app),
        );
        assert!(matches!(app.popup, Popup::Viewer { visual: None, .. }), "and the selection is over");
        assert_eq!(
            app.yank.as_deref(),
            Some("something copied earlier"),
            "typing over a selection is not a cut — the clipboard is untouched",
        );

        // A plain arrow lets go of a selection.
        app.handle_key(shift_right()).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { visual: Some(_), .. }), "selected again");
        app.handle_key(code(KeyCode::Left)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { visual: None, .. }), "and let go");
    }

    /// `T` reaches the switch from a listing — where it is bound — and the
    /// panel's own menu reaches it from inside the editor, where `T` cannot:
    /// there it is a vi motion in one grammar and a character in the other.
    ///
    /// The hint bar had been advertising `T` on the editor's rows, which is a
    /// key that does nothing there.
    #[test]
    fn the_editor_grammar_is_reachable_from_where_you_are() {
        // From a listing: `T` opens the toggles, and the switch is in it.
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(key('T')).unwrap();
        assert!(matches!(app.popup, Popup::Toggles { .. }), "T opened the toggles");
        let row = app
            .toggle_rows()
            .into_iter()
            .position(|(id, ..)| id == crate::toggles::ToggleId::EditStyle)
            .expect("the switch is a row");
        app.popup = Popup::Toggles { cursor: row };
        app.toggles_apply();
        assert_eq!(app.edit_style, EditStyle::Notepad, "and flipped it");

        // From inside the editor: `T` is not the way, so the panel's menu is.
        let (_d, mut app) = viewer_on("alpha\n");
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        let Popup::ContextMenu { items, .. } = &app.popup else {
            panic!("Shift+Enter opens the panel's menu, got {:?}", app.popup)
        };
        assert!(
            items.contains(&MenuItem::ViewerEditStyle),
            "and the switch is in it: {items:?}",
        );

        // And `:notepad` / `:vim` name it for anyone who would rather type.
        let (_d, mut app) = viewer_on("alpha\n");
        run_cmd(&mut app, "notepad");
        assert_eq!(app.edit_style, EditStyle::Notepad);
        // `:vim` is taken — it opens the external editor — so the way back by
        // command is spelled out.
        run_cmd(&mut app, "editstyle vim");
        assert_eq!(app.edit_style, EditStyle::Vim);

        // No hint offers a key that does not work where it is shown.
        let (_d, app) = viewer_on("alpha\n");
        let keys: Vec<&str> = key_hints(&app).into_iter().map(|(k, _)| k).collect();
        assert!(!keys.contains(&"T"), "T is not the editor's key: {keys:?}");
    }

    /// Ctrl+Z and Ctrl+Y walk notepad's history.
    ///
    /// The keys were always wired; what was missing was anything to walk. vim
    /// takes one snapshot when insert is entered, and notepad never enters
    /// insert — it is always in it — so nothing was ever remembered and Ctrl+Z
    /// had nowhere to go. A run of typing is one step; a line break is its own.
    #[test]
    fn notepad_style_can_undo_and_redo_what_was_typed() {
        let (_d, mut app) = viewer_on("alpha\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();
        let undo = || KeyEvent::new(KeyCode::Char('z'), KeyModifiers::CONTROL);
        let redo = || KeyEvent::new(KeyCode::Char('y'), KeyModifiers::CONTROL);

        for c in "abc".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert_eq!(viewer_lines(&app).first().map(String::as_str), Some("abcalpha"));

        // One press takes the whole run, not one character of it.
        app.handle_key(undo()).unwrap();
        assert_eq!(
            viewer_lines(&app).first().map(String::as_str),
            Some("alpha"),
            "the run came back as a unit: {:?}",
            viewer_lines(&app),
        );
        app.handle_key(redo()).unwrap();
        assert_eq!(viewer_lines(&app).first().map(String::as_str), Some("abcalpha"), "and went again");

        // A line break ends the run, so it is its own step.
        app.handle_key(code(KeyCode::Enter)).unwrap();
        for c in "xy".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert_eq!(viewer_lines(&app).len(), 2, "the line was split in two");
        app.handle_key(undo()).unwrap();
        app.handle_key(undo()).unwrap();
        assert_eq!(
            viewer_lines(&app).first().map(String::as_str),
            Some("abcalpha"),
            "two presses: the typing, then the break: {:?}",
            viewer_lines(&app),
        );

        // Select-and-type is one step, not two — the delete and the character
        // that replaced it come back together.
        let (_d, mut app) = viewer_on("alpha\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();
        for _ in 0..5 {
            app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT)).unwrap();
        }
        app.handle_key(key('Z')).unwrap();
        assert_eq!(viewer_lines(&app).first().map(String::as_str), Some("Z"));
        app.handle_key(undo()).unwrap();
        assert_eq!(
            viewer_lines(&app).first().map(String::as_str),
            Some("alpha"),
            "one press put it all back: {:?}",
            viewer_lines(&app),
        );
    }

    /// Three Escs close the file in notepad style, as they do everywhere else.
    /// The count was armed on "not editing", and notepad is always editing — so
    /// that grammar had no way out by keyboard at all.
    #[test]
    fn notepad_style_keeps_the_three_escape_way_out() {
        let (_d, mut app) = viewer_on("alpha\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();

        // A press that clears a selection did something, so it does not count.
        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT)).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { visual: None, .. }), "cleared");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "and kept the file");

        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "one is not enough");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "nor two");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(!matches!(app.popup, Popup::Viewer { .. }), "three closed it");
    }

    /// Alt and Shift and an arrow select a rectangle, where VS Code and
    /// Notepad++ put column select. It keeps vi's reckoning — what matters is
    /// that the highlight, the copy and the cut agree, and all three already
    /// read a rectangle the same way.
    #[test]
    fn notepad_style_selects_a_rectangle_with_alt_shift() {
        let (_d, mut app) = viewer_on("abcdef\nghijkl\nmnopqr\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();
        let alt_shift = |c| KeyEvent::new(c, KeyModifiers::ALT | KeyModifiers::SHIFT);

        app.handle_key(alt_shift(KeyCode::Right)).unwrap();
        assert!(
            matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Block), .. }),
            "a rectangle, not a run: {:?}",
            app.popup,
        );
        app.handle_key(alt_shift(KeyCode::Down)).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(app.yank.as_deref(), Some("ab\ngh"), "two columns of two rows");

        // Shift alone goes back to a character run rather than extending the
        // rectangle — the anchor is re-planted where the caret is.
        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT)).unwrap();
        assert!(
            matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Char), .. }),
            "back to a run: {:?}",
            app.popup,
        );
    }

    /// Copy, cut and the highlight agree with the delete about where a notepad
    /// selection stops.
    ///
    /// vi's caret sits on a character and takes it; a notepad caret sits
    /// between two and stops short. Every reader of a selection had vi's
    /// reckoning built in, so Ctrl+C took one character more than was lit up
    /// and Ctrl+X removed one more than it had copied.
    #[test]
    fn a_notepad_selection_ends_where_it_looks_like_it_ends() {
        let sel5 = |app: &mut App| {
            for _ in 0..5 {
                app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT)).unwrap();
            }
        };

        // Copy takes exactly the five characters selected.
        let (_d, mut app) = viewer_on("alpha bravo\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();
        sel5(&mut app);
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(app.yank.as_deref(), Some("alpha"), "not \"alpha \"");

        // Cut removes exactly what it copied.
        let (_d, mut app) = viewer_on("alpha bravo\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();
        sel5(&mut app);
        app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(app.yank.as_deref(), Some("alpha"), "took five");
        assert_eq!(
            viewer_lines(&app).first().map(String::as_str),
            Some(" bravo"),
            "and left the space: {:?}",
            viewer_lines(&app),
        );

        // Vim style is untouched: its selection includes the character under
        // the cursor, which is what `v` has always meant.
        let (_d, mut app) = viewer_on("alpha bravo\n");
        app.handle_key(key('v')).unwrap();
        for _ in 0..4 {
            app.handle_key(key('l')).unwrap();
        }
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(app.yank.as_deref(), Some("alpha"), "vim's v then 4l is still five");
    }

    /// Esc has no mode to leave here, so it drops the selection first. With
    /// nothing selected it counts toward the way out — and that way out is
    /// `:q!`, unsaved edits and all, exactly as it is in vim style. Pinned
    /// because it loses work: three deliberate presses, no question asked.
    #[test]
    fn notepad_style_esc_clears_then_counts_toward_the_way_out() {
        let (_d, mut app) = viewer_on("alpha\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();

        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { visual: Some(_), .. }));
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { visual: None, .. }), "Esc dropped the selection");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "and kept the file open");

        // With unsaved work in it the third press asks rather than going.
        // Three presses show intent; they do not show intent to lose anything,
        // and a hand pressing Esc repeatedly is usually the least sure one.
        app.handle_key(key('z')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "edited");
        for _ in 0..2 {
            app.handle_key(code(KeyCode::Esc)).unwrap();
            assert!(matches!(app.popup, Popup::Viewer { .. }), "not yet");
        }
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(
            matches!(app.popup, Popup::ConfirmClose { target: CloseTarget::ViewerFile }),
            "the third asked, got {:?}",
            app.popup,
        );
        // And backing out returns the file with its edits, rather than nothing.
        app.handle_key(key('n')).unwrap();
        match &app.popup {
            Popup::Viewer { dirty, .. } => assert!(*dirty, "the edits came back"),
            other => panic!("the panel should be back, got {other:?}"),
        }
        // Saying yes goes through with it.
        for _ in 0..3 {
            app.handle_key(code(KeyCode::Esc)).unwrap();
        }
        app.handle_key(key('y')).unwrap();
        assert!(!matches!(app.popup, Popup::Viewer { .. }), "closed on yes");
    }

    /// A clean file is not asked about: three presses and it goes. A question
    /// with one answer is not worth asking.
    #[test]
    fn three_escapes_do_not_ask_about_a_file_with_nothing_to_lose() {
        let (_d, mut app) = viewer_on("alpha\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();
        for _ in 0..3 {
            app.handle_key(code(KeyCode::Esc)).unwrap();
        }
        assert!(!matches!(app.popup, Popup::Viewer { .. }), "it just closed");
        assert!(!matches!(app.popup, Popup::ConfirmClose { .. }), "with nothing asked");
    }

    /// The switch is in the toggles menu, it flips a file already open, and the
    /// badge says which grammar is on.
    #[test]
    fn the_toggles_menu_switches_the_editor_grammar() {
        let (_d, mut app) = viewer_on("alpha\n");
        assert!(matches!(app.popup, Popup::Viewer { editing: false, .. }), "vim opens reading");
        let row = app
            .toggle_rows()
            .into_iter()
            .position(|(id, ..)| id == crate::toggles::ToggleId::EditStyle)
            .expect("the switch is in the menu");

        // Flipping it reaches the file that is already open.
        app.popup = Popup::Toggles { cursor: row };
        app.toggles_apply();
        assert_eq!(app.edit_style, EditStyle::Notepad);
        app.restore_viewer();
        app.popup = Popup::None;
        let (_d2, mut app2) = viewer_on("alpha\n");
        app2.edit_style = EditStyle::Notepad;
        app2.sync_edit_style();
        assert!(matches!(app2.popup, Popup::Viewer { editing: true, .. }), "notepad takes text");
        let screen = render(&mut app2, 100, 30).join("\n");
        assert!(screen.contains("NOTEPAD"), "the badge names the grammar:\n{screen}");
    }

    /// Ctrl+X cuts. It used to cut *and type a `d`*.
    ///
    /// The cut is implemented by handing the delete operator a `d`, and it was
    /// handing it in at the top of the dispatcher — past the layer that gives
    /// every key to the editor while it is taking text. So in insert mode the
    /// synthetic key came back round as input: the copy happened, the delete
    /// never did, and the file grew a letter nobody typed.
    #[test]
    fn ctrl_x_while_editing_cuts_rather_than_typing_a_d() {
        let (_d, mut app) = viewer_on("alpha\nbravo\ncharlie\n");
        app.handle_key(key('i')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "in the editor");
        app.handle_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL)).unwrap();
        let lines = viewer_lines(&app);
        assert!(
            !lines.iter().any(|l| l.contains('d')),
            "no stray `d` was typed into the file: {lines:?}",
        );
        assert_eq!(lines.first().map(String::as_str), Some("bravo"), "the line was cut: {lines:?}");
        assert_eq!(app.yank.as_deref(), Some("alpha\n"), "and it went to the clipboard");
    }

    /// A paste belongs to the prompt on top, not to the file underneath.
    #[test]
    fn a_paste_goes_to_the_prompt_over_the_file_not_into_it() {
        // The `:` command line: Ctrl+V used to reach the file behind it.
        let (_d, mut app) = viewer_on("alpha\nbravo\n");
        let before = viewer_lines(&app);
        app.handle_key(key(':')).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { sub_input: Some(_), .. }));
        app.handle_key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(viewer_lines(&app), before, "the file was not edited behind the prompt");
        assert!(
            matches!(&app.popup, Popup::Viewer { sub_input: Some(_), .. }),
            "and the prompt is still open",
        );

        // The replace bar: a terminal paste used to land in the file as a
        // line-wise `p`. It goes into whichever field the caret is in.
        let (_d, mut app) = viewer_on("alpha\nbravo\n");
        let before = viewer_lines(&app);
        app.start_replace_bar();
        app.insert_into_active_text("needle");
        match &app.popup {
            Popup::Viewer { replace: Some(r), .. } => {
                assert_eq!(r.find, "needle", "into the find field");
                assert!(r.with.is_empty());
            }
            other => panic!("the replace bar should be open, got {other:?}"),
        }
        assert_eq!(viewer_lines(&app), before, "and the file is untouched");
    }

    /// An F-key is not text in any mode, and neither editor handles one — so
    /// the editor no longer swallows them. F2 walked the open files until you
    /// pressed `i`, and then it did nothing, silently.
    #[test]
    fn f_keys_still_work_while_editing() {
        let (_d, mut app) = viewer_on("alpha\n");
        app.handle_key(key('i')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }));
        let zoomed = app.zoomed;
        app.handle_key(code(KeyCode::F(12))).unwrap();
        assert_ne!(app.zoomed, zoomed, "F12 reached the window from inside the editor");
        // And nothing was typed into the file by the F-key going past.
        assert_eq!(viewer_lines(&app), vec!["alpha".to_string()], "the file is untouched");
    }

    /// In the editor, `:` is a colon. It opened the command line instead —
    /// the binding sat ahead of the editor's own key handling, so a YAML key
    /// or a `foo::bar` could not be typed at all.
    /// `jj` leaves insert mode and takes both j's with it — in all three of
    /// the shapes a Japanese keyboard can produce.
    #[test]
    fn jj_leaves_insert_mode_and_removes_itself() {
        for pair in crate::viewer::JJ_ESCAPES {
            let (_d, mut app) = viewer_on("one\n");
            app.handle_key(key('i')).unwrap();
            assert!(
                matches!(app.popup, Popup::Viewer { editing: true, .. }),
                "{pair}: in the editor"
            );
            for c in pair.chars() {
                app.handle_key(key(c)).unwrap();
            }
            assert!(
                matches!(app.popup, Popup::Viewer { editing: false, .. }),
                "{pair}: left insert mode"
            );
            let body = match &app.popup {
                Popup::Viewer { view, .. } => view.lines.join("\n"),
                _ => panic!("no viewer"),
            };
            assert_eq!(body, "one", "{pair}: neither character was left behind");
        }
    }

    #[test]
    fn zq_closes_without_saving() {
        let (_d, mut app) = viewer_on("one\n");
        app.handle_key(key('i')).unwrap();
        app.handle_key(key('x')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "unsaved");
        app.handle_key(key('Z')).unwrap();
        app.handle_key(key('Q')).unwrap();
        assert!(!matches!(app.popup, Popup::Viewer { .. }), "gone, unsaved work and all");
    }

    /// **A save must not write over somebody else's writing.**
    ///
    /// Two people on one file over a shared drive: both open it, both save,
    /// and the second used to erase the first without a word. `:w` refuses
    /// when the file moved underneath; `:w!` is how to mean it anyway.
    #[test]
    fn saving_refuses_a_file_that_changed_underneath() {
        let (d, mut app) = viewer_on("one\n");
        let path = match &app.popup {
            Popup::Viewer { path, .. } => path.clone(),
            _ => panic!("no viewer"),
        };
        // Somebody else writes to it, far enough back in time to be seen.
        std::fs::write(&path, "theirs, longer\n").unwrap();
        let old = std::fs::metadata(&path).unwrap().modified().unwrap()
            - std::time::Duration::from_secs(120);
        std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_modified(old).unwrap();

        app.handle_key(key('i')).unwrap();
        app.handle_key(key('X')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.save_viewer_file();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "theirs, longer\n",
            "it did not write"
        );
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains(":w!"), "and it said how to mean it: {said}");

        // …and `:w!` does write.
        app.save_viewer_file_forced(true);
        assert!(
            std::fs::read_to_string(&path).unwrap().starts_with('X'),
            "the bang wrote it"
        );
        drop(d);
    }

    #[test]
    fn colon_types_a_colon_while_editing() {
        let (_d, mut app) = viewer_on("one\n");
        // From READ mode it still opens the command line.
        app.handle_key(key(':')).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { sub_input: Some(_), .. }));
        app.handle_key(code(KeyCode::Esc)).unwrap();

        app.handle_key(key('i')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "in the editor");
        for c in "a:b".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert!(
            matches!(&app.popup, Popup::Viewer { sub_input: None, .. }),
            "no command line opened",
        );
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "still editing");
        let body = match &app.popup {
            Popup::Viewer { view, .. } => view.lines.join("\n"),
            _ => panic!("no viewer"),
        };
        assert!(body.starts_with("a:bone"), "the colon was typed: {body:?}");

        // Esc, and the command line is back.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.handle_key(key(':')).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { sub_input: Some(_), .. }));
    }

    /// `:` opens replace in the viewer; a plain command replaces everything
    /// at once, and `u` takes the whole thing back as one step.
    #[test]
    fn viewer_replace_all_is_one_undo_step() {
        let (_d, mut app) = viewer_on("alpha bravo\nbravo charlie\nbravo\n");
        app.handle_key(key(':')).unwrap();
        // The prompt opens empty — the word commands share it, and none of
        // them should start by deleting a seeded `s/`.
        assert!(matches!(&app.popup, Popup::Viewer { sub_input: Some(s), .. } if s.is_empty()));
        for c in "s/bravo/BRAVO/g".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["alpha BRAVO", "BRAVO charlie", "BRAVO"]);
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains('3'), "reports the count: {msg}");

        app.handle_key(key('u')).unwrap();
        assert_eq!(
            viewer_lines(&app),
            ["alpha bravo", "bravo charlie", "bravo"],
            "one undo takes back the whole replace"
        );
    }

    /// The `c` flag walks the hits: y replaces, n skips, and the walk reports
    /// both tallies at the end.
    #[test]
    fn viewer_replace_can_confirm_each_one() {
        let (_d, mut app) = viewer_on("x one\nx two\nx three\n");
        app.handle_key(key(':')).unwrap();
        for c in "s/x/Y/c".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { sub_walk: Some(_), .. }), "walk started");

        app.handle_key(key('y')).unwrap(); // line 0: replace
        app.handle_key(key('n')).unwrap(); // line 1: skip
        app.handle_key(key('y')).unwrap(); // line 2: replace → walk ends
        assert!(matches!(app.popup, Popup::Viewer { sub_walk: None, .. }), "walk finished");
        assert_eq!(viewer_lines(&app), ["Y one", "x two", "Y three"]);
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains('2') && msg.contains('1'), "reports 2 replaced, 1 skipped: {msg}");
    }

    /// A CRLF file keeps its line endings through an edit — the viewer's
    /// lines never hold the ending, so saving used to quietly rewrite every
    /// Windows file as LF. `:crlf` / `:lf` convert on purpose.
    #[test]
    fn line_endings_survive_an_edit_and_convert_on_request() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("win.txt");
        std::fs::write(&f, b"one\r\ntwo\r\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "win.txt").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);
        match &app.popup {
            Popup::Viewer { view, .. } => {
                assert_eq!(view.eol, cian_core::viewer::Eol::Crlf, "detected as CRLF");
            }
            _ => panic!("not a viewer"),
        }
        let shown = render(&mut app, 100, 30).join("\n");
        assert!(shown.contains("CRLF"), "and says so in the title: {shown}");

        // An edit and a save keep the CRLFs.
        app.handle_key(key('i')).unwrap();
        app.handle_key(key('X')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)).unwrap();
        let raw = std::fs::read(&f).unwrap();
        assert!(raw.windows(2).any(|w| w == b"\r\n"), "still CRLF after saving");
        assert_eq!(String::from_utf8_lossy(&raw), "Xone\r\ntwo\r\n");

        // `:lf` converts, deliberately.
        app.handle_key(code(KeyCode::Esc)).unwrap(); // leave insert
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("lf".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)).unwrap();
        let raw = std::fs::read(&f).unwrap();
        assert!(!raw.contains(&b'\r'), "converted to LF on request: {:?}", String::from_utf8_lossy(&raw));
    }

    /// A replace can be limited to a visual selection.
    #[test]
    fn replace_honours_a_selection() {
        let (_d, mut app) = viewer_on("a\na\na\n");
        app.handle_key(key('V')).unwrap();
        app.handle_key(key('j')).unwrap();
        app.handle_key(key(':')).unwrap();
        for c in "s/a/B/g".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["B", "B", "a"], "only the selected lines");
    }

    /// The line transforms act on the whole file, or on a v/V selection, and
    /// each lands as one undo step.
    #[test]
    fn viewer_line_transforms_work_on_file_and_selection() {
        let run = |app: &mut App, cmd: &str| {
            app.handle_key(key(':')).unwrap();
            if let Popup::Viewer { sub_input, .. } = &mut app.popup {
                *sub_input = Some(cmd.into());
            }
            app.handle_key(code(KeyCode::Enter)).unwrap();
        };

        let (_d, mut app) = viewer_on("c\na\nb\na\n");
        run(&mut app, "sort");
        assert_eq!(viewer_lines(&app), ["a", "a", "b", "c"]);
        run(&mut app, "uniq");
        assert_eq!(viewer_lines(&app), ["a", "b", "c"]);
        run(&mut app, "rsort");
        assert_eq!(viewer_lines(&app), ["c", "b", "a"]);
        // Each transform is one undo step, so this walks back to sorted.
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app), ["a", "b", "c"]);

        // Full-width Latin and half-width kana both come out normal.
        let (_d2, mut app) = viewer_on("ＡＢＣ１２３\nｶﾞｯｺｳ\n");
        run(&mut app, "han");
        assert_eq!(viewer_lines(&app), ["ABC123", "ガッコウ"]);

        // A selection limits it: sort only the middle two lines.
        let (_d3, mut app) = viewer_on("z\nd\nc\na\n");
        if let Popup::Viewer { line, .. } = &mut app.popup {
            *line = 1;
        }
        app.handle_key(key('V')).unwrap();
        app.handle_key(key('j')).unwrap();
        run(&mut app, "sort");
        assert_eq!(viewer_lines(&app), ["z", "c", "d", "a"], "only the selected pair moved");
    }

    /// Editing and saving must hand the file back the way it came: same tabs,
    /// same byte-order mark. Both were being spent silently — a Makefile came
    /// out indented with spaces, and a UTF-8-BOM file came out without one,
    /// which is precisely what `:nobom` is a deliberate command for.
    #[test]
    fn saving_keeps_the_tabs_and_the_bom_the_file_arrived_with() {
        let d = tempfile::tempdir().unwrap();
        let mk = d.path().join("Makefile");
        let bom = d.path().join("bom.txt");
        std::fs::write(&mk, b"all:\n\techo one\n\techo two\n").unwrap();
        std::fs::write(&bom, [&[0xEF, 0xBB, 0xBF][..], b"alpha\nbeta\n"].concat()).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let open = |app: &mut App, name: &str| {
            app.active_pane_mut().unwrap().cursor =
                app.active_pane().unwrap().entries.iter().position(|e| e.name == name).unwrap();
            app.handle_key(code(KeyCode::F(3))).unwrap();
            let _ = render(app, 100, 30);
        };

        open(&mut app, "Makefile");
        assert_eq!(viewer_lines(&app)[1], "\techo one", "the buffer holds the real tab");
        // A tab is still drawn four columns wide — the fix is about what is
        // written, not about how it looks. With the marks on (the default) the
        // first of those columns says what it is.
        let screen = render(&mut app, 100, 30).join("\n");
        assert!(screen.contains("→   echo one↓"), "the tab and the line ending are marked: {screen}");
        app.show_ws = false;
        let plain = render(&mut app, 100, 30).join("\n");
        assert!(plain.contains("    echo one"), "and plain with the marks off");
        app.show_ws = true;

        // A tab is one buffer character but four drawn columns, so a click has
        // to be walked back through the same expansion: anywhere in the tab is
        // the tab, and the column after it is the first letter.
        let b = app.viewer_rect;
        let g = app.viewer_gutter;
        let click = |app: &mut App, dx: u16| {
            app.handle_mouse(crossterm::event::MouseEvent {
                kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: b.x + g + dx,
                row: b.y + 1,
                modifiers: KeyModifiers::NONE,
            });
            match &app.popup {
                Popup::Viewer { col, .. } => *col,
                other => panic!("not a viewer: {other:?}"),
            }
        };
        assert_eq!(click(&mut app, 0), 0, "the start of the tab");
        assert_eq!(click(&mut app, 3), 0, "still inside the tab");
        assert_eq!(click(&mut app, 4), 1, "the e of echo");
        assert_eq!(click(&mut app, 6), 3, "three characters in");

        // Make an edit somewhere else entirely, then save.
        if let Popup::Viewer { line, .. } = &mut app.popup {
            *line = 0;
        }
        app.handle_key(key('o')).unwrap(); // opens a line, entering insert
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)).unwrap();
        let out = std::fs::read(&mk).unwrap();
        assert!(app.message.as_deref().unwrap_or("").starts_with("saved"), "{:?}", app.message);
        assert!(
            out.windows(9).any(|w| w == b"\techo one"),
            "the recipe lines still start with a tab: {:?}",
            String::from_utf8_lossy(&out),
        );
        quit_viewer(&mut app);

        open(&mut app, "bom.txt");
        assert_eq!(viewer_lines(&app), ["alpha", "beta"], "the BOM is not part of the text");
        app.handle_key(key('o')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(
            &std::fs::read(&bom).unwrap()[..3],
            &[0xEF, 0xBB, 0xBF],
            "the byte-order mark came back",
        );
    }

    /// F3 with several files marked opens them all: having marked them is how
    /// you say "these ones", and opening the first while forgetting the rest
    /// answers a question nobody asked.
    #[test]
    fn f3_on_marked_files_opens_them_as_tabs() {
        let d = tempfile::tempdir().unwrap();
        for (n, body) in [("a.txt", "AAA\n"), ("b.txt", "BBB\n"), ("c.txt", "CCC\n")] {
            std::fs::write(d.path().join(n), body).unwrap();
        }
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let mark = |app: &mut App, name: &str| {
            let path = app
                .active_pane()
                .unwrap()
                .entries
                .iter()
                .find(|e| e.name == name)
                .unwrap()
                .path
                .clone();
            app.active_pane_mut().unwrap().marks.insert(path);
        };
        let shown = |app: &App| match &app.popup {
            Popup::Viewer { view, .. } => view.lines.join("\n"),
            other => panic!("not a viewer: {other:?}"),
        };

        for n in ["a.txt", "b.txt", "c.txt"] {
            mark(&mut app, n);
        }
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert_eq!(app.viewer_tab_count(), 3, "one tab per marked file");
        assert_eq!(shown(&app), "AAA", "the first is on screen");

        // F2 walks them, and wraps.
        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert_eq!(shown(&app), "BBB");
        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert_eq!(shown(&app), "CCC");
        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert_eq!(shown(&app), "AAA", "wrapped round");
        app.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(shown(&app), "CCC", "and back the other way");

        // Each tab keeps its own place in its own file.
        if let Popup::Viewer { line, .. } = &mut app.popup {
            *line = 0;
        }
        app.handle_key(code(KeyCode::F(2))).unwrap(); // to a.txt
        app.handle_key(key('i')).unwrap();
        app.handle_key(key('X')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(shown(&app), "XAAA", "edited");
        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert_eq!(shown(&app), "BBB", "the other tab is untouched");
        app.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(shown(&app), "XAAA", "and the edit is still there on return");

        // Esc closes this file; the rest stay open. Only the last one closes
        // the viewer. (The edited tab needs its discard key.)
        quit_viewer_discarding(&mut app);
        assert_eq!(app.viewer_tab_count(), 2, "one closed, two left");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "still viewing");
        quit_viewer(&mut app);
        quit_viewer(&mut app);
        assert!(matches!(app.popup, Popup::None), "the last one closes it");
        assert_eq!(app.viewer_tab_count(), 0);
    }

    /// Paste goes where vi puts it: `p` after, `P` before, whole lines when
    /// whole lines were copied.
    #[test]
    fn p_and_shift_p_paste_after_and_before() {
        let (_d, mut app) = viewer_on("one\ntwo\nthree\n");
        let lines = |app: &App| viewer_lines(app);

        // Line-wise: `V` then `y` copies a whole line, `p` puts it below.
        app.handle_key(KeyEvent::new(KeyCode::Char('V'), KeyModifiers::SHIFT)).unwrap();
        app.handle_key(key('y')).unwrap();
        // Kept inside cian as well as on the system clipboard: a machine
        // reached over SSH often has neither a clipboard service nor a need
        // for one, and copy-and-paste within a file must work there.
        assert_eq!(app.yank.as_deref(), Some("one\n"), "the yank carries its newline");
        app.handle_key(key('p')).unwrap();
        assert_eq!(lines(&app), ["one", "one", "two", "three"], "below the cursor");
        app.handle_key(key('u')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('P'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(lines(&app), ["one", "one", "two", "three"], "above it, same result at line 0");

        // Character-wise: `p` lands after the character under the cursor.
        let (_d2, mut app) = viewer_on("abc\n");
        app.handle_key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE)).unwrap();
        app.handle_key(key('y')).unwrap(); // copies "a"
        app.handle_key(key('p')).unwrap();
        assert_eq!(lines(&app), ["aabc"], "after the cursor");
        app.handle_key(key('u')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('P'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(lines(&app), ["aabc"], "before it, same result at column 0");
    }

    /// F3 inside a zip opens the member; saving puts it back into the zip
    /// rather than leaving the work in a temp file nobody will look at again.
    #[test]
    fn editing_a_zip_member_writes_it_back_into_the_zip() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("stage");
        std::fs::create_dir_all(src.join("conf")).unwrap();
        std::fs::write(src.join("conf").join("app.ini"), "[main]\nlevel=INFO\n").unwrap();
        let zip = d.path().join("bundle.zip");
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut sink = |_: &cian_core::progress::Progress| {};
        let mut ctl = cian_core::progress::Ctl { cancel: &cancel, on_progress: &mut sink };
        let r = cian_core::archive::create_zip(
            &[src.join("conf")],
            &zip,
            None,
            &mut ctl,
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);

        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.enter_archive(zip.clone(), String::new());
        // Into conf/, then onto the member.
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name.starts_with("conf")).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "app.ini").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the member opened: {:?}", app.popup);

        // Edit it and save.
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("s/INFO/DEBUG/".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("w".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(
            app.message.as_deref().unwrap_or("").contains("bundle.zip"),
            "it says where it went: {:?}",
            app.message,
        );

        // The archive itself now holds the edit.
        let out = d.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        let mut sink = |_: &cian_core::progress::Progress| {};
        let mut ctl = cian_core::progress::Ctl { cancel: &cancel, on_progress: &mut sink };
        let r = cian_core::archive::extract(
            &zip,
            &["conf/app.ini".to_string()],
            &out,
            None,
            "",
            &mut ctl,
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let back = std::fs::read_to_string(out.join("conf").join("app.ini")).unwrap();
        assert!(back.contains("level=DEBUG"), "the zip has the edit: {back:?}");
        assert!(back.contains("[main]"), "and the rest of the file");
    }

    /// "Select all" means the listing in a pane and the file in the viewer —
    /// one idea, and which of the two is simply which is in front of you.
    #[test]
    fn select_all_means_this_directory_or_this_file() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt", "c.txt"]);
        app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)).unwrap();
        let p = app.active_pane().unwrap();
        assert_eq!(p.marks.len(), 3, "everything here");
        assert!(
            !p.marks.iter().any(|m| m.ends_with("..")),
            "but not the parent, which is not a file to operate on",
        );

        // In the viewer it is a line-wise selection of the whole buffer, so
        // `y` copies the file and Esc clears it — the ordinary visual keys.
        let (_d2, mut app) = viewer_on("one\ntwo\nthree\n");
        app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)).unwrap();
        match &app.popup {
            Popup::Viewer { visual: Some(ViewVisual::Line), anchor, line, .. } => {
                assert_eq!(*anchor, (0, 0));
                assert_eq!(*line, 2, "down to the last line");
            }
            other => panic!("expected a whole-file selection, got {other:?}"),
        }
        app.handle_key(key('y')).unwrap();
        assert_eq!(app.yank.as_deref(), Some("one\ntwo\nthree\n"), "and y takes the lot");

        // Reachable without Ctrl, which this terminal does not deliver.
        let (_d3, mut app) = app_with_keymaps(&["a.txt"], vec![("alt+a", "mark_all".into())]);
        app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::ALT)).unwrap();
        assert_eq!(app.active_pane().unwrap().marks.len(), 1);
    }

    /// `=` compares the two halves in place: the marks appear on the real
    /// lines, both files stay editable, and the comparison follows the edit.
    #[test]
    fn a_split_can_be_compared_while_both_halves_stay_editable() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "same\nold\ngone\ntail\n").unwrap();
        std::fs::write(d.path().join("b.txt"), "same\nnew\ntail\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        for n in ["a.txt", "b.txt"] {
            let path = app.active_pane().unwrap().entries.iter().find(|e| e.name == n).unwrap().path.clone();
            app.active_pane_mut().unwrap().marks.insert(path);
        }
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 160, 30);

        // Without a split it says what to do rather than doing nothing.
        app.handle_key(key('=')).unwrap();
        assert!(app.viewer_diff.is_none());
        assert!(app.message.as_deref().unwrap_or("").contains("F8"));

        app.handle_key(KeyEvent::new(KeyCode::F(8), KeyModifiers::SHIFT)).unwrap();
        let _ = render(&mut app, 160, 30);
        app.handle_key(key('=')).unwrap();
        let marks = |app: &App| app.viewer_diff.as_deref().unwrap().mine.clone();
        use cian_core::diff::Mark;
        assert_eq!(
            marks(&app),
            vec![Mark::Same, Mark::Changed, Mark::Only, Mark::Same],
            "one mark per real line — nothing inserted to line the two up",
        );

        // `]c` / `[c` step the differences — vimdiff's own keys. Tab used to
        // do the forward half and belongs to the window now.
        let at = |app: &App| match &app.popup {
            Popup::Viewer { line, .. } => *line,
            other => panic!("not a viewer: {other:?}"),
        };
        app.handle_key(key(']')).unwrap();
        app.handle_key(key('c')).unwrap();
        assert_eq!(at(&app), 1, "the changed line");
        app.handle_key(key(']')).unwrap();
        app.handle_key(key('c')).unwrap();
        assert_eq!(at(&app), 2, "the one only this side has");
        app.handle_key(key('[')).unwrap();
        app.handle_key(key('c')).unwrap();
        assert_eq!(at(&app), 1, "and back");

        // Editing one half is allowed, and the comparison follows it: making
        // the changed line match makes the difference go away.
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("s/old/new/".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["same", "new", "gone", "tail"], "edited in place");
        let _ = render(&mut app, 160, 30);
        assert_eq!(marks(&app)[1], Mark::Same, "the edit closed the difference");

        // `=` again stops.
        app.handle_key(key('=')).unwrap();
        assert!(app.viewer_diff.is_none());

        // A key that refuses has to refuse every time, not only the first —
        // the reply is about the keystroke, not about the words changing.
        app.handle_key(KeyEvent::new(KeyCode::F(10), KeyModifiers::SHIFT)).unwrap();
        for _ in 0..3 {
            app.handle_key(key('=')).unwrap();
            assert!(app.message_fresh, "said so again");
            assert!(app.message.as_deref().unwrap_or("").contains("F8"));
            app.handle_key(code(KeyCode::Down)).unwrap();
            assert!(!app.message_fresh, "and stood down for the next key");
        }
    }

    /// `?` in the viewer answers "what can I do here", not "what can cian do".
    #[test]
    fn question_mark_lists_only_the_editor_panels_keys() {
        let (_d, mut app) = viewer_on("hello\n");
        app.handle_key(key('?')).unwrap();
        let Popup::Report { lines, .. } = &app.popup else { panic!("no help: {:?}", app.popup) };
        let text = lines.join("\n");
        assert!(
            text.contains("text editor panel") || text.contains("テキストエディタパネル"),
            "it names the panel, not the key that used to open it:\n{text}",
        );
        assert!(!text.contains("(F3)"), "and does not put F3 in its name:\n{text}");
        // Things the viewer cannot do are not in it.
        for absent in ["Rename", "SSH", "trash"] {
            assert!(!text.contains(absent), "{absent:?} does not belong here:\n{text}");
        }
        // The keys it *does* have are, grouped by what you are doing.
        for present in ["Move", "Edit", "gg", "zz", "*", ">>", ":wq"] {
            assert!(text.contains(present), "{present:?} is missing:\n{text}");
        }
        // It scrolls — it is far taller than a dialog.
        app.handle_key(key('j')).unwrap();
        let Popup::Report { scroll, .. } = &app.popup else { panic!("gone") };
        assert_eq!(*scroll, 1);
        // …and it goes back to the file.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "back to the file");
    }

    /// Two files side by side, on the keys the shell panel already uses.
    #[test]
    fn the_viewer_splits_and_puts_itself_back_together() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "AAA\n").unwrap();
        std::fs::write(d.path().join("b.txt"), "BBB\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        for n in ["a.txt", "b.txt"] {
            let path = app.active_pane().unwrap().entries.iter().find(|e| e.name == n).unwrap().path.clone();
            app.active_pane_mut().unwrap().marks.insert(path);
        }
        // Open them, then give the panel the window: this is about how a
        // split is laid out across it.
        app.handle_key(code(KeyCode::Enter)).unwrap();
        app.handle_key(code(KeyCode::F(12))).unwrap();
        let shown = |app: &App| match &app.popup {
            Popup::Viewer { view, .. } => view.lines.join("\n"),
            other => panic!("not a viewer: {other:?}"),
        };
        let other = |app: &App| match app.viewer_split.as_deref() {
            Some(Popup::Viewer { view, .. }) => view.lines.join("\n"),
            _ => panic!("not split"),
        };

        // Shift+F8 puts the next open file beside this one.
        app.handle_key(KeyEvent::new(KeyCode::F(8), KeyModifiers::SHIFT)).unwrap();
        assert!(app.viewer_split.is_some(), "split");
        assert_eq!(shown(&app), "AAA");
        assert_eq!(other(&app), "BBB");
        // …and the strip no longer holds it, since it is on screen.
        assert!(app.viewer_tabs.is_empty(), "both halves are on screen");

        // Shift+L crosses over, Shift+H comes back.
        app.handle_key(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(shown(&app), "BBB", "the keyboard is on the other half");
        app.handle_key(KeyEvent::new(KeyCode::Char('H'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(shown(&app), "AAA");

        // Both halves are drawn side by side — and crossing over moves the
        // focus, not the files: each stays on the side it was put.
        let side_of = |app: &mut App, needle: &str| -> usize {
            let rows = render(app, 160, 30);
            let row = rows.iter().find(|r| r.contains(needle)).expect("on screen");
            usize::from(row.find(needle).expect("column") >= 80)
        };
        assert_eq!(side_of(&mut app, "AAA"), 0, "AAA is on the left");
        assert_eq!(side_of(&mut app, "BBB"), 1, "BBB is on the right");
        app.handle_key(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(shown(&app), "BBB", "the keyboard crossed over");
        assert_eq!(side_of(&mut app, "AAA"), 0, "…and AAA did not move");
        assert_eq!(side_of(&mut app, "BBB"), 1, "…nor did BBB");
        app.handle_key(KeyEvent::new(KeyCode::Char('H'), KeyModifiers::SHIFT)).unwrap();

        // Shift+F10 keeps the one being read and returns the other to the strip.
        app.handle_key(KeyEvent::new(KeyCode::F(10), KeyModifiers::SHIFT)).unwrap();
        assert!(app.viewer_split.is_none(), "one file again");
        assert_eq!(shown(&app), "AAA", "the half in focus stayed");
        assert_eq!(app.viewer_tab_count(), 2, "the other went back to the tabs");
        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert_eq!(shown(&app), "BBB", "and is still reachable");
    }

    /// A terminal paste (Cmd/Ctrl+V) arrives as one event carrying the whole
    /// text. In the viewer it used to arrive nowhere at all — the paste path
    /// knew about every one-line field and not about the file — so the only
    /// way to get text in was to have the terminal type it, a frame per
    /// character. It lands as one edit, undone in one step.
    #[test]
    fn a_terminal_paste_lands_in_the_viewer_in_one_edit() {
        let (_d, mut app) = viewer_on("first\nsecond\n");
        let before = viewer_lines(&app).join("\n");

        // Reading: it goes in where `p` would put it, newlines and all.
        app.insert_into_active_text("alpha\nbeta\n");
        let after = viewer_lines(&app);
        assert!(after.iter().any(|l| l.contains("alpha")), "the text is in: {after:?}");
        assert!(after.iter().any(|l| l.contains("beta")));
        assert!(after.len() > 2, "both lines landed: {after:?}");

        // One edit: one `u` puts the file back.
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app).join("\n"), before, "the paste undoes in one step");

        // Editing: it lands at the caret rather than on the next line.
        app.handle_key(key('i')).unwrap();
        app.insert_into_active_text("XY");
        let l = viewer_lines(&app);
        assert!(l[0].starts_with("XY"), "at the cursor: {l:?}");
    }

    /// A paste while a prompt is open over the file belongs to the prompt.
    /// It used to go into the file: typing `/` and pasting the search term
    /// left the search box empty and the term spliced into the text.
    #[test]
    fn a_paste_goes_to_the_prompt_that_is_open_over_the_file() {
        let (_d, mut app) = viewer_on("alpha\nbeta\n");
        app.handle_key(key('/')).unwrap();
        app.insert_into_active_text("bet");
        match &app.popup {
            Popup::Viewer { find_input, view, .. } => {
                assert_eq!(find_input.as_deref(), Some("bet"), "into the search box");
                assert_eq!(view.lines, vec!["alpha", "beta"], "and not into the file");
            }
            other => panic!("expected the viewer, got {other:?}"),
        }

        // The `:` line likewise.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.handle_key(key(':')).unwrap();
        app.insert_into_active_text("w");
        match &app.popup {
            Popup::Viewer { sub_input, view, .. } => {
                assert_eq!(sub_input.as_deref(), Some("w"));
                assert_eq!(view.lines, vec!["alpha", "beta"]);
            }
            other => panic!("expected the viewer, got {other:?}"),
        }
    }

    /// A count repeats the motion it precedes, as it does in vi. Only `G`
    /// used to take one.
    #[test]
    fn a_count_repeats_the_motion_it_precedes() {
        let (_d, mut app) =
            viewer_on(&(1..=80).map(|i| format!("line {i} word word\n")).collect::<String>());
        let line = |app: &App| match &app.popup {
            Popup::Viewer { line, .. } => *line,
            other => panic!("expected the viewer, got {other:?}"),
        };
        let col = |app: &App| match &app.popup {
            Popup::Viewer { col, .. } => *col,
            other => panic!("expected the viewer, got {other:?}"),
        };
        for k in ['3', 'j'] {
            app.handle_key(key(k)).unwrap();
        }
        assert_eq!(line(&app), 3, "3j");
        for k in ['2', 'k'] {
            app.handle_key(key(k)).unwrap();
        }
        assert_eq!(line(&app), 1, "2k");
        for k in ['5', 'l'] {
            app.handle_key(key(k)).unwrap();
        }
        assert_eq!(col(&app), 5, "5l");
        for k in ['2', 'w'] {
            app.handle_key(key(k)).unwrap();
        }
        assert!(col(&app) > 5, "2w moved on: {}", col(&app));
        // `gg`, not a bare `g`: the prefix is vi's, and it leaves `gJ` room.
        for k in ['5', 'g', 'g'] {
            app.handle_key(key(k)).unwrap();
        }
        assert_eq!(line(&app), 4, "5gg is line 5");
    }

    /// vi's whole point: operators and motions multiply. `dw`, `d2w`, `d$`,
    /// `cw`, `yy`, `dj` — one grammar rather than a key per combination.
    #[test]
    fn operators_take_motions_and_counts() {
        let keys = |app: &mut App, s: &str| {
            for c in s.chars() {
                app.handle_key(key(c)).unwrap();
            }
        };
        // dw
        let (_d, mut app) = viewer_on("alpha beta gamma\nsecond\n");
        keys(&mut app, "dw");
        assert_eq!(viewer_lines(&app)[0], "beta gamma");
        // d2w from the start takes both words
        let (_d2, mut app2) = viewer_on("alpha beta gamma\n");
        keys(&mut app2, "d2w");
        assert_eq!(viewer_lines(&app2)[0], "gamma");
        // d$ to the end of the line, including the last character
        let (_d3, mut app3) = viewer_on("alpha beta\n");
        keys(&mut app3, "ld$");
        assert_eq!(viewer_lines(&app3)[0], "a");
        // dd and 2dd
        let (_d4, mut app4) = viewer_on("one\ntwo\nthree\nfour\n");
        keys(&mut app4, "dd");
        assert_eq!(viewer_lines(&app4), ["two", "three", "four"]);
        keys(&mut app4, "2dd");
        assert_eq!(viewer_lines(&app4), ["four"]);
        // dj takes both lines, whatever the column
        let (_d5, mut app5) = viewer_on("one\ntwo\nthree\n");
        keys(&mut app5, "lldj");
        assert_eq!(viewer_lines(&app5), ["three"]);
        // cw deletes the word and leaves the editor open to type
        let (_d6, mut app6) = viewer_on("alpha beta\n");
        keys(&mut app6, "cw");
        assert!(matches!(app6.popup, Popup::Viewer { editing: true, .. }), "c opens the editor");
        // vi's one special case: `cw` changes the word, not the space after
        // it — it behaves like `ce`.
        assert_eq!(viewer_lines(&app6)[0], " beta");
        // yy copies a line without changing anything
        let (_d7, mut app7) = viewer_on("one\ntwo\n");
        keys(&mut app7, "yy");
        assert_eq!(viewer_lines(&app7), ["one", "two"], "yank changes nothing");
        assert_eq!(app7.yank.as_deref(), Some("one\n"));
    }

    /// Text objects: `ciw`, `di"`, `da(` — the other half of the grammar.
    #[test]
    fn text_objects_are_operated_on() {
        let keys = |app: &mut App, s: &str| {
            for c in s.chars() {
                app.handle_key(key(c)).unwrap();
            }
        };
        let (_d, mut app) = viewer_on("alpha beta gamma\n");
        keys(&mut app, "wdiw");
        assert_eq!(viewer_lines(&app)[0], "alpha  gamma", "diw took the word only");

        let (_d2, mut app2) = viewer_on("alpha beta gamma\n");
        keys(&mut app2, "wdaw");
        assert_eq!(viewer_lines(&app2)[0], "alpha gamma", "daw took its space too");

        let (_d3, mut app3) = viewer_on("value = \"some text\";\n");
        keys(&mut app3, "10ldi\"");
        assert_eq!(viewer_lines(&app3)[0], "value = \"\";", "di\" emptied the quotes");

        let (_d4, mut app4) = viewer_on("call(one, two);\n");
        keys(&mut app4, "6lda(");
        assert_eq!(viewer_lines(&app4)[0], "call;", "da( took the brackets with it");

        let (_d5, mut app5) = viewer_on("fn f() {\n    body();\n}\n");
        keys(&mut app5, "jdi{");
        assert_eq!(viewer_lines(&app5), ["fn f() {", "}"], "di{{ emptied the block");
    }

    /// Marks, the jump list and `.` — the three things that make a vi you can
    /// live in rather than one you can type in.
    #[test]
    fn marks_jumps_and_dot_repeat() {
        let keys = |app: &mut App, s: &str| {
            for c in s.chars() {
                app.handle_key(key(c)).unwrap();
            }
        };
        let at = |app: &App| match &app.popup {
            Popup::Viewer { line, .. } => *line,
            other => panic!("expected the viewer, got {other:?}"),
        };
        let body: String = (1..=60).map(|i| format!("line {i} alpha beta\n")).collect();
        let (_d, mut app) = viewer_on(&body);

        // `ma` here, wander off, `'a` back.
        keys(&mut app, "5jma");
        assert_eq!(at(&app), 5);
        keys(&mut app, "20j");
        assert_eq!(at(&app), 25);
        keys(&mut app, "'a");
        assert_eq!(at(&app), 5, "'a came back to the mark");
        // A mark that was never set says so rather than jumping somewhere.
        keys(&mut app, "'z");
        assert_eq!(at(&app), 5);
        assert!(app.message.as_deref().is_some_and(|m| m.contains('z')), "{:?}", app.message);

        // `G` is a jump: Ctrl+O goes back to where it started, Ctrl+I forward.
        keys(&mut app, "G");
        assert_eq!(at(&app), 59);
        app.handle_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(at(&app), 5, "Ctrl+O went back");
        app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(at(&app), 59, "Ctrl+I forward again");

        // `.` repeats a change, including what was typed into the editor.
        let (_d2, mut app2) = viewer_on("alpha beta\ngamma delta\n");
        keys(&mut app2, "cwX");
        app2.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(viewer_lines(&app2)[0], "X beta", "cw then typing");
        keys(&mut app2, "j0");
        keys(&mut app2, ".");
        assert_eq!(viewer_lines(&app2)[1], "X delta", ". did it again, here");

        // …and a plain `x` repeats too.
        let (_d3, mut app3) = viewer_on("abcdef\n");
        keys(&mut app3, "x");
        keys(&mut app3, "..");
        assert_eq!(viewer_lines(&app3)[0], "def", "x then two dots");
    }

    /// Shift+Tab steps between the file and the panes, and opens an empty one
    /// 保存は、**そのファイルが持っていた終わり方**を変えない。
    ///
    /// ここは `join(sep) + sep` で必ず改行を足していて、改行で終わって
    /// いないファイルを開いて保存しただけで1バイト増えた。ウィンドウ版は
    /// `grepedit::write_text` を通るので元のままで、**同じファイルを2つの
    /// 前端で保存すると結果が違っていた**（そろえる先は「元のまま」である）。
    ///
    /// 1バイトの差は画面に出ない。git の差分で初めて出る種類なので、
    /// **バイトで確かめる**。
    #[test]
    fn saving_keeps_the_ending_the_file_arrived_with() {
        // CRLF も混ぜる。改行の種類と「終わり方」は別の軸で、CRLF で終わって
        // **いない**ファイルがその交点である。`trailing_eol` を足したときに測った
        // のは LF の2通りだけだった。Windows から来るファイルはこちらなので、
        // 交点を外すと、手元では出ない形だけが残る。
        for (name, body) in [
            ("no-eol.txt", "ひとつめ\nふたつめ"),
            ("with-eol.txt", "ひとつめ\nふたつめ\n"),
            ("no-eol-crlf.txt", "ひとつめ\r\nふたつめ"),
            ("with-eol-crlf.txt", "ひとつめ\r\nふたつめ\r\n"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let at = dir.path().join(name);
            std::fs::write(&at, body).unwrap();
            let p = dir.path().to_path_buf();
            let mut app = App::new(p.clone(), p, en_config()).unwrap();
            let i = app
                .active_pane()
                .unwrap()
                .entries
                .iter()
                .position(|e| e.name == name)
                .expect("その名前が一覧にある");
            app.active_pane_mut().unwrap().cursor = i;
            app.handle_key(code(KeyCode::Enter)).unwrap();
            assert!(matches!(app.popup, Popup::Viewer { .. }), "開いた: {}", name);
            // 中身を変えずに保存する。足すか足さないかだけを見たい。
            for k in [':', 'w'] {
                app.handle_key(key(k)).unwrap();
            }
            app.handle_key(code(KeyCode::Enter)).unwrap();
            assert_eq!(
                std::fs::read_to_string(&at).unwrap(),
                body,
                "{} は開いて保存しただけで中身が変わらない（message: {:?}）",
                name,
                app.message
            );
        }
    }

    /// when there is nothing to step back into — which is what makes the
    /// viewer somewhere to start writing rather than only somewhere to read.
    #[test]
    fn a_new_file_starts_empty_and_takes_a_name_when_saved() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // `:new` gives an empty, unnamed file, docked where you were. It used
        // to be what Shift+Tab did with nothing to step back into; Shift+Tab
        // is the tab strip now.
        app.command_buffer = "new".into();
        app.run_command();
        match &app.popup {
            Popup::Viewer { path, view, editable, .. } => {
                assert!(path.as_os_str().is_empty(), "no name yet");
                assert!(*editable, "and it can be typed into");
                assert_eq!(view.lines.len(), 1);
            }
            other => panic!("expected an empty viewer, got {other:?}"),
        }
        assert_eq!(app.viewer_dock, Some(FocusedPane::Left), "in the pane you were in");

        app.handle_key(key('i')).unwrap();
        for c in "hello".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(viewer_lines(&app)[0], "hello");

        // `:w` alone will not guess a name; `:w <name>` writes and adopts it.
        for k in [':', 'w'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(app.message.as_deref().is_some_and(|m| m.contains(":w")), "{:?}", app.message);
        for k in ":w note.md".chars() {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let written = app.active_pane().unwrap().cwd.join("note.md");
        assert!(written.exists(), "written to the pane's folder: {:?} — {:?}", written, app.message);
        assert_eq!(std::fs::read_to_string(&written).unwrap(), "hello\n");
        match &app.popup {
            Popup::Viewer { path, title, dirty, .. } => {
                assert_eq!(path, &written, "it adopted the name");
                assert_eq!(title, "note.md");
                assert!(!*dirty, "and is saved");
            }
            other => panic!("expected the viewer, got {other:?}"),
        }
    }

    /// The replace bar: two fields, three switches, and both ways of running
    /// it. A bar rather than a dialog so the file stays in view — watching
    /// each match land is what makes replace usable.
    #[test]
    fn the_replace_bar_replaces_one_at_a_time_and_all_at_once() {
        let ctrl = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let alt = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
        let lines = |app: &App| match &app.popup {
            Popup::Viewer { view, .. } => view.lines.clone(),
            other => panic!("expected the panel, got {other:?}"),
        };

        let (_d, mut app) = viewer_on("cat CAT\ncattle\ncat\n");
        app.handle_key(ctrl('h')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { replace: Some(_), .. }), "the bar opened");

        for c in "cat".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Tab)).unwrap();
        for c in "dog".chars() {
            app.handle_key(key(c)).unwrap();
        }
        // It is on the line `:` and `/` use, with what was typed in it.
        let bar = crate::render::editor_prompt(&app.popup, app.lang).unwrap();
        assert!(bar.contains("cat") && bar.contains("dog"), "the bar shows both: {bar}");

        // Enter takes the first match and stops on it.
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(lines(&app)[0], "dog CAT", "one replaced, the rest untouched");

        // Shift+Enter takes the rest. Case-insensitive by default, so CAT goes
        // too — and `cattle` with it, since nothing said whole words.
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert_eq!(lines(&app), vec!["dog dog", "dogtle", "dog"]);

        // Whole words only leaves `dogtle` alone. (Alt, not Ctrl: a letter has
        // to stay a letter in a text field.)
        let (_d, mut app) = viewer_on("cat cattle\n");
        app.handle_key(ctrl('h')).unwrap();
        for c in "cat".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Tab)).unwrap();
        for c in "dog".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(alt('w')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert_eq!(lines(&app), vec!["dog cattle"], "whole words only");

        // Case sensitivity, and the switch showing in the bar.
        let (_d, mut app) = viewer_on("cat CAT\n");
        app.handle_key(ctrl('h')).unwrap();
        for c in "cat".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(alt('c')).unwrap();
        app.handle_key(code(KeyCode::Tab)).unwrap();
        for c in "dog".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert_eq!(lines(&app), vec!["dog CAT"], "CAT is a different word now");

        // A regex, and a replacement carrying an escape.
        let (_d, mut app) = viewer_on("ORA-1234 here\n");
        app.handle_key(ctrl('h')).unwrap();
        for c in r"ORA-\d+".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(alt('r')).unwrap(); // wildcard
        app.handle_key(alt('r')).unwrap(); // regex
        app.handle_key(code(KeyCode::Tab)).unwrap();
        for c in "E".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert_eq!(lines(&app), vec!["E here"], "the regex matched");

        // Esc closes it and changes nothing.
        app.handle_key(ctrl('h')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { replace: None, .. }), "the bar closed");
        assert_eq!(lines(&app), vec!["E here"]);
    }

    /// `x` over a selection cuts: what it took goes where `p` looks for it.
    /// It used to simply vanish, so `x` then `p` pasted whatever had been
    /// copied before — the last thing anyone means by cut and paste.
    #[test]
    fn what_x_cuts_is_what_p_puts_back() {
        for (start, expect) in [
            ('V', vec!["two", "one", "three"]),
            // `p` puts it after the cursor, which is where vi puts it: the
            // line is "e", the cut was "on", and it lands after the e.
            ('v', vec!["eon", "two", "three"]),
        ] {
            let (_d, mut app) = viewer_on("one\ntwo\nthree\n");
            app.handle_key(key(start)).unwrap();
            if start == 'v' {
                // `v` then `l` selects "on"; the linewise case takes the line.
                app.handle_key(key('l')).unwrap();
            }
            app.handle_key(key('x')).unwrap();
            assert!(app.yank.is_some(), "the cut text is on the clipboard");
            app.handle_key(key('p')).unwrap();
            assert_eq!(viewer_lines(&app), expect, "started with {start}");
        }

        // The operator form too: `dd` then `p` puts the line back below.
        let (_d, mut app) = viewer_on("one\ntwo\n");
        app.handle_key(key('d')).unwrap();
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), vec!["two"]);
        app.handle_key(key('p')).unwrap();
        assert_eq!(viewer_lines(&app), vec!["two", "one"]);
    }

    /// The line-transform verbs act on a selection when there is one, and on
    /// the whole file when there is not. `:lf` and `:crlf` are the exception,
    /// and have to be: a line ending is a property of the file, not of a run
    /// of lines inside it.
    #[test]
    fn the_transforms_follow_the_selection_and_the_endings_do_not() {
        // `:han` on two selected lines of three.
        let (_d, mut app) = viewer_on("ＡＢＣ\nＤＥＦ\nＧＨＩ\n");
        app.handle_key(key('V')).unwrap();
        app.handle_key(key('j')).unwrap();
        app.command_buffer.clear();
        app.handle_key(key(':')).unwrap();
        for c in "han".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), vec!["ABC", "DEF", "ＧＨＩ"], "only the selection");
        assert!(
            app.message.as_deref().is_some_and(|m| m.contains("selection")),
            "and it says so: {:?}",
            app.message,
        );

        // With nothing selected it is the whole file.
        let (_d, mut app) = viewer_on("ＡＢＣ\nＤＥＦ\n");
        app.handle_key(key(':')).unwrap();
        for c in "han".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), vec!["ABC", "DEF"], "the whole file");

        // `:crlf` is the file's, selection or no selection.
        let (_d, mut app) = viewer_on("one\ntwo\nthree\n");
        app.handle_key(key('V')).unwrap();
        app.handle_key(key(':')).unwrap();
        for c in "crlf".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        match &app.popup {
            Popup::Viewer { view, .. } => {
                assert_eq!(view.eol, cian_core::viewer::Eol::Crlf, "every line of it");
            }
            other => panic!("expected the panel, got {other:?}"),
        }
    }

    /// `viw` and its family select the object rather than typing it. Text
    /// objects only ran after an operator, so over a selection `v` `i` `w`
    /// was read as "enter insert, type a w" — and put a `w` in the file.
    #[test]
    fn a_text_object_over_a_selection_selects_it() {
        let press = |app: &mut App, keys: &str| {
            for c in keys.chars() {
                app.handle_key(key(c)).unwrap();
            }
        };
        for (setup, keys, want) in [
            ("All done\n", "viwy", "All"),
            ("All done\n", "wviwy", "done"),
            ("say \"hi there\" now\n", "fhvi\"y", "hi there"),
            ("call(one, two)\n", "fovi(y", "one, two"),
            ("x 'abc' y\n", "fava'y", "'abc'"),
        ] {
            let (_d, mut app) = viewer_on(setup);
            press(&mut app, keys);
            assert_eq!(app.yank.as_deref(), Some(want), "{keys} on {setup:?}");
            assert_eq!(
                viewer_lines(&app)[0],
                setup.trim_end_matches('\n'),
                "and nothing was typed into the file",
            );
        }

        // …and an operator over the selection still acts on it.
        let (_d, mut app) = viewer_on("All done\n");
        press(&mut app, "viwd");
        assert_eq!(viewer_lines(&app)[0], " done");
    }

    /// A copy the system clipboard refused is still cian's copy: `p` pastes
    /// what was just taken rather than whatever the clipboard was holding
    /// from before. The failure used to be discarded, which made a copy look
    /// like it had worked and the paste produce something else entirely.
    #[test]
    fn a_refused_clipboard_does_not_paste_something_older() {
        let (_d, mut app) = viewer_on("All done\n");
        // `viewer_on` runs without a system clipboard, which is exactly the
        // "it would not take it" case.
        assert!(app.clipboard.is_none());
        for c in "viwy".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert_eq!(app.yank.as_deref(), Some("All"));
        assert!(!app.yank_on_clipboard, "the clipboard did not take it");
        // No clipboard service at all is not a problem worth a sentence: `p`
        // pastes from cian's own copy there and always has.
        assert_eq!(app.message.as_deref(), Some("copied"));
        app.handle_key(key('$')).unwrap();
        app.handle_key(key('p')).unwrap();
        assert_eq!(viewer_lines(&app)[0], "All doneAll", "p pasted what was copied");
    }

    /// The whole operator/object grid, since `viw` turned out to be broken
    /// and the only way to know the rest are not is to press them. Each row
    /// is: the keys, the buffer they leave, what went to the clipboard, and
    /// whether it ended up typing.
    #[test]
    fn every_operator_and_object_pairing() {
        let run = |setup: &str, keys: &str| -> (String, String, bool) {
            let (_d, mut app) = viewer_on(&format!("{setup}\n"));
            for c in keys.chars() {
                app.handle_key(key(c)).unwrap();
            }
            let editing = matches!(app.popup, Popup::Viewer { editing: true, .. });
            (viewer_lines(&app).join("|"), app.yank.clone().unwrap_or_default(), editing)
        };
        // (buffer, keys) -> (buffer after, yanked, left typing)
        let cases: &[(&str, &str, &str, &str, bool)] = &[
            // Quotes and brackets, inside and around.
            ("say \"hi there\" now", "fhci\"", "say \"\" now", "hi there", true),
            ("say \"hi there\" now", "fhdi\"", "say \"\" now", "hi there", false),
            ("say \"hi there\" now", "fhyi\"", "say \"hi there\" now", "hi there", false),
            ("say \"hi there\" now", "fhda\"", "say  now", "\"hi there\"", false),
            ("x 'abc' y", "faci'", "x '' y", "abc", true),
            ("x 'abc' y", "fada'", "x  y", "'abc'", false),
            ("say `x` now", "fxci`", "say `` now", "x", true),
            ("call(one, two) end", "foci(", "call() end", "one, two", true),
            // The closing half of a pair names the same object.
            ("call(one, two) end", "fodi)", "call() end", "one, two", false),
            ("call(one, two) end", "foya(", "call(one, two) end", "(one, two)", false),
            ("arr[1] end", "f1di[", "arr[] end", "1", false),
            ("map{a: 1} end", "f1di{", "map{} end", "a: 1", false),
            ("map{a: 1} end", "f1ca{", "map end", "{a: 1}", true),
            ("tag<b> end", "fbdi<", "tag<> end", "b", false),
            // Words, inside and around.
            ("All done here", "ciw", " done here", "All", true),
            ("All done here", "diw", " done here", "All", false),
            ("All done here", "yiw", "All done here", "All", false),
            ("All done here", "caw", "done here", "All ", true),
            ("All done here", "daw", "done here", "All ", false),
            // Operator plus motion, with and without a count.
            ("All done here", "cw", " done here", "All", true),
            ("All done here", "dw", "done here", "All ", false),
            ("All done here", "d2w", "here", "All done ", false),
            ("All done here", "2dw", "here", "All done ", false),
            ("All done here", "c2w", " here", "All done", true),
            ("All done here", "de", " done here", "All", false),
            ("All done here", "d$", "", "All done here", false),
            ("All done here", "dtd", "done here", "All ", false),
            // Line-wise.
            ("one\ntwo\nthree", "dd", "two|three", "one\n", false),
            ("one\ntwo\nthree", "2dd", "three", "one\ntwo\n", false),
            ("one\ntwo\nthree", "dj", "three", "one\ntwo\n", false),
            ("one\ntwo\nthree", "cc", "|two|three", "one\n", true),
            ("one\ntwo\nthree", "yy", "one|two|three", "one\n", false),
            // An object spanning lines is line-wise, as it is in vi: the
            // brackets stay where they are rather than meeting on one line.
            ("call(\n  one,\n)", "jdi(", "call(|)", "  one,\n", false),
            // Over a selection the object is what to select — the case that
            // was typing a `w` into the file.
            ("say \"hi\" now", "fhvi\"y", "say \"hi\" now", "hi", false),
            ("x 'abc' y", "fava'y", "x 'abc' y", "'abc'", false),
            ("All done here", "vawy", "All done here", "All ", false),
        ];
        for (setup, keys, buffer, yanked, typing) in cases {
            let got = run(setup, keys);
            assert_eq!(
                (got.0.as_str(), got.1.as_str(), got.2),
                (*buffer, *yanked, *typing),
                "{keys} on {setup:?}",
            );
        }

        // An operator followed by another operator is not a command. vi drops
        // it; what must not happen is the machine staying armed, so that the
        // next key is read as the tail of something abandoned.
        let (_d, mut app) = viewer_on("All done here\n");
        for c in "dc".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert!(matches!(app.popup, Popup::Viewer { pending: None, .. }), "nothing left armed");
        assert!(app.vim_obj.is_none() && app.vim_wait.is_none());
        app.handle_key(key('x')).unwrap();
        assert_eq!(viewer_lines(&app)[0], "ll done here", "and x is x again");
    }

    /// `:replace` is the same bar, for the terminal that keeps Ctrl.
    #[test]
    fn replace_is_reachable_without_ctrl() {
        let (_d, mut app) = viewer_on("one\n");
        app.handle_key(key(':')).unwrap();
        for c in "replace".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { replace: Some(_), .. }));
    }

    /// The seven keys every editor shares — save, copy, cut, paste, undo,
    /// redo, select all — mean the same thing in all three of the panel's
    /// modes. A key you have to change modes to use is a key nobody reaches
    /// for, so they are handled ahead of the mode dispatch.
    #[test]
    fn the_editor_shortcuts_work_in_every_mode() {
        let ctrl = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let text = |app: &App| match &app.popup {
            Popup::Viewer { view, .. } => view.lines.join("\n"),
            other => panic!("expected the panel, got {other:?}"),
        };

        // READ mode. Ctrl+X with no selection takes the line the cursor is
        // on, as an editor with these keys does.
        let (_d, mut app) = viewer_on("one\ntwo\nthree\n");
        app.handle_key(ctrl('x')).unwrap();
        assert_eq!(text(&app), "two\nthree", "Ctrl+X cut the cursor's line");
        assert_eq!(app.yank.as_deref(), Some("one\n"), "and it is on the clipboard");

        app.handle_key(ctrl('z')).unwrap();
        assert_eq!(text(&app), "one\ntwo\nthree", "Ctrl+Z put it back");
        app.handle_key(ctrl('y')).unwrap();
        assert_eq!(text(&app), "two\nthree", "Ctrl+Y took it away again");
        // vim's own name for the same step.
        app.handle_key(ctrl('z')).unwrap();
        app.handle_key(ctrl('r')).unwrap();
        assert_eq!(text(&app), "two\nthree", "Ctrl+R is redo too");

        app.handle_key(ctrl('v')).unwrap();
        assert_eq!(text(&app), "two\none\nthree", "Ctrl+V pasted it back");

        // VISUAL mode: Ctrl+C takes exactly what is selected.
        app.handle_key(key('g')).unwrap();
        app.handle_key(key('g')).unwrap();
        app.handle_key(key('V')).unwrap();
        app.handle_key(key('j')).unwrap();
        app.handle_key(ctrl('c')).unwrap();
        assert_eq!(app.yank.as_deref(), Some("two\none\n"), "the selection, not the file");

        // Ctrl+A selects all of it, whatever the mode.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.handle_key(ctrl('a')).unwrap();
        assert!(
            matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Line), .. }),
            "Ctrl+A selected the file",
        );
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // EDIT mode. The same keys, without leaving it.
        app.handle_key(key('g')).unwrap();
        app.handle_key(key('g')).unwrap();
        app.handle_key(key('i')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "in the editor");
        for c in "hello".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert!(text(&app).starts_with("hello"), "typed: {:?}", text(&app));
        app.handle_key(ctrl('z')).unwrap();
        assert!(!text(&app).starts_with("hello"), "Ctrl+Z undid the insert while editing");
        app.handle_key(ctrl('y')).unwrap();
        assert!(text(&app).starts_with("hello"), "and Ctrl+Y redid it");
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "still editing");
        app.handle_key(ctrl('s')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { dirty: false, .. }), "Ctrl+S saved");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // A new edit throws the undone branch away, as vim does.
        app.handle_key(ctrl('z')).unwrap();
        let before = text(&app);
        app.handle_key(key('x')).unwrap();
        app.handle_key(ctrl('y')).unwrap();
        assert_ne!(text(&app), before, "the forked branch did not come back");
        assert_eq!(
            app.message.as_deref(),
            Some("already at newest change"),
            "and it says so",
        );
    }

    /// Ctrl+V pastes now, so the rectangle it used to start is on vim's own
    /// synonym for it — plus Alt+v and `:block`, which no terminal can take.
    #[test]
    fn the_rectangle_kept_the_keys_that_are_not_ctrl_v() {
        for start in [
            KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL),
            KeyEvent::new(KeyCode::Char('v'), KeyModifiers::ALT),
        ] {
            let (_d, mut app) = viewer_on("abcd\nefgh\n");
            app.handle_key(start).unwrap();
            assert!(
                matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Block), .. }),
                "{start:?} starts a rectangle",
            );
        }
        let (_d, mut app) = viewer_on("abcd\nefgh\n");
        app.handle_key(key(':')).unwrap();
        for c in "block".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Block), .. }));
    }

    /// `:r` after a search takes the pattern with it, so a replace is the
    /// replacement text and nothing else. (It was the bare `r`, which is vi's
    /// replace-one-character.)
    #[test]
    fn r_replaces_what_the_search_just_found() {
        let (_d, mut app) = viewer_on("alpha bravo\nbravo charlie\n");
        let colon_r = |app: &mut App| {
            app.handle_key(key(':')).unwrap();
            app.handle_key(key('r')).unwrap();
            app.handle_key(code(KeyCode::Enter)).unwrap();
        };
        // Nothing searched for yet: it says so rather than opening a prompt
        // with nothing in it.
        colon_r(&mut app);
        assert!(matches!(app.popup, Popup::Viewer { sub_input: None, .. }));
        assert!(app.message.as_deref().unwrap_or("").contains('/'));

        app.handle_key(key('/')).unwrap();
        for c in "bravo".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        colon_r(&mut app);
        assert!(
            matches!(&app.popup, Popup::Viewer { sub_input: Some(s), .. } if s == "s/bravo/"),
            "seeded with what was searched for: {:?}",
            app.popup,
        );
        for c in "BRAVO/g".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["alpha BRAVO", "BRAVO charlie"]);

        // A pattern full of slashes gets a delimiter that is not one.
        let (_d2, mut app) = viewer_on("/usr/local/bin\n");
        app.handle_key(key('/')).unwrap();
        for c in "/usr/".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        colon_r(&mut app);
        let Popup::Viewer { sub_input: Some(seed), .. } = &app.popup else { panic!("no prompt") };
        assert!(!seed.starts_with("s/"), "a slash delimiter would break it: {seed:?}");
        assert!(seed.contains("/usr/"), "the pattern is intact: {seed:?}");
    }

    /// The reports from the second pass: a tab drawn outside the viewer moved
    /// the terminal's cursor instead of the text (which left the Makefile on
    /// screen underneath the next preview), a rectangle reached past its own
    /// right edge into a half-covered character, and `I`/`A` did nothing on a
    /// line selection.
    #[test]
    fn tabs_blocks_and_line_selections_all_stay_inside_their_lines() {
        // A tab never reaches the screen as a tab outside the viewer.
        let out = crate::util::plain("a\tb");
        assert_eq!(out, "a   b", "expanded to the next stop");
        assert!(!crate::util::plain("x\u{7}y").contains('\u{7}'), "and no other control code");

        // The block stops at the last character wholly inside it.
        let (_d, mut app) = viewer_on("## 事前準備\n- ふたつめ\n");
        // Ctrl+Q, not Ctrl+V: the latter pastes now, as it does everywhere
        // else, and vim's own synonym is what starts a rectangle.
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)).unwrap();
        if let Popup::Viewer { line, col, .. } = &mut app.popup {
            *line = 1;
            *col = 2; // the `ふ`, which ends at column 4
        }
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), ["事前準備", "たつめ"], "`事` was only half inside");

        // I and A on a line selection: the start of every line, and each
        // line's own end — no squaring off.
        let (_d2, mut app) = viewer_on("one\nlonger line\n\n");
        app.handle_key(KeyEvent::new(KeyCode::Char('V'), KeyModifiers::SHIFT)).unwrap();
        if let Popup::Viewer { line, .. } = &mut app.popup {
            *line = 2;
        }
        app.handle_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { block_input: Some(_), .. }), "asks for the text");
        app.handle_key(key(',')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["one,", "longer line,", ","], "each line's own end");

        app.handle_key(KeyEvent::new(KeyCode::Char('V'), KeyModifiers::SHIFT)).unwrap();
        if let Popup::Viewer { line, .. } = &mut app.popup {
            *line = 1;
        }
        app.handle_key(KeyEvent::new(KeyCode::Char('I'), KeyModifiers::SHIFT)).unwrap();
        for c in "# ".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["# one,", "# longer line,", ","]);
    }

    /// Rectangular editing: Ctrl+V marks a block, then `d` cuts it, and
    /// `I` / `A` / `c` type once and land on every line.
    #[test]
    fn block_selection_can_be_edited_not_just_copied() {
        // Move the cursor to (line, col) without relying on key counts.
        let put = |app: &mut App, l: usize, c: usize| {
            if let Popup::Viewer { line, col, .. } = &mut app.popup {
                *line = l;
                *col = c;
            }
        };
        let block = |app: &mut App, from: (usize, usize), to: (usize, usize)| {
            put(app, from.0, from.1);
            // Ctrl+Q, not Ctrl+V: the latter pastes now, as it does everywhere
        // else, and vim's own synonym is what starts a rectangle.
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)).unwrap();
            put(app, to.0, to.1);
        };

        // d cuts the rectangle out of every line it covers.
        let (_d, mut app) = viewer_on("abcdef\nabcdef\nabcdef\n");
        block(&mut app, (0, 2), (2, 3));
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), ["abef", "abef", "abef"]);
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app), ["abcdef", "abcdef", "abcdef"], "one undo step");

        // I inserts down the left edge, once typed.
        let (_d2, mut app) = viewer_on("one\ntwo\nthree\n");
        block(&mut app, (0, 0), (2, 0));
        app.handle_key(KeyEvent::new(KeyCode::Char('I'), KeyModifiers::SHIFT)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { block_input: Some(_), .. }), "asks for the text");
        for c in "# ".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["# one", "# two", "# three"]);

        // A appends at the right edge, padding the short lines so it lines up.
        let (_d3, mut app) = viewer_on("ab\nabcd\n");
        block(&mut app, (0, 0), (1, 2));
        app.handle_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT)).unwrap();
        app.handle_key(key('|')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["ab |", "abc|d"], "padded to the column");

        // Mixed widths: the rectangle is rectangular on screen, so the same
        // columns come out of every line whatever it is made of.
        let (_dw, mut app) = viewer_on("あいうえ\nabcdefgh\nあbcう\n");
        // From the second character of line 1 (columns 2-3) down to the `う`
        // on line 3 (columns 4-5): columns 2..6 on every line between.
        block(&mut app, (0, 1), (2, 3));
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), ["あえ", "abgh", "あ"]);

        // c replaces what the rectangle covers.
        let (_d4, mut app) = viewer_on("id=001\nid=002\n");
        block(&mut app, (0, 3), (1, 5));
        app.handle_key(key('c')).unwrap();
        for c in "999".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["id=999", "id=999"]);

        // Esc abandons a prompt without touching the buffer.
        let (_d5, mut app) = viewer_on("keep\nkeep\n");
        block(&mut app, (0, 0), (1, 1));
        app.handle_key(key('c')).unwrap();
        app.handle_key(key('X')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(viewer_lines(&app), ["keep", "keep"], "Esc changes nothing");
    }

    /// The hex editor: `i` on a binary view, hex digits overwrite the byte
    /// under the cursor, Ctrl+S saves — with a `.bak` of the original — and
    /// `u` walks the whole session back.
    #[test]
    fn hex_edit_overwrites_a_byte_and_saves_with_backup() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("blob.bin");
        // NULs make the sniffer call it binary; first byte is 0x41 ('A').
        let mut bytes = vec![0x41u8, 0x42, 0x00, 0x00, 0x43];
        std::fs::write(&file, &bytes).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "blob.bin").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);
        assert!(
            matches!(&app.popup, Popup::Viewer { view, editable: true, .. }
                if view.kind == cian_core::viewer::ViewKind::Binary),
            "binary views are hex-editable"
        );

        // i → editing; "ff" overwrites byte 0 nibble by nibble.
        app.handle_key(key('i')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }));
        app.handle_key(key('f')).unwrap();
        app.handle_key(key('f')).unwrap();
        match &app.popup {
            Popup::Viewer { view, dirty, .. } => {
                assert_eq!(view.raw_bytes()[0], 0xFF, "byte overwritten");
                assert!(view.lines[0].contains("ff"), "dump line re-rendered");
                assert!(*dirty);
            }
            _ => unreachable!(),
        }

        // u restores the original buffer.
        app.handle_key(key('u')).unwrap();
        match &app.popup {
            Popup::Viewer { view, dirty, .. } => {
                assert_eq!(view.raw_bytes()[0], 0x41, "undo restored the bytes");
                assert!(!dirty, "back to the original → clean");
            }
            _ => unreachable!(),
        }

        // Edit again and save: the file changes, a .bak keeps the original.
        app.handle_key(key('f')).unwrap();
        app.handle_key(key('f')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)).unwrap();
        bytes[0] = 0xFF;
        assert_eq!(std::fs::read(&file).unwrap(), bytes, "patched in place, same size");
        assert_eq!(
            std::fs::read(d.path().join("blob.bin.bak")).unwrap()[0],
            0x41,
            "the .bak holds the original"
        );
    }

    /// The editor's grammar switches from inside the editor. It used to be on
    /// the file pane's command line only — the one place you are not when you
    /// reach for it — and `:notepad` there fell through to the substitute
    /// parser, which read the `n` as a delimiter and said so.
    #[test]
    fn notepad_switches_from_the_editors_own_command_line() {
        let (_d, mut app) = viewer_on("alpha\nbravo\n");
        assert_eq!(app.edit_style, EditStyle::Vim, "vim by default");

        app.run_substitute("notepad");
        assert_eq!(app.edit_style, EditStyle::Notepad, "and now notepad");
        let said = app.message.clone().unwrap_or_default();
        assert!(!said.contains("separate the parts"), "not a replacement error: {said:?}");

        app.run_substitute("editstyle vim");
        assert_eq!(app.edit_style, EditStyle::Vim, "and back again");

        // Bare `:editstyle` flips, the same as on the file pane.
        app.run_substitute("editstyle");
        assert_eq!(app.edit_style, EditStyle::Notepad);
    }

    #[test]
    fn a_markdown_file_opens_in_preview_and_toggles_to_source() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("readme.md"), "# Title\n\n- item\n\n```mermaid\ngraph TD; A-->B\n```\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.handle_key(code(KeyCode::F(3))).unwrap();
        // A .md file opens straight into rendered preview.
        assert!(matches!(&app.popup, Popup::Viewer { markdown: true, preview: true, .. }), "opened in preview");
        // The render swaps the rendered document into view.lines (and fills the
        // per-char style grid) so the whole viewer works over the preview.
        let _ = render(&mut app, 100, 30);
        if let Popup::Viewer { view, md_styles, source, .. } = &app.popup {
            let flat = view.lines.join("\n");
            assert!(flat.contains("mermaid flow"), "mermaid flow is rendered");
            assert!(flat.contains('▶'), "the flow shows an arrow edge");
            assert!(!md_styles.is_empty(), "per-char styles were built");
            assert!(source.iter().any(|l| l == "# Title"), "the raw source is preserved");
        } else {
            panic!("not a viewer");
        }

        // Search works in preview: `/` then a query jumps the cursor to a match.
        app.handle_key(key('/')).unwrap();
        for c in "mermaid".chars() { app.handle_key(key(c)).unwrap(); }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        if let Popup::Viewer { view, line, find_query, .. } = &app.popup {
            assert_eq!(find_query.as_deref(), Some("mermaid"), "search is confirmed");
            assert!(view.lines[*line].contains("mermaid"), "cursor landed on a match");
        } else {
            panic!("not a viewer");
        }

        // Ctrl+E toggles to raw source (view.lines becomes the file text
        // again); `:preview` does the same where Ctrl is not deliverable.
        app.handle_key(KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL)).unwrap();
        let _ = render(&mut app, 100, 30);
        if let Popup::Viewer { view, md_styles, preview, .. } = &app.popup {
            assert!(!*preview, "toggled to source");
            assert!(md_styles.is_empty(), "styles dropped in source mode");
            assert!(view.lines.iter().any(|l| l == "# Title"), "shows raw source");
        } else {
            panic!("not a viewer");
        }
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("preview".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { preview: true, .. }), "back to preview");
        // Esc peels state: the still-active search clears first (viewer stays),
        // then a second Esc closes.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        match &app.popup {
            Popup::Viewer { find_query, .. } => assert!(find_query.is_none(), "search cleared, not closed"),
            _ => panic!("first Esc should have kept the viewer open"),
        }
        quit_viewer(&mut app);
        assert!(matches!(app.popup, Popup::None), ":q closes it");
    }

    /// `:commit` reaches svn's prompt in an svn working copy, git's in a git
    /// repository — **without svn installed**.
    ///
    /// The test above this one covers the same routing against a real
    /// repository, and it skips wherever `svnadmin` is missing, which is this
    /// laptop. A check that does not run is a check that says nothing, and
    /// "one word for both" is exactly the promise that goes quietly wrong.
    /// `svn::is_working_copy` only looks for a `.svn` directory, so the
    /// branch can be tested for the price of `mkdir`.
    /// `:ai` is the only word: the four things that had their own verb are
    /// arguments now, and a typed question lands in the chat without being
 /// sent.
    ///
    /// **And on a machine with no `cian.ai{…}`, the palette does not carry
    /// it.** Six AI rows sat at the top of the most-opened window in cian on
    /// a machine that could not run any of them.
    /// `:touch` with no name stamps what is selected; with a name it makes
 /// that file. Until then only the second half existed.
 /// `:%!cmd` — vi's filter, in the viewer.
    ///
    /// The three spellings, the encoding, the undo, and the one that matters
    /// most: **a command that fails must not touch the file.** An empty
    /// stdout from a failed command would otherwise read as "it worked, and
    /// the answer was nothing".
    #[test]
    fn a_filter_replaces_what_it_was_pointed_at_and_a_failure_replaces_nothing() {
        // The parser first — it is what tells the three ranges apart.
        use crate::viewer::{split_filter, FilterScope};
        assert_eq!(split_filter("%!sort"), Some((FilterScope::All, "sort")));
        assert_eq!(split_filter(".!date"), Some((FilterScope::Line, "date")));
        assert_eq!(split_filter("'<,'>!tr a-z A-Z"), Some((FilterScope::Selection, "tr a-z A-Z")));
        assert_eq!(split_filter("s/a/b/"), None, "a substitute is not a filter");
        assert_eq!(split_filter("%!"), None, "a range with no command is not one either");

        if cfg!(windows) {
            return; // `sort` and `tr` are not what they are here.
        }

        // The whole file.
        let (_d, mut app) = viewer_on("c\nb\na\n");
        app.run_substitute("%!sort");
        assert_eq!(viewer_lines(&app), vec!["a", "b", "c"], "sorted in place");

        // One undo puts the file back — the filter is one step, not three.
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app), vec!["c", "b", "a"], "one undo, whole filter");

        // **A failure leaves it exactly as it was**, and says why.
        app.run_substitute("%!echo nope >&2; exit 3");
        assert_eq!(viewer_lines(&app), vec!["c", "b", "a"], "untouched");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("nope"), "the command's own words: {said:?}");

        // One line, where the cursor is.
        let (_d, mut app) = viewer_on("one\ntwo\nthree\n");
        app.handle_key(key('j')).unwrap();
        app.run_substitute(".!tr a-z A-Z");
        assert_eq!(viewer_lines(&app), vec!["one", "TWO", "three"], "only the cursor's line");

        // The selection, and a filter that returns fewer lines than it took.
        let (_d, mut app) = viewer_on("a\na\nb\nkeep\n");
        app.handle_key(key('V')).unwrap();
        app.handle_key(key('j')).unwrap();
        app.handle_key(key('j')).unwrap();
        app.run_substitute("'<,'>!sort -u");
        assert_eq!(viewer_lines(&app), vec!["a", "b", "keep"], "three lines became two");
    }

    #[test]
    fn the_viewer_edits_and_saves_a_text_file() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("note.txt");
        std::fs::write(&file, "hello\nworld\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "note.txt").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);

        // Enter edit mode and type at the start of line 1.
        app.handle_key(key('i')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "editing started");
        for c in "AB".chars() {
            app.handle_key(key(c)).unwrap();
        }
        // A newline splits the line.
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "buffer is dirty");

        // Ctrl+S writes it back.
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { dirty: false, .. }), "saved → clean");
        let on_disk = std::fs::read_to_string(&file).unwrap();
        assert_eq!(on_disk, "AB\nhello\nworld\n", "edit persisted: {on_disk:?}");

        // Esc leaves edit mode; `:q` closes (nothing unsaved now).
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: false, .. }));
        quit_viewer_discarding(&mut app);
        assert!(matches!(app.popup, Popup::None));
    }

    /// The normal-mode change set: dd/x/J/D mutate in place, o opens a line
    /// and drops into insert, and `u` walks it all back — one unit per change,
    /// with `dirty` clearing once the stack drains to the original.
    #[test]
    fn viewer_normal_mode_operators_edit_and_undo() {
        let (_d, mut app) = viewer_on("alpha\nbravo\ncharlie\n");

        // dd deletes the line under the cursor.
        app.handle_key(key('d')).unwrap();
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), ["bravo", "charlie"], "dd removed line 0");

        // x deletes the character under the cursor.
        app.handle_key(key('x')).unwrap();
        assert_eq!(viewer_lines(&app)[0], "ravo", "x ate the b");

        // `gJ` joins the next line up. (`J` is the window's key for the
        // shell below; `:combine` is the one that adds a space.)
        app.handle_key(key('g')).unwrap();
        app.handle_key(key('J')).unwrap();
        assert_eq!(viewer_lines(&app), ["ravocharlie"], "gJ joined");

        // o opens a line below and enters insert mode; typing lands there.
        app.handle_key(key('o')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "o → insert mode");
        app.handle_key(key('z')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(viewer_lines(&app), ["ravocharlie", "z"]);

        // u, u, u, u: each change was one unit (the whole o-session is one).
        for expect in [
            vec!["ravocharlie".to_string()],
            vec!["ravo".into(), "charlie".into()],
            vec!["bravo".into(), "charlie".into()],
            vec!["alpha".into(), "bravo".into(), "charlie".into()],
        ] {
            app.handle_key(key('u')).unwrap();
            assert_eq!(viewer_lines(&app), expect);
        }
        assert!(
            matches!(app.popup, Popup::Viewer { dirty: false, .. }),
            "undone to the original → clean, so Esc closes without a warning"
        );

        // One more u: nothing left, and it says so rather than scrolling.
        app.handle_key(key('u')).unwrap();
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains("oldest") || msg.contains("戻れません"), "says so: {msg}");
    }

    /// **`c` の「消す」と「打つ」は1つの変更である。** vim では `ciwX<Esc>` の後の
    /// `u` は1回で元の単語に戻る。ウィンドウ版の monaco-vim はここを2手に割っていて、
    /// 揃えた（`gui/renderer/vimtext.js` の `vimUndo`）。端末版が正なので、端末版の試験も
    /// 同じ形で縛る。2つ重ねてから戻し、行き過ぎないことまで見る。
    #[test]
    fn a_change_and_what_is_typed_after_it_undo_as_one() {
        let (_d, mut app) = viewer_on("aa bb\n");
        for k in ['c', 'i', 'w', 'X'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Esc)).unwrap();
        for k in ['w', 'c', 'i', 'w', 'Y'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(viewer_lines(&app), ["X Y"], "2つ重ねた");

        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app), ["X bb"], "u 1回で2つ目の変更だけが戻る");
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app), ["aa bb"], "u 2回で元に戻る（行き過ぎない）");
    }

    /// **複数行の `ci{` は、括弧を元の行に残して間の1行に打つ。** 本物の vim
    /// （9.1）で確かめた答えである。`{` が行末、`}` が行頭のとき、内側は行単位に
    /// なる。ウィンドウ版の monaco-vim はここで括弧を1行につなぐ。
    /// `di{` は間の行を消して括弧だけを残す。
    #[test]
    fn a_multiline_inner_block_keeps_its_braces_on_their_own_lines() {
        let (_d, mut app) = viewer_on("String joined() {\n    return joinedCache;\n}\n");
        app.handle_key(key('j')).unwrap();
        for k in ['w', 'c', 'i', '{', 'X'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(viewer_lines(&app), ["String joined() {", "X", "}"], "ci{{");

        let (_d, mut app) = viewer_on("String joined() {\n    return joinedCache;\n}\n");
        app.handle_key(key('j')).unwrap();
        for k in ['w', 'd', 'i', '{'] {
            app.handle_key(key(k)).unwrap();
        }
        assert_eq!(viewer_lines(&app), ["String joined() {", "}"], "di{{");
    }

    /// V + d deletes the selected lines; v + d splices within lines.
    #[test]
    fn viewer_visual_delete() {
        let (_d, mut app) = viewer_on("one\ntwo\nthree\nfour\n");
        // V j d: delete lines 0-1.
        app.handle_key(key('V')).unwrap();
        app.handle_key(key('j')).unwrap();
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), ["three", "four"]);

        // v l l d on "three": delete chars 0..=2 → "ee".
        app.handle_key(key('v')).unwrap();
        app.handle_key(key('l')).unwrap();
        app.handle_key(key('l')).unwrap();
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), ["ee", "four"]);

        // u twice restores everything.
        app.handle_key(key('u')).unwrap();
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app), ["one", "two", "three", "four"]);
    }

    /// d and u still scroll on a non-editable view (here: the hex dump), so
    /// the pager reflexes survive where there is nothing to edit.
    #[test]
    fn viewer_d_and_u_still_scroll_where_not_editable() {
        let d = tempfile::tempdir().unwrap();
        // A binary file (NUL bytes) opens as a hex dump, which is not editable.
        let mut bytes = vec![0u8; 4096];
        bytes[1] = 1;
        std::fs::write(d.path().join("blob.bin"), &bytes).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "blob.bin").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);
        assert!(
            matches!(&app.popup, Popup::Viewer { view, editable: true, .. }
                if view.kind == cian_core::viewer::ViewKind::Binary),
            "a hex dump is editable — but as hex (i), not with the text operators"
        );
        let before = match &app.popup {
            Popup::Viewer { line, .. } => *line,
            _ => unreachable!(),
        };
        // `d` is vi's operator now, not a scroll key — Ctrl+D scrolls.
        app.handle_key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL)).unwrap();
        let after = match &app.popup {
            Popup::Viewer { line, .. } => *line,
            _ => unreachable!(),
        };
        assert!(after > before, "Ctrl+D scrolled half a page");
    }

    #[test]
    fn the_viewer_refuses_to_drop_unsaved_edits() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "x\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "a.txt").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);
        app.handle_key(key('i')).unwrap();
        app.handle_key(key('z')).unwrap(); // dirty
        app.handle_key(code(KeyCode::Esc)).unwrap(); // leave edit mode
        // `:q` won't discard unsaved work…
        quit_viewer(&mut app);
        assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "still open, warned");
        // …but `:q!` does.
        quit_viewer_discarding(&mut app);
        assert!(matches!(app.popup, Popup::None), ":q! discards and closes");
    }

    #[test]
    fn the_viewer_line_visual_selects_and_copies_a_range() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "one\ntwo\nthree\nfour\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30); // size viewer_rect so motion works

        // Move to line 1 (two), start line-visual, extend to line 2 (three).
        app.handle_key(key('j')).unwrap();
        app.handle_key(key('V')).unwrap();
        app.handle_key(key('j')).unwrap();
        assert!(
            matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Line), .. }),
            "line-visual is active"
        );
        app.handle_key(key('y')).unwrap();
        assert_eq!(app.message.as_deref(), Some("copied"));
        // Visual ends after the copy; the viewer stays open.
        assert!(matches!(app.popup, Popup::Viewer { visual: None, .. }));
    }

    #[test]
    fn the_viewer_shift_arrow_selects_characters() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "hello world\nsecond\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);

        // Shift+Right three times: a character-wise selection begins at col 0
        // and the cursor advances, extending it.
        for _ in 0..3 {
            app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT)).unwrap();
        }
        match &app.popup {
            Popup::Viewer { visual: Some(ViewVisual::Char), anchor, col, .. } => {
                assert_eq!(*anchor, (0, 0), "anchored where selection began");
                assert_eq!(*col, 3, "cursor advanced three chars");
            }
            other => panic!("expected a char selection, got {:?}", other),
        }
        // A plain motion keeps the vim-style selection; `y` copies and ends it.
        app.handle_key(key('y')).unwrap();
        assert_eq!(app.message.as_deref(), Some("copied"));
        assert!(matches!(app.popup, Popup::Viewer { visual: None, .. }));
    }

    #[test]
    fn the_viewer_alt_arrow_and_alt_drag_select_a_block() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "hello world\nsecond line\nthird row!!\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);

        // Alt+Down then Alt+Right builds a rectangle from the cursor.
        app.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::ALT)).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT)).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT)).unwrap();
        match &app.popup {
            Popup::Viewer { visual: Some(ViewVisual::Block), anchor, line, col, .. } => {
                assert_eq!(*anchor, (0, 0));
                assert_eq!((*line, *col), (1, 2), "block cursor advanced down 1, right 2");
            }
            other => panic!("expected a block selection, got {:?}", other),
        }
        app.handle_key(code(KeyCode::Esc)).unwrap(); // drop the selection

        // Alt+drag also makes a block selection.
        let body = app.viewer_rect;
        let x0 = body.x + app.viewer_gutter;
        let mut down = mouse(MouseEventKind::Down(MouseButton::Left), x0 + 1, body.y);
        down.modifiers = KeyModifiers::ALT;
        app.handle_mouse(down);
        let mut drag = mouse(MouseEventKind::Drag(MouseButton::Left), x0 + 4, body.y + 2);
        drag.modifiers = KeyModifiers::ALT;
        app.handle_mouse(drag);
        assert!(matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Block), .. }),
            "alt-drag makes a block selection");
    }

    #[test]
    fn the_viewer_mouse_drag_selects_characters() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "hello world\nsecond line\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);
        let body = app.viewer_rect;
        let x0 = body.x + app.viewer_gutter;
        // Press on (line 0, char 2), drag to (line 0, char 8): a char selection.
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), x0 + 2, body.y));
        app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), x0 + 8, body.y));
        match &app.popup {
            Popup::Viewer { visual: Some(ViewVisual::Char), anchor, line, col, .. } => {
                assert_eq!(*anchor, (0, 2), "anchored at the press char");
                assert_eq!((*line, *col), (0, 8), "cursor at the drag char");
            }
            other => panic!("expected a char selection, got {:?}", other),
        }
        // Right-click opens the menu, with the viewer put aside rather than
        // closed — the selection is still there behind it.
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Right), x0 + 8, body.y));
        assert!(matches!(app.popup, Popup::ContextMenu { .. }), "the menu opened");
        assert!(app.viewer_return.is_some(), "the file is waiting behind it");

        // Copy is in it, and means the selection.
        let at = match &app.popup {
            Popup::ContextMenu { items, .. } => {
                items.iter().position(|i| matches!(i, MenuItem::Copy)).expect("Copy is in the menu")
            }
            _ => unreachable!(),
        };
        if let Popup::ContextMenu { cursor, .. } = &mut app.popup {
            *cursor = at;
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.message.as_deref(), Some("copied"));
        assert!(matches!(app.popup, Popup::Viewer { .. }), "and the file came back");

        // Esc out of the menu puts the file back untouched.
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Right), x0 + 8, body.y));
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "back to the file");
        assert!(app.viewer_return.is_none(), "and nothing left waiting");
    }

    #[test]
    fn the_viewer_char_visual_yanks_across_lines() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "abcd\nefgh\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);
        // From (0,1)=b, char-visual to (1,1)=f → "bcd\nef".
        app.handle_key(key('l')).unwrap();
        app.handle_key(key('v')).unwrap();
        app.handle_key(key('j')).unwrap();
        // cursor col follows the goal (1) on line 1.
        let text = if let Popup::Viewer { view, line, col, visual, anchor, .. } = &app.popup {
            assert_eq!((*line, *col), (1, 1));
            let (s, e) = order_pos(*anchor, (*line, *col));
            assert!(visual.is_some());
            viewer_charwise(&view.lines, s, e)
        } else {
            panic!("viewer")
        };
        assert_eq!(text, "bcd\nef");
    }
