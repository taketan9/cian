//! 検索・grep・絞り込み・パスへの移動の試験。

use super::*;

    /// 検索結果の一覧で Backspace を押すと、元のフォルダに戻ることを確かめる。
    /// 検索結果には親フォルダが無く、上へ移ると利用者は無関係な場所に出てしまうためである。
    #[test]
    fn backspace_leaves_a_search_listing_rather_than_wandering_off() {
        let d = tempfile::tempdir().unwrap();
        let sub = d.path().join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("hit.txt"), "x\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p.clone(), en_config()).unwrap();

        app.start_find("hit", cian_core::search::Mode::Name);
        drain_find(&mut app);
        app.handle_key(key('p')).unwrap(); // 結果をペインに一覧として表示する
        assert!(app.active_pane().unwrap().is_flat(), "the pane is a result listing");

        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert!(!app.active_pane().unwrap().is_flat(), "back to a folder");
        assert_eq!(
            app.active_pane().unwrap().cwd.canonicalize().unwrap(),
            p.canonicalize().unwrap(),
            "the same folder, not its parent",
        );
    }

    /// ファイルを探す処理が件数の上限で止まった場合に、上限で止まったことを表示するのを確かめる。
    /// 表示が無いと、実在するファイルが一覧に無い理由が利用者に分からない。
    #[test]
    fn a_finder_that_gave_up_early_says_so() {
        let (d, mut app) = app_with(&["a.txt"]);
        for i in 0..20 {
            std::fs::write(d.path().join(format!("f{i}.txt")), b"").unwrap();
        }
        let root = d.path().to_path_buf();
        app.open_palette_for_test();
        app.start_file_scan_for_test(root, 5);
        drain_file_scan(&mut app);
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains('5') || said.contains("first"), "it owned up: {said:?}");
    }

    #[test]
    fn slash_filters_the_listing_incrementally() {
        let (_d, mut app) = app_with(&["alpha.rs", "beta.rs", "gamma.txt"]);
        // 件数は `..` の行を含むため、3つのファイルがあるフォルダでは4件になる。
        assert_eq!(app.active_pane().unwrap().entries.len(), 4);

        app.handle_key(key('/')).unwrap();
        assert_eq!(app.mode, Mode::Filter);

        app.handle_key(key('r')).unwrap();
        app.handle_key(key('s')).unwrap();
        assert_eq!(app.active_pane().unwrap().entries.len(), 3);

        // Backspace で条件が緩む。「r」だけでも gamma.txt は含まれない。
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert_eq!(app.active_pane().unwrap().entries.len(), 3);

        // 入力欄が空になると、全部の行に戻る。
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert_eq!(app.filter_buffer, "");
        assert_eq!(app.active_pane().unwrap().entries.len(), 4);
    }

    #[test]
    fn enter_keeps_the_filter_and_esc_clears_it() {
        let (_d, mut app) = app_with(&["a.txt", "b.md"]);

        app.handle_key(key('/')).unwrap();
        app.handle_key(key('m')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.mode, Mode::Normal);
        // 絞り込みの後に、`..` と一致した1件が残る。
        assert_eq!(app.active_pane().unwrap().entries.len(), 2, "filter should survive Enter");

        // 通常モードの Esc で絞り込みを解除する。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(app.active_pane().unwrap().entries.len(), 3);
    }

    #[test]
    fn esc_while_filtering_restores_the_full_list() {
        let (_d, mut app) = app_with(&["a.txt", "b.md"]);
        app.handle_key(key('/')).unwrap();
        app.handle_key(key('m')).unwrap();
        assert_eq!(app.active_pane().unwrap().entries.len(), 2, "`..` plus the match");
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.active_pane().unwrap().entries.len(), 3);
    }

    #[test]
    fn a_typed_directory_is_entered() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub").join("inner.txt"), b"x").unwrap();
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        let target = dir.path().join("sub");
        app.finish_jump_path(&target.display().to_string()).unwrap();
        // jump_to はパスを正規の形に直すため、最後の名前だけを比べる。
        assert_eq!(app.active_pane().unwrap().cwd.file_name().unwrap(), "sub");
        // entries[0] は `..` の行で、実際のファイルは次の行から始まる。
        assert_eq!(app.active_pane().unwrap().entries[1].name, "inner.txt");
    }

    #[test]
    fn a_path_that_does_not_exist_says_so_and_stays_put() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let before = app.active_pane().unwrap().cwd.clone();
        app.finish_jump_path("/no/such/place/at/all").unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, before, "must not move");
        assert!(app.message.as_deref().unwrap_or("").contains("no such path"));
    }

    /// 環境変数・`~`・引用符を含むパスを展開することを確かめる。
    /// シェルやアドレスバーからコピーしたパスを、利用者がそのまま貼り付けられるようにするためである。
    #[test]
    fn typed_paths_expand_env_vars_tildes_and_quotes() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        std::env::set_var("CIAN_TEST_BASE", dir.path());

        for form in [
            "$CIAN_TEST_BASE/sub",
            "${CIAN_TEST_BASE}/sub",
            "%CIAN_TEST_BASE%/sub",
        ] {
            assert_eq!(expand_path(form), sub, "failed to expand {:?}", form);
        }
        // シェルからコピーした場合のように、前後に引用符が付いた形である。
        let quoted = format!("\"{}\"", sub.display());
        assert_eq!(expand_path(&quoted), sub);

        // 設定されていない変数は、空にせず元の字のまま残す。空にすると、別の場所を指すパスになるためである。
        assert_eq!(expand_path("$CIAN_NOT_SET_ANYWHERE"), PathBuf::from("$CIAN_NOT_SET_ANYWHERE"));
        std::env::remove_var("CIAN_TEST_BASE");
    }

    #[test]
    fn ctrl_digit_no_longer_jumps_file_tabs() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        app.left.add_clone().unwrap(); // タブが2つになり、今のタブは 1 である
        // Ctrl+1 は、ファイルのタブを切り替えない。
        app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(app.left.active, 1, "Ctrl+1 is no longer a tab jump");
    }

    #[test]
    fn search_arrows_step_through_the_matches() {
        let (_d, mut app) = app_with(&["a1.txt", "a2.txt", "zzz.txt"]);
        // 並びは a1・a2・zzz の順である。
        app.handle_key(code(KeyCode::Char('f'))).unwrap(); // 検索を始める
        app.handle_key(code(KeyCode::Char('a'))).unwrap(); // a1 と a2 に一致する
        app.handle_key(code(KeyCode::Down)).unwrap();
        let first = app.active_pane().unwrap().cursor;
        assert!(app.active_pane().unwrap().entries[first].name.contains('a'));
        app.handle_key(code(KeyCode::Down)).unwrap();
        let second = app.active_pane().unwrap().cursor;
        assert_ne!(first, second, "Down moved to the other match");
        assert!(app.active_pane().unwrap().entries[second].name.contains('a'));
    }

