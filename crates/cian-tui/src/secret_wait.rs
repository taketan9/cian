//! `password_cmd` を別スレッドで実行し、結果が届いたら接続を続ける。
//! 画面を描くスレッドで実行すると、コマンドが終わるまで（最大60秒）画面が止まり、キーも受け付けないためである。
use super::*;
use cian_lua::PasswordCmdError;

/// 取得を待っているパスワード1件である。
pub(crate) struct SecretWait {
    pub(crate) rx: std::sync::mpsc::Receiver<Result<String, PasswordCmdError>>,
    pub(crate) label: String,
    pub(crate) goal: SecretGoal,
}

/// パスワードが届いた後に行う処理である。
pub(crate) enum SecretGoal {
    /// SFTP で接続する。待つ間の操作に影響されないよう、転送の向き・手元の側・始めたペインを持っておく。
    Scp {
        target: Box<cian_scp::Target>,
        dir: (ScpDir, Vec<PathBuf>, PathBuf),
        from: FocusedPane,
    },
    /// シェルで始めた `ssh` に送る。`at` は `ssh` を入力したシェルで、シェルの起動中は `None` である。
    Shell { at: Option<ShellId> },
}

/// シェルのペインを見分ける値である。タブの番号は、ほかのタブを閉じると変わるため使わない。
pub(crate) type ShellId = std::sync::Weak<std::sync::Mutex<cian_pty::ShellParser>>;

impl App {
    /// `cmd` を別スレッドで実行し、結果を [`App::poll_secret_waits`] に渡す。
    pub(crate) fn wait_for_secret(&mut self, cmd: String, label: String, goal: SecretGoal) {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(cian_lua::run_password_cmd(&cmd));
        });
        // 転送の接続は1つずつ始める。待つ間に別の転送を選んだ場合は、後から選んだ方だけを続ける。
        if matches!(goal, SecretGoal::Scp { .. }) {
            self.secret_waits.retain(|w| !matches!(w.goal, SecretGoal::Scp { .. }));
        }
        let secs = cian_lua::PASSWORD_CMD_SECONDS;
        self.message = Some(if self.lang == Lang::Ja {
            format!("→ {label}（password_cmd の結果を待っています。最大 {secs} 秒）")
        } else {
            format!("→ {label} (waiting for password_cmd, up to {secs} seconds)")
        });
        self.secret_waits.push(SecretWait { rx, label, goal });
    }

    /// 届いたパスワードで接続を続け、取得できなかった場合は理由を表示する。描き直しが要る場合は true を返す。
    pub(crate) fn poll_secret_waits(&mut self) -> bool {
        let mut redraw = false;
        for mut wait in std::mem::take(&mut self.secret_waits) {
            if let SecretGoal::Shell { at: at @ None } = &mut wait.goal {
                // `ssh` がシェルに届いた時点で、送り先のシェルが決まる。
                if self.pending_shell_input.is_none() {
                    *at = self.active_shell_id();
                }
            }
            // 接続を続けると画面が変わるため、利用者が入力欄やファイルを開いている間は、閉じるまで待つ。
            if matches!(wait.goal, SecretGoal::Scp { .. }) && self.is_busy_on_screen() {
                self.secret_waits.push(wait);
                continue;
            }
            let got = match wait.rx.try_recv() {
                Ok(got) => got,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    self.secret_waits.push(wait);
                    continue;
                }
                Err(e) => Err(PasswordCmdError::NotRun(e.to_string())),
            };
            redraw = true;
            match wait.goal {
                SecretGoal::Scp { target, dir, from } => self.scp_with_secret(got, *target, wait.label, dir, from),
                SecretGoal::Shell { at } => self.shell_with_secret(got, wait.label, at),
            }
        }
        redraw
    }

    fn active_shell_id(&self) -> Option<ShellId> {
        self.shell.active_session().map(|s| Arc::downgrade(s.parser()))
    }

    /// 選択中のシェルが `at` かを返す。
    pub(crate) fn is_active_shell(&self, at: &ShellId) -> bool {
        self.active_shell_id().is_some_and(|now| now.ptr_eq(at))
    }

    /// ポップアップか入力の行を使っているかを返す。パネルとして置いたエディタは、ほかのペインを使えるため含めない。
    fn is_busy_on_screen(&self) -> bool {
        let popup = match self.popup {
            Popup::None => false,
            Popup::Viewer { .. } => self.viewer_dock.is_none(),
            _ => true,
        };
        popup || matches!(self.mode, Mode::Command | Mode::Filter)
    }

    fn scp_with_secret(
        &mut self,
        got: Result<String, PasswordCmdError>,
        mut target: cian_scp::Target,
        label: String,
        dir: (ScpDir, Vec<PathBuf>, PathBuf),
        from: FocusedPane,
    ) {
        let why = got.as_ref().err().map(|e| e.text(self.lang == Lang::Ja));
        // 鍵がある場合は、パスワードが無くても接続できるため、理由を表示して続ける。
        if let (Some(why), None) = (&why, &target.key) {
            self.message = Some(if self.lang == Lang::Ja {
                format!("✖ {label} に接続できません: {why}")
            } else {
                format!("✖ cannot connect to {label}: {why}")
            });
            return;
        }
        target.password = got.unwrap_or_default();
        self.scp_dir = Some(dir);
        self.focus(from);
        self.scp_dispatch(target, label);
        if let Some(why) = why {
            self.message = Some(if self.lang == Lang::Ja {
                format!("{why}。鍵だけで接続します")
            } else {
                format!("{why}. connecting with the key alone")
            });
        }
    }

    fn shell_with_secret(&mut self, got: Result<String, PasswordCmdError>, label: String, at: Option<ShellId>) {
        let ja = self.lang == Lang::Ja;
        self.message = Some(match got {
            Ok(secret) => {
                self.pending_auth = Some(PendingAuth { secret, deadline: Instant::now() + AUTH_WINDOW, at });
                if ja {
                    format!("→ {label}（パスワードの入力を求められたら送信します）")
                } else {
                    format!("→ {label} (sending password on prompt)")
                }
            }
            // `ssh` は始まっているため、利用者がシェルでパスワードを入力できる。
            Err(e) if ja => format!("✖ {}。{label} のパスワードは、シェルで入力してください", e.text(ja)),
            Err(e) => format!("✖ {}. type the password for {label} in the shell", e.text(ja)),
        });
    }
}
