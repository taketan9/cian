//! SSH・SFTP・リモートのペインの試験。

use super::*;

    #[test]
    fn the_context_menu_drills_into_submenus_and_back() {
        // With SSH hosts, the file menu offers a "Transfer ▸" group.
        let (_d, mut app) = app_with_ssh();
        app.open_context_menu(5, 5);
        let has_group = matches!(&app.popup, Popup::ContextMenu { items, .. } if items.contains(&MenuItem::SendMenu));
        assert!(has_group, "file menu has a Transfer group");

        // Drill in: the submenu shows the SFTP actions and a Back item.
        app.run_menu_item(MenuItem::SendMenu).unwrap();
        match &app.popup {
            Popup::ContextMenu { items, .. } => {
                assert!(items.contains(&MenuItem::ScpUpload));
                assert!(items.contains(&MenuItem::Back));
            }
            other => panic!("expected the submenu, got {:?}", other),
        }
        assert_eq!(app.menu_stack.len(), 1, "parent stashed");

        // Back returns to the parent menu, not to nothing.
        app.run_menu_item(MenuItem::Back).unwrap();
        let back_at_parent = matches!(&app.popup, Popup::ContextMenu { items, .. } if items.contains(&MenuItem::SendMenu));
        assert!(back_at_parent, "Back climbed to the parent");
        assert!(app.menu_stack.is_empty());
    }

    /// The manual has to be reachable from the menu everywhere — that is the
    /// whole point of putting it there.
    /// Keys never reach the picker while the shell has focus, so the menu is
    /// the only route to SSH from there. It must lead the shell's menu.
    #[test]
    fn the_shell_menu_leads_with_ssh() {
        let (_d, mut app) = app_with_ssh();
        app.focus(FocusedPane::Shell);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        // SSH is still reachable from the shell menu (the only route to it while
        // the shell has focus), now sitting after Paste / Transfer ▸.
        assert!(items.contains(&MenuItem::Ssh), "got {:?}", items);
    }

    #[test]
    fn the_menu_reaches_the_ssh_picker_from_the_shell() {
        let (_d, mut app) = app_with_ssh();
        app.focus(FocusedPane::Shell);
        app.run_menu_item(MenuItem::Ssh).unwrap();
        assert!(matches!(app.popup, Popup::SshHosts { .. }), "should open the picker");
    }

    /// Both panes offer it, since the picker is useful from either.
    #[test]
    fn the_file_menu_offers_ssh_too() {
        let (_d, mut app) = app_with_ssh();
        app.focus(FocusedPane::Left);
        app.open_context_menu(5, 5);
        let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
        assert!(items.contains(&MenuItem::Ssh), "got {:?}", items);
    }

    /// The crosshair has to step *away* from the surface, not always darker:
    /// a fixed dark tint turned a light theme's cursor line into a black bar
    /// with the text still on it.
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
        // The cursor cell is the page's own two colours swapped, so it stays
        // legible whatever the line under it is tinted to — the one thing that
        // must never wash out.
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
        app.active_pane_mut().unwrap().cursor = 1; // a.txt (index 0 is the `..` row)
        app.start_scp(ScpDir::Upload);
        assert!(matches!(app.popup, Popup::SshHosts { .. }), "opens the host picker");
        assert!(app.scp_dir.is_some());

        // Pick db1 (single user, has a password) → the WinSCP-style remote browser.
        app.command_buffer.clear();
        // Filter to db1 then Enter.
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
        // F2 from the host picker → type the server by hand.
        app.handle_key(code(KeyCode::F(2))).unwrap();
        assert!(matches!(
            app.popup,
            Popup::TextInput { kind: InputKind::ManualSshTarget { for_scp: true }, .. }
        ));
        for c in "deploy@web9:2201".chars() {
            app.handle_key(code(KeyCode::Char(c))).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        // Advances to the masked password step, carrying the parsed pieces.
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
        app.active_pane_mut().unwrap().cursor = 1; // a real file, not the `..` row
        app.start_scp(ScpDir::Upload);
        // web1 / root has no password configured.
        for c in "web1".chars() {
            app.handle_key(code(KeyCode::Char(c))).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap(); // host web1 → user list
        app.handle_key(code(KeyCode::Enter)).unwrap(); // first user (root)
        assert!(app.scp_pending.is_none());
        assert!(app.message.as_deref().unwrap().contains("no password"));
    }

    #[test]
    fn a_host_name_is_pulled_from_a_terminal_title() {
        assert_eq!(host_from_title("taketan@web01: ~/proj"), Some("web01".into()));
        assert_eq!(host_from_title("root@db-server:/var"), Some("db-server".into()));
        // No `@` — nothing to take.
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

        // Backspace widens it again.
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        let Popup::SshHosts { filter, .. } = &app.popup else { panic!("no picker") };
        assert_eq!(filter, "d");
    }

    /// A host with several users needs the second stage; one with a single
    /// user should connect straight away.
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

        // Esc steps back to the host list rather than closing outright.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::SshHosts { .. }));
    }

    #[test]
    fn connecting_types_the_command_into_the_shell() {
        let (_d, mut app) = app_with_ssh();
        // No shell yet, so the command has to be queued for the spawn.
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
        // The secret must not appear in anything the user or a log can see.
        let msg = app.message.clone().unwrap_or_default();
        assert!(!msg.contains("hunter2"), "secret leaked into the status message: {}", msg);
        assert!(!format!("{:?}", app.pending_auth).contains("hunter2"), "secret leaked via Debug");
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
        // Pretend the window has passed with no prompt — a keyed host, say.
        app.pending_auth = Some(PendingAuth {
            secret: "hunter2".into(),
            deadline: Instant::now() - Duration::from_secs(1),
        });
        app.pending_shell_input = None;
        assert!(!app.poll_pending_auth());
        assert!(app.pending_auth.is_none(), "should have expired rather than waiting forever");
    }

    /// The command is queued while the PTY spawns; the password must not be
    /// sent before the command it answers has even been delivered.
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
        app.note_recent_file(std::path::Path::new("/proj/a.rs")); // re-open moves to front
        assert_eq!(app.recent_files.len(), 2, "duplicate collapsed");
        assert_eq!(app.recent_files[0], std::path::PathBuf::from("/proj/a.rs"), "most recent first");

        // A downloaded remote temp is not a reopenable local file.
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
        // 左ペインの左上の角。枠の色そのものである。
        let corner = buf[(0, 0)].fg;
        assert_eq!(
            corner,
            ratatui::style::Color::Rgb(214, 45, 70),
            "焦点のあるリモートペインの角がカーマインでない: {corner:?}",
        );
        // そして、焦点があること自体は変わっていない（シアンに戻っていない）。
        assert!(matches!(app.focused, FocusedPane::Left));
    }

    /// **サーバのものは、比べる前に断る2つがある。** ディレクトリ（階層を SFTP で
    /// 歩くのは桁が違う）と、8MB を超えるファイル（エディタの上限と同じ値である。
    /// 落としても開けないので、落としてから断るのは待たせるだけだ）。
    /// どちらも通信せずに戻るので、偽のサーバで確かめられる。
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
        assert!(app.start_remote_diff(&here, &folder), "引き受けた");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("folder on the server"), "ディレクトリは断る: {said}");

        let huge = cian_core::Entry { len: cian_core::grepedit::MAX_BYTES + 1, ..here.clone() };
        app.message = None;
        assert!(app.start_remote_diff(&here, &huge), "引き受けた");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("8 MB"), "大きすぎるものは断る: {said}");
        assert!(app.remote_diff.is_none(), "落としにいっていない");

        // 4MB を超えるものは、落とす前に訊く。
        let mid = cian_core::Entry { len: cian_scp::ASK_ABOVE_BYTES + 1, ..here.clone() };
        app.message = None;
        assert!(app.start_remote_diff(&here, &mid), "引き受けた");
        assert!(
            matches!(app.popup, Popup::ConfirmFetchDiff { .. }),
            "訊いている: {:?}",
            app.popup
        );
        assert!(app.remote_diff.is_none(), "答える前に落としにいっていない");
    }

