//! 画面の描画（幅・枠・状態行・キーの案内）の試験。

use super::*;

    /// ☁ の列が、クラウド上だけにあるファイルを含む一覧にだけ出て、印が該当する行にだけ付くことを確かめる。
    /// 本物のファイルを作るには同期ソフトが要るため、`cloud` を true にして試す。検出は `cian_core::cloud` の試験が確かめる。
    #[test]
    fn the_cloud_column_shows_only_where_placeholders_are() {
        let (_d, mut app) = app_with(&["local.txt", "onedrive.txt"]);
        // 普通のディレクトリでは、列を出さない。
        let plain = render(&mut app, 100, 20).join("\n");
        assert!(!plain.contains('☁'), "no cloud column in a plain folder");

        {
            // 表示中の一覧の `cloud` を直接書き換える。読み直すと、ファイルを調べ直して値が消えるためである。
            let pane = app.active_pane_mut().unwrap();
            for e in pane.entries.iter_mut() {
                if e.name == "onedrive.txt" {
                    e.cloud = true;
                }
            }
        }
        assert!(app.active_pane().unwrap().has_cloud());
        let out = render(&mut app, 100, 20);
        let cloud_row = out.iter().find(|l| l.contains("onedrive.txt")).expect("row shown");
        let local_row = out.iter().find(|l| l.contains("local.txt")).expect("row shown");
        assert!(cloud_row.contains('☁'), "placeholder badged: {cloud_row}");
        assert!(!local_row.contains('☁'), "local file not badged: {local_row}");
    }

    /// プレビューが、クラウド上だけにあるファイルを読まないことを確かめる。設定で許した場合は読む。
    /// 読んでしまうと、カーソルを置いただけでダウンロードが始まる。
    #[test]
    fn preview_refuses_a_cloud_placeholder() {
        // クラウドの設定は全部の試験で共用するため、書き換える試験を同時に動かさない。
        let _g = super::popups::CLOUD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (_d, mut app) = app_with(&["cloudy.txt"]);
        std::fs::write(_d.path().join("cloudy.txt"), "secret contents here\n").unwrap();
        {
            let pane = app.active_pane_mut().unwrap();
            let _ = pane.reload();
            pane.cursor = pane.entries.iter().position(|e| e.name == "cloudy.txt").unwrap();
            for e in pane.entries.iter_mut() {
                e.cloud = true;
            }
        }
        app.preview_on = true;
        let out = render(&mut app, 110, 30).join("\n");
        assert!(
            out.contains("not been downloaded") || out.contains("ダウンロードされていません"),
            "explains why, in full: {out}"
        );
        assert!(out.contains("F3"), "and names the way to see it anyway: {out}");
        assert!(!out.contains("secret contents"), "the file was not read");

        // 設定で許すと、普通のファイルと同じように読む。
        cian_core::cloud::set_include(true);
        app.preview = None;
        let out = render(&mut app, 110, 30).join("\n");
        cian_core::cloud::set_include(false);
        assert!(out.contains("secret contents"), "opt-in reads it: {out}");
    }

    /// ビューアの枠が、キー入力を受けていない間は控えめな色になることを確かめる。
    /// 色が変わらないと、入力がビューアに届くと利用者が取り違える。
    #[test]
    fn the_panels_frame_says_whether_it_has_the_keyboard() {
        // 配色はプロセス全体の変数で、ほかの試験も入れ替える。
        // ロックを取らないと、同時に走った試験が配色を変え、色の比較が不定期に失敗する。
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let buf = render_buf(&mut app, 120, 30);
        let f = app.viewer_frame;
        let border = buf[(f.x, f.y)].fg;
        app.handle_key(code(KeyCode::Tab)).unwrap(); // 横の一覧へ移る。
        let buf = render_buf(&mut app, 120, 30);
        let quiet = buf[(f.x, f.y)].fg;
        assert_ne!(border, quiet, "the frame changed colour when it lost the keyboard");
        assert_eq!(quiet, crate::theme::theme().border, "…to the colour an unfocused pane wears");
    }

    /// 重いファイルは、カーソルが止まってから読むことを確かめる。読み込みは描画の途中で行うため、
    /// 通り過ぎるたびに読むと、写真のフォルダで矢印キーを押し続けたときに画面が止まる。
    #[test]
    fn a_heavy_preview_waits_for_the_cursor_to_settle() {
        let dir = tempfile::tempdir().unwrap();
        // 重いファイルと判定される大きさの画像である。
        image::RgbImage::from_pixel(400, 400, image::Rgb([90, 140, 200]))
            .save(dir.path().join("big.png"))
            .unwrap();
        std::fs::write(dir.path().join("small.txt"), b"plain and quick\n").unwrap();
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let go = |app: &mut App, name: &str| {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == name).unwrap();
        };

        app.preview_on = true;   // プレビューは初期設定でオフのため、オンにしてから試す。
        // 小さいテキストは、待たずに読む。
        go(&mut app, "small.txt");
        let out = render(&mut app, 100, 30).join("\n");
        assert!(out.contains("plain and quick"), "read straight away:\n{out}");

        // 画像はすぐには読まない。カーソルを移した直後の描画では読まずに、次の描画を予約する。
        // 予約が無いと、次のキー入力まで画像が出ない。
        go(&mut app, "big.png");
        let _ = render(&mut app, 100, 30);
        assert!(app.preview_wanted.is_some(), "waiting for the cursor to settle");
        assert!(
            app.preview.as_ref().map(|p| p.path.ends_with("big.png")) != Some(true),
            "and has not read it yet",
        );

        // カーソルが止まると読む。
        std::thread::sleep(std::time::Duration::from_millis(200));
        let _ = render(&mut app, 100, 30);
        assert!(app.preview_wanted.is_none(), "the wait is over");
        assert!(
            app.preview.as_ref().map(|p| p.path.ends_with("big.png")) == Some(true),
            "and the picture is the preview now",
        );
    }

    /// 画像の展開を、描画とは別のスレッドで行うことを確かめる。
    /// 描画の途中で展開すると、大きい画像の上でカーソルが止まる。
    #[test]
    fn a_picture_is_decoded_off_the_drawing_thread() {
        let dir = tempfile::tempdir().unwrap();
        image::RgbImage::from_pixel(600, 600, image::Rgb([40, 160, 90]))
            .save(dir.path().join("big.png"))
            .unwrap();
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        cursor_on(&mut app, "big.png");
        app.preview_on = true; // プレビューは初期設定でオフのため、オンにする。

        // カーソルが止まった後の描画が、展開を別スレッドに渡す。渡した描画は結果を待たずに戻り、
        // 空の画面ではなく読み込み中と表示する。
        let mut out = String::new();
        for _ in 0..500 {
            out = render(&mut app, 100, 30).join("\n");
            if app.preview_decode.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(app.preview_decode.is_some(), "the drawing handed the decoding over:\n{out}");
        assert!(out.contains("reading the picture"), "the panel says what it is doing:\n{out}");

        // 展開が終わると画像を描き、同じファイルを2回展開しない。
        let painted = picture_cells(&mut app);
        assert!(painted > 20, "the picture is drawn: {painted} cells");
        let _ = render(&mut app, 100, 30);
        assert!(app.preview_decode.is_none(), "and it is not read a second time");
    }

    /// `:image` で、画像を描く方式を順に切り替えられることを確かめる。端末が方式を名乗っても
    /// 画像が出ない場合に、利用者が別の方式を選ぶ手段である。
    #[test]
    fn image_walks_the_ways_of_drawing_a_picture() {
        // 選んだ方式は state.toml に保存される。利用者のファイルを変えないように、設定の場所を一時フォルダにする。
        // 環境変数を使うほかの試験と同時に動かないように、先に `THEME_LOCK` を取る。
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let cfg = tempfile::tempdir().unwrap();
        std::env::set_var("CIAN_CONFIG_DIR", cfg.path());
        let dir = tempfile::tempdir().unwrap();
        image::RgbImage::from_pixel(8, 8, image::Rgb([200, 40, 40]))
            .save(dir.path().join("shot.png"))
            .unwrap();
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        cursor_on(&mut app, "shot.png");
        app.preview_on = true; // プレビューは初期設定でオフのため、オンにする。
        let first = picture_cells(&mut app);

        let mut chosen = Vec::new();
        let mut said = Vec::new();
        let mut painted = Vec::new();
        for _ in 0..5 {
            run_cmd(&mut app, "image");
            chosen.push(crate::state_get("images").unwrap_or_default());
            said.push(app.message.clone().unwrap_or_default());
            // 端末で試験を実行すると端末の方式が入るため外し、どの環境でも半角ブロックで描かせる。
            app.gfx_picker = None;
            painted.push(picture_cells(&mut app));
        }
        std::env::remove_var("CIAN_CONFIG_DIR");

        assert_eq!(chosen, ["iterm2", "kitty", "sixel", "blocks", "auto"], "the order, and back");
        assert!(said[3].contains("half-block"), "and it says which one: {said:?}");
        assert!(first > 20, "a picture to begin with: {first} cells");
        assert!(painted.iter().all(|n| *n > 20), "still a picture each time: {painted:?}");
    }

    /// 長い日本語を入力しても、入力欄に全体が表示されることを確かめる。
    /// 高さを字数で計算すると、全角の字の幅が2桁あるため行が足りず、末尾が見えなくなる。
    #[test]
    fn a_long_japanese_prompt_is_visible_in_full() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // 内側の幅が 92 桁の入力欄に、60字（120桁）を入れる。
        let head = "先頭がここ";
        let tail = "末尾はここ";
        let long = format!("{head}{}{tail}", "あいうえおかきくけこ".repeat(5));
        app.popup = Popup::TextInput {
            title: " 説明からコマンド生成 ".into(),
            prompt: "やりたいことを説明してください:".into(),
            buffer: long.clone(),
            kind: InputKind::AiShellCmd,
            cursor: long.chars().count(),
            select_all: false,
        };
        let screen = render(&mut app, 100, 30).join("\n");
        // 全角の字は2セルを使い、画面から読むと「先 頭」のように空白が入る。空白を除いてから比べる。
        let flat: String = screen.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(flat.contains(head), "the start is there:\n{screen}");
        assert!(flat.contains(tail), "and the end, which used to be cut off:\n{screen}");
    }

    /// Shift+Enter が、文章を書く入力欄では改行になり、1行の入力欄では確定になることを確かめる。
    /// 1行の入力欄で改行すると、ファイル名に改行が入る。
    #[test]
    fn shift_enter_is_a_newline_only_where_a_paragraph_belongs() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.popup = Popup::TextInput {
            title: " t ".into(),
            prompt: "p".into(),
            buffer: "ログを".into(),
            kind: InputKind::AiShellCmd,
            cursor: 3,
            select_all: false,
        };
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        for c in "まとめる".chars() {
            app.handle_key(code(KeyCode::Char(c))).unwrap();
        }
        match &app.popup {
            Popup::TextInput { buffer, .. } => {
                assert_eq!(buffer, "ログを\nまとめる", "Shift+Enter put a line break in");
            }
            other => panic!("the prompt should still be open, got {other:?}"),
        }
        // カーソルのある行だけでなく、2行とも描く。
        let screen = render(&mut app, 100, 30).join("\n");
        let flat: String = screen.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(flat.contains("ログを"), "first row:\n{screen}");
        assert!(flat.contains("まとめる"), "second row:\n{screen}");
        // Enter だけを押すと確定する。
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(!matches!(app.popup, Popup::TextInput { .. }), "Enter submitted");

        // 名前の変更の入力欄は1行のため、Shift+Enter で確定する。
        let (_d, mut app) = app_with(&["a.txt"]);
        app.popup = Popup::TextInput {
            title: " rename ".into(),
            prompt: "new name:".into(),
            buffer: "b.txt".into(),
            kind: InputKind::Rename { original: std::path::PathBuf::from("a.txt") },
            cursor: 5,
            select_all: false,
        };
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        assert!(
            !matches!(app.popup, Popup::TextInput { .. }),
            "Shift+Enter submitted the rename rather than breaking the name in two",
        );
    }

    /// F3 がビューアを画面全体に広げないことを確かめる。拡大は F12 だけが行い、
    /// F3 は一覧でファイルを反対のペインに開くキーとして使う。
    #[test]
    fn f3_is_not_a_second_way_to_fill_the_window() {
        let (_d, mut app) = app_with(&["a.txt", "b.log"]);
        cursor_on(&mut app, "b.log");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert!(!app.zoomed, "F3 does not zoom the panel");

        // F12 は拡大する。
        app.handle_key(code(KeyCode::F(12))).unwrap();
        assert!(app.zoomed, "F12 does");

        // 下のキーの案内にも、F3 による拡大を出さない。
        app.handle_key(code(KeyCode::F(12))).unwrap();
        let rows = render(&mut app, 120, 30);
        let bottom = rows[rows.len().saturating_sub(2)].clone();
        assert!(
            !bottom.contains("whole window") && !bottom.contains("全画面へ"),
            "the hint went with it: {bottom:?}",
        );
    }

    /// `lang` の設定が無い場合は日本語で、`lang = "en"` の場合は英語で表示することを確かめる。
    /// 既定が英語になると、日本語の利用者が設定ファイルを書くまで画面を読めない。
    #[test]
    fn the_interface_is_japanese_unless_asked() {
        let (_d, app) = app_with_lang(&["a.txt"], "ja");
        assert_eq!(app.lang, Lang::Ja);
        assert_eq!(app.menu_lang, Lang::Ja, "and the menus follow it");

        // 設定が1つも無い場合である。
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"").unwrap();
        let p = dir.path().to_path_buf();
        let mut app =
            App::new(p.clone(), p, cian_lua::Config::default()).unwrap();
        assert_eq!(app.lang, Lang::Ja, "no config, Japanese");
        assert_eq!(app.menu_lang, Lang::Ja);
        // 全角の字は2セルを使い、画面から読むと「名 前」のように空白が入るため、空白を除く。
        let screen: String =
            render(&mut app, 120, 30).join("\n").chars().filter(|c| *c != ' ').collect();
        assert!(screen.contains("名前"), "the listing is in Japanese:\n{screen}");

        // 英語は、設定1つで選べる。
        let (_d, app) = app_with_lang(&["a.txt"], "en");
        assert_eq!(app.lang, Lang::En);
    }

    /// 幅の狭い端末でも、メッセージが状態行から押し出されないことを確かめる。
    /// 押し出されると、`:key` や知らないコマンドの答えが見えず、何も起きなかったように見える。
    #[test]
    fn a_message_is_never_the_thing_that_falls_off_the_status_line() {
        let d = tempfile::tempdir().unwrap();
        // パスを長くして、状態行の表示を多くする。
        let deep = d.path().join("a-fairly-long-directory-name").join("and-another-one-here");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("f.txt"), "x\n").unwrap();
        let mut app = App::new(deep.clone(), deep, en_config()).unwrap();

        app.mode = Mode::Command;
        app.command_buffer = "key".into();
        app.run_command();
        for w in [60u16, 80, 120] {
            let screen = render(&mut app, w, 24).join("\n");
            assert!(screen.contains("showing every key"), "at {w} columns the answer is off screen");
        }

        // `:key` で表示を始めたキーの報告も読める。
        app.handle_key(key('j')).unwrap();
        let screen = render(&mut app, 60, 24).join("\n");
        assert!(screen.contains("key: Char('j')"), "the key report is off screen: {screen}");

        // 知らないコマンドは、知らないと表示する。
        app.mode = Mode::Command;
        app.command_buffer = "nosuchcommand".into();
        app.run_command();
        let screen = render(&mut app, 60, 24).join("\n");
        assert!(screen.contains("unknown command"), "{screen}");
    }

    /// BOM のあるファイルにビューアが印を出し、`:nobom` が UTF-8 の BOM だけを除くことを確かめる。
    /// UTF-16 の BOM を除くと、文字コードを判定できなくなってファイルが読めなくなる。
    #[test]
    fn bom_badge_and_nobom_strip() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("bommed.txt"), b"\xEF\xBB\xBFhello\n").unwrap();
        std::fs::write(d.path().join("plain.txt"), b"hello\n").unwrap();
        // BOM 付きの UTF-16LE である。FF FE の後に "hi" を置く。
        std::fs::write(d.path().join("wide.txt"), b"\xFF\xFEh\x00i\x00").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "bommed.txt").unwrap();
        }
        app.handle_key(code(KeyCode::F(3))).unwrap();
        let out = render(&mut app, 100, 30).join("\n");
        assert!(out.contains("UTF-8 BOM"), "the badge shows: {out}");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // 3つともマークして、BOM を除く。
        {
            let pane = app.active_pane_mut().unwrap();
            for i in 0..pane.entries.len() {
                pane.set_mark_at(i);
            }
        }
        app.start_nobom();
        assert!(matches!(app.popup, Popup::ConfirmNoBom { .. }), "asks first");
        app.handle_key(key('y')).unwrap();
        assert_eq!(std::fs::read(d.path().join("bommed.txt")).unwrap(), b"hello\n", "BOM gone");
        assert_eq!(std::fs::read(d.path().join("plain.txt")).unwrap(), b"hello\n", "untouched");
        assert_eq!(
            std::fs::read(d.path().join("wide.txt")).unwrap(),
            b"\xFF\xFEh\x00i\x00",
            "UTF-16 BOM kept — it is load-bearing"
        );
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains('1') && (msg.contains("UTF-16") || msg.contains("stripped")), "{msg}");
    }

    #[test]
    fn f3_on_an_image_opens_the_half_block_preview() {
        let (d, mut app) = app_with(&[]);
        // ペインのディレクトリに、小さい PNG を置く。
        let mut img = image::RgbImage::new(20, 12);
        for px in img.pixels_mut() {
            *px = image::Rgb([30, 160, 90]);
        }
        img.save(d.path().join("pic.png")).unwrap();
        app.reload_both();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "pic.png").unwrap();

        // F3 は、文字のビューアではなく画像のダイアログを開く。
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert!(matches!(app.popup, Popup::ImageView { .. }), "image preview opened, got {:?}", app.popup);
        // 描画のときに、枠の大きさに合わせて縮小した画像を作って保存する。
        let _ = render(&mut app, 80, 24);
        match &app.popup {
            Popup::ImageView { shown: Some((_, _, t)), error: None, .. } => {
                assert!(t.cols > 0 && t.rows > 0, "decoded to cells");
                assert_eq!((t.src_w, t.src_h), (20, 12));
            }
            other => panic!("no cached thumbnail: {:?}", other),
        }
        // Esc で閉じる。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::None));
    }

    /// ペインが git のリポジトリの中にある場合に、状態行へブランチの名前が出ることを確かめる。
    #[test]
    fn the_status_line_shows_the_git_branch() {
        let d = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(d.path()).unwrap();
        let ok = std::process::Command::new("git")
            .arg("-C").arg(&dir).args(["init", "-q", "-b", "trunk"]).status()
            .map(|s| s.success()).unwrap_or(false);
        if !ok {
            eprintln!("no git (or too old for -b); skipping");
            return;
        }
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        let mut app = App::new(dir.clone(), dir, en_config()).unwrap();
        let screen = render(&mut app, 120, 30).join("\n");
        assert!(screen.contains("trunk"), "branch shown in the status line:\n{screen}");
        // 次の描画でも表示する。git の状態は描画の間だけ `app` から取り出すため（`App::take_git` を参照）、
        // 戻し忘れると、2回目からリポジトリの外と同じ表示になる。
        let again = render(&mut app, 120, 30).join("\n");
        assert!(again.contains("trunk"), "still there on the next frame:\n{again}");
    }

    /// 一時的なリポジトリで、ステージ・取り消し・破棄が選択したファイルに働くことを確かめる。
    #[test]
    fn git_stage_unstage_and_discard_operate_on_the_selection() {
        let Some((_d, dir)) = git_repo(&[["core.autocrlf", "false"]]) else {
            eprintln!("no git; skipping");
            return;
        };
        // 変更と破棄を試せるように、最初のファイルをコミットしておく。
        std::fs::write(dir.join("tracked.txt"), "one\n").unwrap();
        std::process::Command::new("git").arg("-C").arg(&dir).args(["add", "."]).status().unwrap();
        std::process::Command::new("git").arg("-C").arg(&dir).args(["commit", "-qm", "init"]).status().unwrap();
        std::fs::write(dir.join("tracked.txt"), "one\ntwo\n").unwrap();

        let mut app = App::new(dir.clone(), dir.clone(), en_config()).unwrap();
        let _ = render(&mut app, 100, 40); // git の状態を読み込む。
        // tracked.txt にカーソルを合わせる。先頭の行は `..` である。
        let idx = app.active_pane().unwrap().entries.iter()
            .position(|e| e.name == "tracked.txt").unwrap();
        app.active_pane_mut().unwrap().cursor = idx;

        // ステージすると、作業ツリーの変更がステージ済みになる。
        app.git_stage();
        let st = cian_core::git::status(&dir).unwrap();
        assert_eq!(st.mark_for(&dir.join("tracked.txt")), Some(cian_core::git::GitMark::Staged));

        // 取り消すと、作業ツリーの変更に戻る。
        app.git_stage(); // ステージ済みの状態にそろえる。
        app.git_unstage();
        let st = cian_core::git::status(&dir).unwrap();
        assert_eq!(st.mark_for(&dir.join("tracked.txt")), Some(cian_core::git::GitMark::Modified));

        // 破棄は、確認のダイアログを出してから変更を消す。
        let _ = render(&mut app, 100, 40);
        app.active_pane_mut().unwrap().cursor = idx;
        app.git_discard_prompt();
        assert!(matches!(app.popup, Popup::ConfirmDiscard { .. }), "discard confirms first");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("tracked.txt")).unwrap(), "one\n",
            "worktree change reverted");
    }

    /// 説明書の最も長い項目が、狭い画面でも末尾まで表示されることを確かめる。
    /// 途中で切れると、利用者が説明の終わりを読めない。
    #[test]
    fn the_widest_entry_arrives_whole() {
        let widest = crate::manual_lines(&HashMap::new(), Lang::Ja)
            .into_iter()
            .max_by_key(|l| crate::util::width(l))
            .expect("the manual has entries");
        // 切れたときに最初に失われる、末尾の数字分の字を取り出す。
        let tail: String = widest.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
        for (w, h) in [(80, 30), (100, 24), (140, 40)] {
            let (_d, mut app) = app_with_lang(&["a.txt"], "ja");
            app.handle_key(key('?')).unwrap();
            // 末尾の字が出るまで、説明書を下へ送る。
            let mut found = false;
            for _ in 0..40 {
                // 全角の字は2セルを使い、画面から読むと「リ ッ ク」のように空白が入るため、空白を除いて比べる。
                let bare = tail.replace(' ', "");
                if render(&mut app, w, h)
                    .iter()
                    .any(|l| l.replace(' ', "").contains(&bare))
                {
                    found = true;
                    break;
                }
                app.handle_key(key('d')).unwrap();
            }
            assert!(found, "{w}x{h}: the widest entry never showed its ending {tail:?}");
        }
    }

    /// 折り返した行をつなぐと元の行に戻り、2行目から後が説明の桁にそろうことを確かめる。
    /// そろわないと、続きの行が別の項目に見える。
    #[test]
    fn a_wrapped_entry_still_reads_as_one_entry() {
        let line = "  Shift+P     選択をクリップボードへ（Finder/エクスプローラに貼り付けられます）";
        let rows = crate::util::wrap_hanging(line, 40);
        assert!(rows.len() > 1, "this one has to wrap at 40 cells");
        for r in &rows {
            assert!(crate::util::width(r) <= 40, "row over the width: {r:?}");
        }
        let hang = crate::util::column_gap(line).expect("two columns").1;
        assert_eq!(hang, 14, "continuations hang under the description column");
        for r in &rows[1..] {
            assert!(r.starts_with(&" ".repeat(hang)), "every continuation, not just the first");
        }
        let rebuilt: String = rows
            .iter()
            .enumerate()
            .map(|(i, r)| if i == 0 { r.clone() } else { r[hang..].to_string() })
            .collect();
        assert_eq!(rebuilt, line, "nothing was lost and nothing added");
    }

    /// 英語は空白の位置で折り返し、空白の無い日本語は幅が足りなくなった位置で折り返すことを確かめる。
    #[test]
    fn wrapping_prefers_a_space_but_does_not_need_one() {
        let rows = crate::util::wrap_words("copy the marked files to the other pane", 20);
        for r in &rows {
            assert!(!r.starts_with(' ') || r.is_empty(), "no row opens on a space: {r:?}");
            assert!(crate::util::width(r) <= 20);
        }
        // 折り返した位置の空白も残るため、行をつなぐと元の文に戻る。
        assert_eq!(rows.concat(), "copy the marked files to the other pane");

        let jp = crate::util::wrap_words("マークしたファイルを反対のペインへコピーします", 20);
        assert!(jp.len() > 1, "too wide for one row");
        for r in &jp {
            assert!(crate::util::width(r) <= 20, "row over the width: {r:?}");
        }
        assert_eq!(jp.concat(), "マークしたファイルを反対のペインへコピーします");
    }

    /// コピーを断られた後のダイアログが、助けになる見込みの高い方法を1つだけ Yes で勧めることを確かめる。
    /// 管理者でも ACL に阻まれるため `robocopy /B` を先に勧め、権限を上げる方法は失敗した後にだけ勧める。
    #[test]
    fn a_refused_copy_offers_robocopy_first_and_elevation_only_after() {
        let (d, mut app) = app_with(&["a.rs"]);
        let targets = vec![d.path().join("a.rs")];
        let dest = d.path().join("dest");

        // 最初に断られたときに、処理の終わりで作るダイアログである。
        app.open_popup(crate::transfer_retry_popup(
            PendingOp::Copy,
            targets.clone(),
            dest.clone(),
            Conflict::Skip,
            crate::RetryHow::Backup,
            "Access is denied (os error 5)".into(),
        ));
        let screen = render(&mut app, 100, 40).join("\n");
        assert!(screen.contains("robocopy"), "it names the tool:\n{screen}");
        assert!(screen.contains("No permissions"), "and promises nothing changes:\n{screen}");
        assert!(screen.contains("Access is denied"), "and shows what the machine said:\n{screen}");
        assert!(
            !screen.contains("elevated") && !screen.contains("UAC"),
            "elevation is not on the first offer:\n{screen}",
        );
        // 先に答えた「スキップ」を引き継ぎ、画面にも出す。
        assert!(screen.contains("already there are skipped"), "the skip choice is kept:\n{screen}");

        // 2つ目の提案は、1つ目が失敗した後にだけ出す。
        app.open_popup(crate::transfer_retry_popup(
            PendingOp::Copy,
            targets,
            dest,
            Conflict::Skip,
            crate::RetryHow::Elevate,
            "robocopy /B exited 16".into(),
        ));
        let screen = render(&mut app, 100, 40).join("\n");
        assert!(screen.contains("could not either"), "it says the first one failed:\n{screen}");
        assert!(screen.contains("elevated process"), "and offers the remaining answer:\n{screen}");
    }

    /// 画面の下の行が増えたり減ったりすると、画面全体を塗り直すことを確かめる。
    /// 塗り直さないと、枠が1行ずれたときに、前の枠の罫線が残る端末がある。
    #[test]
    fn one_more_line_at_the_bottom_paints_the_whole_screen_again() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let mut terminal = Terminal::new(TestBackend::new(100, 40)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        app.full_repaint = false;
        // 同じ画面をもう一度描く場合は、塗り直しを頼まない。
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert!(!app.full_repaint, "画面が変わっていないのに塗り直しています");
        // `:` を押すと下の行が1行増え、上にある枠が1行ずれる。
        app.mode = Mode::Command;
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert!(app.full_repaint, "下の行が1行増えたのに塗り直していません");
        app.full_repaint = false;
        app.mode = Mode::Normal;
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert!(app.full_repaint, "下の行が1行減ったのに塗り直していません");
    }

    /// 端末に残っている字が、同じ内容を何も無い端末に描いた字と同じことを確かめる。
    /// 描き直しで空白のセルを送らないと、前に表示した長い名前の末尾が、短い名前の後ろに残る。
    #[test]
    fn a_short_name_leaves_nothing_of_the_long_one_before_it() {
        fn shown(t: &Terminal<TestBackend>) -> Vec<String> {
            let b = t.backend().buffer();
            (0..b.area.height)
                .map(|y| {
                    let mut line = String::new();
                    let mut x = 0;
                    while x < b.area.width {
                        let sym = b[(x, y)].symbol();
                        line.push_str(sym);
                        x += (crate::util::width(sym) as u16).max(1);
                    }
                    line
                })
                .collect()
        }
        let (d, mut app) = app_with(&["a.txt", "a-very-long-name-indeed.txt", "とても長い名前のファイル.txt"]);
        // 起動の表示は時刻で変わるため、2回の描画で違う字になる。表示の時間を過ぎた状態にする。
        app.startup_at = std::time::Instant::now() - std::time::Duration::from_secs(30);
        // 選択中の行は背景の色があり、空白も送られるため、誤りが出ない。変える名前の行を選ばないようにする。
        let pane = app.active_pane_mut().unwrap();
        pane.cursor = pane.entries.iter().position(|e| e.name == "a.txt").unwrap();
        let mut kept = Terminal::new(TestBackend::new(100, 30)).unwrap();
        let mut check = |app: &mut App, what: &str| {
            crate::event_loop::paint_frame(&mut kept, app).unwrap();
            // 比べるための描画で、次の回の塗り直しの要求を変えないようにする。
            let asked = app.full_repaint;
            let mut fresh = Terminal::new(TestBackend::new(100, 30)).unwrap();
            fresh.draw(|f| draw(f, app)).unwrap();
            app.full_repaint = asked;
            assert_eq!(shown(&kept), shown(&fresh), "{what}");
        };
        check(&mut app, "最初の画面");
        // 塗り直しの直後の回に一覧を短い名前へ変え、塗り直しを持ち越す誤りを見つける。
        for (from, to) in [("とても長い名前のファイル.txt", "c.txt"), ("a-very-long-name-indeed.txt", "b.txt")] {
            app.mode = Mode::Command;
            check(&mut app, "下の行が増えた画面");
            app.mode = Mode::Normal;
            check(&mut app, "下の行が減った画面");
            std::fs::rename(d.path().join(from), d.path().join(to)).unwrap();
            app.reload_both();
            check(&mut app, to);
        }
    }

    /// 見出しの長いパスを、末尾を残して途中で省くことを確かめる。
    /// 末尾が切れると、どのディレクトリを開いているかが分からない。
    #[test]
    fn title_keeps_the_tail_of_a_long_path() {
        let d = tempfile::tempdir().unwrap();
        let mut deep = d.path().to_path_buf();
        for part in ["very-long-segment-one", "very-long-segment-two", "very-long-segment-three", "destination"] {
            deep.push(part);
        }
        std::fs::create_dir_all(&deep).unwrap();
        let mut app = App::new(deep.clone(), deep, en_config()).unwrap();
        let out = render(&mut app, 80, 20);
        let title = &out[0];
        assert!(title.contains('…'), "long path was middle-truncated: {title}");
        assert!(title.contains("destination"), "the identifying tail survives: {title}");
    }

    /// 件数の多い一覧で、画面に入る行だけを描いても、カーソルの行と前後が表示されることを確かめる。
    #[test]
    fn big_directory_windows_to_the_cursor() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..500 {
            std::fs::write(d.path().join(format!("file_{i:04}.rs")), b"x").unwrap();
        }
        // 右のペインは空のディレクトリにして、file_* の行を左だけに出す。
        let empty = tempfile::tempdir().unwrap();
        let config = en_config();
        let mut app = App::new(d.path().to_path_buf(), empty.path().to_path_buf(), config).unwrap();
        app.focus(FocusedPane::Left);
        cursor_on(&mut app, "file_0400.rs");
        let joined = render(&mut app, 120, 50).join("\n");
        assert!(joined.contains("file_0400.rs"), "the cursor row must be visible");
        assert!(joined.contains("file_0399.rs"), "its neighbour is on screen too");
        assert!(!joined.contains("file_0000.rs"), "rows far above are windowed out");
        assert!(!joined.contains("file_0499.rs"), "rows far below are windowed out");
    }

    #[test]
    fn the_status_and_hints_follow_the_lang_setting() {
        // `app_with` の設定は英語である。
        let (_d, mut app) = app_with(&["a.txt"]);
        let en = render(&mut app, 110, 40).join("\n");
        assert!(en.contains("items") && en.contains("help"), "English chrome:\n{en}");

        // `lang=ja` では画面の文言が日本語になる。全角の字は2セルを使い、
        // 画面から読むと空白が入るため、空白を除いて比べる。
        let flat = |app: &mut App| render(app, 110, 40).join("\n").replace(' ', "");
        let (_d2, mut ja) = app_with_lang(&["a.txt"], "ja");
        let screen = flat(&mut ja);
        assert!(screen.contains("件"), "status counts in Japanese:\n{screen}");
        assert!(screen.contains("ヘルプ"), "help hint in Japanese");
        ja.open_context_menu(5, 5);
        let menu = flat(&mut ja);
        assert!(menu.contains("コピー"), "menu in Japanese:\n{menu}");
    }

    #[test]
    fn paste_is_always_offered() {
        let (_l, _r, mut app) = app_two_dirs(&["a.txt"], &[]);
        let _ = render(&mut app, 100, 40);

        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        assert!(items.contains(&MenuItem::PasteHere), "offered with nothing held");
        app.popup = Popup::None;

        app.clip_targets(ClipOp::Copy);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        assert!(items.contains(&MenuItem::PasteHere), "and still offered once held");
    }

    #[test]
    fn choosing_the_manual_from_the_menu_opens_it() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "en");
        let _ = render(&mut app, 100, 40);
        app.open_context_menu(5, 5);

        // 最後の項目までキーボードで移り、実行する。
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        let steps = items.len() - 1;
        for _ in 0..steps {
            app.handle_key(key('j')).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        assert!(matches!(app.popup, Popup::Manual { .. }), "expected the manual");
        let screen = render(&mut app, 100, 40).join("\n");
        assert!(screen.contains("key manual"), "manual should be on screen");
    }

    /// 拡大と、元に戻すときの両方で、枠が動くことを確かめる。拡大中の `layout_rects` は拡大後の配置を持つため、
    /// 戻すときに読むと、始点と終点が同じになって動きが出ない。
    #[test]
    fn zoom_animates_in_both_directions() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);
        assert!(!app.zoomed);
        let pane = app.layout_rects.left;

        app.toggle_zoom();
        assert!(app.zoomed);
        let Some(Anim { kind: AnimKind::Zoom { from, to }, .. }) = app.anim else {
            panic!("expected a zoom")
        };
        assert_eq!(from, pane, "should grow out of the pane it was in");
        assert!(to.width > from.width && to.height > from.height, "{:?} -> {:?}", from, to);
        app.finish_anim();

        // 拡大中に描いて、`layout_rects` を拡大後の配置に書き換える。
        let _ = render(&mut app, 100, 40);

        app.toggle_zoom();
        assert!(!app.zoomed);
        let Some(Anim { kind: AnimKind::Zoom { from, to }, .. }) = app.anim else {
            panic!("expected a zoom back")
        };
        assert_ne!(from, to, "the way back must travel, not sit still");
        assert!(to.width < from.width && to.height < from.height, "{:?} -> {:?}", from, to);
        assert_eq!(to, pane, "should shrink into the pane it came from");
    }

    #[test]
    fn animation_can_be_switched_off_by_config() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        let mut config = en_config();
        config.options.animation_ms = Some(0);
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, config).unwrap();
        let _ = render(&mut app, 100, 40);

        app.toggle_zoom();
        assert!(app.zoomed, "the zoom itself must still happen");
        assert!(app.anim.is_none(), "but with no transition");
    }

    #[test]
    fn split_ratio_survives_a_render_round_trip() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);
        app.panes_pct = 30;
        let _ = render(&mut app, 100, 40);
        // 幅 100 桁の 30% である。端数の丸めの分だけ幅を許す。
        assert!(
            (28..=32).contains(&app.layout_rects.left.width),
            "got {}",
            app.layout_rects.left.width
        );
    }

    #[test]
    fn the_status_bar_drops_the_sort_indicator_but_keeps_the_counts() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "en");
        let screen = render(&mut app, 100, 40).join("\n");
        // 並べ替えの印は状態行に出さず、件数とマークの数を出す。
        assert!(!screen.contains("name ▲"), "the sort indicator should be gone:\n{}", screen);
        assert!(screen.contains("items"));
        assert!(screen.contains("marks"));

        // 状態行に印が無くても、並べ替えは動作する。
        app.apply_sort_key(SortKey::Modified);
        assert_eq!(app.active_pane().unwrap().sort.key, SortKey::Modified);
    }

    #[test]
    fn the_key_hint_bar_is_contextual() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "en");
        let normal = render(&mut app, 110, 40).join("\n");
        assert!(normal.contains("sort"), "normal hints missing:\n{}", normal);
        assert!(normal.contains("filter"));

        // ビジュアルモードでは、別の短い案内を出す。
        app.visual_start();
        let visual = render(&mut app, 110, 40);
        let bar = visual.iter().find(|r| r.contains("extend"));
        let bar = bar.unwrap_or_else(|| panic!("visual hints missing:\n{}", visual.join("\n")));
        for gone in ["filter", "sort", "mark"] {
            assert!(!bar.contains(gone), "the normal-mode hint {gone:?} should be gone: {bar}");
        }
    }

    #[test]
    fn the_key_hint_bar_can_be_switched_off() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        let mut config = en_config();
        config.options.key_hints = Some(false);
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, config).unwrap();

        let screen = render(&mut app, 110, 40).join("\n");
        assert!(!screen.contains("? help"), "hints should be hidden");
        // 案内を消した行は、一覧の表示に使う。
        assert!(screen.contains("a.txt"));
    }

    /// どのモードでも、状態行が画面の最後の行に出ることを確かめる。
    /// 描かない行の分まで場所を取ると、下の行が1行ずつずれて最後の行が空になる。
    #[test]
    fn the_status_bar_sits_on_the_last_row_in_every_mode() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "en");

        let normal = render(&mut app, 110, 40);
        assert!(normal[39].contains("items"), "status row: {:?}", normal[39]);
        assert!(normal[38].contains("help"), "hints above it: {:?}", normal[38]);

        // 絞り込みでは案内の上に入力の行が増えるが、状態行は最後の行のまま動かない。
        app.handle_key(key('/')).unwrap();
        let filtering = render(&mut app, 110, 40);
        assert!(filtering[39].contains("items"), "status row: {:?}", filtering[39]);
        assert!(filtering[37].contains("filter /"), "prompt row: {:?}", filtering[37]);
    }

    /// 幅の狭い画面でも `? help` の案内が残ることを確かめる。
    /// ほかのキーを知らない利用者が説明書を開く手がかりのため、狭い場合は別の案内を先に省く。
    #[test]
    fn the_help_hint_survives_a_narrow_window() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "en");
        for w in [40u16, 60, 80, 110, 200] {
            let screen = render(&mut app, w, 40).join("\n");
            assert!(screen.contains("? help"), "lost at width {}:\n{}", w, screen);
        }
    }

    /// 高さの足りない画面では、案内を消して一覧の行を残すことを確かめる。
    #[test]
    fn a_short_window_drops_the_hints() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "en");
        let tall = render(&mut app, 110, 40).join("\n");
        assert!(tall.contains("? help"));
        let short = render(&mut app, 110, 10).join("\n");
        assert!(!short.contains("? help"), "hints should yield on a short window");
    }

    #[test]
    fn shift_enter_opens_the_context_menu_by_the_cursor() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt", "c.txt"]);
        let _ = render(&mut app, 100, 40);
        app.focus(FocusedPane::Left);
        if let Some(p) = app.active_pane_mut() {
            p.cursor = 2;
        }

        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        let Popup::ContextMenu { at, items, .. } = &app.popup else {
            panic!("expected the context menu")
        };
        assert!(items.contains(&MenuItem::Delete), "the file-pane menu");
        let left = app.layout_rects.left;
        assert!(at.0 >= left.x && at.0 < left.x + left.width, "anchored in the pane");
        assert_eq!(at.1, left.y + 1 + 2, "on the cursor's row");
    }

    /// 丸い角の字が無いフォントを使う環境で、四角い角を選ぶことを確かめる。
    /// 字が無いと Windows が角だけを別のフォントで描き、枠の角がずれて見える。
    #[test]
    fn border_corners_fall_back_to_square_where_fonts_lack_the_rounded_ones() {
        // 設定で指定した形は、どの OS でも優先する。
        assert_eq!(resolve_border_type(Some("plain")), BorderType::Plain);
        assert_eq!(resolve_border_type(Some("square")), BorderType::Plain);
        assert_eq!(resolve_border_type(Some("rounded")), BorderType::Rounded);
        assert_eq!(resolve_border_type(Some("  Rounded  ")), BorderType::Rounded);
        // 知らない値は、失敗にせず自動の選択に任せる。設定の誤りで枠線が消えないようにするためである。
        let auto = resolve_border_type(None);
        assert_eq!(resolve_border_type(Some("nonsense")), auto);

        // Windows 以外では、丸い角を使う。
        #[cfg(not(windows))]
        assert_eq!(auto, BorderType::Rounded);
    }

    #[test]
    fn the_rendered_frame_uses_the_chosen_corner_glyphs() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let screen = render(&mut app, 100, 40).join("\n");
        let (round, square) = (
            screen.contains('\u{256d}'),
            screen.contains('\u{250c}'),
        );
        assert!(round ^ square, "exactly one corner style should be on screen");
        assert_eq!(round, border_type() == BorderType::Rounded);
    }

    /// 幅の計算と空白の補充を、字数ではなく桁数で行うことを確かめる。
    /// 全角の字は2桁を使うため、字数で計算すると、日本語の名前の後ろの列が右へずれる。
    #[test]
    fn width_and_padding_count_cells_not_characters() {
        assert_eq!(width("work"), 4);
        assert_eq!(width("社内Wiki"), 8, "two cells per CJK character");
        assert_eq!("社内Wiki".chars().count(), 6, "which is not the character count");

        assert_eq!(width(&pad_to("社内Wiki", 12)), 12);
        assert_eq!(width(&pad_to("work", 12)), 12);
        // 指定の幅を超えている場合は、切らずにそのまま返す。
        assert_eq!(pad_to("work", 2), "work");
    }

    /// 文字を切る処理も、字数ではなく桁数で数えることを確かめる。
    /// 字数で切ると、日本語のファイル名が幅の2倍になり、大きさと日付の列が画面の外へ出る。
    #[test]
    fn truncation_counts_cells_too_so_columns_line_up() {
        assert_eq!(truncate("report.txt", 20), "report.txt", "shorter than the budget: untouched");
        // 全角の字では、指定の幅ちょうどに切れない場合がある。`truncate` が保証するのは幅を超えないことだけで、
        // 足りない分は `fit` が空白で補う。
        assert!(width(&truncate("第四四半期の報告書.txt", 12)) <= 12, "never wider than asked");
        assert!(truncate("第四四半期の報告書.txt", 12).ends_with('…'), "marked as cut");
        // 全角の1字も入らない幅でも、幅を超えない。
        assert_eq!(truncate("日本語", 1), "…");

        // 一覧では、名前の文字の種類に関係なく、列の幅が同じになる。
        for name in ["report_final.txt", "第四四半期の報告書.txt", "設計メモ.md", "a"] {
            assert_eq!(width(&fit(name, 12)), 12, "column width for {name}");
        }

        // `truncate_middle` で切って `pad_to` で補った場合も、指定の幅ちょうどになる。`{:<w$}` は字数で補うため使わない。
        // 呼び出し側が `pad_to` を使っているかは、`scripts/widths.py` が検査する。
        for name in ["deploy.log", "第四四半期の報告書.txt", "会議メモ.txt", "ｶﾞｷﾞｸﾞ"] {
            assert_eq!(
                width(&pad_to(&truncate_middle(name, 12), 12)),
                12,
                "middle-truncated column width for {name}",
            );
        }

        // 半角カナ・半角の濁点・全角・半角英数が混ざっていても、幅は同じである。
        assert_eq!(width(&fit("ｱｲｳ ｶﾞｷﾞ あaＡ1 の長い名前", 16)), 16);
    }

    #[test]
    fn the_menu_offers_the_new_entries() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);
        app.focus(FocusedPane::Left);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        // 最初のメニューにはグループとショートカットを置き、個別の項目は1段下に置く。
        for want in [MenuItem::InspectMenu, MenuItem::ViewMenu, MenuItem::Shortcuts] {
            assert!(items.contains(&want), "{:?} missing from {:?}", want, items);
        }
        // 属性とチェックサムは「調べる」に、隠しファイルの表示は「表示」にある。
        let inspect = app.submenu_children(MenuItem::InspectMenu).unwrap();
        assert!(inspect.contains(&MenuItem::Attributes) && inspect.contains(&MenuItem::Hash));
        let view = app.submenu_children(MenuItem::ViewMenu).unwrap();
        assert!(view.contains(&MenuItem::HiddenToggle));
    }

    /// `M` で右クリックのメニューが開くことを確かめる。
    /// Shift+Enter と Enter を区別して送らない端末でも、メニューを開けるようにするためである。
    #[test]
    fn m_key_opens_the_context_menu() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);
        app.focus(FocusedPane::Left);
        app.handle_key(KeyEvent::new(KeyCode::Char('M'), KeyModifiers::SHIFT)).unwrap();
        assert!(matches!(app.popup, Popup::ContextMenu { .. }), "M opened the menu");
        // 大文字に SHIFT を付けて送らない端末でも開く。
        app.popup = Popup::None;
        app.handle_key(KeyEvent::new(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
        assert!(matches!(app.popup, Popup::ContextMenu { .. }), "M works without a SHIFT tag too");
    }

    /// コピーの確認に、コピー先に同じ名前があるファイルの数と名前が出ることを確かめる。
    /// 出ないと、利用者は重複の有無を知らずに、スキップ（`y`）と上書き（`a`）を選ぶことになる。
    #[test]
    fn the_copy_confirmation_says_which_files_are_already_there() {
        let (_l, _r, mut app) =
            app_two_dirs(&["keep.txt", "clash.txt", "also.txt"], &["clash.txt", "also.txt"]);
        app.mark_all();
        app.start_transfer(PendingOp::Copy);

        let Popup::ConfirmTransfer { clashes, .. } = &app.popup else {
            panic!("expected a transfer confirmation, got {:?}", app.popup)
        };
        assert_eq!(clashes.len(), 2, "two of the three are already on the right");

        let screen = render(&mut app, 100, 40).join("\n");
        assert!(screen.contains("2 of them are already there"), "the count is not on screen:\n{screen}");
        // 重複するファイルには印を付け、先に並べる。後ろに並べると、件数の多い一覧で見えなくなる。
        for name in ["clash.txt", "also.txt"] {
            assert!(
                screen.lines().any(|l| l.contains('↑') && l.contains(name)),
                "{name} is not marked as a collision:\n{screen}"
            );
        }
        assert!(
            screen.lines().any(|l| l.contains("keep.txt") && !l.contains('↑')),
            "keep.txt must not be marked — nothing of that name is over there"
        );
    }

    /// 重複が無い場合は、重複の行を出さないことを確かめる。いつも出ると、警告として読まれなくなる。
    #[test]
    fn a_copy_with_no_collisions_says_nothing_about_them() {
        let (_l, _r, mut app) = app_two_dirs(&["a.txt"], &["b.txt"]);
        app.mark_all();
        app.start_transfer(PendingOp::Copy);
        let screen = render(&mut app, 100, 40).join("\n");
        assert!(!screen.contains("already there"), "no collisions, so no line:\n{screen}");
        assert!(!screen.contains('↑'), "nothing to mark");
    }

    /// セルの外に画像を描く方式（Kitty など）の画像から離れるときだけ、端末の画面全体を消すことを確かめる。
    /// 消さないと、次のファイルの表示に画像が重なって残る。
    #[test]
    fn leaving_an_image_preview_clears_only_when_it_drew_pixels() {
        use ratatui_image::picker::{Picker, ProtocolType};
        let d = tempfile::tempdir().unwrap();
        image::RgbImage::from_pixel(8, 8, image::Rgb([200, 40, 40]))
            .save(d.path().join("pic.png"))
            .unwrap();
        std::fs::write(d.path().join("after.txt"), "plain text after the picture\n").unwrap();

        // 半角ブロックは普通のセルのため、画面全体を消さなくても次の描画で置き換わる。
        // 消すと、画像のフォルダを1つ進むたびに画面全体を描き直し、黒くちらつく。
        for (protocol, wipes) in [(None, false), (Some(ProtocolType::Kitty), true)] {
            let p = d.path().to_path_buf();
            let mut app = App::new(p.clone(), p, en_config()).unwrap();
            app.preview_on = true; // プレビューは初期設定でオフのため、オンにする。
            app.gfx_picker = protocol.map(|t| {
                let mut picker = Picker::halfblocks();
                picker.set_protocol_type(t);
                picker
            });
            cursor_on(&mut app, "pic.png");
            let _ = settled(&mut app, 100, 30);
            assert_eq!(app.preview_gfx.is_some(), wipes, "{protocol:?} drew the picture its own way");
            app.full_clear = false; // 最初の描画が立てた値を消す。

            cursor_on(&mut app, "after.txt");
            let out = render(&mut app, 100, 30).join("\n");
            assert_eq!(app.full_clear, wipes, "a wipe only when pixels were drawn: {protocol:?}");
            assert!(out.contains("plain text after"), "and the text is drawn: {out}");

            // テキストのプレビューを続けて描く間は、画面を消さない。
            app.full_clear = false;
            let _ = render(&mut app, 100, 30);
            assert!(!app.full_clear, "a steady text preview asks for no clears");
        }
    }

    /// カーソルがディレクトリにある場合に、中の一覧をプレビューすることを確かめる。
    #[test]
    fn preview_lists_a_directory() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub/inside.txt"), "x").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "sub").unwrap();
        }
        app.preview_on = true;
        let out = render(&mut app, 110, 36).join("\n");
        assert!(out.contains("inside.txt"), "directory listing shown: {out}");
    }

    /// ダイアログのボタンの枠が、字数ではなく描いた桁数の幅になることを確かめる。`[ コピー ]` は7字で10桁である。
    /// 字数で作ると、`[ コピ` で切れて表示され、ボタンの右側を押しても動作しない。
    #[test]
    fn a_popup_button_is_as_wide_as_it_is_drawn() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.lang = Lang::Ja;
        app.open_popup(Popup::Notice { lines: vec!["ためし".into()] });
        let _ = render_buf(&mut app, 100, 30);
        // 画面の文字ではなく、押せる範囲を決める枠の幅を測る。
        // 画面から読んだ文字には全角の字の後ろに空白が入り、`[ コピー ]` と一致しないためである。
        let widths: Vec<u16> = app.popup_zones.iter().map(|z| z.rect.width).collect();
        // `[ コピー ]` と `[ 閉じる ]` は、どちらも7字で10桁である。
        assert_eq!(widths, vec![10, 10], "字数(7)ではなく桁数(10)で測ること");
    }

    #[test]
    fn menu_label_splits_name_and_hint() {
        use crate::render::menu_label_parts;
        assert_eq!(menu_label_parts("Bulk rename…  (:brename)"), ("Bulk rename…", "(:brename)"));
        assert_eq!(menu_label_parts("Copy"), ("Copy", ""));
        assert_eq!(menu_label_parts("AI - crmaine ▸"), ("AI - crmaine ▸", ""));
    }

    #[test]
    fn shift_enter_reveals_the_viewed_file_in_the_pane() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub").join("deep.txt"), "content\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        // ファイルを開き、Shift+Enter でビューアのメニューを出して、ファイルの場所を表示する項目を選ぶ。
        app.open_viewer_at(&d.path().join("sub").join("deep.txt"), "deep.txt", 0);
        let _ = render(&mut app, 100, 30);
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::SHIFT)).unwrap();
        let at = match &app.popup {
            Popup::ContextMenu { items, .. } => items
                .iter()
                .position(|i| matches!(i, MenuItem::RevealInPane))
                .expect("the menu offers it"),
            other => panic!("expected the viewer's menu, got {other:?}"),
        };
        if let Popup::ContextMenu { cursor, .. } = &mut app.popup {
            *cursor = at;
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::None), "viewer closed");
        let pane = app.active_pane().unwrap();
        assert!(pane.cwd.ends_with("sub"), "pane moved into the file's dir: {:?}", pane.cwd);
        assert_eq!(pane.selected().map(|e| e.name.as_str()), Some("deep.txt"));
    }

