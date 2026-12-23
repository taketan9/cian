//! ビューアの表示・検索・移動・文字コードの試験。

use super::*;

    /// 誤ったキーの案内、引数を無視するコマンド、別のコマンドまで受け取る分岐が無いことを確かめる試験である。
    #[test]
    fn the_audit_findings_stay_fixed() {
        // `:version` は、上の `:g/re/d` の分岐に渡してはいけない。`strip_prefix('v')` で "ersion" が残り、
        // 何も表示せずに戻るため、利用者が動作中の版を確かめられなくなる。
        let (_d, mut app) = viewer_on("alpha\n");
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("version".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        match &app.popup {
            Popup::Notice { lines } => assert!(
                lines.iter().any(|l| l.contains(env!("CARGO_PKG_VERSION"))),
                "it names the build: {lines:?}",
            ),
            other => panic!("expected the version, got {other:?}"),
        }

        // `:rm` は名前を受け取らないため、別のファイルの削除に進まず、理由を表示する。
        // `:cp` と `:mv` は名前を受け取るので、利用者は `:rm` にも名前を付けて入力しやすい。
        let (_d, mut app) = app_with(&["keep.txt", "other.txt"]);
        run_cmd(&mut app, "rm keep.txt");
        assert!(
            !matches!(app.popup, Popup::ConfirmDelete { .. }),
            "it did not go ahead and delete something: {:?}",
            app.popup,
        );
        assert!(app.message.is_some(), "and it said why");

        // `:grep foo` は、foo を入力した状態で入力欄を開く。語を無視すると、利用者には検索が故障して見える。
        let (_d, mut app) = app_with(&["a.txt"]);
        run_cmd(&mut app, "grep needle");
        match &app.popup {
            Popup::TextInput { buffer, .. } => assert_eq!(buffer, "needle"),
            other => panic!("expected the grep prompt, got {other:?}"),
        }

        // キーの案内に `T` が載っていないことを確かめる。
        let hints = key_hints(&app);
        assert!(
            hints.iter().all(|(k, _)| *k != "T"),
            "no hint names a key that does nothing where it is shown: {hints:?}",
        );
    }

    /// キーの案内に、もう1つのキー操作（vim か notepad）への切り替えが出ることを確かめる。
    /// 案内が無いと、通常モードで文字が入らない利用者は、切り替えの場所を知る手段が無い。
    #[test]
    fn the_hint_bar_offers_the_other_grammar() {
        let (_d, mut app) = viewer_on("alpha\n");
        let keys: Vec<&str> = key_hints(&app).into_iter().map(|(k, _)| k).collect();
        // `T` は一覧で切り替えのメニューを開くキーである。ビューアでは文字へ移動するキーになるため、案内に載せない。
        assert!(!keys.contains(&"T"), "T does nothing in the editor: {keys:?}");
        assert!(keys.contains(&":notepad"), "vim's bar offers the switch: {keys:?}");
        assert!(keys.contains(&"i"), "and still says how to type: {keys:?}");

        app.edit_style = EditStyle::Notepad;
        app.sync_edit_style();
        let hints = key_hints(&app);
        let keys: Vec<&str> = hints.iter().map(|(k, _)| *k).collect();
        // notepad のキー操作にはコマンド行が無く `:notepad` を入力できないため、案内にはパネルのメニューを載せる。
        assert!(keys.contains(&"S-Enter"), "notepad's bar offers the way back: {keys:?}");
        assert!(!keys.contains(&"T"), "{keys:?}");
        assert!(keys.contains(&"Ctrl+S"), "{keys:?}");
        // notepad のキー操作には Esc で抜けるモードも `:q` を入力するコマンド行も無いため、どちらも案内しない。
        assert!(!keys.contains(&":q"), "no command line in this grammar: {keys:?}");
        let esc = hints.iter().find(|(k, _)| *k == "Esc").map(|(_, v)| *v);
        assert_eq!(esc, Some("close"), "Esc closes rather than leaving a mode");
    }

    /// notepad のキー操作で Ctrl+左右の矢印キーを押すと、カーソルが単語の単位で動くことを確かめる。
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

    /// j を1回だけ押すと文字の j が入り、入力モードを抜けるのは j を2回続けた場合だけであることを確かめる。
    /// 1回目で抜けると、利用者は j を入力できなくなる。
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

    /// `Z` の後に別のキーを押すと、待っていた `ZZ` の1打目が消えることを確かめる。残ると、次の `Z` だけでファイルが閉じる。
    /// `j` などの移動のキーは別の処理でも1打目を消すため、消す処理だけを確かめられる `:` を使う。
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

    /// 1件ずつ確かめる置換を、`q` は済んだ分を残して中止し、`a` は残りをまとめて置換することを確かめる。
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

    /// `:ws` が見えない文字の表示を切り替えることを確かめる。行末の空白や全角の空白の混入を、利用者が見つけるための表示である。
    #[test]
    fn ws_shows_the_invisible_characters() {
        let (_d, mut app) = viewer_on("trailing   \n全角\u{3000}空白\n");
        // 本文の行だけを取り出す。題名の行にも、文字コードと改行の種類を区切る `·` があるためである。
        // 試験用の画面は全角文字の2桁目を空白で返し、「空白」が「空 白」になるため、1文字ずつ照合する。
        let body = |app: &mut App| -> String {
            render(app, 100, 30)
                .into_iter()
                .filter(|l| l.contains("trailing") || l.contains('全'))
                .collect::<Vec<_>>()
                .join("\n")
        };
        // 見えない文字は、初期設定で表示する。
        let after = body(&mut app);
        assert!(after.contains('·'), "spaces are marked: {after}");
        assert!(after.contains('□'), "and the ideographic space: {after}");
        assert!(after.contains('↓'), "and the line ending: {after}");

        // `:ws` で非表示にする。
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("ws".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let off = body(&mut app);
        assert!(!off.contains('·') && !off.contains('□'), "off on request: {off}");

        // もう一度 `:ws` で表示に戻す。
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("ws".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let after = body(&mut app);
        assert!(after.contains('·'), "trailing spaces are marked: {after}");
        assert!(after.contains('□'), "ideographic space is marked: {after}");
        // 印は表示だけのもので、本文の内容は変わらない。
        assert_eq!(viewer_lines(&app)[0], "trailing   ");
    }

    /// 構造の決まりがあるファイルでアウトラインが初めから表示され、`]]` と `[[` で項目を移動できることを確かめる。
    /// クリックで項目へ移動し、`:outline` で列を閉じることも確かめる。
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

        // `]]` は次の項目へ、`[[` は前の項目へ移動する。角括弧1つだけでは移動しない。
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

        // アウトラインの列をクリックすると、クリックした行の項目へ移動する。
        let ol = app.outline_rect;
        assert!(ol.width > 0, "the column is drawn at this width");
        app.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: ol.x,
            row: ol.y + 2,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(at(&app), 10, "the third entry, fn helper");

        // `:outline` で列を閉じると、空いた幅を本文が使う。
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

        // 構造の決まりが無い種類のファイルでは、空の枠を出さずに理由を表示する。
        quit_viewer(&mut app);
        open(&mut app, "plain.txt");
        assert!(shape(&app).is_none());
        for _ in 0..2 {
            app.handle_key(key(']')).unwrap();
        }
        assert!(app.message.as_deref().unwrap_or("").contains("outline"));
    }

    /// 桁の目盛りとカーソルの桁の番号が、本文の位置と一致し、`:ruler` で目盛りを消せることを確かめる。
    #[test]
    fn the_viewer_shows_a_column_scale_and_where_the_cursor_is() {
        let (_d, mut app) = viewer_on("abcdefghijklmnopqrstuvwxyz\nsecond line\n");
        app.show_ws = false;
        let screen = render(&mut app, 120, 20);
        // 10桁ごとに数字を、5桁ごとに印を付ける。
        let scale = screen.iter().find(|r| r.contains("····+····1")).cloned();
        assert!(scale.is_some(), "a column scale over the text:\n{}", screen.join("\n"));

        // カーソルを1桁ずつ動かし、右下の桁の表示を確かめる。目盛りの `·` は2バイトのため、
        // 桁の番号をバイト位置として文字列を切ると異常終了する。1桁だけの試験では、偶然通る場合がある。
        for want in 2..=12 {
            app.handle_key(code(KeyCode::Right)).unwrap();
            let screen = render(&mut app, 120, 20).join("\n");
            assert!(screen.contains(&format!("1:{want}")), "the corner agrees with the corner");
        }

        // 目盛りの始まりと本文の始まりが、画面の桁で一致することを確かめる。
        let rows = render(&mut app, 120, 20);
        let ruler = rows.iter().find(|r| r.contains("····+")).expect("a ruler");
        let text = rows.iter().find(|r| r.contains("abcdefghij")).expect("the line");
        assert_eq!(
            ruler.find('·').unwrap(),
            text.find('a').unwrap(),
            "the first column of the scale is over the first column of the text",
        );

        // 全角2文字は4桁を使うため、3文字目のカーソルは5桁目と表示する。
        // 文字数で数えると、日本語の行で目盛りと右下の表示が食い違う。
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

        // `:ruler` は目盛りを消し、空いた1行を本文が使う。右下の桁の番号は残る。
        let text_row = |rows: &[String]| rows.iter().position(|r| r.contains('あ')).expect("the text");
        let before = (text_row(&render(&mut app, 120, 20)), app.viewer_rect.height);
        app.handle_key(key(':')).unwrap();
        if let Popup::Viewer { sub_input, .. } = &mut app.popup {
            *sub_input = Some("ruler".into());
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let screen = render(&mut app, 120, 20);
        assert!(!screen.iter().any(|r| r.contains("····+····1")), "the scale is gone");
        assert_eq!(
            (text_row(&screen), app.viewer_rect.height),
            (before.0 - 1, before.1 + 1),
            "the text moved up into the freed row",
        );
    }

    /// `.txt` を開く処理を `cian.on_open` で登録した設定を返す。
    /// 登録が無いと、アプリの起動を確かめる試験が、実行した機械で本物のアプリを起動するためである。
    fn config_opening_txt_with_lua() -> cian_lua::Config {
        // 設定の場所を環境変数で変えるため、同じ変数を使うほかの試験と同時に動かないようにする。
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let cfg = tempfile::tempdir().unwrap();
        std::fs::write(cfg.path().join("init.lua"), "cian.on_open(\"txt\", function(path) end)\n")
            .unwrap();
        std::env::set_var("CIAN_CONFIG_DIR", cfg.path());
        let config = cian_lua::load();
        std::env::remove_var("CIAN_CONFIG_DIR");
        assert!(config.has_ext_open("txt"), "the handler is registered");
        config
    }

    /// Enter でファイルがペインの中に開き、ディレクトリでは中へ移動することを確かめる。アプリの起動は Ctrl+Enter で行う。
    /// Enter でアプリが起動すると、中身を見たいだけの利用者が、起動したアプリを閉じる手間を負う。
    #[test]
    fn enter_reads_the_file_and_ctrl_enter_launches_it() {
        let (_d, mut app) = app_with(&["note.txt"]);
        app.config = config_opening_txt_with_lua();
        cursor_on(&mut app, "note.txt");
        let launched = |app: &App| {
            app.message.as_deref().is_some_and(|m| m.starts_with("opened via lua"))
        };
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "Enter opened the viewer");
        assert_eq!(app.viewer_dock, Some(FocusedPane::Left), "docked in the pane it came from");
        assert!(!launched(&app), "and launched nothing");
        quit_viewer(&mut app);

        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::CONTROL)).unwrap();
        assert!(launched(&app), "Ctrl+Enter launched it: {:?}", app.message);
        assert!(matches!(app.popup, Popup::None), "without opening the viewer");

        // ディレクトリの上で Enter を押した場合は、ディレクトリの中へ移動する。
        let d2 = tempfile::tempdir().unwrap();
        std::fs::create_dir(d2.path().join("sub")).unwrap();
        let p = d2.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "sub").unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(app.active_pane().unwrap().cwd.ends_with("sub"), "went in");
    }

    /// 全角の `／` でも検索が始まり、検索する語は入力した字のまま残ることを確かめる。
    /// 語まで半角に変えると、日本語のファイルにある全角の記号を検索できなくなる。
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

    /// バイナリのファイルへの貼り付けを断ることを確かめる。画面にあるのは16進の表示で、
    /// 貼り付けた行を保存すると、表示を読み戻した別の内容がファイルに書き込まれる。
    #[test]
    fn text_is_refused_for_a_binary_file() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("bin.dat"), [0u8, 1, 2, 3, 255, 254]).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        cursor_on(&mut app, "bin.dat");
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

    /// `48G` の途中の数字が入力の行に表示され、Esc で取り消せることを確かめる。
    /// 表示が無いと、利用者は何を押したかを確かめられない。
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

        // Esc は途中の数字だけを取り消し、ファイルを閉じない。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        match &app.popup {
            Popup::Viewer { count, .. } => assert_eq!(*count, None, "the count is gone"),
            other => panic!("Esc closed the viewer instead: {other:?}"),
        }

        // 数字に続く `G` は、指定した行へ移動する。
        for k in ['4', '8', 'G'] {
            app.handle_key(key(k)).unwrap();
        }
        match &app.popup {
            Popup::Viewer { line, .. } => assert_eq!(*line, 47, "48G is line 48"),
            other => panic!("expected the viewer, got {other:?}"),
        }
    }

    /// ファイルを閉じる操作が `:q` と隅の ✕ であり、Esc 1回では閉じないことを確かめる。
    /// Esc は入力の取り消しにも使うため、1回で閉じると、取り消すつもりの利用者がファイルを閉じてしまう。
    #[test]
    fn only_q_and_the_button_close_the_viewer() {
        let (_d, mut app) = viewer_on("alpha\nbeta\n");
        let rows = render(&mut app, 100, 30);
        assert!(rows.iter().any(|r| r.contains('✕')), "the button is drawn:\n{rows:?}");

        // Esc はファイルを開いたままにし、メッセージも出さない。押し間違いのたびに表示が出ると、作業の妨げになる。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "Esc kept the file");
        assert!(app.message.is_none(), "and quietly: {:?}", app.message);

        // ✕ をクリックするとファイルが閉じる。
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

    /// cian が書き込めないファイルも `:q` で閉じられることを確かめる。
    /// コマンド行を編集できるファイルだけに出すと、PDF や docx を閉じる手段が減る。
    #[test]
    fn a_read_only_file_can_still_be_closed_and_refuses_to_be_written() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("bin.dat"), [0u8, 1, 2, 3]).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        cursor_on(&mut app, "bin.dat");
        app.handle_key(code(KeyCode::F(3))).unwrap();
        // 文書の表示と同じ、読み取り専用の状態を作る。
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

    /// `f`・`t` と、繰り返しの `;`・`,` でカーソルが動くことと、`df,` で操作と移動を組み合わせられることを確かめる。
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
        // `t` は、指定した文字の1つ手前で止まる。
        let (_d2, mut app2) = viewer_on("one,two\n");
        app2.handle_key(key('t')).unwrap();
        app2.handle_key(key(',')).unwrap();
        assert_eq!(col(&app2), 2, "t, stopped short");
        // `df,` は、カンマまでをカンマも含めて削除する。
        let (_d3, mut app3) = viewer_on("one,two\n");
        for c in "df,".chars() {
            app3.handle_key(key(c)).unwrap();
        }
        assert_eq!(viewer_lines(&app3)[0], "two");
    }

    /// `:g/re/d` が一致した行を、`:v/re/d` が一致しない行を削除することを確かめる。ログの絞り込みに使う。
    #[test]
    fn global_delete_keeps_or_drops_matching_lines() {
        let (_d, mut app) = viewer_on("INFO one\nERROR two\nINFO three\nERROR four\n");
        for k in ":g/ERROR/d".chars() {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["INFO one", "INFO three"]);
        assert!(app.message.as_deref().is_some_and(|m| m.contains('2')), "{:?}", app.message);

        // 取り消し1回で、削除した行がすべて戻る。
        app.handle_key(key('u')).unwrap();
        assert_eq!(viewer_lines(&app).len(), 4, "one undo step");

        // `:v` は一致した行だけを残す。
        for k in ":v/ERROR/d".chars() {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), ["ERROR two", "ERROR four"]);
    }

    /// パネルより長い行では表示がカーソルに合わせて横に動き、画面の外にある桁数も表示することを確かめる。
    /// 横に動かないと、カーソルだけが画面の外へ進み、続きの文字を読めない。
    #[test]
    fn a_long_line_follows_the_cursor_sideways() {
        // 幅が約90桁のパネルに、200桁を超える行を表示する。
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

        // `$` で行末へ移動すると、表示も行末まで動く。
        app.handle_key(key('$')).unwrap();
        let screen = seen(&mut app);
        assert!(hscroll(&app) > 0, "scrolled sideways");
        assert!(screen.contains("word39"), "the tail is shown now:\n{screen}");
        assert!(!screen.contains("word00"), "and the head has gone by");

        // 行頭へ戻ると、表示も戻る。
        app.handle_key(key('0')).unwrap();
        let screen = seen(&mut app);
        assert_eq!(hscroll(&app), 0, "back to the left");
        assert!(screen.contains("word00"));

        // 行番号の列は、本文を横に動かしても残る。
        assert!(screen.lines().any(|l| l.contains(" 1 ")), "gutter kept:\n{screen}");
    }

    /// ビューアのカーソルの行・桁・入力中か・スクロールの位置を返す。
    fn vi_at(app: &App) -> (usize, usize, bool, usize) {
        match &app.popup {
            Popup::Viewer { line, col, editing, scroll, .. } => (*line, *col, *editing, *scroll),
            other => panic!("expected the panel, got {other:?}"),
        }
    }

    /// 文字列の字を1つずつキーとして押す。
    fn vi_press(app: &mut App, keys: &str) {
        for c in keys.chars() {
            app.handle_key(key(c)).unwrap();
        }
    }

    /// vi の移動・削除・置き換えのキーが、ほかの処理に取られずに動作することを確かめる。
    #[test]
    fn the_vi_keys_that_were_missing_or_unreachable() {
        let at = vi_at;
        let press = vi_press;

        // `zt` でカーソルの行を画面の上端へ動かす。`t` を文字検索の始まりとして先に読むと、表示が動かない。
        let body = format!("{}{}", "alpha beta gamma\nsecond line\nthird\n", "x\n".repeat(40));
        let (_d, mut app) = viewer_on(&body);
        press(&mut app, "jjzt");
        assert_eq!(at(&app).3, 2, "zt put the cursor's line at the top");
        press(&mut app, "zz");
        assert!(at(&app).3 < 2, "zz centred it again");

        // `s` は1文字を、`S` は1行を消して入力モードに入る。
        let (_d, mut app) = viewer_on("alpha beta\nsecond\n");
        press(&mut app, "s");
        assert_eq!(viewer_lines(&app)[0], "lpha beta");
        assert!(at(&app).2, "and it is typing");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        press(&mut app, "S");
        assert_eq!(viewer_lines(&app)[0], "", "S emptied the line");
        assert!(at(&app).2);
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // `A` は行末から入力を始め、`C` は行末までを消して入力を始める。
        let (_d, mut app) = viewer_on("alpha beta\n");
        press(&mut app, "A");
        assert_eq!(at(&app).1, 10, "A went to the end");
        assert!(at(&app).2);
        app.handle_key(code(KeyCode::Esc)).unwrap();
        press(&mut app, "0llC");
        assert_eq!(viewer_lines(&app)[0], "al", "C took the rest of the line");
        assert_eq!(app.yank.as_deref(), Some("pha beta"), "and kept it");

        // `r` は1文字を、`3r` は3文字を置き換え、`R` は Esc まで上書きを続ける。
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

        // `:combine` は空白を挟んで行をつなぎ、`gJ` は空白を挟まない。数字を付けると、つなぐ行数が増える。
        // `J` は下のシェルへ移動するキーのため、行をつなぐ操作には使わない。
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
    }

    /// ビューアの vi のキーのうち、WORD の移動・`g` の接頭・引用符の範囲・矩形の `A` を試す。
    #[test]
    fn the_vi_word_motions_prefixes_and_objects() {
        let at = vi_at;
        let press = vi_press;

        // `W`・`E`・`B` は空白だけを単語の区切りにする。`w` は記号でも止まる。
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
        // `W` は操作とも組み合わせられる。`dW` は記号も含めて削除する。
        let (_d, mut app) = viewer_on("one two.three four\n");
        press(&mut app, "wdW");
        assert_eq!(viewer_lines(&app)[0], "one four");
        let (_d, mut app) = viewer_on("one two.three four\n");
        press(&mut app, "wdw");
        assert_eq!(viewer_lines(&app)[0], "one .three four", "dw stops at the dot");

        // `gg` でファイルの先頭へ移動する。`g` は続くキーを待つだけで、1回では移動しない。
        let (_d, mut app) = viewer_on("one\ntwo\nthree\n");
        press(&mut app, "jjg");
        assert_eq!(at(&app).0, 2, "g on its own waits");
        press(&mut app, "g");
        assert_eq!(at(&app).0, 0, "gg is the top");

        // `ca'` などで引用符の中を書き換える。`'a` を印への移動として先に読むと、引用符が操作に届かない。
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

        // 矩形選択で `$` に続けて `A` を押すと、長さの違う行のそれぞれの行末に同じ文字を足す。
        let (_d, mut app) = viewer_on("one\nthirteen\nfive\n");
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)).unwrap();
        press(&mut app, "jj$A");
        press(&mut app, ";");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(viewer_lines(&app), vec!["one;", "thirteen;", "five;"], "ragged right");
    }

    /// ワイルドカードの検索で `crm*ne` が `crmaine` に一致することを確かめる。
    /// `Alt+r` で切り替える独立した方式にし、正規表現の `\d*` の意味は変えない。
    #[test]
    fn the_wildcard_mode_reads_a_star_the_way_a_search_box_does() {
        let ctrl = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let alt = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
        let (_d, mut app) = viewer_on("crmaine\ncrmne\n");
        app.handle_key(ctrl('h')).unwrap();
        for c in "crm*ne".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(alt('r')).unwrap(); // 入力した字のままの検索から、ワイルドカードへ切り替える
        let bar = crate::render::editor_prompt(&app.popup, app.lang).unwrap();
        assert!(bar.contains("wildcard"), "the bar names the mode: {bar}");
        app.handle_key(code(KeyCode::Tab)).unwrap();
        for c in "X".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert_eq!(viewer_lines(&app), vec!["X", "X"], "both, empty run included");

        // もう一度押すと正規表現になり、同じ `crm*ne` の意味が変わったことを説明する。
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

        // 3回目で入力した字のままの検索に戻り、`*` は記号の `*` に一致する。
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

    /// 正規表現の `*` が原因で一致しない場合に、理由を表示することを確かめる。
    /// `crm*ne` は「cr、0個以上の m、ne」を表すため `crmaine` に一致せず、理由が無いと故障に見える。
    #[test]
    fn a_regex_that_finds_nothing_says_what_the_star_means() {
        let ctrl = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let (_d, mut app) = viewer_on("crmaine\ncrmaine\n");
        app.handle_key(ctrl('h')).unwrap();
        for c in "crm*ne".chars() {
            app.handle_key(key(c)).unwrap();
        }
        let alt_r = KeyEvent::new(KeyCode::Char('r'), KeyModifiers::ALT);
        app.handle_key(alt_r).unwrap(); // ワイルドカード
        app.handle_key(alt_r).unwrap(); // 正規表現
        app.handle_key(code(KeyCode::Tab)).unwrap();
        for c in "x".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains("no matches"), "it did not match: {msg}");
        assert!(msg.contains("crm.*ne"), "and it says what to type: {msg}");
        assert_eq!(viewer_lines(&app), vec!["crmaine", "crmaine"], "nothing changed");

        // メッセージが勧める形に直すと一致する。
        app.handle_key(code(KeyCode::Backspace)).unwrap(); // 置換後の語を消す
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

    /// パネルが出すメッセージが、画面の下端のステータス行だけに出ることを確かめる。
    /// パネルの中に描くと、本文の文字がメッセージの後ろに残って読めなくなる。
    #[test]
    fn a_message_goes_to_the_status_line_and_not_into_the_file() {
        let (_d, mut app) = viewer_on("one\ntwo\n");
        // メッセージはパネルの最後の行に、キーの案内は案内の行に出るかを、別々に確かめる。
        let panel_last = |app: &mut App| {
            let rows = render(app, 100, 30);
            // 入力の行が無い場合、パネルの下にはキーの案内とステータス行の2行がある。
            let n = rows.len();
            rows[n - 4].clone()
        };
        let hint_bar = |app: &mut App| {
            let rows = render(app, 100, 30);
            rows[rows.len() - 2].clone()
        };

        // キーを押して出たメッセージは、ステータス行に表示する。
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
        // メッセージをパネルの中には描かない。描くと、同じ行にある本文の文字と混ざる。
        let last = rows.len() - 1;
        assert!(
            !rows.iter().take(last).any(|r| r.contains(&msg)),
            "not in the panel:\n{rows:#?}",
        );
        // パネルの最後の行には、パネル自身の表示が残る。
        let m = panel_last(&mut app);
        assert!(!m.contains(&msg), "the footer kept its own text: {m:?}");

        // メッセージが出ても、キーの案内は変わらない。
        app.handle_key(key('j')).unwrap();
        let f = hint_bar(&mut app);
        assert!(f.contains("search") || f.contains("検索"), "hints are there: {f:?}");
        assert!(app.message.is_some(), "the status line still has it");

        // `:` の入力は案内の上の行に出し、案内も同時に読めるようにする。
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

    /// ビューアの操作に、Ctrl を使わない手段もあることを確かめる。端末や OS が Ctrl+F や Ctrl+Q を
    /// 先に受け取る環境では、Ctrl だけの操作だと編集したファイルを保存できなくなる。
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

        // `:block` で、Ctrl+V も Ctrl+Q も使わずに矩形選択を始める。
        open(&mut app);
        cmd(&mut app, "block");
        assert!(matches!(app.popup, Popup::Viewer { visual: Some(ViewVisual::Block), .. }));
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // `:w` で、Ctrl+S を使わずに保存する。
        app.handle_key(key('x')).unwrap(); // 1文字を削除する
        assert!(matches!(app.popup, Popup::Viewer { dirty: true, .. }));
        cmd(&mut app, "w");
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "ne\ntwo\n");
        assert!(matches!(app.popup, Popup::Viewer { dirty: false, .. }));

        // `:q` は未保存の変更があると閉じず、`:q!` は変更を破棄して閉じる。
        app.handle_key(key('x')).unwrap();
        cmd(&mut app, "q");
        assert!(matches!(app.popup, Popup::Viewer { .. }), "still open");
        assert!(app.message.as_deref().unwrap_or("").contains(":q!"));
        cmd(&mut app, "q!");
        assert!(matches!(app.popup, Popup::None));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "ne\ntwo\n", "discarded, not written");

        // `:wq` は保存してから閉じる。
        open(&mut app);
        app.handle_key(key('x')).unwrap();
        cmd(&mut app, "wq");
        assert!(matches!(app.popup, Popup::None));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "e\ntwo\n");
    }

    /// 同じキーを2回押す。
    fn press_twice(app: &mut App, c: char) {
        for _ in 0..2 {
            app.handle_key(key(c)).unwrap();
        }
    }

    /// 文字列を1字ずつ入力し、Enter を押す。
    fn type_and_enter(app: &mut App, text: &str) {
        for c in text.chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
    }

    /// `:` の入力欄が空で開き、`]]` が Markdown の表示に合う行へ移動することを確かめる。
    /// Space の折りたたみと、メッセージがステータス行だけに出ることも確かめる。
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
        // 入力欄は空で開くため、Markdown の表示のままでも `:outline` などのコマンドを入力できる。
        app.handle_key(key(':')).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { sub_input: Some(s), preview: true, .. } if s.is_empty()));
        type_and_enter(&mut app, "outline");
        assert!(matches!(&app.popup, Popup::Viewer { shape: Some(sh), .. } if !sh.shown));
        app.handle_key(key(':')).unwrap();
        type_and_enter(&mut app, "outline");

        // Markdown の表示では、`]]` で次の見出しを表示している行へ移動する。
        // 表示した文書と元のファイルでは行数も順序も違い、元の行番号では別の行に止まるためである。
        let _ = render(&mut app, 100, 30);
        let shown = |app: &mut App| {
            let l = at(app);
            match &app.popup {
                Popup::Viewer { view, .. } => view.lines[l].clone(),
                other => panic!("not a viewer: {other:?}"),
            }
        };
        press_twice(&mut app, ']');
        assert!(shown(&mut app).contains("Two"), "got {:?}", shown(&mut app));
        press_twice(&mut app, ']');
        assert!(shown(&mut app).contains("Three"), "got {:?}", shown(&mut app));
        press_twice(&mut app, '[');
        assert!(shown(&mut app).contains("Two"), "back: got {:?}", shown(&mut app));

        // 元のファイルの表示では、Space で折りたたむ。
        app.toggle_markdown_preview();
        let _ = render(&mut app, 100, 30);
        if let Popup::Viewer { line, .. } = &mut app.popup {
            *line = 2; // 最初の章の中
        }
        app.handle_key(key(' ')).unwrap();
        let folds = |app: &App| match &app.popup {
            Popup::Viewer { shape, .. } => shape.as_deref().unwrap().folds.iter().copied().collect::<Vec<_>>(),
            other => panic!("not a viewer: {other:?}"),
        };
        assert_eq!(folds(&app), [0], "Space folded the section");
        app.handle_key(key(' ')).unwrap();
        assert!(folds(&app).is_empty(), "and unfolded it");

        // `zA` は、ファイル全体の折りたたみと展開を切り替える。
        app.handle_key(key('z')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT)).unwrap();
        let all = folds(&app);
        assert!(all.len() >= 2, "everything closed: {all:?}");
        app.handle_key(key('z')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT)).unwrap();
        assert!(folds(&app).is_empty(), "and everything open again");

        // アウトラインの無いファイルでは、無いことをメッセージで表示する。
        quit_viewer(&mut app);
        open(&mut app, "plain.txt");
        press_twice(&mut app, ']');
        let screen = render(&mut app, 100, 30);
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains("outline") || msg.contains("アウトライン"), "{msg:?}");
        // メッセージはステータス行だけに出る。
        let last = screen.len() - 1;
        assert!(screen[last].contains(&msg), "on the status line: {:?}", screen[last]);
        assert!(
            !screen.iter().take(last).any(|r| r.contains(&msg)),
            "and not painted over the file:\n{screen:#?}",
        );
    }

    /// `za` がカーソルのある章を折りたたみ、隠れた行を描かず、カーソルを見出しへ動かすことを確かめる。
    /// `zR` と `zM` は全部の章を開閉する。折りたたみの範囲は、アウトラインと同じ情報から決まる。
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
        // Markdown は整形した表示で開く。折りたたみは元のファイルの表示で行うので、表示を切り替える。
        // 空白の印は、試験の対象ではないため消す。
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

        // 最初の章の中で `za` を押すと、行ではなく章を折りたたむ。
        put(&mut app, 1);
        za(&mut app);
        assert_eq!(folds(&app), [0]);
        assert_eq!(at(&app), 0, "the cursor came out onto the heading");
        let _ = render(&mut app, 120, 30);

        // 隠れた行はパネルに描かれない。下のプレビューは同じファイルを折りたたまずに出すため、パネルの範囲だけを見る。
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

        // もう一度押すと開く。
        za(&mut app);
        assert!(folds(&app).is_empty());
        assert!(screen(&mut app).contains("under one"));

        // 行番号の列の印をクリックすると、クリックした行で `za` を押した場合と同じ動作をする。
        let g = app.viewer_gutter;
        let b = app.viewer_rect;
        app.handle_mouse(crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: b.x + g - 2,
            row: b.y + 3, // すべて開いた状態の「# Two」の見出し
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(folds(&app), [3], "clicking the marker closed that section");
        let _ = render(&mut app, 120, 30);
        app.handle_key(key('z')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('R'), KeyModifiers::SHIFT)).unwrap();

        // `zM` は中身のある章をすべて折りたたみ、`zR` はすべて開く。
        app.handle_key(key('z')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('M'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(folds(&app), [0, 3, 5]);
        let shut = screen(&mut app);
        assert!(!shut.contains("under two") && !shut.contains("under three"));
        assert!(shut.contains("# Three"), "every heading is still there to open");
        app.handle_key(key('z')).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('R'), KeyModifiers::SHIFT)).unwrap();
        assert!(folds(&app).is_empty());

        // 折りたためる章が無いファイルでは、無いことをメッセージで表示する。
        quit_viewer(&mut app);
        std::fs::write(d.path().join("flat.txt"), "a\nb\n").unwrap();
        let _ = app.active_file_tabs_mut().map(|t| t.active_mut().reload());
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "flat.txt").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        za(&mut app);
        assert!(app.message.as_deref().unwrap_or("").contains("fold"));
    }

    /// F3 のビューアが、HEAD と違う行に git の変更の印を付けることを確かめる。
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
        // 変更したファイルの、行ごとの変更の種類を計算している。
        let Popup::Viewer { git_lines, .. } = &app.popup else { panic!("no viewer") };
        assert_eq!(git_lines.get(&1), Some(&cian_core::git::LineChange::Modified), "line 2 modified");
        // 変更の印を画面にも描いている。
        let screen = render(&mut app, 100, 30).join("\n");
        assert!(screen.contains('▏'), "change bar shown:\n{screen}");
    }

    /// ビューアが知らないコマンドには、知らないコマンドであると表示することを確かめる。
    /// 置換として解釈すると、置換を入力していない利用者に置換の書き方を説明してしまう。
    #[test]
    fn an_unknown_viewer_command_says_that_is_what_it_is() {
        let (_d, mut app) = viewer_on("alpha\n");
        app.run_substitute("nosuchthing");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("nosuchthing"), "names what was typed: {said:?}");
        assert!(!said.contains("separate the parts"), "not replacement syntax: {said:?}");

        // 置換は、2つの書き方のどちらでも動作する。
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

    /// ビューアの `S` が本文を AI に送り、返事を会話の画面に開くことを確かめる。模擬の AI は本文をそのまま返す。
    #[test]
    fn viewer_summarize_opens_the_chat_with_a_reply() {
        if !have_python() {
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
        app.ai_ready = Some(true); // AI の接続の検査は別のスレッドで動くため、模擬の AI を使える状態にしておく
        app.active_pane_mut().unwrap().cursor = 1; // readme.txt（0番目は `..`）
        let _ = render(&mut app, 100, 40);
        app.look_inside(); // F3 のビューアを開く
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

    /// カーソルの位置の文字が、明るいテーマでも暗いテーマでも読めることを確かめる。
    /// 反転した背景に本文の文字色を重ねると、文字と背景がほぼ同じ色になり、文字が読めない。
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
                *col = 4; // 字下げではなく `p` の位置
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
        // ビューアは一致した行（2行目、0から数えて1）で開く。
        match &app.popup {
            Popup::Viewer { line, view, .. } => {
                assert_eq!(*line, 1, "cursor on the matched line");
                assert!(view.lines[*line].contains("TARGET"));
            }
            other => panic!("expected the viewer, got {:?}", other),
        }

        // ビューアを閉じると、grep の結果の一覧に戻る。
        quit_viewer(&mut app);
        assert!(
            matches!(app.popup, Popup::FindResults { .. }),
            "Esc returns to the results list, got {:?}",
            app.popup
        );
        // もう一度 Esc を押すと、結果の一覧が閉じる。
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
        // git の状態の取得を始める。通常はメインループが呼ぶ処理である。
        app.ensure_git();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "f.rs").unwrap();

        // 履歴の一覧に最初のコミットが出て、Enter で差分を表示する。
        app.start_git_log();
        match &app.popup {
            Popup::GitLog { commits, .. } => assert_eq!(commits[0].subject, "seed"),
            _ => panic!("no git log popup"),
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::Viewer { .. }), "commit diff opens in the viewer");
        quit_viewer(&mut app);

        // 編集した後に、HEAD との差分を表示する。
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

        // F3 で開き、`:blame` で行ごとの変更者の表示を切り替える。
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
        // リポジトリを作る svnadmin と、取り出す svn の両方が要る。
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
        // ステータス行には、`RepoStatus.branch` から作る「svn r1」を表示する。
        assert_eq!(app.vcs_kind(), Some(Vcs::Svn), "detected as svn");
        assert!(app.git_for(app.focused).map(|s| s.branch.starts_with("svn r")).unwrap_or(false), "revision label");

        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "f.rs").unwrap();

        // 履歴の一覧は `Vcs::Svn` で開き、Enter でリビジョンの差分を表示する。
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

        // 編集した後に、BASE との差分を表示する。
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

        // `:commit` は git と svn で共用し、svn の作業コピーでは svn の入力欄を開く。
        // git の処理に渡すと、版を管理しているディレクトリで「git のリポジトリではない」と断ってしまう。
        app.active_pane_mut().unwrap().marks.clear();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "f.rs").unwrap();
        app.command_buffer = "commit".into();
        app.run_command();
        match &app.popup {
            Popup::TextInput { kind: InputKind::SvnCommit { paths }, prompt, .. } => {
                assert_eq!(paths.len(), 1, "the file under the cursor");
                // 入力欄に、メッセージの送り先を表示する。git のコミットは手元に残り、svn のコミットはすぐサーバーに送られるためである。
                assert!(prompt.contains("server"), "the prompt says where it goes: {prompt:?}");
            }
            other => panic!("`:commit` in an svn working copy did not open svn's prompt: {other:?}"),
        }
    }

    #[test]
    fn f3_syntax_highlights_recognised_code() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.rs"), "fn main() {\n    let x = 1; // hi\n}\n").unwrap();
        std::fs::write(d.path().join("b.txt"), "plain\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        cursor_on(&mut app, "a.rs");
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { hl_lang: Some(_), .. }), "rust detected");
        // 描画の際に、1文字ごとの強調の色を計算して保存する。
        let _ = render(&mut app, 100, 30);
        match &app.popup {
            Popup::Viewer { hl, .. } => {
                assert!(!hl.is_empty(), "highlight computed");
                // キーワードの `fn` は、ほかの文字と違う色になる。
                let kw = hl[0][0];
                let plain = hl[2][0]; // 閉じ括弧 `}` の行の0文字目
                assert_ne!(kw.fg, plain.fg, "keyword coloured differently from plain");
            }
            _ => panic!("not a viewer"),
        }
        // .txt のファイルには構文の色を付けない。
        quit_viewer(&mut app);
        cursor_on(&mut app, "b.txt");
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert_eq!(viewer_lines(&app), ["plain"], "the text file is open");
        assert!(matches!(&app.popup, Popup::Viewer { hl_lang: None, .. }), "no language for text");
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

        // `/` で検索した後の Esc は検索だけを消し、ビューアは開いたままになる。
        app.handle_key(key('/')).unwrap();
        for c in "beta".chars() { app.handle_key(key(c)).unwrap(); }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { find_query: Some(_), .. }), "search active");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(&app.popup, Popup::Viewer { find_query: None, .. }), "Esc cleared the search");

        // 検索が消えた後の Esc 1回では、ビューアを閉じない。`:q` か、続けて3回押した Esc で閉じる。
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

    /// 書庫の中のファイルで F3 を押すと、一時ファイルに取り出してビューアで開くことを確かめる。
    /// 題名に書庫の名前が出ることも確かめる。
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
        // 最小の .docx として、word/document.xml だけを入れた zip を作る。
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

        // F3 で、取り出した文書を通常のビューアに開く。Markdown としては扱わない。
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

        // 取り出した文章も、通常のファイルと同じように検索できる。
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

        // `/needle` と Enter で、最初の一致（行1、桁5）へ移動する。
        app.handle_key(key('/')).unwrap();
        vkeys(&mut app, "needle");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        if let Popup::Viewer { line, col, .. } = &app.popup {
            assert_eq!((*line, *col), (1, 5), "first match");
        } else {
            panic!("viewer");
        }
        // `n` で次の一致（行3、桁0）へ移動する。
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

        // `4G` で4行目（0から数えて3）へ移動する。
        vkeys(&mut app, "4");
        app.handle_key(key('G')).unwrap();
        if let Popup::Viewer { line, .. } = &app.popup {
            assert_eq!(*line, 3, "goto line 4");
        } else {
            panic!("viewer");
        }
        // 先頭へ戻って `{`（「fn f() {」の桁7）へ進み、`%` で対になる行2の `}` へ移動する。
        app.handle_key(key('g')).unwrap();
        app.handle_key(key('g')).unwrap();
        vkeys(&mut app, "lllllll"); // `l` を7回押し、桁7の `{` へ進む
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
        // Shift_JIS の「日本語」である。文字コードを切り替えるまでは、UTF-8 として読まれて文字化けする。
        std::fs::write(d.path().join("s.txt"), [0x93u8, 0xfa, 0x96, 0x7b, 0x8c, 0xea, b'\n']).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();

        // `:enc` は文字コードをすぐに切り替えず、選択の一覧を開く。
        for k in [':', 'e', 'n', 'c'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(
            matches!(app.popup, Popup::EncodingPicker { target: EncTarget::Viewer(_), .. }),
            "e opens the picker targeting the viewer"
        );
        // Shift_JIS を選んで決定すると、ビューアが文字コードを変えて読み直す。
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
        let (_d, mut app) = viewer_on("こんにちは\n");
        vkeys(&mut app, ":enc");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::EncodingPicker { .. }), ":enc opens the picker");
        // 別の文字コードにカーソルを移してから取り消す。
        app.handle_key(key('j')).unwrap();
        app.handle_key(code(KeyCode::Esc)).unwrap();
        match &app.popup {
            Popup::Viewer { view, .. } => {
                assert_eq!(view.encoding, cian_core::viewer::TextEncoding::Utf8);
                assert_eq!(view.lines, ["こんにちは"], "the text was not read again");
            }
            other => panic!("Esc returns to the viewer, got {other:?}"),
        }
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
        // 結果は相対パスの順に並ぶため、先頭の a.txt を開く。
        if let Popup::FindResults { cursor, .. } = &mut app.popup {
            *cursor = 0;
        }
        app.open_find_hit().unwrap();
        let first = match &app.popup {
            Popup::Viewer { title, .. } => title.clone(),
            _ => panic!("viewer"),
        };
        // Ctrl+n で、別のファイルの一致へ移動する。
        app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::CONTROL)).unwrap();
        let second = match &app.popup {
            Popup::Viewer { title, .. } => title.clone(),
            other => panic!("expected viewer, got {:?}", other),
        };
        assert_ne!(first, second, "Ctrl+n moved to the other hit");
        // 閉じると、移動した後の位置で結果の一覧に戻る。
        quit_viewer(&mut app);
        assert!(matches!(app.popup, Popup::FindResults { .. }));
    }
