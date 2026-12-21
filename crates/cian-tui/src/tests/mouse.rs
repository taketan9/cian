//! マウスの操作（クリック・ホイール・ドラッグ）の試験。

use super::*;

    /// A click puts the cursor on the row that was clicked and leaves the
    /// view where it is. The window used to be derived from the cursor with a
    /// formula that put the cursor on the *last* visible row, so clicking a
    /// file scrolled it to the bottom of the pane.
    #[test]
    fn a_click_lands_on_the_row_and_does_not_scroll() {
        let names: Vec<String> = (0..80).map(|i| format!("f{i:03}.txt")).collect();
        let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
        let (_d, mut app) = app_with(&refs);
        app.startup_at = std::time::Instant::now() - std::time::Duration::from_secs(30);
        let _ = render(&mut app, 100, 40);
        let left = app.layout_rects.left;

        assert_eq!(app.left.active_ref().scroll, 0, "the top of the list");
        // The fifth row of the listing.
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), left.x + 4, left.y + 6));
        let p = app.left.active_ref();
        assert_eq!(p.scroll, 0, "the view did not move");
        assert_eq!(p.cursor, 4, "and the cursor is on the row that was clicked");

        // Scrolling down and clicking again still lands where it was aimed.
        for _ in 0..30 {
            app.handle_key(key('j')).unwrap();
        }
        let _ = render(&mut app, 100, 40);
        let before = app.left.active_ref().scroll;
        assert!(before > 0, "the view followed the cursor down");
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), left.x + 4, left.y + 3));
        let p = app.left.active_ref();
        assert_eq!(p.scroll, before, "still did not move");
        assert_eq!(p.cursor, before + 1, "the second visible row");
    }

    #[test]
    fn the_wheel_scrolls_the_file_pane_under_the_pointer() {
        let names: Vec<String> = (0..40).map(|i| format!("f{:02}.txt", i)).collect();
        let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
        let (_d, mut app) = app_with(&refs);
        let _ = render(&mut app, 100, 40);
        let start = app.active_pane().unwrap().cursor;
        let left = app.layout_rects.left;
        app.handle_mouse(mouse(MouseEventKind::ScrollDown, left.x + 3, left.y + 3));
        let after = app.active_pane().unwrap().cursor;
        assert!(after > start, "wheel down moved the cursor down: {start} -> {after}");
        app.handle_mouse(mouse(MouseEventKind::ScrollUp, left.x + 3, left.y + 3));
        assert!(app.active_pane().unwrap().cursor < after, "wheel up moved it back up");
    }

    /// Dragging inside a pane only moves the cursor. It used to rubber-band
    /// the marks, which fought the deliberate marking Space and visual mode
    /// already do — and turned every slightly-shaky click into a reshuffle.
    #[test]
    fn dragging_inside_a_pane_only_moves_the_cursor() {
        let (_l, _r, mut app) = app_two_dirs(&["a.txt", "b.txt", "c.txt"], &[]);
        let _ = render(&mut app, 100, 40);
        let left = app.layout_rects.left;
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), left.x + 3, left.y + 3));
        app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), left.x + 3, left.y + 5));
        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), left.x + 3, left.y + 5));
        assert_eq!(app.active_pane().unwrap().mark_count(), 0, "a drag marks nothing");
        assert!(matches!(app.popup, Popup::None), "and starts no transfer");
    }

    #[test]
    fn clicking_a_sort_picker_row_applies_it() {
        let (_d, mut app) = app_with(&["a.rs", "b.rs"]);
        app.start_sort_picker();
        assert!(matches!(app.popup, Popup::SortPicker { .. }));
        // Render so the row hit-zones are registered, then click the 3rd entry.
        let _ = render(&mut app, 100, 40);
        assert!(click_zone(&mut app, ZoneKind::SelectRow(2)), "row zone present");
        // A pick closes the picker and applies that key.
        assert!(matches!(app.popup, Popup::None), "picker closed after a click");
        assert_eq!(app.active_pane().unwrap().sort.key, SortKey::ALL[2]);
    }

    #[test]
    fn clicking_a_confirm_dialog_button_answers_it() {
        let (_d, mut app) = app_with(&["a.rs"]);
        app.start_quit_confirm();
        assert!(matches!(app.popup, Popup::ConfirmQuit));
        let _ = render(&mut app, 100, 40);
        // The "No" button cancels without quitting.
        assert!(click_zone(&mut app, ZoneKind::Esc), "No button present");
        assert!(matches!(app.popup, Popup::None));
        assert!(!app.should_quit);

        app.start_quit_confirm();
        let _ = render(&mut app, 100, 40);
        assert!(click_zone(&mut app, ZoneKind::Enter), "Yes button present");
        assert!(app.should_quit, "clicking Yes quits");
    }

    #[test]
    fn the_mouse_wheel_scrolls_the_manual() {
        let (_d, mut app) = app_with(&["a.rs"]);
        app.open_manual();
        let _ = render(&mut app, 100, 40);
        app.handle_mouse(mouse(MouseEventKind::ScrollDown, 50, 20));
        app.handle_mouse(mouse(MouseEventKind::ScrollDown, 50, 20));
        let Popup::Manual { scroll, .. } = &app.popup else { panic!("expected manual") };
        assert_eq!(*scroll, 2, "two wheel notches scrolled two lines");
    }

    /// Regression: the manual is ~50 lines, far taller than a normal terminal.
    /// Every line must be reachable by scrolling rather than silently clipped.
    #[test]
    fn manual_scrolls_to_reveal_its_last_section() {
        let (_d, mut app) = app_with_lang(&["a.txt"], "en");
        app.handle_key(key('?')).unwrap();

        let top = render(&mut app, 100, 24).join("\n");
        assert!(top.contains("key manual"), "manual header should be visible");
        assert!(
            !top.contains("zoom active split pane"),
            "the last section cannot already fit on a 24-row terminal"
        );

        // G jumps to the bottom; the final section must now be on screen.
        app.handle_key(key('G')).unwrap();
        let bottom = render(&mut app, 100, 24).join("\n");
        assert!(
            bottom.contains("zoom active split pane"),
            "scrolling to the end must reveal the last section; got:\n{}",
            bottom
        );
    }

    #[test]
    fn manual_scroll_is_clamped_at_both_ends() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.handle_key(key('?')).unwrap();

        // Scrolling up at the top is a no-op, not an underflow panic.
        for _ in 0..5 {
            app.handle_key(key('k')).unwrap();
        }
        let Popup::Manual { scroll, .. } = &app.popup else { panic!("expected manual") };
        assert_eq!(*scroll, 0);

        // Paging past the end settles on the last page after a render, and
        // stays there. The end is wherever the renderer puts it — the entries
        // are wrapped to the popup's width, so it is not the count of them.
        for _ in 0..50 {
            app.handle_key(key('d')).unwrap();
        }
        let _ = render(&mut app, 100, 24);
        let Popup::Manual { scroll, .. } = &app.popup else { panic!("expected manual") };
        let settled = *scroll;
        assert!(settled > 0, "paging moved off the top");
        app.handle_key(key('d')).unwrap();
        let _ = render(&mut app, 100, 24);
        let Popup::Manual { scroll, .. } = &app.popup else { panic!("expected manual") };
        assert_eq!(*scroll, settled, "and the last page is where paging stops");
    }

    #[test]
    fn dragging_the_vertical_seam_resizes_the_file_panes() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);
        assert_eq!(app.panes_pct, 50);

        // Drag the left/right seam to roughly a quarter of the width.
        drag_divider(&mut app, DividerTarget::Panes, (25, 10));
        assert!(
            (20..=30).contains(&app.panes_pct),
            "expected ~25%, got {}",
            app.panes_pct
        );

        // The rendered rects must follow.
        let _ = render(&mut app, 100, 40);
        assert!(
            app.layout_rects.left.width < app.layout_rects.right.width,
            "left pane should now be the narrow one"
        );
    }

    #[test]
    fn a_split_cannot_be_dragged_past_its_minimum() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);

        // Drag far past the left edge; the pane must keep a usable width.
        drag_divider(&mut app, DividerTarget::Panes, (0, 10));
        assert_eq!(app.panes_pct, MIN_SPLIT_PCT);

        drag_divider(&mut app, DividerTarget::Panes, (999, 10));
        assert_eq!(app.panes_pct, 100 - MIN_SPLIT_PCT);
    }

    #[test]
    fn grabbing_a_seam_does_not_change_focus() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);
        app.focus(FocusedPane::Left);

        let d = app.dividers.iter().copied().find(|d| d.target == DividerTarget::Main).unwrap();
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), d.zone.x, d.zone.y));
        assert_eq!(app.focused, FocusedPane::Left, "grabbing a border must not steal focus");
    }

    #[test]
    fn clicking_inside_a_pane_still_moves_focus() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);
        app.focus(FocusedPane::Left);

        let r = app.layout_rects.right;
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), r.x + 5, r.y + 3));
        assert_eq!(app.focused, FocusedPane::Right);
        assert!(app.drag.is_none());
    }

    #[test]
    fn right_click_focuses_the_pane_and_opens_the_menu() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt"]);
        let _ = render(&mut app, 100, 40);
        app.focus(FocusedPane::Left);

        let r = app.layout_rects.right;
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Right), r.x + 5, r.y + 2));
        assert_eq!(app.focused, FocusedPane::Right, "right-click should move focus");
        assert!(matches!(app.popup, Popup::ContextMenu { .. }));
    }

    /// Right-clicking a row must select the file actually drawn on that row,
    /// including after the list has scrolled.
    #[test]
    fn right_click_selects_the_row_under_the_pointer_when_scrolled() {
        let names: Vec<String> = (0..60).map(|i| format!("f{:02}.txt", i)).collect();
        let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
        let (_d, mut app) = app_with(&refs);
        let _ = render(&mut app, 100, 40);
        app.focus(FocusedPane::Left);

        let rect = app.layout_rects.left;
        let view_h = rect.height.saturating_sub(2);

        // Every combination of scroll position and clicked row must agree.
        for cursor in [0usize, 5, 20, 45, 59] {
            for off in 0..view_h.min(8) {
                if let Some(p) = app.active_pane_mut() {
                    p.cursor = cursor;
                }
                let before = render(&mut app, 100, 40);
                let row = rect.y + 2 + off;
                let lo = rect.x as usize;
                let hi = (rect.x + rect.width) as usize;
                let drawn: String =
                    before[row as usize].chars().skip(lo).take(hi - lo).collect();
                app.handle_mouse(mouse(
                    MouseEventKind::Down(MouseButton::Right),
                    rect.x + 3,
                    row,
                ));
                let sel = app.active_pane().unwrap().selected().unwrap().name.clone();
                assert!(
                    drawn.contains(&sel),
                    "cursor {} row-offset {}: screen showed {:?}, selected {:?}",
                    cursor,
                    off,
                    drawn.trim(),
                    sel
                );
                app.popup = Popup::None;
            }
        }
    }

    #[test]
    fn right_click_on_a_single_screenful_selects_correctly() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt", "c.txt"]);
        let _ = render(&mut app, 100, 40);
        app.focus(FocusedPane::Left);
        let rect = app.layout_rects.left;
        // Clicking past the last entry must leave the cursor where it was
        // rather than jumping somewhere arbitrary.
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Right), rect.x + 3, rect.y + 2));
        assert_eq!(app.active_pane().unwrap().cursor, 0);
        app.popup = Popup::None;

        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Right), rect.x + 3, rect.y + 3));
        assert_eq!(app.active_pane().unwrap().cursor, 1);
        app.popup = Popup::None;

        // A row inside the pane but past the last entry: stay put.
        let before = app.active_pane().unwrap().cursor;
        let blank = rect.y + rect.height - 3;
        assert!(blank > rect.y + 3, "test needs a pane taller than the listing");
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Right), rect.x + 3, blank));
        assert_eq!(app.focused, FocusedPane::Left, "still inside the pane");
        assert_eq!(app.active_pane().unwrap().cursor, before, "empty space must not move it");
        app.popup = Popup::None;

        // The pane's own border row is not a list row either.
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Right), rect.x + 3, rect.y));
        assert_eq!(app.active_pane().unwrap().cursor, before, "the border must not move it");
    }

    /// Clicking a split must act on the pane under the pointer. Without this,
    /// right-clicking the left half of a split colored the right half —
    /// whichever happened to be active.
    #[test]
    fn clicking_a_split_selects_the_pane_under_the_pointer() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);

        // Two leaves side by side, standing in for a real split.
        let shell = app.layout_rects.shell;
        let half = shell.width / 2;
        let l0 = Rect::new(shell.x, shell.y, half, shell.height);
        let l1 = Rect::new(shell.x + half, shell.y, half, shell.height);
        app.shell_leaves = vec![(0, 7, l0, l0), (0, 9, l1, l1)];
        app.shell.tabs.push(ShellTab { nodes: Vec::new(), root: 0, active: 9, name: String::new() });

        app.select_shell_leaf_at(shell.x + 2, shell.y + 2);
        assert_eq!(app.shell.tabs[0].active, 7, "should pick the left pane");

        app.select_shell_leaf_at(shell.x + half + 2, shell.y + 2);
        assert_eq!(app.shell.tabs[0].active, 9, "should pick the right pane");

        // A point outside every pane leaves the selection alone.
        app.select_shell_leaf_at(0, 0);
        assert_eq!(app.shell.tabs[0].active, 9);
    }

    /// Dragging from one pane to the other should raise the transfer
    /// confirmation, not act silently.
    #[test]
    fn dragging_between_panes_offers_a_transfer() {
        let (_l, r, mut app) = app_two_dirs(&["doc.txt"], &[]);
        let _ = render(&mut app, 100, 40);
        let (left, right) = (app.layout_rects.left, app.layout_rects.right);

        // Row 1 is `..`; press on the file on row 2.
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), left.x + 5, left.y + 3));
        assert!(app.file_drag.is_some(), "pressing on an entry arms a drag");

        app.handle_mouse(mouse(
            MouseEventKind::Drag(MouseButton::Left),
            right.x + 5,
            right.y + 3,
        ));
        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), right.x + 5, right.y + 3));

        let Popup::ConfirmTransfer { op, targets, dest, .. } = &app.popup else {
            panic!("expected a transfer confirmation, got {:?}", app.popup)
        };
        assert_eq!(*op, PendingOp::Copy, "a plain drag copies");
        assert_eq!(targets.len(), 1);
        assert_eq!(dest.file_name(), r.path().file_name());
        assert!(app.file_drag.is_none(), "the drag is released");
    }

    #[test]
    fn shift_dragging_moves_instead_of_copying() {
        let (_l, _r, mut app) = app_two_dirs(&["doc.txt"], &[]);
        let _ = render(&mut app, 100, 40);
        let (left, right) = (app.layout_rects.left, app.layout_rects.right);

        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), left.x + 5, left.y + 3));
        app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), right.x + 5, right.y + 3));
        let mut up = mouse(MouseEventKind::Up(MouseButton::Left), right.x + 5, right.y + 3);
        up.modifiers = KeyModifiers::SHIFT;
        app.handle_mouse(up);

        let Popup::ConfirmTransfer { op, .. } = &app.popup else { panic!("no confirmation") };
        assert_eq!(*op, PendingOp::Move);
    }

    /// Regression: a click that the terminal reported with a stray same-row
    /// Drag used to mark that row. Clicking file A then file B then A must
    /// leave the marks untouched — a bare click is not a mark.
    #[test]
    fn clicking_files_never_marks_them() {
        let (_d, mut app) = app_with(&["a.txt", "b.txt", "c.txt"]);
        let _ = render(&mut app, 100, 40);
        let left = app.layout_rects.left;
        // Rows: 1 = `..`, 2 = a.txt, 3 = b.txt, 4 = c.txt.
        for cy in [left.y + 2, left.y + 3, left.y + 2] {
            // A press, a same-row drag (the terminal's jitter), then release.
            app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), left.x + 3, cy));
            app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), left.x + 3, cy));
            app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), left.x + 3, cy));
        }
        assert_eq!(app.active_pane().unwrap().mark_count(), 0, "clicks must not mark");
    }

    /// The `..` row navigates up on a single click, and can never be marked.
    #[test]
    fn the_parent_row_navigates_up_and_is_never_marked() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub/inner.txt"), b"x").unwrap();
        let start = d.path().join("sub");
        let mut app = App::new(start.clone(), start, en_config()).unwrap();
        let _ = render(&mut app, 100, 40);
        let left = app.layout_rects.left;
        // The first row is `..`. It takes a double-click, like every other
        // row — a single one used to step up on its own, which meant a click
        // meant to put the cursor there navigated instead.
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), left.x + 3, left.y + 2));
        assert!(app.left.active_ref().cwd.ends_with("sub"), "one click only selects it");
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), left.x + 3, left.y + 2));
        assert!(!app.left.active_ref().cwd.ends_with("sub"), "the second click steps up");
        // Marking the `..` row (e.g. via Space on it) is a no-op.
        if let Some(p) = app.active_pane_mut() {
            p.cursor = 0; // back onto `..`
            p.toggle_mark_at(0);
        }
        assert_eq!(app.active_pane().unwrap().mark_count(), 0, "`..` is never marked");
    }

    /// Press and release without moving is a click. It must not transfer
    /// anything, or every click would raise a dialog.
    #[test]
    fn a_click_without_movement_is_not_a_drag() {
        let (_l, _r, mut app) = app_two_dirs(&["doc.txt"], &[]);
        let _ = render(&mut app, 100, 40);
        let left = app.layout_rects.left;

        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), left.x + 5, left.y + 1));
        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), left.x + 5, left.y + 1));
        assert!(matches!(app.popup, Popup::None), "a click must not start a transfer");
        assert!(app.file_drag.is_none());
    }

    #[test]
    fn dropping_back_on_the_same_pane_does_nothing() {
        let (_l, _r, mut app) = app_two_dirs(&["a.txt", "b.txt"], &[]);
        let _ = render(&mut app, 100, 40);
        let left = app.layout_rects.left;

        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), left.x + 5, left.y + 1));
        app.handle_mouse(mouse(MouseEventKind::Drag(MouseButton::Left), left.x + 5, left.y + 2));
        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), left.x + 5, left.y + 2));
        assert!(matches!(app.popup, Popup::None));
    }

    #[test]
    fn double_clicking_a_directory_enters_it() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub/inner.txt"), b"x").unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p.clone(), en_config()).unwrap();
        let _ = render(&mut app, 100, 40);
        let r = app.layout_rects.left;
        // Row 1 is the `..` row; "sub" (dirs first) is on row 2.
        let (cx, cy) = (r.x + 3, r.y + 3);
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), cx, cy));
        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), cx, cy));
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), cx, cy));

        // Compare by the final component (the pane canonicalises differently
        // per platform than std::fs::canonicalize).
        assert!(
            app.left.active_ref().cwd.ends_with("sub"),
            "double-click entered the directory: {:?}",
            app.left.active_ref().cwd
        );
    }

    #[test]
    fn a_slow_second_click_is_not_a_double_click() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p.clone(), en_config()).unwrap();
        let _ = render(&mut app, 100, 40);
        let root = app.left.active_ref().cwd.clone();
        let r = app.layout_rects.left;
        // Row 2 is "sub"; row 1 is the `..` row (which would navigate up).
        let (cx, cy) = (r.x + 3, r.y + 3);
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), cx, cy));
        app.handle_mouse(mouse(MouseEventKind::Up(MouseButton::Left), cx, cy));
        // Age the first click past the double-click window.
        app.last_click = Some((Instant::now() - Duration::from_secs(2), cy));
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), cx, cy));
        assert_eq!(app.left.active_ref().cwd, root,
            "a slow second click just selects, does not enter");
    }

    /// Clicking a column header sorts by it; clicking it again flips the
    /// direction — how column headers behave everywhere else.
    #[test]
    fn clicking_a_column_header_sorts_and_flips() {
        let (_d, mut app) = app_with(&["small.txt", "big.txt"]);
        std::fs::write(_d.path().join("big.txt"), "x".repeat(5000)).unwrap();
        if let Some(p) = app.active_pane_mut() {
            let _ = p.reload();
        }
        let _ = render(&mut app, 100, 40);
        let (pane, key, r) = app
            .sort_rects
            .iter()
            .copied()
            .find(|(p, k, _)| *p == FocusedPane::Left && *k == cian_core::SortKey::Size)
            .expect("the Size header is clickable");
        assert_eq!(pane, FocusedPane::Left);
        assert_eq!(key, cian_core::SortKey::Size);
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), r.x, r.y));
        assert_eq!(app.active_pane().unwrap().sort.key, cian_core::SortKey::Size);
        assert!(!app.active_pane().unwrap().sort.reverse, "first click: ascending");
        let _ = render(&mut app, 100, 40); // rects rebuilt with the new sort glyph
        let (_, _, r) = app
            .sort_rects
            .iter()
            .copied()
            .find(|(p, k, _)| *p == FocusedPane::Left && *k == cian_core::SortKey::Size)
            .unwrap();
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), r.x, r.y));
        assert!(app.active_pane().unwrap().sort.reverse, "second click flips");
    }

    /// Clicking a path segment in the title jumps to that ancestor directory.
    #[test]
    fn clicking_a_breadcrumb_segment_navigates_up() {
        let d = tempfile::tempdir().unwrap();
        let deep = d.path().join("alpha").join("beta");
        std::fs::create_dir_all(&deep).unwrap();
        let mut app = App::new(deep.clone(), deep.clone(), en_config()).unwrap();
        let _ = render(&mut app, 120, 40);
        // strip=1 is the parent of the cwd ("alpha").
        let (_, _, r) = app
            .crumb_rects
            .iter()
            .copied()
            .find(|(p, strip, _)| *p == FocusedPane::Left && *strip == 1)
            .expect("the parent segment is clickable");
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), r.x, r.y));
        assert!(
            app.left.active_ref().cwd.ends_with("alpha"),
            "clicked one level up: {:?}",
            app.left.active_ref().cwd
        );
    }

    #[test]
    fn clicking_a_tab_switches_to_it() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        app.left.add_clone().unwrap(); // second tab, now active
        // Wide enough that the first tab is not collapsed into a +N marker.
        let _ = render(&mut app, 300, 40);
        assert_eq!(app.left.active, 1);

        let (_, _, r) = app
            .tab_rects
            .iter()
            .copied()
            .find(|(p, i, _)| *p == FocusedPane::Left && *i == 0)
            .expect("a rect for the left pane's first tab");
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), r.x + 1, r.y));
        assert_eq!(app.left.active, 0, "clicking the first tab selected it");
        assert_eq!(app.focused, FocusedPane::Left);
    }

    #[test]
    fn the_context_menu_runs_the_item_that_was_clicked() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.focus(FocusedPane::Left);
        let _ = render(&mut app, 100, 40);
        // Open the menu at a known spot, then render so menu_rect is set.
        app.open_context_menu(10, 10);
        let _ = render(&mut app, 100, 40);
        let m = app.menu_rect;
        // The Quit item is second-to-last; click its row.
        let (quit_idx, _) = {
            let Popup::ContextMenu { items, .. } = &app.popup else { panic!("no menu") };
            items.iter().enumerate().find(|(_, it)| **it == MenuItem::Quit).expect("quit item")
        };
        let row = m.y + 1 + quit_idx as u16;
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), m.x + 2, row));
        assert!(matches!(app.popup, Popup::ConfirmQuit), "clicking Quit opened the confirm");
    }

    #[test]
    fn clicking_off_the_context_menu_dismisses_it() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let _ = render(&mut app, 100, 40);
        app.open_context_menu(10, 10);
        let _ = render(&mut app, 100, 40);
        app.handle_mouse(mouse(MouseEventKind::Down(MouseButton::Left), 1, 1));
        assert!(matches!(app.popup, Popup::None));
    }