/// 一覧を絞り込んでいる間の Backspace は、上のフォルダへ移らずに絞り込みを解除する。
mod backspace_undoes_the_filter_first {
    use super::*;

    /// 下りられる `sub/` と、絞り込みに使うファイルを持つフォルダを作る。
    fn filtered() -> (tempfile::TempDir, App) {
        let (d, mut app) = app_with(&["sample-a.txt", "sample-b.txt", "other.txt"]);
        std::fs::create_dir(d.path().join("sub")).unwrap();
        app.reload_both();
        // `/sample` の後に Enter を押し、絞り込みを残したまま通常モードに戻した状態にする。
        app.handle_key(key('/')).unwrap();
        for c in "sample".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.mode, Mode::Normal, "Enter kept the filter and left filter mode");
        let showing = &app.active_pane().unwrap().entries;
        assert!(
            showing.iter().all(|e| e.is_parent || e.name.contains("sample")),
            "only the matches are left (and `..`, which is always a way out): {:?}",
            showing.iter().map(|e| e.name.clone()).collect::<Vec<_>>(),
        );
        assert!(showing.iter().any(|e| e.name == "sample-a.txt"), "the matches are there");
        let narrowed = showing.len();
        let _ = narrowed;
        (d, app)
    }

    #[test]
    fn it_widens_the_listing_and_stays_put() {
        let (d, mut app) = filtered();
        let here = app.active_pane().unwrap().cwd.clone();
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, here, "the directory did not change");
        assert!(app.active_pane().unwrap().filter.is_empty(), "the filter is gone");
        assert!(
            app.active_pane().unwrap().entries.iter().any(|e| e.name == "other.txt"),
            "the whole listing is back",
        );
        drop(d);
    }

    #[test]
    fn a_second_backspace_then_goes_up_as_it_always_did() {
        let (d, mut app) = filtered();
        let here = app.active_pane().unwrap().cwd.clone();
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert_ne!(app.active_pane().unwrap().cwd, here, "the second one climbed");
        drop(d);
    }

    #[test]
    fn with_no_filter_it_climbs_straight_away() {
        let (d, mut app) = app_with(&["a.txt"]);
        let here = app.active_pane().unwrap().cwd.clone();
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert_ne!(app.active_pane().unwrap().cwd, here, "nothing to undo, so it went up");
        drop(d);
    }

    /// `parent` の操作は、絞り込みの有無に関わらず上のフォルダへ移ることを確かめる。
    /// 「↑」のボタンと `cian.set_keymap("-", "parent")` も使う操作で、絞り込みを解除するのは Backspace だけである。
    #[test]
    fn the_parent_action_still_goes_straight_up() {
        let (d, mut app) = filtered();
        let here = app.active_pane().unwrap().cwd.clone();
        app.execute_action(crate::Action::Parent).unwrap();
        assert_ne!(app.active_pane().unwrap().cwd, here, "it climbed");
        drop(d);
    }

    /// 絞り込みの入力欄も空になることを確かめる。残ると、次の `/` が前の語の続きから始まる。
    #[test]
    fn the_typed_word_is_forgotten_with_it() {
        let (_d, mut app) = filtered();
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert!(app.filter_buffer.is_empty(), "{:?}", app.filter_buffer);
    }
}
