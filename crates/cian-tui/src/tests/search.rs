//! 検索・grep・絞り込み・パスへの移動の試験。

use super::*;

    /// Backspace in a search listing means the same as Esc. A set of results
    /// has no parent directory to climb to, so climbing to one is a surprise.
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
        app.handle_key(key('p')).unwrap(); // panelize
        assert!(app.active_pane().unwrap().is_flat(), "the pane is a result listing");

        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert!(!app.active_pane().unwrap().is_flat(), "back to a folder");
        assert_eq!(
            app.active_pane().unwrap().cwd.canonicalize().unwrap(),
            p.canonicalize().unwrap(),
            "the same folder, not its parent",
        );
    }

    /// A walk stopped by the cap used to say nothing, so a file that was
    /// really there simply was not in the list — the finder looked wrong
    /// rather than full.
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
        // Counts include the synthetic `..` row, so a 3-file dir lists 4.
        assert_eq!(app.active_pane().unwrap().entries.len(), 4);

        app.handle_key(key('/')).unwrap();
        assert_eq!(app.mode, Mode::Filter);

        app.handle_key(key('r')).unwrap();
        app.handle_key(key('s')).unwrap();
        assert_eq!(app.active_pane().unwrap().entries.len(), 3);

        // Backspace widens the match: "r" still excludes gamma.txt.
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert_eq!(app.active_pane().unwrap().entries.len(), 3);

        // Emptying the buffer restores the full listing.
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
        // `..` plus the one match survives the filter.
        assert_eq!(app.active_pane().unwrap().entries.len(), 2, "filter should survive Enter");

        // Esc in normal mode drops the narrowing.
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
        // jump_to canonicalises, so compare on the final component.
        assert_eq!(app.active_pane().unwrap().cwd.file_name().unwrap(), "sub");
        // entries[0] is the `..` row; the first real entry follows it.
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

    /// Paths get typed after copying them out of a shell or an address bar,
    /// which is where these forms come from.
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
        // Surrounding quotes, as pasted from a shell.
        let quoted = format!("\"{}\"", sub.display());
        assert_eq!(expand_path(&quoted), sub);

        // An unset variable is left alone rather than silently becoming empty.
        assert_eq!(expand_path("$CIAN_NOT_SET_ANYWHERE"), PathBuf::from("$CIAN_NOT_SET_ANYWHERE"));
        std::env::remove_var("CIAN_TEST_BASE");
    }

    #[test]
    fn ctrl_digit_no_longer_jumps_file_tabs() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        app.left.add_clone().unwrap(); // now 2 tabs, active 1
        // Ctrl+1 used to select tab 0; it must not any more.
        app.handle_key(KeyEvent::new(KeyCode::Char('1'), KeyModifiers::CONTROL)).unwrap();
        assert_eq!(app.left.active, 1, "Ctrl+1 is no longer a tab jump");
    }

    #[test]
    fn search_arrows_step_through_the_matches() {
        let (_d, mut app) = app_with(&["a1.txt", "a2.txt", "zzz.txt"]);
        // Sorted: a1, a2, zzz.
        app.handle_key(code(KeyCode::Char('f'))).unwrap(); // search
        app.handle_key(code(KeyCode::Char('a'))).unwrap(); // matches a1, a2
        app.handle_key(code(KeyCode::Down)).unwrap();
        let first = app.active_pane().unwrap().cursor;
        assert!(app.active_pane().unwrap().entries[first].name.contains('a'));
        app.handle_key(code(KeyCode::Down)).unwrap();
        let second = app.active_pane().unwrap().cursor;
        assert_ne!(first, second, "Down moved to the other match");
        assert!(app.active_pane().unwrap().entries[second].name.contains('a'));
    }

/// With the listing narrowed, Backspace un-narrows it rather than walking off.
mod backspace_undoes_the_filter_first {
    use super::*;

    /// A directory with a `sub/` to climb down from, and files to filter.
    fn filtered() -> (tempfile::TempDir, App) {
        let (d, mut app) = app_with(&["sample-a.txt", "sample-b.txt", "other.txt"]);
        std::fs::create_dir(d.path().join("sub")).unwrap();
        app.reload_both();
        // `/sample` then Enter: the pane keeps the narrowing and the keys go
        // back to normal, which is the state this is about.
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

    /// The `parent` action means "up" and nothing else, and still does — it is
    /// what the ↑ button presses and what `cian.set_keymap("-", "parent")`
    /// binds. Only the key shaped like "back" learned to peel.
    #[test]
    fn the_parent_action_still_goes_straight_up() {
        let (d, mut app) = filtered();
        let here = app.active_pane().unwrap().cwd.clone();
        app.execute_action(crate::Action::Parent).unwrap();
        assert_ne!(app.active_pane().unwrap().cwd, here, "it climbed");
        drop(d);
    }

    /// The typed filter is forgotten too, so `/` starts a fresh word rather
    /// than resuming the one that was just abandoned.
    #[test]
    fn the_typed_word_is_forgotten_with_it() {
        let (_d, mut app) = filtered();
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert!(app.filter_buffer.is_empty(), "{:?}", app.filter_buffer);
    }
}