/// 多くのファイルを表示したときの、1回の描画の時間を測る。合否は判定せず、描画の処理を変える前後で比べる。
/// `cargo test --release -p cian-tui -- --ignored frame_cost --nocapture` で実行する。
mod frame_cost {
    use super::*;

    #[test]
    #[ignore = "a measurement, not a test"]
    fn a_full_pane_of_files() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..2000 {
            std::fs::write(d.path().join(format!("file_{i:04}.txt")), b"x").unwrap();
        }
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        // 最初の描画で作るものがあるため、測る前に描いておく。
        for _ in 0..20 {
            let _ = render(&mut app, 200, 60);
        }
        // 平均ではなく最小の時間を使う。ほかの処理は時間を増やすだけのため、最小の値が実際の負荷に最も近い。
        let cost = |app: &mut App, w: u16, h: u16| {
            let mut best = std::time::Duration::MAX;
            for _ in 0..30 {
                let t = std::time::Instant::now();
                for _ in 0..10 {
                    let _ = render(app, w, h);
                }
                best = best.min(t.elapsed() / 10);
            }
            best
        };
        // 高さを2通りで測り、描画の固定の時間と、一覧の1行ごとの時間を分ける。
        let tall = cost(&mut app, 200, 60);
        let short = cost(&mut app, 200, 14);
        eprintln!("frame_cost: {tall:?} per frame, 200x60, two panes of 2000 files");
        eprintln!("frame_cost: {short:?} per frame, 200x14 (same panes, 46 fewer rows each)");
        app.preview_on = false;
        let tall_np = cost(&mut app, 200, 60);
        eprintln!("frame_cost: {tall_np:?} 200x60 with no preview panel");

