//! 端末の入力と描画を繰り返す主ループと、外部のエディタへの一時的な切り替えを行う。

use crate::*;

/// Suspend the TUI, run the external editor attached to the real terminal on
/// the queued file, then restore the alternate screen and reload. cian owns the
/// terminal here, so this is where the leave/enter dance belongs.
pub(super) fn suspend_and_edit<B: Backend>(terminal: &mut Terminal<B>, app: &mut App) -> Result<()> {
    let Some(edit) = app.pending_edit.take() else { return Ok(()) };
    let Some(cmd) = edit::resolve_editor(&app.config) else {
        app.message = Some(tr(
            app.lang,
            "no editor found. install nvim/vim/vi, or set cian.set_option(\"editor\", …)",
            "エディタが見つかりません。nvim/vim/vi を入れるか cian.set_option(\"editor\", …) を設定してください",
        ).into());
        return Ok(());
    };

    // Hand the terminal back to a normal cooked state for the editor.
    let mut out = io::stdout();
    disable_raw_mode()?;
    let _ = execute!(out, PopKeyboardEnhancementFlags);
    execute!(out, DisableBracketedPaste, DisableMouseCapture, LeaveAlternateScreen)?;

    // `Command::new`, deliberately, where everything else in cian uses
    // `proc::quiet`: this is the one program cian starts *for* the user on the
    // terminal they are looking at, and vim needs the console it inherits.
    // Denying it one would open the editor into nowhere.
    let status = Command::new(&cmd[0]).args(&cmd[1..]).arg(&edit.path).status();

    // Take it back and rebuild the screen.
    enable_raw_mode()?;
    execute!(out, EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste)?;
    let _ = execute!(
        out,
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    );
    terminal.clear().map_err(|e| anyhow::anyhow!("{e}"))?;

    match &status {
        Ok(s) if s.success() || s.code().is_some() => {}
        Ok(_) => {
            app.message = Some(
                tr(app.lang, "editor exited abnormally", "エディタが異常終了しました").into(),
            )
        }
        Err(e) => {
            app.message = Some(if app.lang == Lang::Ja {
                format!("エディタを起動できません: {}", e)
            } else {
                format!("could not launch editor: {}", e)
            })
        }
    }

    match &edit.kind {
        edit::EditKind::File { title, reopen_viewer } => {
            // The file may have changed on disk; refresh the panes and, if the
            // edit came from the viewer, re-open it on the (changed) file.
            app.reload_both();
            // If it was fetched from a remote pane, push the edit back up.
            app.reupload_remote(&edit.path);
            if *reopen_viewer {
                app.open_viewer_at(&edit.path, title, 0);
            }
        }
        edit::EditKind::BulkRename { dir, names } => {
            // Only apply a list the editor saved and exited zero from; `:cq`
            // (non-zero) is the escape hatch and cancels the whole batch.
            if matches!(&status, Ok(s) if s.success()) {
                app.finish_editor_rename(&edit.path, dir, names);
            } else {
                let _ = std::fs::remove_file(&edit.path);
                app.message =
                    Some(tr(app.lang, "bulk rename cancelled", "一括リネームを中止しました").into());
            }
        }
    }
    Ok(())
}

/// The first line of an error chain — the status line has one row, and the
/// `Caused by:` tail belongs in the log.
pub(super) fn first_line(e: &anyhow::Error) -> String {
    e.to_string().lines().next().unwrap_or_default().to_string()
}