/// A click off a popup closes it — in every view, and with nothing else
/// happening to the listing behind it.
mod clicking_past_a_popup_closes_it {
    use super::*;

    fn a_pane_of_files() -> (tempfile::TempDir, App) {
        app_with(&["a.txt", "b.txt", "c.txt"])
    }

    fn click(app: &mut App, col: u16, row: u16) {
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: col,
            row,
            modifiers: KeyModifiers::NONE,
        });
    }

    /// Open the menu, draw it, and click the far corner — which no popup of
    /// cian's reaches.
    fn menu_then_click_away(app: &mut App) {
        app.open_context_menu(40, 12);
        let _ = render(app, 140, 40);
        click(app, 139, 39);
    }

    #[test]
    fn in_the_classic_view() {
        let (_d, mut app) = app_with(&["a.txt"]);
        menu_then_click_away(&mut app);
        assert!(matches!(app.popup, Popup::None), "the menu went away");
    }

    #[test]
    fn a_dialog_goes_too_and_is_never_answered_yes() {
        let (_d, mut app) = a_pane_of_files();
        let doomed = app.active_pane().unwrap().cwd.join("a.txt");
        app.popup = Popup::ConfirmDelete { targets: vec![doomed.clone()] };
        let _ = render(&mut app, 140, 40);
        click(&mut app, 139, 39);
        assert!(matches!(app.popup, Popup::None), "dismissed");
        assert!(doomed.exists(), "and answered no, not yes");
    }

    #[test]
    fn a_click_inside_it_is_left_alone() {
        let (_d, mut app) = a_pane_of_files();
        let doomed = app.active_pane().unwrap().cwd.join("a.txt");
        app.popup = Popup::ConfirmDelete { targets: vec![doomed] };
        let _ = render(&mut app, 140, 40);
        // The middle of the dialog: inside it, and on none of its buttons.
        let box_ = crate::render::popup_ink().expect("the dialog said where it is");
        click(&mut app, box_.x + box_.width / 2, box_.y + box_.height / 2);
        assert!(matches!(app.popup, Popup::ConfirmDelete { .. }), "still open: {:?}", app.popup);
    }
}

