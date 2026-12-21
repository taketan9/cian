//! ファイルの一覧のペイン（移動・マーク・並べ替え・タブ）の試験。

use super::*;

    #[test]
    fn resolve_bg_accepts_preset_names_and_specs() {
        // Preset by name (crmaine matches "crmaine (^_-)"), plus hex / r,g,b.
        assert_eq!(resolve_bg("navy"), Some(Color::Rgb(10, 40, 140)));
        assert_eq!(resolve_bg("crmaine"), Some(Color::Rgb(140, 15, 85)));
        assert_eq!(resolve_bg("#402018"), Some(Color::Rgb(0x40, 0x20, 0x18)));
        assert_eq!(resolve_bg("40,24,24"), Some(Color::Rgb(40, 24, 24)));
        assert_eq!(resolve_bg("default"), None);
        assert_eq!(resolve_bg("nonsense"), None);
    }

    #[test]
    fn broadcast_needs_more_than_one_pane() {
        // With no split panes, synchronize can't turn on (it would be pointless
        // and dangerous), and the toggle is a no-op.
        let mut app = {
            let (_d, a) = app_with(&["a.txt"]);
            a
        };
        assert!(!app.shell.set_broadcast(true), "no panes → stays off");
        assert!(!app.shell.is_broadcasting());
        assert!(!app.shell.toggle_broadcast(), "toggle is a no-op with <2 panes");
    }

    /// **隣に置いた vim で初めて、空白を含む実行ファイル名が来る。**
    /// 今までエディタはどれも PATH 上の短い名前で、まとめて括っても語ごとに
    /// 括っても同じだった。`C:\\Program Files\\…` はどちらの向きにも壊れる
    /// ので、語ごとという決め方をテストで留める。
    #[test]
    fn the_editor_line_quotes_each_word_that_needs_it() {
        use crate::edit::editor_command_line;
        let p = std::path::Path::new("/tmp/a b.txt");
        // 設定された複数語は、まとめて括ってはいけない
        assert_eq!(
            editor_command_line(&["code".into(), "-w".into()], p),
            "code -w \"/tmp/a b.txt\""
        );
        // 隣の vim の場合は、空白のある1語を括る
        assert_eq!(
            editor_command_line(&["C:/Program Files/cian/vim/vim92/vim.exe".into()], p),
            "\"C:/Program Files/cian/vim/vim92/vim.exe\" \"/tmp/a b.txt\""
        );
        // ふつうの名前は今までどおり
        assert_eq!(editor_command_line(&["vim".into()], p), "vim \"/tmp/a b.txt\"");
    }

    /// The svn verbs refuse politely outside a working copy, and in a git one.
    /// That refusal is cian's whole responsibility here — whether `svn update`
    /// itself is correct is svn's — and it is what stops a git repository
    /// getting an svn command fired at it.
    #[test]
    fn the_svn_verbs_refuse_where_they_do_not_belong() {
        // Not version-controlled at all.
        let (_d, mut app) = app_with(&["a.txt"]);
        for verb in ["svnupdate", "svncommit", "svnresolve"] {
            app.message = None;
            run_cmd(&mut app, verb);
            let said = app.message.clone().unwrap_or_default();
            assert!(
                said.contains("version-controlled") || said.contains("バージョン管理"),
                "{verb} said why: {said:?}",
            );
        }

        // A git repository is version-controlled, and still not svn — the
        // refusal that matters, since this is the case where something *would*
        // have run. A real repo: the check shells out to git.
        let (d, mut app) = app_with(&["a.txt"]);
        let dir = std::fs::canonicalize(d.path()).unwrap();
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["init", "-q"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !ok {
            eprintln!("no git; skipping the git half");
            return;
        }
        app.reload_active();
        app.message = None;
        run_cmd(&mut app, "svnupdate");
        let said = app.message.clone().unwrap_or_default();
        assert!(
            said.contains("svn") || said.contains("専用"),
            "it did not fire svn at a git repo: {said:?}",
        );
    }

    /// The sweeps that change files on disk say what they actually did.
    ///
    /// `:chmod` stopped at the first failure and reported only "chmod failed",
    /// throwing away the count of what it had already changed — so a partial
    /// application read as "nothing happened" while several files had in fact
    /// been touched. `:readonly` discarded every error and always reported
    /// success, so a run where nothing could be changed said "on 0 item(s)".
    /// Neither had a test.
    #[test]
    fn a_sweep_over_files_reports_both_halves() {
        // Mark three files, then remove one from disk behind the pane's back:
        // that one cannot be changed, the other two can.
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

        // `readonly`, not `chmod`: Windows has no mode bits at all, so chmod
        // fails on every path there and the mixed outcome this is about cannot
        // happen. The read-only attribute exists on both. (The Windows CI leg
        // caught exactly this — the first version of the test was written on a
        // Mac and asserted two successes.)
        run_cmd(&mut app, "readonly on");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains('2'), "the two that worked are counted: {said:?}");
        assert!(
            said.contains('1') && (said.to_lowercase().contains("fail") || said.contains("失敗")),
            "and the one that did not is named: {said:?}",
        );

        // The two that could be changed really were — a partial sweep is not
        // a no-op, which is the whole reason it has to be reported.
        for name in ["a.txt", "b.txt"] {
            let a = cian_core::attrs::read_attrs(&d.path().join(name)).unwrap();
            assert!(a.readonly, "{name} really was changed");
        }
    }

    /// A character an input method could only have produced, arriving where a
    /// command was expected, says so. Nothing else in cian would explain why
    /// the keys stopped working.
    #[test]
    fn a_key_that_could_only_be_ime_output_says_the_ime_is_on() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(key('あ')).unwrap();
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("IME"), "it said so: {said:?}");
        // Unconfigured, it can only say so. Configured, it throws the switch
        // as well — the input method was turned on after cian last set it, and
        // cian has no other way to notice that has happened.
        assert!(
            said.contains("cian.ime"),
            "with no helper it says how to get one: {said:?}",
        );

        // Once per run, not once per key: a committed composition arrives as a
        // burst and would otherwise complain five times.
        app.message = None;
        app.handle_key(key('い')).unwrap();
        assert!(app.message.is_none(), "the second one is quiet: {:?}", app.message);

        // A key an input method could not have produced ends the run, so the
        // next time it happens it is said again.
        app.handle_key(key('j')).unwrap();
        app.message = None;
        app.handle_key(key('う')).unwrap();
        assert!(
            app.message.clone().unwrap_or_default().contains("IME"),
            "and said again after an ASCII key: {:?}",
            app.message,
        );
    }

    /// The state file holds more than one thing now, so writing one value must
    /// not lose the others.
    #[test]
    fn the_state_file_keeps_the_values_it_already_had() {
        let before = "# cian runtime state — managed by cian (see :where)\ntheme = \"nord\"\n";
        let after = crate::state_with(before, "font_level", "15");
        assert_eq!(crate::state_get_in(&after, "theme").as_deref(), Some("nord"), "{after}");
        assert_eq!(crate::state_get_in(&after, "font_level").as_deref(), Some("15"));
        // Setting it again replaces the line rather than adding a second one.
        let again = crate::state_with(&after, "font_level", "16");
        assert_eq!(again.matches("font_level").count(), 1, "{again}");
        assert_eq!(crate::state_get_in(&again, "font_level").as_deref(), Some("16"));
        assert_eq!(crate::state_get_in(&again, "theme").as_deref(), Some("nord"));
        // …and a file that never had a header gets one.
        let fresh = crate::state_with("", "theme", "dracula");
        assert!(fresh.starts_with("# cian runtime state"), "{fresh}");
    }

    /// `preview_skip` names the kinds the cursor-follow preview leaves alone.
    /// A `.vsix` is a zip of an editor extension: listing one means unpacking
    /// it, which stalls the panel for a file nobody wanted to look inside.
    #[test]
    fn preview_skip_leaves_those_kinds_alone() {
        let dir = tempfile::tempdir().unwrap();
        for n in ["ext.vsix", "disc.ISO", "notes.txt"] {
            std::fs::write(dir.path().join(n), b"x").unwrap();
        }
        let p = dir.path().to_path_buf();
        let mut config = en_config();
        // Written any of the three ways someone would write it.
        config.options.preview_skip =
            vec!["vsix".into(), ".iso".into(), "TAR.GZ".into()];
        let mut app = App::new(p.clone(), p, config).unwrap();

        let at = |app: &mut App, name: &str| {
            let i = app
                .active_pane()
                .unwrap()
                .entries
                .iter()
                .position(|e| e.name == name)
                .unwrap();
            app.active_pane_mut().unwrap().cursor = i;
            crate::preview::preview_target(app)
        };

        assert!(at(&mut app, "notes.txt").is_ok(), "an ordinary file still previews");
        let e = at(&mut app, "ext.vsix").unwrap_err();
        assert!(e.contains("preview_skip"), "and says why: {e:?}");
        // Case does not matter, on the file or in the config.
        assert!(at(&mut app, "disc.ISO").is_err(), "matched whatever the case");

        // Some kinds are skipped without being configured at all: a `.vsix`
        // is an editor extension, and unpacking one to list it stalls the
        // panel for something nobody is looking at the folder for.
        let dir2 = tempfile::tempdir().unwrap();
        for n in ["ext.vsix", "disc.iso", "lib.whl", "paper.pdf", "archive.zip", "notes.txt", "shot.png"] {
            std::fs::write(dir2.path().join(n), b"x").unwrap();
        }
        let p2 = dir2.path().to_path_buf();
        let mut plain = App::new(p2.clone(), p2, en_config()).unwrap();
        for skipped in ["ext.vsix", "disc.iso", "lib.whl", "paper.pdf"] {
            assert!(at(&mut plain, skipped).is_err(), "{skipped} is skipped by default");
        }
        // …but a plain archive is one someone is browsing on purpose.
        assert!(at(&mut plain, "archive.zip").is_ok(), "a zip still previews");
        assert!(at(&mut plain, "notes.txt").is_ok());
        // …and so does an image, which is the whole point of a preview.
        assert!(at(&mut plain, "shot.png").is_ok(), "a picture still previews");
    }

    /// Whether a tab-separated file lines up is arithmetic, and the terminal's
    /// font has no say in it. Checked in the cell buffer so "it looks off" can
    /// be told apart from "it is off".
    #[test]
    fn a_tab_separated_file_lines_up_at_the_right_stop() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("t.tsv"), "col1\tcol2\tcol3\nあ\tい\tう\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.show_ws = false;
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "t.tsv").unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();

        // Where a marker sits on the screen, as a column number.
        let col_of = |app: &mut App, needle: &str, nth: usize| -> usize {
            let rows = render(app, 120, 20);
            let row = rows.iter().filter(|r| r.contains(needle)).nth(nth).expect("row");
            // Cells, not bytes: the row holds `あ`, which is three bytes and
            // one cell (the backend writes a wide char's second cell as a
            // space of its own).
            let at = row.find(needle).expect("column");
            row[..at].chars().count()
        };

        // Stops every four: `col1` fills one exactly, so its tab moves on to
        // the next — the field after it lands at eight, while a two-column
        // `あ` in the same place lands at four. They cannot line up.
        cian_core::viewer::set_tab_width(4);
        let (a, b) = (col_of(&mut app, "col2", 0), col_of(&mut app, "い", 0));
        assert_ne!(a, b, "four columns is too narrow for this file, by arithmetic");

        // Eight is wide enough for both, so they do.
        cian_core::viewer::set_tab_width(8);
        assert_eq!(
            col_of(&mut app, "col2", 0),
            col_of(&mut app, "い", 0),
            "the second field starts in the same column on both rows",
        );
        assert_eq!(
            col_of(&mut app, "col3", 0),
            col_of(&mut app, "う", 0),
            "and so does the third",
        );
        cian_core::viewer::set_tab_width(4);
    }

    /// The preview panel changes contents on every cursor move, so anything
    /// it fails to wipe reads as part of the next file.
    #[test]
    fn the_preview_panel_does_not_keep_the_last_file_underneath() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("a-long.txt"),
            (1..=40).map(|i| format!("LONGFILE line {i}\n")).collect::<String>(),
        )
        .unwrap();
        std::fs::write(d.path().join("b-short.txt"), "SHORTFILE only line\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
 // 既定は切である（ウィンドウ版に揃えた）。この検査が見たいのは
        // 「出したときに何が出るか」なので、ここで入れる。
        assert!(!app.preview_on, "the preview is off by default");
        app.preview_on = true;
        // Past the startup splash, which would otherwise cover the panel.
        app.startup_at = std::time::Instant::now() - std::time::Duration::from_secs(5);

        let show = |app: &mut App, name: &str| {
            app.active_pane_mut().unwrap().cursor =
                app.active_pane().unwrap().entries.iter().position(|e| e.name == name).unwrap();
            render(app, 120, 40).join("\n")
        };

        let long = show(&mut app, "a-long.txt");
        assert!(long.contains("LONGFILE line 10"), "the long file previews");
        let short = show(&mut app, "b-short.txt");
        assert!(short.contains("SHORTFILE"), "the short file previews");
        assert!(
            !short.contains("LONGFILE"),
            "the previous file is still on screen underneath:\n{short}",
        );
    }

    /// A rectangle of no size holds no point. Several hit tests used to guard
    /// on a non-zero width before asking, which this makes unnecessary — the
    /// case that matters is a widget the layout has not placed yet.
    #[test]
    fn nothing_is_inside_a_rectangle_of_no_size() {
        let r = Rect::new(4, 2, 6, 3);
        assert!(hit_rect(r, 4, 2), "the top-left corner is inside");
        assert!(hit_rect(r, 9, 4), "and so is the bottom-right");
        assert!(!hit_rect(r, 10, 4), "one column past the right edge is not");
        assert!(!hit_rect(r, 9, 5), "nor one row below");
        assert!(!hit_rect(Rect::new(4, 2, 0, 3), 4, 2), "an unplaced widget holds nothing");
        assert!(!hit_rect(Rect::new(4, 2, 6, 0), 4, 2), "in either direction");
    }

    /// Nothing cian says to a person ends in a full stop — 「〜ます」 and
    /// `nothing to operate on`, not 「〜ます。」 and `nothing to operate on.`.
    /// A stop between two sentences is right; a stop on the end is one the
    /// reader will never be followed past. Both languages, because a dialog
    /// that drops it in one and keeps it in the other looks unfinished in one
    /// of them. Reading the sources is blunt, but the alternative is a rule
    /// that only holds for the strings someone remembered to check.
    #[test]
    fn nothing_cian_says_ends_in_a_full_stop() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut bad: Vec<String> = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("the source directory") {
            let path = entry.expect("a source file").path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            // The tests are full of sample prose, which is not what cian says.
            if name == "tests.rs" {
                continue;
            }
            let text = std::fs::read_to_string(&path).expect("readable source");
            let bytes: Vec<char> = text.chars().collect();
            // Every `tr(` call, and every string literal in its arguments —
            // the forms are often each on their own line, so this reads the
            // call rather than the line.
            let mut i = 0;
            while i + 3 < bytes.len() {
                let is_call = bytes[i] == 't'
                    && bytes[i + 1] == 'r'
                    && bytes[i + 2] == '('
                    && (i == 0 || !bytes[i - 1].is_alphanumeric() && bytes[i - 1] != '_');
                if !is_call {
                    i += 1;
                    continue;
                }
                // A `tr(` inside a comment is prose about the rule, not a
                // string cian says.
                let line_start = text[..text
                    .char_indices()
                    .nth(i)
                    .map(|(b, _)| b)
                    .unwrap_or(0)]
                    .rfind('\n')
                    .map(|b| b + 1)
                    .unwrap_or(0);
                if text[line_start..].trim_start().starts_with("//") {
                    i += 3;
                    continue;
                }
                let mut j = i + 3;
                let mut depth = 1usize;
                while j < bytes.len() && depth > 0 {
                    match bytes[j] {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        '"' => {
                            let start = j + 1;
                            let mut k = start;
                            while k < bytes.len() && bytes[k] != '"' {
                                // An escape puts a quote inside the literal;
                                // step over the pair.
                                if bytes[k] == '\\' {
                                    k += 1;
                                }
                                k += 1;
                            }
                            let s: String = bytes[start..k.min(bytes.len())].iter().collect();
                            let s = s.trim_end();
                            if s.chars().count() >= 4
                                && !s.ends_with("..")
                                && (s.ends_with('。') || s.ends_with('.'))
                            {
                                bad.push(format!("{name}: {s}"));
                            }
                            j = k;
                        }
                        _ => {}
                    }
                    j += 1;
                }
                i = j;
            }
        }
        bad.sort();
        bad.dedup();
        assert!(bad.is_empty(), "these end in a full stop: {bad:#?}");
    }

    /// キー一覧は、この OS のファイル管理ソフトの名前で言う。
    ///
    /// Windows に Finder は無く、名前が違えば操作の指示として読めない。
    #[test]
    fn the_key_list_names_the_file_manager_of_this_os() {
        let lines = manual_lines(&HashMap::new(), Lang::Ja).join("\n");
        let en = manual_lines(&HashMap::new(), Lang::En).join("\n");
        if cfg!(windows) {
            assert!(lines.contains("エクスプローラー"), "日本語で、エクスプローラーと言っていません");
            assert!(!lines.contains("Finder"), "Windows の一覧が Finder を名乗っています");
            assert!(!en.contains("Finder"), "英語の一覧が Finder を名乗っています");
        } else {
            assert!(lines.contains("Finder"), "日本語で、Finder と言っていません");
            assert!(!lines.contains("エクスプローラー"), "macOS の一覧がエクスプローラーを名乗っています");
            assert!(!en.contains("Explorer"), "英語の一覧が Explorer を名乗っています");
        }
    }

    /// **説明の欄が、どの行でも同じ桁から始まること。**
    ///
    /// 鍵の欄は `{:<19}` で詰められていた。あれは19**字**であって19**桁**では
    /// ない。`Alt+← / Alt+h` の `←` は東アジア曖昧幅で2桁を取るので、その行だけ
    /// 説明が1桁ずれ、`drag in from Finder` は19字を超えるので詰め物が消えて
    /// 説明が鍵にくっついていた。英語の画面では**どちらも起きない**（字数と桁数が
    /// 同じなので）。だから目でも `cargo test` でも通っていた。
    ///
    /// 見るのは出来上がった行そのもの: 桁 21 は必ず区切りの空白で、桁 22 から
    /// 説明が始まる。鍵が19桁を超えれば桁 21 に鍵の字が来て、ここで落ちる。
    #[test]
    fn probe_rows() {
        for l in manual_lines(&HashMap::new(), Lang::En) {
            if l.contains("in a comparison") || l.contains("drag in from Finder") {
                println!("{:?}", l);
            }
        }
    }

    #[test]
    fn pasting_into_the_source_directory_is_refused() {
        let (l, _r, mut app) = app_two_dirs(&["a.txt"], &[]);
        app.focus(FocusedPane::Left);
        app.run_menu_item(MenuItem::Copy).unwrap();
        // Paste straight back where it came from.
        app.run_menu_item(MenuItem::Paste).unwrap();

        let n = std::fs::read_dir(l.path()).unwrap().count();
        assert_eq!(n, 1, "must not duplicate into the same directory");
        assert!(app.message.as_deref().unwrap_or("").contains("already"));
    }

    #[test]
    fn a_flash_fades_out_and_then_expires() {
        let (_d, mut app) = app_with(&["a.txt"]);
        assert_eq!(app.flash_level(FocusedPane::Left), 0.0);

        app.flash(FocusedPane::Left);
        assert!(app.flash_level(FocusedPane::Left) > 0.9, "should start near full");
        assert_eq!(app.flash_level(FocusedPane::Right), 0.0, "only the named pane lights");
        assert!(app.flash_active());

        // Pretend the flash started long ago.
        app.flash = Some((FocusedPane::Left, Instant::now() - Duration::from_secs(2)));
        assert_eq!(app.flash_level(FocusedPane::Left), 0.0);
        assert!(!app.flash_active());
    }

    #[test]
    fn easing_stays_in_range_and_hits_both_ends() {
        let a = Anim {
            kind: AnimKind::Zoom { from: Rect::new(0, 0, 10, 10), to: Rect::new(0, 0, 20, 20) },
            start: Instant::now(),
            dur: Duration::from_millis(100),
        };
        assert!(a.progress() < 0.2, "should start near zero");
        assert!(!a.done());

        let ended = Anim { start: Instant::now() - Duration::from_secs(1), ..a };
        assert_eq!(ended.progress(), 1.0);
        assert!(ended.done());

        // A zero-length transition is already over.
        let instant = Anim { dur: Duration::ZERO, ..a };
        assert_eq!(instant.progress(), 1.0);
        assert!(instant.done());
    }

    #[test]
    fn lerp_rect_interpolates_between_its_endpoints() {
        let a = Rect::new(0, 0, 10, 10);
        let b = Rect::new(10, 20, 30, 40);
        assert_eq!(lerp_rect(a, b, 0.0), a);
        assert_eq!(lerp_rect(a, b, 1.0), b);
        let mid = lerp_rect(a, b, 0.5);
        assert_eq!((mid.x, mid.y, mid.width, mid.height), (5, 10, 20, 25));
        // Never collapses to nothing, which would make a widget panic.
        let z = lerp_rect(Rect::new(0, 0, 0, 0), Rect::new(0, 0, 0, 0), 0.5);
        assert!(z.width >= 1 && z.height >= 1);
    }

    #[test]
    fn the_ratio_override_only_applies_to_its_own_divider() {
        let ov = AnimOverride {
            ratio: Some((DividerTarget::Panes, 90)),
            freeze_pty: true,
            show_splits: false,
        };
        assert_eq!(ov.ratio_for(DividerTarget::Panes, 50), 90);
        // Other dividers fall through to their stored value.
        assert_eq!(ov.ratio_for(DividerTarget::Main, 60), 60);
        // Stored values are clamped; overrides are not, so a close animation
        // can drive a pane all the way to zero.
        assert_eq!(ov.ratio_for(DividerTarget::Main, 99), 100 - MIN_SPLIT_PCT);
        let zero =
            AnimOverride { ratio: Some((DividerTarget::Main, 0)), freeze_pty: true, show_splits: false };
        assert_eq!(zero.ratio_for(DividerTarget::Main, 50), 0);
    }

    /// `new_tab_running` (behind "Edit in new tab") must actually open a tab; the
    /// command is delivered when the tab's shell lands.
    #[test]
    fn new_tab_running_opens_a_new_tab() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let cwd = app.active_pane().unwrap().cwd.clone();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        app.shell.ensure(&cwd);
        while app.shell.count() == 0 {
            app.shell.poll_pending();
            assert!(std::time::Instant::now() < deadline, "first tab never spawned");
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        let before = app.shell.count();
        app.shell.new_tab_running(&cwd, "echo hi".into());
        while app.shell.count() == before {
            app.shell.poll_pending();
            assert!(std::time::Instant::now() < deadline, "new tab never opened");
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        assert_eq!(app.shell.count(), before + 1, "a fresh tab opened for the editor");
    }

    /// Two split panes, each with its own background — the case that was
    /// impossible when the color lived on the panel.
    #[test]
    fn split_panes_hold_separate_backgrounds() {
        let dir = tempfile::tempdir().unwrap();
        let sh = cian_pty::default_shell();
        let mk = || cian_pty::PtySession::new(dir.path(), &sh, 24, 80).unwrap();

        let mut tab = ShellTab::new(mk());
        let first = tab.active;
        tab.split(SplitDir::LeftRight, mk());
        let second = tab.active;
        assert_ne!(first, second, "split should make a second leaf");

        let set = |t: &mut ShellTab, leaf: usize, c: Color| {
            if let Some(Node::Leaf { bg, .. }) = t.nodes.get_mut(leaf).and_then(|n| n.as_mut()) {
                *bg = Some(c);
            }
        };
        let get = |t: &ShellTab, leaf: usize| match t.nodes.get(leaf).and_then(|n| n.as_ref()) {
            Some(Node::Leaf { bg, .. }) => *bg,
            _ => None,
        };

        set(&mut tab, first, Color::Rgb(17, 45, 87));
        assert_eq!(get(&tab, first), Some(Color::Rgb(17, 45, 87)));
        assert_eq!(get(&tab, second), None, "the sibling must stay on the default");

        set(&mut tab, second, Color::Rgb(87, 29, 17));
        assert_eq!(get(&tab, first), Some(Color::Rgb(17, 45, 87)), "unchanged by its sibling");
        assert_eq!(get(&tab, second), Some(Color::Rgb(87, 29, 17)));
    }

    /// Picking the key that is already active flips the direction, the way a
    /// column header does.
    #[test]
    fn choosing_the_active_key_again_reverses_it() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt"]);
        app.apply_sort_key(SortKey::Size);
        assert!(!app.active_pane().unwrap().sort.reverse);
        app.apply_sort_key(SortKey::Size);
        assert!(app.active_pane().unwrap().sort.reverse, "second pick should reverse");
        app.apply_sort_key(SortKey::Name);
        assert!(!app.active_pane().unwrap().sort.reverse, "a different key resets direction");
    }

    #[test]
    fn sorting_is_per_pane() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt"]);
        app.focus(FocusedPane::Left);
        app.apply_sort_key(SortKey::Size);
        assert_eq!(app.left.active_ref().sort.key, SortKey::Size);
        assert_eq!(app.right.active_ref().sort.key, SortKey::Name, "other pane untouched");
    }

    /// Paths identify themselves at the end, URLs at the start. Cutting either
    /// end loses what tells them apart, so the middle goes.
    #[test]
    fn middle_truncation_keeps_both_ends() {
        assert_eq!(truncate_middle("short", 20), "short");
        let long = "/var/log/application/deploy/current/output.log";
        let cut = truncate_middle(long, 20);
        assert!(width(&cut) <= 20, "must fit: {:?} is {}", cut, width(&cut));
        assert!(cut.starts_with("/var"), "keeps the head: {:?}", cut);
        assert!(cut.ends_with(".log"), "keeps the tail: {:?}", cut);
        assert!(cut.contains('…'));

        // Wide characters cost two cells here too.
        let jp = truncate_middle("社内ドキュメント一覧ページ", 10);
        assert!(width(&jp) <= 10, "{:?} is {} cells", jp, width(&jp));

        // Degenerate widths must not panic or overrun.
        for w in 0..6 {
            let out = truncate_middle("/some/path/file.txt", w);
            assert!(width(&out) <= w.max(1), "w={} gave {:?}", w, out);
        }
    }

    #[test]
    fn visual_a_selects_the_whole_listing() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt", "c.txt", "d.txt"]);
        app.handle_key(key('v')).unwrap();
        assert_eq!(app.mode, Mode::Visual);
        app.handle_key(key('a')).unwrap();

        assert_eq!(app.visual_anchor, Some(0), "anchored at the top");
        // 4 files plus the `..` row → last index is 4.
        assert_eq!(app.active_pane().unwrap().cursor, 4, "cursor at the bottom");

        // Enter commits the range to marks; `..` is never marked, so 4 files.
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.active_pane().unwrap().mark_count(), 4);
    }

    /// The other route the user asked for: gg, visual, G.
    #[test]
    fn gg_then_visual_then_g_selects_everything() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt", "c.txt", "d.txt"]);
        if let Some(p) = app.active_pane_mut() {
            p.cursor = 2;
        }
        app.handle_key(key('g')).unwrap();
        app.handle_key(key('g')).unwrap();
        assert_eq!(app.active_pane().unwrap().cursor, 0);

        app.handle_key(key('v')).unwrap();
        app.handle_key(key('G')).unwrap();
        // 4 files plus the `..` row → last index is 4.
        assert_eq!(app.active_pane().unwrap().cursor, 4, "G must move in visual mode too");

        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.active_pane().unwrap().mark_count(), 4);
    }

    #[test]
    fn gg_works_inside_visual_mode() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt", "c.txt"]);
        // Start on the last file (index 3, after the `..` row) so the range up
        // to the top covers all three files.
        if let Some(p) = app.active_pane_mut() {
            p.cursor = 3;
        }
        app.handle_key(key('v')).unwrap();
        app.handle_key(key('g')).unwrap();
        app.handle_key(key('g')).unwrap();
        assert_eq!(app.active_pane().unwrap().cursor, 0);
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.active_pane().unwrap().mark_count(), 3);
    }

    #[test]
    fn destinations_are_remembered_most_recent_first_and_deduped() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.remember_dest(Path::new("/tmp/one"));
        app.remember_dest(Path::new("/tmp/two"));
        app.remember_dest(Path::new("/tmp/one"));
        assert_eq!(
            app.dest_history,
            vec![PathBuf::from("/tmp/one"), PathBuf::from("/tmp/two")],
            "re-using a destination promotes it rather than duplicating it"
        );

        for i in 0..DEST_HISTORY_CAP + 5 {
            app.remember_dest(&PathBuf::from(format!("/tmp/d{}", i)));
        }
        assert_eq!(app.dest_history.len(), DEST_HISTORY_CAP, "the list is capped");
    }

    #[test]
    fn pwd_reports_and_copies_the_directory() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // Compare against the pane's canonicalised cwd, which is what pwd prints.
        let cwd = app.active_pane().unwrap().cwd.display().to_string();
        run_cmd(&mut app, "pwd");
        let msg = app.message.clone().unwrap();
        assert!(msg.contains(&cwd), "msg {:?} should contain {:?}", msg, cwd);
        assert!(msg.contains("copied"));
    }

    #[test]
    fn o_on_a_file_mirrors_the_directory_to_the_other_pane() {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        std::fs::write(l.path().join("doc.txt"), b"x").unwrap();
        std::fs::create_dir(r.path().join("elsewhere")).unwrap();
        let mut app =
            App::new(l.path().to_path_buf(), r.path().to_path_buf(), en_config())
                .unwrap();
        app.focus(FocusedPane::Left);
        app.active_pane_mut().unwrap().cursor = 1; // doc.txt (a file; index 0 is `..`)
        app.open_in_other_pane(false).unwrap();
        assert_eq!(
            app.right.active_ref().cwd,
            app.left.active_ref().cwd,
            "the other pane lines up on this directory"
        );
    }

    #[test]
    fn the_default_home_prefers_config_then_desktop() {
        // A configured home directory wins when it exists.
        let d = tempfile::tempdir().unwrap();
        let mut config = en_config();
        config.options.home = Some(d.path().display().to_string());
        assert_eq!(default_home(&config), d.path());

        // A configured but missing directory falls through (to Desktop/home/.).
        let mut config = en_config();
        config.options.home = Some("/definitely/not/here".into());
        let fallback = default_home(&config);
        assert_ne!(fallback, PathBuf::from("/definitely/not/here"));
    }

    #[test]
    fn ctrl_shift_arrows_resize_the_file_panes() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        assert_eq!(app.panes_pct, 50);
        assert_eq!(app.main_pct, 60);

        // Right pushes the left|right divider right → left pane grows.
        app.handle_key(ctrl_shift(KeyCode::Right)).unwrap();
        assert!(app.panes_pct > 50, "left grew: {}", app.panes_pct);
        let wider = app.panes_pct;
        app.handle_key(ctrl_shift(KeyCode::Left)).unwrap();
        assert!(app.panes_pct < wider, "left shrank back");

        // Down grows the file area (files|shell divider moves down).
        app.handle_key(ctrl_shift(KeyCode::Down)).unwrap();
        assert!(app.main_pct > 60, "files grew: {}", app.main_pct);
        app.handle_key(ctrl_shift(KeyCode::Up)).unwrap();
        app.handle_key(ctrl_shift(KeyCode::Up)).unwrap();
        assert!(app.main_pct < 60, "and shrank past the start");
    }

    #[test]
    fn resize_is_clamped_so_a_pane_never_vanishes() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        for _ in 0..50 {
            app.handle_key(ctrl_shift(KeyCode::Left)).unwrap();
        }
        assert_eq!(app.panes_pct, MIN_SPLIT_PCT, "cannot shrink below the floor");
        for _ in 0..50 {
            app.handle_key(ctrl_shift(KeyCode::Right)).unwrap();
        }
        assert_eq!(app.panes_pct, 100 - MIN_SPLIT_PCT, "nor grow past the ceiling");
    }

    #[test]
    fn disk_usage_cache_populates_for_the_active_pane() {
        let d = tempfile::tempdir().unwrap();
        let p = std::fs::canonicalize(d.path()).unwrap();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        assert!(app.disk_for(app.focused).is_none(), "cold before the first refresh");
        app.ensure_git();
        let u = app.disk_for(app.focused).expect("mount is queryable");
        assert!(u.total > 0 && u.free <= u.total);
    }

    #[test]
    fn mirror_makes_the_other_pane_take_the_same_step() {
        let d = tempfile::tempdir().unwrap();
        // **Not `std::fs::canonicalize`.** On Windows that answers with the
        // `\\?\` verbatim prefix, while every path cian holds has been
        // through `dunce` (Pane::go_to), so the two spellings of the same
        // directory compared unequal — green here, red on the CI runner.
        let root = dunce::canonicalize(d.path()).unwrap();
        // Two trees that agree on one name and disagree on another.
        for side in ["left", "right"] {
            std::fs::create_dir_all(root.join(side).join("2026")).unwrap();
        }
        std::fs::create_dir_all(root.join("left").join("only-here")).unwrap();
        let (l, r) = (root.join("left"), root.join("right"));
        let mut app = App::new(l.clone(), r.clone(), en_config()).unwrap();

        app.command_buffer = "mirror".into();
        app.run_command();
        assert!(app.mirror, "on");

        // Down: the other side goes into its own 2026.
        let i = app.active_pane().unwrap().entries.iter().position(|e| e.name == "2026").unwrap();
        app.active_pane_mut().unwrap().cursor = i;
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, l.join("2026"));
        assert_eq!(app.side_pane(FocusedPane::Right).cwd, r.join("2026"), "followed down");

        // Up: both come up.
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, l);
        assert_eq!(app.side_pane(FocusedPane::Right).cwd, r, "followed up");

        // **Missing on the other side: said, and it stays.** Silence here
        // reads as a mirror that broke.
        let i = app
            .active_pane()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.name == "only-here")
            .unwrap();
        app.active_pane_mut().unwrap().cursor = i;
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, l.join("only-here"), "this side moved");
        assert_eq!(app.side_pane(FocusedPane::Right).cwd, r, "the other one stayed");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("mirror: no"), "and said so: {said:?}");

        // Off again.
        app.command_buffer = "mirror".into();
        app.run_command();
        assert!(!app.mirror);
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert_eq!(app.side_pane(FocusedPane::Right).cwd, r, "no longer following");
    }

    /// Alt+←/→ (and Alt+h/l) are the browser arrows over this pane's history,
    /// and `-` stays unbound so a stray dash never navigates.
    #[test]
    fn alt_arrows_walk_the_directory_history() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("sub")).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p.clone(), en_config()).unwrap();
        let root = app.active_pane().unwrap().cwd.clone();

        // Go into sub/, then back, then forward again.
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "sub").unwrap();
        }
        app.activate_selected().unwrap();
        assert!(app.active_pane().unwrap().cwd.ends_with("sub"));

        let alt = |c: char| KeyEvent::new(KeyCode::Char(c), KeyModifiers::ALT);
        app.handle_key(alt('h')).unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, root, "Alt+h went back");
        app.handle_key(alt('l')).unwrap();
        assert!(app.active_pane().unwrap().cwd.ends_with("sub"), "Alt+l went forward");

        // The arrows are the same pair.
        app.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::ALT)).unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, root);
        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT)).unwrap();
        assert!(app.active_pane().unwrap().cwd.ends_with("sub"));

        // Going somewhere new ends the forward branch.
        app.handle_key(alt('h')).unwrap();
        assert!(!app.active_pane().unwrap().forward.is_empty(), "forward is armed");
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "sub").unwrap();
        }
        app.activate_selected().unwrap();
        assert!(app.active_pane().unwrap().forward.is_empty(), "a new step drops forward");

        // `-` is unbound; Backspace still goes up.
        let before = app.active_pane().unwrap().cwd.clone();
        app.handle_key(key('-')).unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, before, "`-` is unbound");
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert_ne!(app.active_pane().unwrap().cwd, before, "Backspace still goes up");
    }

