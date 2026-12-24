    use super::*;
use crate::ai::StoredChatExt;
    use ratatui::backend::TestBackend;
    use ratatui::widgets::BorderType;

    /// 使用中のテーマは、プロセス全体で1つの変数にある。並行して走る試験が互いの色を変えないように、
    /// テーマを変える試験と色を確かめる試験は、先に `THEME_LOCK` を取る。
    static THEME_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// 端末版のソースのファイルを、下のフォルダも含めて返す。画面に出る文と字を調べる試験が使う。
    /// 試験のファイルは除く。文や字の見本を持つが、cian が画面に出すものではないためである。
    fn screen_sources() -> Vec<std::path::PathBuf> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut dirs = vec![root.clone()];
        let mut files = Vec::new();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).expect("the source directory") {
                let path = entry.expect("a source file").path();
                if path.is_dir() {
                    if path != root.join("tests") {
                        dirs.push(path);
                    }
                } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                    files.push(path);
                }
            }
        }
        // ファイルを取りこぼすと、試験は何も調べずに成功する。フォルダごとに1つは含むことを確かめる。
        for sub in ["actions", "render", "viewer"] {
            assert!(files.iter().any(|f| f.starts_with(root.join(sub))), "no source read from {sub}/");
        }
        files
    }

    fn key(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
    }
    fn code(k: KeyCode) -> KeyEvent {
        KeyEvent::new(k, KeyModifiers::NONE)
    }

    /// `:q` でビューアを閉じる。Esc は状態を1つ戻すだけで、vi と同じくファイルを閉じない。
    fn quit_viewer(app: &mut App) {
        for k in [':', 'q'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
    }

    /// `:q!` でビューアを閉じ、保存していない編集を破棄する。
    fn quit_viewer_discarding(app: &mut App) {
        for k in [':', 'q', '!'] {
            app.handle_key(key(k)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
    }

    /// 表示を英語にした既定の設定を返す。試験が照合する文言が英語のためである。
    /// cian の既定は日本語で、`the_interface_is_japanese_unless_asked` が確かめる。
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

    /// `names` のファイルを入れた一時フォルダを、両方のペインで開いた App を返す。
    fn app_with(names: &[&str]) -> (tempfile::TempDir, App) {
        app_with_keymaps(names, Vec::new())
    }

    /// `app_with` と同じ App を、`lang` の設定を指定して作る。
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

    /// `app_with` と同じ App を、`cian.set_keymap` の割り当てを加えて作る。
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

    /// 裏で動く処理（まとめてのコピー・圧縮・展開）が終わるまで待つ。上限は約10秒とする。
    /// 確かめるのは終わるかどうかであり、上限が短いと、負荷の高い機械で誤って失敗するためである。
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

    /// 描画し、重いプレビューの読み込みを待ち、もう一度描く。利用者がカーソルを止めて待つ操作と同じである。
    fn settled(app: &mut App, w: u16, h: u16) -> ratatui::buffer::Buffer {
        // 待つものは、カーソルが止まって読み込みが始まることと、画像を展開するスレッドが終わることの2つである。
        // 途中の画面には「reading…」が出る。
        for _ in 0..40 {
            let buf = render_buf(app, w, h);
            if app.preview_wanted.is_none() && app.preview_decode.is_none() {
                // 届いた結果を描くため、もう一度描画する。
                return render_buf(app, w, h);
            }
            drop(buf);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        render_buf(app, w, h)
    }

    /// 画像のプレビューが出るまで描画を繰り返し、シェルパネルの範囲にある半角ブロックの数を返す。
    /// 上限の約10秒までに画像が出なければ、0 を返す。
    fn picture_cells(app: &mut App) -> usize {
        for _ in 0..500 {
            let buf = render_buf(app, 100, 30);
            let sh = app.layout_rects.shell;
            let cells = (sh.y..sh.y + sh.height)
                .flat_map(|y| (sh.x..sh.x + sh.width).map(move |x| (x, y)))
                .filter(|(x, y)| buf[(*x, *y)].symbol() == "▀")
                .count();
            if cells > 0 {
                return cells;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        0
    }

    /// ファイルの走査を、主ループと同じ呼び方で終わるまで進める。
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

    /// 描画し、色を確かめられるように元のバッファを返す。
    fn render_buf(app: &mut App, w: u16, h: u16) -> ratatui::buffer::Buffer {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        terminal.backend().buffer().clone()
    }

    /// 描画し、ビューアのカーソルの下にある文字と、文字色・背景色を返す。
    /// 文字が背景と同じ色で描かれ、読めなくなる不具合を検出するためである。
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

    /// `app` を `w`x`h` の試験用の端末に描き、各行の文字を返す。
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

    /// `want` に一致する最初の押下範囲の中央をクリックする。範囲は描画のときに登録される。
    /// 範囲が無い場合は false を返す。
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

    /// 境界線をつかみ、`to` まで動かして離す。
    fn drag_divider(app: &mut App, target: DividerTarget, to: (u16, u16)) {
        let d = app
            .dividers
            .iter()
            .copied()
            .find(|d| d.target == target)
            .unwrap_or_else(|| panic!("no divider for {:?} in {:?}", target, app.dividers));
        // 境界線の中央をつかむ。角はタブの名前と同じセルにあり、クリックがタブへ渡るためである。
        let grab = (d.zone.x + d.zone.width / 2, d.zone.y + d.zone.height / 2);
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), grab.0, grab.1));
        assert!(app.drag.is_some(), "grabbing the seam should start a drag");
        app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), to.0, to.1));
        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), to.0, to.1));
        assert!(app.drag.is_none(), "releasing should end the drag");
    }

    /// 左右のペインで別のディレクトリを開いた App を返す。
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

    /// 検索のスレッドが終わるまで、結果を受け取りながら待つ。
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

    /// 階層を平らにした一覧がペインに入るまで待つ。
    /// ペインに入れる検索は終わると同時に消え、`drain_find` では `done` を確認できないためである。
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

    /// 左右のペインに1つずつファイルを置き、カーソルを先頭に置いた App を返す。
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

    /// 裏で動くファイルの操作が終わるまで待つ。
    fn drain_op(app: &mut App) {
        for _ in 0..200 {
            if app.op_job.is_none() { break; }
            app.poll_op_job();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// `:` のコマンドを入力し、Enter を押下した場合と同じ処理を走らせる。
    fn run_cmd(app: &mut App, line: &str) {
        app.set_command_line(line);
        app.mode = Mode::Command;
        app.run_command();
    }

    // ---- キーボードでのペインの大きさの変更 ----

    fn ctrl_shift(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::CONTROL | KeyModifiers::SHIFT)
    }

    // ---- 編集・確認・検索・履歴 ----

    /// note.txt に `lines` を書いてビューアで開き、カーソルを 0 行目に置く。
    fn viewer_on(lines: &str) -> (tempfile::TempDir, App) {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("note.txt"), lines).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        // OS のクリップボードを使わない。並行して走る試験が、互いのコピーと開発者のクリップボードを読むためである。
        // SSH 先の機械と同じく、cian の中のコピーだけで動くことも確かめられる。
        app.clipboard = None;
        app.active_pane_mut().unwrap().cursor =
            app.active_pane().unwrap().entries.iter().position(|e| e.name == "note.txt").unwrap();
        // Enter は一覧のあったペインの中にビューアを開く。
        // 多くの試験は全体に広げた形を確かめるため、F12 で広げる。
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

    /// 書庫の中を移動する試験のために、小さな階層を持つ zip を作る。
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

    /// `s` の文字を1つずつキーとしてビューアへ送る。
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
mod wording;
