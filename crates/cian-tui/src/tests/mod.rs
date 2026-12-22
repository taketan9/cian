    use super::*;
use crate::ai::StoredChatExt;
    use ratatui::backend::TestBackend;
    use ratatui::widgets::BorderType;

    /// The active theme lives in a process-wide global, so tests that mutate or
    /// assert on it must not run concurrently with each other. They all take this
    /// lock first.
    static THEME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }
    fn code(k: KeyCode) -> KeyEvent {
        KeyEvent::new(k, KeyModifiers::NONE)
    }

    /// Close the file the viewer is reading, the way it closes: `:q` — Esc
    /// peels state and stops, as it does in vi.
    fn quit_viewer(app: &mut App) {
        for k in [':', 'q'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
    }

    /// Close it and throw away unsaved edits.
    fn quit_viewer_discarding(app: &mut App) {
        for k in [':', 'q', '!'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
    }

    /// An app rooted at a temp dir containing `names`.
    /// A default config that asks for English, which is what the assertions
    /// in this file read. cian's own default is Japanese — see
    /// `the_interface_is_japanese_unless_asked`.
    fn en_config() -> cian_lua::Config {
        let mut c = cian_lua::Config::default();
        c.options.lang = Some("en".into());
        c
    }

    /// python3 を起動できるかを返す。模擬の AI は python3 で動くため、無い機械では AI の試験を飛ばす。
    fn have_python() -> bool {
        std::process::Command::new("python3")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    /// 英語の設定に、模擬の応答を返す AI を足して返す。
    fn mock_ai_config() -> cian_lua::Config {
        let mut config = en_config();
        config.ai = Some(cian_lua::AiOptions {
            python: "python3".into(),
            auth_mode: "mock".into(),
            ..Default::default()
        });
        config
    }

    /// 一時フォルダに git の作業ツリーを作り、試験用の名前と `extra` の設定を入れる。
    /// 名前を入れるのは、コミットが実行する機械の全体の設定に左右されないためである。git が無い機械では None を返す。
    fn git_repo(extra: &[[&str; 2]]) -> Option<(tempfile::TempDir, PathBuf)> {
        let d = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(d.path()).unwrap();
        let git_ok = std::process::Command::new("git")
            .arg("-C")
            .arg(&dir)
            .args(["init", "-q"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !git_ok {
            return None;
        }
        for kv in [["user.email", "t@example.com"], ["user.name", "Test"]].iter().chain(extra) {
            let _ = std::process::Command::new("git").arg("-C").arg(&dir).args(["config", kv[0], kv[1]]).status();
        }
        Some((d, dir))
    }

    /// 開いているペインのカーソルを、名前が `name` の行へ動かす。名前の行が無い場合は試験を失敗させる。
    fn cursor_on(app: &mut App, name: &str) {
        let at = app.active_pane().unwrap().entries.iter().position(|e| e.name == name).unwrap();
        app.active_pane_mut().unwrap().cursor = at;
    }

    fn app_with(names: &[&str]) -> (tempfile::TempDir, App) {
        app_with_keymaps(names, Vec::new())
    }

    /// Like `app_with`, but with the `lang` option set.
    fn app_with_lang(names: &[&str], lang: &str) -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        for n in names {
            std::fs::write(dir.path().join(n), b"").unwrap();
        }
        let p = dir.path().to_path_buf();
        let mut config = en_config();
        config.options.lang = Some(lang.to_string());
        let app = App::new(p.clone(), p, config).unwrap();
        (dir, app)
    }

    /// Like `app_with`, but with `cian.set_keymap` overrides applied.
    fn app_with_keymaps(names: &[&str], keymaps: Vec<(&str, String)>) -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        for n in names {
            std::fs::write(dir.path().join(n), b"").unwrap();
        }
        let p = dir.path().to_path_buf();
        let mut config = en_config();
        config.keymaps = keymaps.into_iter().map(|(k, a)| (k.to_string(), a)).collect();
        let app = App::new(p.clone(), p, config).unwrap();
        (dir, app)
    }

    /// Spin the op-job worker to completion (bulk copy/zip/extract run threaded).
    ///
    /// **待つ長さは 10 秒とする。** 2 秒（400 回 × 5ms）では、ほかの試験と
    /// 並んで走る混んだ機械で `op job did not finish` と失敗する。ここで見て
    /// いるのは「仕事が終わるか」であって「2 秒で終わるか」ではない。秒数を
    /// 基準にした検査は、遅い機械で誤った失敗を報告する。
    fn drain_op_job(app: &mut App) {
        for _ in 0..2000 {
            if app.op_job.is_none() {
                return;
            }
            app.poll_op_job();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("op job did not finish");
    }

    /// Draw, wait out the settle a heavy preview asks for, and draw again —
    /// what holding still in front of one actually does.
    fn settled(app: &mut App, w: u16, h: u16) -> ratatui::buffer::Buffer {
        // Two waits, and they are different: the first is the cursor resting
        // long enough for a heavy file to be read at all, the second is the
        // decoder thread finishing. Frames in between draw "reading…".
        for _ in 0..40 {
            let buf = render_buf(app, w, h);
            if app.preview_wanted.is_none() && app.preview_decode.is_none() {
                // One more, now that whatever arrived can be drawn.
                return render_buf(app, w, h);
            }
            drop(buf);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        render_buf(app, w, h)
    }

    /// Drive a running file scan to its end, the way the main loop would.
    fn drain_file_scan(app: &mut App) {
        for _ in 0..2000 {
            if app.file_scan.is_none() {
                return;
            }
            app.poll_file_scan();
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("the walk never finished");
    }

    /// Render and hand back the raw buffer, for checking colors.
    fn render_buf(app: &mut App, w: u16, h: u16) -> ratatui::buffer::Buffer {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    /// Render `app` onto a `w`x`h` test terminal and return the text of each row.
    /// Render, and hand back the cell under the viewer's cursor with its
    /// colours — the only way to catch "the character is there but painted the
    /// same shade as the block behind it".
    fn cursor_cell(app: &mut App, w: u16, h: u16) -> (String, Color, Color) {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        let (line, col) = match &app.popup {
            Popup::Viewer { line, col, .. } => (*line, *col),
            other => panic!("not a viewer: {other:?}"),
        };
        let b = app.viewer_rect;
        let x = b.x + app.viewer_gutter + col as u16;
        let y = b.y + line as u16;
        let c = &buf[(x, y)];
        (c.symbol().to_string(), c.fg, c.bg)
    }

    fn render(app: &mut App, w: u16, h: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        (0..buf.area.height)
            .map(|y| {
                (0..buf.area.width)
                    .map(|x| buf[(x, y)].symbol().to_string())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    }

    /// Click the centre of the first popup zone matching `want`, after a render
    /// has registered the zones. Returns false if no such zone exists.
    fn click_zone(app: &mut App, want: ZoneKind) -> bool {
        let hit = app.popup_zones.iter().find(|z| z.kind == want).map(|z| z.rect);
        match hit {
            Some(r) => {
                app.handle_mouse(mouse(
                    MouseEventKind::Down(MouseButton::Left),
                    r.x + r.width / 2,
                    r.y,
                ));
                true
            }
            None => false,
        }
    }

    fn mouse(kind: MouseEventKind, col: u16, row: u16) -> MouseEvent {
        MouseEvent { kind, column: col, row, modifiers: KeyModifiers::NONE }
    }

    /// Grab a divider, drag it, release. Returns the app for further asserts.
    fn drag_divider(app: &mut App, target: DividerTarget, to: (u16, u16)) {
        let d = app
            .dividers
            .iter()
            .copied()
            .find(|d| d.target == target)
            .unwrap_or_else(|| panic!("no divider for {:?} in {:?}", target, app.dividers));
        // Grab the middle of the seam, not its very corner — the corner shares
        // a cell with a tab label, which now wins the click.
        let grab = (d.zone.x + d.zone.width / 2, d.zone.y + d.zone.height / 2);
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), grab.0, grab.1));
        assert!(app.drag.is_some(), "grabbing the seam should start a drag");
        app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), to.0, to.1));
        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), to.0, to.1));
        assert!(app.drag.is_none(), "releasing should end the drag");
    }

    /// An app with two *different* directories, one per pane.
    fn app_two_dirs(
        left: &[&str],
        right: &[&str],
    ) -> (tempfile::TempDir, tempfile::TempDir, App) {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        for n in left {
            std::fs::write(l.path().join(n), b"x").unwrap();
        }
        for n in right {
            std::fs::write(r.path().join(n), b"y").unwrap();
        }
        let app = App::new(
            l.path().to_path_buf(),
            r.path().to_path_buf(),
            en_config(),
        )
        .unwrap();
        (l, r, app)
    }

    fn app_with_ssh() -> (tempfile::TempDir, App) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"x").unwrap();
        let mut config = en_config();
        config.ssh_hosts = vec![
            cian_lua::SshHost {
                name: "web1".into(),
                host: "10.0.1.11".into(),
                users: vec![cian_lua::SshUser::plain("root"), cian_lua::SshUser::plain("deploy")],
                port: None,
                notes: None,
            },
            cian_lua::SshHost {
                name: "db1".into(),
                host: "10.0.2.31".into(),
                users: vec![cian_lua::SshUser {
                    name: "postgres".into(),
                    password: Some("hunter2".into()),
                    password_cmd: None,
            key: None,
            key_pass: None,
                }],
                port: Some(2222),
                notes: None,
            },
        ];
        let p = dir.path().to_path_buf();
        let app = App::new(p.clone(), p, config).unwrap();
        (dir, app)
    }

    /// Wait for the search worker to finish, draining as it goes.
    fn drain_find(app: &mut App) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            app.poll_find_job();
            if app.find_job.as_ref().and_then(|j| j.done).is_some() {
                app.poll_find_job();
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("search did not finish");
    }

    fn find_tree() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("src/deep")).unwrap();
        std::fs::create_dir_all(d.path().join("build")).unwrap();
        std::fs::write(d.path().join("readme.md"), b"").unwrap();
        std::fs::write(d.path().join("src/main.rs"), b"").unwrap();
        std::fs::write(d.path().join("src/deep/main.rs"), b"").unwrap();
        std::fs::write(d.path().join("build/main.o"), b"").unwrap();
        d
    }

    /// Wait until a branch view / panelize has installed its flat listing.
    /// `drain_find` cannot be used: routing to a pane releases the job the moment
    /// it completes, so there is no lingering `done` for it to observe.
    fn drain_until_flat(app: &mut App) {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            app.poll_find_job();
            if app.active_pane().map(|p| p.is_flat()).unwrap_or(false) {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("branch view did not build");
    }

    /// Two panes, one file each, both cursors on the first entry.
    fn two_panes_with(
        a: &str,
        b: &str,
    ) -> (tempfile::TempDir, tempfile::TempDir, App) {
        let l = tempfile::tempdir().unwrap();
        let r = tempfile::tempdir().unwrap();
        std::fs::write(l.path().join("a.txt"), a).unwrap();
        std::fs::write(r.path().join("b.txt"), b).unwrap();
        let app = App::new(l.path().to_path_buf(), r.path().to_path_buf(), en_config())
            .unwrap();
        (l, r, app)
    }

    /// Wait for a background file operation to finish.
    fn drain_op(app: &mut App) {
        for _ in 0..200 {
            if app.op_job.is_none() { break; }
            app.poll_op_job();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// Run a `:`-command as if it were typed and Enter pressed.
    fn run_cmd(app: &mut App, line: &str) {
        app.set_command_line(line);
        app.mode = Mode::Command;
        app.run_command();
    }

    // ---- 画面の幅は桁で測る ----
    //
    // **どちらも日本語でしか出ない。** 英語なら字数と桁数が同じなので、
    // `chars().count()` で作った枠はぴったり合う。実際に見つかったのは
 // 端末版を本物の pty で動かしたときである。

    // ---- keyboard pane resize ----

    fn ctrl_shift(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::CONTROL | KeyModifiers::SHIFT)
    }

    // ---- editing, confirms, search, history refinements ----

    /// Open note.txt ("alpha…delta") in the viewer, cursor on line 0.
    fn viewer_on(lines: &str) -> (tempfile::TempDir, App) {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("note.txt"), lines).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        // No system clipboard: these tests run in parallel on one machine and
        // would otherwise yank and paste through the *developer's* clipboard,
        // reading each other's copies. cian's own yank is the path that has to
        // work anyway — it is what a machine over SSH has.
        app.clipboard = None;
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "note.txt").unwrap();
        // Enter opens the panel where the file was listed; F12 gives it the
        // window, which is the shape most of these tests are about.
        app.handle_key(code(KeyCode::Enter)).unwrap();
        app.handle_key(code(KeyCode::F(12))).unwrap();
        let _ = render(&mut app, 100, 30);
        (d, app)
    }

    fn viewer_lines(app: &App) -> Vec<String> {
        match &app.popup {
            Popup::Viewer { view, .. } => view.lines.clone(),
            other => panic!("not a viewer: {other:?}"),
        }
    }

    /// A zip with a small tree, for the archive-browse tests.
    fn make_browse_zip(dir: &std::path::Path) -> PathBuf {
        use std::io::Write;
        let path = dir.join("bundle.zip");
        let f = std::fs::File::create(&path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts: zip::write::FileOptions<'_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        w.start_file("top.txt", opts).unwrap();
        w.write_all(b"top level\n").unwrap();
        w.start_file("docs/readme.md", opts).unwrap();
        w.write_all(b"# hello from inside\n").unwrap();
        w.start_file("docs/deep/note.txt", opts).unwrap();
        w.write_all(b"deep note\n").unwrap();
        w.finish().unwrap();
        path
    }

    /// Drive the viewer with a sequence of plain-char keys.
    fn vkeys(app: &mut App, s: &str) {
        for c in s.chars() {
            app.handle_key(key(c)).unwrap();
        }
    }

mod editor;
mod viewer;
mod viewpanel;
mod ai;
mod remote;
mod shell;
mod compare;
mod theme;
mod render;
mod mouse;
mod popups;
mod files;
mod search;
mod panes;