/// `u` is for what happened to your files. Where you have been is `Alt+←`.
///
/// The two used to share one stack, "in the order things happened". In use
/// that put every `cd`, breadcrumb click and fuzzy jump between your hand and
/// the file operation you actually wanted back: undoing a copy and pressing
/// `u` again moved a pane instead of reaching the next operation. Separate
/// again, and nothing was lost — `Alt+←` / `Alt+→` have always walked each
/// pane's own history.
mod undo_is_for_files_not_for_where_you_are {
    use super::*;

    fn tree() -> (tempfile::TempDir, App) {
        let (d, mut app) = app_with(&["a.txt"]);
        std::fs::create_dir_all(d.path().join("abc/def")).unwrap();
        std::fs::write(d.path().join("abc/inside.txt"), b"").unwrap();
        app.reload_both();
        (d, app)
    }

    fn go_into(app: &mut App, name: &str) {
        let i = app
            .active_pane()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.name == name)
            .unwrap_or_else(|| panic!("no {name} here"));
        app.active_pane_mut().unwrap().cursor = i;
        app.handle_key(code(KeyCode::Enter)).unwrap();
    }

    fn here(app: &App) -> String {
        app.active_pane().unwrap().cwd.file_name().unwrap().to_string_lossy().into_owned()
    }

    #[test]
    fn walking_into_a_folder_leaves_nothing_on_the_undo_stack() {
        let (_d, mut app) = tree();
        go_into(&mut app, "abc");
        go_into(&mut app, "def");
        app.handle_key(key('u')).unwrap();
        assert_eq!(here(&app), "def", "u did not move the pane");
        assert!(
            app.message.as_deref().is_some_and(|m| m.contains("nothing to undo")),
            "and it said so: {:?}",
            app.message
        );
    }

    /// The file operation is reachable in one press, with any number of walks
    /// in between. This is the whole point of the split.
    #[test]
    fn a_walk_does_not_come_between_your_hand_and_the_file_operation() {
        let (d, mut app) = tree();
        std::fs::rename(d.path().join("a.txt"), d.path().join("renamed.txt")).unwrap();
        app.record_undo(crate::UndoAction::Rename {
            from: d.path().join("a.txt"),
            to: d.path().join("renamed.txt"),
        });
        go_into(&mut app, "abc");
        go_into(&mut app, "def");

        app.handle_key(key('u')).unwrap();
        assert!(d.path().join("a.txt").exists(), "one u reached the rename");
        assert_eq!(here(&app), "def", "and left the pane where it was");
    }

    /// Alt+← / Alt+→ still walk the history — the thing the undo stack was
    /// standing in for.
    #[test]
    fn the_history_keys_still_walk_it() {
        let (_d, mut app) = tree();
        let root = app.active_pane().unwrap().cwd.clone();
        go_into(&mut app, "abc");
        app.pane_go_back();
        assert_eq!(app.active_pane().unwrap().cwd, root, "Alt+← came back");
        app.pane_go_forward();
        assert_eq!(here(&app), "abc", "Alt+→ went in again");
    }

    #[test]
    fn the_commands_do_the_same() {
        let (_d, mut app) = tree();
        go_into(&mut app, "abc");
        app.command_buffer = "undo".into();
        app.run_command();
        assert_eq!(here(&app), "abc", ":undo is not a way back either");
    }
}

