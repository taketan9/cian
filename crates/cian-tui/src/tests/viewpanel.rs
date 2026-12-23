//! ビューアのパネル（ドッキング・分割・タブ・フォーカス・マウス）の試験。

use super::*;

    /// どのポップアップも、開いているビューアを待避させてから開くことを確かめる。一覧から開ける5つを試す。
    /// 待避しないと、一覧の隣で開いているファイルが、保存していない編集ごと失われる。
    #[test]
    fn a_popup_never_writes_over_an_open_panel() {
        type Case = (&'static str, fn(&mut App), fn(&Popup) -> bool);
        // `:sort` はビューアの行を並べ替えるため、並べ替えの一覧は `,` のキーで開く。
        let cases: [Case; 5] = [
            ("the manual", |a| run_cmd(a, "man"), |p| matches!(p, Popup::Manual { .. })),
            ("the switches", |a| run_cmd(a, "toggle"), |p| matches!(p, Popup::Toggles { .. })),
            ("the queue", |a| run_cmd(a, "queue"), |p| matches!(p, Popup::OpQueue { .. })),
            ("the sort picker", |a| a.handle_key(key(',')).unwrap(), |p| {
                matches!(p, Popup::SortPicker { .. })
            }),
            ("bookmarks", |a| run_cmd(a, "bookmark"), |p| matches!(p, Popup::Shortcuts { .. })),
        ];
        for (label, open, opened) in cases {
            let (_d, mut app) = viewer_on("alpha\nbravo\n");
            // 待っている操作を1つ入れる。操作が無いと、`:queue` は一覧を開かない。
            app.op_queue.push_back(crate::QueuedOp {
                label: "waiting",
                work: Box::new(|_| Default::default()),
                retries: 0,
            });
            app.handle_key(code(KeyCode::F(12))).unwrap();
            app.handle_key(key('x')).unwrap();
            assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "{label}: edited");
            let dock = app.viewer_dock.expect("docked");
            app.focus(match dock {
                FocusedPane::Left => FocusedPane::Right,
                _ => FocusedPane::Left,
            });
            let _ = render(&mut app, 160, 30);

            open(&mut app);
            assert!(opened(&app.popup), "{label} did not open: {:?}", app.popup);
            assert!(
                matches!(app.viewer_return.as_deref(), Some(Popup::Viewer { dirty: true, .. })),
                "{label} wrote over the panel instead of standing it aside",
            );
        }
    }

    /// 一覧で `T` を押して切り替えの一覧を開いても、開いているビューアが失われないことを確かめる。
    /// ビューアも `self.popup` にあるため、待避しないと、保存していない編集ごと上書きされる。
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

    /// 一覧で `?` と `M` を押しても、隣で開いているファイルが失われず、閉じるとビューアに戻ることを確かめる。
    /// 待避しないと、`self.popup` にあるビューアが、保存していない編集ごと上書きされる。
    #[test]
    fn the_manual_and_the_menu_step_aside_rather_than_over_the_panel() {
        for (what, open) in [
            ("the manual", (|a: &mut App| a.handle_key(key('?')).unwrap()) as fn(&mut App)),
            ("the menu", |a: &mut App| a.handle_key(key('M')).unwrap()),
        ] {
            let (_d, mut app) = viewer_on("alpha\nbravo\n");
            // 一覧の隣にビューアを置き、✕ と `:q` が閉じるのを断る、保存していない編集のある状態にする。
            app.handle_key(code(KeyCode::F(12))).unwrap();
            app.handle_key(key('x')).unwrap();
            assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }), "edited: {what}");
            let dock = app.viewer_dock.expect("docked");
            let edited = viewer_lines(&app);
            // 隣の一覧にフォーカスを移す。ビューアが `self.popup` に残ったまま、一覧のキーが動作する状態である。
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

            // 閉じると、編集を含めてファイルの表示に戻る。
            app.handle_key(code(KeyCode::Esc)).unwrap();
            match &app.popup {
                Popup::Viewer { dirty, .. } => assert!(*dirty, "{what}: the edits survived"),
                other => panic!("{what}: the panel should be back, got {other:?}"),
            }
            assert_eq!(viewer_lines(&app), edited, "{what}: and it is the same buffer");
        }
    }

    /// ビューアの中の右クリックで、ペインのメニューではなくビューアのメニューが開くことを確かめる。
    /// ポインタの位置を見ずにペインの側で処理すると、開いているファイルがメニューに上書きされる。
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
        // ビューアを待避させて開くのは、ペインではなくビューアのメニューである。
        assert!(
            app.viewer_return.is_some(),
            "it was the panel's own menu — the file is still there behind it",
        );
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "and Esc goes back to the file");
    }

    /// 検索の入力中に Tab を押しても、フォーカスが移らないことを確かめる。
    /// 入力欄はビューアのあるペインにだけ描くため、フォーカスが移ると、入力の途中の語が画面から消える。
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

    /// タブの並びに開いているファイルの名前が全部出て、名前と矢印をクリックできることを確かめる。
    /// ビューアから開いたメニューが、ファイルの表示を残したまま重なって出ることも確かめる。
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

        // 3つ目のタブの名前をクリックする。
        let (rect, _) = app.viewer_tab_rects[2];
        click(&mut app, rect.x + 1, rect.y);
        assert_eq!(shown(&app), "gamma.txt", "clicked straight to the third");

        // 決まった桁にある矢印をクリックすると、1つずつ移る。
        let f = app.viewer_frame;
        click(&mut app, f.x + 2, f.y);
        assert_eq!(shown(&app), "beta.txt", "◂ went back one");
        click(&mut app, f.x + 4, f.y);
        assert_eq!(shown(&app), "gamma.txt", "▸ went forward one");

        // ビューアから開いたメニューの後ろに、ファイルの表示が残る。
        let _ = render(&mut app, 160, 30);
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        let screen = render(&mut app, 160, 30).join("\n");
        assert!(screen.contains("gamma.txt"), "the file is still there:\n{screen}");
        assert!(
            screen.contains("Theme") || screen.contains("テーマ"),
            "with the menu over it:\n{screen}",
        );
    }

    /// 分割した両側と、タブの矢印をクリックできることを確かめる。
    /// 位置をウィンドウ全体で計算すると、ビューアが半分の幅のときに、別の場所のクリックとして扱われる。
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
        // 印を付けたファイルをまとめて開き、F12 でビューアをウィンドウ全体に広げる。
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

        // 矢印で、開いているファイルを順に移る。
        let _ = render(&mut app, 160, 30);
        let f = app.viewer_frame;
        click(&mut app, f.x + 2, f.y);
        assert_eq!(shown(&app), "CCC", "◂ wrapped back to the last");
        click(&mut app, f.x + 4, f.y);
        assert_eq!(shown(&app), "AAA", "▸ came round again");

        // 分割し、フォーカスの無い側をクリックする。
        app.handle_key(KeyEvent::new(KeyCode::F(8), KeyModifiers::SHIFT)).unwrap();
        let _ = render(&mut app, 160, 30);
        let theirs = app.viewer_half_rects[1];
        assert!(theirs.width > 0, "the other half was measured");
        // 左の端から離れた位置をクリックする。左の端は分割の境目で、クリックすると幅の変更になる。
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

    /// 分割の表示中に開いたメニューとダイアログが、画面に描かれることを確かめる。
    /// 描かれないと、見えない終了の確認が Enter を受け取り、cian が終了する。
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

        // Shift+Enter で開いたメニューが、画面に出る。
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert!(matches!(app.popup, Popup::ContextMenu { .. }), "the menu opened");
        let screen = render(&mut app, 160, 30).join("\n");
        assert!(
            screen.contains("Theme") || screen.contains("テーマ"),
            "the menu is actually on screen:\n{screen}",
        );
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "and the file came back");

        // 全部のファイルを閉じると分割も終わり、次に開くダイアログが画面に出る。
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

    /// 分割した状態の `:q` が、入力した側のファイルだけを閉じることを確かめる。
    /// 両方を閉じると、並べて読んでいるもう片方のファイルまで画面から消える。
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

        // フォーカスのある側で `:q` を実行すると、反対側のファイルが残る。
        for k in [':', 'q'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(app.viewer_split.is_none(), "the split is over");
        assert_eq!(shown(&app), "BBB", "the other half is what's left");

        // 残りのファイルで `:q` を実行すると、ビューアが閉じる。
        for k in [':', 'q'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::None), "the last file closes the viewer");
    }

    /// `*` はカーソルの語の検索、`~` は大文字と小文字の切り替え、`>>` は1段の字下げを行うことを確かめる。
    /// `zz` は、カーソルの行を変えずに、画面の中央に表示する。
    #[test]
    fn star_tilde_shift_and_zz() {
        let (_d, mut app) = viewer_on("alpha beta\ngamma\nbeta again\n");
        app.handle_key(key('w')).unwrap(); // 「beta」に移る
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

    /// `Enter` で、一覧のあったペインにビューアが開くことを確かめる。
    /// F12 でウィンドウ全体に広がり、`:q` で閉じると一覧に戻る。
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

        // ウィンドウ全体ではなくペインの中に描かれ、反対側のペインにはファイルの一覧が残る。
        let rows = render(&mut app, 120, 30);
        let screen = rows.join("\n");
        assert!(screen.contains("line 1"), "the file is in the pane:\n{screen}");
        assert!(screen.contains("a.txt"), "and the other pane still lists files");
        assert!(app.viewer_frame.width < 70, "it takes the pane's width: {:?}", app.viewer_frame);

        // ペインの中のビューアでも、vi 式の移動が動作する。
        for k in ['1', '0', '0', 'G'] {
            app.handle_key(key(k)).unwrap();
        }
        match &app.popup {
            Popup::Viewer { line, .. } => assert_eq!(*line, 99, "100G in a docked file"),
            other => panic!("expected the viewer, got {other:?}"),
        }

        // キーの案内は画面の下の案内の行に、モードとカーソルの位置は状態行に出る。
        let rows = render(&mut app, 120, 30);
        let bottom = rows[rows.len().saturating_sub(2)].clone();
        let status = rows[rows.len() - 1].clone();
        assert!(
            bottom.contains("search") || bottom.contains("検索"),
            "the file's hints are on the bottom bar: {bottom:?}",
        );
        assert!(status.contains("READ"), "the mode is on the status bar: {status:?}");
        assert!(status.contains("100:1"), "…and where the cursor is: {status:?}");
        // モードは、ビューアの枠には出ない。
        let framed = rows.iter().take(rows.len() - 3).any(|r| r.contains("READ"));
        assert!(!framed, "the frame gave the badge up:\n{rows:#?}");

        // `:` の入力欄は cian の入力の行に出て、ウィンドウの幅を使える。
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

        // Tab で隣の一覧に移っても、ファイルは開いたままである。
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

        // F12 で、ビューアのあるペインを広げる。
        // ペインの表示のまま広げるため、ビューアの状態は変わらず、もう一度押すと元の幅に戻る。
        app.handle_key(code(KeyCode::F(12))).unwrap();
        assert!(app.zoomed, "the pane zoomed");
        assert_eq!(app.viewer_dock, Some(FocusedPane::Left), "still the same docked panel");
        let full = render(&mut app, 120, 30);
        assert!(full.iter().any(|r| r.contains("line 100")), "still the same place in it");
        assert!(app.viewer_frame.width > 100, "and it has the window now");
        app.handle_key(code(KeyCode::F(12))).unwrap();
        assert!(!app.zoomed, "and back to the pane");

        // `:q` で閉じると、一覧に戻る。
        for k in [':', 'q'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::None));
        let back = render(&mut app, 120, 30);
        assert!(back.iter().any(|r| r.contains("b.log")), "the listing is there");
    }

    /// ビューアを開いたまま、隣の一覧のクリックと Shift+H・Shift+L・Shift+J でフォーカスを移せることを確かめる。
    /// `F3` は、反対側のペインにファイルを開く。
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

        // 隣の一覧をクリックすると、フォーカスが移る。
        let r = app.layout_rects.right;
        app.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: r.x + 3,
            row: r.y + 3,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.focused, FocusedPane::Right, "the click moved the focus");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the file is still open");

        // Shift+H でビューアに戻り、Shift+J でシェルに移る。
        app.handle_key(KeyEvent::new(KeyCode::Char('H'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(app.focused, FocusedPane::Left);
        app.handle_key(KeyEvent::new(KeyCode::Char('J'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(app.focused, FocusedPane::Shell, "Shift+J while reading");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // 編集中は、Shift を押した文字も本文に入力される。
        app.focus(FocusedPane::Left);
        app.handle_key(key('i')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(app.focused, FocusedPane::Left, "the editor kept the key");
        assert!(viewer_lines(&app)[0].contains('L'), "…and typed it: {:?}", viewer_lines(&app));
        app.handle_key(code(KeyCode::Esc)).unwrap();
        quit_viewer_discarding(&mut app);

        // `F3` で、カーソルのファイルを反対側のペインに開く。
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

    /// ビューアのあるペインに `F3` で別のファイルを開くと、タブが増えることを確かめる。
    /// 置き換えると、先に開いていたファイルが閉じてしまう。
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

        // Shift+F2 で、先に開いたファイルのタブに戻る。
        app.handle_key(KeyEvent::new(KeyCode::F(2), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(viewer_lines(&app), ["AAA"], "the tab strip has both");
    }

    /// ビューアを開いたままでも、ペインの境目をマウスと Ctrl+Shift+矢印で動かせることを確かめる。
    /// ビューアが操作を受け取ると、ファイルを閉じるまで幅を変えられない。
    #[test]
    fn the_panes_still_resize_while_the_panel_is_open() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let _ = render(&mut app, 120, 30);
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the panel is open");
        let before = app.layout_rects.left.width;

        // Ctrl+Shift+← で、左のペインが狭くなる。
        app.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::CONTROL | KeyModifiers::SHIFT))
            .unwrap();
        let _ = render(&mut app, 120, 30);
        assert!(app.layout_rects.left.width < before, "the keyboard resized it");

        // 左右のペインの境目をつかんでドラッグする。境目は縦に長い範囲で、シェルの上の横長の境目とは形で見分ける。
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

    /// 全角の字がある行で、クリックした字にカーソルが移ることを確かめる。
    /// 全角の字を1桁と数えると、前にある全角の字の数だけ左へずれ、ドラッグで別の範囲が選ばれる。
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

        // 桁0と1は「あ」、桁2と3は「い」、桁8と9は「お」である。
        for (cell, want) in [(0u16, 0usize), (1, 0), (2, 1), (3, 1), (8, 4), (9, 4)] {
            click(&mut app, cell, MouseEventKind::Down(MouseButton::Left));
            assert_eq!(at(&app), want, "cell {cell} is character {want}");
        }

        // 「あ」から「う」までドラッグすると、3文字が選ばれる。
        click(&mut app, 0, MouseEventKind::Down(MouseButton::Left));
        click(&mut app, 5, MouseEventKind::Drag(MouseButton::Left));
        match &app.popup {
            Popup::Viewer { anchor, line, col, visual: Some(ViewVisual::Char), .. } => {
                assert_eq!((*anchor, (*line, *col)), ((0, 0), (0, 2)), "あ through う");
            }
            other => panic!("expected a character selection, got {other:?}"),
        }
    }

    /// ホイールが、フォーカスのある側ではなくポインタの下のペインを動かすことを確かめる。
    /// ビューアが全部を受け取ると、隣の一覧の上でホイールを回したときに、ファイルの側が動いてしまう。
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

    /// Markdown のプレビューの字と背景の差が、代表の12の配色で読める大きさになることを、描画の結果で確かめる。
    /// 日本語の段落・見出しの罫線・文中のコード・箇条書き・引用を含む文書を使う。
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
            // 色の表が、全部の文字の分だけあることを確かめる。足りない文字は色の指定なしで描かれ、背景と見分けられなくなる。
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
            // 下限は 3.0 ではなく 4.0 とする。3:1 の本文は、差があっても読みにくいためである。
            assert!(worst >= 4.0, "{name}: {at} is {worst:.2}:1");
        }
        set_theme(ResolvedTheme::DARK);
    }

    /// ホイールが表示を上下と左右に動かし、カーソルは画面の外に出る場合だけ一緒に動くことを確かめる。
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

        // 下へ動かしてから、上へ戻す。
        wheel(&mut app, MouseEventKind::ScrollDown);
        assert_eq!(at(&app).0, 3, "the view moved, three lines");
        assert!(at(&app).2 >= 3, "and the cursor came along rather than scrolling away");
        wheel(&mut app, MouseEventKind::ScrollUp);
        assert_eq!(at(&app).0, 0);

        // 左右のホイールを送る端末では、横にも動く。
        wheel(&mut app, MouseEventKind::ScrollRight);
        assert_eq!(at(&app).1, 3, "three columns right");
        wheel(&mut app, MouseEventKind::ScrollLeft);
        assert_eq!(at(&app).1, 0);

        // カーソルが画面の中にある間は、ホイールで動かない。動くと、次に入力する文字の位置が変わってしまう。
        let before = at(&app).2;
        wheel(&mut app, MouseEventKind::ScrollDown);
        wheel(&mut app, MouseEventKind::ScrollUp);
        assert_eq!(at(&app).2, before, "the cursor stayed put");

        // クリックした行には、カーソルが移る。
        app.handle_mouse(crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: app.viewer_rect.x + app.viewer_gutter + 2,
            row: app.viewer_rect.y + 1,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(at(&app).2, at(&app).0 + 1, "the row that was clicked");
    }

    /// 画面に入りきらない場合だけ、ビューアの枠にスクロールバーが出ることを確かめる。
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

        // 短く幅の狭いファイルでは、スクロールバーは出ない。
        let (_d, mut app) = viewer_on("one\ntwo\n");
        let (right, bottom) = bars(&mut app);
        assert!(!right.contains('┃'), "no vertical bar: {right:?}");
        assert!(!bottom.contains('━'), "no horizontal bar: {bottom:?}");

        // ビューアより長いファイルでは、右の枠に縦のスクロールバーが出る。
        let (_d, mut app) = viewer_on(&"line\n".repeat(200));
        let (right, _) = bars(&mut app);
        assert!(right.contains('┃'), "a vertical bar: {right:?}");

        // ビューアより幅の広いファイルでは、下の枠に横のスクロールバーが出る。
        let long: String = (0..40).map(|i| format!("word{i:02} ")).collect();
        let (_d, mut app) = viewer_on(&format!("{long}\n"));
        let (_, bottom) = bars(&mut app);
        assert!(bottom.contains('━'), "a horizontal bar: {bottom:?}");
    }

    /// Tab が反対側のペインへ、Shift+Tab が次のタブへ移ることを確かめる。
    /// どちらの側が一覧でもビューアでも、Tab の動きは同じである。
    #[test]
    fn tab_crosses_the_window_and_shift_tab_walks_the_tabs() {
        let (_l, _r, mut app) = app_two_dirs(&["a.txt", "b.txt"], &["c.txt"]);
        let _ = render(&mut app, 120, 30);

        // 一覧から一覧へ移る。
        assert_eq!(app.focused, FocusedPane::Left);
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Right);
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Left);

        // Shift+Tab は、反対側のペインではなく、フォーカスのあるペインのタブを移る。
        app.handle_key(key('t')).unwrap(); // 2つ目のタブを作る前に確認が出る
        app.handle_key(code(KeyCode::Enter)).unwrap(); // 確認に「はい」と答える
        assert_eq!(app.left.tabs.len(), 2, "two tabs open");
        let before = app.left.active;
        app.handle_key(code(KeyCode::BackTab)).unwrap();
        assert_ne!(app.left.active, before, "Shift+Tab stepped the tab strip");
        assert_eq!(app.focused, FocusedPane::Left, "and left the focus where it was");

        // 一覧とビューアの間を移る。
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.viewer_dock, Some(FocusedPane::Left), "a file open on the left");
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Right, "crossed to the listing");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the file stayed open");
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Left, "and back into the panel");

        // 反対側にもファイルを開き、ビューアからビューアへ移る。
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Right);
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.viewer_dock, Some(FocusedPane::Right), "and one open here");
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.focused, FocusedPane::Left, "Tab crosses between two panels too");

        // Tab ではシェルに移らない。シェルに移るキーは Shift+J である。
        app.handle_key(code(KeyCode::Tab)).unwrap();
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_ne!(app.focused, FocusedPane::Shell, "Tab never lands on the shell");
    }

    /// 別のペインからビューアをクリックすると、フォーカスがビューアに移ることを確かめる。
    /// ビューアのマウスの処理はフォーカスのある間だけ動くため、手前で受け取らないとクリックが無視される。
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

        // 隣の一覧をクリックすると、フォーカスが一覧に移る。
        let (right, shell) = (app.layout_rects.right, app.layout_rects.shell);
        click(&mut app, right.x + 4, right.y + 3);
        assert_eq!(app.focused, FocusedPane::Right, "the listing took it");

        // ビューアをクリックすると、フォーカスがビューアに戻る。
        click(&mut app, frame.x + 4, frame.y + 3);
        assert_eq!(app.focused, FocusedPane::Left, "the panel took it back");

        // シェルからも、クリックで戻る。
        click(&mut app, shell.x + 4, shell.y + 1);
        assert_eq!(app.focused, FocusedPane::Shell);
        click(&mut app, frame.x + 4, frame.y + 3);
        assert_eq!(app.focused, FocusedPane::Left, "and back from the shell");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the file is still open");
    }

    /// ビューアからメニューを開いても、ビューアの位置と大きさが変わらないことを確かめる。
    /// 待避したビューアをウィンドウ全体に描くと、メニューを開いただけでビューアが広がったように見える。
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

        // ビューアの位置は変わらず、反対側のペインにはファイルの一覧が残る。
        let rows = render(&mut app, 120, 30);
        let screen = rows.join("\n");
        assert!(screen.contains("b.log"), "the file is still shown:\n{screen}");
        assert!(screen.contains("Name"), "the other pane's listing is intact:\n{screen}");
        assert!(screen.contains("a.txt"), "with its files on it:\n{screen}");

        // Esc でメニューだけが閉じる。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "the file is back");
        let _ = render(&mut app, 120, 30);
        assert_eq!(app.viewer_frame, docked_frame, "in the same place it was");
    }

    /// `/` の入力欄が、`:` と同じくキーの案内の上の行に出ることを確かめる。
    /// 本文は1行分狭くなり、入力欄に隠れる行は無い。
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
        // 入力欄の行が増えても、ファイルの最後の行は隠れない。
        assert!(before.iter().any(|r| r.contains("gamma")));
        assert!(rows.iter().any(|r| r.contains("gamma")), "the text kept its lines");
    }

    /// 文字の入力欄を開いても、開いているビューアが失われないことを確かめる。
    /// 入力欄を直接 `self.popup` に入れると、ビューアが保存していない編集ごと上書きされる。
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

        // 入力欄の例として、改名の入力欄を開く。
        app.start_rename();
        assert!(matches!(app.popup, Popup::TextInput { .. }), "the prompt opened");
        assert!(app.viewer_return.is_some(), "and the file went aside, not away");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        match &app.popup {
            Popup::Viewer { dirty, .. } => assert!(*dirty, "the unsaved edit came back"),
            other => panic!("the file did not come back: {:?}", other),
        }
    }

    /// ビューアの `:` の語（`:sort` など）を、一覧の `:` からも実行できることを確かめる。
    /// ウィンドウ版は `:` の入力欄が1つで、一覧からも打てる。端末版でも同じ名前を同じ場所で打てるようにする。
    #[test]
    fn the_listing_colon_reaches_the_viewers_verbs_too() {
        // ビューアが処理しない語が表にあると、受け付けたのに何も起きない。表の語を1つずつ実行して確かめる。
        for verb in crate::viewer::VIEWER_VERBS.iter().flat_map(|group| group.iter()) {
            let (_d, mut app) = viewer_on("c\nb\na\n");
            run_cmd(&mut app, verb);
            let said = app.message.clone().unwrap_or_default();
            assert!(
                !said.contains("no such command") && !said.contains("unknown command"),
                "VIEWER_VERBS の :{verb} を、ビューアが処理していない: {said:?}",
            );
        }

        let (_d, mut app) = viewer_on("c\nb\na\n");
        // ビューアを開いたまま、一覧の `:` から `:sort` を実行する。
        app.set_command_line("sort");
        app.mode = Mode::Command;
        app.run_command();
        assert_eq!(viewer_lines(&app), vec!["a", "b", "c"], "一覧の : から実行した :sort で並べ替わる");

        // ビューアを開いていない場合は、知らないコマンドとは表示せず、ファイルの開き方を表示する。
        let (_d, mut app) = app_with(&["a.txt"]);
        run_cmd(&mut app, "sort");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("Enter"), "ファイルの開き方を表示していない: {said:?}");
        assert!(!said.contains("unknown"), "知らないコマンドとして扱っている: {said:?}");

        // `:branch` は別のスレッドで動くため、処理が始まったことだけを確かめる。結果は、`find_job` を待つ別の試験で確かめる。
        run_cmd(&mut app, "branch");
        assert!(app.find_job.is_some(), ":branch の処理が始まっていない");
        let said = app.message.clone().unwrap_or_default();
        assert!(!said.contains("unknown"), ":branch を知らないコマンドとして扱っている: {said:?}");

        // 設定の画面は端末版に無いため、直すファイルの名前を表示する。
        run_cmd(&mut app, "settings");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("init.lua"), "直すファイルの名前を表示していない: {said:?}");
    }

