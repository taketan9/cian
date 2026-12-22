//! 裏で動いている処理（コピー・検索・監視）の結果を、毎回の描画の前に受け取る。

use crate::*;

impl App {
    /// Advance everything that runs between keystrokes: background jobs
    /// landing their results, animations, the shell's own output, the input
    /// method following the mode. Returns whether any of it changed the
    /// screen.
    ///
    /// Split out of the event loop so the windowed front end can share it —
    /// there are two loops now (a terminal one that blocks on `event::poll`
    /// and a windowed one driven by winit's callbacks), and only the driving
    /// is different. Everything that happens per turn lives here.
    ///
    /// The one thing left behind is the pending edit: handing a real terminal
    /// to vim is something only the terminal build can do.
    pub(crate) fn tick_background(&mut self) -> bool {
        let mut redraw = self.tick_shell_output();
        redraw |= self.tick_jobs();
        // Put the input method where this moment wants it — off while cian is
        // driven, on the moment it takes text. Compares one bool; only a
        // change costs anything.
        self.sync_ime();
        redraw |= self.tick_transitions();
        redraw
    }

    /// 端末の出力・プレビューの待ち・記録中の枠・シェルの起動を見て、描き直しが要るかを返す。
    fn tick_shell_output(&mut self) -> bool {
        let mut redraw = false;
        // Repaint when any pane in the active shell tab produced new output.
        if self.shell.take_active_tab_dirty() {
            redraw = true;
        }
        // A heavy preview waiting for the cursor to settle needs a frame to
        // arrive once it has — otherwise it waits for the next keystroke,
        // which is exactly the one that moves off it again.
        if self.preview_wanted.is_some() || self.preview_decode.is_some() {
            redraw = true;
        }
        // While a pane is recording, keep the frame alive so its carmine
        // border can pulse — throttled to ~8 fps, which is plenty for a
        // 10-second cycle and stays cheap.
        if self.any_logging() && self.last_pulse.elapsed() >= Duration::from_millis(125) {
            self.last_pulse = Instant::now();
            redraw = true;
        }
        // A shell that is running, is on screen, and has drawn nothing: say so
        // in the log at widening intervals. Silence is the one state that
        // leaves no trace of itself, and "the log stops" reads the same as
        // "cian stopped" — so it is written down.
        if cian_core::log::enabled() {
            if let Some(s) = self.shell.active_session() {
                let secs = s.age().as_secs();
                if s.screen_is_blank() && matches!(secs, 5 | 15 | 30 | 60) && self.blank_said != secs
                {
                    self.blank_said = secs;
                    cian_core::log::log(&format!(
                        "shell: {secs}s in, still nothing on its screen",
                    ));
                }
            }
        }
        // Install the shell tab once its background spawn (see `ensure`) lands.
        if self.shell.poll_pending() {
            // ...and say so if what started was not what was asked for.
            if let Some(note) = self.shell.note.take() {
                self.message = Some(note);
            }
            redraw = true;
        }
        redraw
    }

    /// マクロ・リモート・AI の確認・集計などの裏の作業の結果を受け取る。描き直しが要るかを返す。
    fn tick_jobs(&mut self) -> bool {
        let mut redraw = false;
        // Advance a running layout macro (splits, colours, commands) once the
        // shell is idle between spawns.
        if self.macro_run.is_some() && self.tick_macro() {
            redraw = true;
        }
        // Install a finished remote directory listing into the download browser.
        if self.remote_pane_ls.is_some() && self.poll_remote_pane_ls() {
            redraw = true;
        }
        if self.remote_diff.is_some() && self.poll_remote_diff() {
            redraw = true;
        }
        if self.remote_view.is_some() && self.poll_remote_view() {
            redraw = true;
        }
        if self.remote_mut.is_some() && self.poll_remote_mut() {
            redraw = true;
        }
        if self.remote_ls.is_some() && self.poll_remote_ls() {
            redraw = true;
        }
        // Install the AI availability probe's result (unblocks the AI menu).
        if self.ai_probe.is_some() && self.poll_ai_probe() {
            redraw = true;
        }
        // Keep repainting while the startup splash spins.
        if self.is_starting_up() {
            redraw = true;
        }
        // A finished file/step count shows its report.
        if self.du_job.is_some() && self.poll_du() {
            redraw = true;
        }
        // The file finder fills in while it is being typed into.
        if self.file_scan.is_some() && self.poll_file_scan() {
            redraw = true;
        }
        if self.count_job.is_some() && self.poll_count() {
            redraw = true;
        }
        redraw
    }

    /// 接続の入力・認証・動き・検索・比較・ファイル操作・AI の答え・終了したシェルを処理する。描き直しが要るかを返す。
    fn tick_transitions(&mut self) -> bool {
        let mut redraw = false;
        // A connection picked before the shell finished starting.
        if self.pending_shell_input.is_some() {
            self.flush_pending_shell_input();
            redraw = true;
        }
        // ssh asks for a password on its own schedule, so watch for the prompt
        // rather than sending blindly.
        if self.pending_auth.is_some() {
            redraw |= self.poll_pending_auth();
        }
        // A freshly-created split grows in from nothing.
        if let Some((tab, node)) = self.shell.just_split.take() {
            self.start_anim(AnimKind::Ratio {
                target: DividerTarget::ShellSplit { tab, node },
                from: 100,
                to: 50,
            });
        }
        // Drive any transition in flight, landing it when its time is up.
        if let Some(a) = self.anim {
            redraw = true;
            if a.done() {
                self.finish_anim();
            }
        }
        // Search results stream in while the walk continues.
        if self.find_job.is_some() {
            redraw |= self.poll_find_job();
        }
        // A directory comparison lands its whole result at once.
        if self.diff_job.is_some() {
            redraw |= self.poll_diff_job();
        }
        // Catch changes made by anything other than cian.
        if self.poll_external_changes() {
            redraw = true;
        }
        // A running file operation reports in over a channel.
        if self.op_job.is_some() {
            redraw |= self.poll_op_job();
        }
        // A pending AI reply lands over its own channel.
        if self.ai_job.is_some() {
            redraw |= self.poll_ai_job();
        }
        // While an AI reply is still in flight, keep repainting so the
        // "thinking" spinner actually spins (the poll above returns false until
        // the answer lands, which would otherwise let the loop go idle).
        if self.ai_job.is_some() {
            redraw = true;
        }
        // A running duplicate scan reports its groups when done.
        if self.dupes_job.is_some() {
            redraw |= self.poll_dupes_job();
        }
        // A fading flash needs frames of its own; clear it once it expires so
        // the loop can go back to sleep.
        if self.flash.is_some() {
            redraw = true;
            if !self.flash_active() {
                self.flash = None;
            }
        }
        // If the focused pane's shell has exited (e.g. the user typed `exit`),
        // close that pane; if its tab (and the whole panel) empties, return to
        // the files so we never strand the user typing into a dead shell.
        if self.focused == FocusedPane::Shell {
            let exited = self
                .shell
                .active_session_mut()
                .map(|s| !s.is_alive())
                .unwrap_or(false);
            // `anim_then.is_none()` guards against re-firing every tick while
            // the closing animation runs (the dead pane is still active until
            // it lands). The animated close shrinks the pane away and merges
            // its sibling back in, the same as Shift+F10 does.
            if exited && self.anim_then.is_none() {
                self.close_shell_pane_animated();
                self.message =
                    Some(tr(self.lang, "shell exited", "シェルが終了しました").into());
                redraw = true;
            }
        }
        redraw
    }
}