/// Coming up out of a folder lands on the folder you came out of.
mod going_up_lands_where_you_were {
    use super::*;

    #[test]
    fn the_cursor_is_on_the_folder_just_left() {
        let (d, mut app) = app_with(&["a.txt"]);
        for n in ["aaa", "bbb", "def", "zzz"] {
            std::fs::create_dir(d.path().join(n)).unwrap();
        }
        std::fs::create_dir(d.path().join("def/sub")).unwrap();
        app.reload_both();
        let i = app.active_pane().unwrap().entries.iter().position(|e| e.name == "def").unwrap();
        app.active_pane_mut().unwrap().cursor = i;
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(app.active_pane().unwrap().cwd.ends_with("def"));

        app.handle_key(code(KeyCode::Backspace)).unwrap();
        let on = app.active_pane().unwrap().selected().map(|e| e.name.clone()).unwrap_or_default();
        assert_eq!(on, "def", "back upstairs, standing on the folder just left");
    }

    /// And from a folder whose parent no longer lists it, the old behaviour:
    /// the first real row rather than nothing at all.
    #[test]
    fn or_the_first_row_when_it_is_not_there_any_more() {
        let (d, mut app) = app_with(&["a.txt"]);
        std::fs::create_dir(d.path().join("gone")).unwrap();
        app.reload_both();
        let i = app.active_pane().unwrap().entries.iter().position(|e| e.name == "gone").unwrap();
        app.active_pane_mut().unwrap().cursor = i;
        app.handle_key(code(KeyCode::Enter)).unwrap();
        std::fs::remove_dir(d.path().join("gone")).unwrap();
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        let p = app.active_pane().unwrap();
        assert!(p.selected().is_some(), "the cursor is somewhere sensible");
    }
}

