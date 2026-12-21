//! ファイル操作（コピー・移動・削除・名前の変更・取り消し）の試験。

use super::*;

    #[test]
    fn per_key_overrides_apply_on_top_of_a_preset() {
        let t = cian_lua::Theme {
            preset: Some("solarized-light".into()),
            accent: Some("#ff0000".into()),
            ..Default::default()
        };
        let (c, errors) = resolve_theme(&t);
        assert!(errors.is_empty());
        assert_eq!(c.accent, Color::Rgb(255, 0, 0), "override wins");
        assert_eq!(c.base_bg, Some(Color::Rgb(0xfd, 0xf6, 0xe3)), "rest stays solarized");
    }

    /// The editor-rename round trip against a real directory: `:bulkrename`
    /// writes the list, an "edit" rewrites it, and applying renames the files —
    /// including an a↔b swap, the case a naive one-pass rename cannot do.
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

        // The "editor session": swap a and b, leave keep alone.
        std::fs::write(&edit.path, "b.txt\na.txt\nkeep.txt\n").unwrap();
        app.finish_editor_rename(&edit.path, &dir, &names);

        assert!(d.path().join("a.txt").exists() && d.path().join("b.txt").exists());
        assert!(d.path().join("keep.txt").exists());
        assert!(!edit.path.exists(), "the temp list is cleaned up");
        // No half-moved temp names left behind.
        let leftovers: Vec<_> = std::fs::read_dir(d.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".cian-rename-"))
            .collect();
        assert!(leftovers.is_empty(), "no staging temp files remain");
    }

    /// Marks narrow the list — and a rename onto a file *outside* the list (the
    /// case the in-list duplicate check cannot see) is refused by the on-disk
    /// collision check, cancelling the batch before anything moves.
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

        // The "editor session" renames a.txt onto the unmarked keep.txt.
        std::fs::write(&edit.path, "keep.txt\n").unwrap();
        app.finish_editor_rename(&edit.path, &dir, &names);
        assert!(
            d.path().join("a.txt").exists() && d.path().join("keep.txt").exists(),
            "clobber rejected, both files untouched"
        );
        let msg = app.message.clone().unwrap_or_default();
        assert!(msg.contains("exists") || msg.contains("存在"), "says why: {msg}");
    }

    /// The same, for `:chmod` itself — Unix only, since Windows answers every
    /// path with "no mode bits" and cannot produce a mixed result.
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

    /// Total failure is not success with a zero.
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

    /// Ops queue instead of refusing: a second start_op while one runs waits
    /// its turn and starts automatically when the runner finishes.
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
        // Drain the runner; the queued op must start on its own and finish.
        for _ in 0..600 {
            app.poll_op_job();
            if app.op_job.is_none() && app.op_queue.is_empty() && order.lock().unwrap().len() == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(*order.lock().unwrap(), vec![1, 2], "ran in order, automatically");
    }

    /// A failed transfer re-runs by itself; local ops never do.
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

        // A local op with the same failure shape runs exactly once.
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

    /// A worker deaf to its cancel flag can be abandoned: the queue moves on
    /// even though the thread is still wedged.
    #[test]
    fn an_abandoned_op_frees_the_queue() {
        let (_d, mut app) = app_with(&[]);
        // A worker that blocks forever (a stand-in for a wedged syscall).
        let (_hold_tx, hold_rx) = std::sync::mpsc::channel::<()>();
        let hold = std::sync::Mutex::new(Some(hold_rx));
        app.start_op("uploading", move |_ctl| {
            if let Some(rx) = hold.lock().unwrap().take() {
                let _ = rx.recv(); // never resolves; _hold_tx lives in the test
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
        // Ask it to stop (it will not), then abandon.
        app.cancel_op_job();
        assert!(app.op_job.as_ref().unwrap().cancel_requested.is_some());
        app.abandon_op();
        assert!(app.message.clone().unwrap_or_default().contains("abandon")
            || app.message.clone().unwrap_or_default().contains("見捨て"));
        drain_op_job(&mut app);
        assert!(*ran.lock().unwrap(), "the queued op ran despite the wedged one");
    }

    /// The second offer has to be reachable.
    ///
    /// The op-done handler *takes* the remembered transfer when it raises a
    /// retry, so by the time the backup retry runs it is empty — and a
    /// robocopy that is refused too then has nothing to build the elevation
    /// offer out of. Written once without this and the whole `RetryHow::Elevate`
    /// branch was dead: a screen nobody could reach, which is the quietest
    /// kind of wrong there is.
    ///
    /// And elevation is the *last* offer: left armed, a refused UAC prompt
    /// would raise the same dialog again for ever.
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
        // A copy stays on the clipboard for pasting again elsewhere.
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

    /// `y` と `Ctrl+V` がどちらも `paste_clip` へ行くこと。**見ているのは
    /// 処理の流れであって、クリップボードの中身ではない。** 中身の規則
    /// （自前の register が OS より強い・切り取りは paste で尽きる・同じ
    /// ディレクトリへは貼らない）は `cian-core` の `clip::plan` が、OS 側を
    /// 差し替えられる形で持っている。
    ///
    /// **本物のクリップボードを見に行かせない。** ここは最初「何も入って
    /// いなければ『clipboard has no files』と言う」で見ていて、それは
    /// **この機械のペーストボードに何が載っているか**で通ったり落ちたり
    /// する。`drive.js` を一周させるとコピーが走って実際にファイルが載るので、
    /// `cargo test` → `drive.js` → `cargo test` の順に実行すると「さっきまで
 /// 緑だったテストが落ちた」に見える（実際にそうなった）。
    ///
    /// 自前の register を埋めておけば OS 側は**引かれない**（`plan` は
    /// `own` が空のときだけ `os()` を呼ぶ）。行き先に既にある1本を入れて、
    /// `AlreadyHere` の言葉が出ることで処理の流れを見る。この言葉は
    /// `paste_clip` からしか出ないので、コピーや転送に逸れれば落ちる。
    #[test]
    fn y_and_ctrl_v_both_paste() {
        let ctrl_v = KeyEvent::new(KeyCode::Char('v'), KeyModifiers::CONTROL);
        for trigger in [key('y'), ctrl_v] {
            let (_l, _r, mut app) = app_two_dirs(&["a.txt"], &[]);
            app.focus(FocusedPane::Right); // paste into the (empty) right pane
            // **行き先に在ることにする。** `plan` は親を見比べるだけで
            // ディスクを見ないので、置く必要はない。右ペインは空のまま
            // でよく、`y` が「カーソルの行」に逸れる余地も残らない。
            //
            // 親は**ペインに訊く**。`TempDir` の `/var/…` と、ペインが持って
            // いる `/private/var/…` は mac では別の文字列で、`r.path()` から
            // 組むと親が一致せず `Go` に落ちる（実際に落ちた）。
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

    /// Plain text on the clipboard must never be treated as a path: the
    /// platform queries return the text coerced into one (copying "hello"
    /// yields `/hello` on macOS), and acting on that would be nonsense.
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
        // Human-readable size appears on the entry's row.
        assert!(lines.iter().any(|l| l.contains("data.bin") && (l.contains("2.0K") || l.contains("2K") || l.contains("2048"))),
            "size shown: {lines:?}");
    }

    /// Naming a file should land the cursor on it, so the pane is left
    /// somewhere useful rather than wherever it happened to be.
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
        // Plain mkdir into a missing parent fails and says so.
        run_cmd(&mut app, "mkdir a/b/c");
        assert!(!d.path().join("a/b/c").exists());
        assert!(app.message.as_deref().unwrap().to_lowercase().contains("mkdir"));
        // -p builds the whole path.
        run_cmd(&mut app, "mkdir -p a/b/c");
        assert!(d.path().join("a/b/c").is_dir());
        // The new entries show up without an explicit refresh.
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
        // Cursor on the first file (index 0 is the `..` row): old.txt.
        app.active_pane_mut().unwrap().cursor = 1;
        let first = app.active_pane().unwrap().selected().unwrap().name.clone();
        run_cmd(&mut app, &format!("mv {}", d.path().join("renamed.txt").display()));
        assert!(d.path().join("renamed.txt").is_file(), "moved to the new name");
        assert!(!d.path().join(&first).exists(), "original is gone");
    }

    #[test]
    fn chmod_field_parses_octal() {
        use crate::parse_chmod;
        assert_eq!(parse_chmod("777"), (Some(0o777), None));
        assert_eq!(parse_chmod(" 644 "), (Some(0o644), None));
        assert_eq!(parse_chmod(""), (None, None)); // blank = keep
        assert!(parse_chmod("999").1.is_some(), "8/9 are not octal");
        assert!(parse_chmod("rwx").1.is_some(), "symbolic not accepted");
    }

    #[test]
    fn touch_stamps_the_selection_and_still_makes_a_file_when_named() {
        let d = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(d.path()).unwrap();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        std::fs::create_dir(dir.join("sub")).unwrap();
        // An hour ago, so "now" is unmistakable on filesystems with a coarse
        // clock.
        let old = filetime::FileTime::from_unix_time(
            filetime::FileTime::now().unix_seconds() - 3600,
            0,
        );
        for p in [dir.join("a.txt"), dir.join("sub")] {
            filetime::set_file_times(&p, old, old).unwrap();
        }

        let mut app = App::new(dir.clone(), dir.clone(), en_config()).unwrap();
        // Both of them, including the directory — `touch(1)` stamps those too,
        // and it is the one thing an open handle cannot do.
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

        // Named: the half that was always here.
        app.command_buffer = "touch made.txt".into();
        app.run_command();
        assert!(dir.join("made.txt").exists(), ":touch <name> still makes a file");
    }

/// Where the desktop is. Not always `~/Desktop`: OneDrive takes the folder
/// away, renames it in the user's own language, and the sidebar entry for it
/// vanished — the report was "please add the desktop", to a cian that thought
/// it had.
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

/// A drop from the desktop arrives as text, and on Windows that text is full
/// of backslashes and spaces. What matters is that a path survives the reading
/// of it — a name torn in half is a drop that silently does nothing.
///
/// Both conventions are asserted from whichever platform runs the tests. The
/// Windows reading used to be behind `cfg!(windows)` at the point of use,
/// which meant it was only ever exercised on the machine cian is not written
/// on.
mod dropped_paths_are_read_the_platform_way {

    /// The Windows convention: backslashes are separators, and every dropped
    /// path is on its own line.
    fn windows(text: &str) -> Vec<std::path::PathBuf> {
        crate::drop::read_dropped(text, false, |_| true)
    }

    /// The Unix one: a backslash escapes the space it precedes.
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

/// A transfer can be told how much of the network to take.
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

    /// "No limit" has to be sayable, and unsayable by accident: a typo must
    /// not read as "off".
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

    /// A typo leaves the ceiling where it was rather than removing it.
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

    /// The pacer holds a transfer to the rate it was given: a megabyte at
    /// half a megabyte a second owes about two seconds.
    #[test]
    fn the_pacer_asks_for_the_time_the_bytes_should_have_taken() {
        let mut p = cian_scp::Pacer::new(Some(500_000));
        let mut last = None;
        for _ in 0..16 {
            last = p.wait_after(64 * 1024);
        }
        // Each answer is "how far ahead of the rate are you *now*", so the one
        // that matters is the last: a megabyte at 500 kB/s owes two seconds,
        // less the little that has really elapsed.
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
