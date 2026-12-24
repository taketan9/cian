//! ファイル操作（コピー・移動・削除・名前の変更・取り消し）の試験。

use super::*;

    #[test]
    fn per_key_overrides_apply_on_top_of_a_preset() {
        let t = cian_lua::Theme {
            preset: Some("solarized-light".into()),
            accent: Some("#ff0000".into()),
            ..Default::default()
        };
        let (c, errors) = resolve_theme(&t, Lang::En);
        assert!(errors.is_empty());
        assert_eq!(c.accent, Color::Rgb(255, 0, 0), "override wins");
        assert_eq!(c.base_bg, Some(Color::Rgb(0xfd, 0xf6, 0xe3)), "rest stays solarized");
    }

    /// `:bulkrename` の一覧を編集すると、実際のファイルの名前が変わることを確かめる。
    /// a と b の入れ替えも試す。1つずつ順に変える方法では、名前が衝突して片方を失うためである。
    #[test]
    fn editor_rename_applies_the_edited_list_even_swaps() {
        let (d, mut app) = app_with(&["a.txt", "b.txt", "keep.txt"]);
        app.start_editor_rename();
        let edit = app.pending_edit.take().expect("list queued for the editor");
        let (dir, names) = match &edit.kind {
            crate::edit::EditKind::BulkRename { dir, names } => (dir.clone(), names.clone()),
            _ => panic!("queued as a plain edit"),
        };
        assert_eq!(names, vec!["a.txt", "b.txt", "keep.txt"], "the pane's listing, in order");

        // エディタでの編集の代わりに、a と b を入れ替え、keep は変えずに書き込む。
        std::fs::write(&edit.path, "b.txt\na.txt\nkeep.txt\n").unwrap();
        app.finish_editor_rename(&edit.path, &dir, &names);

        assert!(d.path().join("a.txt").exists() && d.path().join("b.txt").exists());
        assert!(d.path().join("keep.txt").exists());
        assert!(!edit.path.exists(), "the temp list is cleaned up");
        // 名前を変える途中の一時ファイルが残っていない。
        let leftovers: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".cian-rename-"))
            .collect();
        assert!(leftovers.is_empty(), "no staging temp files remain");
    }

    /// マークしたファイルだけが一覧に載り、一覧の外にあるファイルの名前へは変えられないことを確かめる。
    /// 一覧の中の重複の検査では見つからないため、ディスクの検査で全部を止めないと、ほかのファイルを上書きする。
    #[test]
    fn editor_rename_refuses_to_clobber_a_bystander() {
        let (d, mut app) = app_with(&["a.txt", "keep.txt"]);
        {
            let p = app.active_pane_mut().unwrap();
            let i = p.entries.iter().position(|e| e.name == "a.txt").unwrap();
            p.set_mark_at(i);
        }
        app.start_editor_rename();
        let edit = app.pending_edit.take().unwrap();
        let (dir, names) = match &edit.kind {
            crate::edit::EditKind::BulkRename { dir, names } => (dir.clone(), names.clone()),
            _ => panic!(),
        };
        assert_eq!(names, vec!["a.txt"], "marks narrow the list");

        // エディタでの編集の代わりに、a.txt を、マークしていない keep.txt の名前に変える。
        std::fs::write(&edit.path, "keep.txt\n").unwrap();
        app.finish_editor_rename(&edit.path, &dir, &names);
        assert!(
            d.path().join("a.txt").exists() && d.path().join("keep.txt").exists(),
            "clobber rejected, both files untouched"
        );
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains("exists") || msg.contains("存在"), "says why: {msg}");
    }

    /// `:chmod` が、成功と失敗の両方の件数を伝えることを確かめる。
    /// Windows にはモードのビットが無く、成功と失敗が混ざる結果を作れないため、Unix だけで試す。
    #[cfg(unix)]
    #[test]
    fn chmod_reports_both_halves() {
        let (d, mut app) = app_with(&["a.txt", "b.txt", "gone.txt"]);
        {
            let pane = app.active_pane_mut().unwrap();
            let _ = pane.reload();
            for name in ["a.txt", "b.txt", "gone.txt"] {
                let i = pane.entries.iter().position(|e| e.name == name).unwrap();
                pane.set_mark_at(i);
            }
        }
        std::fs::remove_file(d.path().join("gone.txt")).unwrap();

        run_cmd(&mut app, "chmod 644");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains('2'), "two changed: {said:?}");
        assert!(said.contains('1') && said.to_lowercase().contains("fail"), "one did not: {said:?}");
    }

    /// 全部が失敗した場合に、0件の成功として伝えないことを確かめる。
    #[test]
    fn readonly_does_not_report_success_when_nothing_worked() {
        let (d, mut app) = app_with(&["gone.txt"]);
        {
            let pane = app.active_pane_mut().unwrap();
            let _ = pane.reload();
            let i = pane.entries.iter().position(|e| e.name == "gone.txt").unwrap();
            pane.set_mark_at(i);
        }
        std::fs::remove_file(d.path().join("gone.txt")).unwrap();

        run_cmd(&mut app, "readonly on");
        let said = app.message.clone().unwrap_or_default();
        assert!(
            said.to_lowercase().contains("fail") || said.contains("失敗"),
            "it said the truth rather than \"on 0 item(s)\": {said:?}",
        );
    }

    /// 操作の実行中に次の操作を頼むと、断らずに順番を待ち、前の操作が終わると自動で始まることを確かめる。
    #[test]
    fn a_second_op_queues_and_runs_after_the_first() {
        use std::sync::atomic::AtomicUsize;
        let (_d, mut app) = app_with(&[]);
        let order = Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
        let (o1, o2) = (Arc::clone(&order), Arc::clone(&order));
        let _ = AtomicUsize::new(0);
        app.start_op("copying", move |_ctl| {
            std::thread::sleep(Duration::from_millis(80));
            o1.lock().unwrap().push(1);
            OpReport { ok: 1, ..Default::default() }
        });
        app.start_op("copying", move |_ctl| {
            o2.lock().unwrap().push(2);
            OpReport { ok: 1, ..Default::default() }
        });
        assert_eq!(app.op_queue.len(), 1, "second op waits in line");
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains("queued") || msg.contains("キュー"), "{msg}");
        // 実行中の操作を終わらせる。待っていた操作が、自動で始まって終わる。
        for _ in 0..600 {
            app.poll_op_job();
            if app.op_job.is_none() && app.op_queue.is_empty() && order.lock().unwrap().len() == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(*order.lock().unwrap(), vec![1, 2], "ran in order, automatically");
    }

    /// 失敗した転送は自動でやり直し、手元のファイルの操作はやり直さないことを確かめる。
    #[test]
    fn transfers_auto_retry_on_failure() {
        use std::sync::atomic::AtomicUsize;
        let (_d, mut app) = app_with(&[]);
        let runs = Arc::new(AtomicUsize::new(0));
        let r = Arc::clone(&runs);
        app.start_op("uploading", move |_ctl| {
            let n = r.fetch_add(1, Ordering::SeqCst);
            if n == 0 {
                let mut rep = OpReport::default();
                rep.note_error("connection reset".to_string());
                rep
            } else {
                OpReport { ok: 1, ..Default::default() }
            }
        });
        drain_op_job(&mut app);
        assert_eq!(runs.load(Ordering::SeqCst), 2, "one failure, one successful retry");

        // 手元の操作は、同じ形で失敗しても1回しか実行されない。
        let runs = Arc::new(AtomicUsize::new(0));
        let r = Arc::clone(&runs);
        app.start_op("copying", move |_ctl| {
            r.fetch_add(1, Ordering::SeqCst);
            let mut rep = OpReport::default();
            rep.note_error("nope".to_string());
            rep
        });
        drain_op_job(&mut app);
        assert_eq!(runs.load(Ordering::SeqCst), 1, "local failures are not retried");
    }

    /// 中止に応じない操作を切り離すと、スレッドが止まったままでも、待っている操作が進むことを確かめる。
    #[test]
    fn an_abandoned_op_frees_the_queue() {
        let (_d, mut app) = app_with(&[]);
        // 応答しないシステムコールの代わりに、ずっと待ち続ける処理を使う。
        let (_hold_tx, hold_rx) = std::sync::mpsc::channel::<()>();
        let hold = std::sync::Mutex::new(Some(hold_rx));
        app.start_op("uploading", move |_ctl| {
            if let Some(rx) = hold.lock().unwrap().take() {
                let _ = rx.recv(); // `_hold_tx` を試験が持つため、終わらない
            }
            OpReport::default()
        });
        let ran = Arc::new(std::sync::Mutex::new(false));
        let flag = Arc::clone(&ran);
        app.start_op("copying", move |_ctl| {
            *flag.lock().unwrap() = true;
            OpReport { ok: 1, ..Default::default() }
        });
        assert_eq!(app.op_queue.len(), 1);
        // 中止を頼んでも応じないため、切り離す。
        app.cancel_op_job();
        assert!(app.op_job.as_ref().unwrap().cancel_requested.is_some());
        app.abandon_op();
        assert!(app.message.clone().unwrap_or_default().contains("abandon")
            || app.message.clone().unwrap_or_default().contains("見捨て"));
        drain_op_job(&mut app);
        assert!(*ran.lock().unwrap(), "the queued op ran despite the wedged one");
    }

    /// バックアップ権限でのやり直しも断られた場合に、管理者への昇格の提案まで進めることを確かめる。
    /// 昇格は最後の提案である。昇格の後も転送の記録を残すと、UAC を断るたびに同じ確認が出続ける。
    #[test]
    fn the_backup_retry_leaves_the_elevation_offer_reachable() {
        let (d, mut app) = app_with(&["a.rs"]);
        let make = |how| {
            crate::transfer_retry_popup(
                PendingOp::Copy,
                vec![d.path().join("a.rs")],
                d.path().join("dest"),
                Conflict::Skip,
                how,
                "Access is denied (os error 5)".into(),
            )
        };

        app.popup = make(crate::RetryHow::Backup);
        assert!(app.pending_elevation.is_none(), "the handler took it to raise this");
        app.run_backup_transfer();
        assert!(
            app.pending_elevation.is_some(),
            "robocopy being refused too must still have something to offer",
        );

        app.popup = make(crate::RetryHow::Elevate);
        app.run_elevated_transfer();
        assert!(app.pending_elevation.is_none(), "elevation is the last offer");
    }

    #[test]
    fn copy_then_paste_duplicates_into_the_other_directory() {
        let (_l, r, mut app) = app_two_dirs(&["doc.txt"], &[]);
        app.focus(FocusedPane::Left);
        app.run_menu_item(MenuItem::Copy).unwrap();
        assert!(app.file_clip.is_some());

        app.focus(FocusedPane::Right);
        app.run_menu_item(MenuItem::Paste).unwrap();

        assert!(r.path().join("doc.txt").exists(), "file should have been pasted");
        // コピーは、別の場所にも貼り付けられるように残る。
        assert!(app.file_clip.is_some(), "copy should survive its paste");
    }

    #[test]
    fn cut_then_paste_moves_and_empties_the_clipboard() {
        let (l, r, mut app) = app_two_dirs(&["move_me.txt"], &[]);
        app.focus(FocusedPane::Left);
        app.run_menu_item(MenuItem::Cut).unwrap();

        app.focus(FocusedPane::Right);
        app.run_menu_item(MenuItem::Paste).unwrap();

        assert!(r.path().join("move_me.txt").exists(), "should exist at destination");
        assert!(!l.path().join("move_me.txt").exists(), "should be gone from source");
        assert!(app.file_clip.is_none(), "a cut is consumed by its paste");
    }

    /// `y` と `Ctrl+V` が、どちらも貼り付けの処理へ進むことを確かめる。`AlreadyHere` の文言は貼り付けの処理だけが出す。
    /// cian のクリップボードを埋めておくと OS 側は読まれないため、OS のクリップボードの中身で結果が変わらない。
    #[test]
    fn y_and_ctrl_v_both_paste() {
        let ctrl_v = KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL);
        for trigger in [key('y'), ctrl_v] {
            let (_l, _r, mut app) = app_two_dirs(&["a.txt"], &[]);
            app.focus(FocusedPane::Right); // 空の右ペインに貼り付ける
            // 貼り付け先と同じフォルダのパスを入れる。`plan` は親のパスだけを比べるため、ファイルは作らない。
            // 親はペインの `cwd` から取る。`TempDir` のパスはリンクを解決した `cwd` と字が違い、別のフォルダと判定される。
            let dest = app.active_pane().unwrap().cwd.clone();
            app.file_clip = Some(FileClipboard {
                paths: vec![dest.join("ghost.txt")],
                op: ClipOp::Copy,
            });
            app.handle_key(trigger).unwrap();
            assert_eq!(
                app.message.as_deref(),
                Some("already in this directory"),
                "paste ran for {trigger:?}",
            );
        }
    }

    /// クリップボードの普通の文字列を、パスとして扱わないことを確かめる。
    /// OS に問い合わせると、文字列が `/hello` のようなパスの形で返る場合があるためである。
    #[test]
    fn clipboard_candidates_that_do_not_exist_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.txt");
        std::fs::write(&real, b"x").unwrap();

        let kept = keep_existing(vec![
            real.clone(),
            PathBuf::from("/just some copied text"),
            dir.path().to_path_buf(),
            PathBuf::from(""),
        ]);
        assert_eq!(kept, vec![real, dir.path().to_path_buf()], "only real entries survive");
        assert!(keep_existing(Vec::new()).is_empty());
    }

    #[test]
    fn attributes_lines_show_a_size_for_a_file() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("data.bin");
        std::fs::write(&f, vec![0u8; 2048]).unwrap();
        let (_d2, app) = app_with(&["a.txt"]);
        let lines = app.attributes_lines(&[f], 40);
        // ファイルの行に、読みやすい単位のサイズが出る。
        assert!(lines.iter().any(|l| l.contains("data.bin") && (l.contains("2.0K") || l.contains("2K") || l.contains("2048"))),
            "size shown: {lines:?}");
    }

    /// ファイルのパスを入力すると、カーソルがファイルの行へ移ることを確かめる。
    #[test]
    fn a_typed_file_moves_the_cursor_to_it() {
        let dir = tempfile::tempdir().unwrap();
        for n in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(dir.path().join(n), b"x").unwrap();
        }
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        let target = dir.path().join("c.txt");
        app.finish_jump_path(&target.display().to_string()).unwrap();
        let pane = app.active_pane().unwrap();
        assert_eq!(pane.selected().unwrap().name, "c.txt");
    }

    #[test]
    fn mkdir_makes_a_directory_and_dash_p_makes_the_chain() {
        let (d, mut app) = app_with(&["existing.txt"]);
        run_cmd(&mut app, "mkdir fresh");
        assert!(d.path().join("fresh").is_dir());
        // 親のフォルダが無い `mkdir` は失敗し、状態行で伝える。
        run_cmd(&mut app, "mkdir a/b/c");
        assert!(!d.path().join("a/b/c").exists());
        assert!(app.message.as_deref().unwrap().to_lowercase().contains("mkdir"));
        // `-p` を付けると、途中のフォルダもすべて作る。
        run_cmd(&mut app, "mkdir -p a/b/c");
        assert!(d.path().join("a/b/c").is_dir());
        // 一覧を更新しなくても、新しい項目が出る。
        assert!(app.active_pane().unwrap().all_entries.iter().any(|e| e.name == "fresh"));
    }

    #[test]
    fn touch_creates_a_file_that_appears_in_the_listing() {
        let (d, mut app) = app_with(&["a.txt"]);
        run_cmd(&mut app, "touch new.log");
        assert!(d.path().join("new.log").is_file());
        assert!(app.active_pane().unwrap().all_entries.iter().any(|e| e.name == "new.log"));
    }

    #[test]
    fn mv_with_a_path_renames_a_single_file() {
        let (d, mut app) = app_with(&["old.txt", "z.txt"]);
        // 0番目は `..` の行のため、最初のファイルの old.txt にカーソルを置く。
        app.active_pane_mut().unwrap().cursor = 1;
        let first = app.active_pane().unwrap().selected().unwrap().name.clone();
        run_cmd(&mut app, &format!("mv {}", d.path().join("renamed.txt").display()));
        assert!(d.path().join("renamed.txt").is_file(), "moved to the new name");
        assert!(!d.path().join(&first).exists(), "original is gone");
    }

    #[test]
    fn chmod_field_parses_octal() {
        use crate::parse_chmod;
        assert_eq!(parse_chmod("777", Lang::En), (Some(0o777), None));
        assert_eq!(parse_chmod(" 644 ", Lang::En), (Some(0o644), None));
        assert_eq!(parse_chmod("", Lang::En), (None, None)); // blank = keep
        assert!(parse_chmod("999", Lang::En).1.is_some(), "8/9 are not octal");
        assert!(parse_chmod("rwx", Lang::En).1.is_some(), "symbolic not accepted");
    }

    #[test]
    fn touch_stamps_the_selection_and_still_makes_a_file_when_named() {
        let d = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(d.path()).unwrap();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        std::fs::create_dir(dir.join("sub")).unwrap();
        // 1時間前の時刻にする。時刻の刻みが粗いファイルシステムでも、現在の時刻と見分けるためである。
        let old = filetime::FileTime::from_unix_time(
            filetime::FileTime::now().unix_seconds() - 3600,
            0,
        );
        for p in [dir.join("a.txt"), dir.join("sub")] {
            filetime::set_file_times(&p, old, old).unwrap();
        }

        let mut app = App::new(dir.clone(), dir.clone(), en_config()).unwrap();
        // `touch(1)` と同じく、フォルダの時刻も変わる。フォルダは、ファイルを開いて時刻を変える方法では扱えない。
        for name in ["a.txt", "sub"] {
            let i = app.active_pane().unwrap().entries.iter().position(|e| e.name == name).unwrap();
            app.active_pane_mut().unwrap().cursor = i;
            app.handle_key(code(KeyCode::Char(' '))).unwrap();
        }
        app.command_buffer = "touch".into();
        app.run_command();
        for name in ["a.txt", "sub"] {
            let meta = std::fs::metadata(dir.join(name)).unwrap();
            let secs = filetime::FileTime::from_last_modification_time(&meta).unix_seconds();
            assert!(
                secs > old.unix_seconds() + 60,
                "{name} was stamped with now, not {old:?}",
            );
        }

        // 名前を付けた `:touch` は、ファイルを作る。
        app.command_buffer = "touch made.txt".into();
        app.run_command();
        assert!(dir.join("made.txt").exists(), ":touch <name> still makes a file");
    }