        // 同じ大きさの画面で、ファイルがほとんど無い場合を測る。差が、一覧の行にかかる時間である。
        let e = tempfile::tempdir().unwrap();
        for i in 0..3 {
            std::fs::write(e.path().join(format!("f{i}.txt")), b"x").unwrap();
        }
        let q = e.path().to_path_buf();
        let mut empty = App::new(q.clone(), q, en_config()).unwrap();
        empty.preview_on = false;
        for _ in 0..20 {
            let _ = render(&mut empty, 200, 60);
        }
        let bare = cost(&mut empty, 200, 60);
        eprintln!("frame_cost: {bare:?} 200x60 with three files (no preview)");
    }
}

/// 処理中の印が、時間とともに変わり、点字の字（U+2800 から）を使わないことを確かめる。
/// 日本語の Nerd Font には点字の字が無く、使うと同じ代わりの字が続いて、止まって見える。
mod the_spinner_turns {
    use crate::render::spinner_frame;

    #[test]
    fn a_full_turn_shows_every_frame_in_order() {
        let seen: Vec<&str> = (0..8).map(|i| spinner_frame(i * 120)).collect();
        assert_eq!(seen[0], seen[4], "it comes back round");
        assert_eq!(seen[..4].iter().collect::<std::collections::HashSet<_>>().len(), 4);
    }

