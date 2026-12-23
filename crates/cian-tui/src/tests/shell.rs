//! シェルの端末のペインの試験。

use super::*;

    /// 自分からは何も出力しないプログラムを、`dir` で起動する。シェルを使うと、プロンプトの出力が届く時期で
    /// さかのぼった行数が変わるためである。
    fn quiet_session(dir: &std::path::Path) -> cian_pty::PtySession {
        let program = if cfg!(windows) { "findstr x" } else { "cat" };
        cian_pty::PtySession::new(dir, program, 24, 80).unwrap()
    }

    /// シェルのタブを1つ開いた App を返す。フォーカスは左のペインに置く。
    fn app_with_shell() -> (tempfile::TempDir, App) {
        let (d, mut app) = app_with(&["a.txt"]);
        app.shell.tabs.push(ShellTab::new(quiet_session(d.path())));
        (d, app)
    }

    #[test]
    fn the_macro_launcher_opens_and_starts_a_run() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // マクロを空にしてから始める。試験を実行する機械に、本物の macro.lua がある場合があるためである。
        app.macros.clear();
        app.macro_error = None;
        // マクロが1つも無い場合、`@` は空のメニューを開かずに理由を表示する。
        app.handle_key(key('@')).unwrap();
        assert!(matches!(app.popup, Popup::None), "no empty menu");
        assert!(app.message.as_deref().unwrap_or("").contains("macro"));

        // macro.lua から読んだ場合と同じ形で、マクロを2つ登録する。
        app.macros = cian_lua::macros::parse(
            r#"return {
                { name = "First",  panes = { { cmd = "echo one" } } },
                { name = "Second", panes = { { cmd = "echo two" }, { dir = "down", cmd = "echo three" } } },
            }"#,
        )
        .unwrap();

        // `@` で一覧を開くと、2つの名前が並ぶ。
        app.handle_key(key('@')).unwrap();
        match &app.popup {
            Popup::Macros { names, cursor } => {
                // 一覧では、配置のマクロに ▦ を、スクリプトに § を付ける。
                assert_eq!(names, &["▦ First".to_string(), "▦ Second".to_string()]);
                assert_eq!(*cursor, 0);
            }
            _ => panic!("launcher did not open"),
        }

        // 2つ目を選んで実行すると、マクロが始まり、フォーカスがシェルへ移る。
        app.handle_key(key('j')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::None), "launcher closed on run");
        assert!(app.macro_run.is_some(), "a macro run is in progress");
        assert_eq!(app.focused, FocusedPane::Shell, "shell focused for the macro");
    }

    /// F10 がシェルのタブを閉じる前に確認を表示することを確かめる。
    /// 確認が無いと、押し間違えただけで、タブの中で実行中のプログラムがすべて終わる。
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
        // 確認には閉じる対象の名前を表示し、`n` で取り消せる。
        let screen = render(&mut app, 100, 30).join("\n");
        let flat: String = screen.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(flat.contains("shelltab"), "the dialog says what closes:\n{screen}");
        app.handle_key(key('n')).unwrap();
        assert!(matches!(app.popup, Popup::None), "n kept the tab");
    }

    /// 全角の文字がパネルの枠線を上書きしないことを確かめる。
    /// 枠線の手前に収まらない全角の文字は描かず、枠線を残す。
    #[test]
    fn a_wide_character_never_eats_the_border() {
        // ペインの右端の前後になる長さの名前を並べ、右端をまたぐ全角の文字を作る。
        let names: Vec<String> = (1..=30).map(|n| format!("{}.txt", "あ".repeat(n))).collect();
        let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
        let (_d, mut app) = app_with(&refs);
        // 起動中の画面は両方のペインを覆うため、起動中の画面が消えた後の時刻にする。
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

        // 四隅の枠線も確かめる。上のループは、題名のある上の行と下の行を見ていない。
        // 右上に寄せた表示の切り替えの末尾の空白が、`╮` を消す場合があるためである。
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

        // シェルパネルは端末の部品が描くため、右端に達する全角の文字と、右端を越える全角の文字で別に確かめる。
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
            // 1行目は右端で終わり、2行目は半角1文字の分だけずれて、全角の文字が右端をまたぐ。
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

    /// 画像の表示に対応していない端末でも、画像のプレビューを半角の升目の文字で描くことを確かめる。
    #[test]
    fn an_image_previews_without_a_terminal_protocol() {
        let dir = tempfile::tempdir().unwrap();
        image::RgbImage::from_pixel(8, 8, image::Rgb([200, 40, 40]))
            .save(dir.path().join("shot.png"))
            .unwrap();
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        cursor_on(&mut app, "shot.png");
        app.preview_on = true; // プレビューは初期設定でオフのため、オンにする。
        assert!(crate::preview::preview_target(&app).is_ok(), "an image is previewable");
        assert!(app.gfx_picker.is_none(), "no terminal protocol");

        let painted = picture_cells(&mut app);
        assert!(painted > 20, "the picture is drawn: {painted} cells");
    }

    /// シェルパネルが、流れた行を色も含めて残し、さかのぼって表示できることを確かめる。
    /// 残す行数を0にすると、パネルの上端から出た行を利用者が読めなくなる。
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

        // 画面の高さを超える行数をさかのぼっても、異常終了しない。
        assert_eq!(s.scroll_back(120), 120, "120 rows back");
        assert!(seen(&s).contains("line 72"), "which is up there:\n{}", seen(&s));
        assert!(!seen(&s).contains("line 200"), "the end has gone off the bottom");

        // 下へ戻し、最後に末尾まで戻す。
        s.scroll_back(-60);
        assert_eq!(s.scrollback_pos(), 60);
        s.scroll_to_bottom();
        assert_eq!(s.scrollback_pos(), 0);
        assert!(seen(&s).contains("line 200"), "back to live output");

        // 先頭と末尾で止まり、範囲の外へは動かない。
        s.scroll_back(-10);
        assert_eq!(s.scrollback_pos(), 0, "cannot scroll past the end");
        let far = s.scroll_back(isize::MAX / 2);
        assert!(far > 100 && far < 10_000, "clamped to what there is: {far}");
    }

    /// シェルの上でホイールを回すと表示がさかのぼり、文字を入力すると末尾に戻ることを確かめる。
    /// 戻らないと、利用者は入力したコマンドを画面で確かめられない。
    #[test]
    fn the_wheel_scrolls_the_shell_and_typing_returns_to_it() {
        use crossterm::event::MouseEventKind;
        let (_d, mut app) = app_with_shell();
        let _ = render(&mut app, 100, 30);
        let s = app.shell.active_session().expect("a shell to scroll");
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

        // ホイールを回しても、フォーカスは一覧に残る。読むための操作で、入力先を変えないためである。
        assert_ne!(app.focused, FocusedPane::Shell, "focus stayed on the listing");

        // シェルに文字を入力すると、表示が末尾に戻る。
        app.focus(FocusedPane::Shell);
        app.handle_key(key('x')).unwrap();
        assert_eq!(
            app.shell.active_session().map(|s| s.scrollback_pos()),
            Some(0),
            "typing returned to the end",
        );
    }

    /// シェルの Ctrl+C が、キーボードで作った選択範囲もコピーの対象にすることを確かめる。
    /// 選択範囲を動かす計算は `keys.rs` の試験が、実際のシェルでの動作は `scripts/tui-drive.py` が確かめる。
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
        // Ctrl+C の処理は `ready` だけを見るため、キーボードの選択とドラッグの選択を同じに扱う。
        app.shell_sel = Some(sel);
        assert!(app.shell_ctrl_c_copies(), "Ctrl+C copies it");
        app.shell_sel = Some(ShellSel { ready: false, ..sel });
        assert!(!app.shell_ctrl_c_copies(), "a bare click is still not a selection");
    }

    /// シェルの Ctrl+C が、選択範囲があればコピーし、無ければ中断を送ることを確かめる。
    /// コピーの判断と送る字だけを見る。選択範囲の消去はどのキーでも起きるため、消去を見ても確かめたことにならない。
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
        // クリックしただけでドラッグしていない場合は、選択範囲として扱わない。
        app.shell_sel = Some(ShellSel { ready: false, ..sel });
        assert!(!app.shell_ctrl_c_copies(), "a bare click is not a selection");

        // 中断する場合に、シェルへ送る字を確かめる。
        let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
        assert_eq!(
            crate::encode_key(ctrl_c, false),
            Some(vec![0x03]),
            "the other branch is the interrupt, not a letter",
        );
    }

    /// ステージが空のときのコミットが、入力欄を開かずに理由を表示することを確かめる。
    /// 入力欄が開くと、利用者はメッセージを書き終えてから、コミットする変更が無いことに気づく。
    #[test]
    fn commit_with_nothing_staged_says_so_instead_of_opening_an_empty_box() {
        let Some((_d, dir)) = git_repo(&[]) else {
            eprintln!("no git; skipping");
            return;
        };
        let mut app = App::new(dir.clone(), dir.clone(), en_config()).unwrap();
        app.start_commit();
        assert!(matches!(app.popup, Popup::None), "入力欄が開いている: {:?}", app.popup);
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("nothing staged"), "ステージが空であることを表示していない: {said:?}");
    }

    /// シェルパネルが、枠の中のセルを描画のたびに全部描くことを確かめる。
    /// 描かないセルがあると前の画面の字が残り、シェルの出力が読めなくなる。
    #[test]
    fn the_shell_panel_paints_every_cell_it_covers() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let (w, h) = (100_u16, 40_u16);
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        let (rows, cols) = (app.shell.rows, app.shell.cols);
        // 次に描く画面の全部のセルに、印の字を入れる。描かれなかったセルには、印の字が残る。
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
            "シェルパネルに、描かれないセルが {} 個あります（前の画面の字が残ります）。先頭の8個まで: {}",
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
        let after = app.layout_rects.shell.height;
        assert!(after > before, "shell rect should follow the drag: {before} -> {after}");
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
        // シェルでは `:` を入力しても端末に送られるため、Ctrl+Enter で cian のコマンド行を開く。
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL)).unwrap();
        assert_eq!(app.mode, Mode::Command);
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(app.mode, Mode::Normal);

        // Ctrl+Enter を送れない端末のために、シェルのメニューにも項目を載せる。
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
        // 定型文・AI・マクロの項目は、試験を実行する機械の設定によって出るため、比べる前に除く。
        let core: Vec<MenuItem> = items
            .iter()
            .cloned()
            .filter(|i| !matches!(i, MenuItem::Snippets | MenuItem::AiMenu | MenuItem::Macros))
            .collect();
        // SSH の接続先を設定していないため、「転送」の項目は出ない。
        // 並びは、コマンド行と貼り付け、シェルの操作、接続と見た目、末尾の項目の順である。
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
        // 模擬の AI を設定し、AI の設定の確認を通過させて、シェルの確認まで進める。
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
        // 「Window ▸」のメニューを開く。
        app.run_menu_item(MenuItem::WindowMenu).unwrap();
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no submenu") };
        assert!(items.contains(&MenuItem::ShellSplitLR));
        assert!(items.contains(&MenuItem::ShellSplitTB));
        assert!(items.contains(&MenuItem::ShellNewTab));
        assert!(items.contains(&MenuItem::ShellZoom));
        // 分割していないタブでは「タブを閉じる」を出し、「分割を閉じる」は出さない。
        assert!(items.contains(&MenuItem::ShellCloseTab));
        assert!(!items.contains(&MenuItem::ShellCloseSplit));
        assert!(items.contains(&MenuItem::Back));
    }

    /// 何も選んでいない場合に、選択を求めるメッセージを表示することを確かめる。
    /// アップロードはフォルダも対象にするため、メッセージは対象をファイルに限定しない。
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
        // シェルがまだ無い場合は、入力欄を開かずに断る。
        app.start_log_prompt();
        assert!(matches!(app.popup, Popup::None));
        assert!(app.message.as_deref().unwrap().contains("no shell"));

        // シェルがある場合は、ファイルのペインのフォルダを初期値にして、記録先のフォルダを尋ねる。
        let (_d, mut app) = app_with_shell();
        app.focus(FocusedPane::Shell);
        app.start_log_prompt();
        match &app.popup {
            Popup::TextInput { buffer, kind: InputKind::LogDir, .. } => {
                assert_eq!(*buffer, app.left.active_ref().cwd.display().to_string());
            }
            other => panic!("expected the folder prompt, got {other:?}"),
        }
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
        // 閉じるペインが無くても、アニメーションの後に回した処理が1回だけ動き、記録が消えることを確かめる。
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

    /// 極端に小さい端末でも、描画が異常終了しないことを確かめる。境界の計算では u16 の桁あふれが起きやすい。
    #[test]
    fn rendering_survives_a_tiny_terminal() {
        let (_d, mut app) = app_with(&["a.txt"]);
        for (w, h) in [(1u16, 1u16), (2, 2), (4, 3), (10, 4), (1, 40), (40, 1)] {
            let _ = render(&mut app, w, h);
        }
        // 自分で位置を計算するポップアップを開いた状態でも確かめる。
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

    /// シェルの背景色が、分割したペインのうち操作中のペインだけに付くことを確かめる。
    #[test]
    fn the_color_picker_tints_only_the_active_split_pane() {
        let (d, mut app) = app_with_shell();
        app.shell.tabs[0].split(SplitDir::LeftRight, quiet_session(d.path()));
        app.focus(FocusedPane::Shell);
        app.run_menu_item(MenuItem::Background).unwrap();
        app.handle_key(key('j')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();

        assert!(app.shell.active_pane_bg().is_some(), "the pane in use is tinted");
        app.shell.next_pane();
        assert!(app.shell.active_pane_bg().is_none(), "its neighbour is not");
        // ファイルのペインの背景色は、設定していないまま変わらない。
        assert!(app.pane_bg[0].is_none() && app.pane_bg[1].is_none());
    }

    #[test]
    fn the_shell_hints_mention_pane_switching_only_when_split() {
        let hinted = |app: &App| key_hints(app).iter().any(|(k, _)| *k == "S-F1/S-F2");
        let (d, mut app) = app_with_shell();
        app.focus(FocusedPane::Shell);
        // ペインが1つの間は、押しても何も起きないキーを案内しない。
        assert!(!hinted(&app), "one pane has nowhere to switch to");

        app.shell.tabs[0].split(SplitDir::LeftRight, quiet_session(d.path()));
        assert!(hinted(&app), "two panes name the key: {:?}", key_hints(&app));
    }

    /// ファイルをシェルへドラッグすると、ファイルのパスがシェルに入力されることを確かめる。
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
        app.active_pane_mut().unwrap().cursor = 1; // 0番目は `..` のため、1番目のファイルを選ぶ
        run_cmd(&mut app, "!echo %f");
        assert_eq!(app.focused, FocusedPane::Shell, "hands over to the shell");
        // 試験ではシェルを起動しないため、コマンドは実行待ちとしてそのまま残る。
        let queued = app.pending_shell_input.clone().unwrap_or_default();
        assert!(queued.starts_with("echo "), "got {:?}", queued);
        // ファイル名に空白があるため、引用符で囲んで1つの引数にする。
        assert!(queued.contains("target file.txt"), "the file path is substituted: {:?}", queued);
        assert!(queued.contains('\''), "quoted because of the space: {:?}", queued);
        let _ = d;
    }

    /// `:preview` がシェルパネルに、カーソルの下のファイルの内容を表示することを確かめる。
    /// シェルにフォーカスを移すとシェルの表示に戻り、カーソルを動かすと内容も変わる。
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

        // カーソルを動かすと、プレビューの内容も変わる。
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "other.txt").unwrap();
        }
        let out = render(&mut app, 110, 36).join("\n");
        assert!(out.contains("other-one"), "follows the cursor: {out}");

        // シェルにフォーカスを移すと、シェルの表示に戻る。
        app.focus(FocusedPane::Shell);
        let out = render(&mut app, 110, 36).join("\n");
        assert!(!out.contains("⌥ preview"), "shell focus shows the shell");

        // プレビューを無効にすると、どのペインにフォーカスがあっても出ない。
        app.focus(FocusedPane::Left);
        app.toggle_preview();
        let out = render(&mut app, 110, 36).join("\n");
        assert!(!out.contains("⌥ preview"));
    }

    /// シェルのタブ行のクリックの範囲を、描いた桁の幅で測ることを確かめる。
    /// 文字数で測ると範囲が半分になり、日本語の名前のタブをクリックしても隣のタブが開く。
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
            .expect("シェルの最初のタブに、クリックの範囲が登録されていない");
        // " 日本語 " は 5字・8桁である。
        assert_eq!(rect.width, 8, "字数(5)ではなく桁数(8)で測ること");
    }

    #[test]
    fn from_the_shell_up_down_resizes_the_shell_area() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Shell);
        assert_eq!(app.main_pct, 60);
        // シェルの中を分割していない場合、上の矢印はファイルとシェルの境界を上へ動かし、シェルを広げる。
        app.handle_key(ctrl_shift(KeyCode::Up)).unwrap();
        assert!(app.main_pct < 60, "shell grew: {}", app.main_pct);
    }

    /// シェルの中を分割していない場合に、左右の矢印が左右のペインの境界を動かすことを確かめる。
    /// 動かす境界を決めておかないと、上下の矢印だけが動作し、左右の矢印では何も起きない。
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
        // 左右の矢印は、ファイルとシェルの境界を動かさない。
        assert_eq!(app.main_pct, main_before, "files|shell stayed where it was");
    }

    /// シェルの右クリックのメニューの貼り付けが、コピーしたファイルではなく、クリップボードの文字を使うことを
    /// 確かめる。OS のクリップボードは試験で使えないため、文字が無い場合の通知で見分ける。
    #[test]
    fn shell_paste_takes_text_not_files() {
        let (d, mut app) = app_with_shell();
        app.clipboard = None;
        app.focus(FocusedPane::Shell);
        app.file_clip =
            Some(FileClipboard { paths: vec![d.path().join("a.txt")], op: ClipOp::Copy });
        app.run_menu_item(MenuItem::Paste).unwrap();
        assert_eq!(app.message.as_deref(), Some("clipboard has no text"));
        assert!(app.file_clip.is_some(), "the copied file is still waiting for a file pane");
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

        // ファイルのペインから、Ctrl+Shift+Enter で定型文の一覧を開く。
        let cse = KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL | KeyModifiers::SHIFT);
        app.handle_key(cse).unwrap();
        assert!(matches!(app.popup, Popup::Snippets { .. }), "Ctrl+Shift+Enter opens the launcher");
        app.popup = Popup::None;

        // シェルにフォーカスがある場合も開く。修飾の無いキーは、端末に送られるため使えない。
        app.focused = FocusedPane::Shell;
        app.handle_key(cse).unwrap();
        assert!(matches!(app.popup, Popup::Snippets { .. }), "opens from the shell too");
        app.popup = Popup::None;
        app.focused = FocusedPane::Left;

        // 開いた時点では全件を並べ、入力すると名前とコマンドで絞り込む。
        app.start_snippets();
        assert!(matches!(app.popup, Popup::Snippets { .. }), "launcher opens");
        assert_eq!(app.snippet_matches("").len(), 2);
        assert_eq!(app.snippet_matches("dang").len(), 1);
        assert_eq!(app.snippet_matches("ls").len(), 1, "matches command text too");

        // 確認の要らない定型文は、すぐに送って一覧を閉じる。試験ではシェルの起動を待たないため、
        // 送ったコマンドは実行待ちとして残る。
        vkeys(&mut app, "ls");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::None), "no confirm for a safe snippet");
        let sent = app.pending_shell_input.take().unwrap_or_default();
        assert_eq!(sent.trim_end(), "ls -la", "the command itself was sent");
        assert_ne!(sent, "ls -la", "and with the Enter that runs it");

        // 確認を設定した定型文は、送る前に確認を表示する。
        app.start_snippets();
        vkeys(&mut app, "dang");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(app.pending_shell_input.is_none(), "nothing is sent before the answer");
        match &app.popup {
            Popup::ConfirmSnippet { name, cmd, .. } => {
                assert_eq!(name, "danger");
                assert_eq!(cmd, "rm -rf x");
            }
            _ => panic!("destructive snippet must confirm"),
        }
    }

    /// シェルのメッセージにコマンド名がある場合、cian が同じ名前を重ねて付けないことを確かめる。
    /// 終了コードしか無い場合は、何が失敗したかを示すために名前を付ける。
    #[test]
    fn a_failed_filter_names_the_command_only_when_the_shell_did_not() {
        use crate::viewer::filter_failure;
        // シェルのメッセージにコマンド名があるため、名前を付けない。
        assert_eq!(
            filter_failure("nosuch", "zsh:1: command not found: nosuch", false),
            "zsh:1: command not found: nosuch. nothing changed"
        );
        // 引数がある場合も、メッセージと比べるのは最初の語（コマンド名）だけである。
        assert_eq!(
            filter_failure("tr a-z A-Z", "tr: missing operand", true),
            "tr: missing operand。何も変えていません"
        );
        // 終了コードだけでは何が失敗したか分からないため、コマンドの行を付ける。
        assert_eq!(
            filter_failure("grep foo", "exit 1", true),
            "grep foo: exit 1。何も変えていません"
        );
    }

    /// 通常の貼り付けを、ファイルのドロップとして扱わないことを確かめる。
    /// ドロップとして扱うのは、全体が実在するパスで、文字の入力中ではない場合だけである。
    #[test]
    fn a_drop_never_steals_an_ordinary_paste() {
        let (_l, _r, mut app) = app_two_dirs(&["a.txt"], &[]);
        assert!(!app.accept_drop("just some words"), "prose is a paste");

        // 入力欄を開いている間は、実在するパスでも入力欄に貼り付ける。
        let real = _l.path().join("a.txt").display().to_string();
        app.start_rename();
        assert!(!app.accept_drop(&real), "a text field keeps its paste");
        app.popup = Popup::None;

        // シェルへの貼り付けも文字として扱う。端末にファイルを落とすと、コマンド行にパスが入るのが普通の動作である。
        app.focus(FocusedPane::Shell);
        assert!(!app.accept_drop(&real), "the shell keeps its paste");
    }

    #[test]
    fn shell_panel_starts_empty_and_focusing_it_does_not_block() {
        let (_d, mut app) = app_with(&["a.txt"]);
        assert_eq!(app.shell.count(), 0);

        // シェルの起動を待たずに、フォーカスの処理がすぐ戻ることを確かめる。待つと、起動中は画面全体が止まる。
        app.focus(FocusedPane::Shell);
        assert!(app.shell.is_starting(), "spawn should be pending, not resolved inline");

        // シェルの起動が終わる前でも、起動中の表示を描ける。
        let out = render(&mut app, 100, 24).join("\n");
        assert!(out.contains("starting shell"), "expected placeholder; got:\n{}", out);
    }

/// 端末を勧める案内の対象を確かめる試験である。
/// ウィンドウ版は端末ではなく端末用の環境変数も無いため、変数だけで判断すると対象に入ってしまう。
mod advice_is_for_terminals {
    use super::*;

    #[test]
    fn only_the_legacy_windows_console_is_told_about_itself() {
        // 引数は順に、Windows で動いているかと、新しい端末で動いているかである。
        assert!(wants_terminal_advice(true, false), "the case it exists for");
        assert!(!wants_terminal_advice(true, true), "Windows Terminal is fine");
        assert!(!wants_terminal_advice(false, false), "not a Windows problem");
    }

    /// 環境変数ではなくウィンドウのクラス名で、旧来のコンソールかどうかを判断することを確かめる。
    /// Windows 11 は `WT_SESSION` を設定せずに Windows Terminal で開くため、変数では旧来のものと誤って判断する。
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
