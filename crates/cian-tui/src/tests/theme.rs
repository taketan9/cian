//! テーマ・色・コントラストの試験。

use super::*;

    #[test]
    fn the_solarized_light_preset_paints_a_light_base() {
        let t = cian_lua::Theme { preset: Some("solarized-light".into()), ..Default::default() };
        let (c, errors) = resolve_theme(&t);
        assert!(errors.is_empty(), "{:?}", errors);
        assert_eq!(c.base_bg, Some(Color::Rgb(0xfd, 0xf6, 0xe3)), "base3 background");
        assert_eq!(c.accent, Color::Rgb(0x26, 0x8b, 0xd2), "solarized blue accent");
        assert_eq!(c.file.directory, Color::Rgb(0x26, 0x8b, 0xd2));
    }

    #[test]
    fn the_default_theme_keeps_the_dark_look() {
        let (c, errors) = resolve_theme(&cian_lua::Theme::default());
        assert!(errors.is_empty());
        assert_eq!(c.base_bg, None, "no painted background — the terminal shows through");
        assert_eq!(c.accent, Color::Cyan);
    }

    #[test]
    fn an_unknown_preset_reports_and_falls_back_to_dark() {
        let t = cian_lua::Theme { preset: Some("nope".into()), ..Default::default() };
        let (c, errors) = resolve_theme(&t);
        assert!(errors.iter().any(|e| e.contains("unknown preset")), "{:?}", errors);
        assert_eq!(c.base_bg, None);
    }

    /// Everything the Markdown preview draws reads on the page it is drawn
    /// on, under every preset. It carried colours from before the themes
    /// existed — inline code was a fixed dark box with yellow text, which on
    /// a light theme is a black hole in the paragraph.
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

    /// The preview as it is actually painted, not as its style grid describes
    /// itself: body text against the surface it lands on, under a light theme
    /// and a dark one. The grid was measured before and passed while the
    /// screen was still wrong, because nothing checked the two together.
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
            let i = app
                .active_pane()
                .unwrap()
                .entries
                .iter()
                .position(|e| e.name == "a.md")
                .unwrap();
            app.active_pane_mut().unwrap().cursor = i;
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

    /// Switching the theme while a preview is open recolours it. The style
    /// grid is a cache of *colours*: opened on a light theme and switched to
    /// a dark one, it kept its near-black text and the page went black on
    /// black — with only the headings and the code blocks, which carry a
    /// background of their own, still visible.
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
            let i = app
                .active_pane()
                .unwrap()
                .entries
                .iter()
                .position(|e| e.name == "a.md")
                .unwrap();
            app.active_pane_mut().unwrap().cursor = i;
            app.handle_key(code(KeyCode::Enter)).unwrap();
            app.handle_key(code(KeyCode::F(12))).unwrap();
            let (w, at) = worst(&mut app);
            assert!(w >= 4.0, "{from}: {at} is {w:.2}:1");

            // …and now the theme changes under it, through the command a
            // person would actually type. Calling `set_theme` here would be
            // testing the fix rather than the path to it.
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
        // Moving the cursor applies the previewed preset to the live global.
        app.handle_key(code(KeyCode::Char('j'))).unwrap();
        assert_ne!(crate::theme::theme(), before, "preview should swap the theme");
        // Esc restores whatever was active on entry.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(crate::theme::theme(), before, "cancel restores the original");
        assert!(matches!(app.popup, Popup::None));
    }

    #[test]
    fn pane_theme_override_is_scoped_and_clearable() {
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let (_d, mut app) = app_with(&["a.txt"]);
        let app_theme = crate::theme::theme();
        // Right pane (side 1) gallery: preview leaves the global app theme alone.
        app.start_pane_theme_picker(1);
        app.handle_key(code(KeyCode::Char('j'))).unwrap();
        assert_eq!(crate::theme::theme(), app_theme, "pane preview must not touch the global");
        assert!(app.pane_theme[1].is_some(), "the right pane gained an override");
        assert!(app.pane_theme[0].is_none(), "the left pane is untouched");
        // Keep it.
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let kept = app.pane_theme[1].clone();
        assert!(kept.is_some());
        // Reopen and clear with `x` → follows the app again.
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
        // Cancel → the pane's prior override comes back.
        app.handle_key(code(KeyCode::Esc)).unwrap();
        assert_eq!(app.pane_theme[0].as_deref(), Some("nord"));
    }

    #[test]
    fn saved_theme_round_trips_through_the_state_format() {
        use crate::state_get_in;
        // The exact shape save_theme_pref writes (comment header + quoted value).
        let body = "# cian runtime state — managed by cian (see :where)\ntheme = \"dracula\"\n";
        assert_eq!(state_get_in(body, "theme").as_deref(), Some("dracula"));
        // Tolerant of spacing and missing quotes; comments and blanks ignored.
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
        // The dark default paints no base, so surfaces fall back to the (dark)
        // popup background — the menu / viewer stay dark.
        set_theme(ResolvedTheme::DARK);
        assert_eq!(surface(), ResolvedTheme::DARK.popup_bg);
        // A light theme has a light base_bg, so the menu / viewer go light and
        // their readable_on text turns dark.
        set_theme(ResolvedTheme::GITHUB_LIGHT);
        assert_eq!(surface(), ResolvedTheme::GITHUB_LIGHT.base_bg.unwrap());
        assert_eq!(crate::render::readable_on(surface()), Color::Rgb(30, 32, 40), "dark text on a light menu");
        set_theme(ResolvedTheme::DARK);
    }

    /// cian's chrome — the status bar, the pane tabs and column headings, the
    /// viewer's badge / tab strip / hint bar / prompt — was written as fixed
    /// colours chosen against a dark page: black on a chip, white on the
    /// status bar, the theme's border grey on a column heading. On a light
    /// theme those are their own background with words in it (the status bar
    /// scored 1.06:1 — white on near-white). Every letter of the chrome has
    /// to stand off what it is painted on, whatever the theme.
    #[test]
    fn the_chrome_reads_on_every_theme() {
        use crate::theme::{set_theme, ResolvedTheme};
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());

        for t in
            [ResolvedTheme::DARK, ResolvedTheme::GITHUB_LIGHT, ResolvedTheme::SOLARIZED_LIGHT]
        {
            set_theme(t);
            // stage 0 = the panes and the bars under them; 1 = the viewer over
            // them (two files, so the tab strip is drawn); 2 = with `:` open.
            for stage in 0..3 {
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
                let buf = render_buf(&mut app, 100, 30);
                let h = buf.area.height;
                let row_text = |y: u16| {
                    (0..buf.area.width).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>()
                };

                // The bars along the bottom and the pane chrome at the top run
                // the full width; the viewer's own chrome is checked only
                // within the viewer, since the panes show at the edges of the
                // same rows and are drawn by someone else.
                // Rows 0-2 are the panes' own chrome (tabs, column headings)
                // only while the viewer is not covering them; the bars along
                // the bottom are there in every stage.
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
                        // Letters and digits only: borders, separators and
                        // glyphs are decoration, and are meant to be quieter.
                        if !c.symbol().chars().all(char::is_alphanumeric)
                            || c.symbol().trim().is_empty()
                        {
                            continue;
                        }
                        // A Reset fg/bg is the terminal's own colour and
                        // cannot be measured from here.
                        if matches!(c.fg, Color::Reset) || matches!(c.bg, Color::Reset) {
                            continue;
                        }
                        checked += 1;
                        // WCAG's own measure rather than a luminance
                        // difference: the pairs that failed here score
                        // respectably by luminance and are still unreadable.
                        // 4.0 is a shade under the 4.5 wanted for body text,
                        // which is fair for bold chrome a few characters long.
                        let cr = crate::render::contrast_ratio(c.fg, c.bg);
                        assert!(
                            cr >= 4.0,
                            "{:?} stage{stage}: {:?} at ({x},{y}) — {:?} on {:?} is {cr:.2}:1",
                            t.accent,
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

    /// Syntax colours were all chosen against a dark page. On a light one the
    /// pale ones — plain text most of all — were two shades from the paper,
    /// and the cursor line's tint underneath finished the job.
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
            // Plain text is not a syntax colour at all — it is whatever reads
            // on this page.
            assert_eq!(hl_style_for(C::Plain), readable_on(surface()));
        }
        set_theme(ResolvedTheme::DARK);
    }

    #[test]
    fn theme_set_by_name_sticks() {
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // set_theme_by_name persists to state.toml; point the config dir at a
        // tempdir so the test never clobbers the real ~/.config/cian.
        let cfg = tempfile::tempdir().unwrap();
        std::env::set_var("CIAN_CONFIG_DIR", cfg.path());
        let (_d, mut app) = app_with(&["a.txt"]);
        app.set_theme_by_name("dracula");
        assert_eq!(crate::theme::theme(), crate::theme::ResolvedTheme::DRACULA);
        assert_eq!(app.theme_name, "dracula");
        // Restore the default so other tests reading the global are unaffected.
        crate::theme::set_theme(crate::theme::ResolvedTheme::DARK);
        std::env::remove_var("CIAN_CONFIG_DIR");
    }

    #[test]
    fn the_color_picker_sets_only_the_chosen_pane() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Right);
        app.run_menu_item(MenuItem::Background).unwrap();
        assert!(matches!(app.popup, Popup::ColorPicker { .. }));

        // Move off "default" and apply.
        app.handle_key(key('j')).unwrap();
        app.handle_key(code(KeyCode::Enter)).unwrap();

        assert!(app.pane_bg[1].is_some(), "right pane should be tinted");
        assert!(app.pane_bg[0].is_none(), "left pane must be untouched");
        assert!(matches!(app.popup, Popup::None));
    }

    /// A pane's color must stop at that pane. This used to be stored per
    /// panel, so coloring one split painted every split and every tab —
    /// including ones meant to keep the terminal's own background.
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

    /// Cells the shell colored for itself must survive the tint, or ls
    /// colors and vim themes would be flattened.
    #[test]
    fn the_tint_leaves_explicitly_colored_cells_alone() {
        // The theme decides whether an untouched cell is Reset at all (a light
        // theme paints the whole surface), so this holds the theme still while
        // it looks — otherwise a theme test running beside it decides the
        // answer.
        use crate::theme::{set_theme, ResolvedTheme};
        let _g = THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_theme(ResolvedTheme::DARK);
        let (_d, mut app) = app_with(&["a.txt"]);
        // Give a file pane a background so there are non-Reset cells to guard,
        // then tint the whole screen area and check they are preserved.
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

        // And a cell that was Reset did get the tint.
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
        // Light ground (Solarized Light selection) → dark text.
        let dark = readable_on(Color::Rgb(0xdc, 0xd5, 0xbe));
        assert!(matches!(dark, Color::Rgb(r, _, _) if r < 80), "dark text on light bg");
        // Dark ground (default selection) → light text.
        let light = readable_on(Color::Rgb(60, 60, 90));
        assert!(matches!(light, Color::Rgb(r, _, _) if r > 180), "light text on dark bg");
    }