/// デスクトップのフォルダの場所を確かめる。`~/Desktop` とは限らない。
/// OneDrive がフォルダを移して利用者の言語の名前に変えるため、見つけられないとサイドバーから項目が消える。
mod where_the_desktop_is {

    #[test]
    fn the_plain_path_wins_when_it_is_there() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path();
        std::fs::create_dir_all(home.join("Desktop")).unwrap();
        std::fs::create_dir_all(home.join("OneDrive/デスクトップ")).unwrap();
        assert_eq!(
            crate::known_dir(home, "Desktop", "デスクトップ"),
            Some(home.join("Desktop"))
        );
    }

    #[test]
    fn onedrive_is_found_when_it_took_the_folder() {
        let d = tempfile::tempdir().unwrap();
        let home = d.path();
        std::fs::create_dir_all(home.join("OneDrive/デスクトップ")).unwrap();
        assert_eq!(
            crate::known_dir(home, "Desktop", "デスクトップ"),
            Some(home.join("OneDrive/デスクトップ")),
            "the Japanese client's name for it, inside OneDrive"
        );
    }

    #[test]
    fn nothing_is_invented_when_there_is_nothing() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(crate::known_dir(d.path(), "Desktop", "デスクトップ"), None);
    }
}

/// 落としたファイルのパスが、途中で切れずに読めることを確かめる。切れると、ファイルを落としても何も起きない。
/// どちらの OS の読み方も、試験を実行する OS に関係なく試す。
mod dropped_paths_are_read_the_platform_way {