    #[test]
    fn nothing_it_draws_is_braille() {
        for ms in [0u128, 120, 240, 360, 480, 1_000, 5_432] {
            for c in spinner_frame(ms).chars() {
                assert!(
                    !('\u{2800}'..='\u{28FF}').contains(&c),
                    "{c:?} is braille, which the window's font does not have",
                );
            }
        }
    }
}

/// cian が描く字が、使うフォントに含まれることを確かめる。フォントに無い字は空白に見え、不具合と区別できない。
/// 試験を実行する機械にフォントが無い場合もあるため、フォントではなくソースの字を調べる。
mod the_window_can_draw_what_cian_writes {
    /// HackGen Console NF などの Nerd Font に無い字である。代わりに § ↑ ↓ ▣ ⇦ ↻ ◈ ◆ を使う。
    const ABSENT: &[char] = &['⚙', '👍', '👎', '📎', '⌫', '⏳', '✦', '🔑'];

    #[test]
    fn no_glyph_the_font_lacks_reaches_the_screen() {
        let mut bad = Vec::new();
        for path in super::screen_sources() {
            for (n, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
                // コメントは画面に描かないため、調べない。
                if line.trim_start().starts_with("//") {
                    continue;
                }
                for c in line.chars() {
                    let missing = ABSENT.contains(&c)
                        || ('\u{2800}'..='\u{28FF}').contains(&c) // 点字
                        || c >= '\u{1F000}'; // 絵文字
                    if missing {
                        let name = path.file_name().unwrap().to_string_lossy().into_owned();
                        bad.push(format!("{name}:{} draws {c:?}", n + 1));
                    }
                }
            }
        }
        assert!(bad.is_empty(), "the window's font cannot draw these:\n{}", bad.join("\n"));
    }
}