/// 全部のポップアップが、描いた範囲を記録し、外側のクリックで閉じることを確かめる。
/// 閉じる処理は共通のため、1つずつ試験を書かず、一覧にして全部を試す。
mod every_popup_behaves {
    use super::*;

    /// 失敗したときに表示する名前と、ポップアップの組を作る。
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
                "ConfirmHostKey",
                Popup::ConfirmHostKey {
                    changed: Box::new(cian_scp::HostKeyChanged {
                        host: "web1".into(),
                        port: 22,
                        recorded: vec!["ssh-ed25519 SHA256:old".into()],
                        now: "ssh-ed25519 SHA256:new".into(),
                        key: String::new(),
                    }),
                    retry: crate::ssh::HostKeyRetry::Browser { path: ".".into() },
                    browser: None,
                },
            ),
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

    /// 一覧では作れない2つのポップアップである。
    /// キーで開く別の試験（`f3_on_an_image_opens_the_half_block_preview` など）と、下の試験で確かめる。
    const OPENED_WITH_A_KEY: &[&str] = &["ImageView", "Viewer"];

    fn a_pane_of_files() -> (tempfile::TempDir, App) {
        let (d, mut app) = app_with(&["a.txt", "b.txt", "c.txt"]);
        // 接続先を1つ設定する。接続先が無いと SSH のポップアップは何も描かず、範囲の記録を確かめられないためである。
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
        // 配色の選択を閉じると、開いた時の配色に戻る。配色は全部の試験で共有するため、ロックを取る。
        // 同時に動く色の試験の途中で配色が変わると、1つの画面に2つの配色が混ざる。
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
        // 配色の選択を閉じると、開いた時の配色に戻る。配色は全部の試験で共有するため、ロックを取る。
        // 同時に動く色の試験の途中で配色が変わると、1つの画面に2つの配色が混ざる。
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let was = crate::theme::theme();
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
                "{name} is still open after a click off it",
            );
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

    /// ビューアだけは、外側をクリックしても閉じないことを確かめる。
    /// 質問への答えを待つダイアログと違い、開いたまま隣の一覧を操作するためである。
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

    /// `Popup` の全部の種類が一覧にあることを、`lib.rs` の enum を読んで確かめる。
    /// 新しいポップアップを一覧に足し忘れた場合に、試験が失敗する。
    #[test]
    fn the_sweep_covers_every_variant_there_is() {
        let src = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs"),
        )
        .unwrap();
        // 改行を LF にそろえる。Windows ではソースが CRLF で取り出され、enum の範囲を探す字と一致しないためである。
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

