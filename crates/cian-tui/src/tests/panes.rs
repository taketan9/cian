//! ファイルの一覧のペイン（移動・マーク・並べ替え・タブ）の試験。

use super::*;

    #[test]
    fn resolve_bg_accepts_preset_names_and_specs() {
        // 色の名前（crmaine は「crmaine (^_-)」に当たる）・16進・「r,g,b」の3つの書き方を受け付けることを確かめる。
        assert_eq!(resolve_bg("navy"), Some(Color::Rgb(10, 40, 140)));
        assert_eq!(resolve_bg("crmaine"), Some(Color::Rgb(140, 15, 85)));
        assert_eq!(resolve_bg("#402018"), Some(Color::Rgb(0x40, 0x20, 0x18)));
        assert_eq!(resolve_bg("40,24,24"), Some(Color::Rgb(40, 24, 24)));
        assert_eq!(resolve_bg("default"), None);
        assert_eq!(resolve_bg("nonsense"), None);
    }

    #[test]
    fn broadcast_needs_more_than_one_pane() {
        // シェルのペインが2つ以上無いと、入力の同期はオンにならないことを確かめる。
        // オンにすると、送る先が無いのに同期中と表示され、後から分割したペインにも入力が送られる。
        let mut app = {
            let (_d, a) = app_with(&["a.txt"]);
            a
        };
        assert!(!app.shell.set_broadcast(true), "no panes → stays off");
        assert!(!app.shell.is_broadcasting());
        assert!(!app.shell.toggle_broadcast(), "toggle is a no-op with <2 panes");
    }

    /// エディタを起動する行で、空白を含む語だけを1語ずつ引用符で囲むことを確かめる。
    /// まとめて囲むと `code -w` が、囲まないと `C:\\Program Files\\…` の vim が起動できない。
    #[test]
    fn the_editor_line_quotes_each_word_that_needs_it() {
        use crate::edit::editor_command_line;
        let p = std::path::Path::new("/tmp/a b.txt");
        // 設定された複数の語は、まとめて囲まない。
        assert_eq!(
            editor_command_line(&["code".into(), "-w".into()], p),
            "code -w \"/tmp/a b.txt\""
        );
        // cian の隣に置いた vim のように、空白のある語は1語として囲む。
        assert_eq!(
            editor_command_line(&["C:/Program Files/cian/vim/vim92/vim.exe".into()], p),
            "\"C:/Program Files/cian/vim/vim92/vim.exe\" \"/tmp/a b.txt\""
        );
        // 空白の無い名前は囲まない。
        assert_eq!(editor_command_line(&["vim".into()], p), "vim \"/tmp/a b.txt\"");
    }

    /// svn のコマンドが、バージョン管理の無いフォルダと git のフォルダで、理由を表示して断ることを確かめる。
    /// 断らないと、git のリポジトリに対して svn のコマンドが実行される。
    #[test]
    fn the_svn_verbs_refuse_where_they_do_not_belong() {
        // バージョン管理の無いフォルダである。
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

        // git のリポジトリも断る。バージョン管理の中にあるため、判定を誤ると svn が実際に動く。
        // 判定は git を実行して行うため、本物のリポジトリを作る。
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

    /// まとめて属性を変えたときに、成功した件数と失敗した件数の両方を表示することを確かめる。
    /// 片方だけでは、変わったファイルがあるのに全部失敗した、または全部成功したと利用者が取り違える。
    #[test]
    fn a_sweep_over_files_reports_both_halves() {
        // 3つのファイルに印を付けた後、1つをディスクから削除する。1つは失敗し、2つは成功する。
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

        // `chmod` ではなく `readonly` で確かめる。Windows には権限のビットが無く、chmod は全部失敗するためである。
        // 読み取り専用の属性は、macOS と Windows の両方にある。
        run_cmd(&mut app, "readonly on");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains('2'), "the two that worked are counted: {said:?}");
        assert!(
            said.contains('1') && (said.to_lowercase().contains("fail") || said.contains("失敗")),
            "and the one that did not is named: {said:?}",
        );

        // 成功と数えた2つのファイルが、実際に変わっていることを確かめる。
        for name in ["a.txt", "b.txt"] {
            let a = cian_core::attrs::read_attrs(&d.path().join(name)).unwrap();
            assert!(a.readonly, "{name} really was changed");
        }
    }

    /// コマンドのキーの代わりに IME の文字が届いた場合、IME がオンであることを表示するのを確かめる。
    /// 表示が無いと、キーが動作しない理由が利用者に分からない。
    #[test]
    fn a_key_that_could_only_be_ime_output_says_the_ime_is_on() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(key('あ')).unwrap();
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("IME"), "it said so: {said:?}");
        // `cian.ime` の設定が無い場合は、設定の方法を表示する。設定がある場合は、cian が IME をオフにする。
        assert!(
            said.contains("cian.ime"),
            "with no helper it says how to get one: {said:?}",
        );

        // 続けて届いた文字では、表示は最初の1回だけである。確定した文は、複数の文字がまとめて届くためである。
        app.message = None;
        app.handle_key(key('い')).unwrap();
        assert!(app.message.is_none(), "the second one is quiet: {:?}", app.message);

        // IME を通さない文字が届いた後は、次に IME の文字が届いたときにもう一度表示する。
        app.handle_key(key('j')).unwrap();
        app.message = None;
        app.handle_key(key('う')).unwrap();
        assert!(
            app.message.clone().unwrap_or_default().contains("IME"),
            "and said again after an ASCII key: {:?}",
            app.message,
        );
    }

    /// 状態のファイルに1つの値を書いても、ほかの値が失われないことを確かめる。
    #[test]
    fn the_state_file_keeps_the_values_it_already_had() {
        let before = "# cian runtime state — managed by cian (see :where)\ntheme = \"nord\"\n";
        let after = crate::state_with(before, "font_level", "15");
        assert_eq!(crate::state_get_in(&after, "theme").as_deref(), Some("nord"), "{after}");
        assert_eq!(crate::state_get_in(&after, "font_level").as_deref(), Some("15"));
        // 同じ名前の値は、行を増やさずに書き換える。
        let again = crate::state_with(&after, "font_level", "16");
        assert_eq!(again.matches("font_level").count(), 1, "{again}");
        assert_eq!(crate::state_get_in(&again, "font_level").as_deref(), Some("16"));
        assert_eq!(crate::state_get_in(&again, "theme").as_deref(), Some("nord"));
        // 空のファイルには、先頭に説明の行を足す。
        let fresh = crate::state_with("", "theme", "dracula");
        assert!(fresh.starts_with("# cian runtime state"), "{fresh}");
    }

    /// `preview_skip` に書いた拡張子のファイルを、プレビューが読まないことを確かめる。
    /// `.vsix` のような zip を一覧にするには展開が要り、カーソルを置いただけで画面が止まる。
    #[test]
    fn preview_skip_leaves_those_kinds_alone() {
        let dir = tempfile::tempdir().unwrap();
        for n in ["ext.vsix", "disc.ISO", "notes.txt"] {
            std::fs::write(dir.path().join(n), b"x").unwrap();
        }
        let p = dir.path().to_path_buf();
        let mut config = en_config();
        // 点の有無と大文字・小文字が違う、3通りの書き方で指定する。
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
        // ファイル名でも設定でも、大文字と小文字を区別しない。
        assert!(at(&mut app, "disc.ISO").is_err(), "matched whatever the case");

        // 設定が無くても、`.vsix` などの決まった拡張子は読まない。
        let dir2 = tempfile::tempdir().unwrap();
        for n in ["ext.vsix", "disc.iso", "lib.whl", "paper.pdf", "archive.zip", "notes.txt", "shot.png"] {
            std::fs::write(dir2.path().join(n), b"x").unwrap();
        }
        let p2 = dir2.path().to_path_buf();
        let mut plain = App::new(p2.clone(), p2, en_config()).unwrap();
        for skipped in ["ext.vsix", "disc.iso", "lib.whl", "paper.pdf"] {
            assert!(at(&mut plain, skipped).is_err(), "{skipped} is skipped by default");
        }
        // zip は、中を見る目的で開く書庫のため、プレビューする。
        assert!(at(&mut plain, "archive.zip").is_ok(), "a zip still previews");
        assert!(at(&mut plain, "notes.txt").is_ok());
        // 画像もプレビューする。
        assert!(at(&mut plain, "shot.png").is_ok(), "a picture still previews");
    }

    /// タブ区切りのファイルの列が、タブの幅に応じた桁でそろうことを確かめる。
    /// 文字の見た目は端末の書体で変わるため、描いたセルの位置で判定する。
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

        // 目印の字がある桁の番号を返す。
        let col_of = |app: &mut App, needle: &str, nth: usize| -> usize {
            let rows = render(app, 120, 20);
            let row = rows.iter().filter(|r| r.contains(needle)).nth(nth).expect("row");
            // バイト数ではなくセルの数で数える。「あ」は3バイトで、描画の結果では後半のセルが空白になる。
            let at = row.find(needle).expect("column");
            row[..at].chars().count()
        };

        // タブの幅が4の場合、`col1` の次の列は桁8、2桁の「あ」の次の列は桁4から始まり、そろわない。
        cian_core::viewer::set_tab_width(4);
        let (a, b) = (col_of(&mut app, "col2", 0), col_of(&mut app, "い", 0));
        assert_ne!(a, b, "four columns is too narrow for this file, by arithmetic");

        // タブの幅が8であれば、どちらの行の次の列も桁8から始まる。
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

    /// プレビューのパネルに、前のファイルの字が残らないことを確かめる。
    /// 残ると、カーソルを移したときに、前のファイルの行が次のファイルの中身として読まれる。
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
 // プレビューは初期設定でオフのため、試験の中でオンにする。
        assert!(!app.preview_on, "the preview is off by default");
        app.preview_on = true;
        // 起動直後の表示がパネルを隠さないように、起動の時刻を過去にする。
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

    /// 幅か高さが0の範囲には、どの点も入らないことを確かめる。
    /// まだ配置していない部品がクリックを受け取ると、画面に無い部品が動作してしまう。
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

    /// cian が画面に出す文が、日本語でも英語でも句点で終わらないことを確かめる。文と文の間の句点は許す。
    /// 書き手の注意だけでは漏れるため、ソースの `tr(` の文字列を全部調べる。
    #[test]
    fn nothing_cian_says_ends_in_a_full_stop() {
        let mut bad: Vec<String> = Vec::new();
        for path in screen_sources() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            let text = std::fs::read_to_string(&path).expect("readable source");
            let bytes: Vec<char> = text.chars().collect();
            // `tr(` の呼び出しと、引数の文字列を全部読む。
            // 引数が複数の行に分かれる場合があるため、行ではなく呼び出しの単位で読む。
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
                // コメントの中の `tr(` は説明の文で、画面には出ないため飛ばす。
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
                                // `\` の次の字は、引用符でも文字列の終わりではないため、2字をまとめて飛ばす。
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

    /// キーの一覧が、ファイル管理ソフトを OS に合った名前で書くことを確かめる。
    /// Windows に Finder は無く、名前が違うと操作の説明として読めない。
    #[test]
    fn the_key_list_names_the_file_manager_of_this_os() {
        let lines = manual_lines(&HashMap::new(), Lang::Ja).join("\n");
        let en = manual_lines(&HashMap::new(), Lang::En).join("\n");
        if cfg!(windows) {
            assert!(lines.contains("エクスプローラー"), "日本語の一覧に、エクスプローラーの名前がありません");
            assert!(!lines.contains("Finder"), "Windows の日本語の一覧に、Finder の名前が出ています");
            assert!(!en.contains("Finder"), "Windows の英語の一覧に、Finder の名前が出ています");
        } else {
            assert!(lines.contains("Finder"), "日本語の一覧に、Finder の名前がありません");
            assert!(!lines.contains("エクスプローラー"), "macOS の日本語の一覧に、エクスプローラーの名前が出ています");
            assert!(!en.contains("Explorer"), "macOS の英語の一覧に、Explorer の名前が出ています");
        }
    }

    #[test]
    fn pasting_into_the_source_directory_is_refused() {
        let (l, _r, mut app) = app_two_dirs(&["a.txt"], &[]);
        app.focus(FocusedPane::Left);
        app.run_menu_item(MenuItem::Copy).unwrap();
        // コピー元と同じフォルダに貼り付ける。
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

        // 強調の表示を始めた時刻を、2秒前にずらす。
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

        // 長さが0の動きは、始めた時点で終わっている。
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
        // 幅と高さは1より小さくならない。0になると、部品の描画が異常終了するためである。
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
        // ほかの境目には、保存してある割合を使う。
        assert_eq!(ov.ratio_for(DividerTarget::Main, 60), 60);
        // 保存してある割合は範囲の中に収めるが、動きの途中の割合は収めない。閉じる動きで、ペインの幅を0まで縮めるためである。
        assert_eq!(ov.ratio_for(DividerTarget::Main, 99), 100 - MIN_SPLIT_PCT);
        let zero =
            AnimOverride { ratio: Some((DividerTarget::Main, 0)), freeze_pty: true, show_splits: false };
        assert_eq!(zero.ratio_for(DividerTarget::Main, 50), 0);
    }

    /// `new_tab_running`（「新しいタブで編集」が使う）が、タブを実際に開くことを確かめる。
    /// コマンドは、タブのシェルが起動した後に送られる。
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

    /// 分割した2つのペインに、色の一覧で別々の背景の色を付けられることを確かめる。
    /// 色をパネル全体で1つだけ持つと、片方で選んだ色がもう片方にも付いてしまう。
    #[test]
    fn split_panes_hold_separate_backgrounds() {
        let (d, mut app) = app_with(&["a.txt"]);
        let sh = cian_pty::default_shell();
        let mk = || cian_pty::PtySession::new(d.path(), &sh, 24, 80).unwrap();
        app.shell.tabs.push(ShellTab::new(mk()));
        app.shell.active = 0;
        let first = app.shell.tabs[0].active;
        app.shell.tabs[0].split(SplitDir::LeftRight, mk());
        let second = app.shell.tabs[0].active;
        assert_ne!(first, second, "split should make a second leaf");
        app.focus(FocusedPane::Shell);

        // 色の一覧を開き、「既定」から `steps` 行だけ下の色を選ぶ。
        let pick = |app: &mut App, steps: usize| {
            app.run_menu_item(MenuItem::Background).unwrap();
            assert!(matches!(app.popup, Popup::ColorPicker { cursor: 0, .. }), "{:?}", app.popup);
            for _ in 0..steps {
                app.handle_key(key('j')).unwrap();
            }
            app.handle_key(code(KeyCode::Enter)).unwrap();
        };
        let (one, two) = (crate::pane_bg_presets()[1].1, crate::pane_bg_presets()[2].1);
        assert!(one.is_some() && two.is_some() && one != two, "two different colours to pick");

        pick(&mut app, 1);
        assert_eq!(app.shell.active_pane_bg(), one, "the active pane took the colour");
        app.shell.tabs[0].active = first;
        assert_eq!(app.shell.active_pane_bg(), None, "the sibling must stay on the default");

        pick(&mut app, 2);
        assert_eq!(app.shell.active_pane_bg(), two);
        app.shell.tabs[0].active = second;
        assert_eq!(app.shell.active_pane_bg(), one, "unchanged by its sibling");
    }

    /// 今と同じ並べ替えをもう一度選ぶと、列の見出しのクリックと同じく、昇順と降順が入れ替わることを確かめる。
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

    /// 長いパスは中央を省き、先頭と末尾を残すことを確かめる。
    /// パスは末尾、URL は先頭で見分けるため、端を省くとどれも同じに見える。
    #[test]
    fn middle_truncation_keeps_both_ends() {
        assert_eq!(truncate_middle("short", 20), "short");
        let long = "/var/log/application/deploy/current/output.log";
        let cut = truncate_middle(long, 20);
        assert!(width(&cut) <= 20, "must fit: {:?} is {}", cut, width(&cut));
        assert!(cut.starts_with("/var"), "keeps the head: {:?}", cut);
        assert!(cut.ends_with(".log"), "keeps the tail: {:?}", cut);
        assert!(cut.contains('…'));

        // 全角の字は、2桁として数える。
        let jp = truncate_middle("社内ドキュメント一覧ページ", 10);
        assert!(width(&jp) <= 10, "{:?} is {} cells", jp, width(&jp));

        // 幅が極端に狭い場合も、異常終了せず、幅を越えない。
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
        // 4つのファイルと `..` の行があるため、最後の行の番号は 4 である。
        assert_eq!(app.active_pane().unwrap().cursor, 4, "cursor at the bottom");

        // Enter で範囲の行に印を付ける。`..` には印が付かないため、4つになる。
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.active_pane().unwrap().mark_count(), 4);
    }

    /// `gg`・`v`・`G` の順のキーでも、全部のファイルを選べることを確かめる。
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
        // 4つのファイルと `..` の行があるため、最後の行の番号は 4 である。
        assert_eq!(app.active_pane().unwrap().cursor, 4, "G must move in visual mode too");

        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.active_pane().unwrap().mark_count(), 4);
    }

    #[test]
    fn gg_works_inside_visual_mode() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt", "c.txt"]);
        // 最後のファイル（`..` の後の番号 3）から始め、先頭までの範囲に3つのファイルを全部入れる。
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
        // pwd が表示する、ペインの正規の形のパスと比べる。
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
        app.active_pane_mut().unwrap().cursor = 1; // doc.txt の行（番号 0 は `..`）
        app.open_in_other_pane(false).unwrap();
        assert_eq!(
            app.right.active_ref().cwd,
            app.left.active_ref().cwd,
            "the other pane lines up on this directory"
        );
    }

    /// 最初に開くフォルダを、設定の `home`・デスクトップ・ホーム・今のフォルダの順に選ぶことを確かめる。
    /// 環境変数はほかの試験と共用するため、HOME を変えた子プロセスで、同じ試験をもう一度動かす。
    #[test]
    fn the_default_home_prefers_config_then_desktop() {
        const WANT: &str = "CIAN_TEST_WANT_HOME";
        let mut config = en_config();
        config.options.home = Some("/definitely/not/here".into());
        if let Some(want) = std::env::var_os(WANT) {
            assert_eq!(default_home(&config), PathBuf::from(want));
            return;
        }

        let desk = tempfile::tempdir().unwrap();
        std::fs::create_dir(desk.path().join("Desktop")).unwrap();
        let bare = tempfile::tempdir().unwrap();
        let cases = [
            (desk.path().to_path_buf(), desk.path().join("Desktop")),
            (bare.path().to_path_buf(), bare.path().to_path_buf()),
            (bare.path().join("missing"), PathBuf::from(".")),
        ];
        let module = module_path!().split_once("::").expect("a module under the crate").1;
        let name = format!("{module}::the_default_home_prefers_config_then_desktop");
        for (home, want) in cases {
            let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
            cmd.args(["--exact", name.as_str()]).env(WANT, &want);
            cmd.env("HOME", &home).env("USERPROFILE", &home);
            for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
                cmd.env_remove(var);
            }
            let out = cian_core::proc::output_within(cmd, 60).unwrap();
            let said = String::from_utf8_lossy(&out.stdout);
            // 名前が合わないと、子プロセスは試験を1つも動かさずに成功するため、動いた数も調べる。
            assert!(out.status.success() && said.contains("1 passed"), "want {want:?}: {said}");
        }

        // 設定の `home` のフォルダがある場合は、デスクトップより先に使う。
        config.options.home = Some(bare.path().display().to_string());
        assert_eq!(default_home(&config), bare.path());
    }

    #[test]
    fn ctrl_shift_arrows_resize_the_file_panes() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        assert_eq!(app.panes_pct, 50);
        assert_eq!(app.main_pct, 60);

        // 右の矢印で境目が右へ動き、左のペインが広くなる。
        app.handle_key(ctrl_shift(KeyCode::Right)).unwrap();
        assert!(app.panes_pct > 50, "left grew: {}", app.panes_pct);
        let wider = app.panes_pct;
        app.handle_key(ctrl_shift(KeyCode::Left)).unwrap();
        assert!(app.panes_pct < wider, "left shrank back");

        // 下の矢印で境目が下へ動き、ファイルの一覧が高くなる。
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
        // `std::fs::canonicalize` は使わない。Windows では先頭に `\\?\` が付き、cian の持つパスと一致しないためである。
        // cian のパスは `dunce` で正規の形にしている（Pane::go_to）。
        let root = dunce::canonicalize(d.path()).unwrap();
        // 左右に、同じ名前のフォルダと、片方だけにあるフォルダを作る。
        for side in ["left", "right"] {
            std::fs::create_dir_all(root.join(side).join("2026")).unwrap();
        }
        std::fs::create_dir_all(root.join("left").join("only-here")).unwrap();
        let (l, r) = (root.join("left"), root.join("right"));
        let mut app = App::new(l.clone(), r.clone(), en_config()).unwrap();

        app.command_buffer = "mirror".into();
        app.run_command();
        assert!(app.mirror, "on");

        // フォルダに入ると、反対側のペインも同じ名前の 2026 に入る。
        let i = app.active_pane().unwrap().entries.iter().position(|e| e.name == "2026").unwrap();
        app.active_pane_mut().unwrap().cursor = i;
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, l.join("2026"));
        assert_eq!(app.side_pane(FocusedPane::Right).cwd, r.join("2026"), "followed down");

        // 上へ移ると、反対側のペインも上へ移る。
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, l);
        assert_eq!(app.side_pane(FocusedPane::Right).cwd, r, "followed up");

        // 反対側に同じ名前のフォルダが無い場合は、理由を表示して動かない。表示が無いと、連動の故障と見分けられない。
        cursor_on(&mut app, "only-here");
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, l.join("only-here"), "this side moved");
        assert_eq!(app.side_pane(FocusedPane::Right).cwd, r, "the other one stayed");
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("mirror: no"), "and said so: {said:?}");

        // もう一度実行してオフにする。
        app.command_buffer = "mirror".into();
        app.run_command();
        assert!(!app.mirror);
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert_eq!(app.side_pane(FocusedPane::Right).cwd, r, "no longer following");
    }

    /// Alt+← と Alt+→（Alt+h と Alt+l）が、ペインのフォルダの履歴を戻り、進むことを確かめる。
    /// `-` は初期設定では割り当てが無く、誤って押してもフォルダは移らない。
    #[test]
    fn alt_arrows_walk_the_directory_history() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("sub")).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p.clone(), en_config()).unwrap();
        let root = app.active_pane().unwrap().cwd.clone();

        // sub/ に入り、履歴を戻ってから、もう一度進む。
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

        // 矢印のキーも、同じ動きをする。
        app.handle_key(KeyEvent::new(KeyCode::Left, KeyModifiers::ALT)).unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, root);
        app.handle_key(KeyEvent::new(KeyCode::Right, KeyModifiers::ALT)).unwrap();
        assert!(app.active_pane().unwrap().cwd.ends_with("sub"));

        // 戻った後に別の移動をすると、進む側の履歴は無くなる。
        app.handle_key(alt('h')).unwrap();
        assert!(!app.active_pane().unwrap().forward.is_empty(), "forward is armed");
        {
            let pane = app.active_pane_mut().unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == "sub").unwrap();
        }
        app.activate_selected().unwrap();
        assert!(app.active_pane().unwrap().forward.is_empty(), "a new step drops forward");

        // `-` は何もせず、Backspace は上のフォルダへ移る。
        let before = app.active_pane().unwrap().cwd.clone();
        app.handle_key(key('-')).unwrap();
        assert_eq!(app.active_pane().unwrap().cwd, before, "`-` is unbound");
        app.handle_key(code(KeyCode::Backspace)).unwrap();
        assert_ne!(app.active_pane().unwrap().cwd, before, "Backspace still goes up");
    }

