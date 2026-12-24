//! テーマ・色・コントラストの試験。

use super::*;

    #[test]
    fn the_solarized_light_preset_paints_a_light_base() {
        let t = cian_lua::Theme { preset: Some("solarized-light".into()), ..Default::default() };
        let (c, errors) = resolve_theme(&t, Lang::En);
        assert!(errors.is_empty(), "{:?}", errors);
        assert_eq!(c.base_bg, Some(Color::Rgb(0xfd, 0xf6, 0xe3)), "base3 background");
        assert_eq!(c.accent, Color::Rgb(0x26, 0x8b, 0xd2), "solarized blue accent");
        assert_eq!(c.file.directory, Color::Rgb(0x26, 0x8b, 0xd2));
    }

    #[test]
    fn the_default_theme_keeps_the_dark_look() {
        let (c, errors) = resolve_theme(&cian_lua::Theme::default(), Lang::En);
        assert!(errors.is_empty());
        assert_eq!(c.base_bg, None, "no painted background — the terminal shows through");
        assert_eq!(c.accent, Color::Cyan);
    }

    #[test]
    fn an_unknown_preset_reports_and_falls_back_to_dark() {
        let t = cian_lua::Theme { preset: Some("nope".into()), ..Default::default() };
        let (c, errors) = resolve_theme(&t, Lang::En);
        assert!(errors.iter().any(|e| e.contains("unknown preset")), "{:?}", errors);
        assert_eq!(c.base_bg, None);
    }

    /// Markdown のプレビューの文字が、全部のテーマで背景と見分けられることを確かめる。
    /// テーマと無関係な固定の色を使うと、明るいテーマで行の中のコードが黒い四角になり、読めなくなる。
    #[test]
    fn the_markdown_preview_reads_on_every_theme() {
        use crate::theme::{set_theme, surface, theme_preset, ResolvedTheme, THEME_NAMES};
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let md = "# Heading\n\nText with `code` and **bold** and a [link](x).\n\n                  ```\nfn main() {}\n```\n\n> a quote\n\n- a list item\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        let src: Vec<String> = md.lines().map(|s| s.to_string()).collect();
        let mut bad: Vec<String> = Vec::new();
        for name in THEME_NAMES {
            let t = theme_preset(name).unwrap();
            set_theme(t);
            let (lines, styles, _) = crate::markdown::render_styled(&src, 60);
            for (i, l) in lines.iter().enumerate() {
                for (j, ch) in l.chars().enumerate() {
                    if ch.is_whitespace() {
                        continue;
                    }
                    let st = styles.get(i).and_then(|r| r.get(j)).copied().unwrap_or_default();
                    let fg = st.fg.unwrap_or_else(|| crate::render::readable_on(surface()));
                    let bg = st.bg.unwrap_or_else(surface);
                    let cr = crate::render::contrast_ratio(fg, bg);
                    if cr < 3.0 {
                        bad.push(format!("{name}: {ch:?} {fg:?} on {bg:?} = {cr:.2}"));
                    }
                }
            }
        }
        set_theme(ResolvedTheme::DARK);
        bad.dedup();
        bad.truncate(10);
        assert!(bad.is_empty(), "{} unreadable:\n{}", bad.len(), bad.join("\n"));
    }

    /// Markdown のプレビューを実際に描き、明るいテーマと暗いテーマで文字を読めることを確かめる。
    /// 色の表だけを調べると、描いた画面の背景と合わない場合に、読めない文字を検出できない。
    #[test]
    fn the_painted_markdown_reads_on_light_and_dark() {
        use crate::theme::{set_theme, theme_preset, ResolvedTheme};
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for name in ["solarized-light", "dracula", "github-light", "tokyo-night"] {
            set_theme(theme_preset(name).unwrap());
            let d = tempfile::tempdir().unwrap();
            std::fs::write(
                d.path().join("a.md"),
                "# Heading\n\nSome plain body text here.\n\n> quoted\n\n- listed\n",
            )
            .unwrap();
            let p = d.path().to_path_buf();
            let mut app = App::new(p.clone(), p, en_config()).unwrap();
            cursor_on(&mut app, "a.md");
            app.handle_key(code(KeyCode::Enter)).unwrap();
            app.handle_key(code(KeyCode::F(12))).unwrap();
            let buf = render_buf(&mut app, 100, 30);
            let f = app.viewer_frame;
            let mut worst = f32::MAX;
            let mut worst_at = String::new();
            for y in f.y + 1..f.y + f.height - 1 {
                for x in f.x + 1..f.x + f.width - 1 {
                    let c = &buf[(x, y)];
                    if !c.symbol().chars().all(char::is_alphanumeric) || c.symbol().trim().is_empty()
                    {
                        continue;
                    }
                    let cr = crate::render::contrast_ratio(c.fg, c.bg);
                    if cr < worst {
                        worst = cr;
                        worst_at = format!("{:?} {:?} on {:?}", c.symbol(), c.fg, c.bg);
                    }
                }
            }
            assert!(worst >= 4.0, "{name}: {worst_at} is {worst:.2}:1");
        }
        set_theme(ResolvedTheme::DARK);
    }

    /// プレビューを開いたままテーマを変えると、文字の色も変わることを確かめる。
    /// 色は開いたときに保存するため、作り直さないと、暗い背景に黒い文字が残って読めなくなる。
    #[test]
    fn changing_the_theme_recolours_what_is_already_open() {
        use crate::theme::{set_theme, theme_preset, ResolvedTheme};
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let worst = |app: &mut App| {
            let buf = render_buf(app, 100, 30);
            let f = app.viewer_frame;
            let mut w = f32::MAX;
            let mut at = String::new();
            for y in f.y + 1..f.y + f.height - 1 {
                for x in f.x + 1..f.x + f.width - 1 {
                    let c = &buf[(x, y)];
                    if c.symbol().trim().is_empty() {
                        continue;
                    }
                    let cr = crate::render::contrast_ratio(c.fg, c.bg);
                    if cr < w {
                        w = cr;
                        at = format!("{:?} {:?} on {:?}", c.symbol(), c.fg, c.bg);
                    }
                }
            }
            (w, at)
        };

        for (from, to) in [("solarized-light", "solarized-dark"), ("dracula", "github-light")] {
            set_theme(theme_preset(from).unwrap());
            let d = tempfile::tempdir().unwrap();
            std::fs::write(d.path().join("a.md"), "# Head\n\nPlain body text here.\n\n- listed\n")
                .unwrap();
            let p = d.path().to_path_buf();
            let mut app = App::new(p.clone(), p, en_config()).unwrap();
            cursor_on(&mut app, "a.md");
            app.handle_key(code(KeyCode::Enter)).unwrap();
            app.handle_key(code(KeyCode::F(12))).unwrap();
            let (w, at) = worst(&mut app);
            assert!(w >= 4.0, "{from}: {at} is {w:.2}:1");

            // 利用者と同じ `:theme` のコマンドでテーマを変える。
            // `set_theme` を直接呼ぶと、コマンドが色を作り直すかを確かめられない。
            app.command_buffer = format!("theme {to}");
            app.run_command();

            let (w, at) = worst(&mut app);
            assert!(w >= 4.0, "{from} → :theme {to}: {at} is {w:.2}:1");
        }
        set_theme(ResolvedTheme::DARK);
    }

    #[test]
    fn theme_picker_previews_live_and_esc_restores() {
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (_d, mut app) = app_with(&["a.txt"]);
        let before = crate::theme::theme();
        app.start_theme_picker();
        assert!(matches!(app.popup, Popup::ThemePicker { .. }));
        // カーソルを動かすと、選んだテーマが画面全体に仮に適用される。
        app.handle_key(code(KeyCode::Char('j'))).unwrap();
        assert_ne!(crate::theme::theme(), before, "preview should swap the theme");
        // Esc を押すと、一覧を開く前のテーマに戻る。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(crate::theme::theme(), before, "cancel restores the original");
        assert!(matches!(app.popup, Popup::None));
    }

    #[test]
    fn pane_theme_override_is_scoped_and_clearable() {
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (_d, mut app) = app_with(&["a.txt"]);
        let app_theme = crate::theme::theme();
        // 右のペイン（番号 1）のテーマの一覧で選んでも、アプリ全体のテーマは変わらない。
        app.start_pane_theme_picker(1);
        app.handle_key(code(KeyCode::Char('j'))).unwrap();
        assert_eq!(crate::theme::theme(), app_theme, "pane preview must not touch the global");
        assert!(app.pane_theme[1].is_some(), "the right pane gained an override");
        assert!(app.pane_theme[0].is_none(), "the left pane is untouched");
        // Enter で確定する。
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let kept = app.pane_theme[1].clone();
        assert!(kept.is_some());
        // 一覧を開き直して `x` を押すと、ペインの指定が消え、アプリ全体のテーマに戻る。
        app.start_pane_theme_picker(1);
        app.handle_key(code(KeyCode::Char('x'))).unwrap();
        assert!(app.pane_theme[1].is_none(), "x clears the override");
        assert!(matches!(app.popup, Popup::None));
    }

    #[test]
    fn pane_theme_picker_esc_restores_previous_override() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.pane_theme[0] = Some("nord".to_string());
        app.start_pane_theme_picker(0);
        app.handle_key(code(KeyCode::Char('j'))).unwrap();
        app.handle_key(code(KeyCode::Char('j'))).unwrap();
        // 中止すると、ペインに前から設定していたテーマに戻る。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(app.pane_theme[0].as_deref(), Some("nord"));
    }

    #[test]
    fn saved_theme_round_trips_through_the_state_format() {
        use crate::state_get_in;
        // `save_theme_pref` が書く形（先頭のコメントと、引用符で囲んだ値）である。
        let body = "# cian runtime state — managed by cian (see :where)\ntheme = \"dracula\"\n";
        assert_eq!(state_get_in(body, "theme").as_deref(), Some("dracula"));
        // 空白の違いと引用符の省略を受け付け、コメントと空の値は無視する。
        assert_eq!(state_get_in("theme=nord", "theme").as_deref(), Some("nord"));
        assert_eq!(state_get_in("  theme   =   \"one-dark\"  ", "theme").as_deref(), Some("one-dark"));
        assert_eq!(state_get_in("# theme = \"ignored\"\n", "theme").as_deref(), None);
        assert_eq!(state_get_in("theme = \"\"\n", "theme").as_deref(), None);
        assert_eq!(state_get_in("nothing here", "theme").as_deref(), None);
    }

    #[test]
    fn surface_follows_light_and_dark_themes() {
        use crate::theme::{set_theme, surface, ResolvedTheme};
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // 既定の暗いテーマは背景を塗らないため、メニューとビューアはダイアログの暗い背景を使う。
        set_theme(ResolvedTheme::DARK);
        assert_eq!(surface(), ResolvedTheme::DARK.popup_bg);
        // 明るいテーマは明るい背景を持つため、メニューとビューアも明るくなり、文字は暗い色になる。
        set_theme(ResolvedTheme::GITHUB_LIGHT);
        assert_eq!(surface(), ResolvedTheme::GITHUB_LIGHT.base_bg.unwrap());
        assert_eq!(crate::render::readable_on(surface()), Color::Rgb(30, 32, 40), "dark text on a light menu");
        set_theme(ResolvedTheme::DARK);
    }

    /// 画面の部品の色を測るための App を作る。2つのファイルに印を付け、`stage` に応じてビューアと `:` を開く。
    fn chrome_app(stage: u32) -> (tempfile::TempDir, App) {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "AAA\n").unwrap();
        std::fs::write(d.path().join("b.txt"), "BBB\n").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();
        for n in ["a.txt", "b.txt"] {
            let path = app
                .active_pane()
                .unwrap()
                .entries
                .iter()
                .find(|e| e.name == n)
                .unwrap()
                .path
                .clone();
            app.active_pane_mut().unwrap().marks.insert(path);
        }
        if stage >= 1 {
            app.handle_key(code(KeyCode::F(3))).unwrap();
        }
        if stage == 2 {
            app.handle_key(key(':')).unwrap();
        }
        (d, app)
    }

    /// 状態行・タブ・列の見出し・ビューアの案内などの文字を、一覧にある全部のテーマで読めることを確かめる。
    /// 暗い背景に合わせた固定の色を使うと、明るいテーマで文字が背景に溶け込み、読めなくなる。
    #[test]
    fn the_chrome_reads_on_every_theme() {
        use crate::theme::{set_theme, theme_preset, ResolvedTheme, THEME_NAMES};
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        for name in THEME_NAMES {
            set_theme(theme_preset(name).unwrap());
            // stage 0 はペインと下の行、1 はビューア（2ファイルのためタブも出る）、2 は `:` の入力中である。
            for stage in 0..3 {
                let (_d, mut app) = chrome_app(stage);
                let buf = render_buf(&mut app, 100, 30);
                let h = buf.area.height;
                let row_text = |y: u16| {
                    (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>()
                };

                // 下端の行は常に全幅を調べ、上端の3行はビューアが覆わない stage 0 だけで調べる。
                // ビューアの行は、端に見えるペインを含めないよう、ビューアの幅の中だけを調べる。
                let full: Vec<u16> = if stage == 0 {
                    vec![0, 1, 2, h - 2, h - 1]
                } else {
                    vec![h - 2, h - 1]
                };
                let viewer_rows: Vec<u16> = (0..h)
                    .filter(|y| {
                        let r = row_text(*y);
                        r.contains("READ") || r.contains("COMMAND") || r.contains("1 a.txt")
                            || r.contains("search") || r.contains("s/old/new/")
                    })
                    .collect();
                let (vx0, vx1) =
                    (app.viewer_rect.x, app.viewer_rect.x + app.viewer_rect.width);
                let mut checked = 0;
                for y in 0..h {
                    let (x0, x1) = if full.contains(&y) {
                        (0, buf.area.width)
                    } else if viewer_rows.contains(&y) {
                        (vx0, vx1)
                    } else {
                        continue;
                    };
                    for x in x0..x1 {
                        let c = &buf[(x, y)];
                        // 文字と数字だけを調べる。罫線・区切り・記号は飾りのため、薄い色でよい。
                        if !c.symbol().chars().all(char::is_alphanumeric)
                            || c.symbol().trim().is_empty()
                        {
                            continue;
                        }
                        // Reset は端末側が決める色で、値が分からないため調べない。
                        if matches!(c.fg, Color::Reset) || matches!(c.bg, Color::Reset) {
                            continue;
                        }
                        checked += 1;
                        // 輝度の差ではなく WCAG のコントラスト比で測る。輝度の差が大きくても読めない組があるためである。
                        // 本文の基準は 4.5 だが、短い太字の文字のため 4.0 を下限にする。
                        let cr = crate::render::contrast_ratio(c.fg, c.bg);
                        assert!(
                            cr >= 4.0,
                            "{name} stage{stage}: {:?} at ({x},{y}) — {:?} on {:?} is {cr:.2}:1",
                            c.symbol(),
                            c.fg,
                            c.bg,
                        );
                    }
                }
                assert!(checked > 20, "found almost no chrome to check ({checked} cells)");
            }
        }
        set_theme(ResolvedTheme::DARK);
    }

    /// 構文の色が、明るいテーマでも背景と見分けられることを確かめる。
    /// 暗い背景に合わせた薄い色のままでは、明るい背景でコードを読めない。
    #[test]
    fn syntax_colours_stay_legible_on_a_light_theme() {
        use crate::render::{hl_style_for, readable_on};
        use crate::theme::{set_theme, surface, ResolvedTheme};
        use cian_core::highlight::Category as C;
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let lum = |c: Color| match c {
            Color::Rgb(r, g, b) => (299 * r as i32 + 587 * g as i32 + 114 * b as i32) / 1000,
            _ => 0,
        };

        for t in [ResolvedTheme::DARK, ResolvedTheme::GITHUB_LIGHT] {
            set_theme(t);
            let page = lum(surface());
            for cat in [C::Plain, C::Keyword, C::Type, C::Str, C::Comment, C::Number, C::Tag, C::Attr] {
                let fg = hl_style_for(cat);
                assert!(
                    (lum(fg) - page).abs() >= 80,
                    "{cat:?} is only {} from the page",
                    (lum(fg) - page).abs(),
                );
            }
            // 普通の文字には構文の色を使わず、背景に対して読める色を使う。
            assert_eq!(hl_style_for(C::Plain), readable_on(surface()));
        }
        set_theme(ResolvedTheme::DARK);
    }

    /// `:theme <名前>` で選んだテーマが画面に適用され、次の起動で読むファイルにも残ることを確かめる。
    #[test]
    fn theme_set_by_name_sticks() {
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // `set_theme_by_name` は state.toml に書く。利用者の設定を上書きしないよう、設定の場所を一時フォルダにする。
        let cfg = tempfile::tempdir().unwrap();
        std::env::set_var("CIAN_CONFIG_DIR", cfg.path());
        let (_d, mut app) = app_with(&["a.txt"]);
        app.set_theme_by_name("dracula");
        assert_eq!(crate::theme::theme(), crate::theme::ResolvedTheme::DRACULA);
        assert_eq!(app.theme_name, "dracula");
        assert!(cfg.path().join("state.toml").is_file(), "written to the config directory");
        assert_eq!(crate::load_saved_theme().as_deref(), Some("dracula"), "the next start reads it");
        // ほかの試験に影響しないよう、全体のテーマを既定に戻す。
        crate::theme::set_theme(crate::theme::ResolvedTheme::DARK);
        std::env::remove_var("CIAN_CONFIG_DIR");
    }

    #[test]
    fn the_color_picker_sets_only_the_chosen_pane() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Right);
        app.run_menu_item(MenuItem::Background).unwrap();
        assert!(matches!(app.popup, Popup::ColorPicker { .. }));

        // 「既定」の次の色へ動かして確定する。
        app.handle_key(key('j')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();

        assert!(app.pane_bg[1].is_some(), "right pane should be tinted");
        assert!(app.pane_bg[0].is_none(), "left pane must be untouched");
        assert!(matches!(app.popup, Popup::None));
    }

    /// ペインに付けた背景色が、ほかのペインに広がらないことを確かめる。
    /// パネル単位で色を持つと、端末の背景のままにしたいペインまで塗られる。
    #[test]
    fn a_pane_tint_stops_at_that_pane() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let tint = Color::Rgb(17, 45, 87);
        app.pane_bg[0] = Some(tint);

        let buf = render_buf(&mut app, 100, 40);
        let left = app.layout_rects.left;
        let right = app.layout_rects.right;
        assert!(left.height > 2 && right.height > 2, "need a real layout");

        assert_eq!(
            buf[(left.x + 5, left.y + left.height / 2)].bg,
            tint,
            "the colored pane should be tinted"
        );
        assert_ne!(
            buf[(right.x + 5, right.y + right.height / 2)].bg,
            tint,
            "the tint must not reach the other pane"
        );
    }

    /// シェルのプログラムが付けた色が、ペインの背景色で上書きされないことを確かめる。
    /// 上書きすると、ls の色や vim の配色が消える。
    #[test]
    fn the_tint_leaves_explicitly_colored_cells_alone() {
        // テーマを既定に固定する。明るいテーマは全部のセルを塗るため、Reset のセルが無くなる。
        // 固定しないと、同時に動くほかのテーマの試験によって結果が変わる。
        use crate::theme::{set_theme, ResolvedTheme};
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_theme(ResolvedTheme::DARK);
        let (_d, mut app) = app_with(&["a.txt"]);
        // 片方のペインに背景色を付けてから画面全体に色を付け、付けておいた背景色が残ることを調べる。
        let painted = Color::Rgb(40, 0, 0);
        app.pane_bg[0] = Some(painted);
        let tint = Color::Rgb(0, 0, 40);

        let mut terminal = Terminal::new(TestBackend::new(100, 40)).unwrap();
        terminal
            .draw(|f| {
                draw(f, &mut app);
                tint_default_cells(f, f.area(), tint);
            })
            .unwrap();
        let buf = terminal.backend().buffer().clone();

        let left = app.layout_rects.left;
        let cell = buf[(left.x + 5, left.y + left.height / 2)].bg;
        assert_eq!(cell, painted, "an already-colored cell must not be repainted");

        // Reset のセルには、色が付く。
        let right = app.layout_rects.right;
        assert_eq!(buf[(right.x + 5, right.y + right.height / 2)].bg, tint);
    }

    #[test]
    fn the_history_popup_highlights_the_selection() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.active_pane_mut().unwrap().history =
            vec![PathBuf::from("/tmp/alpha"), PathBuf::from("/tmp/beta")];
        app.start_history();
        let shown = render(&mut app, 100, 20).join("\n");
        assert!(shown.contains("▸"), "the selected row has a marker:\n{}", shown);
        assert!(shown.contains("/tmp/alpha") && shown.contains("/tmp/beta"), "{}", shown);
    }

    #[test]
    fn readable_on_flips_with_background_luminance() {
        use crate::render::readable_on;
        use ratatui::style::Color;
        // 明るい背景（Solarized Light の選択の色）では、暗い文字を使う。
        let dark = readable_on(Color::Rgb(0xdc, 0xd5, 0xbe));
        assert!(matches!(dark, Color::Rgb(r, _, _) if r < 80), "dark text on light bg");
        // 暗い背景（既定の選択の色）では、明るい文字を使う。
        let light = readable_on(Color::Rgb(60, 60, 90));
        assert!(matches!(light, Color::Rgb(r, _, _) if r > 180), "light text on dark bg");
    }