/// A click lands on the row that was clicked, however far down the listing is.
mod clicking_a_row_after_scrolling {
    use super::*;

    fn many() -> (tempfile::TempDir, App) {
        let names: Vec<String> = (0..200).map(|i| format!("file{i:03}.txt")).collect();
        let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
        app_with(&refs)
    }

    /// Walk a long way down, then click a row near the middle of the screen.
    fn scroll_then_click(app: &mut App) -> (String, String) {
        let _ = render(app, 140, 40);
        for _ in 0..120 {
            app.handle_key(code(KeyCode::Down)).unwrap();
        }
        let _ = render(app, 140, 40);
        let before = app.active_pane().unwrap().scroll;
        assert!(before > 0, "the listing scrolled");
        let rect = app.layout_rects.for_pane(app.focused);
        // Four rows into the listing: past the border and the column header.
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: rect.x + 6,
            row: rect.y + 4,
            modifiers: KeyModifiers::NONE,
        });
        let p = app.active_pane().unwrap();
        // The row two down from the top of the listing is the one that was
        // clicked, whatever the listing has scrolled to.
        let want = p.entries.get(p.scroll + 2).map(|e| e.name.clone()).unwrap_or_default();
        (p.selected().map(|e| e.name.clone()).unwrap_or_default(), want)
    }

    #[test]
    fn the_row_under_the_pointer_is_the_one_that_is_picked() {
        let (_d, mut app) = many();
        let (clicked, on_that_row) = scroll_then_click(&mut app);
        assert_eq!(clicked, on_that_row);
        assert!(app.active_pane().unwrap().scroll > 0);
    }
}
