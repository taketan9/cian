//! 裏で動いている処理（コピー・検索・監視）の結果を、毎回の描画の前に受け取る。

use crate::*;

impl App {
    /// キー入力の合間に進む処理（裏の作業の結果・動き・シェルの出力・IME の切り替え）を1回分進める。
    /// 描き直しが要るかを返す。端末を使う外部エディタの起動は含めず、`run_loop` が行う。
    pub(crate) fn tick_background(&mut self) -> bool {
        let mut redraw = self.tick_shell_output();
        redraw |= self.tick_jobs();
        // 文字を入力する場面では IME を ON に、cian を操作する場面では OFF にする。状態が変わった場合だけ切り替える。
        self.sync_ime();
        redraw |= self.tick_transitions();
        redraw
    }

    /// 端末の出力・プレビューの待ち・記録中の枠・シェルの起動を見て、描き直しが要るかを返す。
    fn tick_shell_output(&mut self) -> bool {
        let mut redraw = false;
        // 表示中のシェルのタブで、どれかのペインに新しい出力があれば描き直す。
        if self.shell.take_active_tab_dirty() {
            redraw = true;
        }
        // 重いプレビューは、カーソルが止まってから読む。止まった後に描き直さないと、次のキー入力まで表示されない。
        if self.preview_wanted.is_some() || self.preview_decode.is_some() {
            redraw = true;
        }
        // 記録中のペインは、枠の色をゆっくり明滅させるために描き直しを続ける。
        // 明滅の周期は10秒と長いため、負荷を抑えて1秒に約8回までにする。
        if self.any_logging() && self.last_pulse.elapsed() >= Duration::from_millis(125) {
            self.last_pulse = Instant::now();
            redraw = true;
        }
        // 動作中のシェルが何も表示しない場合は、5・15・30・60秒の時点でログに書く。
        // 書かないと、シェルに出力が無いのか cian が停止したのかを、ログから区別できない。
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
        // 裏で起動していたシェルが使えるようになったら、タブに入れる。
        if self.shell.poll_pending() {
            // 設定と違うシェルが起動した場合は、理由をメッセージに出す。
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
        // 実行中のマクロ（分割・色・コマンド）を1段進める。シェルの起動中は進まない。
        if self.macro_run.is_some() && self.tick_macro() {
            redraw = true;
        }
        // 取得が終わったリモートのフォルダの一覧を、ペインに入れる。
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
        // AI が使えるかを調べた結果を受け取る。受け取ると AI のメニューが使えるようになる。
        if self.ai_probe.is_some() && self.poll_ai_probe() {
            redraw = true;
        }
        // 起動の表示が動いている間は、描き直しを続ける。
        if self.is_starting_up() {
            redraw = true;
        }
        // フォルダの容量の集計が終わったら、結果を表示する。
        if self.du_job.is_some() && self.poll_du() {
            redraw = true;
        }
        // ファイル検索の一覧は、利用者が検索の文字を入力している間も増えていく。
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
        // シェルの起動が終わる前に選ばれた接続のコマンドを、シェルへ送る。
        if self.pending_shell_input.is_some() {
            self.flush_pending_shell_input();
            redraw = true;
        }
        // `password_cmd` で取得したパスワードが届いたら、接続を続ける。
        if !self.secret_waits.is_empty() {
            redraw |= self.poll_secret_waits();
        }
        // ssh がパスワードを尋ねる時点は決まっていないため、入力を求める表示を待ってから送る。
        if self.pending_auth.is_some() {
            redraw |= self.poll_pending_auth();
        }
        // 分割したばかりのペインを、幅 0 から広げる動きで表示する。
        if let Some((tab, node)) = self.shell.just_split.take() {
            self.start_anim(AnimKind::Ratio {
                target: DividerTarget::ShellSplit { tab, node },
                from: 100,
                to: 50,
            });
        }
        // 進行中の動きを描き、時間が過ぎたら終わりの状態にする。
        if let Some(a) = self.anim {
            redraw = true;
            if a.done() {
                self.finish_anim();
            }
        }
        // 検索の結果は、フォルダを調べている途中でも、見つかった分から順に表示する。
        if self.find_job.is_some() {
            redraw |= self.poll_find_job();
        }
        // フォルダの比較の結果は、終わった時点で全部をまとめて受け取る。
        if self.diff_job.is_some() {
            redraw |= self.poll_diff_job();
        }
        // cian 以外のプログラムによるファイルの変更を、一覧に反映する。
        if self.poll_external_changes() {
            redraw = true;
        }
        // 実行中のファイル操作の進み具合と結果を、チャネルから受け取る。
        if self.op_job.is_some() {
            redraw |= self.poll_op_job();
        }
        // 待っている AI の返事を、AI 用のチャネルから受け取る。
        if self.ai_job.is_some() {
            redraw |= self.poll_ai_job();
        }
        // AI の返事を待つ間は、「考え中」の記号が動き続けるよう描き直す。
        // `poll_ai_job` は返事が届くまで false を返すため、描き直さないと記号が止まる。
        if self.ai_job.is_some() {
            redraw = true;
        }
        // 重複ファイルの検索が終わったら、見つかった組を表示する。
        if self.dupes_job.is_some() {
            redraw |= self.poll_dupes_job();
        }
        // 強調の点滅は、消えるまで描き直しが要る。時間が過ぎたら消し、不要な描き直しを止める。
        if self.flash.is_some() {
            redraw = true;
            if !self.flash_active() {
                self.flash = None;
            }
        }
        // アクティブなペインのシェルが `exit` などで終了したら、ペインを閉じる。シェルのペインが無くなればファイルへ戻る。
        // 閉じないと、終了したシェルに入力し続けることになり、入力がどこにも届かない。
        if self.focused == FocusedPane::Shell {
            let exited = self
                .shell
                .active_session_mut()
                .map(|s| !s.is_alive())
                .unwrap_or(false);
            // 閉じる動きの間も終了したペインが残るため、`anim_then` が空の場合だけ閉じ、二重に閉じるのを防ぐ。
            // 閉じる動きは Shift+F10 と同じで、ペインを縮め、空いた場所まで隣のペインを広げる。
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