/// 選択中の行が、同梱する全部のテーマで見分けられることを確かめる。
/// テーマの選択の色は背景との差が小さく、暗い背景ではどの行を選んでいるかが見えない。
mod the_selection_can_be_seen_on_every_theme {
    use super::*;
    use crate::render::{contrast_ratio, rel_luminance, selection_on};

    #[test]
    fn a_dark_page_gets_a_band_you_can_see() {
        let mut checked = 0;
        for name in crate::theme::THEME_NAMES {
            let t = crate::theme::theme_preset(name).unwrap();
            let page = t.base_bg.unwrap_or(t.popup_bg);
            if rel_luminance(page) > 0.18 {
                continue;
            }
            checked += 1;
            let lifted = selection_on(page, t.selected_bg);
            let r = contrast_ratio(lifted, page);
            assert!(r >= 1.95, "{name}: the selection is still a shade at {r:.2}:1");
        }
        assert!(checked >= 10, "the dark presets were actually walked: {checked}");
    }

    /// 明るい背景では選択の色を見分けられるため、テーマの色を変えないことを確かめる。
    #[test]
    fn a_light_page_is_left_alone() {
        let mut checked = 0;
        for name in crate::theme::THEME_NAMES {
            let t = crate::theme::theme_preset(name).unwrap();
            let page = t.base_bg.unwrap_or(t.popup_bg);
            if rel_luminance(page) <= 0.18 {
                continue;
            }
            checked += 1;
            assert_eq!(selection_on(page, t.selected_bg), t.selected_bg, "{name}");
        }
        assert!(checked >= 4, "the light presets were actually walked: {checked}");
    }