pub(super) fn run_loop<B: Backend>(terminal: &mut Terminal<B>, app: &mut App) -> Result<()> {
    let mut needs_redraw = true;
    // 起動の表示が前の frame に出ていたか。**時計で消える絵は、誰かが塗り
    // 直さないと消えない。**
    let mut splash_was_on = false;
    loop {
        // **起動の表示は時計で出ている。** 塗り直しは入力・大きさの変化・
        // シェルの出力でしか起きないので、何も触らずにいると**6秒で消える
 // はずの表示が、最初の打鍵まで画面に残り続けた**（
        // 仮想環境の Windows で確認）。起動したばかりに見えるのではなく、
        // **固まっているように見える。**
        let splash_now = app.is_starting_up();
        if splash_now || splash_was_on {
            needs_redraw = true;
        }
        splash_was_on = splash_now;

        if needs_redraw {
            // A picture just stopped being shown: terminal graphics live
            // outside the cell buffer, so only a real clear removes them.
            // ratatui 0.30's backend error is an associated type with no
            // Send + Sync bound, so `?` into anyhow needs it flattened.
            let mut repaint = std::mem::take(&mut app.full_repaint);
            if std::mem::take(&mut app.full_clear) {
                // **消せなかったからといって、終わらない。**
                // `Terminal::clear` は先に `ESC[6n` でカーソル位置を訊く。
                // 答えが 2 秒で返らないと crossterm は
                // 「The cursor position could not be read within a normal
                // duration」を返し、それを `?` で上げると **cian が落ちる**。
                // 答えない端末は珍しくないし、細い回線の向こうならなお遅い。
                // **cian はサーバ相手に使うツール**なので、画面を消せないことが
                // 終了の理由になってはいけない。消せなければ塗り直す。
                //
 // 151 個の verb を一つずつ叩いていて `:redraw` で
                // 落ちた（`:refresh!` と `:image` も同じ経路を通る）。
                if let Err(e) = terminal.clear() {
                    app.message = Some(format!(
                        "{} ({e})",
                        tr(
                            app.lang,
                            "the terminal did not answer; painted again instead",
                            "端末が応答しないので、消さずに塗り直しました",
                        )
                    ));
                    repaint = true;
                }
            }
            if repaint {
                // Every cell painted again, with no blank moment in between:
                // resetting the buffer the next frame is compared against makes
                // the whole surface differ, so all of it is written. `clear`
                // would do this too, and would black the screen out first.
                terminal.swap_buffers();
            }
            terminal.draw(|f| draw(f, app)).map_err(|e| anyhow::anyhow!("{e}"))?;
            needs_redraw = false;
        }
        // Short timeout so live shell output is picked up promptly; we only
        // actually repaint when something changed (input, resize, or new
        // shell output), so the loop stays cheap when idle. While a transition
        // or flash is running we tick faster so the motion stays smooth.
        let tick = if app.anim.is_some()
            || app.flash.is_some()
            || app.op_job.is_some()
            || app.ai_job.is_some()
        {
            16
        } else {
            33
        };
        if event::poll(Duration::from_millis(tick))? {
            // Take everything the terminal already has before painting.
            //
            // A frame per keystroke is right when keystrokes arrive at human
            // speed. They do not always: a terminal that types a paste in
            // rather than bracketing it delivers thousands of key events at
            // once, and a repeat key delivers hundreds — and cian was drawing
            // a full frame for each, so a five-kilobyte paste took as many
            // renders as it had characters. Every event still runs, in order;
            // only the painting between them is dropped, because those frames
            // were never seen.
            let mut drained = 0usize;
            loop {
                match event::read()? {
                    Event::Key(key) if key.kind == KeyEventKind::Press => {
                        // Input always wins over eye candy: land any transition
                        // immediately rather than making the user wait for it.
                        app.finish_anim();
                        // A key must never be able to end the session. Navigation
                        // can fail for ordinary reasons — a directory vanished, a
                        // path turned out not to be one — and the answer to that
                        // is a message, not an exit.
                        if let Err(e) = app.handle_key(key) {
                            app.message = Some(format!("✖ {}", first_line(&e)));
                            cian_core::log::log(&format!("key error: {e:#}"));
                        }
                        needs_redraw = true;
                    }
                    Event::Mouse(m) => {
                        app.handle_mouse(m);
                        needs_redraw = true;
                    }
                    // A terminal paste (Cmd/Ctrl+V, right-click, middle-click)
                    // arrives whole rather than as keystrokes, so it lands in the
                    // active field atomically and its newlines are stripped.
                    // A paste, or a file dropped onto the terminal window — which
                    // arrives the same way, since a terminal answers a drop by
                    // typing the path in. `accept_drop` takes it only when every
                    // item really is a file on disk.
                    Event::Paste(text) => {
                        if !app.accept_drop(&text) {
                            app.insert_into_active_text(&text);
                        }
                        needs_redraw = true;
                    }
                    Event::Resize(_, _) => needs_redraw = true,
                    _ => {}
                }
                drained += 1;
                // Stop for anything that hands the terminal to someone else,
                // and put a ceiling on one turn so a flood still paints.
                if app.should_quit || app.pending_edit.is_some() || drained >= 4096 {
                    break;
                }
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
        // An edit request suspends the TUI, runs the editor, and restores.
        // Ahead of `tick_background` rather than in the middle of it: it is
        // the one step that needs the terminal, and the background pollers
        // it displaced only read channels, so their order does not matter.
        if app.pending_edit.is_some() {
            suspend_and_edit(terminal, app)?;
            needs_redraw = true;
        }
        needs_redraw |= app.tick_background();
        if app.should_quit {
            return Ok(());
        }
    }
}
