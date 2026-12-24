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
        // 読み込みで使う Lua の処理で、保存した内容を読み戻せることを調べる。
        let back = cian_lua::shortcuts::parse(&text).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].name, "home");

        // 古い YAML と TOML のファイルも読めることを調べる。読めないと、移行のときに登録した項目が失われる。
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
        // カーソルをファイルに置く（0 番は `..` の場合がある）。
        {
            let p = app.active_pane_mut().unwrap();
            p.cursor = p.entries.iter().position(|e| e.name == "note.txt").unwrap();
        }
        // ファイルの上での `:edit` は、開くファイルを予約する。エディタは主ループが起動する。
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

        // F3 のビューアの `:edit` では、編集の後にビューアを開き直すことも予約する。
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

    /// `/` を2回押すと、下のフォルダも含めたファイル検索が開くことを確かめる。1回では今の一覧を絞り込む。
    /// `/` はファイル名に使えない文字のため、絞り込みの先頭の `/` を検索の開始に割り当てている。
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
        // ファイルの一覧は別スレッドから届くため、主ループと同じ方法で受け取る。
        drain_file_scan(&mut app);
        let Popup::Palette { items, .. } = &app.popup else {
            panic!("the finder closed, got {:?}", app.popup)
        };
        assert!(
            items.iter().any(|i| i.label.contains("deep.txt")),
            "and it reaches below this directory: {:?}",
            items.iter().map(|i| &i.label).collect::<Vec<_>>(),
        );

        // 絞り込みの文字の後に入力した `/` は、文字として扱う。検索を開くのは先頭の `/` だけである。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.handle_key(key('/')).unwrap();
        app.handle_key(key('t')).unwrap();
        app.handle_key(key('/')).unwrap();
        assert_eq!(app.mode, Mode::Filter, "still filtering");
        assert_eq!(app.filter_buffer, "t/", "the slash went into the query");
    }

    /// Ctrl+Shift+P でパレットが、Ctrl+P でファイル検索が開くことを確かめる。
    /// Shift と小文字の p を送る端末でも区別しないと、パレットのキーでファイル検索が開く。
    #[test]
    fn the_palette_and_the_finder_do_not_take_each_others_key() {
        let ctrl_shift = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL | KeyModifiers::SHIFT);

        // 大文字の P を送る端末の場合。
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(ctrl_shift('P')).unwrap();
        assert!(
            matches!(&app.popup, Popup::Palette { kind: PaletteKind::Commands, .. }),
            "Ctrl+Shift+P is the palette, got {:?}",
            app.popup,
        );

        // 小文字の p と Shift を送る端末の場合も、同じパレットが開く。
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(ctrl_shift('p')).unwrap();
        assert!(
            matches!(&app.popup, Popup::Palette { kind: PaletteKind::Commands, .. }),
            "the other spelling too, got {:?}",
            app.popup,
        );

        // Shift の無い Ctrl+P では、ファイル検索が開く。
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL)).unwrap();
        assert!(
            matches!(&app.popup, Popup::Palette { kind: PaletteKind::File, .. }),
            "Ctrl+P is the finder, got {:?}",
            app.popup,
        );

        // Ctrl+, でもパレットが開く。
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(KeyEvent::new(KeyCode::Char(','), KeyModifiers::CONTROL)).unwrap();
        assert!(matches!(&app.popup, Popup::Palette { kind: PaletteKind::Commands, .. }));
    }

    /// `:each` が、シェルに解釈される文字を含むファイル名を飛ばすことを確かめる。
    /// 二重引用符の中でも `$` とバッククォートは展開されるため、飛ばさないとファイル名の中の命令が実行される。
    #[test]
    fn each_will_not_let_a_filename_become_a_command() {
        use std::path::PathBuf;
        let p = |s: &str| PathBuf::from(s);

        // シェルへ渡してはいけない形の名前である。
        for bad in ["$(id).txt", "`whoami`.txt", "say \"hi\".txt", "two\nlines.txt"] {
            let (lines, skipped) = crate::actions::each_lines("echo {}", &[p(bad)]);
            assert!(lines.is_empty(), "{bad:?} was let through as {lines:?}");
            assert_eq!(skipped, 1, "and counted as skipped");
        }

        // 逆斜線は許可する。Windows のパスの区切りであり、上の4つの文字を除けば危険な文字を作れない。
        let (lines, skipped) = crate::actions::each_lines("echo {}", &[p(r"C:\Users\a.txt")]);
        assert_eq!(skipped, 0, "a Windows path is usable");
        assert_eq!(lines, vec![r#"echo "C:\Users\a.txt""#.to_string()]);

        // 普通のファイル名では、`{}` をパスに置き換え、`{}` が無ければ末尾にパスを付ける。
        let (lines, _) = crate::actions::each_lines("wc -l {}", &[p("/tmp/a b.txt")]);
        assert_eq!(lines, vec![r#"wc -l "/tmp/a b.txt""#.to_string()], "spaces are quoted");
        let (lines, _) = crate::actions::each_lines("file", &[p("/tmp/x.txt")]);
        assert_eq!(lines, vec![r#"file "/tmp/x.txt""#.to_string()], "appended with no placeholder");

        // 使える名前と使えない名前が混ざる場合は、使える分だけを実行し、飛ばした数を数える。
        let (lines, skipped) =
            crate::actions::each_lines("echo {}", &[p("/tmp/ok.txt"), p("/tmp/$(id).txt")]);
        assert_eq!(lines.len(), 1);
        assert_eq!(skipped, 1);
    }

    /// `:queue` の `x` が、カーソルの行の操作を取り消すことを確かめる。行 n は待ち行列の n-1 番目である。
    /// 行がずれると別のコピーが取り消される。実行中の操作が無い 0 行目では、理由を表示する。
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

        // 実行中の操作が無い 0 行目では、何も取り消さずに理由を表示する。
        app.handle_key(key('x')).unwrap();
        assert_eq!(app.op_queue.len(), 2, "nothing was removed");
        let said = app.message.clone().unwrap_or_default();
        assert!(!said.is_empty(), "and it said why: {said:?}");

        // 1 行目は、最初の待っている操作である。
        app.handle_key(key('j')).unwrap();
        app.handle_key(key('x')).unwrap();
        assert_eq!(app.op_queue.len(), 1, "one left");
        assert_eq!(app.op_queue[0].label, "second", "the right one went");

        // カーソルは最後の行より先へ進まない。
        for _ in 0..5 {
            app.handle_key(key('j')).unwrap();
        }
        assert!(matches!(app.popup, Popup::OpQueue { cursor: 1 }), "clamped: {:?}", app.popup);
    }

    /// クラウドの設定は、プロセス全体で1つの変数にある。設定を変える試験と、設定で結果が変わる試験は、
    /// 先に `CLOUD_LOCK` を取る。取らないと、並行して走る試験が設定を変え、結果が変わる。
    pub(super) static CLOUD_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// トグルの全部の項目が、切り替えの結果をメッセージに出すことを確かめる。
    /// 出さないと、切り替えを断られた場合に、キーが反応しないのと区別できない。
    #[test]
    fn every_switch_says_what_it_did() {
        let _g = CLOUD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (_d, mut app) = app_with(&["a.txt"]);
        // クラウドの設定はプロセス全体で共用するため、終わりに元の値へ戻す。
        let cloud_was = cian_core::cloud::include();
        let rows = app.toggle_rows();
        for (i, (id, label, ..)) in rows.iter().enumerate() {
            // 言語の項目は、項目の名前も含めて表示が全部変わるため、別の試験で調べる。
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

    /// `:` の入力と `/` の絞り込みの最中に、`?` を文字として入力できることを確かめる。
    /// キーとして扱うと、入力の途中でマニュアルが開き、`?` を含む文字を入力できない。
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

        // 絞り込みでも同じである。
        app.start_filter();
        assert_eq!(app.mode, Mode::Filter);
        for c in "a??.txt".chars() {
            app.handle_key(key(c)).unwrap();
        }
        assert_eq!(app.mode, Mode::Filter, "still filtering");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // 入力中でなければ、`?` でマニュアルが開く。
        app.handle_key(key('?')).unwrap();
        assert!(!matches!(app.popup, Popup::None), "? opened the manual from normal mode");
    }

    /// `f` の検索の欄が、Ctrl と組み合わせたキーを文字として入力しないことを確かめる。
    /// 入力すると、Ctrl+V で検索の文字に v が混ざる。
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

    /// IME が有効なときの全角の記号を、キー操作では半角とみなし、文字の入力では変えないことを確かめる。
    /// 変えないと `：` で入力欄が開かず、文字まで変えると、Windows で使えない `:` がファイル名に入る。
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

        // ペインでは、`：` でコマンドの入力欄が開く。
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(key('：')).unwrap();
        assert_eq!(app.mode, Mode::Command, "the colon key opened the command line");
        // 入力欄に入力した `：` は文字のため、全角のまま残す。
        app.handle_key(key('：')).unwrap();
        assert_eq!(app.command_buffer, "：", "typed text keeps its full-width form");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // コマンドの名前は半角だけのため、全角で入力しても実行できる。
        app.command_buffer = "ｍａｎ".into();
        app.run_command();
        assert!(matches!(app.popup, Popup::Manual { .. }), "ｍａｎ ran :man");
        app.popup = Popup::None;

        // 名前の変更では、入力した文字を全部そのまま使う。
        // 全角のコロンを半角に変えると別の名前になり、Windows では使えない名前になる。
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

    /// AI が提案したコマンドを、`r` で直しを頼めることを確かめる。
    /// 実行と中止だけでは、少し違うだけの提案でも、最初から頼み直すことになる。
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
        // 直しの内容が空の場合は、AI に送らず、元のコマンドの確認に戻る。
        app.handle_key(code(KeyCode::Enter)).unwrap();
        match &app.popup {
            Popup::AiShellConfirm { command, .. } => assert_eq!(command, "rm -rf /tmp/logs"),
            other => panic!("an empty note should restore the command, got {other:?}"),
        }
    }

    /// ブックマークを保存できない場合に、削除でもエラーを表示することを確かめる。
    /// 表示しないと、画面では消えた項目が、次の起動で理由も分からず元に戻る。
    #[test]
    fn a_bookmark_that_cannot_be_saved_says_so() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // 書き込めないパスを作る。フォルダの位置にファイルを置く。
        let blocked = app.active_pane().unwrap().cwd.join("a.txt").join("shortcuts.lua");
        app.shortcuts.path = blocked;
        app.shortcuts.entries = vec![
            Shortcut { name: "one".into(), target: Some("/tmp".into()), children: None },
            Shortcut { name: "two".into(), target: Some("/tmp".into()), children: None },
        ];

        // 1番目を削除する。
        app.popup = Popup::Shortcuts {
            entries: app.shortcuts.entries.clone(),
            cursor: 0,
            path: vec![],
        };
        // `d` は先に確認を出す（`shortcut_delete_asks` を参照）。保存に失敗するのは、`y` を押した後である。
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

    /// Ctrl+G と Ctrl+F が、同じ全文検索の入力欄を開くことを確かめる。
    /// Ctrl+G はサクラエディタと同じキーである。片方が動かないと、慣れたキーで検索を開けない。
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

    /// 全部の配色を読み込めて、ダイアログの背景の明暗がページの背景と揃うことを確かめる。
    /// 揃わないと、明るいテーマで暗いメニューが開く。
    #[test]
    fn every_preset_resolves_and_its_dialogs_match_its_page() {
        use crate::theme::{theme_preset, THEME_NAMES};
        let lum = |c: Color| match c {
            Color::Rgb(r, g, b) => (299 * r as i32 + 587 * g as i32 + 114 * b as i32) / 1000,
            _ => -1,
        };
        for name in THEME_NAMES {
            let t = theme_preset(name).unwrap_or_else(|| panic!("{name} does not resolve"));
            let Some(base) = t.base_bg else { continue }; // `default` は端末の背景を使う
            let (page, dialog) = (lum(base), lum(t.popup_bg));
            assert!(
                (page > 140) == (dialog > 140),
                "{name}: a {} page with a {} dialog",
                if page > 140 { "light" } else { "dark" },
                if dialog > 140 { "light" } else { "dark" },
            );
        }
        // 名前を指定された配色が、一覧に含まれることを調べる。
        for name in ["monokai-pro", "ayu-dark", "ayu-light", "bluloco-light", "bearded", "nord"] {
            assert!(THEME_NAMES.contains(&name), "{name} is in the gallery");
            assert!(theme_preset(name).is_some(), "{name} resolves");
        }
    }

    /// キー割り当てに Ctrl や Alt などの修飾キーを書けることを確かめる。
    /// 書けないと、端末が Ctrl のキーを先に使う場合に、別のキーへ割り当て直せない。
    #[test]
    fn a_keymap_entry_can_carry_a_modifier() {
        use crate::theme::parse_key_spec;
        assert_eq!(parse_key_spec("x"), Some(('x', KeyModifiers::NONE)));
        assert_eq!(parse_key_spec("alt+g"), Some(('g', KeyModifiers::ALT)));
        assert_eq!(parse_key_spec("ctrl+f"), Some(('f', KeyModifiers::CONTROL)));
        assert_eq!(parse_key_spec(" Option+G "), Some(('G', KeyModifiers::ALT)));
        // Shift は大文字に置き換える。Shift を通知するかは端末ごとに違い、大文字だけで区別できるためである。
        assert_eq!(parse_key_spec("shift+s"), Some(('S', KeyModifiers::NONE)));
        for bad in ["", "alt+", "hyper+g", "alt+gg", "+"] {
            assert!(parse_key_spec(bad).is_none(), "{bad:?} should be refused");
        }

        // 割り当てたキーで、実際に操作が動く。
        let (_d, mut app) = app_with_keymaps(&["a.txt"], vec![("alt+g", "grep_recursive".into())]);
        app.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::ALT)).unwrap();
        assert!(
            matches!(&app.popup, Popup::TextInput { kind: InputKind::GrepRecursive, .. }),
            "Alt+g opened the grep prompt, got {:?}",
            app.popup,
        );
        // 修飾キーの無い `g` の動作は変わらない。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.handle_key(key('g')).unwrap();
        assert!(!matches!(&app.popup, Popup::TextInput { kind: InputKind::GrepRecursive, .. }));
    }

    /// `b` で進み具合の表示を隠すと、操作の実行中でもキーで画面を操作できることを確かめる。
    #[test]
    fn the_progress_popup_can_be_backgrounded() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt"]);
        app.start_op("copying", move |_ctl| {
            std::thread::sleep(Duration::from_millis(150));
            OpReport { ok: 1, ..Default::default() }
        });
        // 進み具合の表示が出ている間は、ほかのキーは働かない。
        let before = app.active_pane().unwrap().cursor;
        app.handle_key(key('j')).unwrap();
        assert_eq!(app.active_pane().unwrap().cursor, before, "modal while the bar shows");
        // `b` で隠すと、同じキーでカーソルが動く。
        app.handle_key(key('b')).unwrap();
        assert!(app.op_bar_hidden);
        app.handle_key(key('j')).unwrap();
        assert_ne!(app.active_pane().unwrap().cursor, before, "keyboard is live again");
        drain_op_job(&mut app);
        assert!(!app.op_bar_hidden, "reset once the queue drains");
    }

    /// 操作が終わった直後のキー入力が、無視されないことを確かめる。`handle_key` が先に結果を受け取る。
    /// 受け取らないと実行中とみなされ、続けてコピーするときにキーを2回押すことになる。
    #[test]
    fn a_key_right_after_an_op_finishes_is_not_swallowed() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // 短い操作を始め、終わっても結果を受け取らずに置く。主ループが入力を待っている間と同じ状態である。
        app.start_op("copying", |_ctl| cian_core::ops::OpReport::default());
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(app.op_job.is_some(), "job still flagged in-flight (unpolled)");

        // 次のキーは無視されない。`c` でコピーの確認が開き、終わった操作の結果も受け取る。
        app.handle_key(key('c')).unwrap();
        assert!(app.op_job.is_none(), "the finished op was landed, not left blocking");
        assert!(
            matches!(app.popup, Popup::ConfirmTransfer { .. }),
            "the copy key was handled: {:?}",
            app.popup
        );
    }

    /// `:count` が、印を付けた項目のうち対象の拡張子だけを数え、件数とステップ数を表示することを確かめる。
    #[test]
    fn count_reports_files_and_steps() {
        let (d, mut app) = app_with(&[]);
        std::fs::write(d.path().join("a.rs"), "fn main() {}\n\n// note\nlet x = 1;\n").unwrap();
        std::fs::write(d.path().join("b.rs"), "let y = 2;\n").unwrap();
        std::fs::write(d.path().join("unmarked.rs"), "let z = 3;\n").unwrap();
        std::fs::write(d.path().join("skip.txt"), "not counted\n").unwrap();
        app.count_opts = cian_core::count::Options {
            extensions: vec!["rs".into()],
            ..Default::default()
        };
        // `unmarked.rs` のほかに印を付ける。`:count` は、印の無い項目と対象外の拡張子を数えない。
        app.reload_both();
        {
            let p = app.active_pane_mut().unwrap();
            for i in 0..p.entries.len() {
                if p.entries[i].name != "unmarked.rs" {
                    p.toggle_mark_at(i);
                }
            }
        }
        app.start_count();
        assert!(app.count_job.is_some(), "count started on a worker");

        // 集計が終わるのを待ち、結果を画面に出す。
        for _ in 0..200 {
            if app.poll_count() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        match &app.popup {
            Popup::Notice { lines } => {
                // 行の最初の語が見出しで、最後の語が数である。
                let value = |label: &str| {
                    lines
                        .iter()
                        .map(|l| l.split_whitespace().collect::<Vec<_>>())
                        .find(|w| w.first() == Some(&label))
                        .and_then(|w| w.last().map(|n| n.to_string()))
                        .unwrap_or_default()
                };
                let shown = ["files", "lines", "blank", "comment", "STEPS"].map(value);
                assert_eq!(shown, ["2", "5", "1", "1", "3"], "{lines:?}");
            }
            _ => panic!("no count notice: {:?}", app.popup),
        }
    }

    /// コマンドから開いた報告は、Esc で閉じて元の画面に戻ることを確かめる。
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

    /// 重複ファイルの検索から削除の確認までを通し、組の中の1つを残して選ばれることを確かめる。
    /// 全部が選ばれると、利用者は同じ内容のファイルをすべて削除してしまう。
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
        // 同じ内容の2つが1組になり、片方だけが選ばれる。
        assert_eq!(items.len(), 2, "the duplicate pair (unique.txt omitted)");
        assert_eq!(items.iter().filter(|i| i.selected).count(), 1, "keep one, check the other");
        assert_eq!(items.iter().filter(|i| i.keeper).count(), 1);

        // 確定すると、選んだ項目が削除の確認へ渡る。
        app.handle_key(code(KeyCode::Enter)).unwrap();
        match &app.popup {
            Popup::ConfirmDelete { targets } => assert_eq!(targets.len(), 1),
            other => panic!("expected delete confirm, got {:?}", other),
        }
    }

    /// `:` のコマンドの名前を、名前で処理を分ける行だけから集める。
    /// 名前の分岐は字下げが12桁にそろう。深い分岐はコマンドの引数のため、集めない。
    fn command_names_in_source() -> std::collections::HashSet<String> {
        let between = |src: &'static str, from: &str, to: &str| -> &'static str {
            let at = src.find(from).unwrap_or_else(|| panic!("{from} is not in the source"));
            let end = src[at..].find(to).unwrap_or_else(|| panic!("{to} is not in the source"));
            &src[at..at + end]
        };
        // 1つ目は一覧の `:` の処理、2つ目はビューアの `:` の処理である。
        let listing = between(include_str!("../commands.rs"), "fn run_app_verb", "fn seed_prompt");
        let viewer =
            between(include_str!("../viewer/textops.rs"), "fn run_substitute", "fn substitute_in_viewer");

        let mut known = std::collections::HashSet::new();
        for line in listing.lines().chain(viewer.lines()) {
            let code = line.trim_start();
            let arm = line.len() - code.len() == 12
                && ["\"", "| \"", "Some(\""].iter().any(|p| code.starts_with(p));
            let test = code.starts_with("if matches!(cmd, \"") || code.starts_with("if cmd == \"");
            if !arm && !test {
                continue;
            }
            // `=>` より前を引用符で区切ると、奇数番目が引用符の中の語である。
            let names = code.split("=>").next().unwrap_or("");
            known.extend(names.split('"').skip(1).step_by(2).map(str::to_string));
        }
        known
    }

    /// 文の中から `:名前` を取り出す。英語と日本語のどちらの文にも使う。
    fn named_commands(text: &str) -> Vec<String> {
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
                // `:` だけの場合と `http:` は、コマンドの名前として扱わない。点だけの場合も除く。
                // `:.!date` の点は vi で今の行を表す範囲のためである。`:tar.gz` のような名前の中の点は残す。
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
    }

    /// 全体とビューアのマニュアル・パレット・README にある `:コマンド` が、全部実在することを確かめる。
    /// 無い名前が載っていると、利用者には「unknown command」と表示される。名前は処理のソースから集める。
    #[test]
    fn the_manual_never_names_a_command_that_does_not_exist() {
        let known = command_names_in_source();
        // 名前を取りこぼすと誤って失敗し、コマンドではない語を集めると誤って成功する。両方を先に調べる。
        assert!(known.len() > 150, "only {} commands were read from the source", known.len());
        assert!(!known.contains("on") && !known.contains("error"), "an argument was read as a command");

        let mut missing: Vec<String> = Vec::new();
        for lang in [Lang::En, Lang::Ja] {
            let mut lines = crate::manual_lines(&HashMap::new(), lang);
            lines.extend(crate::manual::viewer_manual_lines(lang));
            for name in lines.iter().flat_map(|l| named_commands(l)) {
                if !known.contains(&name) {
                    missing.push(format!("manual ({lang:?}): :{name}"));
                }
            }
        }
        for (verb, _, _) in crate::palette::command_list() {
            if !known.contains(*verb) {
                missing.push(format!("palette: :{verb}"));
            }
        }
        // README も調べる。利用者が最初に読む文書であり、無いコマンドが載っていても、ほかの試験では検出できない。
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .and_then(|p| p.parent())
            .expect("the workspace root");
        for doc in ["README.md", "README.ja.md"] {
            let text = std::fs::read_to_string(root.join(doc)).expect("a readme");
            for name in named_commands(&text) {
                // `:s/…`・`:g/…`・`:v/…` は、名前ではなく書式で処理されるため除く。
                // `:cq` は利用者が vim に入力するコマンドで、cian は終了コードだけを受け取るため除く。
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

    /// マニュアルの長い項目が、途中で切れずに折り返されることを確かめる。
    /// 切れると、利用者はキーの説明の終わりを読めない。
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
                // 折り返した行をつなぐと、元の項目に戻る。字下げの幅は `column_gap` で求める。
                // 続きの行が空白で始まる場合があり、空白を数えると幅を誤る。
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

    /// ファイル検索が、フォルダを調べ終わる前に開くことを確かめる。一覧は後から増える。
    /// 調べ終わるまで待つと、深いフォルダやネットワークのドライブで画面が止まる。
    #[test]
    fn the_file_finder_opens_before_it_has_looked() {
        let (d, mut app) = app_with(&["a.txt"]);
        let deep = d.path().join("one/two/three");
        std::fs::create_dir_all(&deep).unwrap();
        for i in 0..40 {
            std::fs::write(deep.join(format!("f{i}.txt")), b"").unwrap();
        }
        app.start_file_finder();
        // 調べている途中で、検索の画面はすでに開いている。
        assert!(
            matches!(app.popup, Popup::Palette { kind: PaletteKind::File, .. }),
            "the picker is up before the tree has been read"
        );
        assert!(app.file_scan.is_some(), "and the walk is in flight");
        // フォルダの項目はまだ届いていない。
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

    /// 検索の画面を閉じると、フォルダを調べる処理も止まることを確かめる。
    /// 止まらないと、結果を使わないのにネットワークのドライブを最後まで読む。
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

    /// 項目が後から増えても、カーソルが同じ項目に残ることを確かめる。
    /// 残らないと、選んだ項目が動き、利用者は別のファイルを開いてしまう。
    #[test]
    fn arriving_rows_do_not_move_the_cursor() {
        let (d, mut app) = app_with(&["a.txt"]);
        for i in 0..40 {
            std::fs::write(d.path().join(format!("xlog{i}.txt")), b"").unwrap();
        }
        app.start_file_finder();
        drain_file_scan(&mut app);
        // 「log」で絞り込み、カーソルを先頭ではない行に置く。
        for c in "log".chars() {
            app.handle_key(key(c)).unwrap();
        }
        for _ in 0..3 {
            app.handle_key(code(KeyCode::Down)).unwrap();
        }
        let rows = |app: &App| match &app.popup {
            Popup::Palette { items, shown, cursor, .. } => {
                (shown.iter().map(|&i| items[i].label.clone()).collect::<Vec<_>>(), *cursor)
            }
            other => panic!("no picker: {other:?}"),
        };
        let (before, at) = rows(&app);
        assert_eq!((before.len(), at), (40, 3), "enough rows to move within");

        // 先頭が「log」の名前は、途中に「log」がある名前より前に並ぶ。
        let more = tempfile::tempdir().unwrap();
        std::fs::write(more.path().join("log.txt"), b"").unwrap();
        app.start_file_scan_for_test(more.path().to_path_buf(), 100);
        drain_file_scan(&mut app);
        let (after, now) = rows(&app);
        assert_eq!(after.first().map(String::as_str), Some("log.txt"), "the new row went in above");
        assert_eq!(after.get(now), before.get(at), "still on the same row");
    }

    /// ファイル検索を閉じてすぐ `:recent` を開いても、検索の結果が混ざらないことを確かめる。
    /// 同じ種類の画面のため、前の検索が続いていると、開いたことの無いファイルが履歴に並ぶ。
    #[test]
    fn a_leftover_walk_does_not_pour_into_the_recent_list() {
        let (d, mut app) = app_with(&["a.txt"]);
        for i in 0..60 {
            std::fs::write(d.path().join(format!("f{i}.txt")), b"").unwrap();
        }
        app.recent_files.push(d.path().join("a.txt"));
        app.start_file_finder();
        assert!(app.file_scan.is_some(), "a walk is out");
        // 結果を受け取る前に、検索を閉じて `:recent` を開く。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        app.start_recent_files();
        assert!(app.file_scan.is_none(), "the walk was called off by the new picker");
        for _ in 0..50 {
            app.poll_file_scan();
        }
        let Popup::Palette { items, .. } = &app.popup else { panic!("no picker") };
        assert_eq!(items.len(), 1, "only what was opened: {:?}", items.iter().map(|i| &i.label).collect::<Vec<_>>());
    }

    /// `:commit` で、入力したメッセージのままコミットできることを、AI の設定が無い状態で確かめる。
    /// できないと、AI の接続先に届かない環境で git にコミットできない。
    #[test]
    fn commit_writes_the_message_you_typed_without_asking_the_ai() {
        let Some((_d, dir)) = git_repo(&[]) else {
            eprintln!("no git; skipping");
            return;
        };
        std::fs::write(dir.join("a.txt"), "hello\n").unwrap();
        cian_core::git::stage(&dir, &[dir.join("a.txt")]).unwrap();

        // AI の設定は入れない。`config.ai` は None のままである。
        let mut app = App::new(dir.clone(), dir.clone(), en_config()).unwrap();
        app.start_commit();

        // 空の入力欄が、入力中の状態で開く。
        match &app.popup {
            Popup::CommitMessage { buffer, editing, drafted, .. } => {
                assert!(buffer.is_empty(), "入力欄が空ではない: {buffer:?}");
                assert!(*editing, "入力中の状態で開いていない");
                assert!(!*drafted, "AI の下書きとして扱っている");
            }
            other => panic!("コミットの入力欄が開いていない: {other:?}"),
        }

        for c in "add a.txt".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Esc)).unwrap(); // 編集終了
        app.handle_key(code(KeyCode::Enter)).unwrap(); // コミット

        assert!(matches!(app.popup, Popup::None), "コミットの後も入力欄が開いている: {:?}", app.popup);
        assert_eq!(cian_core::git::staged_diff(&dir).as_deref(), Some(""), "コミットの後もステージに変更が残っている");
        let log = std::process::Command::new("git").arg("-C").arg(&dir).args(["log", "-1", "--pretty=%s"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "add a.txt");
    }

    #[test]
    fn mark_command_marks_matching_entries() {
        let (_d, mut app) = app_with(&["a.rs", "b.rs", "c.txt", "readme.md"]);
        app.command_buffer = "mark *.rs".into();
        app.run_command();
        assert_eq!(app.active_pane().unwrap().mark_count(), 2, "two .rs marked");
        // 片方の種類の印を外す。
        app.command_buffer = "unmark *.rs".into();
        app.run_command();
        assert_eq!(app.active_pane().unwrap().mark_count(), 0);
    }

    /// 権限の不足によるコピーの失敗で、原因と、Windows ではバックアップの権限での再試行を案内することを確かめる。
    /// 管理者での起動を勧めても、共有フォルダのアクセス権に名前が無い利用者は、再び拒否される。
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
                ("x", "delete".into()), // 新しいキーに操作を割り当てる
                ("d", "none".into()),   // 既定のキーを無効にする
            ],
        );
        // `x` で削除の確認が開く。
        app.handle_key(key('x')).unwrap();
        assert!(matches!(app.popup, Popup::ConfirmDelete { .. }), "x deletes");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        // 無効にした `d` では、何も起きない。
        app.handle_key(key('d')).unwrap();
        assert!(matches!(app.popup, Popup::None), "d is unbound");
    }

    #[test]
    fn every_action_named_in_the_example_config_resolves() {
        // `examples/init.lua` の `set_keymap` が、実在する操作の名前だけを使うことを確かめる。
        // 無い名前があると、利用者が行をコピーしてもキーが動かない。
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/init.lua");
        let text = std::fs::read_to_string(path).expect("read examples/init.lua");
        let mut checked = 0;
        for line in text.lines() {
            // 割り当ての行だけを調べる。見出しにある書式の説明と、文の中の例は除く。
            let trimmed = line.trim_start_matches(['-', ' ']);
            if !trimmed.starts_with("cian.set_keymap(") {
                continue;
            }
            let Some(rest) = trimmed.split_once("set_keymap(").map(|(_, r)| r) else { continue };
            // 操作の名前は、行の2番目の引用符の中にある。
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
        // `reload_config` は全体のテーマも設定し直すため、テーマの試験と同時に動かないようにする。
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (_d, mut app) = app_with(&["a.rs"]);
        // 割り当てる前は、`x` は削除ではない。
        assert!(!app.keymap.contains_key(&('x', KeyModifiers::NONE)));
        // `x` を削除に割り当てた一時の設定を読み直すと、再起動しなくても動作が変わる。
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
        // 操作の名前 `sort` を解決でき、割り当てたキーで並べ替えの一覧が開くことを調べる。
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

    /// マニュアルに、`init.lua` で割り当てたキーも載ることを確かめる。載らないと、実際のキーと一覧が合わない。
    #[test]
    fn manual_lists_user_bound_keys() {
        let mut keymap = HashMap::new();
        keymap.insert(('x', KeyModifiers::NONE), Action::Delete);
        keymap.insert(('g', KeyModifiers::ALT), Action::GrepRecursive);
        let text = manual_lines(&keymap, Lang::En).join("\n");
        assert!(text.contains("d, x"), "user-bound key missing from manual:\n{}", text);
        assert!(text.contains("Alt+g"), "a modified binding is named in full:\n{}", text);
    }

    /// 画面の言語とマニュアルの言語が、設定の `lang` に従うことを確かめる。
    #[test]
    fn the_manual_follows_the_lang_setting() {
        let keymap = HashMap::new();
        let en = manual_lines(&keymap, Lang::En).join("\n");
        assert!(en.contains("key manual"), "English header");
        assert!(en.contains("delete (to trash)"), "English description present");
        let ja = manual_lines(&keymap, Lang::Ja).join("\n");
        assert!(ja.contains("キー一覧"), "Japanese header:\n{ja}");
        assert!(ja.contains("削除（ゴミ箱へ）"), "Japanese description present");

        // 設定の `lang` で、表示する言語が決まる。
        for (set, lang, header) in [("en", Lang::En, "key manual"), ("ja", Lang::Ja, "キー一覧")] {
            let (_d, mut app) = app_with_lang(&["a.rs"], set);
            assert_eq!(app.lang, lang, "lang={set}");
            app.open_manual();
            let Popup::Manual { lines, .. } = &app.popup else { panic!("no manual: {:?}", app.popup) };
            assert!(lines[0].contains(header), "lang={set} opened {:?}", lines[0]);
        }
    }

    #[test]
    fn the_menu_language_toggle_flips_the_interface() {
        let (_d, mut app) = app_with(&["a.txt"]);
        assert_eq!(app.lang, Lang::En, "starts English");
        app.run_menu_item(MenuItem::Lang).unwrap();
        assert_eq!(app.lang, Lang::Ja, "toggled to Japanese");
        // 項目の名前には、切り替えた後の言語を書く。
        assert_eq!(MenuItem::Lang.label(Lang::Ja), "Switch to English");
        assert_eq!(MenuItem::Lang.label(Lang::En), "日本語に切替");
        app.run_menu_item(MenuItem::Lang).unwrap();
        assert_eq!(app.lang, Lang::En, "toggled back to English");
    }

    /// Ctrl+C と Ctrl+X がファイルのクリップボードを使い、`c` が反対のペインへのコピーになることを確かめる。
    /// 取り違えると、貼り付けるつもりの操作で、反対のペインへのコピーが始まる。
    #[test]
    fn clipboard_keys_follow_windows_and_c_is_copy_to_other_pane() {
        let ctrl = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
        let (_l, _r, mut app) = app_two_dirs(&["a.txt"], &[]);
        app.focus(FocusedPane::Left);
        app.active_pane_mut().unwrap().cursor = 1; // a.txt（0 番は `..`）

        // Ctrl+C は、Windows と同じくファイルをクリップボードへコピーする。
        app.handle_key(ctrl('c')).unwrap();
        assert!(matches!(app.file_clip, Some(FileClipboard { op: ClipOp::Copy, .. })), "Ctrl+C copies");

        // Ctrl+X は、切り取りになる。
        app.handle_key(ctrl('x')).unwrap();
        assert!(matches!(app.file_clip, Some(FileClipboard { op: ClipOp::Cut, .. })), "Ctrl+X cuts");

        // `c` は反対のペインへのコピーで、クリップボードは使わない。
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
        // ファイルの場所とプロパティの項目の名前は OS で変わるため、空でないことだけを調べる。
        for it in [MenuItem::RevealInOs, MenuItem::PropertiesOs, MenuItem::OpenWithOs] {
            assert!(!it.label(Lang::En).is_empty());
            assert!(!it.label(Lang::Ja).is_empty());
        }
    }

    /// 右クリックのメニューの項目が、決まった順に並ぶことを確かめる。順が変わると、慣れた位置で別の項目を選ぶ。
    #[test]
    fn file_menu_zone_order_is_consistent() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        let pos = |m: MenuItem| items.iter().position(|i| *i == m).expect("item present");
        // ショートカットは、ファイル操作より上の起動の項目に並ぶ。
        assert!(pos(MenuItem::Shortcuts) < pos(MenuItem::Copy));
        // コピーと貼り付け、接続、見た目の順に並ぶ。
        assert!(pos(MenuItem::Copy) < pos(MenuItem::PasteHere));
        assert!(pos(MenuItem::PasteHere) < pos(MenuItem::Ssh));
        assert!(pos(MenuItem::Ssh) < pos(MenuItem::Background));
        // 見た目の項目は、背景、テーマ、言語の順に並ぶ。
        assert!(pos(MenuItem::Background) < pos(MenuItem::ThemePick));
        assert!(pos(MenuItem::ThemePick) < pos(MenuItem::Lang));
        // OS の項目は、最後の終了の項目の前に並ぶ。
        assert!(pos(MenuItem::Lang) < pos(MenuItem::OsMenu));
        assert!(pos(MenuItem::OsMenu) < pos(MenuItem::Quit));
    }

    /// 複数のファイルを送るとき、chmod を1つずつ尋ね、誤った値では同じファイルを尋ね直すことを確かめる。
    /// 誤った値で中止すると、入力し直すたびに送信を最初からやり直すことになる。空欄はサーバーの既定を使う。
    #[test]
    fn upload_chmod_is_per_file_and_reprompts_on_error() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // サーバーとの通信を省くため、3つのファイルの送信待ちを直接作る。
        app.scp_pending = Some(crate::ScpPending {
            target: cian_scp::Target {
                host: "h".into(),
                port: 22,
                user: "u".into(),
                password: "p".into(),
            key: None,
            key_pass: None,
            host_keys: Default::default(),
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

        // 1つ目は、値が正しければ2つ目へ進む。
        set_buf(&mut app, "755");
        app.finish_text_input().unwrap();
        assert_eq!(app.scp_upload_modes, vec![Some(0o755)]);
        assert!(matches!(app.popup, Popup::TextInput { kind: InputKind::UploadChmod { idx: 1, .. }, .. }));

        // 2つ目は、値が誤っていれば同じファイルを尋ね直し、送信待ちを残す。
        set_buf(&mut app, "zzz");
        app.finish_text_input().unwrap();
        assert!(app.message.as_deref().unwrap_or("").contains("invalid chmod"));
        assert_eq!(app.scp_upload_modes, vec![Some(0o755)], "no mode recorded for the bad entry");
        assert!(matches!(app.popup, Popup::TextInput { kind: InputKind::UploadChmod { idx: 1, .. }, .. }));
        assert!(app.scp_pending.is_some(), "the upload is not dropped on a bad mode");

        // 空欄ではサーバーの既定を使い、3つ目へ進む。
        set_buf(&mut app, "");
        app.finish_text_input().unwrap();
        assert_eq!(app.scp_upload_modes, vec![Some(0o755), None]);
        assert!(matches!(app.popup, Popup::TextInput { kind: InputKind::UploadChmod { idx: 2, .. }, .. }));
    }

    /// フォルダを選んでアップロードを始められることを確かめる。
    /// フォルダを除くと、選んだのに「ファイルを選んでください」と表示され、ウィンドウ版の動作とも食い違う。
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
        // 番号ではなく名前で選ぶ。0 番は `..` のため、番号で選ぶとフォルダの試験にならない。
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

    /// 2×2 の配置のマクロを主ループと同じ手順で動かし、4列ではなく格子になることを確かめる。
    /// シェルの起動を待つ間のペインの番号の扱いを誤ると、`from` の指定と違うペインが分割される。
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
                pane(None, Split::Right),    // 1番目のペイン（今のシェル）
                pane(Some(1), Split::Right), // 2番目: 1番目を右に分割する
                pane(Some(1), Split::Down),  // 3番目: 1番目を下に分割する
                pane(Some(2), Split::Down),  // 4番目: 2番目を下に分割する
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
        // 先頭は「色なし」である。残りの色は、並べたときに見分けられるだけの差を持つ。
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
            // 背景の上の普通の文字を読めるよう、色は十分に暗くする。
            let lum = 0.299 * a.0 as f32 + 0.587 * a.1 as f32 + 0.114 * a.2 as f32;
            assert!(lum < 90.0, "{:?} is too light for text on top (lum {})", a, lum);
        }
    }

    /// `,` で開いた並べ替えの一覧から、Enter でも割り当ての文字でも並べ替えられることを確かめる。
    #[test]
    fn comma_opens_the_sort_picker_and_enter_applies_it() {
        let (_d, mut app) = app_with(&["b.rs", "a.rs", "c.md"]);
        app.handle_key(key(',')).unwrap();
        assert!(matches!(app.popup, Popup::SortPicker { .. }));

        // 割り当てた文字のキーで、拡張子順を直接選ぶ。
        app.handle_key(key('e')).unwrap();
        assert!(matches!(app.popup, Popup::None));
        let p = app.active_pane().unwrap();
        assert_eq!(p.sort.key, SortKey::Extension);
        assert!(!p.sort.reverse);

        // 一覧は今の並び順の行で開く。1行上へ動かして Enter を押下すると、日時の順になる。
        app.handle_key(key(',')).unwrap();
        app.handle_key(key('k')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::None), "{:?}", app.popup);
        assert_eq!(app.active_pane().unwrap().sort.key, SortKey::Modified);
    }

    #[test]
    fn nothing_configured_drops_into_manual_entry() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.start_ssh();
        // 登録した接続先が無い場合は、サーバーを手で入力する欄を開く。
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
    fn z_prompts_for_a_path_seeded_with_the_current_directory() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let here = app.active_pane().unwrap().cwd.clone();
        app.handle_key(key('z')).unwrap();
        let Popup::TextInput { buffer, kind, .. } = &app.popup else { panic!("no prompt") };
        assert!(matches!(kind, InputKind::JumpPath));
        assert_eq!(buffer, &here.display().to_string(), "seeded with where you are");
    }

    /// 割り当ての無い Ctrl のキーが、入力の欄に文字を入力しないことを確かめる。入力すると、余分な文字が混ざる。
    /// Ctrl+V・X・A・U は動作があるため除く。Ctrl+V の結果は、実行する機械のクリップボードでも変わる。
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

    /// ショートカットで `A` のフォルダ作成、Enter と Esc の移動を行い、階層のまま保存されることを確かめる。
    #[test]
    fn shortcuts_menu_creates_and_navigates_nested_folders() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // 利用者の設定を書き換えないよう一時フォルダに保存し、番号が決まるよう空の状態から始める。
        let sd = tempfile::tempdir().unwrap();
        app.shortcuts.path = sd.path().join("shortcuts.lua");
        app.shortcuts.entries.clear();

        // 一覧を開き、`A` で最上位にフォルダ「Projects」を作る。
        app.start_shortcuts();
        app.handle_key(key('A')).unwrap();
        for c in "Projects".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        // 一覧に戻ると、作ったフォルダがある。Enter で中に入る。
        assert!(matches!(&app.popup, Popup::Shortcuts { path, .. } if path.is_empty()));
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let Popup::Shortcuts { path, .. } = &app.popup else { panic!("menu closed") };
        assert_eq!(path, &vec![0], "stepped into the folder");

        // フォルダの中に、名前と移動先を入力して項目を作る。
        app.handle_key(key('a')).unwrap();
        for c in "cian".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap(); // 名前の次に、移動先を入力する
        // 自動で入った移動先を消し、別のパスを入力する。
        app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)).unwrap();
        for c in "~/workspace/cian".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        // Projects の中に cian が保存されている。
        assert_eq!(app.shortcuts.entries.len(), 1);
        let projects = &app.shortcuts.entries[0];
        assert_eq!(projects.name, "Projects");
        assert!(projects.is_group());
        let kids = projects.children.as_ref().unwrap();
        assert_eq!(kids.len(), 1);
        assert_eq!(kids[0].name, "cian");
        assert_eq!(kids[0].target.as_deref(), Some("~/workspace/cian"));

        // Esc では、閉じずに1つ上の階層へ戻る。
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

    /// 全文検索の結果をまとめて置換する手順を確かめる。置換後の行を表示し、Space で行を除外できる。
    /// Enter の前に書き込むと、利用者が確認する前にファイルが変わる。
    #[test]
    fn a_grep_can_be_replaced_across_every_file_it_matched() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.txt");
        let b = d.path().join("b.log");
        // CRLF とタブを含め、書き込みが改行と空白を変えないことも調べる。
        std::fs::write(&a, "ORA-600 first\r\nfine\r\nORA-600 third\r\n").unwrap();
        std::fs::write(&b, b"col\tORA-600\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.start_find("ORA-600", cian_core::search::Mode::Content);
        drain_find(&mut app);
        assert!(matches!(&app.popup, Popup::FindResults { hits, .. } if hits.len() == 3));

        // `r` は置換後の文字だけを尋ねる。探す文字は、画面にある検索の文字を使う。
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
        // 行の順はファイルシステムによって変わるため、行の内容で探す。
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

        // Space は1行を除外して次の行へ進む。押し続けると、続く行をまとめて除外できる。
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

    /// 置換の確認を Esc で中止するとファイルが変わらず、名前の検索では置換を始められないことを確かめる。
    #[test]
    fn a_grep_replace_can_always_be_backed_out_of() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("keep.txt");
        std::fs::write(&f, "TARGET\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        // 名前の検索の結果では置換を断る。断らないと、ファイル名が変わる操作と区別できない。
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

    /// 検索の結果を選ぶと、ファイルのあるフォルダへ移り、カーソルがファイルに合うことを確かめる。
    #[test]
    fn choosing_a_result_navigates_to_it() {
        let d = find_tree();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.start_find("main.rs", cian_core::search::Mode::Name);
        drain_find(&mut app);
        // 並び順に関係なく、一番深い階層の結果を選ぶ。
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
        // 配下の全部のファイルを、フォルダを除いて相対パスで表示する。
        let mut names: Vec<String> =
            pane.entries.iter().filter(|e| !e.is_parent).map(|e| e.name.clone()).collect();
        names.sort();
        assert_eq!(
            names,
            vec!["build/main.o", "readme.md", "src/deep/main.rs", "src/main.rs"]
        );
        assert!(pane.entries.iter().all(|e| !e.is_parent), "no `..` row in a flat view");

        // もう一度 `b` を押すと、元のフォルダの一覧に戻る。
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
        // 名前が一致するのは、2つの main.rs と build/main.o の3つである。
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
        // 件数には `..` の行も含むため、2つのファイルで3件になる。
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

    /// 操作中のペインに関係なく、左のペインが比較の左側になることを確かめる。入れ替わると、変更の前後を読み違える。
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

    /// `:` の入力で Shift も通知する端末（WezTerm・kitty など）でも、コマンドの入力欄が開くことを確かめる。
    /// Shift が無いことを条件にすると、`:` が反応せず、コマンドを入力できない。
    #[test]
    fn colon_opens_command_mode_even_with_shift_reported() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(KeyEvent::new(KeyCode::Char(':'), KeyModifiers::SHIFT)).unwrap();
        assert_eq!(app.mode, Mode::Command, "Shift+: must still enter command mode");
        // Shift を通知しない端末でも開く。
        app.mode = Mode::Normal;
        app.handle_key(code(KeyCode::Char(':'))).unwrap();
        assert_eq!(app.mode, Mode::Command);
    }

    /// Shift と一緒に入力するほかの記号のキーも、Shift の通知に関係なく動くことを確かめる。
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
        app.active_pane_mut().unwrap().cursor = 1; // notes.txt（0 番は `..`）

        // ファイルの種類の判定は、`:attr` の1項目として表示される。
        run_cmd(&mut app, "attr");
        let Popup::Notice { lines } = &app.popup else { panic!("attr → notice") };
        assert!(
            lines.iter().any(|l| l.contains("text")),
            "the classification came with it: {lines:?}",
        );

        run_cmd(&mut app, "wc");
        let Popup::Notice { lines } = &app.popup else { panic!("wc → notice") };
        // 改行は2つ、単語は5つである。
        assert!(lines.iter().any(|l| l.contains(" 2 ") && l.contains(" 5 ")), "{:?}", lines);
    }

    #[test]
    fn head_and_tail_show_the_right_ends() {
        let (d, mut app) = app_with(&["log.txt"]);
        let text: String = (1..=50).map(|i| format!("line {}\n", i)).collect();
        std::fs::write(d.path().join("log.txt"), text).unwrap();
        app.reload_active();
        app.active_pane_mut().unwrap().cursor = 1; // log.txt（0 番は `..`）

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
        // 余分な改行の付いたパスを、貼り付けのイベントとして送る。
        app.insert_into_active_text("/some/path\n");
        assert_eq!(app.command_buffer, "cd /some/path", "newline stripped, text appended");
    }

    #[test]
    fn f_keys_manage_file_tabs() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        assert_eq!(app.left.tabs.len(), 1);
        app.handle_key(code(KeyCode::F(9))).unwrap(); // 新しいタブ（先に確認が出る）
        assert!(matches!(app.popup, Popup::ConfirmNewTab { .. }), "asked: {:?}", app.popup);
        app.handle_key(code(KeyCode::Enter)).unwrap(); // はい
        assert_eq!(app.left.tabs.len(), 2);
        assert_eq!(app.left.active, 1);
        app.handle_key(code(KeyCode::F(1))).unwrap(); // 前のタブ
        assert_eq!(app.left.active, 0);
        app.handle_key(code(KeyCode::F(2))).unwrap(); // 次のタブ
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
        app.active_pane_mut().unwrap().cursor = 1; // report.txt（0 番は `..`）
        app.handle_key(code(KeyCode::Char('r'))).unwrap(); // 名前の変更の欄
        // 今の名前が入り、カーソルは末尾にある。
        {
            let Popup::TextInput { buffer, cursor, .. } = &app.popup else { panic!("no prompt") };
            assert_eq!(buffer, "report.txt");
            assert_eq!(*cursor, "report.txt".chars().count());
        }
        // `.txt` の4文字分だけ左へ動き、文字を入れる。
        for _ in 0..4 { app.handle_key(code(KeyCode::Left)).unwrap(); }
        for c in "_v2".chars() { app.handle_key(code(KeyCode::Char(c))).unwrap(); }
        let Popup::TextInput { buffer, .. } = &app.popup else { panic!("no prompt") };
        assert_eq!(buffer, "report_v2.txt", "inserted before the extension");

        // Home の後の Delete は、先頭の文字を消す。
        app.handle_key(code(KeyCode::Home)).unwrap();
        app.handle_key(code(KeyCode::Delete)).unwrap();
        let Popup::TextInput { buffer, cursor, .. } = &app.popup else { panic!("no prompt") };
        assert_eq!(buffer, "eport_v2.txt");
        assert_eq!(*cursor, 0);

        // 先頭での Backspace は何もせず、異常終了もしない。
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        let Popup::TextInput { buffer, .. } = &app.popup else { panic!("no prompt") };
        assert_eq!(buffer, "eport_v2.txt");
    }

    #[test]
    fn caret_editing_handles_multibyte_characters() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.popup = text_input("t", "p", "あい".to_string(), InputKind::JumpPath);
        // カーソルは末尾（2文字目の後）にある。1つ左へ動き、「あ」と「い」の間に X を入れる。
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
        run_cmd(&mut app, "cp"); // 右のペインへのコピーの確認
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
        app.active_pane_mut().unwrap().cursor = 1; // old.txt（0 番は `..`）
        app.handle_key(code(KeyCode::Char('m'))).unwrap(); // 移動の確認
        app.handle_key(code(KeyCode::Char('r'))).unwrap(); // 名前を変えて移動
        // 元の名前が入っているので、消して新しい名前を入力する。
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
        // 移動の履歴を用意して開く。
        app.active_pane_mut().unwrap().history =
            vec![PathBuf::from("/tmp/one"), PathBuf::from("/tmp/two")];
        app.start_history();
        assert!(matches!(app.popup, Popup::History { .. }));
        app.handle_key(code(KeyCode::Down)).unwrap(); // /tmp/two を選ぶ
        app.handle_key(code(KeyCode::Char('a'))).unwrap(); // ショートカットに登録する

        // 名前の欄に入力し、次へ進む。
        let Popup::TextInput { kind: InputKind::ShortcutName { .. }, .. } = &app.popup else {
            panic!("expected the shortcut-name prompt, got {:?}", app.popup)
        };
        for c in "mydir".chars() { app.handle_key(code(KeyCode::Char(c))).unwrap(); }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        // 移動先の欄には、履歴で選んだパスが入っている。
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
        // 取り消せる操作が、もう残っていない。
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

    /// 作成したファイルに書き込んだ後の取り消しが、ゴミ箱へ移すことと、移せない場合は残して理由を表示することを確かめる。
    #[test]
    fn undoing_a_create_never_destroys_what_was_written() {
        let (d, mut app) = app_with(&["other.txt"]);
        let made = d.path().join("cian-undo-test.txt");
        std::fs::write(&made, "written later").unwrap();
        app.record_undo(crate::UndoAction::Created { path: made.clone() });
        app.undo_last();
        let said = app.message.clone().unwrap_or_default();
        assert!(!made.exists() && said.contains("moved to the trash"), "{said}");
        let kept = cian_core::test_trash::moved_to(&made).expect("ゴミ箱へ移していない");
        assert_eq!(std::fs::read_to_string(kept).unwrap(), "written later");

        let stuck = d.path().join(cian_core::test_trash::REFUSED);
        std::fs::write(&stuck, "written later").unwrap();
        app.record_undo(crate::UndoAction::Created { path: stuck.clone() });
        for again in ["1回目", "2回目"] {
            app.undo_last();
            let said = app.message.clone().unwrap_or_default();
            assert!(said.contains("undo failed"), "{again}: {said}");
            assert_eq!(std::fs::read_to_string(&stuck).unwrap(), "written later", "{again}");
        }
    }

    /// `:touch` で作ったファイルだけを取り消せて、元からあるファイルは残ることを確かめる。
    #[test]
    fn a_touched_file_can_be_undone_but_one_that_was_there_stays() {
        let (d, mut app) = app_with(&["mine.txt"]);
        std::fs::write(d.path().join("mine.txt"), "元からある中身").unwrap();
        app.cmd_touch(&["mine.txt"]);
        app.undo_last();
        assert_eq!(app.message.as_deref(), Some("nothing to undo"));
        app.cmd_touch(&["one.txt", "mine.txt", "two.txt"]);
        assert!(d.path().join("one.txt").is_file() && d.path().join("two.txt").is_file());
        for gone in ["two.txt", "one.txt"] {
            app.undo_last();
            assert!(!d.path().join(gone).exists(), "{gone} が残っている: {:?}", app.message);
        }
        app.undo_last();
        assert_eq!(std::fs::read_to_string(d.path().join("mine.txt")).unwrap(), "元からある中身");
    }

    /// `:officelink` が、既にある `.url` を変えずに番号を付けて作り、付いた名前を表示することを確かめる。
    #[test]
    fn an_office_link_keeps_the_shortcut_that_is_there() {
        let (d, mut app) = app_with(&["plan.docx"]);
        let old = d.path().join("plan.url");
        std::fs::write(&old, "mine").unwrap();
        let library = app.active_pane().unwrap().cwd.display().to_string();
        app.config.sharepoint = vec![(library, "https://example.invalid/lib".into())];
        let pane = app.active_pane_mut().unwrap();
        pane.cursor = pane.entries.iter().position(|e| e.name == "plan.docx").unwrap();
        app.write_office_link();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "mine");
        let made = std::fs::read_to_string(d.path().join("plan-1.url")).expect("番号を付けて作っていない");
        assert!(made.contains("https://example.invalid/lib/plan.docx"), "{made}");
        assert!(app.message.as_deref().unwrap_or("").ends_with("plan-1.url"), "{:?}", app.message);
    }

    /// `:officelink` が、反対のペインではなく文書と同じ場所に作り、Office の文書以外では作らないことを確かめる。
    #[test]
    fn an_office_link_is_written_beside_the_document() {
        let (here, other, mut app) = app_two_dirs(&["plan.docx", "note.txt", "old.url"], &[]);
        let library = app.active_pane().unwrap().cwd.display().to_string();
        app.config.sharepoint = vec![(library, "https://example.invalid/lib".into())];
        let mut link = |name: &str| {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == name).unwrap();
            app.write_office_link();
            app.message.clone().unwrap_or_default()
        };
        for name in ["note.txt", "old.url"] {
            assert_eq!(link(name), "not an Office document");
        }
        assert!(link("plan.docx").ends_with("plan.url"));
        assert!(here.path().join("plan.url").is_file(), "文書と同じ場所に作っていない");
        assert_eq!(std::fs::read_dir(here.path()).unwrap().count(), 4);
        assert_eq!(std::fs::read_dir(other.path()).unwrap().count(), 0, "反対のペインに作っている");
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

        // `menu_lang` が無い場合は、`lang` に従う。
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
        // 書き間違いのあるファイルを、エラーとして返すことを確かめる。
        // 空の一覧として読むと、登録した項目が消えた理由が利用者に分からない。
        assert!(cian_lua::shortcuts::parse("return 42").is_err(), "non-table rejected");
        assert!(cian_lua::shortcuts::parse("this is not lua {{{").is_err(), "syntax error rejected");
        assert!(cian_lua::shortcuts::parse("return { { target = \"/x\" } }").is_err(), "entry without name rejected");
        // 正しく書いたファイルは読める。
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

        // 桁を揃えた連番の書式では確認の一覧が開き、ファイルの名前はまだ変わらない。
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

        // 今の名前に、正規表現の置換を使う。
        let targets = vec![p.join("img_01.txt"), p.join("img_02.txt")];
        app.build_bulk_rename(&targets, "s/img/photo/");
        match &app.popup {
            Popup::RenameReview { items, .. } => assert_eq!(items[0].new, "photo_01.txt"),
            _ => panic!("no review popup"),
        }

        // 名前が変わらない書式では、一覧を開かずにメッセージを出す。
        app.popup = Popup::None;
        app.message = None;
        app.build_bulk_rename(&targets, "{name}.{ext}");
        assert!(matches!(app.popup, Popup::None), "no-op does not open a review");
        assert_eq!(app.message.as_deref(), Some("the pattern changed no names"));

        // 書式に誤りがある場合も、一覧を開かずにメッセージを出す。
        app.message = None;
        app.build_bulk_rename(&targets, "s/[/x/");
        assert!(matches!(app.popup, Popup::None), "bad pattern does not open a review");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.starts_with("rename pattern: "), "and it says why: {said:?}");
    }

    /// パターンの一括リネームが途中で失敗した場合に、変え終えた分も元の名前に戻し、理由を表示することを確かめる。
    /// 失敗すると、一部のファイルだけ名前が変わったまま残る。
    #[test]
    fn a_failed_bulk_rename_puts_every_name_back() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_path_buf();
        for n in ["a.txt", "b.txt"] {
            std::fs::write(p.join(n), n).unwrap();
        }
        let mut app = App::new(p.clone(), p.clone(), en_config()).unwrap();
        app.build_bulk_rename(&[p.join("a.txt"), p.join("b.txt")], "new_{n}.{ext}");
        // 255 バイトを超える名前は OS が受け付けないため、2件目が実際に失敗する。
        let Popup::RenameReview { items, .. } = &mut app.popup else { panic!("no review") };
        items[1].new = "x".repeat(300);
        app.apply_rename_plan();
        for n in ["a.txt", "b.txt"] {
            assert_eq!(std::fs::read_to_string(p.join(n)).unwrap(), n, "{n} is back");
        }
        assert_eq!(std::fs::read_dir(&p).unwrap().count(), 2, "nothing else is left behind");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("every name was put back"), "it says so: {said:?}");
    }

    /// 元の名前に戻せないファイルがある場合に、元のパスと今の名前を一覧で表示することを確かめる。
    #[test]
    fn a_rename_that_cannot_be_undone_lists_what_is_left() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.say_rename_refused(&cian_core::ops::Refused::Stranded {
            name: "2.txt".into(),
            why: "denied".into(),
            left: vec![("/work/a.txt".into(), "/work/.cian-rename-7-0".into())],
        });
        let shown = render(&mut app, 120, 30).join("\n");
        assert!(shown.contains("/work/a.txt") && shown.contains(".cian-rename-7-0"), "{shown}");
    }

    /// `:` の入力欄で、カーソルの移動・実行の履歴・Tab の補完が使えることを確かめる。
    #[test]
    fn the_command_line_has_a_caret_a_history_and_a_tab() {
        let (_d, mut app) = app_with(&["alpha.txt", "beta.txt", "note.md"]);
        std::fs::create_dir(app.active_pane().unwrap().cwd.join("subdir")).unwrap();
        app.reload_active();

        // カーソルの位置に文字が入る。末尾にしか入らないと、途中の誤字を直すために後ろを全部消すことになる。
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
        // カーソルは m と p の間にあるため、Backspace は末尾の p ではなく m を消す。
        assert_eq!(app.command_buffer, "cd /tp", "backspace at the caret");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // ↑ で実行した行が戻る。書き直して使えるよう、失敗した行も履歴に残す。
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

        // Tab は、候補が共通する所までコマンドの名前を補う。
        app.handle_key(key(':')).unwrap();
        for c in "dupl".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.command_buffer, "duplicate", "one candidate, finished");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // パスも補い、フォルダには末尾に `/` を付ける。
        app.handle_key(key(':')).unwrap();
        for c in "cd sub".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Tab)).unwrap();
        assert_eq!(app.command_buffer, "cd subdir/", "a directory says it is one");
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // 候補が1つだけのファイル名は、最後まで補う。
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

        // バージョン管理の外では、git に限らない文言で理由を表示する。
        // 「git リポジトリではありません」では、svn の利用者に何が足りないのかが伝わらない。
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

    /// 端末へドロップしたファイルが、操作中のペインへの移動として、確認の後に処理されることを確かめる。
    /// ドロップは貼り付けとして届くため、区別しないとパスが文字として入力される。
    #[test]
    fn a_dropped_file_becomes_a_move_into_this_pane() {
        let (l, r, mut app) = app_two_dirs(&["victim.txt"], &[]);
        app.focus(FocusedPane::Right);
        let src = l.path().join("victim.txt");

        // iTerm2 がドラッグのときに送る形である。
        let dropped = src.display().to_string().replace(' ', "\\ ");
        assert!(app.accept_drop(&dropped), "recognised as a drop");
        match &app.popup {
            Popup::ConfirmTransfer { op, targets, dest, .. } => {
                assert!(matches!(op, PendingOp::Move), "a drop moves");
                assert_eq!(targets, &vec![src.clone()]);
                // 最後の名前だけを比べる。ペインはリンクを解決したパスを持ち、一時フォルダのパスと一致しない場合がある。
                assert_eq!(dest.file_name(), r.path().file_name());
            }
            other => panic!("expected the transfer confirm, got {other:?}"),
        }
        // 確定すると、実際にファイルが移動する。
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

/// 入力の欄の Ctrl+A が全体を選び、続くキーが選んだ範囲に働くことを確かめる。
/// 働かないと、パスを置き換えるときに、元の文字を1文字ずつ消すことになる。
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
        // 矢印のキーで選択が外れ、次の文字は置き換えではなく挿入になる。
        let (_d, mut app) = app_with(&["a.txt"]);
        open(&mut app);
        let mut want = text(&app);
        let last = want.pop().expect("the prompt opens seeded with the path");
        press(&mut app, 'a', true);
        app.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::NONE)).unwrap();
        assert!(!is_selected(&app));
        press(&mut app, '#', false);
        want.extend(['#', last]);
        assert_eq!(text(&app), want, "the letter went in before the last one, and the rest stayed");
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