    /// 選択の色を明るくしても、色合いが残ることを確かめる。残らないと、どのテーマも同じ灰色の選択になる。
    #[test]
    fn the_theme_keeps_its_own_colour() {
        let page = Color::Rgb(26, 27, 38);
        let sel = Color::Rgb(41, 46, 66); // tokyo-night の青で、背景との差が小さい
        let Color::Rgb(r, g, b) = selection_on(page, sel) else { panic!("not rgb") };
        assert!(b > r && b > g, "still blue: {r},{g},{b}");
        assert!(b - r >= 20, "and still as blue as it was: {r},{g},{b}");
    }

    /// 暗いテーマのカーソルの行が、明るくした選択の色で実際に描かれることを確かめる。
    #[test]
    fn and_the_row_is_actually_drawn_with_it() {
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let was = crate::theme::theme();
        crate::theme::set_theme(crate::theme::theme_preset("tokyo-night").unwrap());
        let (_d, mut app) = app_with(&["a.txt", "b.txt", "c.txt"]);
        let buf = render_buf(&mut app, 100, 20);
        let th = crate::theme::theme();
        let page = th.base_bg.unwrap_or(th.popup_bg);
        let want = selection_on(page, th.selected_bg);
        let found = (0..20)
            .flat_map(|y| (0..100).map(move |x| (x, y)))
            .any(|(x, y)| buf[(x, y)].bg == want);
        assert!(found, "the lifted band is on screen");
        crate::theme::set_theme(was);
    }
}