    /// Windows の読み方である。`\` はパスの区切りで、パスは1行に1つずつ届く。
    fn windows(text: &str) -> Vec<std::path::PathBuf> {
        crate::drop::read_dropped(text, false, |_| true)
    }

    /// Unix の読み方である。`\` は、次に続く空白を逃がす。
    fn unix(text: &str) -> Vec<std::path::PathBuf> {
        crate::drop::read_dropped(text, true, |_| true)
    }

    #[test]
    fn a_windows_path_keeps_its_separators() {
        let one = windows("C:\\Users\\taro\\a.txt");
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].to_string_lossy(), "C:\\Users\\taro\\a.txt");
    }

    #[test]
    fn a_windows_name_with_spaces_survives() {
        let p = windows("C:\\Users\\taro\\My Documents\\a b.txt");
        assert_eq!(p.len(), 1, "not torn at the spaces: {p:?}");
        assert!(p[0].to_string_lossy().ends_with("a b.txt"));
    }

    #[test]
    fn several_windows_files_arrive_as_several_paths() {
        let many = windows("C:\\a\\one.txt\nC:\\a\\two.txt");
        assert_eq!(many.len(), 2, "one per line: {many:?}");
    }

    #[test]
    fn a_unix_escaped_space_is_one_path() {
        let p = unix("/home/taro/My\\ File.txt");
        assert_eq!(p.len(), 1, "the escape held it together: {p:?}");
        assert_eq!(p[0].to_string_lossy(), "/home/taro/My File.txt");
    }
}

