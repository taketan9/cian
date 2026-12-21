//! ダイアログ・メニュー・パレット・設定の試験。

use super::*;

    #[test]
    fn shortcuts_save_as_lua_and_legacy_formats_still_migrate() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shortcuts.lua");
        let store = ShortcutStore {
            entries: vec![
                Shortcut::leaf("home".into(), "~/".into()),
                Shortcut::leaf("docs".into(), "https://example.com".into()),
            ],
            path: path.clone(),
        };
        store.save().unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("return {"), "written as Lua:\n{text}");
        assert!(text.contains("name = \"home\""), "written as Lua:\n{text}");
        // Round-trips through the Lua reader the loader uses.
        let back = cian_lua::shortcuts::parse(&text).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].name, "home");

        // A pre-existing YAML/TOML file must still parse, so migration keeps
        // entries for anyone on the old formats.
        let yaml = "shortcuts:\n  - name: srv\n    target: /srv\n";
        let from_yaml: ShortcutsFile = serde_yml::from_str(yaml).unwrap();
        assert_eq!(from_yaml.shortcuts[0].target.as_deref(), Some("/srv"));
        let toml_src = "[[shortcuts]]\nname = \"srv\"\ntarget = \"/srv\"\n";
        let from_toml: ShortcutsFile = toml::from_str(toml_src).unwrap();
        assert_eq!(from_toml.shortcuts[0].target.as_deref(), Some("/srv"));
    }

    #[test]
    fn edit_queues_the_file_for_the_external_editor() {
        let (_d, mut app) = app_with(&["note.txt"]);
        // Put the cursor on the file (index 0 may be the synthetic `..`).
        {
            let p = app.active_pane_mut().unwrap();
            p.cursor = p.entries.iter().position(|e| e.name == "note.txt").unwrap();
        }
        // `:edit` on a file queues it (the main loop runs the editor).
        app.edit_selected_file();
        match &app.pending_edit {
            Some(e) => {
                assert!(e.path.ends_with("note.txt"));
                assert!(
                    matches!(e.kind, crate::edit::EditKind::File { reopen_viewer: false, .. }),
                    ":edit does not re-open the viewer"
                );
            }
            None => panic!("edit was not queued"),
        }

        // From the F3 viewer, `E` queues it and asks to re-open the viewer after.
        app.pending_edit = None;
        app.handle_key(code(KeyCode::F(3))).unwrap();
        for k in [':', 'e', 'd', 'i', 't'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let e = app.pending_edit.as_ref().expect("viewer edit queued");
        assert!(
            matches!(e.kind, crate::edit::EditKind::File { reopen_viewer: true, .. }),
            "viewer edit re-opens the viewer"
        );
        assert!(matches!(app.popup, Popup::None), "viewer stepped aside");
    }

    /// A second slash opens the fuzzy finder.
    ///
    /// The finder was good and had no key at all — `:file` was the only way in.
    /// A slash cannot appear in a filename on any platform (the separator on
    /// Unix, illegal on Windows) and the filter matches names alone, so a
    /// leading slash was input that could never match: free to give a meaning,
    /// and the meaning writes itself. One narrows what is here, two looks
    /// underneath.
    #[test]
    fn a_second_slash_opens_the_fuzzy_finder() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub/deep.txt"), "x").unwrap();
        std::fs::write(d.path().join("top.txt"), "x").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.handle_key(key('/')).unwrap();
        assert_eq!(app.mode, Mode::Filter, "one slash narrows this listing");
        app.handle_key(key('/')).unwrap();
        assert_eq!(app.mode, Mode::Normal, "the second left the filter behind");
        assert!(
            matches!(app.popup, Popup::Palette { .. }),
            "the finder should be open, got {:?}",
            app.popup
        );
        // The tree arrives from a worker, the way the main loop takes it.
        drain_file_scan(&mut app);
        let Popup::Palette { items, .. } = &app.popup else {
            panic!("the finder closed, got {:?}", app.popup)
        };
        assert!(
            items.iter().any(|i| i.label.contains("deep.txt")),
            "and it reaches below this directory: {:?}",
            items.iter().map(|i| &i.label).collect::<Vec<_>>(),
        );

        // A slash typed *into* a filter is still a slash — only the first one
        // means this.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.handle_key(key('/')).unwrap();
        app.handle_key(key('t')).unwrap();
        app.handle_key(key('/')).unwrap();
        assert_eq!(app.mode, Mode::Filter, "still filtering");
        assert_eq!(app.filter_buffer, "t/", "the slash went into the query");
    }

    /// Ctrl+Shift+P opens the palette and Ctrl+P the finder — including when
    /// the terminal spells the first one as a lowercase p with Shift reported
    /// alongside, which would otherwise have been swallowed by the second.
    #[test]
    fn the_palette_and_the_finder_do_not_take_each_others_key() {
        let ctrl_shift = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL | KeyModifiers::SHIFT);

        // The capital spelling.
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(ctrl_shift('P')).unwrap();
        assert!(
            matches!(&app.popup, Popup::Palette { kind: PaletteKind::Commands, .. }),
            "Ctrl+Shift+P is the palette, got {:?}",
            app.popup,
        );

        // …and the lowercase-with-Shift spelling, which reaches the same arm.
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(ctrl_shift('p')).unwrap();
        assert!(
            matches!(&app.popup, Popup::Palette { kind: PaletteKind::Commands, .. }),
            "the other spelling too, got {:?}",
            app.popup,
        );

        // Plain Ctrl+P is still the finder.
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL)).unwrap();
        assert!(
            matches!(&app.popup, Popup::Palette { kind: PaletteKind::File, .. }),
            "Ctrl+P is the finder, got {:?}",
            app.popup,
        );

        // Ctrl+, is the palette as well.
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(KeyEvent::new(KeyCode::Char(','), KeyModifiers::CONTROL)).unwrap();
        assert!(matches!(&app.popup, Popup::Palette { kind: PaletteKind::Commands, .. }));
    }

    /// `:each` builds shell lines from filenames, and the guard has to hold —
    /// the line goes straight into the live shell.
    ///
    /// It rejected only a double quote. A POSIX shell expands `$` and a
    /// backtick *inside* double quotes, so a file called `$(id).txt` ran `id`;
    /// a newline in a name would have ended the command and begun another.
    #[test]
    fn each_will_not_let_a_filename_become_a_command() {
        use std::path::PathBuf;
        let p = |s: &str| PathBuf::from(s);

        // The shapes that must never reach a shell.
        for bad in ["$(id).txt", "`whoami`.txt", "say \"hi\".txt", "two\nlines.txt"] {
            let (lines, skipped) = crate::actions::each_lines("echo {}", &[p(bad)]);
            assert!(lines.is_empty(), "{bad:?} was let through as {lines:?}");
            assert_eq!(skipped, 1, "and counted as skipped");
        }

        // A backslash stays: on Windows it is the path separator, and with the
        // four above gone it can no longer escape anything dangerous.
        let (lines, skipped) = crate::actions::each_lines("echo {}", &[p(r"C:\Users\a.txt")]);
        assert_eq!(skipped, 0, "a Windows path is usable");
        assert_eq!(lines, vec![r#"echo "C:\Users\a.txt""#.to_string()]);

        // The ordinary jobs still work: `{}` substitutes, and without it the
        // path is appended.
        let (lines, _) = crate::actions::each_lines("wc -l {}", &[p("/tmp/a b.txt")]);
        assert_eq!(lines, vec![r#"wc -l "/tmp/a b.txt""#.to_string()], "spaces are quoted");
        let (lines, _) = crate::actions::each_lines("file", &[p("/tmp/x.txt")]);
        assert_eq!(lines, vec![r#"file "/tmp/x.txt""#.to_string()], "appended with no placeholder");

        // A mixed selection runs what it can and counts what it could not.
        let (lines, skipped) =
            crate::actions::each_lines("echo {}", &[p("/tmp/ok.txt"), p("/tmp/$(id).txt")]);
        assert_eq!(lines.len(), 1);
        assert_eq!(skipped, 1);
    }

    /// The operation queue: the only way to call off a copy that is already
    /// running, and it had no test.
    ///
    /// Row 0 is the runner — drawn as "(nothing running)" when there is none —
    /// and rows below are the waiting line, so `x` on row `n` removes queue
    /// item `n - 1`. The renderer and the handler agree about that; what they
    /// did not agree about was row 0 with nothing running, where `x` did
    /// nothing and said nothing.
    #[test]
    fn the_queue_removes_the_line_the_cursor_is_on() {
        let (_d, mut app) = app_with(&["a.txt"]);
        for label in ["first", "second"] {
            app.op_queue.push_back(crate::QueuedOp {
                label,
                work: Box::new(|_| Default::default()),
                retries: 0,
            });
        }
        run_cmd(&mut app, "queue");
        assert!(matches!(app.popup, Popup::OpQueue { cursor: 0 }), "{:?}", app.popup);

        // Row 0 with nothing running says so rather than doing nothing.
        app.handle_key(key('x')).unwrap();
        assert_eq!(app.op_queue.len(), 2, "nothing was removed");
        let said = app.message.clone().unwrap_or_default();
        assert!(!said.is_empty(), "and it said why: {said:?}");

        // Row 1 is the first waiting line.
        app.handle_key(key('j')).unwrap();
        app.handle_key(key('x')).unwrap();
        assert_eq!(app.op_queue.len(), 1, "one left");
        assert_eq!(app.op_queue[0].label, "second", "the right one went");

        // The cursor cannot walk past the end.
        for _ in 0..5 {
            app.handle_key(key('j')).unwrap();
        }
        assert!(matches!(app.popup, Popup::OpQueue { cursor: 1 }), "clamped: {:?}", app.popup);
    }

    /// Every switch says what it did. Three of them changed something and
    /// reported nothing, so the only sign was the row's own state text — and
    /// two of those can *refuse*, which from the menu looked identical to the
    /// key not working.
    #[test]
    fn every_switch_says_what_it_did() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // The cloud switch is a *process-wide* setting, and these tests run in
        // parallel — flipping it here reached into whichever other test was
        // reading it at the time. Put back exactly as found.
        let cloud_was = cian_core::cloud::include();
        let rows = app.toggle_rows();
        for (i, (id, label, ..)) in rows.iter().enumerate() {
            // Language flips the whole interface, including these labels;
            // it is checked on its own elsewhere.
            if *id == crate::toggles::ToggleId::Lang {
                continue;
            }
            app.popup = Popup::Toggles { cursor: i };
            app.message = None;
            app.toggles_apply();
            assert!(
                app.message.is_some(),
                "\"{label}\" changed something and said nothing",
            );
        }
        cian_core::cloud::set_include(cloud_was);
    }

    /// `?` is a character people type. The manual only opens when the key is a
    /// key — it used to open from inside the `:` command line and the `/`
    /// filter, which made a `?` impossible to type into either.
    #[test]
    fn question_mark_is_a_character_while_typing() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(key(':')).unwrap();
        assert_eq!(app.mode, Mode::Command);
        for c in "grep foo?".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert_eq!(app.mode, Mode::Command, "still at the command line");
        assert_eq!(app.command_buffer, "grep foo?", "the ? was typed");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // The filter too.
        app.start_filter();
        assert_eq!(app.mode, Mode::Filter);
        for c in "a??.txt".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert_eq!(app.mode, Mode::Filter, "still filtering");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // And it still opens the manual when it is a key.
        app.handle_key(key('?')).unwrap();
        assert!(!matches!(app.popup, Popup::None), "? opened the manual from normal mode");
    }

    /// The pane's `f` search box discards Ctrl+<key> rather than typing its
    /// bare letter — Ctrl+V used to put a "v" in the box.
    #[test]
    fn the_search_box_does_not_type_control_keys() {
        let (_d, mut app) = app_with(&["alpha.txt", "beta.txt"]);
        app.start_search();
        app.handle_key(key('a')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL)).unwrap();
        match &app.popup {
            Popup::Search { buffer } => assert_eq!(buffer, "a", "the Ctrl+V typed nothing"),
            other => panic!("the search box should be open, got {other:?}"),
        }
    }

    /// With a Japanese IME on, punctuation arrives full-width: `：` for the
    /// colon key, `／` for slash. Where a keystroke is a command that is still
    /// the key being pressed, so it opens what the key opens — but text must
    /// arrive exactly as typed, because a name may hold those characters on
    /// purpose (and on Windows, must).
    #[test]
    fn ime_punctuation_works_as_a_command_but_never_inside_text() {
        use crate::util::{fold_ime_key, fold_ime_word};
        assert_eq!(fold_ime_key('：'), Some(':'));
        assert_eq!(fold_ime_key('／'), Some('/'));
        assert_eq!(fold_ime_key('？'), Some('?'));
        assert_eq!(fold_ime_key('ｑ'), Some('q'));
        assert_eq!(fold_ime_key('・'), Some('/'), "the kana layout's slash key");
        assert_eq!(fold_ime_key('あ'), None, "kana is not a key press");
        assert_eq!(fold_ime_word("ｒａｇ"), "rag");

        // In a pane, `：` opens the command line.
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(key('：')).unwrap();
        assert_eq!(app.mode, Mode::Command, "the colon key opened the command line");
        // …and what is typed into it is left alone: this is text.
        app.handle_key(key('：')).unwrap();
        assert_eq!(app.command_buffer, "：", "typed text keeps its full-width form");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // A verb typed with the IME on still runs, since verbs are ASCII.
        app.command_buffer = "ｍａｎ".into();
        app.run_command();
        assert!(matches!(app.popup, Popup::Manual { .. }), "ｍａｎ ran :man");
        app.popup = Popup::None;

        // A rename keeps every character exactly as typed — folding a
        // full-width colon into a real one would be a different file name,
        // and an illegal one on Windows.
        app.start_rename();
        for c in "メモ：一覧".chars() {
            app.handle_key(key(c)).unwrap();
        }
        match &app.popup {
            Popup::TextInput { buffer, .. } => assert!(
                buffer.ends_with("メモ：一覧"),
                "the name is what was typed: {buffer:?}"
            ),
            other => panic!("expected the rename prompt, got {other:?}"),
        }
    }

    /// "Close, but not quite" — the third answer to a proposed command. It used
    /// to be yes or no, so an almost-right command had to be asked for again
    /// from nothing.
    #[test]
    fn a_proposed_command_can_be_sent_back_for_another_try() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.popup = Popup::AiShellConfirm {
            command: "rm -rf /tmp/logs".into(),
            description: "clear the logs".into(),
        };
        app.handle_key(code(KeyCode::Char('r'))).unwrap();
        let Popup::TextInput { kind, .. } = &app.popup else {
            panic!("r should open the adjust prompt, got {:?}", app.popup)
        };
        match kind {
            InputKind::AiShellRefine { description, rejected } => {
                assert_eq!(description, "clear the logs", "the original request came along");
                assert_eq!(rejected, "rm -rf /tmp/logs", "and so did the command being rejected");
            }
            other => panic!("wrong kind: {other:?}"),
        }
        // Saying nothing puts the command back rather than asking the model to
        // interpret silence.
        app.handle_key(code(KeyCode::Enter)).unwrap();
        match &app.popup {
            Popup::AiShellConfirm { command, .. } => assert_eq!(command, "rm -rf /tmp/logs"),
            other => panic!("an empty note should restore the command, got {other:?}"),
        }
    }

    /// A bookmark that could not be written says so. Adding one reported a
    /// failed save; deleting one and making a group did not — the list on
    /// screen changed, the file did not, and the next launch had the old
    /// bookmarks back with no hint why.
    #[test]
    fn a_bookmark_that_cannot_be_saved_says_so() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // A path that cannot be written to: the "directory" is a file.
        let blocked = app.active_pane().unwrap().cwd.join("a.txt").join("shortcuts.lua");
        app.shortcuts.path = blocked;
        app.shortcuts.entries = vec![
            Shortcut { name: "one".into(), target: Some("/tmp".into()), children: None },
            Shortcut { name: "two".into(), target: Some("/tmp".into()), children: None },
        ];

        // Delete the first — the path that used to swallow it.
        app.popup = Popup::Shortcuts {
            entries: app.shortcuts.entries.clone(),
            cursor: 0,
            path: vec![],
        };
        // `d` asks first now — see `shortcut_delete_asks`. The save it cannot
        // do happens after the yes.
        app.handle_key(key('d')).unwrap();
        app.handle_key(key('y')).unwrap();
        match &app.popup {
            Popup::Notice { lines } => {
                let text = lines.join(" ");
                assert!(
                    text.contains("could not be saved") || text.contains("保存できませんでした"),
                    "it says so: {text}",
                );
                assert!(text.contains(":where"), "and where it would have gone: {text}");
            }
            other => panic!("expected a notice, got {other:?}"),
        }
    }

    /// Ctrl+G opens the grep, as it does in Sakura. Ctrl+F was already the
    /// key here; the two are the same prompt, so neither has to be the one
    /// remembered.
    #[test]
    fn ctrl_g_greps_the_way_ctrl_f_does() {
        for k in ['f', 'g'] {
            let (_d, mut app) = app_with(&["a.txt"]);
            app.handle_key(KeyEvent::new(KeyCode::Char(k), KeyModifiers::CONTROL)).unwrap();
            assert!(
                matches!(
                    app.popup,
                    Popup::TextInput { kind: InputKind::GrepRecursive, .. }
                ),
                "Ctrl+{k} opened the grep, got {:?}",
                app.popup,
            );
        }
    }

    /// Every preset in the gallery resolves, and every one of them paints a
    /// dialog surface on the same side of the line as its page — a light
    /// theme with a dark menu is the thing this replaced.
    #[test]
    fn every_preset_resolves_and_its_dialogs_match_its_page() {
        use crate::theme::{theme_preset, THEME_NAMES};
        let lum = |c: Color| match c {
            Color::Rgb(r, g, b) => (299 * r as i32 + 587 * g as i32 + 114 * b as i32) / 1000,
            _ => -1,
        };
        for name in THEME_NAMES {
            let t = theme_preset(name).unwrap_or_else(|| panic!("{name} does not resolve"));
            let Some(base) = t.base_bg else { continue }; // `default` keeps the terminal's
            let (page, dialog) = (lum(base), lum(t.popup_bg));
            assert!(
                (page > 140) == (dialog > 140),
                "{name}: a {} page with a {} dialog",
                if page > 140 { "light" } else { "dark" },
                if dialog > 140 { "light" } else { "dark" },
            );
        }
        // …and the five that were asked for are among them.
        for name in ["monokai-pro", "ayu-dark", "ayu-light", "bluloco-light", "bearded", "nord"] {
            assert!(THEME_NAMES.contains(&name), "{name} is in the gallery");
            assert!(theme_preset(name).is_some(), "{name} resolves");
        }
    }

    /// A binding can name its modifiers, so a shortcut whose Ctrl key the
    /// terminal keeps can be moved somewhere the terminal will deliver.
    #[test]
    fn a_keymap_entry_can_carry_a_modifier() {
        use crate::theme::parse_key_spec;
        assert_eq!(parse_key_spec("x"), Some(('x', KeyModifiers::NONE)));
        assert_eq!(parse_key_spec("alt+g"), Some(('g', KeyModifiers::ALT)));
        assert_eq!(parse_key_spec("ctrl+f"), Some(('f', KeyModifiers::CONTROL)));
        assert_eq!(parse_key_spec(" Option+G "), Some(('G', KeyModifiers::ALT)));
        // Shift folds into the character: terminals disagree about reporting
        // both, and the uppercase letter already says it.
        assert_eq!(parse_key_spec("shift+s"), Some(('S', KeyModifiers::NONE)));
        for bad in ["", "alt+", "hyper+g", "alt+gg", "+"] {
            assert!(parse_key_spec(bad).is_none(), "{bad:?} should be refused");
        }

        // …and it drives the real key handling.
        let (_d, mut app) = app_with_keymaps(&["a.txt"], vec![("alt+g", "grep_recursive".into())]);
        app.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::ALT)).unwrap();
        assert!(
            matches!(&app.popup, Popup::TextInput { kind: InputKind::GrepRecursive, .. }),
            "Alt+g opened the grep prompt, got {:?}",
            app.popup,
        );
        // The unmodified key is untouched.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.handle_key(key('g')).unwrap();
        assert!(!matches!(&app.popup, Popup::TextInput { kind: InputKind::GrepRecursive, .. }));
    }

    /// `b` tucks the progress popup away and the keyboard works again while
    /// the op runs in the background.
    #[test]
    fn the_progress_popup_can_be_backgrounded() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt"]);
        app.start_op("copying", move |_ctl| {
            std::thread::sleep(Duration::from_millis(150));
            OpReport { ok: 1, ..Default::default() }
        });
        // While the bar shows, ordinary keys are owned by it…
        let before = app.active_pane().unwrap().cursor;
        app.handle_key(key('j')).unwrap();
        assert_eq!(app.active_pane().unwrap().cursor, before, "modal while the bar shows");
        // …`b` backgrounds it, and the same key now moves the cursor.
        app.handle_key(key('b')).unwrap();
        assert!(app.op_bar_hidden);
        app.handle_key(key('j')).unwrap();
        assert_ne!(app.active_pane().unwrap().cursor, before, "keyboard is live again");
        drain_op_job(&mut app);
        assert!(!app.op_bar_hidden, "reset once the queue drains");
    }

    /// Regression: a keypress arriving in the tiny window after a background op
    /// finished but before its result was polled used to be swallowed by the
    /// "Esc only while an op runs" gate — so a second copy right after the first
    /// appeared to need two presses. handle_key must land a finished op first.
    #[test]
    fn a_key_right_after_an_op_finishes_is_not_swallowed() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // Start a trivial op and let its worker report Done — but do NOT poll it,
        // exactly as the event loop leaves it while blocked on the next input.
        app.start_op("copying", |_ctl| cian_core::ops::OpReport::default());
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(app.op_job.is_some(), "job still flagged in-flight (unpolled)");

        // The next keypress must be acted on, not eaten: `c` opens the copy
        // confirmation, and the finished op is landed in the same step.
        app.handle_key(key('c')).unwrap();
        assert!(app.op_job.is_none(), "the finished op was landed, not left blocking");
        assert!(
            matches!(app.popup, Popup::ConfirmTransfer { .. }),
            "the copy key was handled: {:?}",
            app.popup
        );
    }

    #[test]
    fn count_reports_files_and_steps() {
        let (d, mut app) = app_with(&[]);
        std::fs::write(d.path().join("a.rs"), "fn main() {}\n\n// note\nlet x = 1;\n").unwrap();
        std::fs::write(d.path().join("b.rs"), "let y = 2;\n").unwrap();
        std::fs::write(d.path().join("skip.txt"), "not counted\n").unwrap();
        app.count_opts = cian_core::count::Options {
            extensions: vec!["rs".into()],
            ..Default::default()
        };
        // Reload, then mark the two .rs files: `:count` counts the marked
        // entries (or, unmarked, the one under the cursor) — not the whole dir.
        app.reload_both();
        {
            let p = app.active_pane_mut().unwrap();
            for i in 0..p.entries.len() {
                if p.entries[i].name.ends_with(".rs") {
                    p.toggle_mark_at(i);
                }
            }
        }
        app.start_count();
        assert!(app.count_job.is_some(), "count started on a worker");

        // Wait for the worker, then let poll install the report.
        for _ in 0..200 {
            if app.poll_count() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        match &app.popup {
            Popup::Notice { lines } => {
                let text = lines.join("\n");
                assert!(text.contains("2"), "two rs files: {text}");
                assert!(text.to_lowercase().contains("step"), "shows a step line: {text}");
                assert!(!text.contains("not counted"), "txt excluded");
            }
            _ => panic!("no count notice: {:?}", app.popup),
        }
    }

    /// Opened from the command line there is nothing underneath, so Esc closes.
    #[test]
    fn a_report_with_nothing_behind_it_just_closes() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.popup = Popup::Report {
            title: " r ".into(),
            lines: vec!["x".into()],
            scroll: 0,
            back: Box::new(Popup::None),
        };
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::None));
    }

    /// The whole duplicate flow: scan a dir with two identical files, wait for
    /// the worker, and check the review pre-selects the redundant copy.
    #[test]
    fn dupe_scan_finds_copies_and_preselects_all_but_one() {
        let (d, mut app) = app_with(&["one.txt", "two.txt", "unique.txt"]);
        std::fs::write(d.path().join("one.txt"), b"same bytes here").unwrap();
        std::fs::write(d.path().join("two.txt"), b"same bytes here").unwrap();
        std::fs::write(d.path().join("unique.txt"), b"different").unwrap();
        app.reload_active();

        app.start_dupes();
        assert!(app.dupes_job.is_some(), "scan running on a worker");
        let start = Instant::now();
        while app.dupes_job.is_some() && start.elapsed() < Duration::from_secs(10) {
            app.poll_dupes_job();
            std::thread::sleep(Duration::from_millis(5));
        }
        let Popup::DupeReview { items, .. } = &app.popup else {
            panic!("expected the dupe review, got {:?}", app.popup)
        };
        // Two identical files → one group of two; exactly one is pre-checked.
        assert_eq!(items.len(), 2, "the duplicate pair (unique.txt omitted)");
        assert_eq!(items.iter().filter(|i| i.selected).count(), 1, "keep one, check the other");
        assert_eq!(items.iter().filter(|i| i.keeper).count(), 1);

        // Approving hands the checked copy to the delete confirmation.
        app.handle_key(code(KeyCode::Enter)).unwrap();
        match &app.popup {
            Popup::ConfirmDelete { targets } => assert_eq!(targets.len(), 1),
            other => panic!("expected delete confirm, got {:?}", other),
        }
    }

    /// Every `:command` the manual and the palette name has to be one the
    /// dispatcher answers to. The names have been pruned twice now, and a
    /// pruned name leaves no trace in the code — the manual keeps advertising
    /// it and the user gets "unknown command". Reading the dispatcher's own
    /// source for the set of names it matches on is blunt, but it is the only
    /// list that cannot drift from what actually runs.
    #[test]
    fn the_manual_never_names_a_command_that_does_not_exist() {
        // The dispatcher is in two halves: cian's own commands, and the ex
        // commands the viewer answers while a file is open.
        let src = concat!(include_str!("../commands.rs"), include_str!("../viewer/mod.rs"), include_str!("../viewer/keys.rs"), include_str!("../viewer/tabs.rs"), include_str!("../viewer/textops.rs"), include_str!("../viewer/editing.rs"), include_str!("../viewer/saving.rs"), include_str!("../viewer/vimkeys.rs"), include_str!("../viewer/replacebar.rs"));
        // Every quoted lowercase word in the dispatcher: a superset of the
        // verbs, which is all a membership test needs.
        let mut known: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut rest = src;
        while let Some(i) = rest.find('"') {
            rest = &rest[i + 1..];
            let Some(j) = rest.find('"') else { break };
            let word = &rest[..j];
            if !word.is_empty()
                && word.chars().all(|c| c.is_ascii_lowercase() || c == '.' || c.is_ascii_digit())
            {
                known.insert(word.to_string());
            }
            rest = &rest[j + 1..];
        }
        // Commands the dispatcher reaches by another route rather than by a
        // quoted name of its own.
        for extra in ["notepad", "vim"] {
            known.insert(extra.to_string());
        }

        // Pull `:name` out of a line of prose, in either language.
        let named = |text: &str| -> Vec<String> {
            let mut out = Vec::new();
            let b: Vec<char> = text.chars().collect();
            let mut i = 0;
            while i < b.len() {
                if b[i] == ':' {
                    let start = i + 1;
                    let mut end = start;
                    while end < b.len() && (b[end].is_ascii_lowercase() || b[end] == '.') {
                        end += 1;
                    }
                    // A bare `:` (the prompt itself) and `http:` are not
                    // names. Neither is a name made of nothing but dots:
                    // `:.!date` is vi's filter, where the dot is the *range*
                    // (this line) and the command is what follows the bang.
                    // Dots inside a name still count — `:tar.gz` is one.
                    let is_range = b[start..end].iter().all(|c| *c == '.');
                    if end > start && !is_range && (i == 0 || b[i - 1] != '/') {
                        out.push(b[start..end].iter().collect());
                    }
                    i = end;
                } else {
                    i += 1;
                }
            }
            out
        };

        let mut missing: Vec<String> = Vec::new();
        for line in crate::manual_lines(&HashMap::new(), Lang::En) {
            for name in named(&line) {
                if !known.contains(&name) {
                    missing.push(format!("manual: :{name}"));
                }
            }
        }
        for (verb, _, _) in crate::palette::command_list() {
            if !known.contains(*verb) {
                missing.push(format!("palette: :{verb}"));
            }
        }
        // The two READMEs are the first thing anyone reads, and nothing holds
        // them to the code at all — `:coding` sat in both for as long as it
        // took someone to type it.
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("the workspace root");
        for doc in ["README.md", "README.ja.md"] {
            let text = std::fs::read_to_string(root.join(doc)).expect("a readme");
            for name in named(&text) {
                // `:s/…`, `:g/…` and `:v/…` are matched on their pattern, not
                // on a name; `:cq` is typed in the user's own vim, which is
                // what cian reads the exit code of.
                if matches!(name.as_str(), "s" | "g" | "v" | "cq") {
                    continue;
                }
                if !known.contains(&name) {
                    missing.push(format!("{doc}: :{name}"));
                }
            }
        }
        missing.sort();
        missing.dedup();
        assert!(missing.is_empty(), "named but not answered: {missing:?}");
    }

    /// Every entry the manual holds reaches the eye. It used to be cut to the
    /// popup's width, and 75 of its 195 entries were long enough to lose their
    /// ending — a key list you have to guess at is not a key list.
    #[test]
    fn the_manual_never_cuts_an_entry_short() {
        let lines = crate::manual_lines(&HashMap::new(), Lang::Ja);
        assert!(lines.iter().any(|l| crate::util::width(l) > 100), "the long ones are the point");
        for w in [40usize, 56, 76, 100, 120] {
            for line in &lines {
                let rows = crate::util::wrap_hanging(line, w);
                for r in &rows {
                    assert!(crate::util::width(r) <= w, "at {w}: {r:?} from {line:?}");
                }
                // Put back together, the rows are the entry that went in.
                // The indent is asked for rather than counted: a continuation
                // may legitimately open on a space of its own.
                let hang = crate::util::column_gap(line)
                    .map(|(_, col)| col)
                    .filter(|col| col * 2 < w)
                    .unwrap_or(0);
                let rebuilt: String = rows
                    .iter()
                    .enumerate()
                    .map(|(i, r)| if i == 0 { r.as_str() } else { &r[hang..] })
                    .collect();
                assert_eq!(&rebuilt, line, "at {w}, an entry came back changed");
            }
        }
    }

    /// The finder used to walk the whole tree on the main loop before drawing
    /// a row, so opening it on a deep tree or a network drive was a freeze
    /// with nothing on screen. It opens first and fills in behind.
    #[test]
    fn the_file_finder_opens_before_it_has_looked() {
        let (d, mut app) = app_with(&["a.txt"]);
        let deep = d.path().join("one/two/three");
        std::fs::create_dir_all(&deep).unwrap();
        for i in 0..40 {
            std::fs::write(deep.join(format!("f{i}.txt")), b"").unwrap();
        }
        app.start_file_finder();
        // Open already, with the walk still out.
        assert!(
            matches!(app.popup, Popup::Palette { kind: PaletteKind::File, .. }),
            "the picker is up before the tree has been read"
        );
        assert!(app.file_scan.is_some(), "and the walk is in flight");
        // Nothing from the tree yet — this is what "before it has looked"
        // means, and what the old synchronous walk could not do.
        let Popup::Palette { items, .. } = &app.popup else { panic!("no picker") };
        assert!(items.is_empty(), "opened on the recent files alone, got {items:?}");

        drain_file_scan(&mut app);
        let Popup::Palette { items, .. } = &app.popup else { panic!("the picker closed") };
        assert!(
            items.iter().any(|i| i.label.contains("f39.txt")),
            "the tree arrived: {} rows",
            items.len()
        );
        assert!(items.iter().any(|i| i.label.contains("a.txt")), "including the shallow ones");
    }

    /// Leaving the picker ends the walk. Reading a network drive to the end
    /// for a list nobody will see is the case this is for.
    #[test]
    fn closing_the_finder_calls_off_the_walk() {
        let (d, mut app) = app_with(&["a.txt"]);
        for i in 0..30 {
            std::fs::write(d.path().join(format!("f{i}.txt")), b"").unwrap();
        }
        app.start_file_finder();
        assert!(app.file_scan.is_some(), "a walk is out");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(!matches!(app.popup, Popup::Palette { .. }), "the picker closed");
        app.poll_file_scan();
        assert!(app.file_scan.is_none(), "and the walk was called off");
    }

    /// Rows arriving under the cursor must not move it. The finder ranks again
    /// on every batch, and the plain refilter puts the cursor back at the top.
    #[test]
    fn arriving_rows_do_not_move_the_cursor() {
        let (d, mut app) = app_with(&["a.txt"]);
        for i in 0..40 {
            std::fs::write(d.path().join(format!("f{i}.txt")), b"").unwrap();
        }
        app.start_file_finder();
        drain_file_scan(&mut app);
        // Put the cursor on a row that is not the first.
        let Popup::Palette { shown, cursor, .. } = &mut app.popup else { panic!("no picker") };
        assert!(shown.len() > 3, "enough rows to move within");
        *cursor = 3;
        let on = shown[3];
        app.palette_refilter_keeping_cursor();
        let Popup::Palette { shown, cursor, .. } = &app.popup else { panic!("no picker") };
        assert_eq!(shown.get(*cursor).copied(), Some(on), "still on the same row");
    }

    /// `:recent` opens the same kind of picker as the finder, so a walk left
    /// over from an `//` closed in the same breath would pour the whole tree
    /// into the list of files actually opened. Both keys land before the loop
    /// polls, so the gap is real.
    #[test]
    fn a_leftover_walk_does_not_pour_into_the_recent_list() {
        let (d, mut app) = app_with(&["a.txt"]);
        for i in 0..60 {
            std::fs::write(d.path().join(format!("f{i}.txt")), b"").unwrap();
        }
        app.recent_files.push(d.path().join("a.txt"));
        app.start_file_finder();
        assert!(app.file_scan.is_some(), "a walk is out");
        // No poll in between: the finder closes and `:recent` opens first.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.start_recent_files();
        assert!(app.file_scan.is_none(), "the walk was called off by the new picker");
        for _ in 0..50 {
            app.poll_file_scan();
        }
        let Popup::Palette { items, .. } = &app.popup else { panic!("no picker") };
        assert_eq!(items.len(), 1, "only what was opened: {:?}", items.iter().map(|i| &i.label).collect::<Vec<_>>());
    }

    /// `:commit`：AI を通さずに、自分で書いたメッセージでコミットする。
    ///
    /// これが無いあいだ、git へのコミットは `:aicommit` の中にしか無かった。
    /// AI に届かない機械では git にコミットできない、ということでもあったので、
    /// **AI を一切用意していない App** で通す。その状態で通ることが、この
    /// 機能の言いたいことそのものである。
    #[test]
    fn commit_writes_the_message_you_typed_without_asking_the_ai() {
        let d = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(d.path()).unwrap();
        let git_ok = std::process::Command::new("git")
            .arg("-C").arg(&dir).args(["init", "-q"]).status()
            .map(|s| s.success()).unwrap_or(false);
        if !git_ok {
            eprintln!("no git; skipping");
            return;
        }
        for kv in [["user.email", "t@example.com"], ["user.name", "Test"]] {
            let _ = std::process::Command::new("git").arg("-C").arg(&dir).args(["config", kv[0], kv[1]]).status();
        }
        std::fs::write(dir.join("a.txt"), "hello\n").unwrap();
        cian_core::git::stage(&dir, &[dir.join("a.txt")]).unwrap();

        // AI の設定は入れない。`config.ai` は None のままである。
        let mut app = App::new(dir.clone(), dir.clone(), en_config()).unwrap();
        app.start_commit();

        // 空の枠が、入力中で開く。
        match &app.popup {
            Popup::CommitMessage { buffer, editing, drafted, .. } => {
                assert!(buffer.is_empty(), "自分で書くので中身は空: {buffer:?}");
                assert!(*editing, "入力中から始まる");
                assert!(!*drafted, "AI の下書きではない");
            }
            other => panic!("コミットの枠が開いていない: {other:?}"),
        }

        for c in "add a.txt".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Esc)).unwrap(); // 編集終了
        app.handle_key(code(KeyCode::Enter)).unwrap(); // コミット

        assert!(matches!(app.popup, Popup::None), "コミット後は閉じる: {:?}", app.popup);
        assert_eq!(cian_core::git::staged_diff(&dir).as_deref(), Some(""), "ステージは空になった");
        let log = std::process::Command::new("git").arg("-C").arg(&dir).args(["log", "-1", "--pretty=%s"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "add a.txt");
    }

    #[test]
    fn mark_command_marks_matching_entries() {
        let (_d, mut app) = app_with(&["a.rs", "b.rs", "c.txt", "readme.md"]);
        app.command_buffer = "mark *.rs".into();
        app.run_command();
        assert_eq!(app.active_pane().unwrap().mark_count(), 2, "two .rs marked");
        // Unmark one class, then all.
        app.command_buffer = "unmark *.rs".into();
        app.run_command();
        assert_eq!(app.active_pane().unwrap().mark_count(), 0);
    }

    /// A refused copy names the cause, and — on Windows — the way out that
    /// actually exists.
    ///
    /// It used to say "run cian as administrator", which is empty advice for
    /// the case that turns up: somebody *already* running as administrator, on
    /// a share whose ACL simply does not name them. What being an
    /// administrator buys there is the backup privilege, and `b` on the retry
    /// is how to spend it.
    #[test]
    fn a_permission_error_explains_the_way_out() {
        let (_d, mut app) = app_with(&["a.rs"]);
        let mut report = OpReport { permission_denied: true, ..Default::default() };
        report.note_error("C:/Program Files/x: Access is denied (os error 5)");
        app.show_op_report(&report);
        let Popup::Notice { lines } = &app.popup else { panic!("expected a notice") };
        assert!(
            lines.iter().any(|l| l.contains("ACL does not grant you access")),
            "the notice names the cause: {lines:?}"
        );
        if cfg!(windows) {
            assert!(
                lines.iter().any(|l| l.contains("backup mode")),
                "and the retry that can get past it: {lines:?}"
            );
            assert!(
                !lines.iter().any(|l| l.contains("Run cian as administrator")),
                "not the advice that is empty for somebody already elevated: {lines:?}"
            );
        }
    }

    #[test]
    fn a_user_keymap_rebinds_and_disables_keys() {
        let (_d, mut app) = app_with_keymaps(
            &["a.rs", "b.rs"],
            vec![
                ("x", "delete".into()), // bind a new key to an action
                ("d", "none".into()),   // and turn the default off
            ],
        );
        // `x` now opens the delete confirm…
        app.handle_key(key('x')).unwrap();
        assert!(matches!(app.popup, Popup::ConfirmDelete { .. }), "x deletes");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        // …while the disabled `d` does nothing.
        app.handle_key(key('d')).unwrap();
        assert!(matches!(app.popup, Popup::None), "d is unbound");
    }

    #[test]
    fn every_action_named_in_the_example_config_resolves() {
        // Guards against the docs drifting from the code: each
        // `set_keymap("k", "action")` in examples/init.lua must name a real
        // action, so a user copying a line always gets a working binding.
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/init.lua");
        let text = std::fs::read_to_string(path).expect("read examples/init.lua");
        let mut checked = 0;
        for line in text.lines() {
            // Only the real binding lines (`cian.set_keymap("k", "action")`),
            // not the "key"/"action" placeholder in the section header or the
            // prose examples that have text before the call.
            let trimmed = line.trim_start_matches(['-', ' ']);
            if !trimmed.starts_with("cian.set_keymap(") {
                continue;
            }
            let Some(rest) = trimmed.split_once("set_keymap(").map(|(_, r)| r) else { continue };
            // The action is the second quoted string on the line.
            let quoted: Vec<&str> = rest.split('"').collect();
            if quoted.len() >= 4 {
                let action = quoted[3];
                assert!(
                    action_from_name(action).is_some(),
                    "examples/init.lua names unknown action {:?}",
                    action
                );
                checked += 1;
            }
        }
        assert!(checked > 20, "expected to have checked the documented bindings, got {checked}");
    }

    #[test]
    fn reload_reapplies_the_keymap_live() {
        // reload_config re-applies the theme into the process-wide global, so it
        // must not race the theme tests.
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (_d, mut app) = app_with(&["a.rs"]);
        // No user binding yet: `x` is not delete.
        assert!(!app.keymap.contains_key(&('x', KeyModifiers::NONE)));
        // Point CIAN_CONFIG_DIR at a temp config that binds x -> delete, then
        // reload — the running app should pick it up without a restart.
        let cfgdir = tempfile::tempdir().unwrap();
        std::fs::write(
            cfgdir.path().join("init.lua"),
            "cian.set_keymap(\"x\", \"delete\")\n",
        )
        .unwrap();
        std::env::set_var("CIAN_CONFIG_DIR", cfgdir.path());
        app.command_buffer = "reload".into();
        app.run_command();
        std::env::remove_var("CIAN_CONFIG_DIR");
        assert_eq!(app.keymap.get(&('x', KeyModifiers::NONE)), Some(&Action::Delete), "reload bound x live");
    }

    #[test]
    fn a_newly_named_action_is_bindable() {
        // `sort` had no bindable name before; confirm it now resolves and works.
        assert_eq!(action_from_name("sort"), Some(Action::Sort));
        let (_d, mut app) = app_with_keymaps(&["a.rs"], vec![("S", "sort".into())]);
        app.handle_key(KeyEvent::new(KeyCode::Char('S'), KeyModifiers::SHIFT)).unwrap();
        assert!(matches!(app.popup, Popup::SortPicker { .. }), "S opens the sort picker");
    }

    #[test]
    fn question_mark_opens_the_manual() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(key('?')).unwrap();
        assert!(matches!(app.popup, Popup::Manual { .. }));
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::None));
    }

    #[test]
    fn ctrl_dot_opens_the_manual() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(KeyEvent::new(KeyCode::Char('.'), KeyModifiers::CONTROL)).unwrap();
        assert!(matches!(app.popup, Popup::Manual { .. }));
    }

    /// The manual reflects `init.lua` overrides rather than a hardcoded list.
    #[test]
    fn manual_lists_user_bound_keys() {
        let mut keymap = HashMap::new();
        keymap.insert(('x', KeyModifiers::NONE), Action::Delete);
        keymap.insert(('g', KeyModifiers::ALT), Action::GrepRecursive);
        let text = manual_lines(&keymap, Lang::En).join("\n");
        assert!(text.contains("d, x"), "user-bound key missing from manual:\n{}", text);
        assert!(text.contains("Alt+g"), "a modified binding is named in full:\n{}", text);
    }

    #[test]
    fn the_manual_defaults_to_english_and_switches_to_japanese() {
        let keymap = HashMap::new();
        let en = manual_lines(&keymap, Lang::En).join("\n");
        assert!(en.contains("key manual"), "English header");
        assert!(en.contains("delete (to trash)"), "English description present");
        let ja = manual_lines(&keymap, Lang::Ja).join("\n");
        assert!(ja.contains("キー一覧"), "Japanese header:\n{ja}");
        assert!(ja.contains("削除（ゴミ箱へ）"), "Japanese description present");

        // The `lang` option drives which one an App shows.
        let (_d, app_en) = app_with(&["a.rs"]);
        assert_eq!(app_en.lang, Lang::En, "default is English");
        let (_d2, app_ja) = app_with_lang(&["a.rs"], "ja");
        assert_eq!(app_ja.lang, Lang::Ja, "lang=ja switches to Japanese");
    }

    #[test]
    fn the_menu_language_toggle_flips_the_interface() {
        let (_d, mut app) = app_with(&["a.txt"]);
        assert_eq!(app.lang, Lang::En, "starts English");
        app.run_menu_item(MenuItem::Lang).unwrap();
        assert_eq!(app.lang, Lang::Ja, "toggled to Japanese");
        // The label reflects the language it switches *to*.
        assert_eq!(MenuItem::Lang.label(Lang::Ja), "Switch to English");
        assert_eq!(MenuItem::Lang.label(Lang::En), "日本語に切替");
        app.run_menu_item(MenuItem::Lang).unwrap();
        assert_eq!(app.lang, Lang::En, "toggled back to English");
    }

    /// Paste is always offered, because it can also take files from the system
    /// clipboard. Hiding it until cian's own register was filled made a file
    /// just copied in Explorer look unpasteable.
    #[test]
    fn clipboard_keys_follow_windows_and_c_is_copy_to_other_pane() {
        let ctrl = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let (_l, _r, mut app) = app_two_dirs(&["a.txt"], &[]);
        app.focus(FocusedPane::Left);
        app.active_pane_mut().unwrap().cursor = 1; // a.txt (0 is `..`)

        // Ctrl+C → Windows-style file-clipboard copy.
        app.handle_key(ctrl('c')).unwrap();
        assert!(matches!(app.file_clip, Some(FileClipboard { op: ClipOp::Copy, .. })), "Ctrl+C copies");

        // Ctrl+X → cut.
        app.handle_key(ctrl('x')).unwrap();
        assert!(matches!(app.file_clip, Some(FileClipboard { op: ClipOp::Cut, .. })), "Ctrl+X cuts");

        // `c` is now "copy to the other pane" (a transfer), not the clipboard.
        app.file_clip = None;
        app.handle_key(key('c')).unwrap();
        assert!(matches!(app.popup, Popup::ConfirmTransfer { op: PendingOp::Copy, .. }), "c copies to the other pane");
        assert!(app.file_clip.is_none(), "c does not touch the file clipboard");
    }

    #[test]
    fn file_menu_offers_the_os_actions_group() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        assert!(items.contains(&MenuItem::OsMenu), "file menu offers the OS group");
        assert!(MenuItem::OsMenu.is_group());
        let kids = app.submenu_children(MenuItem::OsMenu).expect("group has children");
        assert_eq!(
            kids,
            vec![
                MenuItem::OpenDefault,
                MenuItem::OpenWithOs,
                MenuItem::RevealInOs,
                MenuItem::PropertiesOs,
                MenuItem::Back,
            ]
        );
        // The reveal/properties labels adapt to the host OS and are never blank.
        for it in [MenuItem::RevealInOs, MenuItem::PropertiesOs, MenuItem::OpenWithOs] {
            assert!(!it.label(Lang::En).is_empty());
            assert!(!it.label(Lang::Ja).is_empty());
        }
    }

    /// Right-clicking the shell with an empty clipboard used to open nothing
    /// at all; the manual entry means there is always something to show.
    #[test]
    fn file_menu_zone_order_is_consistent() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        let pos = |m: MenuItem| items.iter().position(|i| *i == m).expect("item present");
        // Shortcuts joins the launcher cluster at the top, above the file ops.
        assert!(pos(MenuItem::Shortcuts) < pos(MenuItem::Copy));
        // Copy / paste cluster, then the connect block, then appearance.
        assert!(pos(MenuItem::Copy) < pos(MenuItem::PasteHere));
        assert!(pos(MenuItem::PasteHere) < pos(MenuItem::Ssh));
        assert!(pos(MenuItem::Ssh) < pos(MenuItem::Background));
        // Appearance block in the shared order: background, theme, language.
        assert!(pos(MenuItem::Background) < pos(MenuItem::ThemePick));
        assert!(pos(MenuItem::ThemePick) < pos(MenuItem::Lang));
        // OS group stays last before the footer.
        assert!(pos(MenuItem::Lang) < pos(MenuItem::OsMenu));
        assert!(pos(MenuItem::OsMenu) < pos(MenuItem::Quit));
    }

    /// Multi-file upload asks for each file's chmod in turn: a valid mode
    /// advances, an invalid one re-asks the same file (without losing the
    /// upload), and a blank keeps the server default.
    #[test]
    fn upload_chmod_is_per_file_and_reprompts_on_error() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // Stand in a pending 3-file upload directly (skips the network browser).
        app.scp_pending = Some(crate::ScpPending {
            target: cian_scp::Target {
                host: "h".into(),
                port: 22,
                user: "u".into(),
                password: "p".into(),
            key: None,
            key_pass: None,
            },
            label: "u@h".into(),
            locals: vec![
                std::path::PathBuf::from("/tmp/one.txt"),
                std::path::PathBuf::from("/tmp/two.txt"),
                std::path::PathBuf::from("/tmp/three.txt"),
            ],
        });
        app.scp_upload_modes.clear();

        let set_buf = |app: &mut App, s: &str| {
            if let Popup::TextInput { buffer, cursor, .. } = &mut app.popup {
                *buffer = s.to_string();
                *cursor = buffer.chars().count();
            } else {
                panic!("expected a chmod TextInput, got {:?}", app.popup);
            }
        };

        app.prompt_upload_chmod("/dest".into(), 0);
        match &app.popup {
            Popup::TextInput { kind: InputKind::UploadChmod { idx: 0, .. }, title, .. } => {
                assert!(title.contains("1/3"), "shows file 1 of 3: {title}");
            }
            other => panic!("expected file-1 chmod prompt, got {:?}", other),
        }

        // File 1: a valid mode advances to file 2.
        set_buf(&mut app, "755");
        app.finish_text_input().unwrap();
        assert_eq!(app.scp_upload_modes, vec![Some(0o755)]);
        assert!(matches!(app.popup, Popup::TextInput { kind: InputKind::UploadChmod { idx: 1, .. }, .. }));

        // File 2: an invalid mode re-asks the same file and keeps the pending upload.
        set_buf(&mut app, "zzz");
        app.finish_text_input().unwrap();
        assert!(app.message.as_deref().unwrap_or("").contains("invalid chmod"));
        assert_eq!(app.scp_upload_modes, vec![Some(0o755)], "no mode recorded for the bad entry");
        assert!(matches!(app.popup, Popup::TextInput { kind: InputKind::UploadChmod { idx: 1, .. }, .. }));
        assert!(app.scp_pending.is_some(), "the upload is not dropped on a bad mode");

        // File 2 again: blank keeps the server default and advances to file 3.
        set_buf(&mut app, "");
        app.finish_text_input().unwrap();
        assert_eq!(app.scp_upload_modes, vec![Some(0o755), None]);
        assert!(matches!(app.popup, Popup::TextInput { kind: InputKind::UploadChmod { idx: 2, .. }, .. }));
    }

    /// A folder is something to upload.
    ///
    /// **This test used to assert the opposite**, and the opposite was a bug:
    /// `start_scp` filtered directories out, so choosing a folder and pressing
    /// 送る ▸ アップロード answered "select a file to upload" — as if nothing
    /// had been chosen. The window build has carried folders since
    /// `plan_upload` existed, so the two halves of one program disagreed about
    /// what "send this" means and the terminal blamed the person for it.
    #[test]
    fn a_folder_is_something_to_upload() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("onlydir")).unwrap();
        let mut config = en_config();
        config.ssh_hosts = vec![cian_lua::SshHost {
            name: "web1".into(),
            host: "10.0.1.11".into(),
            users: vec![cian_lua::SshUser::plain("root")],
            port: None,
            notes: None,
        }];
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, config).unwrap();
        // By name, not by index. Row 0 is `..`, and the test this replaces
        // sat on it — so it passed by refusing the parent row while claiming
        // to be about folders.
        let at = app
            .active_pane()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.name == "onlydir")
            .expect("the folder is listed");
        app.active_pane_mut().unwrap().cursor = at;
        app.start_scp(ScpDir::Upload);
        assert!(
            !matches!(app.popup, Popup::None),
            "it got on with choosing a server, got message {:?}",
            app.message,
        );
    }

    /// End-to-end: drive a 2×2 grid macro through the real tick loop (async PTY
    /// spawns and all) and confirm the *built* layout is a grid, not four
    /// columns — the actual #1 report. This exercises the leaf-id bookkeeping
    /// that the synchronous tree test cannot.
    #[test]
    fn macro_builds_a_real_2x2_grid_end_to_end() {
        use cian_lua::macros::{Macro, PaneStep, Split};
        let pane = |from: Option<usize>, dir: Split| PaneStep { dir, from, ..Default::default() };
        let m = Macro {
            name: "grid".into(),
            sync: false,
            zoom: false,
            script: None,
            panes: vec![
                pane(None, Split::Right),    // pane 1 (the shell you're on)
                pane(Some(1), Split::Right), // pane 2: split pane 1 → right
                pane(Some(1), Split::Down),  // pane 3: split pane 1 → down
                pane(Some(2), Split::Down),  // pane 4: split pane 2 → down
            ],
        };

        let (_d, mut app) = app_with(&["a.txt"]);
        app.begin_macro(&m);
        let start = std::time::Instant::now();
        while app.macro_run.is_some() {
            app.shell.poll_pending();
            app.tick_macro();
            assert!(start.elapsed() < std::time::Duration::from_secs(20), "macro did not finish");
            std::thread::sleep(std::time::Duration::from_millis(3));
        }

        let tab = app.shell.active_tab().expect("a shell tab");
        assert_eq!(tab.leaves().len(), 4, "the macro built four panes");
        let Some(Node::Split { dir, first, second, .. }) = tab.nodes.get(tab.root).and_then(|n| n.as_ref())
        else {
            panic!("root should be a split");
        };
        assert_eq!(*dir, SplitDir::LeftRight, "two columns, not four");
        for (label, child) in [("left", *first), ("right", *second)] {
            match tab.nodes.get(child).and_then(|n| n.as_ref()) {
                Some(Node::Split { dir, .. }) => {
                    assert_eq!(*dir, SplitDir::TopBottom, "{label} column split into two rows");
                }
                _ => panic!("{label} column should be a top/bottom split (got a bare pane)"),
            }
        }
    }

    #[test]
    fn the_palette_is_distinct_enough_to_tell_panes_apart() {
        // The first entry is "no color"; the rest must be visibly different
        // from one another, which an earlier too-subtle set was not.
        let colors: Vec<(u8, u8, u8)> = pane_bg_presets()
            .iter()
            .filter_map(|(_, c)| match c {
                Some(Color::Rgb(r, g, b)) => Some((*r, *g, *b)),
                _ => None,
            })
            .collect();
        assert_eq!(colors.len(), pane_bg_presets().len() - 1);
        for (i, a) in colors.iter().enumerate() {
            for b in colors.iter().skip(i + 1) {
                let d = (a.0 as i32 - b.0 as i32).abs()
                    + (a.1 as i32 - b.1 as i32).abs()
                    + (a.2 as i32 - b.2 as i32).abs();
                assert!(d >= 60, "{:?} and {:?} are too close to tell apart", a, b);
            }
            // Dark enough that normal foreground text stays readable.
            let lum = 0.299 * a.0 as f32 + 0.587 * a.1 as f32 + 0.114 * a.2 as f32;
            assert!(lum < 90.0, "{:?} is too light for text on top (lum {})", a, lum);
        }
    }

    #[test]
    fn comma_opens_the_sort_picker_and_enter_applies_it() {
        let (_d, mut app) = app_with(&["b.rs", "a.rs", "c.md"]);
        app.handle_key(key(',')).unwrap();
        assert!(matches!(app.popup, Popup::SortPicker { .. }));

        // Jump straight to extension with its mnemonic.
        app.handle_key(key('e')).unwrap();
        assert!(matches!(app.popup, Popup::None));
        let p = app.active_pane().unwrap();
        assert_eq!(p.sort.key, SortKey::Extension);
        assert!(!p.sort.reverse);
    }

    #[test]
    fn nothing_configured_drops_into_manual_entry() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.start_ssh();
        // With no hosts to pick, go straight to typing a server by hand (#2).
        assert!(
            matches!(
                app.popup,
                Popup::TextInput { kind: InputKind::ManualSshTarget { for_scp: false }, .. }
            ),
            "expected the manual-connection prompt, got {:?}",
            app.popup
        );
    }

    #[test]
    fn a_secret_can_come_from_a_command_instead_of_the_file() {
        let u = cian_lua::SshUser {
            name: "deploy".into(),
            password: None,
            password_cmd: Some("printf 'from-store'".into()),
            key: None,
            key_pass: None,
        };
        assert!(u.has_secret());
        assert_eq!(u.secret().as_deref(), Some("from-store"));
    }

    #[test]
    fn z_prompts_for_a_path_seeded_with_the_current_directory() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let here = app.active_pane().unwrap().cwd.clone();
        app.handle_key(key('z')).unwrap();
        let Popup::TextInput { buffer, kind, .. } = &app.popup else { panic!("no prompt") };
        assert!(matches!(kind, InputKind::JumpPath));
        assert_eq!(buffer, &here.display().to_string(), "seeded with where you are");
    }

    /// Ctrl+<key> used to fall through to the plain-character arm, so every
    /// Ctrl combination typed its bare letter into the field.
    ///
    /// Checked with combinations that do nothing. The ones that do something
    /// are excluded on purpose: Ctrl+V pastes (and the result would depend on
    /// whatever is on the machine's clipboard), Ctrl+X cuts, Ctrl+A selects,
    /// Ctrl+U clears. What is left is the case this is about — a key with no
    /// meaning here must not fall through and type its letter.
    #[test]
    fn unbound_ctrl_keys_do_not_type_their_letter_into_a_text_field() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.start_shortcut_add(Vec::new(), false);
        app.handle_key(key('w')).unwrap();
        for c in ['k', 'q', 'z'] {
            app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)).unwrap();
        }
        let Popup::TextInput { buffer, .. } = &app.popup else { panic!("no field") };
        assert_eq!(buffer, "w", "a Ctrl combination leaked its letter");
    }

    /// `A` makes a folder in the current level; Enter steps in; `A` again nests;
    /// Esc/← climbs back out. The tree is what gets saved.
    #[test]
    fn shortcuts_menu_creates_and_navigates_nested_folders() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // Bookmarks live in a temp dir so the test never touches the real config,
        // and start empty so indices are predictable regardless of the dev's own.
        let sd = tempfile::tempdir().unwrap();
        app.shortcuts.path = sd.path().join("shortcuts.lua");
        app.shortcuts.entries.clear();

        // Open the menu and add a top-level folder "Projects" with `A`.
        app.start_shortcuts();
        app.handle_key(key('A')).unwrap();
        for c in "Projects".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        // Back in the menu, the folder is there; step into it with Enter.
        assert!(matches!(&app.popup, Popup::Shortcuts { path, .. } if path.is_empty()));
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let Popup::Shortcuts { path, .. } = &app.popup else { panic!("menu closed") };
        assert_eq!(path, &vec![0], "stepped into the folder");

        // Add a leaf shortcut inside it: name then target.
        app.handle_key(key('a')).unwrap();
        for c in "cian".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap(); // name -> target step
        // Clear the auto-filled target and type our own.
        app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)).unwrap();
        for c in "~/workspace/cian".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        // The store now holds Projects/cian.
        assert_eq!(app.shortcuts.entries.len(), 1);
        let projects = &app.shortcuts.entries[0];
        assert_eq!(projects.name, "Projects");
        assert!(projects.is_group());
        let kids = projects.children.as_ref().unwrap();
        assert_eq!(kids.len(), 1);
        assert_eq!(kids[0].name, "cian");
        assert_eq!(kids[0].target.as_deref(), Some("~/workspace/cian"));

        // Esc climbs back to the top rather than closing.
        assert!(matches!(&app.popup, Popup::Shortcuts { path, .. } if path == &vec![0]));
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(&app.popup, Popup::Shortcuts { path, .. } if path.is_empty()));
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::None), "Esc at the top closes the menu");
    }

    #[test]
    fn shift_f_searches_the_tree_below_the_pane() {
        let d = find_tree();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.handle_key(KeyEvent::new(KeyCode::Char('F'), KeyModifiers::SHIFT)).unwrap();
        let Popup::TextInput { kind, .. } = &app.popup else { panic!("no prompt") };
        assert!(matches!(kind, InputKind::FindRecursive));

        for c in "main".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        drain_find(&mut app);

        let Popup::FindResults { hits, .. } = &app.popup else { panic!("no results") };
        assert_eq!(hits.len(), 3, "got {:?}", hits.iter().map(|h| &h.rel).collect::<Vec<_>>());
    }

    /// Grep, then replace across everything it matched: the preview must show
    /// what each line becomes, Space must be able to spare one, and nothing may
    /// reach the disk until Enter.
    #[test]
    fn a_grep_can_be_replaced_across_every_file_it_matched() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.txt");
        let b = d.path().join("b.log");
        // CRLF and a tab, so the write path is held to the file it was given.
        std::fs::write(&a, "ORA-600 first\r\nfine\r\nORA-600 third\r\n").unwrap();
        std::fs::write(&b, b"col\tORA-600\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.start_find("ORA-600", cian_core::search::Mode::Content);
        drain_find(&mut app);
        assert!(matches!(&app.popup, Popup::FindResults { hits, .. } if hits.len() == 3));

        // `r` asks only for the replacement — the pattern is the one on screen.
        app.handle_key(key('r')).unwrap();
        let Popup::TextInput { kind, .. } = &app.popup else { panic!("no prompt") };
        assert!(matches!(kind, InputKind::GrepReplaceWith { paths, .. } if paths.len() == 2));
        for c in "ORA-7445".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        let Popup::GrepReplace(plan) = &app.popup else { panic!("no preview: {:?}", app.popup) };
        assert_eq!(plan.changes.len(), 3, "one row per changed line");
        assert!(plan.changes.iter().all(|c| c.picked));
        // The row order follows the walk, which the filesystem decides; find
        // the rows by what they say instead.
        let row = |plan: &crate::ReplacePlan, before: &str| {
            plan.changes.iter().position(|c| c.before == before).expect("row for {before}")
        };
        assert_eq!(plan.changes[row(plan, "ORA-600 first")].after, "ORA-7445 first");
        assert_eq!(plan.changes[row(plan, "col\tORA-600")].after, "col\tORA-7445");
        assert_eq!(
            std::fs::read(&a).unwrap(),
            b"ORA-600 first\r\nfine\r\nORA-600 third\r\n",
            "the preview must not have written anything",
        );

        // Space spares one line — and steps on, so a run can be unchecked by
        // holding it down.
        let spare = row(plan, "ORA-600 third");
        if let Popup::GrepReplace(plan) = &mut app.popup {
            plan.cursor = spare;
        }
        app.handle_key(key(' ')).unwrap();
        let Popup::GrepReplace(plan) = &app.popup else { panic!("preview gone") };
        assert!(!plan.changes[spare].picked);
        assert!(plan.cursor > spare || spare == plan.changes.len() - 1);

        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::None));
        assert_eq!(
            std::fs::read(&a).unwrap(),
            b"ORA-7445 first\r\nfine\r\nORA-600 third\r\n",
            "CRLF kept, and the unchecked line left alone",
        );
        assert_eq!(std::fs::read(&b).unwrap(), b"col\tORA-7445\n", "the tab survived");
        assert!(app.message.as_deref().unwrap_or("").contains("2 line(s) in 2 file(s)"));
    }

    /// Esc from the preview is free, and a name search has nothing to replace.
    #[test]
    fn a_grep_replace_can_always_be_backed_out_of() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("keep.txt");
        std::fs::write(&f, "TARGET\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        // A name search refuses, rather than replacing filenames by surprise.
        app.start_find("keep", cian_core::search::Mode::Name);
        drain_find(&mut app);
        app.handle_key(key('r')).unwrap();
        assert!(matches!(app.popup, Popup::FindResults { .. }), "still the results");
        assert!(app.message.as_deref().unwrap_or("").contains("grep"));

        app.start_find("TARGET", cian_core::search::Mode::Content);
        drain_find(&mut app);
        app.handle_key(key('r')).unwrap();
        for c in "GONE".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::GrepReplace(_)));
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "TARGET\n", "Esc wrote nothing");
    }

    /// Choosing a result should leave the pane somewhere useful: in the file's
    /// directory, with the cursor on it.
    #[test]
    fn choosing_a_result_navigates_to_it() {
        let d = find_tree();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.start_find("main.rs", cian_core::search::Mode::Name);
        drain_find(&mut app);
        // Pick the deepest hit, whichever position it landed in.
        let idx = match &app.popup {
            Popup::FindResults { hits, .. } => hits
                .iter()
                .position(|h| h.rel.to_string_lossy().contains("deep"))
                .expect("expected a hit under src/deep"),
            _ => panic!("no results"),
        };
        if let Popup::FindResults { cursor, .. } = &mut app.popup {
            *cursor = idx;
        }
        app.open_find_hit().unwrap();

        assert!(matches!(app.popup, Popup::None), "the popup should close");
        let pane = app.active_pane().unwrap();
        assert_eq!(pane.cwd.file_name().unwrap(), "deep");
        assert_eq!(pane.selected().unwrap().name, "main.rs");
        assert!(app.find_job.is_none(), "the worker should be released");
    }

    #[test]
    fn b_flattens_the_subtree_into_the_pane_and_toggles_back() {
        let d = find_tree();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.handle_key(key('b')).unwrap();
        drain_until_flat(&mut app);

        let pane = app.active_pane().unwrap();
        assert!(pane.is_flat());
        // Every file in the tree, folders excluded, shown by relative path.
        let mut names: Vec<String> =
            pane.entries.iter().filter(|e| !e.is_parent).map(|e| e.name.clone()).collect();
        names.sort();
        assert_eq!(
            names,
            vec!["build/main.o", "readme.md", "src/deep/main.rs", "src/main.rs"]
        );
        assert!(pane.entries.iter().all(|e| !e.is_parent), "no `..` row in a flat view");

        // `b` again leaves the view, back to the real directory listing.
        app.handle_key(key('b')).unwrap();
        let pane = app.active_pane().unwrap();
        assert!(!pane.is_flat());
        assert!(pane.entries.iter().any(|e| e.name == "src" && e.is_dir), "real dirs are back");
    }

    #[test]
    fn p_panelizes_search_results_into_the_pane() {
        let d = find_tree();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.start_find("main", cian_core::search::Mode::Name);
        drain_find(&mut app);
        // main.rs (×2) + build/main.o = 3 name matches.
        let Popup::FindResults { hits, .. } = &app.popup else { panic!("no results") };
        assert_eq!(hits.len(), 3);

        app.handle_key(key('p')).unwrap();
        assert!(matches!(app.popup, Popup::None), "panelize closes the popup");
        assert!(app.find_job.is_none(), "and releases the worker");
        let pane = app.active_pane().unwrap();
        assert!(pane.is_flat());
        assert_eq!(pane.entries.iter().filter(|e| !e.is_parent).count(), 3);
    }

    #[test]
    fn a_search_with_no_matches_says_so_rather_than_hanging() {
        let d = find_tree();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.start_find("nothing-matches-this", cian_core::search::Mode::Name);
        drain_find(&mut app);
        let Popup::FindResults { hits, .. } = &app.popup else { panic!("no results popup") };
        assert!(hits.is_empty());
        assert_eq!(app.find_job.as_ref().unwrap().done, Some(cian_core::search::Outcome::Complete));
    }

    #[test]
    fn closing_the_results_stops_the_worker() {
        let d = find_tree();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.start_find("main", cian_core::search::Mode::Name);
        assert!(app.find_job.is_some());
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::None));
        assert!(app.find_job.is_none(), "Esc must release the search");
    }

    #[test]
    fn ctrl_f_greps_inside_files_and_reports_the_line() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "one\nTODO: fix\nthree\n").unwrap();
        std::fs::write(d.path().join("b.txt"), "nothing\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.handle_key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL)).unwrap();
        let Popup::TextInput { kind, .. } = &app.popup else { panic!("no prompt") };
        assert!(matches!(kind, InputKind::GrepRecursive));
        for c in "todo".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        drain_find(&mut app);

        let Popup::FindResults { hits, .. } = &app.popup else { panic!("no results") };
        assert_eq!(hits.len(), 1);
        let (n, text) = hits[0].line.clone().expect("a content hit carries its line");
        assert_eq!(n, 2, "1-based line number");
        assert_eq!(text, "TODO: fix");
    }

    #[test]
    fn the_menu_shortcuts_entry_opens_the_bookmarks() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        app.run_menu_item(MenuItem::Shortcuts).unwrap();
        assert!(matches!(app.popup, Popup::Shortcuts { .. }), "opened the shortcuts menu");
    }

    #[test]
    fn the_menu_toggles_dotfiles_for_the_focused_pane_only() {
        let (_d, mut app) = app_with(&["a.txt", ".hidden"]);
        app.focus(FocusedPane::Left);
        // Counts include the `..` row: 2 files + `..` = 3.
        assert_eq!(app.left.active_ref().entries.len(), 3);

        app.run_menu_item(MenuItem::HiddenToggle).unwrap();
        assert_eq!(app.left.active_ref().entries.len(), 2, "dotfile hidden here");
        assert_eq!(app.right.active_ref().entries.len(), 3, "and not in the other pane");
    }

    #[test]
    fn the_destination_picker_leads_with_the_other_pane() {
        let (_l, r, mut app) = app_two_dirs(&["a.txt"], &[]);
        app.remember_dest(Path::new("/tmp/somewhere"));
        app.focus(FocusedPane::Left);
        app.start_dest_picker(PendingOp::Copy);

        assert!(matches!(app.popup, Popup::DestPicker { .. }));
        let choices = app.dest_choices();
        assert_eq!(choices[0].0, "other pane");
        assert_eq!(choices[0].1.file_name(), r.path().file_name());
        assert!(choices.iter().any(|(k, p)| k == "recent" && p == Path::new("/tmp/somewhere")));
    }

    /// Which pane holds the focus must not decide which file is the "before".
    #[test]
    fn the_left_pane_is_always_the_left_side() {
        let (_l, _r, mut app) = two_panes_with("old\n", "new\n");
        app.focus(FocusedPane::Right);
        app.handle_key(code(KeyCode::Char('='))).unwrap();

        let Popup::Diff { result, left, .. } = &app.popup else { panic!("no diff") };
        assert_eq!(left, "a.txt");
        match &result.rows[0] {
            cian_core::diff::Row::Changed { left, right } => {
                assert_eq!((left.text.as_str(), right.text.as_str()), ("old", "new"));
            }
            other => panic!("expected a change, got {:?}", other),
        }
    }

    #[test]
    fn comparing_a_directory_against_a_file_is_refused() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        std::fs::create_dir(l.path().join("adir")).unwrap();
        std::fs::write(r.path().join("b.txt"), "x").unwrap();
        let mut app =
            App::new(l.path().to_path_buf(), r.path().to_path_buf(), en_config())
                .unwrap();

        app.handle_key(code(KeyCode::Char('='))).unwrap();
        assert!(matches!(app.popup, Popup::None));
        assert!(app.message.as_deref().unwrap().contains("not one of each"));
    }

    /// A terminal with the kitty keyboard protocol (WezTerm, kitty) reports the
    /// Shift held to type `:`, so the binding must not require Shift to be
    /// absent — otherwise `:` does nothing there and command mode is unreachable.
    #[test]
    fn colon_opens_command_mode_even_with_shift_reported() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(app.mode, Mode::Command, "Shift+: must still enter command mode");
        // And it still works without the modifier (a plain-PTY terminal).
        app.mode = Mode::Normal;
        app.handle_key(code(KeyCode::Char(':'))).unwrap();
        assert_eq!(app.mode, Mode::Command);
    }

    /// The other shifted-punctuation bindings, likewise reachable with the
    /// modifier set.
    #[test]
    fn punctuation_bindings_ignore_the_shift_modifier() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt"]);
        app.handle_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(app.mode, Mode::Filter, "/ opens the filter regardless of shift");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        app.handle_key(KeyEvent::new(KeyCode::Char(','), KeyModifiers::SHIFT)).unwrap();
        assert!(matches!(app.popup, Popup::SortPicker { .. }), ", opens the sort picker");
    }

    #[test]
    fn rm_asks_before_deleting() {
        let (_d, mut app) = app_with(&["a.txt"]);
        run_cmd(&mut app, "rm");
        assert!(matches!(app.popup, Popup::ConfirmDelete { .. }), "rm confirms first");
    }

    #[test]
    fn ls_dash_a_toggles_hidden() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let before = app.active_pane().unwrap().show_hidden;
        run_cmd(&mut app, "ls -a");
        assert_ne!(app.active_pane().unwrap().show_hidden, before);
    }

    #[test]
    fn file_and_wc_open_a_notice() {
        let (d, mut app) = app_with(&["notes.txt"]);
        std::fs::write(d.path().join("notes.txt"), "one two three\nsecond line\n").unwrap();
        app.reload_active();
        app.active_pane_mut().unwrap().cursor = 1; // notes.txt (index 0 is `..`)

        // `:file` used to answer this, one letter from `:files` and doing
        // something else entirely. It is a column of `:attr` now, so one
        // command answers everything about the thing under the cursor.
        run_cmd(&mut app, "attr");
        let Popup::Notice { lines } = &app.popup else { panic!("attr → notice") };
        assert!(
            lines.iter().any(|l| l.contains("text")),
            "the classification came with it: {lines:?}",
        );

        run_cmd(&mut app, "wc");
        let Popup::Notice { lines } = &app.popup else { panic!("wc → notice") };
        // 2 newlines, 5 words.
        assert!(lines.iter().any(|l| l.contains(" 2 ") && l.contains(" 5 ")), "{:?}", lines);
    }

    #[test]
    fn head_and_tail_show_the_right_ends() {
        let (d, mut app) = app_with(&["log.txt"]);
        let text: String = (1..=50).map(|i| format!("line {}\n", i)).collect();
        std::fs::write(d.path().join("log.txt"), text).unwrap();
        app.reload_active();
        app.active_pane_mut().unwrap().cursor = 1; // log.txt (index 0 is `..`)

        run_cmd(&mut app, "head -n 2");
        let Popup::Notice { lines } = &app.popup else { panic!("head → notice") };
        assert!(lines.iter().any(|l| l == "line 1"));
        assert!(!lines.iter().any(|l| l == "line 3"), "only 2 asked for: {:?}", lines);

        run_cmd(&mut app, "tail -n 2");
        let Popup::Notice { lines } = &app.popup else { panic!("tail → notice") };
        assert!(lines.iter().any(|l| l == "line 50"));
        assert!(lines.iter().any(|l| l == "line 49"));
    }

    #[test]
    fn df_reports_free_space() {
        let (_d, mut app) = app_with(&["a.txt"]);
        run_cmd(&mut app, "df -h");
        let Popup::Notice { lines } = &app.popup else { panic!("df → notice") };
        assert!(lines.iter().any(|l| l.starts_with("total")));
        assert!(lines.iter().any(|l| l.starts_with("available")));

        run_cmd(&mut app, "df -z");
        assert!(app.message.as_deref().unwrap().contains("unknown flag"), "bad flag reported");
    }

    #[test]
    fn an_unknown_command_says_so() {
        let (_d, mut app) = app_with(&["a.txt"]);
        run_cmd(&mut app, "frobnicate");
        assert!(app.message.as_deref().unwrap().contains("unknown command"));
    }

    #[test]
    fn paste_lands_in_the_command_line() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.mode = Mode::Command;
        app.set_command_line("cd ");
        // A bracketed-paste event carrying a path, with a stray newline.
        app.insert_into_active_text("/some/path\n");
        assert_eq!(app.command_buffer, "cd /some/path", "newline stripped, text appended");
    }

    #[test]
    fn f_keys_manage_file_tabs() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        assert_eq!(app.left.tabs.len(), 1);
        app.handle_key(code(KeyCode::F(9))).unwrap(); // new tab — asks first
        assert!(matches!(app.popup, Popup::ConfirmNewTab { .. }), "asked: {:?}", app.popup);
        app.handle_key(code(KeyCode::Enter)).unwrap(); // yes
        assert_eq!(app.left.tabs.len(), 2);
        assert_eq!(app.left.active, 1);
        app.handle_key(code(KeyCode::F(1))).unwrap(); // previous
        assert_eq!(app.left.active, 0);
        app.handle_key(code(KeyCode::F(2))).unwrap(); // next
        assert_eq!(app.left.active, 1);
    }

    #[test]
    fn a_notice_can_be_copied_then_closes() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.popup = Popup::Notice { lines: vec!["abc123".into()] };
        app.handle_key(code(KeyCode::Char('y'))).unwrap();
        assert!(matches!(app.popup, Popup::None));
        assert_eq!(app.message.as_deref(), Some("copied"));
    }

    #[test]
    fn the_text_field_edits_at_the_caret_not_only_the_end() {
        let (_d, mut app) = app_with(&["report.txt"]);
        app.active_pane_mut().unwrap().cursor = 1; // report.txt (index 0 is `..`)
        app.handle_key(code(KeyCode::Char('r'))).unwrap(); // rename prompt
        // Seeded with the name, caret at the end.
        {
            let Popup::TextInput { buffer, cursor, .. } = &app.popup else { panic!("no prompt") };
            assert_eq!(buffer, "report.txt");
            assert_eq!(*cursor, "report.txt".chars().count());
        }
        // Move left past ".txt" (4 chars) and insert.
        for _ in 0..4 { app.handle_key(code(KeyCode::Left)).unwrap(); }
        for c in "_v2".chars() { app.handle_key(code(KeyCode::Char(c))).unwrap(); }
        let Popup::TextInput { buffer, .. } = &app.popup else { panic!("no prompt") };
        assert_eq!(buffer, "report_v2.txt", "inserted before the extension");

        // Home, then Delete removes the first char.
        app.handle_key(code(KeyCode::Home)).unwrap();
        app.handle_key(code(KeyCode::Delete)).unwrap();
        let Popup::TextInput { buffer, cursor, .. } = &app.popup else { panic!("no prompt") };
        assert_eq!(buffer, "eport_v2.txt");
        assert_eq!(*cursor, 0);

        // Backspace at the start is a no-op, not a panic.
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        let Popup::TextInput { buffer, .. } = &app.popup else { panic!("no prompt") };
        assert_eq!(buffer, "eport_v2.txt");
    }

    #[test]
    fn caret_editing_handles_multibyte_characters() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.popup = text_input("t", "p", "あい".to_string(), InputKind::JumpPath);
        // Caret at end (2 chars). Left once → between あ and い. Insert 'X'.
        app.handle_key(code(KeyCode::Left)).unwrap();
        app.handle_key(code(KeyCode::Char('X'))).unwrap();
        let Popup::TextInput { buffer, .. } = &app.popup else { panic!("no prompt") };
        assert_eq!(buffer, "あXい", "insert respects char boundaries");
    }

    #[test]
    fn enter_is_yes_on_a_transfer_confirm() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        std::fs::write(l.path().join("doc.txt"), b"hi").unwrap();
        let mut app =
            App::new(l.path().to_path_buf(), r.path().to_path_buf(), en_config())
                .unwrap();
        run_cmd(&mut app, "cp"); // ConfirmTransfer to the right pane
        app.handle_key(code(KeyCode::Enter)).unwrap();
        drain_op(&mut app);
        assert!(r.path().join("doc.txt").is_file(), "Enter confirmed the copy");
    }

    #[test]
    fn r_on_a_move_confirm_renames_into_the_destination() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        std::fs::write(l.path().join("old.txt"), b"data").unwrap();
        let mut app =
            App::new(l.path().to_path_buf(), r.path().to_path_buf(), en_config())
                .unwrap();
        app.active_pane_mut().unwrap().cursor = 1; // old.txt (index 0 is `..`)
        app.handle_key(code(KeyCode::Char('m'))).unwrap(); // move confirm
        app.handle_key(code(KeyCode::Char('r'))).unwrap(); // rename & move
        // Seeded with the source name; clear it and type a new one.
        let Popup::TextInput { kind: InputKind::TransferAs { .. }, .. } = &app.popup else {
            panic!("expected the rename prompt, got {:?}", app.popup)
        };
        app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)).unwrap();
        for c in "new.txt".chars() { app.handle_key(code(KeyCode::Char(c))).unwrap(); }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        assert!(r.path().join("new.txt").is_file(), "moved under the new name");
        assert!(!l.path().join("old.txt").exists(), "and gone from the source");
    }

    #[test]
    fn history_a_bookmarks_the_selected_path_as_a_shortcut() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // Seed some history and open it.
        app.active_pane_mut().unwrap().history =
            vec![PathBuf::from("/tmp/one"), PathBuf::from("/tmp/two")];
        app.start_history();
        assert!(matches!(app.popup, Popup::History { .. }));
        app.handle_key(code(KeyCode::Down)).unwrap(); // select /tmp/two
        app.handle_key(code(KeyCode::Char('a'))).unwrap(); // add shortcut

        // Now on the name step; type a name and continue.
        let Popup::TextInput { kind: InputKind::ShortcutName { .. }, .. } = &app.popup else {
            panic!("expected the shortcut-name prompt, got {:?}", app.popup)
        };
        for c in "mydir".chars() { app.handle_key(code(KeyCode::Char(c))).unwrap(); }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        // The target step must be pre-filled with the chosen history path.
        let Popup::TextInput { buffer, kind: InputKind::ShortcutTarget { .. }, .. } = &app.popup
        else {
            panic!("expected the target step, got {:?}", app.popup)
        };
        assert_eq!(buffer, "/tmp/two", "target seeded from the history selection");
    }

    #[test]
    fn undo_reverses_a_rename() {
        let (d, mut app) = app_with(&["old.txt"]);
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "old.txt").unwrap();
        app.start_rename();
        if let Popup::TextInput { buffer, .. } = &mut app.popup {
            buffer.clear();
            buffer.push_str("new.txt");
        } else {
            panic!("no rename prompt");
        }
        app.finish_text_input().unwrap();
        assert!(d.path().join("new.txt").exists() && !d.path().join("old.txt").exists());

        app.undo_last();
        assert!(d.path().join("old.txt").exists(), "rename undone");
        assert!(!d.path().join("new.txt").exists());
        // Nothing left to undo.
        app.undo_last();
        assert!(app.message.as_deref().unwrap_or("").contains("undo"));
    }

    #[test]
    fn undo_reverses_a_move_between_panes() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("f.txt"), b"data").unwrap();
        let mut app = App::new(
            src.path().to_path_buf(),
            dst.path().to_path_buf(),
            en_config(),
        )
        .unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "f.txt").unwrap();

        app.start_transfer(PendingOp::Move);
        assert!(matches!(app.popup, Popup::ConfirmTransfer { .. }), "move confirm");
        app.finish_transfer(Conflict::Overwrite).unwrap();
        drain_op_job(&mut app);
        assert!(dst.path().join("f.txt").exists() && !src.path().join("f.txt").exists(), "moved");

        app.undo_last();
        assert!(src.path().join("f.txt").exists(), "move undone");
        assert!(!dst.path().join("f.txt").exists());
    }

    #[test]
    fn menu_lang_overrides_lang_for_menu_and_manual() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_path_buf();
        let mut cfg = en_config();
        cfg.options.lang = Some("en".into());
        cfg.options.menu_lang = Some("ja".into());
        let app = App::new(p.clone(), p, cfg).unwrap();
        assert_eq!(app.lang, Lang::En, "the rest of the UI stays English");
        assert_eq!(app.menu_lang, Lang::Ja, "menu + manual follow menu_lang");

        // Unset menu_lang follows lang.
        let d2 = tempfile::tempdir().unwrap();
        let p2 = d2.path().to_path_buf();
        let mut cfg2 = en_config();
        cfg2.options.lang = Some("ja".into());
        let app2 = App::new(p2.clone(), p2, cfg2).unwrap();
        assert_eq!(app2.menu_lang, Lang::Ja, "falls back to lang when unset");
    }

    #[test]
    fn where_shows_config_paths() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.show_config_paths();
        match &app.popup {
            Popup::Notice { lines } => {
                assert!(lines.iter().any(|l| l.starts_with("portable mode:")), "reports portable status");
                assert!(lines.iter().any(|l| l.contains("shortcuts.lua")), "lists shortcuts.lua");
                assert!(lines.iter().any(|l| l.contains("user config dir:")), "shows the user config dir");
            }
            _ => panic!("no notice"),
        }
    }

    #[test]
    fn malformed_shortcuts_lua_is_an_error_not_silence() {
        // The parser must reject a bad hand-edit so the app can surface it
        // instead of loading an empty list without a word.
        assert!(cian_lua::shortcuts::parse("return 42").is_err(), "non-table rejected");
        assert!(cian_lua::shortcuts::parse("this is not lua {{{").is_err(), "syntax error rejected");
        assert!(cian_lua::shortcuts::parse("return { { target = \"/x\" } }").is_err(), "entry without name rejected");
        // A well-formed file still parses.
        assert!(cian_lua::shortcuts::parse("return { { name = \"home\", target = \"/home\" } }").is_ok());
    }

    #[test]
    fn bulk_rename_previews_then_applies() {
        let d = tempfile::tempdir().unwrap();
        for n in ["a.txt", "b.txt"] {
            std::fs::write(d.path().join(n), b"x").unwrap();
        }
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p.clone(), en_config()).unwrap();
        let targets = vec![p.join("a.txt"), p.join("b.txt")];

        // Template with a padded counter → a review checklist, nothing on disk yet.
        app.build_bulk_rename(&targets, "img_{n2}.{ext}");
        match &app.popup {
            Popup::RenameReview { items, .. } => {
                assert_eq!(items.len(), 2);
                assert_eq!(items[0].new, "img_01.txt");
                assert_eq!(items[1].new, "img_02.txt");
            }
            _ => panic!("no review popup"),
        }
        assert!(p.join("a.txt").exists(), "not renamed until applied");

        app.apply_rename_plan();
        assert!(p.join("img_01.txt").exists() && p.join("img_02.txt").exists(), "renamed");
        assert!(!p.join("a.txt").exists());

        // A regex substitution over the current names.
        let targets = vec![p.join("img_01.txt"), p.join("img_02.txt")];
        app.build_bulk_rename(&targets, "s/img/photo/");
        match &app.popup {
            Popup::RenameReview { items, .. } => assert_eq!(items[0].new, "photo_01.txt"),
            _ => panic!("no review popup"),
        }

        // A pattern that changes nothing reports rather than opening a review.
        app.popup = Popup::None;
        app.build_bulk_rename(&targets, "{name}.{ext}");
        assert!(matches!(app.popup, Popup::None), "no-op does not open a review");

        // A malformed pattern is reported, not opened.
        app.build_bulk_rename(&targets, "s/[/x/");
        assert!(matches!(app.popup, Popup::None), "bad pattern does not open a review");
    }

    /// The `:` line, which once could only grow and shrink at the
    /// end: a caret that moves, the lines already run, and Tab.
    #[test]
    fn the_command_line_has_a_caret_a_history_and_a_tab() {
        let (_d, mut app) = app_with(&["alpha.txt", "beta.txt", "note.md"]);
        std::fs::create_dir(app.active_pane().unwrap().cwd.join("subdir")).unwrap();
        app.reload_active();

        // **The caret moves, and typing lands where it is.** This is the whole
        // complaint: a path with a typo in the middle had to be backspaced
        // away in full.
        app.handle_key(key(':')).unwrap();
        for c in "cd tmp".chars() {
            app.handle_key(key(c)).unwrap();
        }
        for _ in 0..3 {
            app.handle_key(code(KeyCode::Left)).unwrap();
        }
        app.handle_key(key('/')).unwrap();
        assert_eq!(app.command_buffer, "cd /tmp", "typed at the caret, not at the end");
        app.handle_key(code(KeyCode::Home)).unwrap();
        assert_eq!(app.command_cursor, 0);
        app.handle_key(code(KeyCode::End)).unwrap();
        assert_eq!(app.command_cursor, 7);
        app.handle_key(code(KeyCode::Left)).unwrap();
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        // The caret sits between m and p, so Backspace takes the m — not the
        // last character, which is what the old line could only ever do.
        assert_eq!(app.command_buffer, "cd /tp", "backspace at the caret");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // **↑ brings back what was run**, including the line that failed —
        // which is the one most worth getting back.
        run_cmd(&mut app, "frobnicate");
        run_cmd(&mut app, "pwd");
        app.handle_key(key(':')).unwrap();
        app.handle_key(code(KeyCode::Up)).unwrap();
        assert_eq!(app.command_buffer, "pwd", "newest first");
        app.handle_key(code(KeyCode::Up)).unwrap();
        assert_eq!(app.command_buffer, "frobnicate", "and the one before it");
        app.handle_key(code(KeyCode::Down)).unwrap();
        app.handle_key(code(KeyCode::Down)).unwrap();
        assert_eq!(app.command_buffer, "", "past the newest is what was being typed");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // **Tab finishes a verb** as far as every candidate agrees.
        app.handle_key(key(':')).unwrap();
        for c in "dupl".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.command_buffer, "duplicate", "one candidate, finished");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // **And a path**, with a directory marked as one.
        app.handle_key(key(':')).unwrap();
        for c in "cd sub".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.command_buffer, "cd subdir/", "a directory says it is one");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // Several candidates: completed only as far as they agree, and the
        // names are said rather than one of them being chosen.
        app.handle_key(key(':')).unwrap();
        for c in "cd a".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.command_buffer, "cd alpha.txt", "the only one starting with a");
        app.handle_key(code(KeyCode::Esc)).unwrap();
    }

    #[test]
    fn one_commit_word_goes_to_whichever_vcs_the_directory_is_under() {
        let d = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(d.path()).unwrap();
        std::fs::create_dir(dir.join(".svn")).unwrap();
        std::fs::write(dir.join("f.txt"), "one\n").unwrap();
        let mut app = App::new(dir.clone(), dir.clone(), en_config()).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "f.txt").unwrap();
        app.command_buffer = "commit".into();
        app.run_command();
        match &app.popup {
            Popup::TextInput { kind: InputKind::SvnCommit { .. }, prompt, .. } => {
                assert!(prompt.contains("server"), "the prompt says where it goes: {prompt:?}");
            }
            other => panic!("svn working copy: `:commit` opened {other:?}"),
        }

        // And where there is no repository at all, it says that rather than
        // "not a git repository" — which would be true and useless in an svn
        // checkout, and is the answer this change exists to stop giving.
        let plain = tempfile::tempdir().unwrap();
        let p = std::fs::canonicalize(plain.path()).unwrap();
        std::fs::write(p.join("f.txt"), "one\n").unwrap();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.command_buffer = "commit".into();
        app.run_command();
        assert!(matches!(app.popup, Popup::None), "no prompt without a repository");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("version-controlled"), "says what is missing: {said:?}");
    }

    /// A file dragged from Finder/Explorer onto the terminal arrives as a
    /// paste; cian turns it into a move into the focused pane, asking first.
    #[test]
    fn a_dropped_file_becomes_a_move_into_this_pane() {
        let (l, r, mut app) = app_two_dirs(&["victim.txt"], &[]);
        app.focus(FocusedPane::Right);
        let src = l.path().join("victim.txt");

        // The shape iTerm2 sends for a drag.
        let dropped = src.display().to_string().replace(' ', "\\ ");
        assert!(app.accept_drop(&dropped), "recognised as a drop");
        match &app.popup {
            Popup::ConfirmTransfer { op, targets, dest, .. } => {
                assert!(matches!(op, PendingOp::Move), "a drop moves");
                assert_eq!(targets, &vec![src.clone()]);
                // Compare by the final component: the pane canonicalises
                // (/var → /private/var on macOS) and the tempdir does not.
                assert_eq!(dest.file_name(), r.path().file_name());
            }
            other => panic!("expected the transfer confirm, got {other:?}"),
        }
        // Confirming actually moves it.
        app.handle_key(key('y')).unwrap();
        drain_op_job(&mut app);
        assert!(r.path().join("victim.txt").exists(), "landed in the right pane");
        assert!(!src.exists(), "and left the left pane");
    }

    #[test]
    fn f3_on_a_directory_says_so_rather_than_opening_a_blank_viewer() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert!(matches!(app.popup, Popup::None));
        assert!(app.message.as_deref().unwrap_or("").contains("directory"));
    }