/// ダイアログを開く・スクロールする・閉じるときに、画面全体の塗り直しを頼むことを確かめる。
/// 変わったセルだけを描くと、セルからはみ出した文字の一部が消えず、白い四角として残る。
mod a_popup_asks_for_a_clean_surface {
    use super::*;

    /// 画面全体の塗り直しを頼んだかを返す。画面を消す要求（`full_clear`）が無いことも確かめる。
    /// 消してから描くと、ダイアログを開くたびに画面が一瞬黒くなる。
    fn drew(app: &mut App) -> bool {
        let _ = render(app, 100, 30);
        assert!(
            !std::mem::take(&mut app.full_clear),
            "a popup must not wipe the screen — only a picture needs that",
        );
        std::mem::take(&mut app.full_repaint)
    }

    #[test]
    fn opening_one_does() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = drew(&mut app); // 最初の描画は、塗り直しを頼む
        assert!(!drew(&mut app), "a still screen does not");
        app.open_manual();
        assert!(drew(&mut app), "the manual opened");
    }

    #[test]
    fn scrolling_one_does() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.open_manual();
        let _ = drew(&mut app);
        assert!(!drew(&mut app), "and then settles");
        app.handle_key(key('j')).unwrap();
        assert!(drew(&mut app), "scrolled by a line");
    }

    #[test]
    fn and_closing_one_does() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.open_manual();
        let _ = drew(&mut app);
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert!(matches!(app.popup, Popup::None));
        assert!(drew(&mut app), "the panes underneath get a clean start");
    }

    /// ダイアログを別のダイアログに切り替えた場合も、形が違うため塗り直しを頼むことを確かめる。
    #[test]
    fn so_does_swapping_one_for_another() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.open_manual();
        let _ = drew(&mut app);
        app.start_toggles();
        assert!(drew(&mut app));
    }

    /// cian が全部のセルに色を付けて描くことを確かめる。塗り直しは、色の無い空白のセルを書き直さない。
    /// 色の無いセルがあると、前の画面の文字が一部残る。
    #[test]
    fn and_painting_again_reaches_every_cell() {
        use ratatui::style::Style;
        let (_d, mut app) = app_with(&["a.txt", "b.txt"]);
        for open in [false, true] {
            if open {
                app.open_manual();
            }
            let mut terminal =
                Terminal::new(TestBackend::new(100, 30)).unwrap();
            terminal.draw(|f| draw(f, &mut app)).unwrap();
            let buf = terminal.backend().buffer().clone();
            let blank: Vec<(u16, u16)> = (0..buf.area.height)
                .flat_map(|y| (0..buf.area.width).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    let c = &buf[(x, y)];
                    c.symbol() == " " && c.style() == Style::default()
                })
                .collect();
            assert!(
                blank.is_empty(),
                "{} cell(s) carry no styling of their own (popup open: {open}) — \
                 stale ink on those would survive a repaint; first at {:?}",
                blank.len(),
                blank.first(),
            );
        }
    }
}
