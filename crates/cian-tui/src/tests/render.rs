//! 画面の描画（幅・枠・状態行・キーの案内）の試験。

use super::*;

    /// The ☁ column appears only where a sync client left placeholders, and
    /// the badge lands on the placeholder rows. A real placeholder needs a
    /// sync client, so the flag is set directly — the detection itself is
    /// covered in `cian_core::cloud`.
    #[test]
    fn the_cloud_column_shows_only_where_placeholders_are() {
        let (_d, mut app) = app_with(&["local.txt", "onedrive.txt"]);
        // An ordinary folder pays nothing for the feature.
        let plain = render(&mut app, 100, 20).join("\n");
        assert!(!plain.contains('☁'), "no cloud column in a plain folder");

        {
            // Set on the visible listing: a reload would re-stat and clear it.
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

    /// The preview refuses a placeholder rather than downloading it just
    /// because the cursor came to rest there — unless the toggle says otherwise.
    #[test]
    fn preview_refuses_a_cloud_placeholder() {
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

        // Opting in makes the preview read it like any other file.
        cian_core::cloud::set_include(true);
        app.preview = None;
        let out = render(&mut app, 110, 30).join("\n");
        cian_core::cloud::set_include(false);
        assert!(out.contains("secret contents"), "opt-in reads it: {out}");
    }

    /// The panel's frame goes quiet when the keyboard is somewhere else — a
    /// panel that keeps its mode colour while the keys go elsewhere looks
    /// live and is not.
    #[test]
    fn the_panels_frame_says_whether_it_has_the_keyboard() {
        // Reads the active theme, which lives in a process-wide global that
        // other tests swap. Without the lock this passes until the machine is
        // parallel enough to run one of them at the same moment — which is
        // what a CI runner with more cores than a laptop is.
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let buf = render_buf(&mut app, 120, 30);
        let f = app.viewer_frame;
        let border = buf[(f.x, f.y)].fg;
        app.handle_key(code(KeyCode::Tab)).unwrap(); // focus the listing beside it
        let buf = render_buf(&mut app, 120, 30);
        let quiet = buf[(f.x, f.y)].fg;
        assert_ne!(border, quiet, "the frame changed colour when it lost the keyboard");
        assert_eq!(quiet, crate::theme::theme().border, "…to the colour an unfocused pane wears");
    }

    /// A heavy file is read once the cursor stops on it, not on the way past.
    /// Reading happens mid-frame, so a slow decode is time taken out of the
    /// interface — holding an arrow key down a folder of photographs used to
    /// decode every one of them in turn.
    #[test]
    fn a_heavy_preview_waits_for_the_cursor_to_settle() {
        let dir = tempfile::tempdir().unwrap();
        // Big enough to count as heavy, and a picture besides.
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

        app.preview_on = true;   // 既定は切。この検査はプレビューそのものを見る
        // A small text file is read at once, as it always was.
        go(&mut app, "small.txt");
        let out = render(&mut app, 100, 30).join("\n");
        assert!(out.contains("plain and quick"), "read straight away:\n{out}");

        // The picture is not — the first frame after moving onto it leaves it
        // alone, and asks for another frame so it is not waiting on a key.
        go(&mut app, "big.png");
        let _ = render(&mut app, 100, 30);
        assert!(app.preview_wanted.is_some(), "waiting for the cursor to settle");
        assert!(
            app.preview.as_ref().map(|p| p.path.ends_with("big.png")) != Some(true),
            "and has not read it yet",
        );

        // …and once it has settled, it is read.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let _ = render(&mut app, 100, 30);
        assert!(app.preview_wanted.is_none(), "the wait is over");
        assert!(
            app.preview.as_ref().map(|p| p.path.ends_with("big.png")) == Some(true),
            "and the picture is the preview now",
        );
    }

    /// Decoding a picture happens off the drawing thread. Several megabytes of
    /// PNG is unpacked whole before anything can be scaled, and doing that
    /// mid-frame stopped the cursor dead on every large image.
    #[test]
    fn a_picture_is_decoded_off_the_drawing_thread() {
        let dir = tempfile::tempdir().unwrap();
        image::RgbImage::from_pixel(600, 600, image::Rgb([40, 160, 90]))
            .save(dir.path().join("big.png"))
            .unwrap();
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let pane = app.active_pane_mut().unwrap();
        pane.cursor = pane.entries.iter().position(|e| e.name == "big.png").unwrap();

        // Past the settle, the frame that starts the read hands the work to a
        // thread rather than doing it. A picture this small may land before
        // the next frame, so what is pinned is that the frame *while* it is
        // being read says so rather than sitting blank.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let _ = render(&mut app, 100, 30);
        if app.preview_decode.is_some() {
            let out = render(&mut app, 100, 30).join("\n");
            assert!(
                out.contains("reading") || out.contains("読み込み"),
                "the panel says what it is doing:\n{out}",
            );
        }

        // When it lands, the picture is drawn — and nothing decodes again for
        // the same file.
        let buf = settled(&mut app, 100, 30);
        let sh = app.layout_rects.shell;
        let painted = (sh.y + 1..sh.y + sh.height - 1)
            .flat_map(|y| (sh.x + 1..sh.x + sh.width - 1).map(move |x| (x, y)))
            .filter(|(x, y)| !buf[(*x, *y)].symbol().trim().is_empty())
            .count();
        assert!(painted > 20, "the picture is drawn: {painted} cells");
        let _ = render(&mut app, 100, 30);
        assert!(app.preview_decode.is_none(), "and it is not read a second time");
    }

    /// `:gfx` steps through the ways of drawing a picture — the way out when
    /// a terminal advertises a protocol and then draws nothing with it.
    #[test]
    fn image_walks_the_ways_of_drawing_a_picture() {
        let dir = tempfile::tempdir().unwrap();
        image::RgbImage::from_pixel(8, 8, image::Rgb([200, 40, 40]))
            .save(dir.path().join("shot.png"))
            .unwrap();
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        let i = app
            .active_pane()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.name == "shot.png")
            .unwrap();
        app.active_pane_mut().unwrap().cursor = i;

        // Whatever the terminal offered, the picture draws.
        let painted = |app: &mut App| {
            let buf = settled(app, 100, 30);
            let sh = app.layout_rects.shell;
            (sh.y + 1..sh.y + sh.height - 1)
                .flat_map(|y| (sh.x + 1..sh.x + sh.width - 1).map(move |x| (x, y)))
                .filter(|(x, y)| !buf[(*x, *y)].symbol().trim().is_empty())
                .count()
        };
        assert!(painted(&mut app) > 20, "a picture to begin with");

        // `:gfx` walks the ways of drawing one: auto → iterm2 → kitty →
        // sixel → half-blocks → auto. A terminal can be wrong about itself,
        // so naming a protocol is one keystroke away.
        //
        // The choice is remembered in the real state file, which belongs to
        // whoever is running the tests — so it is put back afterwards.
        let before = crate::state_get("images");
        let mut seen = Vec::new();
        for _ in 0..5 {
            app.command_buffer = "image".into();
            app.run_command();
            seen.push(app.message.clone().unwrap_or_default());
            // Whichever it lands on, a picture is drawn: with no terminal
            // protocol here, every step falls back to half-blocks.
            assert!(painted(&mut app) > 20, "still a picture: {:?}", app.message);
        }
        let _ = crate::state_set("images", before.as_deref().unwrap_or("auto"));
        assert_eq!(seen.len(), 5);
        assert!(
            seen.iter().any(|m| m.contains("half-block") || m.contains("半角")),
            "half-blocks are one of the stops: {seen:?}",
        );
    }

    /// The same, in Japanese, which is where it actually broke. The box grew by
    /// `chars().count() / cols` — but a Japanese character is two columns wide,
    /// so a sentence that needed two rows was told it needed none and the rest
    /// fell off the bottom. It only ever looked right because the test above
    /// types ASCII.
    #[test]
    fn a_long_japanese_prompt_is_visible_in_full() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // 60 characters — 120 columns — in a box whose inner width is 92.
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
        // A wide character occupies two cells, and the test backend hands back
        // one symbol per cell — so the screen reads "先 頭", not "先頭". The
        // blanks are the rendering, not the text; drop them before comparing.
        let flat: String = screen.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(flat.contains(head), "the start is there:\n{screen}");
        assert!(flat.contains(tail), "and the end, which used to be cut off:\n{screen}");
    }

    /// Shift+Enter is a newline in the fields that take a paragraph, and stays
    /// "submit" in the ones that do not — a filename with a newline in it is a
    /// mistake, not a feature.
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
        // Both rows are drawn, not just the one the caret is on.
        let screen = render(&mut app, 100, 30).join("\n");
        let flat: String = screen.chars().filter(|c| !c.is_whitespace()).collect();
        assert!(flat.contains("ログを"), "first row:\n{screen}");
        assert!(flat.contains("まとめる"), "second row:\n{screen}");
        // And plain Enter still submits.
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(!matches!(app.popup, Popup::TextInput { .. }), "Enter submitted");

        // A rename field is one line by nature: Shift+Enter submits it.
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

    /// F3 gave the panel the whole window, which is what F12 does. One key for
    /// that is enough, and F3 is the listings' — it opens a file in the other
    /// pane.
    #[test]
    fn f3_is_not_a_second_way_to_fill_the_window() {
        let (_d, mut app) = app_with(&["a.txt", "b.log"]);
        let at = app
            .active_pane()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.name == "b.log")
            .unwrap();
        app.active_pane_mut().unwrap().cursor = at;
        app.handle_key(code(KeyCode::Enter)).unwrap();
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert!(!app.zoomed, "F3 does not zoom the panel");

        // F12 still does.
        app.handle_key(code(KeyCode::F(12))).unwrap();
        assert!(app.zoomed, "F12 does");

        // And it is not offered along the bottom any more.
        app.handle_key(code(KeyCode::F(12))).unwrap();
        let rows = render(&mut app, 120, 30);
        let bottom = rows[rows.len().saturating_sub(2)].clone();
        assert!(
            !bottom.contains("whole window") && !bottom.contains("全画面へ"),
            "the hint went with it: {bottom:?}",
        );
    }

    /// cian is written in Japanese first: with no `lang` in the config the
    /// interface is Japanese, and `lang = "en"` is what asks for English.
    /// (It was the other way round, which meant the people it was written
    /// for had to configure their own language.)
    #[test]
    fn the_interface_is_japanese_unless_asked() {
        let (_d, app) = app_with_lang(&["a.txt"], "ja");
        assert_eq!(app.lang, Lang::Ja);
        assert_eq!(app.menu_lang, Lang::Ja, "and the menus follow it");

        // The real default: nothing set at all.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"").unwrap();
        let p = dir.path().to_path_buf();
        let mut app =
            App::new(p.clone(), p, cian_lua::Config::default()).unwrap();
        assert_eq!(app.lang, Lang::Ja, "no config, Japanese");
        assert_eq!(app.menu_lang, Lang::Ja);
        // Wide characters take two cells, so the rendered rows read "名 前";
        // the spacing is the terminal's, not the string's.
        let screen: String =
            render(&mut app, 120, 30).join("\n").chars().filter(|c| *c != ' ').collect();
        assert!(screen.contains("名前"), "the listing is in Japanese:\n{screen}");

        // And English is one option away.
        let (_d, app) = app_with_lang(&["a.txt"], "en");
        assert_eq!(app.lang, Lang::En);
    }

    /// A message must be readable on a narrow terminal, where the status
    /// chips it shares a row with would otherwise push it off the edge — the
    /// reason `:keys`, "unknown command" and every other answer appeared to
    /// do nothing at all.
    #[test]
    fn a_message_is_never_the_thing_that_falls_off_the_status_line() {
        let d = tempfile::tempdir().unwrap();
        // A long path, so the chips have plenty to say.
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

        // …and the report it turns on is readable too.
        app.handle_key(key('j')).unwrap();
        let screen = render(&mut app, 60, 24).join("\n");
        assert!(screen.contains("key: Char('j')"), "the key report is off screen: {screen}");

        // An unknown command says so rather than appearing to do nothing.
        app.mode = Mode::Command;
        app.command_buffer = "nosuchcommand".into();
        app.run_command();
        let screen = render(&mut app, 60, 24).join("\n");
        assert!(screen.contains("unknown command"), "{screen}");
    }

    /// A BOM'd file wears a badge in the viewer, and `:nobom` strips UTF-8
    /// BOMs while refusing to touch UTF-16 ones.
    #[test]
    fn bom_badge_and_nobom_strip() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("bommed.txt"), b"\xEF\xBB\xBFhello\n").unwrap();
        std::fs::write(d.path().join("plain.txt"), b"hello\n").unwrap();
        // UTF-16LE with BOM: FF FE + "hi" in LE code units.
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

        // Mark all three and strip.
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
        // A small PNG in the pane's directory.
        let mut img = image::RgbImage::new(20, 12);
        for px in img.pixels_mut() {
            *px = image::Rgb([30, 160, 90]);
        }
        img.save(d.path().join("pic.png")).unwrap();
        app.reload_both();
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "pic.png").unwrap();

        // F3 opens the image preview, not the hex/text viewer.
        app.handle_key(code(KeyCode::F(3))).unwrap();
        assert!(matches!(app.popup, Popup::ImageView { .. }), "image preview opened, got {:?}", app.popup);
        // Rendering decodes and caches a thumbnail sized to the box.
        let _ = render(&mut app, 80, 24);
        match &app.popup {
            Popup::ImageView { shown: Some((_, _, t)), error: None, .. } => {
                assert!(t.cols > 0 && t.rows > 0, "decoded to cells");
                assert_eq!((t.src_w, t.src_h), (20, 12));
            }
            other => panic!("no cached thumbnail: {:?}", other),
        }
        // Esc closes.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::None));
    }

    /// The status line shows the repo's branch when the pane is in one.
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
        // And on the frame after that. The status is lifted out of `app` for
        // the length of a frame rather than copied (see `App::take_git`), so a
        // path that forgets to put it back would show the branch once and then
        // look like a directory that is not in a repository at all.
        let again = render(&mut app, 120, 30).join("\n");
        assert!(again.contains("trunk"), "still there on the next frame:\n{again}");
    }

    /// Stage / unstage / discard through the app on a real throwaway repo.
    #[test]
    fn git_stage_unstage_and_discard_operate_on_the_selection() {
        let d = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(d.path()).unwrap();
        let git_ok = std::process::Command::new("git")
            .arg("-C").arg(&dir).args(["init", "-q"]).status()
            .map(|s| s.success()).unwrap_or(false);
        if !git_ok {
            eprintln!("no git; skipping");
            return;
        }
        for kv in [["user.email", "t@example.com"], ["user.name", "Test"], ["core.autocrlf", "false"]] {
            let _ = std::process::Command::new("git").arg("-C").arg(&dir).args(["config", kv[0], kv[1]]).status();
        }
        // Commit an initial file so we have a tracked file to modify/discard.
        std::fs::write(dir.join("tracked.txt"), "one\n").unwrap();
        std::process::Command::new("git").arg("-C").arg(&dir).args(["add", "."]).status().unwrap();
        std::process::Command::new("git").arg("-C").arg(&dir).args(["commit", "-qm", "init"]).status().unwrap();
        std::fs::write(dir.join("tracked.txt"), "one\ntwo\n").unwrap();

        let mut app = App::new(dir.clone(), dir.clone(), en_config()).unwrap();
        let _ = render(&mut app, 100, 40); // computes git status
        // Cursor onto tracked.txt (index 0 is `..`).
        let idx = app.active_pane().unwrap().entries.iter()
            .position(|e| e.name == "tracked.txt").unwrap();
        app.active_pane_mut().unwrap().cursor = idx;

        // Stage: the worktree change becomes staged.
        app.git_stage();
        let st = cian_core::git::status(&dir).unwrap();
        assert_eq!(st.mark_for(&dir.join("tracked.txt")), Some(cian_core::git::GitMark::Staged));

        // Unstage: back to a plain worktree modification.
        app.git_stage(); // (re-stage to ensure state)
        app.git_unstage();
        let st = cian_core::git::status(&dir).unwrap();
        assert_eq!(st.mark_for(&dir.join("tracked.txt")), Some(cian_core::git::GitMark::Modified));

        // Discard: confirm dialog, then the change is gone.
        let _ = render(&mut app, 100, 40);
        app.active_pane_mut().unwrap().cursor = idx;
        app.git_discard_prompt();
        assert!(matches!(app.popup, Popup::ConfirmDiscard { .. }), "discard confirms first");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("tracked.txt")).unwrap(), "one\n",
            "worktree change reverted");
    }

    /// And on the screen: the widest entry there is, whole, at a width that
    /// used to cut it.
    #[test]
    fn the_widest_entry_arrives_whole() {
        let widest = crate::manual_lines(&HashMap::new(), Lang::Ja)
            .into_iter()
            .max_by_key(|l| crate::util::width(l))
            .expect("the manual has entries");
        // Its last few characters: the part a cut takes away first.
        let tail: String = widest.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect();
        for (w, h) in [(80, 30), (100, 24), (140, 40)] {
            let (_d, mut app) = app_with_lang(&["a.txt"], "ja");
            app.handle_key(key('?')).unwrap();
            // Page down through the whole thing looking for the ending.
            let mut found = false;
            for _ in 0..40 {
                // A 全角 character is two cells and the second comes back as
                // a space, so the rendered row reads "リ ッ ク". Compare
                // without the spaces.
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

    /// Wrapping loses nothing and invents nothing: the rows put back together
    /// are the line that went in, and the continuations line up under the
    /// description rather than back at the margin.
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

    /// English breaks at a space when there is one to hand; Japanese has no
    /// spaces to break at and breaks where the width runs out.
    #[test]
    fn wrapping_prefers_a_space_but_does_not_need_one() {
        let rows = crate::util::wrap_words("copy the marked files to the other pane", 20);
        for r in &rows {
            assert!(!r.starts_with(' ') || r.is_empty(), "no row opens on a space: {r:?}");
            assert!(crate::util::width(r) <= 20);
        }
        // The break's own space stays where it was, so the rows put back
        // together are the text that went in.
        assert_eq!(rows.concat(), "copy the marked files to the other pane");

        let jp = crate::util::wrap_words("マークしたファイルを反対のペインへコピーします", 20);
        assert!(jp.len() > 1, "too wide for one row");
        for r in &jp {
            assert!(crate::util::width(r) <= 20, "row over the width: {r:?}");
        }
        assert_eq!(jp.concat(), "マークしたファイルを反対のペインへコピーします");
    }

    /// **One question, one Yes.** A dialog raised by a failure gets to offer
    /// the thing most likely to help, on the key everybody presses — not two
    /// answers on two letters, where the useful one is the letter only
    /// somebody who already knows the problem would find.
    ///
    /// The order is the point: `robocopy /B` first, because an ACL that does
    /// not name you is what a cian already started as administrator can
    /// actually get past; elevation only *after* that has been tried, because
    /// the one thing it fixes is cian not being administrator at all — which
    /// robocopy will have just said out loud.
    #[test]
    fn a_refused_copy_offers_robocopy_first_and_elevation_only_after() {
        let (d, mut app) = app_with(&["a.rs"]);
        let targets = vec![d.path().join("a.rs")];
        let dest = d.path().join("dest");

        // What the op-done handler builds on the first refusal.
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
        // The answer already given is carried, and said.
        assert!(screen.contains("already there are skipped"), "the skip choice is kept:\n{screen}");

        // And the second offer, which only exists because the first was tried.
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

    /// 画面の下にある行が増え減りしたフレームは、全部を塗り直す。
    /// 塗り直さないと、1行ずれた分の古い字（枠の罫線）が残る端末がある。
    #[test]
    fn one_more_line_at_the_bottom_paints_the_whole_screen_again() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let mut terminal = Terminal::new(TestBackend::new(100, 40)).unwrap();
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        app.full_repaint = false;
        // 同じ姿をもう一度描いても、塗り直しは要らない。
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert!(!app.full_repaint, "姿が変わっていないのに塗り直しています");
        // `:` を押すと下の行が1行増え、その上の枠が1行ずれる。
        app.mode = Mode::Command;
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert!(app.full_repaint, "下の行が1行増えたのに塗り直していません");
        app.full_repaint = false;
        app.mode = Mode::Normal;
        terminal.draw(|f| draw(f, &mut app)).unwrap();
        assert!(app.full_repaint, "下の行が1行減ったのに塗り直していません");
    }

    /// A long cwd in the pane title is shortened from the middle: the tail is
    /// what identifies a path, and clipping at the border lost exactly that.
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

    /// The visible-window optimization must render the same rows ratatui would:
    /// the cursor stays on screen and far-away rows are excluded.
    #[test]
    fn big_directory_windows_to_the_cursor() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..500 {
            std::fs::write(d.path().join(format!("file_{i:04}.rs")), b"x").unwrap();
        }
        // The right pane opens an empty dir so only the left column shows file_*.
        let empty = tempfile::tempdir().unwrap();
        let config = en_config();
        let mut app = App::new(d.path().to_path_buf(), empty.path().to_path_buf(), config).unwrap();
        app.focus(FocusedPane::Left);
        let idx = app
            .active_pane()
            .unwrap()
            .entries
            .iter()
            .position(|e| e.name == "file_0400.rs")
            .unwrap();
        app.active_pane_mut().unwrap().cursor = idx;
        let joined = render(&mut app, 120, 50).join("\n");
        assert!(joined.contains("file_0400.rs"), "the cursor row must be visible");
        assert!(joined.contains("file_0399.rs"), "its neighbour is on screen too");
        assert!(!joined.contains("file_0000.rs"), "rows far above are windowed out");
        assert!(!joined.contains("file_0499.rs"), "rows far below are windowed out");
    }

    #[test]
    fn the_status_and_hints_default_to_english_and_switch_to_japanese() {
        // Default is English.
        let (_d, mut app) = app_with(&["a.txt"]);
        let en = render(&mut app, 110, 40).join("\n");
        assert!(en.contains("items") && en.contains("help"), "English chrome:\n{en}");

        // lang=ja renders the chrome in Japanese. A wide (CJK) glyph occupies
        // two cells, so the row reconstruction inserts a space after each; strip
        // spaces before matching the words.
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

        // Walk to the last entry and activate it with the keyboard.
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

    /// Both directions must actually travel. The un-zoom used to read the
    /// focused pane's rect out of `layout_rects`, which by then described the
    /// *zoomed* layout — so `from` and `to` were both the full window and the
    /// transition, while running, moved nothing.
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

        // Rendering while zoomed overwrites layout_rects with the zoomed
        // layout — the exact condition that broke the way back.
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
        // 30% of a 100-wide window, give or take rounding.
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
        // The sort chip was removed; the item/mark counts stay.
        assert!(!screen.contains("name ▲"), "the sort indicator should be gone:\n{}", screen);
        assert!(screen.contains("items"));
        assert!(screen.contains("marks"));

        // Sorting still works even though it is no longer shown here.
        app.apply_sort_key(SortKey::Modified);
        assert_eq!(app.active_pane().unwrap().sort.key, SortKey::Modified);
    }

    #[test]
    fn the_key_hint_bar_is_contextual() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "en");
        let normal = render(&mut app, 110, 40).join("\n");
        assert!(normal.contains("sort"), "normal hints missing:\n{}", normal);
        assert!(normal.contains("filter"));

        // Visual mode advertises a different, shorter set.
        app.visual_start();
        let visual = render(&mut app, 110, 40).join("\n");
        assert!(visual.contains("extend"), "visual hints missing:\n{}", visual);
        assert!(!visual.contains("rename"), "normal-mode hints should be gone");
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
        // The row it would have used goes back to the listing.
        assert!(screen.contains("a.txt"));
    }

    /// The bottom rows are claimed one at a time, so a row must only be
    /// consumed by a bar that is actually drawn. Getting that wrong shifts
    /// everything below it down by one and blanks the last line.
    #[test]
    fn the_status_bar_sits_on_the_last_row_in_every_mode() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "en");

        let normal = render(&mut app, 110, 40);
        assert!(normal[39].contains("items"), "status row: {:?}", normal[39]);
        assert!(normal[38].contains("help"), "hints above it: {:?}", normal[38]);

        // Filter mode adds a prompt row above the hints; the status bar must
        // still be the bottom line.
        app.handle_key(key('/')).unwrap();
        let filtering = render(&mut app, 110, 40);
        assert!(filtering[39].contains("items"), "status row: {:?}", filtering[39]);
        assert!(filtering[37].contains("filter /"), "prompt row: {:?}", filtering[37]);
    }

    /// `? help` is the way out of not knowing any other key, so a narrow
    /// window must drop something else. Adding one hint used to push it off
    /// the end.
    #[test]
    fn the_help_hint_survives_a_narrow_window() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "en");
        for w in [40u16, 60, 80, 110, 200] {
            let screen = render(&mut app, w, 40).join("\n");
            assert!(screen.contains("? help"), "lost at width {}:\n{}", w, screen);
        }
    }

    /// A short window drops the hints rather than squeezing the listing out.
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

    /// Rounded corners are missing from several stock console fonts, so
    /// Windows font-links only the corners and the frame looks a few pixels
    /// out at each one. Square corners are in every font.
    #[test]
    fn border_corners_fall_back_to_square_where_fonts_lack_the_rounded_ones() {
        // An explicit setting always wins, on every platform.
        assert_eq!(resolve_border_type(Some("plain")), BorderType::Plain);
        assert_eq!(resolve_border_type(Some("square")), BorderType::Plain);
        assert_eq!(resolve_border_type(Some("rounded")), BorderType::Rounded);
        assert_eq!(resolve_border_type(Some("  Rounded  ")), BorderType::Rounded);
        // An unrecognised value falls through to the automatic choice rather
        // than failing; a bad config should not cost you your borders.
        let auto = resolve_border_type(None);
        assert_eq!(resolve_border_type(Some("nonsense")), auto);

        // Unix terminals handle the rounded set.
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

    /// Names are often Japanese here, and CJK characters take two cells. Using
    /// the character count to pad pushed everything after a Japanese name two
    /// columns right and off the edge.
    #[test]
    fn width_and_padding_count_cells_not_characters() {
        assert_eq!(width("work"), 4);
        assert_eq!(width("社内Wiki"), 8, "two cells per CJK character");
        assert_eq!("社内Wiki".chars().count(), 6, "which is not the character count");

        assert_eq!(width(&pad_to("社内Wiki", 12)), 12);
        assert_eq!(width(&pad_to("work", 12)), 12);
        // Already at or past the target: left alone rather than truncated.
        assert_eq!(pad_to("work", 2), "work");
    }

    /// The same lesson, for the other half of a column. `truncate` counted
    /// characters while `pad_to` counted cells, so a Japanese filename in the
    /// file pane was cut to 28 characters — 56 columns — and shoved the size
    /// and date columns off the right edge.
    #[test]
    fn truncation_counts_cells_too_so_columns_line_up() {
        assert_eq!(truncate("report.txt", 20), "report.txt", "shorter than the budget: untouched");
        // A wide character cannot always land exactly on the budget (five of
        // them plus the ellipsis is 11 of 12), so the guarantee is "no wider" —
        // which is why `fit` pads afterwards rather than trusting the cut.
        assert!(width(&truncate("第四四半期の報告書.txt", 12)) <= 12, "never wider than asked");
        assert!(truncate("第四四半期の報告書.txt", 12).ends_with('…'), "marked as cut");
        // A budget that cannot fit even one wide character still holds the line.
        assert_eq!(truncate("日本語", 1), "…");

        // What the file pane actually does: every name occupies the same width,
        // whatever script it is written in.
        for name in ["report_final.txt", "第四四半期の報告書.txt", "設計メモ.md", "a"] {
            assert_eq!(width(&fit(name, 12)), 12, "column width for {name}");
        }

        // **`truncate_middle` のほうの組も同じである。** パレット・書庫・`:du`・
        // `git log` の4つは `format!("{:<w$}", truncate*(…), w = …)` で書かれて
        // いて、**切るのは桁・詰めるのは字**という食い違いを持っていた
 // `{:<w$}` は `{:<14}` と同じで字で詰めるのに、
        // `scripts/widths.py` は数字の形しか見ていなかったので素通りしていた。
        //
        // ここで押さえるのは組の約束である。「切ってから詰めたものは、ちょうど
        // その桁」。呼び出し側がこの組を通っているかは `widths.py` が見る。
        for name in ["deploy.log", "第四四半期の報告書.txt", "会議メモ.txt", "ｶﾞｷﾞｸﾞ"] {
            assert_eq!(
                width(&pad_to(&truncate_middle(name, 12), 12)),
                12,
                "middle-truncated column width for {name}",
            );
        }

        // 混ざっていても同じである。半角カナ・その濁点（0桁）・全角・半角英数である。
        assert_eq!(width(&fit("ｱｲｳ ｶﾞｷﾞ あaＡ1 の長い名前", 16)), 16);
    }

    #[test]
    fn the_menu_offers_the_new_entries() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);
        app.focus(FocusedPane::Left);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        // Top level carries the groups + Shortcuts; the old flat entries now
        // live one level down.
        for want in [MenuItem::InspectMenu, MenuItem::ViewMenu, MenuItem::Shortcuts] {
            assert!(items.contains(&want), "{:?} missing from {:?}", want, items);
        }
        // Attributes / Hash are under Inspect ▸; Show-hidden is under View ▸.
        let inspect = app.submenu_children(MenuItem::InspectMenu).unwrap();
        assert!(inspect.contains(&MenuItem::Attributes) && inspect.contains(&MenuItem::Hash));
        let view = app.submenu_children(MenuItem::ViewMenu).unwrap();
        assert!(view.contains(&MenuItem::HiddenToggle));
    }

    /// `M` opens the context menu on every terminal (Shift+Enter can't be
    /// distinguished from Enter on e.g. macOS Terminal.app).
    #[test]
    fn m_key_opens_the_context_menu() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);
        app.focus(FocusedPane::Left);
        app.handle_key(KeyEvent::new(KeyCode::Char('M'), KeyModifiers::SHIFT)).unwrap();
        assert!(matches!(app.popup, Popup::ContextMenu { .. }), "M opened the menu");
        // Also works when the terminal doesn't tag the uppercase char with SHIFT.
        app.popup = Popup::None;
        app.handle_key(KeyEvent::new(KeyCode::Char('M'), KeyModifiers::NONE)).unwrap();
        assert!(matches!(app.popup, Popup::ContextMenu { .. }), "M works without a SHIFT tag too");
    }

    /// The copy confirmation has to say what the two answers are *about*.
    ///
    /// `y` skips the duplicates and `a` overwrites them, and until this landed
    /// the popup listed the sources and the destination and nothing else — so
    /// the choice between those two was made without knowing whether there
    /// were duplicates at all, let alone which. Checked on the rendered screen
    /// rather than on the field, because a count nobody can see is not an
    /// answer to that.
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
        // The colliding rows are marked, and marked ones are listed first —
        // a collision at position twenty is exactly the one worth showing.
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

    /// The other half: with no collisions the popup says nothing about them.
    /// A line that always appears cannot be read as a warning.
    #[test]
    fn a_copy_with_no_collisions_says_nothing_about_them() {
        let (_l, _r, mut app) = app_two_dirs(&["a.txt"], &["b.txt"]);
        app.mark_all();
        app.start_transfer(PendingOp::Copy);
        let screen = render(&mut app, 100, 40).join("\n");
        assert!(!screen.contains("already there"), "no collisions, so no line:\n{screen}");
        assert!(!screen.contains('↑'), "nothing to mark");
    }

    /// Moving off an image asks the main loop for a full terminal clear.
    /// Terminal graphics are painted outside the cell buffer, so without it
    /// the picture stays on screen over the next file — which looked exactly
    /// like "the file after a png has no preview".
    #[test]
    fn leaving_an_image_preview_clears_only_when_it_drew_pixels() {
        let d = tempfile::tempdir().unwrap();
        // A real 2x2 PNG, plus a text file to move onto.
        let png: &[u8] = &[0x89,0x50,0x4E,0x47,0x0D,0x0A,0x1A,0x0A,0,0,0,0x0D,0x49,0x48,0x44,0x52,
            0,0,0,2,0,0,0,2,8,2,0,0,0,0xFD,0xD4,0x9A,0x73,0,0,0,0x16,0x49,0x44,0x41,0x54,
            0x78,0x9C,0x62,0xF8,0xCF,0xC0,0,0,0x03,0x01,0x01,0,0x18,0xDD,0x8D,0xB0,
            0,0,0,0,0x49,0x45,0x4E,0x44,0xAE,0x42,0x60,0x82];
        std::fs::write(d.path().join("pic.png"), png).unwrap();
        std::fs::write(d.path().join("after.txt"), "plain text after the picture\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        app.preview_on = true;   // 既定は切

        let go = |app: &mut App, name: &str| {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == name).unwrap();
        };
        go(&mut app, "pic.png");
        let _ = render(&mut app, 100, 30);
        app.full_clear = false; // ignore anything the first frame asked for

        // Onto the text file. A wipe is only owed when the picture was drawn
        // with the terminal's own protocol — those pixels are not in the cell
        // buffer ratatui diffs against. Half-blocks are ordinary cells, and
        // wiping for them costs a full repaint of the window on every step
        // through a folder of images, which showed as a black flash.
        go(&mut app, "after.txt");
        let out = render(&mut app, 100, 30).join("\n");
        assert_eq!(
            app.full_clear,
            app.gfx_picker.is_some(),
            "a wipe only when pixels were drawn",
        );
        assert!(out.contains("plain text after"), "and the text is drawn: {out}");

        // A steady text preview asks for nothing at all.
        app.full_clear = false;
        let _ = render(&mut app, 100, 30);
        assert!(!app.full_clear, "a steady text preview asks for no clears");
    }

    /// A directory under the cursor previews as its listing.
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

    /// ポップアップのボタンは**描かれた桁数**の枠に入る。
    ///
    /// `[ コピー ]` は7字だが10桁。字数で作った枠に入れると ratatui が7桁で
    /// 切って `[ コピ` になる。押せる幅も同じ枠なので、
    /// 見えているボタンの右半分が押せていなかった。
    #[test]
    fn a_popup_button_is_as_wide_as_it_is_drawn() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.lang = Lang::Ja;
        app.open_popup(Popup::Notice { lines: vec!["ためし".into()] });
        let _ = render_buf(&mut app, 100, 30);
        // **枠そのものを見る、描かれた字ではなく。** 画面を文字列にすると
        // 全角の2セル目が空白で戻るので、`contains("[ コピー ]")` は正しく
        // 描けていても外れる。押せる範囲は枠で決まるので、枠を測る。
        let widths: Vec<u16> = app.popup_zones.iter().map(|z| z.rect.width).collect();
        // `[ コピー ]` は7字・10桁（`[`+空白+全角3つ+空白+`]`）。`[ 閉じる ]` も同じである。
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
        // Open the file, then Shift+Enter for the viewer's menu, and take the
        // item that reveals it. (Shift+Enter used to reveal it directly; it is
        // the keyboard's right-click now, and revealing moved into the menu.)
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