/// 一覧のスクロールの位置を示すバーの試験である。
/// バーが無いと、一覧のどのあたりを見ているかが利用者に分からない。
mod the_desktop_views_show_where_they_are {
    use super::*;

    /// 1画面に収まらない数のファイル名を作る。
    fn plenty() -> Vec<String> {
        (0..200).map(|i| format!("file{i:03}.txt")).collect()
    }

    /// 描いた画面のすべての字を、1つの文字列にして返す。
    fn painted(app: &mut App, w: u16, h: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| buf[(x, y)].symbol().to_string())
            .collect()
    }

    /// 一覧のバーが、枠線と同じ1桁の幅で描かれることを確かめる。
    #[test]
    fn the_classic_bar_is_still_the_border_it_is_drawn_on() {
        let names = plenty();
        let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
        let (_d, mut app) = app_with(&refs);
        let _ = painted(&mut app, 140, 40);
        let bar = app.scroll_tracks.first().copied().expect("a track");
        assert_eq!(bar.rect.width, 1);
    }

}

/// 画面の言語を切り替えると、メニューと説明書の言語も切り替わることを確かめる。
/// メニューは `menu_lang` を読むため、`lang` だけを変えると、メニューが前の言語のまま残る。
mod switching_language_switches_the_menu {
    use super::*;