/// `u` がファイルの操作だけを取り消し、フォルダの移動は取り消さないことを確かめる。移動は `Alt+←` で戻る。
/// 移動も `u` の対象にすると、取り消したいファイルの操作の前に、移動の数だけ `u` が要る。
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

    /// ファイルの操作の後に何度フォルダを移っても、`u` を1回押せば操作を取り消せることを確かめる。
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

    /// Alt+← と Alt+→ の処理で、フォルダの履歴を戻り、進めることを確かめる。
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

/// フォルダから上へ移ると、出てきたフォルダにカーソルが置かれることを確かめる。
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

    /// 出てきたフォルダが無くなっている場合も、カーソルがどれかの行にあることを確かめる。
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

/// vi と同じ Ctrl+R のやり直しを確かめる。
mod ctrl_r_redoes {
    use super::*;

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    /// `u` で取り消したコピーを、Ctrl+R でやり直せることを確かめる。
    /// コピー元は残っているため、同じコピーをもう一度実行すればやり直せる。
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

        // やり直した後の `u` も動作する。やり直しのコピーで作ったファイルを、取り消しの記録に入れるためである。
        app.handle_key(key('u')).unwrap();
        assert!(!dst.path().join("f.txt").exists(), "u takes back the redone copy too");
    }

    /// 一覧の更新が F5 だけで動き、Ctrl+R では動かないことを確かめる。Ctrl+R はやり直しに使う。
    #[test]
    fn refresh_is_f5_and_no_longer_ctrl_r() {
        let (d, mut app) = app_with(&["a.txt"]);
        std::fs::write(d.path().join("new.txt"), b"").unwrap();
        assert!(
            !app.active_pane().unwrap().entries.iter().any(|e| e.name == "new.txt"),
            "not seen yet",
        );
        app.handle_key(ctrl('r')).unwrap();
        assert!(
            !app.active_pane().unwrap().entries.iter().any(|e| e.name == "new.txt"),
            "Ctrl+R does not refresh",
        );
        app.handle_key(code(KeyCode::F(5))).unwrap();
        assert!(app.active_pane().unwrap().entries.iter().any(|e| e.name == "new.txt"), "F5 sees it");
    }
}

/// 操作に失敗したときの表示に、行おうとした操作だけでなく、失敗した理由も入ることを確かめる。
/// `anyhow::Error` の `Display` は一番外の説明だけを返し、2つのパスだけが出ると、成功の報告に見える。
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
    // 理由を別の行に分ける。`{e:#}` の1行にすると、長いパスの後の理由がダイアログの外に出るためである。
    assert!(lines.len() >= 2, "one link per line: {lines:?}");
}
