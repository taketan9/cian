//! 差分・フォルダの比較・書庫の試験。

use super::*;

    /// `:tar` と `:targz` が付ける拡張子と、既にあるファイルに上書きしないことを確かめる。
    /// 上書きすると、利用者の書庫が失われる。
    #[test]
    fn tar_names_its_own_output_and_will_not_overwrite() {
        let (d, mut app) = app_with(&["one.txt", "two.txt"]);
        {
            let pane = app.active_pane_mut().unwrap();
            let _ = pane.reload();
            let i = pane.entries.iter().position(|e| e.name == "one.txt").unwrap();
            pane.set_mark_at(i);
        }

        // 書庫の作成は別のスレッドで動くため、1つずつ終わるまで待つ。
        run_cmd(&mut app, "tar bundle");
        drain_op(&mut app);
        assert!(d.path().join("bundle.tar").is_file(), "the extension was appended");

        run_cmd(&mut app, "targz zipped");
        drain_op(&mut app);
        assert!(d.path().join("zipped.tar.gz").is_file(), "and the gz one");

        // 名前に `.tgz` が既に付いている場合は、名前を変えない。`.tgz` の書庫を作る手段は名前の指定だけのためである。
        run_cmd(&mut app, "targz short.tgz");
        drain_op(&mut app);
        assert!(d.path().join("short.tgz").is_file(), "the given name was kept");

        // 同じ名前のファイルが既にある場合は、上書きせずに断る。
        let before = std::fs::metadata(d.path().join("bundle.tar")).unwrap().len();
        run_cmd(&mut app, "tar bundle");
        let said = app.message.clone().unwrap_or_default();
        assert!(
            said.contains("exists") || said.contains("存在"),
            "it said why: {said:?}",
        );
        assert_eq!(
            std::fs::metadata(d.path().join("bundle.tar")).unwrap().len(),
            before,
            "and left the archive alone",
        );
    }

    /// シェルのペインが2つ未満の場合、入力の同期は始まらず、足りないものを表示することを確かめる。
    /// 表示が無いと、切り替えても変わらない理由が利用者に分からない。
    #[test]
    fn input_sync_says_why_it_refused() {
        let (_d, mut app) = app_with(&["a.txt"]);
        assert!(!app.shell.is_broadcasting());
        let row = app
            .toggle_rows()
            .into_iter()
            .position(|(id, ..)| id == crate::toggles::ToggleId::Sync)
            .expect("the row is there");
        app.popup = Popup::Toggles { cursor: row };
        app.toggles_apply();
        assert!(!app.shell.is_broadcasting(), "still off — there is nothing to sync to");
        let said = app.message.clone().unwrap_or_default();
        assert!(
            said.contains("F8") || said.contains("F9"),
            "and it said what is missing: {said:?}",
        );
    }

    #[test]
    fn unzip_extracts_into_a_named_subfolder() {
        let (d, mut app) = app_with(&[]);
        // ペインのフォルダに、本物の zip を作る。
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut prog = |_: &cian_core::progress::Progress| {};
        let mut ctl = cian_core::progress::Ctl { cancel: &cancel, on_progress: &mut prog };
        std::fs::write(d.path().join("payload.txt"), b"inside the zip").unwrap();
        let archive = d.path().join("bundle.zip");
        cian_core::archive::create_zip(&[d.path().join("payload.txt")], &archive, None, &mut ctl);

        app.reload_both();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "bundle.zip").unwrap();
        app.extract_selected();
        drain_op_job(&mut app);

        // 書庫の隣の ./bundle/ に展開される。
        let extracted = d.path().join("bundle").join("payload.txt");
        assert!(extracted.is_file(), "payload extracted: {:?}", extracted);
        assert_eq!(std::fs::read_to_string(extracted).unwrap(), "inside the zip");
    }

    #[test]
    fn encrypted_zip_lists_on_f3_and_extracts_after_a_password() {
        let (d, mut app) = app_with(&[]);
        // ペインのフォルダに、AES で暗号化した zip を作る。
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut prog = |_: &cian_core::progress::Progress| {};
        let mut ctl = cian_core::progress::Ctl { cancel: &cancel, on_progress: &mut prog };
        std::fs::write(d.path().join("secret.txt"), b"top secret").unwrap();
        let archive = d.path().join("locked.zip");
        cian_core::archive::create_zip(&[d.path().join("secret.txt")], &archive, Some("hunter2"), &mut ctl);

        app.reload_both();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "locked.zip").unwrap();

        // F3 で、中身の16進表示ではなくファイルの一覧が出る。
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert!(matches!(app.popup, Popup::Archive { .. }), "F3 shows the archive listing, got {:?}", app.popup);
        app.handle_key(code(KeyCode::Esc)).unwrap();

        // 展開を始めると、先にパスワードを尋ねる。
        app.extract_selected();
        assert!(
            matches!(&app.popup, Popup::TextInput { kind: InputKind::ExtractPassword { .. }, .. }),
            "encrypted extract prompts for a password"
        );
        // 合っているパスワードを入力すると、ファイルが展開される。
        if let Popup::TextInput { buffer, .. } = &mut app.popup {
            buffer.push_str("hunter2");
        }
        app.finish_text_input().unwrap();
        drain_op_job(&mut app);
        let got = d.path().join("locked").join("secret.txt");
        assert!(got.is_file(), "extracted with the password: {:?}", got);
        assert_eq!(std::fs::read_to_string(got).unwrap(), "top secret");
    }

    #[test]
    fn compress_menu_builds_a_zip() {
        let (d, mut app) = app_with(&["a.rs", "b.rs"]);
        // 2つのファイルに印を付け、メニューの「圧縮 ▸ .zip」と同じ処理を呼ぶ。
        {
            let p = app.active_pane_mut().unwrap();
            for i in 0..p.entries.len() {
                if !p.entries[i].is_parent {
                    p.toggle_mark_at(i);
                }
            }
        }
        app.prompt_compress(CompressKind::Zip);
        // 書庫の名前を入力して確定する。
        if let Popup::TextInput { buffer, .. } = &mut app.popup {
            buffer.clear();
            buffer.push_str("out");
        } else {
            panic!("no name prompt");
        }
        app.finish_text_input().unwrap();
        drain_op_job(&mut app);
        // 印を付けた2つのファイルが、どちらも書庫に入ったことを調べる。
        let mut names: Vec<String> = cian_core::archive::list(&d.path().join("out.zip"))
            .unwrap()
            .into_iter()
            .map(|m| m.name)
            .collect();
        names.sort();
        assert_eq!(names, ["a.rs", "b.rs"], "both marked files went in");
    }

    #[test]
    fn compress_menu_password_zip_chains_to_a_password_prompt() {
        let (d, mut app) = app_with(&["a.rs"]);
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "a.rs").unwrap();
        // 暗号化する zip は、名前の入力・パスワードの入力・作成の順に進む。
        app.prompt_compress(CompressKind::ZipEnc);
        if let Popup::TextInput { buffer, .. } = &mut app.popup {
            buffer.clear();
            buffer.push_str("safe");
        } else {
            panic!("no name prompt");
        }
        app.finish_text_input().unwrap();
        assert!(
            matches!(&app.popup, Popup::TextInput { kind: InputKind::ZipPassword { .. }, .. }),
            "the name prompt chains into a password prompt"
        );
        if let Popup::TextInput { buffer, .. } = &mut app.popup {
            buffer.push_str("hunter2");
        }
        app.finish_text_input().unwrap();
        drain_op_job(&mut app);
        let out = d.path().join("safe.zip");
        assert!(out.is_file(), "safe.zip created");
        assert!(cian_core::archive::zip_needs_password(&out), "it is encrypted");
    }

    #[test]
    fn count_targets_the_cursor_not_the_whole_directory() {
        let (d, mut app) = app_with(&[]);
        // ファイルが1つあるフォルダと、数えてはいけない隣のファイルを作る。
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub/inner.rs"), "let a = 1;\nlet b = 2;\n").unwrap();
        std::fs::write(d.path().join("outside.rs"), "let c = 3;\n").unwrap();
        app.count_opts = cian_core::count::Options { extensions: vec!["rs".into()], ..Default::default() };
        app.reload_both();
        // 印を付けずに `sub` フォルダにカーソルを置くと、`sub` の中だけを数える。
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "sub").unwrap();
        app.start_count();
        for _ in 0..200 {
            if app.poll_count() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if let Popup::Notice { lines } = &app.popup {
            let text = lines.join("\n");
            // sub/inner.rs の1ファイル・コード2行だけを数え、outside.rs は含めない。
            assert!(text.contains("2") && !text.contains('3'), "counted only the cursor's dir: {text}");
        } else {
            panic!("no count notice");
        }
    }

    #[test]
    fn a_macro_can_be_started_by_name() {
        // 起動の引数 `--macro-name` が使う処理である。
        let (_d, mut app) = app_with(&["a.txt"]);
        app.macros = cian_lua::macros::parse(
            r#"return { { name = "Deploy", panes = { { cmd = "echo go" } } } }"#,
        )
        .unwrap();
        assert!(!app.start_macro_by_name("Nope"), "unknown name is rejected");
        assert!(app.macro_run.is_none());
        assert!(app.start_macro_by_name("Deploy"), "known name starts");
        assert!(app.macro_run.is_some());
    }

    #[test]
    fn glob_match_handles_stars_and_question_marks() {
        assert!(glob_match("*.rs", "main.rs"));
        assert!(glob_match("*.rs", ".rs"));
        assert!(!glob_match("*.rs", "main.rst"));
        assert!(glob_match("a?c", "abc"));
        assert!(!glob_match("a?c", "ac"));
        assert!(glob_match("*", "anything"));
        assert!(glob_match("test_*", "test_foo"));
        assert!(!glob_match("test_*", "footest"));
        assert!(glob_match("a*b*c", "axxbyyc"));
    }

    /// マニュアルの説明が、どの行でも同じ桁から始まることを確かめる。キーの欄が長い行では、説明は次の行に続く。
    /// 文字数で詰めると、全角の字がある行だけ説明がずれる。英語の画面では字数と桁数が同じで、ずれは出ない。
    #[test]
    fn manual_descriptions_all_start_in_the_same_column() {
        /// `line` の表示桁 `col` にある文字を返す。全角の字は、後半の桁でも同じ文字を返す。行が短い場合は `None` を返す。
        fn char_at_column(line: &str, col: usize) -> Option<char> {
            let mut at = 0usize;
            for ch in line.chars() {
                let w = crate::util::width(&ch.to_string()).max(1);
                if col < at + w {
                    return Some(ch);
                }
                at += w;
            }
            None
        }
        let sep = crate::MANUAL_KEY_COLS + 2; // 区切りの空白がある桁である
        let desc = sep + 1; // 説明が始まる桁

        let empty = HashMap::new();
        for lang in [Lang::En, Lang::Ja] {
            for (which, lines) in [
                ("キー一覧", manual_lines(&empty, lang)),
                ("ビューア", crate::viewer_manual_lines(lang)),
            ] {
                let (mut normal, mut wrapped) = (0, 0);
                let mut i = 0;
                while i < lines.len() {
                    let line = &lines[i];
                    i += 1;
                    if !line.starts_with("  ") || line.trim().is_empty() {
                        continue; // 見出しと空行
                    }
                    if char_at_column(line, sep) == Some(' ') {
                        normal += 1;
                        assert_ne!(
                            char_at_column(line, desc),
                            Some(' '),
                            "{which}／{lang:?}: 説明が桁 {desc} から始まっていない\n  {line}",
                        );
                        continue;
                    }
                    // キーの欄が長い行である。説明は、次の行の同じ桁から始まる。
                    wrapped += 1;
                    let follow = lines
                        .get(i)
                        .unwrap_or_else(|| panic!("{which}／{lang:?}: キーの欄に収まらない行の次に説明が無い\n  {line}"));
                    i += 1;
                    for col in 0..desc {
                        assert_eq!(
                            char_at_column(follow, col),
                            Some(' '),
                            "{which}／{lang:?}: 続きの行の字下げの中（桁 {col}）に文字がある\n  {follow}",
                        );
                    }
                    assert_ne!(
                        char_at_column(follow, desc),
                        Some(' '),
                        "{which}／{lang:?}: 続きの行の説明が桁 {desc} から始まっていない\n  {follow}",
                    );
                }
                // 調べた行の数に下限を置く。行を拾えなくなった場合に、何も調べないまま試験が通るのを防ぐ。
                assert!(normal > 80, "{which}／{lang:?}: キーと説明が1行に収まる項目が {normal} 行しか無い");
                assert!(wrapped > 0, "{which}／{lang:?}: キーの欄に収まらない行が1行も無い。一覧の形が変わったか、行を数えられていない");
            }
        }
    }

    /// `o` が反対側のフォルダを今のペインに開き、`O` が今のフォルダを反対側に開くことを確かめる。
    /// どちらの場合もフォーカスは動かない。
    #[test]
    fn o_and_shift_o_sync_the_two_panes_directories() {
        let (l, r, mut app) = app_two_dirs(&["a.txt"], &["b.txt"]);
        let (ldir, rdir) = (l.path().to_path_buf(), r.path().to_path_buf());
        assert_ne!(app.left.active_ref().cwd, app.right.active_ref().cwd);

        // 右のペインで `o` を押すと、右のペインに左のフォルダが開く。
        app.focus(FocusedPane::Right);
        app.handle_key(key('o')).unwrap();
        assert!(app.right.active_ref().cwd.ends_with(ldir.file_name().unwrap()),
            "right pulled the left's dir");
        assert_eq!(app.focused, FocusedPane::Right, "focus stays put");

        // 右のペインを元に戻し、`O` で右のフォルダを左のペインに開く。
        app.right.active_mut().jump_to(rdir.clone()).unwrap();
        app.handle_key(KeyEvent::new(KeyCode::Char('O'), KeyModifiers::SHIFT)).unwrap();
        assert!(app.left.active_ref().cwd.ends_with(rdir.file_name().unwrap()),
            "left received the right's dir");
        assert_eq!(app.focused, FocusedPane::Right, "focus still on the right");
    }

    #[test]
    fn starting_a_log_in_a_bad_directory_is_refused() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.start_session_log("/no/such/directory/anywhere");
        assert!(app.message.as_deref().unwrap().contains("not a directory"));
    }

    /// 2×2 に分けるマクロの分割の順（1を右へ・1を下へ・2を下へ）で、左右の2列がそれぞれ上下に分かれることを確かめる。
    /// 分割元の指定が使われないと、4つのペインが横に並んでしまう。
    #[test]
    fn macro_grid_from_targets_build_a_2x2() {
        let dir = tempfile::tempdir().unwrap();
        let sh = cian_pty::default_shell();
        let mk = || cian_pty::PtySession::new(dir.path(), &sh, 24, 80).unwrap();

        let mut tab = ShellTab::new(mk());
        let mut leaf_ids = vec![tab.active]; // ペイン1
        tab.split_from(leaf_ids[0], SplitDir::LeftRight, 50, mk()); // ペイン2は、ペイン1の右に作る
        leaf_ids.push(tab.active);
        tab.split_from(leaf_ids[0], SplitDir::TopBottom, 50, mk()); // ペイン3は、ペイン1の下に作る
        leaf_ids.push(tab.active);
        tab.split_from(leaf_ids[1], SplitDir::TopBottom, 50, mk()); // ペイン4は、ペイン2の下に作る
        leaf_ids.push(tab.active);

        assert_eq!(tab.leaves().len(), 4, "four panes");
        let Some(Node::Split { dir, first, second, .. }) = tab.nodes.get(tab.root).and_then(|n| n.as_ref())
        else {
            panic!("root should be a split");
        };
        assert_eq!(*dir, SplitDir::LeftRight, "the outer split makes two columns");
        for (label, child) in [("left", *first), ("right", *second)] {
            match tab.nodes.get(child).and_then(|n| n.as_ref()) {
                Some(Node::Split { dir, .. }) => {
                    assert_eq!(*dir, SplitDir::TopBottom, "{label} column is split into rows");
                }
                _ => panic!("{label} column should be a top/bottom split"),
            }
        }
    }

    /// 新しいショートカットの対象に、カーソルの行のパスが初めから入っていることを確かめる。
    /// 欄が空だと、利用者がカーソルの行のファイルのパスを自分で入力することになる。
    #[test]
    fn a_new_shortcut_defaults_its_target_to_the_current_entry() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt"]);
        if let Some(p) = app.active_pane_mut() {
            p.cursor = 1;
        }
        let expected = app.active_pane().unwrap().selected().unwrap().path.clone();

        app.start_shortcut_add(Vec::new(), false);
        for c in "mine".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        let Popup::TextInput { buffer, kind, .. } = &app.popup else { panic!("no target step") };
        assert!(matches!(kind, InputKind::ShortcutTarget { .. }));
        assert_eq!(buffer, &expected.display().to_string());
    }

    #[test]
    fn equals_compares_the_two_panes_files() {
        let (_l, _r, mut app) = two_panes_with("one\ntwo\nthree\n", "one\nTWO\nthree\n");
        app.handle_key(code(KeyCode::Char('='))).unwrap();

        let Popup::Diff { left, right, result, .. } = &app.popup else {
            panic!("expected the diff, got {:?}", app.popup)
        };
        assert_eq!((left.as_str(), right.as_str()), ("a.txt", "b.txt"));
        assert_eq!(result.changed, 1);
        assert!(!result.identical);
    }

    #[test]
    fn a_diff_can_be_copied_and_saved() {
        let (l, _r, mut app) = two_panes_with("one\ntwo\n", "one\nTWO\n");
        app.handle_key(code(KeyCode::Char('='))).unwrap();
        assert!(matches!(app.popup, Popup::Diff { .. }));

        // c で、変わった行を含む差分の文をコピーする。
        // 画面の無い CI にはクリップボードが無いため、使えないという表示も合格にする。
        app.handle_key(code(KeyCode::Char('c'))).unwrap();
        let msg = app.message.as_deref().unwrap_or("");
        assert!(msg.contains("diff copied") || msg.contains("clipboard unavailable"), "got {msg:?}");

        // w でファイル名を尋ね、フォーカスのあるペイン（初めは左）のフォルダに保存する。
        app.handle_key(code(KeyCode::Char('w'))).unwrap();
        assert!(matches!(&app.popup, Popup::TextInput { kind: InputKind::DiffSaveAs { .. }, .. }));
        // 初めから入っている名前を消し、別の名前を入力する。
        app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)).unwrap();
        for c in "out.diff".chars() { app.handle_key(key(c)).unwrap(); }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let saved = std::fs::read_to_string(l.path().join("out.diff")).unwrap();
        assert!(saved.contains("- two") && saved.contains("+ TWO"), "saved diff:\n{saved}");
    }

    #[test]
    fn the_diff_can_be_searched() {
        // 検索で画面が動くように、目印の語を離れた下の行に置く。
        let mut a: Vec<String> = (0..30).map(|i| format!("line {}", i)).collect();
        let b = a.clone();
        a[25] = "NEEDLE here".into();
        let (_l, _r, mut app) = two_panes_with(&(a.join("\n") + "\n"), &(b.join("\n") + "\n"));
        app.handle_key(code(KeyCode::Char('='))).unwrap();
        // 省いた行を全部表示し、行の番号が元のファイルと一致する状態にする。
        app.handle_key(code(KeyCode::Char('f'))).unwrap();

        // /needle を確定すると、一致した行へ移り、検索した語が残る。
        app.handle_key(code(KeyCode::Char('/'))).unwrap();
        for c in "needle".chars() { app.handle_key(key(c)).unwrap(); }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let Popup::Diff { find, scroll, .. } = &app.popup else { panic!("no diff") };
        assert_eq!(find.as_deref(), Some("needle"), "query kept");
        assert_eq!(*scroll, 25, "jumped to the matching row");

        // Esc で検索だけを解除し、差分は開いたままにする。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(&app.popup, Popup::Diff { find: None, .. }));
    }

    #[test]
    fn comparing_two_directories_lists_the_differences() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        std::fs::create_dir(l.path().join("proj")).unwrap();
        std::fs::create_dir(r.path().join("proj")).unwrap();
        std::fs::write(l.path().join("proj/same.txt"), b"xy").unwrap();
        std::fs::write(r.path().join("proj/same.txt"), b"xy").unwrap();
        // 大きさと更新日時を同じにする。中身を読まない比較では、同じファイルと判定される。
        let t = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        cian_core::dirdiff::set_mtime(&l.path().join("proj/same.txt"), t).unwrap();
        cian_core::dirdiff::set_mtime(&r.path().join("proj/same.txt"), t).unwrap();
        std::fs::write(l.path().join("proj/only_left.txt"), b"l").unwrap();
        std::fs::write(r.path().join("proj/changed.txt"), b"aaaa").unwrap();
        std::fs::write(l.path().join("proj/changed.txt"), b"a").unwrap();
        let mut app =
            App::new(l.path().to_path_buf(), r.path().to_path_buf(), en_config())
                .unwrap();
        // 左右のペインで「proj」にカーソルを置く。0番目は `..` の行である。
        app.left.active_mut().cursor = 1;
        app.right.active_mut().cursor = 1;

        app.handle_key(code(KeyCode::Char('='))).unwrap();
        assert!(app.diff_job.is_some(), "comparison started on a worker");
        // 別のスレッドの比較が終わるまで待つ。
        for _ in 0..200 {
            if app.diff_job.is_none() { break; }
            app.poll_diff_job();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let Popup::DirCompare { entries, .. } = &app.popup else {
            panic!("expected the comparison, got {:?}", app.popup)
        };
        let paths: Vec<String> =
            entries.iter().map(|e| e.rel.display().to_string().replace('\\', "/")).collect();
        // パスは、左右のペインのフォルダではなく、比べたフォルダ（proj）を起点に表す。
        assert!(paths.contains(&"only_left.txt".to_string()), "{:?}", paths);
        assert!(paths.contains(&"changed.txt".to_string()), "{:?}", paths);
        assert!(!paths.contains(&"same.txt".to_string()), "identical file omitted: {:?}", paths);
    }

    #[test]
    fn n_jumps_to_the_next_difference_and_f_unfolds() {
        // 間の行が省かれるように、2つの違いを離して置く。
        let mut a: Vec<String> = (0..40).map(|i| format!("line {}", i)).collect();
        let b = a.clone();
        a[5] = "first change".into();
        a[30] = "second change".into();
        let (_l, _r, mut app) =
            two_panes_with(&(a.join("\n") + "\n"), &(b.join("\n") + "\n"));
        app.handle_key(code(KeyCode::Char('='))).unwrap();

        let Popup::Diff { folded, scroll, fold, .. } = &app.popup else { panic!("no diff") };
        assert!(*fold, "opens folded");
        assert_eq!(*scroll, 0);
        let folded_len = folded.len();

        app.handle_key(code(KeyCode::Char('n'))).unwrap();
        let Popup::Diff { folded, scroll, .. } = &app.popup else { panic!("no diff") };
        assert!(folded[*scroll].is_difference(), "n landed on a change");
        let first = *scroll;

        app.handle_key(code(KeyCode::Char('n'))).unwrap();
        let Popup::Diff { folded, scroll, .. } = &app.popup else { panic!("no diff") };
        assert!(*scroll > first && folded[*scroll].is_difference(), "and on to the next");
        let second = *scroll;

        app.handle_key(code(KeyCode::Char('N'))).unwrap();
        let Popup::Diff { scroll, .. } = &app.popup else { panic!("no diff") };
        assert_eq!(*scroll, first, "N goes back");
        assert!(second > first);

        app.handle_key(code(KeyCode::Char('f'))).unwrap();
        let Popup::Diff { fold, result, scroll, .. } = &app.popup else { panic!("no diff") };
        assert!(!*fold);
        assert_eq!(*scroll, 0, "the row lists differ in length; the old offset is meaningless");
        assert!(result.rows.len() > folded_len, "unfolding shows more");
    }

    #[test]
    fn esc_closes_the_diff() {
        let (_l, _r, mut app) = two_panes_with("a\n", "b\n");
        app.handle_key(code(KeyCode::Char('='))).unwrap();
        assert!(matches!(app.popup, Popup::Diff { .. }));
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::None));
    }

    #[test]
    fn the_diff_renders_without_panicking_at_any_size() {
        let (_l, _r, mut app) = two_panes_with("one\ntwo\n", "one\nTWO\nthree\n");
        app.handle_key(code(KeyCode::Char('='))).unwrap();
        let wide = render(&mut app, 120, 30).join("\n");
        assert!(wide.contains("a.txt ↔ b.txt"), "both names in the title:\n{}", wide);
        assert!(wide.contains("two") && wide.contains("TWO"), "both sides shown:\n{}", wide);
        assert!(wide.contains("three"), "the added line too:\n{}", wide);

        // 列の幅の計算で、引き算の桁あふれが起きるほど狭い画面でも、異常終了しないことを確かめる。
        for (w, h) in [(80u16, 24u16), (24, 8), (10, 5)] {
            render(&mut app, w, h);
        }
    }

    #[test]
    fn cp_with_no_argument_targets_the_other_pane() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        std::fs::write(l.path().join("doc.txt"), b"hi").unwrap();
        let mut app =
            App::new(l.path().to_path_buf(), r.path().to_path_buf(), en_config())
                .unwrap();
        // ペインが持つパスと比べる。ペインはフォルダを正規の形に直し、直し方が OS によって違うためである。
        let right_cwd = app.right.active_ref().cwd.clone();
        run_cmd(&mut app, "cp");
        // 右のペインを宛先にした、転送の確認のダイアログが開く。
        match &app.popup {
            Popup::ConfirmTransfer { op, dest, targets, .. } => {
                assert_eq!(*op, PendingOp::Copy);
                assert_eq!(*dest, right_cwd);
                assert_eq!(targets.len(), 1);
            }
            other => panic!("expected a transfer confirm, got {:?}", other),
        }
    }

    #[test]
    fn zip_bundles_the_selection() {
        let (d, mut app) = app_with(&["one.txt", "two.txt"]);
        std::fs::write(d.path().join("one.txt"), b"1").unwrap();
        // 2つとも zip に入るように、両方に印を付ける。
        app.reload_active();
        let paths: Vec<PathBuf> =
            app.active_pane().unwrap().all_entries.iter().map(|e| e.path.clone()).collect();
        for p in paths {
            app.active_pane_mut().unwrap().marks.insert(p);
        }
        run_cmd(&mut app, "zip bundle");
        drain_op(&mut app);
        assert!(d.path().join("bundle.zip").is_file(), "zip created");
        let names: Vec<String> = cian_core::archive::list(&d.path().join("bundle.zip"))
            .unwrap()
            .into_iter()
            .map(|m| m.name)
            .collect();
        for want in ["one.txt", "two.txt"] {
            assert!(names.iter().any(|n| n == want), "{want} is missing: {names:?}");
        }
    }

    #[test]
    fn zip_dash_e_asks_for_a_password_which_is_masked() {
        let (d, mut app) = app_with(&["secret.txt"]);
        app.active_pane_mut().unwrap().cursor = 1; // secret.txt の行（0番目は `..`）
        run_cmd(&mut app, "zip -e locked");
        match &app.popup {
            Popup::TextInput { kind, .. } => {
                assert!(kind.is_secret(), "the password field is a secret");
            }
            other => panic!("expected a password prompt, got {:?}", other),
        }
        // パスワードの欄には、入力した字ではなく「•」が表示される。
        app.handle_key(code(KeyCode::Char('p'))).unwrap();
        app.handle_key(code(KeyCode::Char('w'))).unwrap();
        let shown = render(&mut app, 80, 20).join("\n");
        assert!(shown.contains("••"), "password shown masked:\n{}", shown);
        assert!(!shown.contains(">pw"), "the literal password must not appear");
        let _ = d;
    }

    #[test]
    fn dir_compare_copy_across_reconciles_entries() {
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        std::fs::write(l.path().join("only_left.txt"), b"L").unwrap();
        std::fs::write(l.path().join("both.txt"), b"AAA").unwrap();
        std::fs::write(r.path().join("both.txt"), b"BBB").unwrap();

        let mut app = App::new(
            l.path().to_path_buf(),
            r.path().to_path_buf(),
            en_config(),
        )
        .unwrap();

        // フォルダの比較を、別のスレッドを使わずに直接作る。
        let cancel = Arc::new(AtomicBool::new(false));
        let diff = cian_core::dirdiff::compare(l.path(), r.path(), &cancel, &mut |_| {});
        let find = |app: &App, name: &str| {
            let Popup::DirCompare { entries, .. } = &app.popup else { panic!("not dircompare") };
            entries.iter().position(|e| e.rel.to_string_lossy() == name)
        };
        let set = |app: &mut App, cur: usize| {
            if let Popup::DirCompare { cursor, .. } = &mut app.popup { *cursor = cur; }
        };
        let mk = |app: &mut App, entries: Vec<cian_core::dirdiff::Entry>| {
            app.popup = Popup::DirCompare {
                left: "L".into(), right: "R".into(),
                left_root: l.path().to_path_buf(), right_root: r.path().to_path_buf(),
                entries, cursor: 0, scroll: 0, truncated: false,
            };
        };
        mk(&mut app, diff.entries.clone());

        // only_left.txt は右に無いため、確認なしでコピーされる。左右が同じになり、一覧から消える。
        let i = find(&app, "only_left.txt").unwrap();
        set(&mut app, i);
        app.dir_compare_copy(true);
        assert!(r.path().join("only_left.txt").exists(), "created on the right");
        assert!(find(&app, "only_left.txt").is_none(), "entry reconciled");

        // both.txt は右の中身と違うため、上書きの前に確認する。
        let i = find(&app, "both.txt").unwrap();
        set(&mut app, i);
        app.dir_compare_copy(true);
        assert!(matches!(app.popup, Popup::ConfirmDiffCopy { .. }), "overwrite confirms");
        app.confirm_diff_copy();
        assert_eq!(std::fs::read(r.path().join("both.txt")).unwrap(), b"AAA", "overwritten");

        // 確認を取り消すと、コピーせずに比較の一覧へ戻る。
        mk(&mut app, cian_core::dirdiff::compare(l.path(), r.path(), &cancel, &mut |_| {}).entries);
        std::fs::write(l.path().join("both.txt"), b"CCC").unwrap();
        std::fs::write(r.path().join("both.txt"), b"DDD").unwrap();
        mk(&mut app, cian_core::dirdiff::compare(l.path(), r.path(), &cancel, &mut |_| {}).entries);
        let i = find(&app, "both.txt").unwrap();
        set(&mut app, i);
        app.dir_compare_copy(true);
        app.cancel_diff_copy();
        assert!(matches!(app.popup, Popup::DirCompare { .. }), "comparison restored");
        assert_eq!(std::fs::read(r.path().join("both.txt")).unwrap(), b"DDD", "not copied on cancel");
    }

    #[test]
    fn folder_sync_one_way_copies_source_and_keeps_dest_only() {
        use std::sync::Arc;
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        std::fs::write(l.path().join("only_left.txt"), b"L").unwrap();
        std::fs::write(l.path().join("both.txt"), b"AAA").unwrap();
        std::fs::write(r.path().join("both.txt"), b"BBB").unwrap();
        std::fs::write(r.path().join("only_right.txt"), b"R").unwrap();
        // 左だけにあるフォルダは、中身ごと1件としてコピーされる。
        std::fs::create_dir(l.path().join("newdir")).unwrap();
        std::fs::write(l.path().join("newdir").join("deep.txt"), b"D").unwrap();

        let mut app = App::new(
            l.path().to_path_buf(),
            r.path().to_path_buf(),
            en_config(),
        )
        .unwrap();

        let cancel = Arc::new(AtomicBool::new(false));
        let diff = cian_core::dirdiff::compare(l.path(), r.path(), &cancel, &mut |_| {});
        app.popup = Popup::DirCompare {
            left: "L".into(), right: "R".into(),
            left_root: l.path().to_path_buf(), right_root: r.path().to_path_buf(),
            entries: diff.entries, cursor: 0, scroll: 0, truncated: false,
        };

        // 左から右へ同期する。左にあるものを全部コピーし、右のファイルは削除しない。
        app.dir_compare_sync(true);
        let Popup::ConfirmDirSync { ops, extra, to_right, .. } = &app.popup else {
            panic!("expected a sync confirmation, got {:?}", app.popup);
        };
        assert!(*to_right);
        assert_eq!(*extra, 1, "only_right.txt is destination-only");
        assert_eq!(ops.len(), 3, "only_left.txt + both.txt + newdir/");
        app.confirm_dir_sync();
        assert!(app.op_job.is_some(), "sync runs on the worker");
        let start = Instant::now();
        while app.op_job.is_some() && start.elapsed() < Duration::from_secs(5) {
            app.poll_op_job();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(r.path().join("only_left.txt").exists(), "source-only copied");
        assert_eq!(std::fs::read(r.path().join("both.txt")).unwrap(), b"AAA", "differing overwritten");
        assert_eq!(std::fs::read(r.path().join("newdir").join("deep.txt")).unwrap(), b"D", "subtree copied");
        assert!(r.path().join("only_right.txt").exists(), "destination-only kept, never deleted");

        // もう一度実行しても、同期するものが無い。
        let diff2 = cian_core::dirdiff::compare(l.path(), r.path(), &cancel, &mut |_| {});
        app.popup = Popup::DirCompare {
            left: "L".into(), right: "R".into(),
            left_root: l.path().to_path_buf(), right_root: r.path().to_path_buf(),
            entries: diff2.entries, cursor: 0, scroll: 0, truncated: false,
        };
        app.dir_compare_sync(true);
        assert!(matches!(app.popup, Popup::DirCompare { .. }), "nothing to sync leaves the compare up");
    }

    /// 書庫の中でどのキーを押しても、cian が終了しないことを確かめる。
    /// 書庫の中のパスを通常のフォルダとして読むと失敗し、失敗が画面の処理まで伝わると cian が終了する。
    #[test]
    fn keys_inside_an_archive_never_kill_the_session() {
        let d = tempfile::tempdir().unwrap();
        make_browse_zip(d.path());
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "bundle.zip").unwrap();
        }
        app.activate_selected().unwrap();
        assert!(app.active_pane().unwrap().archive_view().is_some());
        // 全部の行で、a から z と `-` を押す。書庫の中にしか無いパスを、ディスクから読む処理へ渡すキーを探すためである。
        for row in 0..app.active_pane().unwrap().entries.len() {
            app.active_pane_mut().unwrap().cursor = row;
            for c in "abcdefghijklmnopqrstuvwxyz-".chars() {
                assert!(app.handle_key(key(c)).is_ok(), "key {c:?} on row {row} returned an error");
                if app.active_pane().map(|p| p.archive_view().is_none()).unwrap_or(true) {
                    // 書庫を出るキーの後は、書庫に入り直して続ける。
                    app.popup = Popup::None;
                    let pane = app.active_pane_mut().unwrap();
                    if let Some(i) = pane.entries.iter().position(|e| e.name == "bundle.zip") {
                        pane.cursor = i;
                    }
                    app.activate_selected().unwrap();
                }
                app.popup = Popup::None;
            }
        }
    }

    /// 書庫の中では、画面下のキーの案内が書庫用に変わることを確かめる。
    /// 変わらないと、書庫の中で使えないキーが案内に残る。
    #[test]
    fn the_hint_bar_changes_inside_an_archive() {
        let d = tempfile::tempdir().unwrap();
        make_browse_zip(d.path());
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let plain: Vec<&str> = crate::render::key_hints(&app).iter().map(|(k, _)| *k).collect();
        assert!(plain.contains(&"S-J"), "the ordinary bar leads with pane keys");

        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "bundle.zip").unwrap();
        }
        app.activate_selected().unwrap();
        let hints = crate::render::key_hints(&app);
        let keys: Vec<&str> = hints.iter().map(|(k, _)| *k).collect();
        // 上へ移るキーは Backspace と案内する。`-` は初期設定では割り当てが無く、`h` はフォルダの履歴を開く。
        assert!(keys.contains(&"Enter/l") && keys.contains(&"Bksp"), "navigation named: {keys:?}");
        assert!(keys.contains(&"F3"), "member viewing named");
        // 書庫の中の改名は `r` と案内する。F2 はファイルのタブのキーで、書庫の処理には届かない。
        assert!(keys.contains(&"r") && keys.contains(&"d"), "zip is writable, so say so: {keys:?}");
    }

    /// zip で Enter を押すとフォルダのように中へ入り、`..` で上へ移り、最上位からは書庫のファイルに戻ることを確かめる。
    #[test]
    fn enter_browses_into_an_archive_and_out_again() {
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
            let pane = app.active_pane().unwrap();
            assert!(pane.archive_view().is_some(), "entered the archive");
            let names: Vec<&str> = pane.entries.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, vec!["..", "docs", "top.txt"], "root listing");
        }
        // docs/ に入る。
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "docs").unwrap();
        }
        app.activate_selected().unwrap();
        {
            let pane = app.active_pane().unwrap();
            assert_eq!(pane.archive_view().unwrap().1, "docs/");
            let names: Vec<&str> = pane.entries.iter().map(|e| e.name.as_str()).collect();
            assert_eq!(names, vec!["..", "deep", "readme.md"]);
        }
        // `..` で最上位に戻り、出てきたフォルダにカーソルが移る。
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = 0;
        }
        app.activate_selected().unwrap();
        {
            let pane = app.active_pane().unwrap();
            assert_eq!(pane.archive_view().unwrap().1, "");
            assert_eq!(pane.selected().unwrap().name, "docs", "cursor on the dir we left");
        }
        // 最上位の `..` で書庫を出て、zip のファイルにカーソルが移る。
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = 0;
        }
        app.activate_selected().unwrap();
        {
            let pane = app.active_pane().unwrap();
            assert!(pane.archive_view().is_none(), "left the archive");
            assert_eq!(pane.selected().unwrap().name, "bundle.zip");
        }
    }

    /// 書庫の中からのコピーが、表示しているフォルダを起点に、反対側のペインへ取り出されることを確かめる。
    #[test]
    fn copy_out_of_an_archive_extracts_to_the_other_pane() {
        let (l, r, mut app) = app_two_dirs(&[], &[]);
        let zip = make_browse_zip(l.path());
        let _ = zip;
        if let Some(pane) = app.active_pane_mut() {
            let _ = pane.reload();
            pane.cursor = pane.entries.iter().position(|e| e.name == "bundle.zip").unwrap();
        }
        app.activate_selected().unwrap();
        // docs/ に入り、readme.md を反対側へコピーする。
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "docs").unwrap();
        }
        app.activate_selected().unwrap();
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "readme.md").unwrap();
        }
        app.start_transfer(PendingOp::Copy);
        drain_op_job(&mut app);
        assert!(
            r.path().join("readme.md").exists(),
            "extracted relative to docs/, not the whole tree"
        );
        assert!(!r.path().join("docs").exists(), "no rebuilt docs/ directory");

        // フォルダの行は、フォルダの名前を残して中身を全部取り出す。
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = 0; // `..` で最上位へ戻る
        }
        app.activate_selected().unwrap();
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "docs").unwrap();
        }
        app.start_transfer(PendingOp::Copy);
        drain_op_job(&mut app);
        assert!(r.path().join("docs/deep/note.txt").exists(), "subtree extracted");

        // 書庫からの移動は断る。移動には書庫の中の削除も要るためである。断る文に、移動できないと書いてあることを確かめる。
        app.start_transfer(PendingOp::Move);
        let msg = app.message.clone().unwrap_or_default();
        assert!(
            msg.contains("cannot be moved out of") || msg.contains("移動はできません"),
            "{msg}",
        );
    }

    /// 反対側のペインから zip への追加・中の改名・中の削除が、zip と一覧の両方に反映されることを確かめる。
    /// 追加と削除は、書き換える前に確認する。
    #[test]
    fn zip_add_rename_delete_from_the_panes() {
        let (l, r, mut app) = app_two_dirs(&[], &["fresh.txt"]);
        let zip = make_browse_zip(l.path());
        std::fs::write(r.path().join("fresh.txt"), "fresh body").unwrap();
        // 左のペインで、zip の中の docs/ を開く。
        if let Some(pane) = app.active_pane_mut() {
            let _ = pane.reload();
            pane.cursor = pane.entries.iter().position(|e| e.name == "bundle.zip").unwrap();
        }
        app.activate_selected().unwrap();
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "docs").unwrap();
        }
        app.activate_selected().unwrap();

        // 右のペインの fresh.txt を左へコピーし、確認の後に docs/ に入ることを確かめる。
        app.focus(FocusedPane::Right);
        if let Some(pane) = app.active_pane_mut() {
            let _ = pane.reload();
            pane.cursor = pane.entries.iter().position(|e| e.name == "fresh.txt").unwrap();
        }
        app.start_transfer(PendingOp::Copy);
        assert!(
            matches!(app.popup, Popup::ConfirmZipAdd { .. }),
            "asks before writing into the zip: {:?}",
            app.popup
        );
        app.handle_key(key('y')).unwrap();
        drain_op_job(&mut app);
        let names: Vec<String> = cian_core::archive::list(&zip)
            .unwrap()
            .into_iter()
            .map(|m| m.name)
            .collect();
        assert!(names.contains(&"docs/fresh.txt".to_string()), "added under docs/: {names:?}");

        // docs/ を開いたままの左のペインに、追加したファイルが出る。
        app.focus(FocusedPane::Left);
        let listed: Vec<String> =
            app.active_pane().unwrap().entries.iter().map(|e| e.name.clone()).collect();
        assert!(listed.contains(&"fresh.txt".to_string()), "listing refreshed: {listed:?}");

        // 追加したファイルを改名する。
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "fresh.txt").unwrap();
        }
        app.start_rename();
        assert!(
            matches!(&app.popup, Popup::TextInput { kind: InputKind::RenameZipMember { .. }, .. }),
            "member rename prompt: {:?}",
            app.popup
        );
        // 初めから入っている名前を消し、新しい名前を入力して確定する。
        app.handle_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::CONTROL)).unwrap();
        for c in "renamed.txt".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        drain_op_job(&mut app);
        let names: Vec<String> =
            cian_core::archive::list(&zip).unwrap().into_iter().map(|m| m.name).collect();
        assert!(names.contains(&"docs/renamed.txt".to_string()), "renamed: {names:?}");
        assert!(!names.contains(&"docs/fresh.txt".to_string()));

        // 改名したファイルを削除する。
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "renamed.txt").unwrap();
        }
        app.start_delete();
        assert!(matches!(app.popup, Popup::ConfirmZipDelete { .. }), "{:?}", app.popup);
        app.handle_key(key('y')).unwrap();
        drain_op_job(&mut app);
        let names: Vec<String> =
            cian_core::archive::list(&zip).unwrap().into_iter().map(|m| m.name).collect();
        assert!(!names.contains(&"docs/renamed.txt".to_string()), "deleted: {names:?}");
        // 触っていないファイルは、3回の書き換えの後も残る。
        assert!(names.contains(&"docs/deep/note.txt".to_string()));
        assert!(names.contains(&"top.txt".to_string()));
    }

    #[test]
    fn f3_on_an_archive_lists_it_instead() {
        let d = tempfile::tempdir().unwrap();
        {
            use std::io::Write as _;
            let f = std::fs::File::create(d.path().join("a.zip")).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let o: zip::write::FileOptions<()> = zip::write::FileOptions::default();
            w.start_file("inside.txt", o).unwrap();
            w.write_all(b"hi").unwrap();
            w.finish().unwrap();
        }
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.handle_key(code(KeyCode::F(3))).unwrap();
        let Popup::Archive { members, .. } = &app.popup else {
            panic!("expected the archive list, got {:?}", app.popup)
        };
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].name, "inside.txt");
    }

    #[test]
    fn extracting_sends_the_members_to_the_other_pane() {
        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        {
            use std::io::Write as _;
            let f = std::fs::File::create(src.path().join("a.zip")).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let o: zip::write::FileOptions<()> = zip::write::FileOptions::default();
            w.start_file("inside.txt", o).unwrap();
            w.write_all(b"hi").unwrap();
            w.finish().unwrap();
        }
        let mut app = App::new(
            src.path().to_path_buf(),
            out.path().to_path_buf(),
            en_config(),
        )
        .unwrap();

        app.handle_key(code(KeyCode::F(3))).unwrap();
        app.extract_from_archive(true);
        assert!(app.op_job.is_some(), "extraction runs on the worker");

        let start = Instant::now();
        while app.op_job.is_some() && start.elapsed() < Duration::from_secs(5) {
            app.poll_op_job();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(std::fs::read_to_string(out.path().join("inside.txt")).unwrap(), "hi");
        // 取り出した先も、ほかの転送と同じく宛先の履歴に残る。
        assert!(app.dest_history.iter().any(|p| p.file_name() == out.path().file_name()));
    }

/// cian が開ける書庫だけに、書庫のアイコンと色が付くことを確かめる。開けない `.7z` に付くと、利用者が開けると誤解する。
/// 並びがウィンドウ版と違う場合は、cian-core の `the_archive_look_matches_what_can_be_opened` が失敗する。
#[test]
fn only_archives_cian_can_open_look_like_archives() {
    fn entry(name: &str) -> cian_core::Entry {
        // 名前だけで判定するため、ファイルが無くてもよい。
        cian_core::Entry::remote(name, name, false, 0, false)
    }
    // アイコンは Nerd Font がある場合だけ調べる。無い場合は `icon_for` が空を返し、色だけが出るためである。
    const ARCHIVE_ICON: &str = "\u{f1c6}";
    let icons = crate::theme::nerd_fonts();
    for name in ["a.zip", "a.jar", "a.xpi", "a.whl", "a.epub", "a.tar", "a.tgz", "a.tar.gz"] {
        let e = entry(name);
        assert_eq!(crate::render::kind_for(&e), crate::render::FileKind::Archive, "{name} の色");
        if icons {
            assert_eq!(crate::render::icon_for(&e), ARCHIVE_ICON, "{name} のアイコン");
        }
    }
    for name in ["a.7z", "a.rar", "a.bz2", "a.xz", "a.zst", "a.gz"] {
        let e = entry(name);
        assert_ne!(crate::render::kind_for(&e), crate::render::FileKind::Archive, "{name} の色");
        if icons {
            assert_ne!(
                crate::render::icon_for(&e),
                ARCHIVE_ICON,
                "{name} は開けないのに、書庫のアイコンが付いている"
            );
        }
    }
}