/// What a frame costs, on this machine, in a directory big enough to fill the
/// pane. Not an assertion — "fast enough" is not something a test can decide —
/// but a number that can be taken before and after a change to the drawing
/// path, which is the only way to tell tuning from fiddling.
///
///     cargo test --release -p cian-tui -- --ignored frame_cost --nocapture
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

        // Warm: the first frame pays for whatever is lazily built.
        for _ in 0..20 {
            let _ = render(&mut app, 200, 60);
        }
        // The minimum of many runs, not the mean: a laptop's scheduler adds
        // time and never removes it, so the fastest run is the closest thing to
        // what the code actually costs.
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
        // Two heights, so the fixed cost of a frame can be told apart from what
        // each row of the listing costs.
        let tall = cost(&mut app, 200, 60);
        let short = cost(&mut app, 200, 14);
        eprintln!("frame_cost: {tall:?} per frame, 200x60, two panes of 2000 files");
        eprintln!("frame_cost: {short:?} per frame, 200x14 (same panes, 46 fewer rows each)");
        app.preview_on = false;
        let tall_np = cost(&mut app, 200, 60);
        eprintln!("frame_cost: {tall_np:?} 200x60 with no preview panel");

        // The same window, the same everything, with almost nothing to list:
        // the difference is what the rows themselves cost.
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