/// `Ctrl+A` in a text field selects the line, and the clipboard keys act on it.
/// The address bar is the reason — an address is copied, pasted and replaced
/// far more often than it is edited in the middle.
mod input_select_all {
    use super::*;

    fn open(app: &mut App) {
        app.start_jump_path();
    }

    fn press(app: &mut App, c: char, ctrl: bool) {
        let m = if ctrl { KeyModifiers::CONTROL } else { KeyModifiers::NONE };
        app.handle_key(KeyEvent::new(KeyCode::Char(c), m)).unwrap();
    }

    fn text(app: &App) -> String {
        match &app.popup {
            Popup::TextInput { buffer, .. } => buffer.clone(),
            _ => String::new(),
        }
    }

    fn is_selected(app: &App) -> bool {
        matches!(&app.popup, Popup::TextInput { select_all: true, .. })
    }

    #[test]
    fn ctrl_a_selects_the_whole_line() {
        let (_d, mut app) = app_with(&["a.txt"]);
        open(&mut app);
        assert!(!text(&app).is_empty(), "the prompt opens seeded with the path");
        press(&mut app, 'a', true);
        assert!(is_selected(&app));
    }

    #[test]
    fn typing_over_a_selection_replaces_it() {
        let (_d, mut app) = app_with(&["a.txt"]);
        open(&mut app);
        press(&mut app, 'a', true);
        press(&mut app, '/', false);
        assert_eq!(text(&app), "/", "the seeded path is gone, not appended to");
        assert!(!is_selected(&app), "and the selection is spent");
    }