/// 転送の速さの上限を確かめる。
mod the_transfer_limit {
    use super::*;

    #[test]
    fn a_speed_is_read_the_way_it_is_written() {
        use crate::parse_rate;
        assert_eq!(parse_rate("2M"), Some(2_000_000));
        assert_eq!(parse_rate("2m"), Some(2_000_000));
        assert_eq!(parse_rate("500k"), Some(500_000));
        assert_eq!(parse_rate("1.5M"), Some(1_500_000));
        assert_eq!(parse_rate("1.5MB/s"), Some(1_500_000));
        assert_eq!(parse_rate(" 800 "), Some(800));
        assert_eq!(parse_rate("1G"), Some(1_000_000_000));
    }

    /// 上限なしの指定を受け付け、打ち間違いを上限なしとして読まないことを確かめる。
    #[test]
    fn off_is_off_and_nonsense_is_nothing() {
        use crate::parse_rate;
        for off in ["off", "none", "0", "", "  "] {
            assert_eq!(parse_rate(off), None, "{off:?}");
        }
        for junk in ["fast", "-2M", "M", "2X"] {
            assert_eq!(parse_rate(junk), None, "{junk:?}");
        }
    }

    #[test]
    fn and_written_back_the_same_way() {
        use crate::rate_text;
        assert_eq!(rate_text(2_000_000), "2.0M/s");
        assert_eq!(rate_text(500_000), "500k/s");
        assert_eq!(rate_text(800), "800B/s");
    }

