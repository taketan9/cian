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

/// 画面を描く。消す要求があれば先に消し、端末が応答しなければ消さずに全体を塗り直す。
/// 画面を消せないことを理由に cian を終了させない。サーバへの細い回線では応答が遅れるためである。
fn paint_frame<B: Backend>(terminal: &mut Terminal<B>, app: &mut App) -> Result<()> {
    // 端末の画像はセルの外にあるため、表示をやめた画像は画面を消さないと残る。
    let mut repaint = std::mem::take(&mut app.full_repaint);
    if std::mem::take(&mut app.full_clear) {
        // `Terminal::clear` はカーソルの位置を端末に訊き、2秒で応答が無いとエラーを返す。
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
        // 比べる相手のバッファを入れ替えて、全部のセルを書き直す。`clear` と違い、画面が一度黒くならない。
        terminal.swap_buffers();
    }
    // ratatui のバックエンドのエラーは Send と Sync を持たないため、文字列にして anyhow へ渡す。
    terminal.draw(|f| draw(f, app)).map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(())
}

/// 端末に届いているイベントを、描く前にまとめて処理する。描き直しが要るかを返す。
/// 貼り付けを打鍵として送る端末は数千のキーを一度に送るため、キーごとに描くと遅くなる。
fn drain_events(app: &mut App) -> Result<bool> {
    let mut needs_redraw = false;
    let mut drained = 0usize;
    loop {
        match event::read()? {
            Event::Key(key) if key.kind == KeyEventKind::Press => {
                // 入力を動きより優先する。動きの途中なら、すぐに終わらせる。
                app.finish_anim();
                // キーの処理の失敗では cian を終了させず、メッセージとして表示する。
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
            // 貼り付けと、端末の画面へのファイルのドロップは、同じ Paste のイベントで届く。
            // `accept_drop` は、全部の項目がディスク上のファイルである場合だけドロップとして受ける。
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
        // 端末をほかのプログラムに渡す場合は止める。大量のイベントでも描けるよう、1回の件数に上限を置く。
        if app.should_quit || app.pending_edit.is_some() || drained >= 4096 {
            break;
        }
        if !event::poll(Duration::ZERO)? {
            break;
        }
    }
    Ok(needs_redraw)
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
            paint_frame(terminal, app)?;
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
            needs_redraw |= drain_events(app)?;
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
