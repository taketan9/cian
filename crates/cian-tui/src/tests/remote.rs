//! SSH・SFTP・リモートのペインの試験。

use super::*;

    #[test]
    fn the_context_menu_drills_into_submenus_and_back() {
        // SSH のホストがあると、ファイルのメニューに「転送 ▸」のグループが出る。
        let (_d, mut app) = app_with_ssh();
        app.open_context_menu(5, 5);
        let has_group = matches!(&app.popup, Popup::ContextMenu { items, .. } if items.contains(&MenuItem::SendMenu));
        assert!(has_group, "file menu has a Transfer group");

        // 中に入ると、SFTP の操作と「戻る」が並ぶ。
        app.run_menu_item(MenuItem::SendMenu).unwrap();
        match &app.popup {
            Popup::ContextMenu { items, .. } => {
                assert!(items.contains(&MenuItem::ScpUpload));
                assert!(items.contains(&MenuItem::Back));
            }
            other => panic!("expected the submenu, got {:?}", other),
        }
        assert_eq!(app.menu_stack.len(), 1, "parent stashed");

        // 「戻る」は、メニューを閉じずに親のメニューへ戻す。
        app.run_menu_item(MenuItem::Back).unwrap();
        let back_at_parent = matches!(&app.popup, Popup::ContextMenu { items, .. } if items.contains(&MenuItem::SendMenu));
        assert!(back_at_parent, "Back climbed to the parent");
        assert!(app.menu_stack.is_empty());
    }

    /// シェルを使用中のメニューに SSH があることを確かめる。キーはシェルが受け取るため、SSH を開く手段はメニューだけである。
    /// 失敗すると、利用者はシェルから SSH の接続先を選べない。
    #[test]
    fn the_shell_menu_leads_with_ssh() {
        let (_d, mut app) = app_with_ssh();
        app.focus(FocusedPane::Shell);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        // SSH は「貼り付け」と「転送 ▸」の後に並ぶ。
        assert!(items.contains(&MenuItem::Ssh), "got {:?}", items);
    }

    #[test]
    fn the_menu_reaches_the_ssh_picker_from_the_shell() {
        let (_d, mut app) = app_with_ssh();
        app.focus(FocusedPane::Shell);
        app.run_menu_item(MenuItem::Ssh).unwrap();
        assert!(matches!(app.popup, Popup::SshHosts { .. }), "should open the picker");
    }

    /// ファイルのペインのメニューにも SSH があることを確かめる。失敗すると、ファイルのペインから接続先を選べない。
    #[test]
    fn the_file_menu_offers_ssh_too() {
        let (_d, mut app) = app_with_ssh();
        app.focus(FocusedPane::Left);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        assert!(items.contains(&MenuItem::Ssh), "got {:?}", items);
    }

    /// カーソルの行の色が、暗いテーマでは明るく、明るいテーマでは暗くなることを確かめる。
    /// 失敗すると、明るいテーマで行が黒くなり、文字を読めない。
    #[test]
    fn the_crosshair_shade_follows_the_theme() {
        use crate::render::shade_of_surface;
        use crate::theme::{set_theme, surface, ResolvedTheme};
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let lum = |c: Color| match c {
            Color::Rgb(r, g, b) => 299 * r as i32 + 587 * g as i32 + 114 * b as i32,
            _ => 0,
        };

        set_theme(ResolvedTheme::DARK);
        assert!(lum(shade_of_surface(40)) > lum(surface()), "lighter on a dark theme");
        set_theme(ResolvedTheme::GITHUB_LIGHT);
        assert!(lum(shade_of_surface(40)) < lum(surface()), "darker on a light one");
        // カーソルの桁は背景色と文字色を入れ替えるため、行の色が変わっても読める。
        for t in [ResolvedTheme::DARK, ResolvedTheme::GITHUB_LIGHT] {
            set_theme(t);
            let (fg, bg) = (surface(), crate::render::readable_on(surface()));
            assert!(
                (lum(fg) - lum(bg)).abs() > 100_000,
                "the cursor stands off its own background",
            );
            assert!(
                (lum(bg) - lum(shade_of_surface(28))).abs() > 50_000,
                "…and off the tint of the line it sits on",
            );
        }
        set_theme(ResolvedTheme::DARK);
    }

    #[test]
    fn scp_upload_walks_picker_then_browses_the_server() {
        let (_d, mut app) = app_with_ssh();
        app.active_pane_mut().unwrap().cursor = 1; // a.txt（0番目は `..` の行）
        app.start_scp(ScpDir::Upload);
        assert!(matches!(app.popup, Popup::SshHosts { .. }), "opens the host picker");
        assert!(app.scp_dir.is_some());

        // db1（ユーザーが1人で、パスワードがある）を選ぶと、サーバーの一覧が開く。
        app.command_buffer.clear();
        // db1 に絞り込んで Enter を押す。
        for c in "db1".chars() {
            app.handle_key(code(KeyCode::Char(c))).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();

        match &app.popup {
            Popup::RemoteBrowser { purpose: BrowsePurpose::Upload, .. } => {}
            other => panic!("expected the upload browser, got {:?}", other),
        }
        let p = app.scp_pending.as_ref().expect("a pending transfer");
        assert_eq!(p.target.host, "10.0.2.31");
        assert_eq!(p.target.port, 2222);
        assert_eq!(p.target.user, "postgres");
        assert_eq!(p.locals.len(), 1);
    }

    #[test]
    fn manual_ssh_target_parses_user_host_port() {
        let (_d, mut app) = app_with_ssh();
        app.active_pane_mut().unwrap().cursor = 1; // a.txt
        app.start_scp(ScpDir::Upload);
        // ホストの選択画面で F2 を押すと、サーバーを手で入力できる。
        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert!(matches!(
            app.popup,
            Popup::TextInput { kind: InputKind::ManualSshTarget { for_scp: true }, .. }
        ));
        for c in "deploy@web9:2201".chars() {
            app.handle_key(code(KeyCode::Char(c))).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        // ユーザー・ホスト・ポートを読み取り、パスワードを伏せ字で表示する入力欄へ進む。
        match &app.popup {
            Popup::TextInput { kind: InputKind::ManualSshPass { user, host, port, for_scp }, .. } => {
                assert_eq!(user, "deploy");
                assert_eq!(host, "web9");
                assert_eq!(*port, 2201);
                assert!(for_scp);
            }
            other => panic!("expected the password prompt, got {:?}", other),
        }
    }

    #[test]
    fn scp_needs_a_password_for_the_user() {
        let (_d, mut app) = app_with_ssh();
        app.active_pane_mut().unwrap().cursor = 1; // `..` の行ではなく、ファイルを選ぶ
        app.start_scp(ScpDir::Upload);
        // web1 の root にはパスワードを設定していない。
        for c in "web1".chars() {
            app.handle_key(code(KeyCode::Char(c))).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap(); // web1 を選び、ユーザーの一覧へ進む
        app.handle_key(code(KeyCode::Enter)).unwrap(); // 最初のユーザー（root）を選ぶ
        assert!(app.scp_pending.is_none());
        assert!(app.message.as_deref().unwrap().contains("no password"));
    }

    #[test]
    fn a_host_name_is_pulled_from_a_terminal_title() {
        assert_eq!(host_from_title("taketan@web01: ~/proj"), Some("web01".into()));
        assert_eq!(host_from_title("root@db-server:/var"), Some("db-server".into()));
        // `@` が無い題名からは、ホスト名を取り出さない。
        assert_eq!(host_from_title("just a title"), None);
    }

    #[test]
    fn the_ssh_picker_filters_hosts_as_you_type() {
        let (_d, mut app) = app_with_ssh();
        app.start_ssh();
        assert_eq!(app.ssh_matches("").len(), 2);

        app.handle_key(key('d')).unwrap();
        app.handle_key(key('b')).unwrap();
        let Popup::SshHosts { filter, .. } = &app.popup else { panic!("no picker") };
        assert_eq!(filter, "db");
        assert_eq!(app.ssh_matches("db").len(), 1);

        // Backspace で1文字消すと、絞り込みが広がる。
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        let Popup::SshHosts { filter, .. } = &app.popup else { panic!("no picker") };
        assert_eq!(filter, "d");
    }

    /// ユーザーが1人だけのホストは、ユーザーを選ぶ画面を出さずに接続することを確かめる。
    /// 失敗すると、選択肢が1つしか無い画面で毎回 Enter が要る。
    #[test]
    fn a_single_user_host_skips_the_second_stage() {
        let (_d, mut app) = app_with_ssh();
        app.start_ssh();
        app.handle_key(key('d')).unwrap();
        app.handle_key(key('b')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(matches!(app.popup, Popup::None), "should have connected already");
        assert!(app.message.as_deref().unwrap_or("").contains("postgres@db1"));
    }

    #[test]
    fn a_multi_user_host_offers_its_users() {
        let (_d, mut app) = app_with_ssh();
        app.start_ssh();
        app.handle_key(key('w')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let Popup::SshUsers { host, .. } = &app.popup else { panic!("expected the user stage") };
        assert_eq!(app.config.ssh_hosts[*host].name, "web1");

        // Esc は選択画面を閉じずに、ホストの一覧へ戻す。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::SshHosts { .. }));
    }

    #[test]
    fn connecting_types_the_command_into_the_shell() {
        let (_d, mut app) = app_with_ssh();
        // シェルがまだ無いため、コマンドは起動を待って送られる。
        assert_eq!(app.shell.count(), 0);
        app.ssh_connect(1, "postgres");
        assert_eq!(app.focused, FocusedPane::Shell, "should hand over to the shell");
        assert_eq!(
            app.pending_shell_input.as_deref(),
            // 走らせる改行は CR である（`cian_core::shellwhere::ENTER`）。LF では
            // PowerShell が継続プロンプトで待ち、コマンドが走らない。
            Some("ssh postgres@10.0.2.31 -p 2222\r"),
            "port should be carried through"
        );
    }

    #[test]
    fn connecting_as_a_user_with_a_secret_arms_the_prompt_watcher() {
        let (_d, mut app) = app_with_ssh();
        app.ssh_connect(1, "postgres");
        assert!(app.pending_auth.is_some(), "should be waiting for the prompt");
        // パスワードが、画面のメッセージにもデバッグの出力にも出ないことを調べる。
        let msg = app.message.clone().unwrap_or_default();
        assert!(!msg.contains("hunter2"), "secret leaked into the status message: {}", msg);
        assert!(!format!("{:?}", app.pending_auth).contains("hunter2"), "secret leaked via Debug");
    }

    /// db1 のパスワードを `password_cmd` で取得する設定にする。接続先は、すぐに拒否される手元のポートにする。
    fn app_with_password_cmd(cmd: &str) -> (tempfile::TempDir, App) {
        let (d, mut app) = app_with_ssh();
        let db1 = &mut app.config.ssh_hosts[1];
        (db1.host, db1.port) = ("127.0.0.1".into(), Some(1));
        (db1.users[0].password, db1.users[0].password_cmd) = (None, Some(cmd.into()));
        (d, app)
    }

    fn wait_out_the_secrets(app: &mut App) {
        let start = Instant::now();
        while !app.secret_waits.is_empty() && start.elapsed() < Duration::from_secs(20) {
            app.poll_secret_waits();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// `password_cmd` を待つ間も画面が止まらず、失敗した場合は理由を表示することを確かめる。
    #[test]
    fn a_transfer_waits_for_the_password_command_off_the_screen() {
        if cfg!(windows) {
            return;
        }
        let (_d, mut app) = app_with_password_cmd("sleep 2; exit 3");
        let start = Instant::now();
        app.start_scp(ScpDir::BrowsePane);
        app.popup = Popup::None;
        app.scp_after_pick(1, "postgres");
        assert!(start.elapsed() < Duration::from_secs(1), "コマンドが終わるまで画面が止まる");
        assert!(app.message.as_deref().unwrap_or("").contains("waiting for password_cmd"), "{:?}", app.message);
        wait_out_the_secrets(&mut app);
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("password_cmd exited with code 3"), "{said}");
        assert!(app.scp_dir.is_none(), "次の `:ssh` が転送として扱われる");
        // 時間の上限で止まった場合も、設定が無いとは表示しない。
        for (lang, want) in [(Lang::En, "within 60 seconds"), (Lang::Ja, "60 秒以内に終わりませんでした")] {
            app.lang = lang;
            app.start_scp(ScpDir::BrowsePane);
            app.popup = Popup::None;
            app.scp_after_pick(1, "postgres");
            let (tx, rx) = std::sync::mpsc::channel();
            tx.send(Err(cian_lua::PasswordCmdError::TimedOut(cian_lua::PASSWORD_CMD_SECONDS))).unwrap();
            app.secret_waits[0].rx = rx;
            wait_out_the_secrets(&mut app);
            let said = app.message.clone().unwrap_or_default();
            assert!(said.contains(want) && said.contains("postgres@db1"), "{said}");
        }
    }

    /// 届いたパスワードで接続することと、入力中の画面を閉じるまで接続を始めないことを確かめる。
    /// 入力中に始めると、サーバーの一覧が開き、入力した内容が失われる。
    #[test]
    fn a_password_that_arrives_late_does_not_take_over_the_screen() {
        if cfg!(windows) {
            return;
        }
        let (_d, mut app) = app_with_password_cmd("printf from-store");
        app.active_pane_mut().unwrap().cursor = 1;
        app.start_scp(ScpDir::Upload);
        app.popup = Popup::None;
        app.scp_after_pick(1, "postgres");
        app.start_find_prompt();
        std::thread::sleep(Duration::from_millis(500));
        app.poll_secret_waits();
        assert!(matches!(app.popup, Popup::TextInput { .. }), "入力欄が閉じている: {:?}", app.popup);
        app.popup = Popup::None;
        wait_out_the_secrets(&mut app);
        assert!(matches!(app.popup, Popup::RemoteBrowser { .. }), "{:?}", app.popup);
        assert_eq!(app.scp_pending.as_ref().expect("a pending transfer").target.password, "from-store");
    }

    /// シェルの代わりに動かすスクリプトである。1行を受け取ってから、パスワードの入力を1回求め、受け取った字を表示する。
    /// 利用者のシェルは、設定の読み込みの時間が決まらないため使わない。
    const ASK_AFTER_A_LINE: &str = "read line; printf 'password: '; read got; echo \"got=$got\"; sleep 30\n";
    /// 起動した直後から、パスワードの入力を求め続けるスクリプトである。
    const ASK_AT_ONCE: &str = "while :; do printf 'password: '; read got; echo \"got=$got\"; done\n";

    fn fake_shell(dir: &std::path::Path, name: &str, script: &str) -> cian_pty::PtySession {
        let path = dir.join(name);
        std::fs::write(&path, script).unwrap();
        cian_pty::PtySession::new(dir, &format!("/bin/sh {}", path.display()), 24, 80).unwrap()
    }

    fn shell_text(app: &App, tab: usize) -> String {
        let session = app.shell.tabs[tab].active_pane().unwrap();
        let parser = session.parser().lock().unwrap();
        parser.screen().contents()
    }

    /// `done` が true を返すまで、裏の処理を進める。20秒で終わらない場合は false を返す。
    fn tick_until(app: &mut App, done: impl Fn(&App) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(20) {
            app.shell.poll_pending();
            if app.pending_shell_input.is_some() {
                app.flush_pending_shell_input();
            }
            app.poll_secret_waits();
            app.poll_pending_auth();
            if done(app) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// 接続の直後に別のシェルを選んでも、パスワードを、接続を始めたシェルにだけ送ることを確かめる。
    /// 失敗すると、別のシェルに出ている入力欄に、違うサーバーのパスワードが届く。
    #[test]
    fn a_password_never_goes_to_the_shell_chosen_after_connecting() {
        if cfg!(windows) {
            return;
        }
        type Connect = fn(&mut App);
        let ways: [(&str, Connect); 3] = [
            ("init.lua の password", |app| app.ssh_connect(1, "postgres")),
            ("手入力", |app| app.manual_ssh_finish("u".into(), "unused.invalid".into(), 22, "hunter2".into(), false)),
            ("password_cmd", |app| {
                app.config.ssh_hosts[1].users[0].password = None;
                app.config.ssh_hosts[1].users[0].password_cmd = Some("printf hunter2".into());
                app.ssh_connect(1, "postgres");
            }),
        ];
        for (way, connect) in ways {
            let (d, mut app) = app_with_ssh();
            app.shell.tabs = vec![
                ShellTab::new(fake_shell(d.path(), "mine.sh", ASK_AFTER_A_LINE)),
                ShellTab::new(fake_shell(d.path(), "other.sh", ASK_AT_ONCE)),
            ];
            assert!(tick_until(&mut app, |a| shell_text(a, 1).contains("password:")), "{way}");
            app.shell.active = 0;
            connect(&mut app);
            app.shell.select(1);
            assert!(tick_until(&mut app, |a| shell_text(a, 0).contains("got=hunter2")
                || shell_text(a, 1).contains("got=")), "{way}: どちらにも届かない");
            assert!(!shell_text(&app, 1).contains("got="), "{way}: 別のシェルに送っている");
        }
    }

    /// シェルの起動を待つ間に、別のタブが先にできた場合も、`ssh` とパスワードを、始めたシェルに送ることを確かめる。
    #[test]
    fn a_queued_command_waits_for_its_own_shell() {
        if cfg!(windows) {
            return;
        }
        let (d, mut app) = app_with_ssh();
        let (mine, rx) = std::sync::mpsc::channel();
        app.shell.pending.push(PendingSpawn { rx, kind: PendingKind::FirstTab });
        app.ssh_connect(1, "postgres");
        assert!(app.pending_shell_input.is_some() && app.shell.tabs.is_empty());
        let (other, rx) = std::sync::mpsc::channel();
        app.shell.pending.push(PendingSpawn { rx, kind: PendingKind::NewTab });
        other.send(Ok((fake_shell(d.path(), "other.sh", ASK_AT_ONCE), None))).unwrap();
        assert!(tick_until(&mut app, |a| a.shell.tabs.len() == 1 && shell_text(a, 0).contains("password:")));
        assert!(!shell_text(&app, 0).contains("got="), "別のタブにコマンドを送っている");
        mine.send(Ok((fake_shell(d.path(), "mine.sh", ASK_AFTER_A_LINE), None))).unwrap();
        assert!(tick_until(&mut app, |a| a.shell.tabs.len() == 2 && shell_text(a, 1).contains("got=hunter2")));
        assert!(!shell_text(&app, 0).contains("got="), "別のタブにパスワードを送っている");
    }

    /// 同じシェルで次の接続を始めた場合に、前の接続のパスワードを送らないことを確かめる。
    /// 前の接続が鍵で済むと、パスワードが使われずに残っているためである。
    #[test]
    fn the_next_connection_never_gets_the_last_ones_password() {
        if cfg!(windows) {
            return;
        }
        let (d, mut app) = app_with_ssh();
        app.shell.tabs = vec![ShellTab::new(fake_shell(
            d.path(), "both.sh", "read first; echo keyed; read line; printf 'password: '; read got; echo \"got=$got\"; sleep 30\n",
        ))];
        app.shell.active = 0;
        app.ssh_connect(1, "postgres");
        assert!(tick_until(&mut app, |a| shell_text(a, 0).contains("keyed")));
        app.ssh_connect(0, "root");
        assert!(tick_until(&mut app, |a| shell_text(a, 0).contains("password:")));
        for _ in 0..30 {
            app.poll_pending_auth();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!shell_text(&app, 0).contains("got="), "前の接続のパスワードを送っている");
        assert!(app.pending_auth.is_none());
    }

    /// 選択中のシェルが、別の接続のパスワードを待っている場合に、何も入力しないことを確かめる。
    /// 入力すると、`ssh` のコマンドと、次の接続のパスワードが、待っている側のサーバーに届く。
    #[test]
    fn connecting_types_nothing_into_a_waiting_password_prompt() {
        if cfg!(windows) {
            return;
        }
        let (d, mut app) = app_with_ssh();
        app.shell.tabs = vec![ShellTab::new(fake_shell(d.path(), "other.sh", ASK_AT_ONCE))];
        app.shell.active = 0;
        assert!(tick_until(&mut app, |a| shell_text(a, 0).contains("password:")));
        app.ssh_connect(1, "postgres");
        for _ in 0..50 {
            app.poll_pending_auth();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(!shell_text(&app, 0).contains("got="), "{}", shell_text(&app, 0));
        assert!(app.pending_auth.is_none());
        assert!(app.message.as_deref().unwrap_or("").contains("waiting for a password"), "{:?}", app.message);
    }

    #[test]
    fn a_user_without_a_secret_does_not_arm_it() {
        let (_d, mut app) = app_with_ssh();
        app.ssh_connect(0, "root");
        assert!(app.pending_auth.is_none(), "key-auth logins must not wait to type anything");
    }

    #[test]
    fn the_watcher_gives_up_after_its_window() {
        let (_d, mut app) = app_with_ssh();
        app.ssh_connect(1, "postgres");
        // パスワードを求められないまま期限が過ぎた状態を作る（鍵で接続した場合など）。
        app.pending_auth = Some(PendingAuth {
            secret: "hunter2".into(),
            deadline: Instant::now() - Duration::from_secs(1),
            at: None,
        });
        app.pending_shell_input = None;
        assert!(!app.poll_pending_auth());
        assert!(app.pending_auth.is_none(), "should have expired rather than waiting forever");
    }

    /// コマンドがシェルに届く前は、パスワードを送らないことを確かめる。
    /// 失敗すると、パスワードがシェルのコマンドとして入力され、画面に表示される。
    #[test]
    fn nothing_is_sent_while_the_command_is_still_queued() {
        let (_d, mut app) = app_with_ssh();
        app.ssh_connect(1, "postgres");
        assert!(app.pending_shell_input.is_some(), "command should be queued");
        assert!(!app.poll_pending_auth());
        assert!(app.pending_auth.is_some(), "still armed, just not fired");
    }

    #[test]
    fn recent_files_dedupe_and_skip_remote_temp() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        app.note_recent_file(std::path::Path::new("/proj/a.rs"));
        app.note_recent_file(std::path::Path::new("/proj/b.rs"));
        app.note_recent_file(std::path::Path::new("/proj/a.rs")); // 開き直すと先頭へ移る
        assert_eq!(app.recent_files.len(), 2, "duplicate collapsed");
        assert_eq!(app.recent_files[0], std::path::PathBuf::from("/proj/a.rs"), "most recent first");

        // サーバーから取得した一時ファイルは、手元のファイルとして開き直せないため記録しない。
        app.note_recent_file(std::path::Path::new("/tmp/cian-remote/x.log"));
        assert_eq!(app.recent_files.len(), 2, "remote temp not recorded");
    }

    #[test]
    fn a_remote_pane_wears_carmine_even_when_it_has_the_keys() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.active_pane_mut()
            .unwrap()
            .enter_remote("me@server", "/srv", vec![]);
        let _ = render(&mut app, 100, 30);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 30)).unwrap();
        terminal.draw(|f| crate::render::draw(f, &mut app)).unwrap();
        let buf = terminal.backend().buffer().clone();
        // 左のペインの左上の角のセルから、枠の色を取り出す。
        let corner = buf[(0, 0)].fg;
        assert_eq!(
            corner,
            ratatui::style::Color::Rgb(214, 45, 70),
            "フォーカスのあるリモートペインの枠が、カーマインの色ではない: {corner:?}",
        );
        // 左のペインにフォーカスがある状態で調べたことを確かめる。
        assert!(matches!(app.focused, FocusedPane::Left));
    }

    /// サーバーのディレクトリと 8MB を超えるファイルの比較を、取得する前に断ることを確かめる。
    /// 失敗すると、利用者は開けないファイルの取得を待つことになる。断る処理は通信しないため、サーバーは要らない。
    #[test]
    fn a_remote_side_is_refused_before_anything_is_fetched() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.remote_targets[1] = Some((
            cian_scp::Target {
                host: "example".into(),
                port: 22,
                user: "who".into(),
                password: String::new(),
                key: None,
                key_pass: None,
                host_keys: Default::default(),
            },
            "/srv".into(),
        ));
        let here = cian_core::Entry {
            name: "a.txt".into(),
            name_lower: "a.txt".into(),
            path: std::path::PathBuf::from("/tmp/a.txt"),
            is_dir: false,
            len: 10,
            modified: None,
            cloud: false,
            is_parent: false,
        };
        let folder = cian_core::Entry { is_dir: true, ..here.clone() };
        assert!(app.start_remote_diff(&here, &folder), "リモートの比較として扱っていない");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("folder on the server"), "ディレクトリを断る理由が出ていない: {said}");

        let huge = cian_core::Entry { len: cian_core::grepedit::MAX_BYTES + 1, ..here.clone() };
        app.message = None;
        assert!(app.start_remote_diff(&here, &huge), "リモートの比較として扱っていない");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("8 MB"), "大きすぎるファイルを断る理由が出ていない: {said}");
        assert!(app.remote_diff.is_none(), "断ったのに取得を始めている");

        // 4MB を超えるファイルは、取得する前に確認する。
        let mid = cian_core::Entry { len: cian_scp::ASK_ABOVE_BYTES + 1, ..here.clone() };
        app.message = None;
        assert!(app.start_remote_diff(&here, &mid), "リモートの比較として扱っていない");
        assert!(
            matches!(app.popup, Popup::ConfirmFetchDiff { .. }),
            "確認のダイアログが出ていない: {:?}",
            app.popup
        );
        assert!(app.remote_diff.is_none(), "確認に答える前に取得を始めている");
    }

/// リモートペインで項目を開く操作の試験である。行のパスはサーバーのもので、手元のディスクを探してはならない。
mod remote_pane_opens {
    use super::*;

    /// サーバーの `/var` を表示するペインを作る。`..`・ディレクトリ・ファイルが1つずつ並ぶ。
    fn remote(app: &mut App) {
        let entries = vec![
            cian_core::Entry::remote("..", "/", true, 0, true),
            cian_core::Entry::remote("log", "/var/log", true, 0, false),
            cian_core::Entry::remote("hosts", "/var/hosts", false, 12, false),
        ];
        app.left.active_mut().enter_remote("srv", "/var", entries);
    }

    /// 接続を拒否される接続先を設定する。サーバーが無くても、ペインは接続済みとして扱われる。
    fn connected(app: &mut App) {
        app.remote_targets[0] = Some((
            cian_scp::Target {
                host: "127.0.0.1".into(),
                port: 1,
                user: "nobody".into(),
                password: String::new(),
            key: None,
            key_pass: None,
            host_keys: Default::default(),
            },
            "srv".into(),
        ));
    }

    #[test]
    fn a_double_click_on_a_remote_directory_never_looks_on_this_disk() {
        let (_d, mut app) = app_with(&["a.txt"]);
        remote(&mut app);
        connected(&mut app);
        app.left.active_mut().cursor = 1;
        let here = app.active_pane().unwrap().cwd.clone();
        app.activate_selected().unwrap();
        assert!(
            app.active_pane().unwrap().remote_view().is_some(),
            "the pane is still the server's"
        );
        assert_eq!(app.active_pane().unwrap().cwd, here, "the local cwd never moved");
    }

    #[test]
    fn enter_on_a_remote_file_fetches_it() {
        let (_d, mut app) = app_with(&["a.txt"]);
        remote(&mut app);
        connected(&mut app);
        app.left.active_mut().cursor = 2;
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(
            app.remote_view.is_some(),
            "Enter on a remote file starts the fetch the viewer reads from"
        );
    }

    #[test]
    fn enter_on_a_remote_directory_lists_it() {
        let (_d, mut app) = app_with(&["a.txt"]);
        remote(&mut app);
        connected(&mut app);
        app.left.active_mut().cursor = 1;
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert!(app.remote_pane_ls.is_some(), "Enter on a remote directory asks for its listing");
        assert!(app.remote_view.is_none(), "and does not try to read it as a file");
    }
}

/// 画面に入りきらないサーバーの一覧を、最後まで移動できることを確かめる。
mod the_server_browser_scrolls {
    use super::*;

    fn browsing(n: usize) -> (tempfile::TempDir, App) {
        let (d, mut app) = app_with(&["a.txt"]);
        app.popup = Popup::RemoteBrowser {
            label: "box".into(),
            cwd: "/var/log".into(),
            entries: (0..n)
                .map(|i| cian_scp::RemoteEntry {
                    name: format!("file{i:04}.log"),
                    is_dir: false,
                    size: 1,
                    link: false,
                })
                .collect(),
            cursor: 0,
            scroll: 0,
            marked: Default::default(),
            loading: false,
            purpose: crate::BrowsePurpose::Download,
        };
        (d, app)
    }

    fn showing(app: &mut App) -> String {
        render(app, 120, 30).join("\n")
    }

    fn cursor_and_scroll(app: &App) -> (usize, usize) {
        match &app.popup {
            Popup::RemoteBrowser { cursor, scroll, .. } => (*cursor, *scroll),
            other => panic!("not the browser: {other:?}"),
        }
    }

    #[test]
    fn walking_down_brings_the_listing_with_it() {
        let (_d, mut app) = browsing(200);
        let _ = showing(&mut app);
        for _ in 0..60 {
            app.handle_key(code(KeyCode::Down)).unwrap();
        }
        let text = showing(&mut app);
        let (cursor, scroll) = cursor_and_scroll(&app);
        assert_eq!(cursor, 60);
        assert!(scroll > 0, "the window followed the cursor, not {scroll}");
        assert!(text.contains("file0060.log"), "and the file under the cursor is on screen");
    }

    #[test]
    fn the_end_is_reachable() {
        let (_d, mut app) = browsing(500);
        let _ = showing(&mut app);
        app.handle_key(key('G')).unwrap();
        let text = showing(&mut app);
        assert!(text.contains("file0499.log"), "the last file is on screen");
    }

    #[test]
    fn a_page_at_a_time_too() {
        let (_d, mut app) = browsing(200);
        let _ = showing(&mut app);
        app.handle_key(code(KeyCode::PageDown)).unwrap();
        assert_eq!(cursor_and_scroll(&app).0, 10);
        app.handle_key(code(KeyCode::PageUp)).unwrap();
        assert_eq!(cursor_and_scroll(&app).0, 0);
    }

    #[test]
    fn the_wheel_moves_it_as_well() {
        let (_d, mut app) = browsing(200);
        let _ = showing(&mut app);
        for _ in 0..40 {
            app.handle_mouse(MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: 40,
                row: 10,
                modifiers: KeyModifiers::NONE,
            });
        }
        assert_eq!(cursor_and_scroll(&app).0, 40, "the wheel walks it too");
    }

    /// 長い一覧にはスクロールバーが出ることを確かめる。失敗すると、続きがあることが利用者に伝わらない。
    #[test]
    fn a_long_listing_shows_a_scrollbar() {
        let (_d, mut app) = browsing(200);
        assert!(showing(&mut app).contains('█'), "a thumb on the right-hand edge");
        let (_d2, mut short) = browsing(3);
        assert!(!showing(&mut short).contains('█'), "and none when everything fits");
    }
}

    /// 記録と違うホスト鍵の、確認の画面を開いた App を作る。返したパスは、鍵を記録するファイルである。
    fn host_key_question() -> (tempfile::TempDir, App, std::path::PathBuf) {
        let (d, mut app) = app_with(&["a.txt"]);
        let file = d.path().join("known_hosts");
        app.remote_targets[0] = Some((
            cian_scp::Target {
                // 何も待ち受けていないポートである。やり直した接続は、すぐに失敗する。
                host: "127.0.0.1".into(),
                port: 1,
                user: "u".into(),
                password: "p".into(),
                key: None,
                key_pass: None,
                host_keys: cian_scp::HostKeyStore(vec![file.clone()]),
            },
            "u@web1".into(),
        ));
        let changed = cian_scp::HostKeyChanged {
            host: "127.0.0.1".into(),
            port: 1,
            recorded: vec!["ssh-ed25519 SHA256:OLD".into()],
            now: "ssh-ed25519 SHA256:NEW".into(),
            key: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIJdD7y3aLq454yWBdwLWbieU1ebz9/cu7/QEXn9OIeZJ".into(),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Err(anyhow::Error::new(changed))).unwrap();
        app.remote_pane_ls = Some((FocusedPane::Left, ".".into(), rx));
        app.poll_remote_pane_ls();
        assert!(matches!(app.popup, Popup::ConfirmHostKey { .. }), "it asks: {:?}", app.popup);
        (d, app, file)
    }

    /// ホスト鍵が変わった場合に、接続先と2つの指紋を表示し、Enter では接続しないことを確かめる。
    /// 失敗すると、読まずに Enter を押した利用者が、なりすましたサーバーを認めてしまう。
    #[test]
    fn a_changed_host_key_is_shown_and_enter_refuses_it() {
        for (what, answer) in [("Enter", KeyCode::Enter), ("Esc", KeyCode::Esc), ("n", KeyCode::Char('n'))] {
            let (_d, mut app, file) = host_key_question();
            let shown = render(&mut app, 120, 30).join("\n");
            for part in ["127.0.0.1:1", "SHA256:OLD", "SHA256:NEW", "Do not connect"] {
                assert!(shown.contains(part), "{part} is on screen:\n{shown}");
            }
            app.handle_key(code(answer)).unwrap();
            assert!(matches!(app.popup, Popup::None), "{what}");
            assert!(!file.exists(), "{what}: the new key was not recorded");
            assert!(app.remote_pane_ls.is_none(), "{what}: nothing is connecting");
            assert!(app.message.clone().unwrap_or_default().contains("not connected"), "{what}");
        }
    }

    /// `y` で認めた場合だけ、新しい鍵を記録し、止めた接続をやり直すことを確かめる。
    #[test]
    fn y_records_the_new_host_key_and_connects_again() {
        let (_d, mut app, file) = host_key_question();
        app.handle_key(key('y')).unwrap();
        let recorded = std::fs::read_to_string(&file).unwrap();
        assert!(recorded.starts_with("127.0.0.1 1 ssh-ed25519 AAAA"), "{recorded}");
        let again = app.remote_pane_ls.as_ref().map(|(side, path, _)| (*side, path.clone()));
        assert_eq!(again, Some((FocusedPane::Left, ".".into())), "the same listing is asked for again");
    }