    #[test]
    fn backspace_over_a_selection_empties_it() {
        let (_d, mut app) = app_with(&["a.txt"]);
        open(&mut app);
        press(&mut app, 'a', true);
        app.handle_key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)).unwrap();
        assert_eq!(text(&app), "");
    }

    #[test]
    fn an_arrow_key_collapses_the_selection() {
        // As it does in every other text field: the caret moves, and the next
        // keystroke inserts rather than replacing.
        let (_d, mut app) = app_with(&["a.txt"]);
        open(&mut app);
        press(&mut app, 'a', true);
        app.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)).unwrap();
        assert!(!is_selected(&app));
    }

    #[test]
    fn ctrl_x_takes_the_line_away() {
        let (_d, mut app) = app_with(&["a.txt"]);
        open(&mut app);
        press(&mut app, 'a', true);
        press(&mut app, 'x', true);
        assert_eq!(text(&app), "", "cut leaves the field empty");
    }

    #[test]
    fn ctrl_c_leaves_the_line_alone() {
        let (_d, mut app) = app_with(&["a.txt"]);
        open(&mut app);
        let before = text(&app);
        press(&mut app, 'a', true);
        press(&mut app, 'c', true);
        assert_eq!(text(&app), before, "copy is not cut");
    }

}

/// `d` in the bookmark list asks first. It used to remove and save in one
/// keystroke, one key away from `j` and `k`, and a bookmark removed by accident
/// is gone — there is no undo for a file that only ever held a name and a path.
mod shortcut_delete_asks {
    use super::*;