/// Opening things in a pane that is a server. The rows carry paths that mean
/// nothing to this disk, so every "open it" route has to go over the network.
mod remote_pane_opens {
    use super::*;

    /// A pane showing `/var` on a server: `..`, a directory, a file.
    fn remote(app: &mut App) {
        let entries = vec![
            cian_core::Entry::remote("..", "/", true, 0, true),
            cian_core::Entry::remote("log", "/var/log", true, 0, false),
            cian_core::Entry::remote("hosts", "/var/hosts", false, 12, false),
        ];
        app.left.active_mut().enter_remote("srv", "/var", entries);
    }

    /// A connection that will refuse — enough for the pane to count as
    /// connected, without a server being involved.
    fn connected(app: &mut App) {
        app.remote_targets[0] = Some((
            cian_scp::Target {
                host: "127.0.0.1".into(),
                port: 1,
                user: "nobody".into(),
                password: String::new(),
            key: None,
            key_pass: None,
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

/// A server directory with more in it than fits on screen can be walked to the
/// end of it.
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

    /// …and it says how far down it is, so a long listing looks long.
    #[test]
    fn a_long_listing_shows_a_scrollbar() {
        let (_d, mut app) = browsing(200);
        assert!(showing(&mut app).contains('█'), "a thumb on the right-hand edge");
        let (_d2, mut short) = browsing(3);
        assert!(!showing(&mut short).contains('█'), "and none when everything fits");
    }
}