/// The spinner turns, and turns in glyphs the window can actually draw.
///
/// The window draws with one font and no fallback, and the Japanese Nerd Fonts
/// it looks for have no braille block — so a braille spinner was ten frames of
/// the same missing glyph there, which is a spinner that does not spin. Hence
/// both halves of this: that the frame changes with time, and that it stays out
/// of U+2800.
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

/// Everything cian draws has to exist in the font that draws it.
///
/// The window loads one font and has no fallback chain, so a character that
/// font does not have is not substituted, it is *blank* — and a blank is
/// indistinguishable from a bug. These are the ones HackGen Console NF (and
/// the Nerd Fonts beside it) turned out not to have: emoji, braille, and a
/// handful of stray dingbats. Checked against the source rather than against
/// the font, because the font is not on the machine that runs the tests.
mod the_window_can_draw_what_cian_writes {
    /// Found missing by walking the cmap of every font on the machine cian is
    /// written on. Replaced, in that order, with § ↑ ↓ ▣ ⇦ ↻ ◈ ◆.
    const ABSENT: &[char] = &['⚙', '👍', '👎', '📎', '⌫', '⏳', '✦', '🔑'];

    #[test]
    fn no_glyph_the_font_lacks_reaches_the_screen() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut bad = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            // This file names them in order to forbid them.
            if path.file_name().and_then(|n| n.to_str()) == Some("tests.rs") {
                continue;
            }
            for (n, line) in std::fs::read_to_string(&path).unwrap().lines().enumerate() {
                // A comment is not drawn, and the reasoning is worth keeping
                // in the words of the thing it is about.
                if line.trim_start().starts_with("//") {
                    continue;
                }
                for c in line.chars() {
                    let missing = ABSENT.contains(&c)
                        || ('\u{2800}'..='\u{28FF}').contains(&c) // braille
                        || c >= '\u{1F000}'; // emoji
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

/// The desktop views say how far down the listing they are.
///
/// They said it in grey on grey — a │ thumb on a │ track, one shade apart —
/// which was reported as there being no scrollbar at all, and the grid did not
/// say it at all. Both draw a solid block now, and the grid's is clickable and
/// answers the wheel.
mod the_desktop_views_show_where_they_are {
    use super::*;

    /// Enough files that a page cannot hold them.
    fn plenty() -> Vec<String> {
        (0..200).map(|i| format!("file{i:03}.txt")).collect()
    }

    /// Every symbol the frame drew, as one string.
    fn painted(app: &mut App, w: u16, h: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| buf[(x, y)].symbol().to_string())
            .collect()
    }

    /// …and the classic view's is still exactly its border.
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

/// Switching the language switches the menu too.
///
/// It did not: the menu and the manual read `menu_lang`, the switch moved
/// `lang`, and "Switch to English" left the menu it had just been chosen from
/// in Japanese.
mod switching_language_switches_the_menu {
    use super::*;

    /// The menu as one string, with the padding taken out — a 全角 character
    /// occupies two cells and the second of them is blank, so the text read
    /// back off the screen has a space inside every Japanese word.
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
        // As `cian.set_option("menu_lang", "ja")` would leave it.
        app.menu_lang = Lang::Ja;
        app.menu_lang_pinned = true;
        app.run_menu_item(MenuItem::Lang).unwrap();
        assert_eq!(app.lang, Lang::Ja, "the interface switched");
        assert_eq!(app.menu_lang, Lang::Ja, "and the menu stayed where init.lua put it");
    }
}

/// 空白の無い長い一語があっても、**メッセージの続きが消えない**。
///
/// 300 文字の名前でファイルを作ろうとしたとき、メッセージに出るのは `touch` の
/// 4文字だけで、対象のパスも断られた理由（`File name too long`）も見えなかった。
/// 高さは `wrap_input`（どこででも折る）で数え、描くほうは ratatui の `Wrap`
/// （空白でしか折らない）に任せていたので、**測ったものと描くものが違った**。
/// 折れない一語は、どこにも置けずに消える。
///
/// 意地の悪い名前の全件検査（`sweep.py --names`）で出た。
#[test]
fn a_notice_with_one_very_long_word_still_shows_the_rest() {
    let (_d, mut app) = app_with(&["a.txt"]);
    let long = "x".repeat(300);
    app.popup = Popup::Notice {
        lines: vec![format!("touch /tmp/{long}"), "File name too long (os error 63)".into()],
    };
    let screen = render(&mut app, 100, 30).join("\n");
    assert!(screen.contains("File name too long"), "理由が出ていない:\n{screen}");
    assert!(screen.contains("touch /tmp/"), "何をしようとしたかが出ていない:\n{screen}");
    // 長い一語も、折られて出ている（丸ごと消えていない）。
    assert!(screen.contains("xxxxxxxxxx"), "折れた一語が出ていない:\n{screen}");
}