/// ビューアで Shift+H・Shift+L・Shift+J を押したときの、フォーカスの移動を確かめる。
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

    /// フォーカスが移っても、ファイルは開いたままであることを確かめる。
    #[test]
    fn and_the_file_stays_open() {
        let (_d, mut app) = app_with(&["a.txt"]);
        docked(&mut app);
        app.handle_key(shift('L')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "still open: {:?}", app.popup);
    }

    /// 分割したビューアでは、同じキーが分割した側の間を移り、ペインのフォーカスは動かないことを確かめる。
    #[test]
    fn but_in_a_split_they_belong_to_the_split() {
        let (d, mut app) = app_with(&["a.txt", "b.txt"]);
        std::fs::write(d.path().join("a.txt"), b"AAA\n").unwrap();
        std::fs::write(d.path().join("b.txt"), b"BBB\n").unwrap();
        app.reload_both();
        // 2つのファイルに印を付けて開くと、分割の左右に別のファイルが出る。
        let pane = app.active_pane_mut().unwrap();
        for i in 0..pane.entries.len() {
            pane.toggle_mark_at(i);
        }
        docked(&mut app);
        app.split_viewer(true);
        assert!(app.viewer_split.is_some());
        assert_eq!(viewer_lines(&app), ["AAA"], "reading the left half");
        app.handle_key(shift('L')).unwrap();
        assert_eq!(viewer_lines(&app), ["BBB"], "Shift+L crosses to the right half");
        assert_eq!(app.focused, FocusedPane::Left, "the focus stayed in the panel");
        app.handle_key(shift('H')).unwrap();
        assert_eq!(viewer_lines(&app), ["AAA"], "and Shift+H comes back");
        assert_eq!(app.focused, FocusedPane::Left, "the focus stayed in the panel");
    }

    /// 編集中の `H` と `L` は、文字として入力されることを確かめる。
    #[test]
    fn and_while_editing_they_are_letters() {
        let (d, mut app) = app_with(&["a.txt"]);
        std::fs::write(d.path().join("a.txt"), b"one\n").unwrap();
        app.reload_both();
        docked(&mut app);
        app.handle_key(key('i')).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { editing: true, .. }), "typing now");
        app.handle_key(shift('H')).unwrap();
        app.handle_key(shift('L')).unwrap();
        assert_eq!(app.focused, FocusedPane::Left, "the focus did not move");
        assert_eq!(viewer_lines(&app), ["HLone"], "both letters went into the file");
    }
}