    fn with_bookmarks(app: &mut App) {
        app.shortcuts.entries = vec![
            crate::Shortcut { name: "home".into(), target: Some("~".into()), children: None },
            crate::Shortcut { name: "work".into(), target: Some("/tmp".into()), children: None },
        ];
        app.start_shortcuts();
    }

    fn press(app: &mut App, c: char) {
        app.handle_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)).unwrap();
    }

    fn names(app: &App) -> Vec<String> {
        app.shortcuts.entries.iter().map(|s| s.name.clone()).collect()
    }

    #[test]
    fn d_asks_rather_than_removing() {
        let (_d, mut app) = app_with(&["a.txt"]);
        with_bookmarks(&mut app);
        press(&mut app, 'd');
        assert!(
            matches!(app.popup, Popup::ConfirmShortcutDelete { .. }),
            "it asks"
        );
        assert_eq!(names(&app).len(), 2, "and nothing has gone yet");
    }

    #[test]
    fn saying_no_keeps_it_and_returns_to_the_list() {
        let (_d, mut app) = app_with(&["a.txt"]);
        with_bookmarks(&mut app);
        press(&mut app, 'd');
        press(&mut app, 'n');
        assert_eq!(names(&app), ["home", "work"], "both bookmarks survive");
        assert!(
            matches!(app.popup, Popup::Shortcuts { .. }),
            "and the list is back, so the next one is two keys away"
        );
    }

    #[test]
    fn escape_also_keeps_it() {
        let (_d, mut app) = app_with(&["a.txt"]);
        with_bookmarks(&mut app);
        press(&mut app, 'd');
        app.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)).unwrap();
        assert_eq!(names(&app).len(), 2);
        assert!(matches!(app.popup, Popup::Shortcuts { .. }));
    }

    #[test]
    fn saying_yes_removes_the_one_under_the_cursor() {
        let (_d, mut app) = app_with(&["a.txt"]);
        with_bookmarks(&mut app);
        press(&mut app, 'd');
        press(&mut app, 'y');
        assert_eq!(names(&app), ["work"], "the first one, and only it");
    }

    #[test]
    fn the_list_comes_back_after_removing() {
        let (_d, mut app) = app_with(&["a.txt"]);
        with_bookmarks(&mut app);
        press(&mut app, 'd');
        press(&mut app, 'y');
        assert!(
            matches!(app.popup, Popup::Shortcuts { .. }),
            "tidying up several should not mean reopening the list each time"
        );
    }
}