/// Where you are, on every theme cian ships.
///
/// The presets put their selection at 1.1–1.4 times the contrast of their page,
/// light and dark alike — and on a dark page that is a shade rather than a
/// band, which is what "the dark theme is hard to read" turned out to mean.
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

    /// A light page is left exactly as its author drew it — it was never the
    /// half that could not be read.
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

    /// The hue is the theme's: lifting a band must not turn a blue selection
    /// grey, or every theme ends up with the same one.
    #[test]
    fn the_theme_keeps_its_own_colour() {
        let page = Color::Rgb(26, 27, 38);
        let sel = Color::Rgb(41, 46, 66); // tokyo-night: blue, and barely there
        let Color::Rgb(r, g, b) = selection_on(page, sel) else { panic!("not rgb") };
        assert!(b > r && b > g, "still blue: {r},{g},{b}");
        assert!(b - r >= 20, "and still as blue as it was: {r},{g},{b}");
    }

    /// The cursor row on a dark theme is drawn with the lifted band, not the
    /// raw one — the rule is applied where the row is painted.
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

/// A popup that opens, scrolls or closes asks for the whole surface again.
///
/// Every renderer under cian repaints only what changed, and a popup changes
/// more than the cell diff can always see: a glyph whose ink overhangs its
/// cell leaves the overhang behind, and those leftovers were piling up as
/// white blocks along the manual's lines and staying on the panes after it
/// closed.
mod a_popup_asks_for_a_clean_surface {
    use super::*;

    /// Whether the frame asked for the surface to be painted again.
    ///
    /// It used to ask for a *wipe* — `Terminal::clear` — which blanks every
    /// cell before writing the surface back, and on a full-size window that
    /// write is big enough that the terminal paints it as it arrives. Every
    /// popup flashed black and filled back in; `c` to copy was where it was
    /// reported. Painting over what is there needs no blank moment, and this
    /// checks the weaker request is the one being made.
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
        let _ = drew(&mut app); // the first frame always wipes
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

    /// Switching from one popup to another counts too — they are different
    /// shapes over the same cells.
    #[test]
    fn so_does_swapping_one_for_another() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.open_manual();
        let _ = drew(&mut app);
        app.start_toggles();
        assert!(drew(&mut app));
    }

    /// Why painting again is as strong as wiping, here.
    ///
    /// `swap_buffers` makes the next frame differ from a blank one, so every
    /// cell that is *not* blank gets written. That is only as good as a wipe if
    /// cian leaves no blank cells — and it does not, because it paints its own
    /// background into every cell it owns rather than letting the terminal's
    /// show through. This is the assumption the fix rests on, checked rather
    /// than assumed: if a future layout ever stops painting some corner, the
    /// stale ink would come back there and this says so first.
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