/// Shift の状態が付かずに大文字だけが届いても、フォーカスの移動が動作することを確かめる。
/// 文字のキーでは Shift の状態を送らない端末があり、大文字かどうかで Shift を判定する。
mod the_panel_answers_a_capital_letter {
    use super::*;

    /// Shift の状態が付かない大文字のキーを作る。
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

    /// `g` の次の `J` は、フォーカスの移動ではなく行の連結（vi の `gJ`）として扱われることを確かめる。
    #[test]
    fn but_a_pending_operator_keeps_its_letter() {
        let (d, mut app) = app_with(&["a.txt"]);
        std::fs::write(d.path().join("a.txt"), b"one\ntwo\n").unwrap();
        app.reload_both();
        docked(&mut app);
        app.handle_key(key('g')).unwrap();
        app.handle_key(windowed('J')).unwrap();
        assert_eq!(app.focused, FocusedPane::Left, "the focus did not move");
        assert_eq!(viewer_lines(&app), ["onetwo"], "gJ joined the lines without a space");
    }

    /// Shift の状態が付いて届いた場合も、同じく動作することを確かめる。
    #[test]
    fn and_the_terminals_spelling_too() {
        let (_d, mut app) = app_with(&["a.txt"]);
        docked(&mut app);
        app.handle_key(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(app.focused, FocusedPane::Right);
    }
}
