//! エディタの編集（vim の演算子・挿入・取り消し・保存）の試験。

use super::*;

    /// notepad のキー操作では、開いたファイルが入力できる状態になり、`j` も `:` も文字として入ることを確かめる。
    /// vim のキー操作は変わらない。失敗すると、入力した字がカーソルの移動に使われる。
    #[test]
    fn notepad_style_types_where_vim_style_navigates() {
        // 既定の vim のキー操作では、`j` が下へ動き、`:` がコマンドの入力欄を開く。
        let (_d, mut app) = viewer_on("alpha\nbravo\n");
        assert_eq!(app.edit_style, EditStyle::Vim, "vim is the default");
        assert!(matches!(app.popup, Popup::Viewer { editing: false, .. }), "opens reading");
        app.handle_key(key('j')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { line: 1, .. }), "j moved down");
        assert_eq!(viewer_lines(&app), vec!["alpha".to_string(), "bravo".into()], "and typed nothing");

        // notepad のキー操作では、同じキーが文字になる。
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

    /// Shift と矢印で選択が伸び、矢印だけで選択が外れ、選択中の入力が選択を置き換えることを確かめる。
    /// 置き換えは切り取りではないため、クリップボードの中身は変わらない。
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

        // 入力した字が、選択した範囲を置き換える。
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

        // 矢印だけを押下すると、選択が外れる。
        app.handle_key(shift_right()).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { visual: Some(_), .. }), "selected again");
        app.handle_key(code(KeyCode::Left)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { visual: None, .. }), "and let go");
    }

    /// エディタのキー操作（vim と notepad）を、一覧では `T`、エディタの中ではメニューで切り替えられることを確かめる。
    /// エディタの中では `T` を別の操作に使うため、下端のキーの案内にも `T` を出さない。
    #[test]
    fn the_editor_grammar_is_reachable_from_where_you_are() {
        // 一覧では `T` が切り替えのメニューを開き、エディタのキー操作の行がある。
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

        // エディタの中では `T` を使えないため、パネルのメニューから切り替える。
        let (_d, mut app) = viewer_on("alpha\n");
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        let Popup::ContextMenu { items, .. } = &app.popup else {
            panic!("Shift+Enter opens the panel's menu, got {:?}", app.popup)
        };
        assert!(
            items.contains(&MenuItem::ViewerEditStyle),
            "and the switch is in it: {items:?}",
        );

        // `:notepad` のコマンドでも切り替わる。
        let (_d, mut app) = viewer_on("alpha\n");
        run_cmd(&mut app, "notepad");
        assert_eq!(app.edit_style, EditStyle::Notepad);
        // `:vim` は外部のエディタを開くコマンドのため、vim のキー操作に戻すコマンドは `:editstyle vim` である。
        run_cmd(&mut app, "editstyle vim");
        assert_eq!(app.edit_style, EditStyle::Vim);

        // 使えない場所のキーを、下端の案内に出さない。
        let (_d, app) = viewer_on("alpha\n");
        let keys: Vec<&str> = key_hints(&app).into_iter().map(|(k, _)| k).collect();
        assert!(!keys.contains(&"T"), "T is not the editor's key: {keys:?}");
    }

    /// notepad のキー操作で、Ctrl+Z と Ctrl+Y が入力を戻し、やり直すことを確かめる。
    /// 続けて入力した文字は1回でまとめて戻り、改行は別の1回で戻る。失敗すると、入力を取り消せない。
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

        // 1回の Ctrl+Z で、続けて入力した文字がまとめて戻る。
        app.handle_key(undo()).unwrap();
        assert_eq!(
            viewer_lines(&app).first().map(String::as_str),
            Some("alpha"),
            "the run came back as a unit: {:?}",
            viewer_lines(&app),
        );
        app.handle_key(redo()).unwrap();
        assert_eq!(viewer_lines(&app).first().map(String::as_str), Some("abcalpha"), "and went again");

        // 改行は入力を区切るため、別の1回で戻る。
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

        // 選択した範囲に文字を入力した場合は、範囲の削除と入力が1回でまとめて戻る。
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

    /// notepad のキー操作でも、Esc を3回押下するとファイルが閉じることを確かめる。
    /// 失敗すると、キーボードでファイルを閉じる手段が減る。
    #[test]
    fn notepad_style_keeps_the_three_escape_way_out() {
        let (_d, mut app) = viewer_on("alpha\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();

        // 選択を外した Esc は、3回のうちに数えない。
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

    /// Alt+Shift と矢印で、VS Code や Notepad++ と同じく矩形を選択することを確かめる。
    /// 失敗すると、表示した範囲とコピーした範囲が食い違う。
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

        // Shift だけの矢印は、矩形を伸ばさずに、カーソルの位置から文字の選択を始め直す。
        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT)).unwrap();
        assert!(
            matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Char), .. }),
            "back to a run: {:?}",
            app.popup,
        );
    }

    /// notepad のキー操作の選択が、コピー・切り取り・表示・削除のどれでも同じ位置で終わることを確かめる。
    /// カーソルは字の間にあり、vim のように右の字を含めると1字多く切り取られる。
    #[test]
    fn a_notepad_selection_ends_where_it_looks_like_it_ends() {
        let sel5 = |app: &mut App| {
            for _ in 0..5 {
                app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::SHIFT)).unwrap();
            }
        };

        // コピーは、選択した5文字だけを取る。
        let (_d, mut app) = viewer_on("alpha bravo\n");
        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();
        sel5(&mut app);
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(app.yank.as_deref(), Some("alpha"), "not \"alpha \"");

        // 切り取りは、コピーした文字だけを消す。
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

        // vim のキー操作では、`v` の選択がカーソルの下の字を含む。
        let (_d, mut app) = viewer_on("alpha bravo\n");
        app.handle_key(key('v')).unwrap();
        for _ in 0..4 {
            app.handle_key(key('l')).unwrap();
        }
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(app.yank.as_deref(), Some("alpha"), "vim's v then 4l is still five");
    }

    /// notepad のキー操作の Esc が、選択を外してから、閉じる回数に数えられることを確かめる。
    /// 保存していない編集がある場合は、3回目で確認を出す。失敗すると、編集が断りなく失われる。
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

        // 保存していない編集があると、3回目の Esc は閉じずに確認する。
        // Esc を押し続けただけで、編集が失われるのを防ぐためである。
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
        // 確認を断ると、編集の残ったファイルに戻る。
        app.handle_key(key('n')).unwrap();
        match &app.popup {
            Popup::Viewer { dirty, .. } => assert!(*dirty, "the edits came back"),
            other => panic!("the panel should be back, got {other:?}"),
        }
        // 確認に `y` と答えると、ファイルが閉じる。
        for _ in 0..3 {
            app.handle_key(code(KeyCode::Esc)).unwrap();
        }
        app.handle_key(key('y')).unwrap();
        assert!(!matches!(app.popup, Popup::Viewer { .. }), "closed on yes");
    }

    /// 保存していない編集が無いファイルは、Esc の3回で確認を出さずに閉じることを確かめる。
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

    /// 切り替えのメニューで選んだキー操作が、次に開くファイルに適用され、名前が画面に出ることを確かめる。
    /// 開いているファイルへの適用は、`:notepad` で確かめる。
    #[test]
    fn the_toggles_menu_switches_the_editor_grammar() {
        let (d, mut app) = app_with(&["note.txt"]);
        std::fs::write(d.path().join("note.txt"), "alpha\n").unwrap();
        let row = app
            .toggle_rows()
            .into_iter()
            .position(|(id, ..)| id == crate::toggles::ToggleId::EditStyle)
            .expect("the switch is in the menu");
        app.start_toggles();
        for _ in 0..row {
            app.handle_key(key('j')).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.edit_style, EditStyle::Notepad);
        app.handle_key(code(KeyCode::Esc)).unwrap();

        cursor_on(&mut app, "note.txt");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "notepad takes text");
        app.handle_key(code(KeyCode::F(12))).unwrap();
        let screen = render(&mut app, 100, 30).join("\n");
        assert!(screen.contains("NOTEPAD"), "the badge names the grammar:\n{screen}");

        let (_d2, mut app) = viewer_on("alpha\n");
        assert!(matches!(app.popup, Popup::Viewer { editing: false, .. }), "vim opens reading");
        vkeys(&mut app, ":notepad");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "the open file follows");
    }

    /// ファイルを開いたまま切り替えのメニューでキー操作を変えると、開いているファイルのすべてに適用されることを確かめる。
    /// 失敗すると、メニューは notepad と表示するのに、ファイルでは文字を入力できない。
    #[test]
    fn switching_the_grammar_in_the_menu_reaches_every_open_file() {
        let (_d, mut app) = split_two_files(8);
        let row = app
            .toggle_rows()
            .into_iter()
            .position(|(id, ..)| id == crate::toggles::ToggleId::EditStyle)
            .unwrap();
        for on in [true, false] {
            app.start_toggles();
            for _ in 0..row {
                app.handle_key(key('j')).unwrap();
            }
            app.handle_key(code(KeyCode::Enter)).unwrap();
            app.handle_key(code(KeyCode::Esc)).unwrap();
            assert_eq!(app.edit_style == EditStyle::Notepad, on);
            let editing = |p: &Popup| matches!(p, Popup::Viewer { editing: true, .. });
            assert_eq!(editing(&app.popup), on, "the file being read");
            assert_eq!(app.viewer_split.as_deref().map(editing), Some(on), "the other half");
        }
    }

    /// 編集中の Ctrl+X が行を切り取り、`d` の文字を入力しないことを確かめる。
    /// 切り取りは内部で `d` の演算子を使うため、順序を誤ると `d` がファイルに入り、行は消えない。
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

    /// 入力欄を開いている間の貼り付けが、後ろのファイルではなく入力欄に入ることを確かめる。
    #[test]
    fn a_paste_goes_to_the_prompt_over_the_file_not_into_it() {
        // `:` の入力欄では、Ctrl+V が後ろのファイルを書き換えない。
        let (_d, mut app) = viewer_on("alpha\nbravo\n");
        app.yank = Some("zulu\n".into()); // 貼り付ける文が無いと、貼り付け先を誤っても検知できない。
        let before = viewer_lines(&app);
        app.handle_key(key(':')).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { sub_input: Some(_), .. }));
        app.handle_key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(viewer_lines(&app), before, "the file was not edited behind the prompt");
        assert!(
            matches!(&app.popup, Popup::Viewer { sub_input: Some(_), .. }),
            "and the prompt is still open",
        );
        // 端末から届いた貼り付けは、改行を除いて入力欄に入る。
        app.insert_into_active_text("zulu\n");
        match &app.popup {
            Popup::Viewer { sub_input: Some(s), .. } => assert!(s.ends_with("zulu"), "got {s:?}"),
            other => panic!("the prompt should be open, got {other:?}"),
        }
        assert_eq!(viewer_lines(&app), before, "and still not in the file");

        // 置換の入力欄では、カーソルのある欄に貼り付ける。ファイルには入れない。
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

    /// 編集中も F キーが動作することを確かめる。F キーは文字ではないため、エディタは受け取らない。
    /// 失敗すると、`i` を押下した後に F2 や F12 が動作しなくなる。
    #[test]
    fn f_keys_still_work_while_editing() {
        let (_d, mut app) = viewer_on("alpha\n");
        app.handle_key(key('i')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }));
        let zoomed = app.zoomed;
        app.handle_key(code(KeyCode::F(12))).unwrap();
        assert_ne!(app.zoomed, zoomed, "F12 reached the window from inside the editor");
        // F キーを押下しても、ファイルに文字は入らない。
        assert_eq!(viewer_lines(&app), vec!["alpha".to_string()], "the file is untouched");
    }

    /// `jj` で入力を終え、2つの `j` がファイルに残らないことを確かめる。
    /// 日本語のキーボードで入る3通りの字（`JJ_ESCAPES`）をすべて試す。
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

    /// 開いた後に別の人が書き換えたファイルを、`:w` が上書きせずに断ることを確かめる。
    /// 失敗すると、共有フォルダの同じファイルで、先に保存した人の内容が消える。`:w!` は上書きする。
    #[test]
    fn saving_refuses_a_file_that_changed_underneath() {
        let (d, mut app) = viewer_on("one\n");
        let path = match &app.popup {
            Popup::Viewer { path, .. } => path.clone(),
            _ => panic!("no viewer"),
        };
        // 別の人の書き込みを模す。違いを検出できるように、更新日時を120秒前にする。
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

        // `:w!` は上書きする。
        app.save_viewer_file_forced(true);
        assert!(
            std::fs::read_to_string(&path).unwrap().starts_with('X'),
            "the bang wrote it"
        );
        drop(d);
    }

    /// 編集中の `:` が、コマンドの入力欄を開かずに文字として入ることを確かめる。
    /// 失敗すると、YAML の項目や `foo::bar` を入力できない。
    #[test]
    fn colon_types_a_colon_while_editing() {
        let (_d, mut app) = viewer_on("one\n");
        // 閲覧中の `:` は、コマンドの入力欄を開く。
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

        // Esc で編集を終えると、`:` が再びコマンドの入力欄を開く。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.handle_key(key(':')).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { sub_input: Some(_), .. }));
    }

    /// `:s` の置換がすべての一致を一度に置き換え、`u` の1回で元に戻ることを確かめる。
    #[test]
    fn viewer_replace_all_is_one_undo_step() {
        let (_d, mut app) = viewer_on("alpha bravo\nbravo charlie\nbravo\n");
        app.handle_key(key(':')).unwrap();
        // 入力欄は空で開く。`s/` を入れておくと、ほかのコマンドを打つ前に消す手間がかかるためである。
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

    /// `c` を付けた置換が1件ずつ尋ね、`y` で置き換え、`n` で飛ばすことを確かめる。
    /// 終わると、置き換えた件数と飛ばした件数を表示する。
    #[test]
    fn viewer_replace_can_confirm_each_one() {
        let (_d, mut app) = viewer_on("x one\nx two\nx three\n");
        app.handle_key(key(':')).unwrap();
        for c in "s/x/Y/c".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { sub_walk: Some(_), .. }), "walk started");

        app.handle_key(key('y')).unwrap(); // 0 行目は置き換える
        app.handle_key(key('n')).unwrap(); // 1 行目は飛ばす
        app.handle_key(key('y')).unwrap(); // 2 行目を置き換えると、確認が終わる
        assert!(matches!(app.popup, Popup::Viewer { sub_walk: None, .. }), "walk finished");
        assert_eq!(viewer_lines(&app), ["Y one", "x two", "Y three"]);
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains('2') && msg.contains('1'), "reports 2 replaced, 1 skipped: {msg}");
    }

    /// CRLF のファイルを編集して保存しても、改行が CRLF のまま残ることを確かめる。
    /// 失敗すると、Windows のファイルの全行が LF に書き換わる。`:crlf` と `:lf` は明示して変換する。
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

        // 編集して保存しても、CRLF が残る。
        app.handle_key(key('i')).unwrap();
        app.handle_key(key('X')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)).unwrap();
        let raw = std::fs::read(&f).unwrap();
        assert!(raw.windows(2).any(|w| w == b"\r\n"), "still CRLF after saving");
        assert_eq!(String::from_utf8_lossy(&raw), "Xone\r\ntwo\r\n");

        // `:lf` は、明示した場合だけ改行を変換する。
        app.handle_key(code(KeyCode::Esc)).unwrap(); // 入力を終える
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("lf".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)).unwrap();
        let raw = std::fs::read(&f).unwrap();
        assert!(!raw.contains(&b'\r'), "converted to LF on request: {:?}", String::from_utf8_lossy(&raw));
    }

    /// 置換の対象を、選択した行に限れることを確かめる。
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

    /// 行の変換が、ファイル全体か選択した行に適用され、それぞれ1回の `u` で戻ることを確かめる。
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
        // 変換は1つずつ戻るため、1回の `u` で並べ替えた状態に戻る。
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app), ["a", "b", "c"]);

        // 全角の英数字は半角に、半角カナは全角になる。
        let (_d2, mut app) = viewer_on("ＡＢＣ１２３\nｶﾞｯｺｳ\n");
        run(&mut app, "han");
        assert_eq!(viewer_lines(&app), ["ABC123", "ガッコウ"]);

        // 選択がある場合は、選択した2行だけを並べ替える。
        let (_d3, mut app) = viewer_on("z\nd\nc\na\n");
        if let Popup::Viewer { line, .. } = &mut app.popup {
            *line = 1;
        }
        app.handle_key(key('V')).unwrap();
        app.handle_key(key('j')).unwrap();
        run(&mut app, "sort");
        assert_eq!(viewer_lines(&app), ["z", "c", "d", "a"], "only the selected pair moved");
    }

    /// 編集して保存しても、タブと BOM が残ることを確かめる。
    /// 失敗すると、Makefile の字下げが空白に変わって動かなくなり、BOM が断りなく消える。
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
        // タブは、画面では4桁の幅で描く。
        // 記号の表示が有効なら（既定）、先頭の桁にタブの記号を出す。
        let screen = render(&mut app, 100, 30).join("\n");
        assert!(screen.contains("→   echo one↓"), "the tab and the line ending are marked: {screen}");
        app.show_ws = false;
        let plain = render(&mut app, 100, 30).join("\n");
        assert!(plain.contains("    echo one"), "and plain with the marks off");
        app.show_ws = true;

        // タブは1文字だが、画面では4桁を占める。クリックの位置は、同じ幅の計算で文字に戻す。
        // タブのどの桁を押下してもタブになり、次の桁が最初の字になる。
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

        // タブの無い行を編集して保存する。
        if let Popup::Viewer { line, .. } = &mut app.popup {
            *line = 0;
        }
        app.handle_key(key('o')).unwrap(); // 行を開いて入力を始める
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

    /// 複数のファイルをマークして F3 を押下すると、すべてがタブで開くことを確かめる。
    /// 失敗すると、先頭のファイルだけが開き、残りの選択が無視される。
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

        // F2 で次のファイルへ移り、最後の次は先頭に戻る。
        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert_eq!(shown(&app), "BBB");
        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert_eq!(shown(&app), "CCC");
        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert_eq!(shown(&app), "AAA", "wrapped round");
        app.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(shown(&app), "CCC", "and back the other way");

        // タブごとに、カーソルの位置と編集の内容が残る。
        if let Popup::Viewer { line, .. } = &mut app.popup {
            *line = 0;
        }
        app.handle_key(code(KeyCode::F(2))).unwrap(); // a.txt へ移る
        app.handle_key(key('i')).unwrap();
        app.handle_key(key('X')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(shown(&app), "XAAA", "edited");
        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert_eq!(shown(&app), "BBB", "the other tab is untouched");
        app.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(shown(&app), "XAAA", "and the edit is still there on return");

        // `:q` は表示中のファイルだけを閉じ、最後の1つでビューアが閉じる。
        // 編集したタブは `:q!` で閉じる。
        quit_viewer_discarding(&mut app);
        assert_eq!(app.viewer_tab_count(), 2, "one closed, two left");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "still viewing");
        quit_viewer(&mut app);
        quit_viewer(&mut app);
        assert!(matches!(app.popup, Popup::None), "the last one closes it");
        assert_eq!(app.viewer_tab_count(), 0);
    }

    /// `p` が後ろ、`P` が前に貼り付け、行単位でコピーしたものは行として入ることを確かめる。
    #[test]
    fn p_and_shift_p_paste_after_and_before() {
        let (_d, mut app) = viewer_on("one\ntwo\nthree\n");
        let lines = |app: &App| viewer_lines(app);

        // 行単位では、`V` と `y` で行をコピーし、`p` で下の行に入れる。
        app.handle_key(KeyEvent::new(KeyCode::Char('V'), KeyModifiers::SHIFT)).unwrap();
        app.handle_key(key('y')).unwrap();
        // コピーした文字は cian の中にも持つ。SSH 先の機械にはクリップボードが無いことが多く、
        // 持たないと、ファイルの中の貼り付けもできないためである。
        assert_eq!(app.yank.as_deref(), Some("one\n"), "the yank carries its newline");
        // 別の行に移ってから貼り付ける。コピーした行の上では、`p` と `P` の結果が同じになるためである。
        vkeys(&mut app, "ggjp");
        assert_eq!(lines(&app), ["one", "two", "one", "three"], "below the cursor");
        vkeys(&mut app, "uggj");
        app.handle_key(KeyEvent::new(KeyCode::Char('P'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(lines(&app), ["one", "one", "two", "three"], "above it");

        // 文字単位では、`p` がカーソルの字の後ろに入れる。
        let (_d2, mut app) = viewer_on("abc\n");
        app.handle_key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE)).unwrap();
        app.handle_key(key('y')).unwrap(); // 「a」をコピーする
        vkeys(&mut app, "0lp");
        assert_eq!(lines(&app), ["abac"], "after the cursor");
        vkeys(&mut app, "u0l");
        app.handle_key(KeyEvent::new(KeyCode::Char('P'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(lines(&app), ["aabc"], "before it");
    }

    /// zip の中のファイルを F3 で開いて保存すると、zip の中に書き戻ることを確かめる。
    /// 失敗すると、編集した内容が一時ファイルだけに残り、zip は変わらない。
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
        // conf/ に入り、中のファイルにカーソルを置く。
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name.starts_with("conf")).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "app.ini").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the member opened: {:?}", app.popup);

        // 編集して保存する。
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

        // zip の中のファイルに、編集した内容が入っている。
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

    /// 「すべて選択」が、一覧では全項目のマーク、ビューアではファイル全体の選択になることを確かめる。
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

        // ビューアでは行単位の選択になり、`y` でコピーし、Esc で外せる。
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

        // Ctrl が届かない端末でも、別のキーを割り当てて使える。
        let (_d3, mut app) = app_with_keymaps(&["a.txt"], vec![("alt+a", "mark_all".into())]);
        app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::ALT)).unwrap();
        assert_eq!(app.active_pane().unwrap().marks.len(), 1);
    }

    /// `=` が左右に分けた2つのファイルを比べ、元の行に印を付けることを確かめる。
    /// 比べている間も両方を編集でき、編集に合わせて結果が変わる。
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

        // 分割していない場合は、何をすればよいかを表示する。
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

        // `]c` と `[c` で次と前の違いへ移る。vimdiff と同じキーである。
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

        // 片側を編集して行の内容をそろえると、違いの印が消える。
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("s/old/new/".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["same", "new", "gone", "tail"], "edited in place");
        let _ = render(&mut app, 160, 30);
        assert_eq!(marks(&app)[1], Mark::Same, "the edit closed the difference");

        // もう一度 `=` を押下すると、比較が終わる。
        app.handle_key(key('=')).unwrap();
        assert!(app.viewer_diff.is_none());

        // 使えない場合の案内は、同じ文でも、キーを押下するたびに出す。
        // 2回目から出ないと、キーが反応していないように見えるためである。
        app.handle_key(KeyEvent::new(KeyCode::F(10), KeyModifiers::SHIFT)).unwrap();
        for _ in 0..3 {
            // 前の回の案内が残っていると、2回目が出たことを確かめられないため、先に消す。
            app.message = None;
            app.handle_key(key('=')).unwrap();
            assert!(app.message.as_deref().unwrap_or("").contains("F8"), "said so again");
            app.handle_key(code(KeyCode::Down)).unwrap();
        }
    }

    /// ビューアの `?` が、エディタのパネルで使えるキーだけを並べることを確かめる。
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
        // ビューアでできない操作は載せない。
        for absent in ["Rename", "SSH", "trash"] {
            assert!(!text.contains(absent), "{absent:?} does not belong here:\n{text}");
        }
        // 使えるキーを、操作の種類ごとに載せる。
        for present in ["Move", "Edit", "gg", "zz", "*", ">>", ":wq"] {
            assert!(text.contains(present), "{present:?} is missing:\n{text}");
        }
        // ダイアログの高さに収まらないため、上下に送れる。
        app.handle_key(key('j')).unwrap();
        let Popup::Report { scroll, .. } = &app.popup else { panic!("gone") };
        assert_eq!(*scroll, 1);
        // Esc でファイルに戻る。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "back to the file");
    }

    /// シェルパネルと同じキーで、2つのファイルを左右に並べられることを確かめる。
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
        // 開いてから F12 で画面全体に広げる。確かめるのは、広げた画面での分割の配置である。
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

        // Shift+F8 で、次のタブのファイルを隣に並べる。
        app.handle_key(KeyEvent::new(KeyCode::F(8), KeyModifiers::SHIFT)).unwrap();
        assert!(app.viewer_split.is_some(), "split");
        assert_eq!(shown(&app), "AAA");
        assert_eq!(other(&app), "BBB");
        // 画面に出ているファイルは、タブの列から外れる。
        assert!(app.viewer_tabs.is_empty(), "both halves are on screen");

        // Shift+L で隣へ移り、Shift+H で戻る。
        app.handle_key(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(shown(&app), "BBB", "the keyboard is on the other half");
        app.handle_key(KeyEvent::new(KeyCode::Char('H'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(shown(&app), "AAA");

        // 2つのファイルを左右に描く。移るのはカーソルだけで、ファイルの左右は入れ替わらない。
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

        // Shift+F10 は、カーソルのある側を残し、もう片方をタブに戻す。
        app.handle_key(KeyEvent::new(KeyCode::F(10), KeyModifiers::SHIFT)).unwrap();
        assert!(app.viewer_split.is_none(), "one file again");
        assert_eq!(shown(&app), "AAA", "the half in focus stayed");
        assert_eq!(app.viewer_tab_count(), 2, "the other went back to the tabs");
        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert_eq!(shown(&app), "BBB", "and is still reachable");
    }

    /// a.txt（AAA）と b.txt（BBB）をタブで開き、AAA を左か上、BBB を右か下に出して分割する。
    fn split_two_files(split_key: u8) -> (tempfile::TempDir, App) {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "AAA\n").unwrap();
        std::fs::write(d.path().join("b.txt"), "BBB\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p.clone(), en_config()).unwrap();
        app.open_viewer_tabs(&[p.join("a.txt"), p.join("b.txt")]);
        app.handle_key(KeyEvent::new(KeyCode::F(split_key), KeyModifiers::SHIFT)).unwrap();
        assert!(app.viewer_split.is_some(), "split");
        assert_eq!(app.viewer_split_lr, split_key == 8, "the direction asked for");
        (d, app)
    }

    /// 分割の `reading_second` の側を読んでいるときに Shift+F10 を押下し、読んでいる側が残ることを確かめる。
    /// もう片方には未保存の編集を入れておき、タブに戻した後も残っていることを確かめる。
    fn assert_close_keeps_reading(split_key: u8, reading_second: bool) {
        let (_d, mut app) = split_two_files(split_key);
        let (read, closed) = if reading_second { ("BBB", "AAA") } else { ("AAA", "BBB") };
        // `L` は右か下、`H` は左か上へ移るキーである。
        let (to_read, to_closed) = if reading_second { ('L', 'H') } else { ('H', 'L') };

        // 閉じる側の先頭の1文字を `x` で消し、保存しないまま読む側へ移る。
        app.handle_key(KeyEvent::new(KeyCode::Char(to_closed), KeyModifiers::SHIFT)).unwrap();
        app.handle_key(key('x')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char(to_read), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(viewer_lines(&app).join("\n"), read, "reading this half");

        app.handle_key(KeyEvent::new(KeyCode::F(10), KeyModifiers::SHIFT)).unwrap();
        assert!(app.viewer_split.is_none(), "one file again");
        assert_eq!(viewer_lines(&app).join("\n"), read, "the half being read stayed");
        assert!(matches!(app.popup, Popup::Viewer { dirty: false, .. }), "and is untouched");
        assert_eq!(app.viewer_tab_count(), 2, "the other went back to the tabs");
        // タブの並びは分割する前と同じで、a.txt が1番目、b.txt が2番目である。
        assert_eq!(app.viewer_tab_idx, usize::from(reading_second), "the tab order is unchanged");

        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert_eq!(viewer_lines(&app).join("\n"), closed[1..], "the edit survived");
        assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "and is still unsaved");
    }

    /// 左右の分割で左を読んでいる場合に、左が残ることを確かめる。
    #[test]
    fn closing_the_split_keeps_the_left_half() {
        assert_close_keeps_reading(8, false);
    }

    /// 左右の分割で右を読んでいる場合に、右が残ることを確かめる。
    #[test]
    fn closing_the_split_keeps_the_right_half() {
        assert_close_keeps_reading(8, true);
    }

    /// 上下の分割で上を読んでいる場合に、上が残ることを確かめる。
    #[test]
    fn closing_the_split_keeps_the_top_half() {
        assert_close_keeps_reading(9, false);
    }

    /// 上下の分割で下を読んでいる場合に、下が残ることを確かめる。
    #[test]
    fn closing_the_split_keeps_the_bottom_half() {
        assert_close_keeps_reading(9, true);
    }

    /// 端末からの貼り付けが、1回の編集としてファイルに入り、1回の `u` で戻ることを確かめる。
    /// 失敗すると、貼り付けた文字がどこにも入らないか、1文字ずつの編集になる。
    #[test]
    fn a_terminal_paste_lands_in_the_viewer_in_one_edit() {
        let (_d, mut app) = viewer_on("first\nsecond\n");
        let before = viewer_lines(&app).join("\n");

        // 閲覧中は、`p` と同じ位置に、改行も含めて入る。
        app.insert_into_active_text("alpha\nbeta\n");
        let after = viewer_lines(&app);
        assert!(after.iter().any(|l| l.contains("alpha")), "the text is in: {after:?}");
        assert!(after.iter().any(|l| l.contains("beta")));
        assert!(after.len() > 2, "both lines landed: {after:?}");

        // 1回の編集のため、1回の `u` で元に戻る。
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app).join("\n"), before, "the paste undoes in one step");

        // 編集中は、次の行ではなくカーソルの位置に入る。
        app.handle_key(key('i')).unwrap();
        app.insert_into_active_text("XY");
        let l = viewer_lines(&app);
        assert!(l[0].starts_with("XY"), "at the cursor: {l:?}");
    }

    /// ファイルの上に入力欄を開いている間の貼り付けが、入力欄に入ることを確かめる。
    /// 失敗すると、検索の文字がファイルに混ざり、検索の欄は空のままになる。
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

        // `:` の入力欄も同じである。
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

    /// 回数を先に打つと、`G` だけでなくすべての移動が、回数の分だけ繰り返されることを確かめる。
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
        // 先頭へ移るキーは `g` ではなく `gg` である。`gJ` など、`g` で始まるキーと分けるためである。
        for k in ['5', 'g', 'g'] {
            app.handle_key(key(k)).unwrap();
        }
        assert_eq!(line(&app), 4, "5gg is line 5");
    }

    /// 演算子と移動を組み合わせられることを確かめる（`dw`・`d2w`・`d$`・`cw`・`yy`・`dj`）。
    #[test]
    fn operators_take_motions_and_counts() {
        let keys = |app: &mut App, s: &str| {
            for c in s.chars() {
                app.handle_key(key(c)).unwrap();
            }
        };
        // `dw` は1語を消す。
        let (_d, mut app) = viewer_on("alpha beta gamma\nsecond\n");
        keys(&mut app, "dw");
        assert_eq!(viewer_lines(&app)[0], "beta gamma");
        // `d2w` は2語を消す。
        let (_d2, mut app2) = viewer_on("alpha beta gamma\n");
        keys(&mut app2, "d2w");
        assert_eq!(viewer_lines(&app2)[0], "gamma");
        // `d$` は行末の字まで消す。
        let (_d3, mut app3) = viewer_on("alpha beta\n");
        keys(&mut app3, "ld$");
        assert_eq!(viewer_lines(&app3)[0], "a");
        // `dd` は1行、`2dd` は2行を消す。
        let (_d4, mut app4) = viewer_on("one\ntwo\nthree\nfour\n");
        keys(&mut app4, "dd");
        assert_eq!(viewer_lines(&app4), ["two", "three", "four"]);
        keys(&mut app4, "2dd");
        assert_eq!(viewer_lines(&app4), ["four"]);
        // `dj` は、カーソルの桁に関係なく2行を消す。
        let (_d5, mut app5) = viewer_on("one\ntwo\nthree\n");
        keys(&mut app5, "lldj");
        assert_eq!(viewer_lines(&app5), ["three"]);
        // `cw` は語を消して入力を始める。
        let (_d6, mut app6) = viewer_on("alpha beta\n");
        keys(&mut app6, "cw");
        assert!(matches!(app6.popup, Popup::Viewer { editing: true, .. }), "c opens the editor");
        // vi と同じく、`cw` は語の後ろの空白を残す。`ce` と同じ範囲になる。
        assert_eq!(viewer_lines(&app6)[0], " beta");
        // `yy` は、内容を変えずに行をコピーする。
        let (_d7, mut app7) = viewer_on("one\ntwo\n");
        keys(&mut app7, "yy");
        assert_eq!(viewer_lines(&app7), ["one", "two"], "yank changes nothing");
        assert_eq!(app7.yank.as_deref(), Some("one\n"));
    }

    /// テキストオブジェクト（`ciw`・`di"`・`da(`）を演算子の対象にできることを確かめる。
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

    /// マーク、移動の履歴、`.` による繰り返しが動くことを確かめる。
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

        // `ma` で印を付け、離れた行から `'a` で戻る。
        keys(&mut app, "5jma");
        assert_eq!(at(&app), 5);
        keys(&mut app, "20j");
        assert_eq!(at(&app), 25);
        keys(&mut app, "'a");
        assert_eq!(at(&app), 5, "'a came back to the mark");
        // 付けていない印を指定した場合は、移動せずに理由を表示する。
        keys(&mut app, "'z");
        assert_eq!(at(&app), 5);
        assert!(app.message.as_deref().is_some_and(|m| m.contains('z')), "{:?}", app.message);

        // `G` は移動の履歴に入る。Ctrl+O で元の行へ戻り、Ctrl+I で進む。
        keys(&mut app, "G");
        assert_eq!(at(&app), 59);
        app.handle_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(at(&app), 5, "Ctrl+O went back");
        app.handle_key(KeyEvent::new(KeyCode::Char('i'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(at(&app), 59, "Ctrl+I forward again");

        // `.` は、入力した文字も含めて直前の変更を繰り返す。
        let (_d2, mut app2) = viewer_on("alpha beta\ngamma delta\n");
        keys(&mut app2, "cwX");
        app2.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(viewer_lines(&app2)[0], "X beta", "cw then typing");
        keys(&mut app2, "j0");
        keys(&mut app2, ".");
        assert_eq!(viewer_lines(&app2)[1], "X delta", ". did it again, here");

        // `x` も `.` で繰り返せる。
        let (_d3, mut app3) = viewer_on("abcdef\n");
        keys(&mut app3, "x");
        keys(&mut app3, "..");
        assert_eq!(viewer_lines(&app3)[0], "def", "x then two dots");
    }

    /// 保存しても、ファイルの末尾の改行の有無が変わらないことを確かめる。
    /// 改行を足すと1バイト増える。画面には出ず git の差分で初めて分かるため、バイトで比べる。
    #[test]
    fn saving_keeps_the_ending_the_file_arrived_with() {
        // 末尾の改行の有無と、改行の種類（LF と CRLF）を組み合わせた4通りを試す。
        // CRLF で書かれて改行で終わらないファイルは、LF だけの試験では確かめられない。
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
                .expect("一覧に名前がありません");
            app.active_pane_mut().unwrap().cursor = i;
            app.handle_key(code(KeyCode::Enter)).unwrap();
            assert!(matches!(app.popup, Popup::Viewer { .. }), "ビューアで開けていない: {}", name);
            // 中身を変えずに保存する。末尾の改行が変わるかどうかだけを確かめるためである。
            for k in [':', 'w'] {
                app.handle_key(key(k)).unwrap();
            }
            app.handle_key(code(KeyCode::Enter)).unwrap();
            assert_eq!(
                std::fs::read_to_string(&at).unwrap(),
                body,
                "{} は、開いて保存しただけで中身が変わった（message: {:?}）",
                name,
                app.message
            );
        }
    }

    /// `:new` で空のファイルを開いて書き始められ、`:w <名前>` で名前を付けて保存できることを確かめる。
    #[test]
    fn a_new_file_starts_empty_and_takes_a_name_when_saved() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // `:new` は、名前の無い空のファイルを、使用中のペインの位置に開く。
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

        // `:w` だけでは名前を決めずに理由を表示する。`:w <名前>` は書き込み、以後の名前にする。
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

    /// 置換の入力欄の2つの欄と3つの切り替え、1件ずつとまとめての置換を確かめる。
    /// ファイルを見ながら置換できるように、ダイアログではなく1行の入力欄にしている。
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
        // `:` や `/` と同じ行に、入力した文字を表示する。
        let bar = crate::render::editor_prompt(&app.popup, app.lang).unwrap();
        assert!(bar.contains("cat") && bar.contains("dog"), "the bar shows both: {bar}");

        // Enter は最初の一致だけを置き換え、一致した位置で止まる。
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(lines(&app)[0], "dog CAT", "one replaced, the rest untouched");

        // Shift+Enter は残りをすべて置き換える。
        // 既定では大文字と小文字を区別せず、語の一部にも一致するため、`CAT` と `cattle` も変わる。
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert_eq!(lines(&app), vec!["dog dog", "dogtle", "dog"]);

        // 単語単位にすると、`cattle` は変わらない。
        // 切り替えが Alt なのは、入力欄では文字のキーを入力に使うためである。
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

        // 大文字と小文字を区別すると、`CAT` は変わらない。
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

        // 正規表現で一致した文字を置き換える。
        let (_d, mut app) = viewer_on("ORA-1234 here\n");
        app.handle_key(ctrl('h')).unwrap();
        for c in r"ORA-\d+".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(alt('r')).unwrap(); // ワイルドカード
        app.handle_key(alt('r')).unwrap(); // 正規表現
        app.handle_key(code(KeyCode::Tab)).unwrap();
        for c in "E".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert_eq!(lines(&app), vec!["E here"], "the regex matched");

        // Esc は入力欄を閉じ、ファイルを変えない。
        app.handle_key(ctrl('h')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { replace: None, .. }), "the bar closed");
        assert_eq!(lines(&app), vec!["E here"]);
    }

    /// 選択を `x` で切り取り、`p` で戻せることを確かめる。
    /// 失敗すると、切り取った文字が消え、前にコピーした別の文字が貼り付けられる。
    #[test]
    fn what_x_cuts_is_what_p_puts_back() {
        for (start, expect) in [
            ('V', vec!["two", "one", "three"]),
            // vi と同じく、`p` はカーソルの後ろに入れる。行に残った「e」の後ろに、切り取った「on」が入る。
            ('v', vec!["eon", "two", "three"]),
        ] {
            let (_d, mut app) = viewer_on("one\ntwo\nthree\n");
            app.handle_key(key(start)).unwrap();
            if start == 'v' {
                // `v` と `l` で「on」を選択する。`V` では行全体になる。
                app.handle_key(key('l')).unwrap();
            }
            app.handle_key(key('x')).unwrap();
            assert!(app.yank.is_some(), "the cut text is on the clipboard");
            app.handle_key(key('p')).unwrap();
            assert_eq!(viewer_lines(&app), expect, "started with {start}");
        }

        // 演算子でも同じく、`dd` の後の `p` が行を下に戻す。
        let (_d, mut app) = viewer_on("one\ntwo\n");
        app.handle_key(key('d')).unwrap();
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), vec!["two"]);
        app.handle_key(key('p')).unwrap();
        assert_eq!(viewer_lines(&app), vec!["two", "one"]);
    }

    /// 行の変換は、選択があれば選択した行に、無ければファイル全体に適用されることを確かめる。
    /// `:lf` と `:crlf` は、改行がファイル全体の性質のため、選択があっても全体を変える。
    #[test]
    fn the_transforms_follow_the_selection_and_the_endings_do_not() {
        // 3行のうち2行を選択して `:han` を走らせる。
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

        // 選択が無い場合は、ファイル全体が変わる。
        let (_d, mut app) = viewer_on("ＡＢＣ\nＤＥＦ\n");
        app.handle_key(key(':')).unwrap();
        for c in "han".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), vec!["ABC", "DEF"], "the whole file");

        // `:crlf` は、選択があってもファイル全体を変える。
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

    /// `viw` などが、対象の文字を選択することを確かめる。
    /// 失敗すると、`i` で入力が始まり、`w` の文字がファイルに入る。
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

        // 選択した範囲には、続けて演算子を使える。
        let (_d, mut app) = viewer_on("All done\n");
        press(&mut app, "viwd");
        assert_eq!(viewer_lines(&app)[0], " done");
    }

    /// OS のクリップボードに入らなかった場合も、`p` が直前のコピーを貼り付けることを確かめる。
    /// 失敗すると、クリップボードに残っていた前の文字が貼り付けられる。
    #[test]
    fn a_refused_clipboard_does_not_paste_something_older() {
        let (_d, mut app) = viewer_on("All done\n");
        // `viewer_on` は OS のクリップボードを使わないため、入らなかった場合と同じ状態になる。
        assert!(app.clipboard.is_none());
        for c in "viwy".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert_eq!(app.yank.as_deref(), Some("All"));
        assert!(!app.yank_on_clipboard, "the clipboard did not take it");
        // クリップボードが無い環境では cian の中のコピーを使うため、失敗とは表示しない。
        assert_eq!(app.message.as_deref(), Some("copied"));
        app.handle_key(key('$')).unwrap();
        app.handle_key(key('p')).unwrap();
        assert_eq!(viewer_lines(&app)[0], "All doneAll", "p pasted what was copied");
    }

    /// 演算子とテキストオブジェクトの組み合わせを、実際にキーを打ってすべて確かめる。
    /// 各行は、始めの内容・キー・終わりの内容・コピーした文字・入力中かどうかである。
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
        // （始めの内容, キー, 終わりの内容, コピーした文字, 入力中か）
        let cases: &[(&str, &str, &str, &str, bool)] = &[
            // 引用符と括弧の、内側と全体。
            ("say \"hi there\" now", "fhci\"", "say \"\" now", "hi there", true),
            ("say \"hi there\" now", "fhdi\"", "say \"\" now", "hi there", false),
            ("say \"hi there\" now", "fhyi\"", "say \"hi there\" now", "hi there", false),
            ("say \"hi there\" now", "fhda\"", "say  now", "\"hi there\"", false),
            ("x 'abc' y", "faci'", "x '' y", "abc", true),
            ("x 'abc' y", "fada'", "x  y", "'abc'", false),
            ("say `x` now", "fxci`", "say `` now", "x", true),
            ("call(one, two) end", "foci(", "call() end", "one, two", true),
            // 閉じ括弧で指定しても、同じ範囲になる。
            ("call(one, two) end", "fodi)", "call() end", "one, two", false),
            ("call(one, two) end", "foya(", "call(one, two) end", "(one, two)", false),
            ("arr[1] end", "f1di[", "arr[] end", "1", false),
            ("map{a: 1} end", "f1di{", "map{} end", "a: 1", false),
            ("map{a: 1} end", "f1ca{", "map end", "{a: 1}", true),
            ("tag<b> end", "fbdi<", "tag<> end", "b", false),
            // 語の、内側と後ろの空白まで。
            ("All done here", "ciw", " done here", "All", true),
            ("All done here", "diw", " done here", "All", false),
            ("All done here", "yiw", "All done here", "All", false),
            ("All done here", "caw", "done here", "All ", true),
            ("All done here", "daw", "done here", "All ", false),
            // 演算子と移動。回数がある場合と無い場合を試す。
            ("All done here", "cw", " done here", "All", true),
            ("All done here", "dw", "done here", "All ", false),
            ("All done here", "d2w", "here", "All done ", false),
            ("All done here", "2dw", "here", "All done ", false),
            ("All done here", "c2w", " here", "All done", true),
            ("All done here", "de", " done here", "All", false),
            ("All done here", "d$", "", "All done here", false),
            ("All done here", "dtd", "done here", "All ", false),
            // 行単位。
            ("one\ntwo\nthree", "dd", "two|three", "one\n", false),
            ("one\ntwo\nthree", "2dd", "three", "one\ntwo\n", false),
            ("one\ntwo\nthree", "dj", "three", "one\ntwo\n", false),
            ("one\ntwo\nthree", "cc", "|two|three", "one\n", true),
            ("one\ntwo\nthree", "yy", "one|two|three", "one\n", false),
            // 複数行にまたがる対象は行単位になり、括弧は元の行に残る。
            ("call(\n  one,\n)", "jdi(", "call(|)", "  one,\n", false),
            // 選択中は、対象の文字を選択する。入力を始めて `w` を書き込むことはない。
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

        // 演算子の後に別の演算子を打つと、vi と同じく取り消しになる。
        // 途中の状態が残ると、次のキーが前の演算子の続きとして読まれる。
        let (_d, mut app) = viewer_on("All done here\n");
        for c in "dc".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert!(matches!(app.popup, Popup::Viewer { pending: None, .. }), "nothing left armed");
        assert!(app.vim_obj.is_none() && app.vim_wait.is_none());
        app.handle_key(key('x')).unwrap();
        assert_eq!(viewer_lines(&app)[0], "ll done here", "and x is x again");
    }

    /// Ctrl が届かない端末でも、`:replace` で同じ置換の入力欄を開けることを確かめる。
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

    /// 保存・コピー・切り取り・貼り付け・取り消し・やり直し・すべて選択のキーを確かめる。
    /// 閲覧・選択・編集のどの状態でも同じ動作をし、状態を切り替えずに使える。
    #[test]
    fn the_editor_shortcuts_work_in_every_mode() {
        let ctrl = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let text = |app: &App| match &app.popup {
            Popup::Viewer { view, .. } => view.lines.join("\n"),
            other => panic!("expected the panel, got {other:?}"),
        };

        // 閲覧中に選択が無い場合、Ctrl+X はカーソルの行を切り取る。
        let (_d, mut app) = viewer_on("one\ntwo\nthree\n");
        app.handle_key(ctrl('x')).unwrap();
        assert_eq!(text(&app), "two\nthree", "Ctrl+X cut the cursor's line");
        assert_eq!(app.yank.as_deref(), Some("one\n"), "and it is on the clipboard");

        app.handle_key(ctrl('z')).unwrap();
        assert_eq!(text(&app), "one\ntwo\nthree", "Ctrl+Z put it back");
        app.handle_key(ctrl('y')).unwrap();
        assert_eq!(text(&app), "two\nthree", "Ctrl+Y took it away again");
        // vim のやり直しのキーも使える。
        app.handle_key(ctrl('z')).unwrap();
        app.handle_key(ctrl('r')).unwrap();
        assert_eq!(text(&app), "two\nthree", "Ctrl+R is redo too");

        app.handle_key(ctrl('v')).unwrap();
        assert_eq!(text(&app), "two\none\nthree", "Ctrl+V pasted it back");

        // 選択中の Ctrl+C は、選択した範囲だけをコピーする。
        app.handle_key(key('g')).unwrap();
        app.handle_key(key('g')).unwrap();
        app.handle_key(key('V')).unwrap();
        app.handle_key(key('j')).unwrap();
        app.handle_key(ctrl('c')).unwrap();
        assert_eq!(app.yank.as_deref(), Some("two\none\n"), "the selection, not the file");

        // Ctrl+A は、どの状態でもファイル全体を選択する。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.handle_key(ctrl('a')).unwrap();
        assert!(
            matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Line), .. }),
            "Ctrl+A selected the file",
        );
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // 編集中も、編集を終えずに同じキーを使える。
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

        // 取り消した後に新しく編集すると、vim と同じく、取り消した変更はやり直せなくなる。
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

    /// Ctrl+V は貼り付けのため、矩形の選択を別のキーで始められることを確かめる。
    /// vim の別名の Ctrl+Q と Alt+V、端末に取られることのない `:block` である。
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

    /// 検索の後の `:r` が、検索した文字を入れた置換の入力欄を開くことを確かめる。
    /// 利用者は置き換える文字だけを入力すればよい。
    #[test]
    fn r_replaces_what_the_search_just_found() {
        let (_d, mut app) = viewer_on("alpha bravo\nbravo charlie\n");
        let colon_r = |app: &mut App| {
            app.handle_key(key(':')).unwrap();
            app.handle_key(key('r')).unwrap();
            app.handle_key(code(KeyCode::Enter)).unwrap();
        };
        // 検索していない場合は、空の入力欄を開かずに理由を表示する。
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

        // 検索した文字に `/` がある場合は、別の区切りの文字を使う。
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

    /// タブ・矩形・行の選択が、行の範囲からはみ出さないことを確かめる。失敗すると、前の画面の文字が残る、
    /// 矩形の右端で全角の字が余分に消える、行の選択で `I` と `A` が動かない、のどれかが起きる。
    #[test]
    fn tabs_blocks_and_line_selections_all_stay_inside_their_lines() {
        // ビューアの外では、タブを空白に広げてから画面に出す。
        let out = crate::util::plain("a\tb");
        assert_eq!(out, "a   b", "expanded to the next stop");
        assert!(!crate::util::plain("x\u{7}y").contains('\u{7}'), "and no other control code");

        // 矩形の削除は、範囲に全体が入る字だけを消す。
        let (_d, mut app) = viewer_on("## 事前準備\n- ふたつめ\n");
        // 矩形の選択は Ctrl+Q で始める。Ctrl+V は貼り付けである。
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)).unwrap();
        if let Popup::Viewer { line, col, .. } = &mut app.popup {
            *line = 1;
            *col = 2; // 「ふ」の位置。桁 4 で終わる
        }
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), ["事前準備", "たつめ"], "`事` was only half inside");

        // 行の選択での `I` は各行の先頭に、`A` は各行の末尾に入れる。長さはそろえない。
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

    /// 矩形を選択し、`d` で切り取り、`I`・`A`・`c` で全行に同じ文字を入れられることを確かめる。
    #[test]
    fn block_selection_can_be_edited_not_just_copied() {
        // 打つキーの数に左右されないように、カーソルの位置を直接決める。
        let put = |app: &mut App, l: usize, c: usize| {
            if let Popup::Viewer { line, col, .. } = &mut app.popup {
                *line = l;
                *col = c;
            }
        };
        let block = |app: &mut App, from: (usize, usize), to: (usize, usize)| {
            put(app, from.0, from.1);
            // 矩形の選択は Ctrl+Q で始める。Ctrl+V は貼り付けである。
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)).unwrap();
            put(app, to.0, to.1);
        };

        // `d` は、範囲の全行から矩形を切り取る。
        let (_d, mut app) = viewer_on("abcdef\nabcdef\nabcdef\n");
        block(&mut app, (0, 2), (2, 3));
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), ["abef", "abef", "abef"]);
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app), ["abcdef", "abcdef", "abcdef"], "one undo step");

        // `I` は、1回の入力を矩形の左端の全行に入れる。
        let (_d2, mut app) = viewer_on("one\ntwo\nthree\n");
        block(&mut app, (0, 0), (2, 0));
        app.handle_key(KeyEvent::new(KeyCode::Char('I'), KeyModifiers::SHIFT)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { block_input: Some(_), .. }), "asks for the text");
        for c in "# ".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["# one", "# two", "# three"]);

        // `A` は矩形の右端に入れる。短い行は空白で補い、位置をそろえる。
        let (_d3, mut app) = viewer_on("ab\nabcd\n");
        block(&mut app, (0, 0), (1, 2));
        app.handle_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT)).unwrap();
        app.handle_key(key('|')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["ab |", "abc|d"], "padded to the column");

        // 全角と半角が混ざった行でも、画面の同じ桁を切り取る。
        let (_dw, mut app) = viewer_on("あいうえ\nabcdefgh\nあbcう\n");
        // 1行目の2文字目（桁 2〜3）から3行目の「う」（桁 4〜5）までを選ぶ。各行の桁 2〜5 が範囲になる。
        block(&mut app, (0, 1), (2, 3));
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), ["あえ", "abgh", "あ"]);

        // `c` は、矩形の範囲を入力した文字で置き換える。
        let (_d4, mut app) = viewer_on("id=001\nid=002\n");
        block(&mut app, (0, 3), (1, 5));
        app.handle_key(key('c')).unwrap();
        for c in "999".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["id=999", "id=999"]);

        // Esc は入力を中止し、内容を変えない。
        let (_d5, mut app) = viewer_on("keep\nkeep\n");
        block(&mut app, (0, 0), (1, 1));
        app.handle_key(key('c')).unwrap();
        app.handle_key(key('X')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(viewer_lines(&app), ["keep", "keep"], "Esc changes nothing");
    }

    /// バイナリの表示で `i` を押下すると、16進の数字でカーソルのバイトを上書きできることを確かめる。
    /// Ctrl+S は元の内容を `.bak` に残して保存し、`u` は編集の前に戻す。
    #[test]
    fn hex_edit_overwrites_a_byte_and_saves_with_backup() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("blob.bin");
        // NUL を含むため、バイナリと判定される。先頭のバイトは 0x41（'A'）である。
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

        // `i` で編集を始める。「ff」で、先頭のバイトを1桁ずつ上書きする。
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

        // `u` で元の内容に戻る。
        app.handle_key(key('u')).unwrap();
        match &app.popup {
            Popup::Viewer { view, dirty, .. } => {
                assert_eq!(view.raw_bytes()[0], 0x41, "undo restored the bytes");
                assert!(!dirty, "back to the original → clean");
            }
            _ => unreachable!(),
        }

        // もう一度編集して保存する。ファイルは変わり、`.bak` に元の内容が残る。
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

    /// エディタの中の `:` から、エディタのキー操作を切り替えられることを確かめる。
    /// 失敗すると、`:notepad` が置換の書式として読まれ、区切りの誤りが表示される。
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

        // 引数の無い `:editstyle` は、ファイルのペインと同じく、もう片方に切り替える。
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
        // .md のファイルは、整形したプレビューで開く。
        assert!(matches!(&app.popup, Popup::Viewer { markdown: true, preview: true, .. }), "opened in preview");
        // 描画のときに `view.lines` を整形した文書に置き換え、字ごとの色も作る。
        // 検索や選択をプレビューでも使うためである。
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

        // プレビューでも検索できる。`/` の後に入力した文字の位置へ、カーソルが移る。
        app.handle_key(key('/')).unwrap();
        for c in "mermaid".chars() { app.handle_key(key(c)).unwrap(); }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        if let Popup::Viewer { view, line, find_query, .. } = &app.popup {
            assert_eq!(find_query.as_deref(), Some("mermaid"), "search is confirmed");
            assert!(view.lines[*line].contains("mermaid"), "cursor landed on a match");
        } else {
            panic!("not a viewer");
        }

        // Ctrl+E で原文に切り替わり、`view.lines` がファイルの文字に戻る。
        // Ctrl が届かない端末では、`:preview` を使う。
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
        // Esc は状態を1つずつ戻す。検索中の Esc は検索を消し、ビューアは開いたままになる。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        match &app.popup {
            Popup::Viewer { find_query, .. } => assert!(find_query.is_none(), "search cleared, not closed"),
            _ => panic!("first Esc should have kept the viewer open"),
        }
        quit_viewer(&mut app);
        assert!(matches!(app.popup, Popup::None), ":q closes it");
    }

    /// `:%!cmd` のフィルタが、全体・カーソルの行・選択のうち、指定した範囲だけを置き換えることを確かめる。
    /// コマンドが失敗した場合はファイルを変えない。失敗時の空の出力で置き換えると、内容が消えるためである。
    #[test]
    fn a_filter_replaces_what_it_was_pointed_at_and_a_failure_replaces_nothing() {
        // 書式の読み取りを先に確かめる。3つの範囲を区別する処理である。
        use crate::viewer::{split_filter, FilterScope};
        assert_eq!(split_filter("%!sort"), Some((FilterScope::All, "sort")));
        assert_eq!(split_filter(".!date"), Some((FilterScope::Line, "date")));
        assert_eq!(split_filter("'<,'>!tr a-z A-Z"), Some((FilterScope::Selection, "tr a-z A-Z")));
        assert_eq!(split_filter("s/a/b/"), None, "a substitute is not a filter");
        assert_eq!(split_filter("%!"), None, "a range with no command is not one either");

        if cfg!(windows) {
            return; // Windows の `sort` と `tr` は別の動作をするため、試験をしない。
        }

        // ファイル全体。
        let (_d, mut app) = viewer_on("c\nb\na\n");
        app.run_substitute("%!sort");
        assert_eq!(viewer_lines(&app), vec!["a", "b", "c"], "sorted in place");

        // フィルタは1回の編集のため、1回の `u` で元に戻る。
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app), vec!["c", "b", "a"], "one undo, whole filter");

        // コマンドが失敗した場合は、内容を変えず、理由を表示する。
        app.run_substitute("%!echo nope >&2; exit 3");
        assert_eq!(viewer_lines(&app), vec!["c", "b", "a"], "untouched");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("nope"), "the command's own words: {said:?}");

        // カーソルのある1行。
        let (_d, mut app) = viewer_on("one\ntwo\nthree\n");
        app.handle_key(key('j')).unwrap();
        app.run_substitute(".!tr a-z A-Z");
        assert_eq!(viewer_lines(&app), vec!["one", "TWO", "three"], "only the cursor's line");

        // 選択した範囲。元より少ない行を返すフィルタを使う。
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

        // 編集を始め、先頭の行の頭に文字を入れる。
        app.handle_key(key('i')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "editing started");
        for c in "AB".chars() {
            app.handle_key(key(c)).unwrap();
        }
        // Enter で行が分かれる。
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "buffer is dirty");

        // Ctrl+S でファイルに書き込む。
        app.handle_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { dirty: false, .. }), "saved → clean");
        let on_disk = std::fs::read_to_string(&file).unwrap();
        assert_eq!(on_disk, "AB\nhello\nworld\n", "edit persisted: {on_disk:?}");

        // Esc で編集を終え、`:q!` で閉じる。保存していない編集は無い。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: false, .. }));
        quit_viewer_discarding(&mut app);
        assert!(matches!(app.popup, Popup::None));
    }

    /// 閲覧中の変更の演算子（`dd`・`x`・`gJ`・`o`）が動き、`u` で1つずつ戻ることを確かめる。
    /// 始めの内容まで戻ると、未保存の印が消える。
    #[test]
    fn viewer_normal_mode_operators_edit_and_undo() {
        let (_d, mut app) = viewer_on("alpha\nbravo\ncharlie\n");

        // `dd` は、カーソルの行を消す。
        app.handle_key(key('d')).unwrap();
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), ["bravo", "charlie"], "dd removed line 0");

        // `x` は、カーソルの字を消す。
        app.handle_key(key('x')).unwrap();
        assert_eq!(viewer_lines(&app)[0], "ravo", "x ate the b");

        // `gJ` は、次の行をつなげる。`J` は下のシェルへ移るキーで、空白を挟んでつなぐのは `:combine` である。
        app.handle_key(key('g')).unwrap();
        app.handle_key(key('J')).unwrap();
        assert_eq!(viewer_lines(&app), ["ravocharlie"], "gJ joined");

        // `o` は下に行を開いて入力を始め、打った字が新しい行に入る。
        app.handle_key(key('o')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "o → insert mode");
        app.handle_key(key('z')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(viewer_lines(&app), ["ravocharlie", "z"]);

        // `u` を4回打つ。変更ごとに1回で戻り、`o` で入力した分もまとめて1回である。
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

        // さらに `u` を打つと、画面を送らずに、戻るものが無いと表示する。
        app.handle_key(key('u')).unwrap();
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains("oldest") || msg.contains("戻れません"), "says so: {msg}");
    }

    /// `c` の削除と続く入力が、vim と同じく1回の `u` で戻ることを確かめる。
    /// 2回分の変更を重ねてから戻し、1回で戻り過ぎないことも確かめる。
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
        assert_eq!(viewer_lines(&app), ["X Y"], "2つの変更が入っている");

        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app), ["X bb"], "u 1回で2つ目の変更だけが戻る");
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app), ["aa bb"], "u 2回で元の内容に戻る");
    }

    /// 複数行の `ci{` が、括弧を元の行に残し、間の1行に入力することを確かめる（vim 9.1 と同じ動作）。
    /// `di{` は、間の行を消して括弧だけを残す。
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

    /// `V` と `d` が選択した行を、`v` と `d` が行の中の範囲を消すことを確かめる。
    #[test]
    fn viewer_visual_delete() {
        let (_d, mut app) = viewer_on("one\ntwo\nthree\nfour\n");
        // `V`・`j`・`d` で、先頭の2行を消す。
        app.handle_key(key('V')).unwrap();
        app.handle_key(key('j')).unwrap();
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), ["three", "four"]);

        // 「three」で `v`・`l`・`l`・`d` を打ち、先頭の3字を消す。残りは「ee」である。
        app.handle_key(key('v')).unwrap();
        app.handle_key(key('l')).unwrap();
        app.handle_key(key('l')).unwrap();
        app.handle_key(key('d')).unwrap();
        assert_eq!(viewer_lines(&app), ["ee", "four"]);

        // `u` を2回打つと、すべて元に戻る。
        app.handle_key(key('u')).unwrap();
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app), ["one", "two", "three", "four"]);
    }

    /// テキストの演算子が使えない16進の表示で、Ctrl+D が画面を送ることを確かめる。
    #[test]
    fn viewer_d_and_u_still_scroll_where_not_editable() {
        let d = tempfile::tempdir().unwrap();
        // NUL を含むファイルは、バイナリとして16進の表示で開く。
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
        // `d` は vi の演算子のため、画面を送るキーは Ctrl+D である。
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
        app.handle_key(key('z')).unwrap(); // 未保存の編集を作る
        app.handle_key(code(KeyCode::Esc)).unwrap(); // 編集を終える
        // `:q` は、保存していない編集があると閉じない。
        quit_viewer(&mut app);
        assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "still open, warned");
        // `:q!` は、編集を破棄して閉じる。
        quit_viewer_discarding(&mut app);
        assert!(matches!(app.popup, Popup::None), ":q! discards and closes");
    }

    #[test]
    fn the_viewer_line_visual_selects_and_copies_a_range() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "one\ntwo\nthree\nfour\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.clipboard = None; // OS のクリップボードを使わず、cian の中のコピーを確かめる。
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30); // カーソルの移動に使う `viewer_rect` の大きさを決める

        // 2行目（two）へ移り、行の選択を始め、3行目（three）まで伸ばす。
        app.handle_key(key('j')).unwrap();
        app.handle_key(key('V')).unwrap();
        app.handle_key(key('j')).unwrap();
        assert!(
            matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Line), .. }),
            "line-visual is active"
        );
        app.handle_key(key('y')).unwrap();
        assert_eq!(app.message.as_deref(), Some("copied"));
        assert_eq!(app.yank.as_deref(), Some("two\nthree\n"), "the two selected lines");
        // コピーすると選択は終わり、ビューアは開いたままになる。
        assert!(matches!(app.popup, Popup::Viewer { visual: None, .. }));
    }

    #[test]
    fn the_viewer_shift_arrow_selects_characters() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "hello world\nsecond\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.clipboard = None; // OS のクリップボードを使わず、cian の中のコピーを確かめる。
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);

        // Shift+→ を3回押下する。先頭の字から文字の選択が始まり、カーソルに合わせて伸びる。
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
        // `y` は選択をコピーして、選択を終える。
        app.handle_key(key('y')).unwrap();
        assert_eq!(app.message.as_deref(), Some("copied"));
        assert_eq!(app.yank.as_deref(), Some("hell"), "up to and including the cursor");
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

        // Alt+↓ と Alt+→ で、カーソルから矩形を選択する。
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
        app.handle_key(code(KeyCode::Esc)).unwrap(); // 選択を外す

        // Alt を押しながらドラッグしても、矩形の選択になる。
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
        // 先頭の行の桁 2 で押下し、桁 8 までドラッグすると、文字の選択になる。
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), x0 + 2, body.y));
        app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), x0 + 8, body.y));
        match &app.popup {
            Popup::Viewer { visual: Some(ViewVisual::Char), anchor, line, col, .. } => {
                assert_eq!(*anchor, (0, 2), "anchored at the press char");
                assert_eq!((*line, *col), (0, 8), "cursor at the drag char");
            }
            other => panic!("expected a char selection, got {:?}", other),
        }
        // 右クリックはメニューを開く。ビューアは閉じずに控えるため、選択も残る。
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Right), x0 + 8, body.y));
        assert!(matches!(app.popup, Popup::ContextMenu { .. }), "the menu opened");
        assert!(app.viewer_return.is_some(), "the file is waiting behind it");

        // メニューの「コピー」は、選択した範囲をコピーする。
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

        // メニューを Esc で閉じると、ファイルが元のまま戻る。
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
        app.clipboard = None; // OS のクリップボードを使わず、cian の中のコピーを確かめる。
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let _ = render(&mut app, 100, 30);
        // 1行目の「b」から2行目の「f」までを選択すると、「bcd\nef」になる。
        app.handle_key(key('l')).unwrap();
        app.handle_key(key('v')).unwrap();
        app.handle_key(key('j')).unwrap();
        // カーソルの桁は、行を移っても元の桁（1）を保つ。
        assert!(matches!(app.popup, Popup::Viewer { line: 1, col: 1, visual: Some(_), .. }));
        app.handle_key(key('y')).unwrap();
        assert_eq!(app.yank.as_deref(), Some("bcd\nef"));
    }
