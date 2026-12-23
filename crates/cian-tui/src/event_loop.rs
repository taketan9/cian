//! 端末の入力と描画を繰り返す主ループと、外部のエディタへの一時的な切り替えを行う。

use crate::*;

/// 予約されたファイルを外部のエディタで開く。cian の画面を閉じて端末をエディタに渡し、
/// エディタが終了したら、画面を元に戻して一覧を読み直す。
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

    // 端末を通常の入力の状態に戻してから、エディタに渡す。
    let mut out = io::stdout();
    disable_raw_mode()?;
    let _ = execute!(out, PopKeyboardEnhancementFlags);
    execute!(out, DisableBracketedPaste, DisableMouseCapture, LeaveAlternateScreen)?;

    // ほかの起動と違い、`proc::quiet` ではなく `Command::new` を使う。
    // vim は cian の端末を引き継いで動くため、端末を渡さないとエディタの画面が表示されない。
    let status = Command::new(&cmd[0]).args(&cmd[1..]).arg(&edit.path).status();

    // 端末をエディタから受け取り、cian の画面を作り直す。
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
            // エディタがファイルを書き換えた場合があるため、両方のペインを読み直す。
            // ビューアから開いた場合は、書き換えた後のファイルでビューアを開き直す。
            app.reload_both();
            // リモートのペインから取得したファイルの場合は、編集した内容をサーバーへ送る。
            app.reupload_remote(&edit.path);
            if *reopen_viewer {
                app.open_viewer_at(&edit.path, title, 0);
            }
        }
        edit::EditKind::BulkRename { dir, names } => {
            // 一覧を保存し、終了コード 0 で終えた場合だけ改名する。
            // 利用者は `:cq`（0 以外で終了）で、一括リネーム全体を中止できる。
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

/// エラーの1行目だけを返す。状態行は1行しか無いため、`Caused by:` 以降の原因はログに書く。
pub(super) fn first_line(e: &anyhow::Error) -> String {
    e.to_string().lines().next().unwrap_or_default().to_string()
}

/// 画面を描く。消す要求があれば先に消し、端末が応答しなければ消さずに全体を塗り直す。
/// 画面を消せないことを理由に cian を終了させない。サーバーへの遅い回線では応答が遅れるためである。
fn paint_frame<B: Backend>(terminal: &mut Terminal<B>, app: &mut App) -> Result<()> {
    // 端末の画像はセルの外にあるため、表示をやめた画像は画面を消さないと残る。
    let mut repaint = std::mem::take(&mut app.full_repaint);
    if std::mem::take(&mut app.full_clear) {
        // `Terminal::clear` はカーソルの位置を端末に問い合わせ、2秒で応答が無いとエラーを返す。
        if let Err(e) = terminal.clear() {
            app.message = Some(format!(
                "{} ({e})",
                tr(
                    app.lang,
                    "the terminal did not answer; painted again instead",
                    "端末が応答しないため、消さずに塗り直しました",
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
                // 入力をアニメーションより優先する。アニメーションの途中なら、すぐに終わらせる。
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
    // 直前の描画に、起動の表示が出ていたかを持つ。時間が過ぎた表示を消すには、もう一度描く必要がある。
    let mut splash_was_on = false;
    loop {
        // 起動の表示は時間で消えるため、表示中と消えた直後は、入力が無くても描き直す。
        // 描き直さないと、最初のキー入力まで表示が残り、cian が停止したように見える。
        let splash_now = app.is_starting_up();
        if splash_now || splash_was_on {
            needs_redraw = true;
        }
        splash_was_on = splash_now;

        if needs_redraw {
            paint_frame(terminal, app)?;
            needs_redraw = false;
        }
        // 待ち時間を短くして、シェルの出力を早く画面に出す。描くのは変化があった場合だけのため、負荷は小さい。
        // アニメーションの途中とファイル操作・AI の処理中は、表示が滑らかに進むよう間隔を約半分にする。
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
        // エディタの予約があれば、cian の画面を閉じてエディタを実行し、終わったら画面を戻す。
        // 端末を使う処理のため、端末に触れない `tick_background` には入れず、先に実行する。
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