    /// メニューの文字を、空白を除いた1つの文字列で返す。
    /// 全角の字は2セルを使い、画面から読むと字の間に空白が入るためである。
    fn menu_says(app: &mut App) -> String {
        app.open_context_menu(5, 5);
        let text: String =
            render(app, 140, 40).join("").chars().filter(|c| !c.is_whitespace()).collect();
        app.popup = Popup::None;
        text
    }

    #[test]
    fn the_menu_follows_the_switch() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "ja");
        assert!(menu_says(&mut app).contains("cianを終了"), "Japanese to begin with");
        app.run_menu_item(MenuItem::Lang).unwrap();
        let english = menu_says(&mut app);
        assert!(english.contains("Quitcian"), "and English after: {english:.400}");
        assert!(!english.contains("終了"), "with nothing left behind");
    }

    #[test]
    fn and_so_does_the_manual() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "ja");
        app.run_menu_item(MenuItem::Lang).unwrap();
        app.open_manual();
        let text: String =
            render(&mut app, 140, 40).join("").chars().filter(|c| !c.is_whitespace()).collect();
        assert!(!text.contains("移動"), "the manual came with it: {text:.400}");
    }

    #[test]
    fn a_language_named_in_init_lua_keeps_its_menu() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "en");
        // `cian.set_option("menu_lang", "ja")` を設定した状態にする。
        app.menu_lang = Lang::Ja;
        app.menu_lang_pinned = true;
        app.run_menu_item(MenuItem::Lang).unwrap();
        assert_eq!(app.lang, Lang::Ja, "the interface switched");
        assert_eq!(app.menu_lang, Lang::Ja, "and the menu stayed where init.lua put it");
    }
}

/// 空白の無い長い語があっても、メッセージの続きが表示されることを確かめる。空白だけで折り返すと、
/// 長い語の後ろのパスや断られた理由が画面から消える。高さの計算と描画は、同じ位置で折り返す必要がある。
#[test]
fn a_notice_with_one_very_long_word_still_shows_the_rest() {
    let (_d, mut app) = app_with(&["a.txt"]);
    let long = "x".repeat(300);
    app.popup = Popup::Notice {
        lines: vec![format!("touch /tmp/{long}"), "File name too long (os error 63)".into()],
    };
    let screen = render(&mut app, 100, 30).join("\n");
    assert!(screen.contains("File name too long"), "理由が出ていない:\n{screen}");
    assert!(screen.contains("touch /tmp/"), "実行しようとした操作が出ていない:\n{screen}");
    // 長い語も折り返して表示する。
    assert!(screen.contains("xxxxxxxxxx"), "折り返した長い語が出ていない:\n{screen}");
}