/// A tab is opened on purpose or not at all.
mod a_new_tab_is_asked_about_first {
    use super::*;

    #[test]
    fn the_letter_t_asks() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(key('t')).unwrap();
        assert!(matches!(app.popup, Popup::ConfirmNewTab { .. }), "{:?}", app.popup);
        assert_eq!(app.left.tabs.len(), 1, "and nothing has happened yet");
    }

    #[test]
    fn no_leaves_the_tabs_alone() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(key('t')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::None));
        assert_eq!(app.left.tabs.len(), 1, "still one tab");
    }

    #[test]
    fn yes_opens_it() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(key('t')).unwrap();
        app.handle_key(key('y')).unwrap();
        assert_eq!(app.left.tabs.len(), 2);
        assert_eq!(app.left.active, 1, "and goes to it");
    }

}

/// 設定画面のキー割当の表が、**実装と1対1**であること。
///
/// 表は `cian-lua` にある（`cian-server` は `cian-tui` に依存しないので、
/// エンジンから読める場所に置くしかない）。縛れる動作の真実は
/// `theme::action_from_name` のほうなので、**二つがずれないことをここで見る**
/// 動作を1つ足した日に、設定画面から縛れないまま気づかない、を防ぐ。
///
/// 設定画面が実装とずれていないことを、この試験が確かめる。
#[test]
fn the_settings_keymap_table_matches_the_actions_cian_accepts() {
    let src = include_str!("../theme.rs");
    let start = src.find("pub(crate) fn action_from_name").expect("action_from_name");
    let body = &src[start..start + src[start..].find("\n}").expect("its end")];
    // **別名がある。** `"mark_all" | "select_all" => Action::MarkAll` のように、
    // 一つの動作に綴りが2つ3つ。表に要るのは**動作ごとに1行**で、その行の名前が
    // 受け取ってもらえる綴りのどれかであることである。別名のぶん行を並べると、
    // 同じものが画面に3回出る。
    let mut by_action: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in body.lines() {
        let line = line.trim();
        let Some((names, act)) = line.split_once("=> Action::") else { continue };
        let act = act.trim().trim_end_matches(',');
        let spellings: Vec<&str> = names
            .split('|')
            .filter_map(|s| s.trim().strip_prefix('"'))
            .filter_map(|s| s.strip_suffix('"'))
            .collect();
        if !spellings.is_empty() {
            by_action.push((act, spellings));
        }
    }
    assert!(by_action.len() >= 40, "読めていない: {by_action:?}");

    let in_table: Vec<&str> =
        cian_lua::settings_keymap::binds().iter().map(|b| b.action).collect();
    let missing: Vec<_> = by_action
        .iter()
        .filter(|(_, spell)| !spell.iter().any(|s| in_table.contains(s)))
        .map(|(a, _)| *a)
        .collect();
    let accepted: Vec<&str> = by_action.iter().flat_map(|(_, s)| s.clone()).collect();
    let invented: Vec<_> = in_table.iter().filter(|n| !accepted.contains(n)).collect();
    assert!(missing.is_empty(), "設定画面から縛れない動作があります: {missing:?}");
    assert!(invented.is_empty(), "cian が受け取らない名前が表にあります: {invented:?}");
    // **動作ごとに1行**。別名で二重に出さない。
    assert_eq!(in_table.len(), by_action.len(), "表の行数が動作の数と違います");

    // **説明が空の行を作らない。** 画面に出るのは名前と説明で、
    // 名前だけの行は「これは何？」に答えない。
    for b in cian_lua::settings_keymap::binds() {
        assert!(!b.label_ja.trim().is_empty(), "{}: 日本語の説明が無い", b.action);
        assert!(!b.label_en.trim().is_empty(), "{}: 英語の説明が無い", b.action);
    }
}