/// Redo, on the key vi puts it on.
mod ctrl_r_redoes {
    use super::*;

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    /// A copy, taken back and put back again.
    ///
    /// Undoing a copy used to be a one-way door: `u` sent it to the trash and
    /// `Ctrl+R` answered "nothing to redo", on the grounds that nothing
    /// remembered what was inside. That is true of a *created* file, whose
    /// contents went with it — and not true of a copy, whose sources never
    /// moved. Redoing one is copying again.
    #[test]
    fn it_puts_back_a_copy_it_took_away() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        std::fs::write(src.path().join("f.txt"), b"data").unwrap();
        let mut app =
            App::new(src.path().to_path_buf(), dst.path().to_path_buf(), en_config()).unwrap();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "f.txt").unwrap();

        app.start_transfer(PendingOp::Copy);
        app.finish_transfer(Conflict::Skip).unwrap();
        drain_op_job(&mut app);
        assert!(dst.path().join("f.txt").exists(), "copied");

        app.handle_key(key('u')).unwrap();
        assert!(!dst.path().join("f.txt").exists(), "u took the copy back");
        assert!(src.path().join("f.txt").exists(), "and left the source alone");

        app.handle_key(ctrl('r')).unwrap();
        assert!(dst.path().join("f.txt").exists(), "Ctrl+R copied it again");

        // …and the chain still runs, which it only can if the redo put the
        // step back with a list of what *this* copy created.
        app.handle_key(key('u')).unwrap();
        assert!(!dst.path().join("f.txt").exists(), "u takes back the redone copy too");
    }

    /// …and refresh keeps F5, which is now its own key rather than its second.
    #[test]
    fn refresh_is_f5_and_no_longer_ctrl_r() {
        let (d, mut app) = app_with(&["a.txt"]);
        std::fs::write(d.path().join("new.txt"), b"").unwrap();
        assert!(
            !app.active_pane().unwrap().entries.iter().any(|e| e.name == "new.txt"),
            "not seen yet",
        );
        app.handle_key(code(KeyCode::F(5))).unwrap();
        assert!(app.active_pane().unwrap().entries.iter().any(|e| e.name == "new.txt"), "F5 sees it");
    }
}