    #[test]
    fn the_command_sets_it_shows_it_and_takes_it_away() {
        let (_d, mut app) = app_with(&["a.txt"]);
        assert_eq!(app.transfer_limit, None, "no ceiling by default");

        app.command_buffer = "limit 2M".into();
        app.run_command();
        assert_eq!(app.transfer_limit, Some(2_000_000));
        assert!(app.message.as_deref().unwrap_or_default().contains("2.0M/s"));

        app.command_buffer = "limit".into();
        app.run_command();
        assert!(app.message.as_deref().unwrap_or_default().contains("2.0M/s"), "says what it is");

        app.command_buffer = "limit off".into();
        app.run_command();
        assert_eq!(app.transfer_limit, None);
    }

    /// 打ち間違えた場合に、設定済みの上限が外れずに残ることを確かめる。
    #[test]
    fn a_typo_changes_nothing() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.command_buffer = "limit 2M".into();
        app.run_command();
        app.command_buffer = "limit 2X".into();
        app.run_command();
        assert_eq!(app.transfer_limit, Some(2_000_000), "still capped");
        assert!(app.message.as_deref().unwrap_or_default().contains("2X?"));
    }

    /// 転送を指定の速さに抑えることを確かめる。1MB を毎秒 500KB で送る場合は、約2秒待つ。
    #[test]
    fn the_pacer_asks_for_the_time_the_bytes_should_have_taken() {
        let mut p = cian_scp::Pacer::new(Some(500_000));
        let mut last = None;
        for _ in 0..16 {
            last = p.wait_after(64 * 1024);
        }
        // 返る値は、呼んだ時点で指定の速さより先に進んだ時間である。
        // 最後の値だけを見る。2秒から、実際に経った時間を引いたものになる。
        let last = last.expect("still ahead of the rate");
        assert!(
            last > std::time::Duration::from_millis(1900)
                && last < std::time::Duration::from_millis(2100),
            "asked to wait {last:?}",
        );
    }

    #[test]
    fn and_asks_for_nothing_when_there_is_no_ceiling() {
        let mut p = cian_scp::Pacer::new(None);
        assert!(p.wait_after(10_000_000).is_none());
        let mut zero = cian_scp::Pacer::new(Some(0));
        assert!(zero.wait_after(10_000_000).is_none(), "0 means no ceiling, not no bytes");
    }
}