/// ブックマークの一覧の `d` が、削除の前に確認を出すことを確かめる。
/// 削除は取り消せないため、確認が無いと、`j` や `k` との押し間違いで登録した項目が失われる。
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

/// 新しいタブを開く前に、確認を出すことを確かめる。出さないと、キーの押し間違いでタブが増える。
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

/// 設定画面のキー割り当ての表が、cian の操作と1対1で揃うことを確かめる。
/// 表は `cian-lua` に、操作は `theme::action_from_name` にある。ずれると、設定画面から割り当てられない操作が残る。
#[test]
fn the_settings_keymap_table_matches_the_actions_cian_accepts() {
    let src = include_str!("../theme.rs");
    let start = src.find("pub(crate) fn action_from_name").expect("action_from_name");
    let body = &src[start..start + src[start..].find("\n}").expect("its end")];
    // 1つの操作に、`"mark_all" | "select_all"` のような別名がある場合がある。
    // 表には操作ごとに1行だけを置き、名前は別名のどれかであればよい。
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
    assert!(by_action.len() >= 40, "操作の名前をソースから読み取れていません: {by_action:?}");

    let in_table: Vec<&str> =
        cian_lua::settings_keymap::binds().iter().map(|b| b.action).collect();
    let missing: Vec<_> = by_action
        .iter()
        .filter(|(_, spell)| !spell.iter().any(|s| in_table.contains(s)))
        .map(|(a, _)| *a)
        .collect();
    let accepted: Vec<&str> = by_action.iter().flat_map(|(_, s)| s.clone()).collect();
    let invented: Vec<_> = in_table.iter().filter(|n| !accepted.contains(n)).collect();
    assert!(missing.is_empty(), "設定画面から割り当てられない操作があります: {missing:?}");
    assert!(invented.is_empty(), "cian の操作に無い名前が表にあります: {invented:?}");
    // 操作ごとに1行とし、別名で二重に出さない。
    assert_eq!(in_table.len(), by_action.len(), "表の行数が操作の数と違います");

    // 説明の無い行を作らない。名前だけでは、何の操作かが利用者に分からない。
    for b in cian_lua::settings_keymap::binds() {
        assert!(!b.label_ja.trim().is_empty(), "{}: 日本語の説明が無い", b.action);
        assert!(!b.label_en.trim().is_empty(), "{}: 英語の説明が無い", b.action);
    }
}