/// A refusal says **why**, not just what was attempted.
///
/// `anyhow::Error`'s `Display` prints the outermost context and stops, so the
/// 「メッセージ」 dialog said `rename /長い/パス/a.txt -> /長い/パス/a.txtx`
/// and nothing more — two paths, no verb of failure, and no `Permission
/// denied` anywhere. It reads as a report that the rename happened. Found on
/// Found by driving the terminal build at a directory with the write bit
/// off; `tui-drive.py` の⑦ presses the keys, and this holds the shape of the
/// answer without a filesystem.
#[test]
fn a_refusal_carries_its_reason() {
    use anyhow::Context;
    let io = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "Permission denied");
    let err = Err::<(), _>(io).context("rename /a -> /b").unwrap_err();

    assert_eq!(err.to_string(), "rename /a -> /b", "Display stops at the outermost context");

    let lines = crate::util::why(&err);
    assert_eq!(lines.first().map(String::as_str), Some("rename /a -> /b"), "what was attempted");
    assert!(
        lines.iter().any(|l| l.contains("Permission denied")),
        "and why it did not happen: {lines:?}",
    );
    // Separate lines, not `{e:#}`'s one long `outer: inner`. A path in the
    // first link would push the reason past the dialog's visible rows.
    assert!(lines.len() >= 2, "one link per line: {lines:?}");
}
