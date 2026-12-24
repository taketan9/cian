//! SSH と SFTP / SCP の操作を `App` に足す。設定のホストの検索と選択、転送の開始、シェルの接続である。
//! パスワードの入力を求められたかの監視も行う。
use super::*;
use crate::secret_wait::SecretGoal;

/// サーバー側の変更1件。[`App::remote_mut_spawn`] が別スレッドで実行する。
pub(crate) enum RemoteMut {
    Mkdir(String),
    Touch(String),
    Rename { from: String, to: String },
    Remove { path: String, is_dir: bool },
}

/// ホスト鍵の記録の置き場所を、設定の場所から作る。端末版のすべての接続が使う。
fn host_key_store() -> cian_scp::HostKeyStore {
    cian_scp::HostKeyStore(cian_lua::host_key_files())
}

/// ホスト鍵の確認のために止めた接続である。利用者が認めた場合に、同じ一覧をもう一度取得する。
#[derive(Debug, Clone)]
pub(crate) enum HostKeyRetry {
    /// リモートペインの一覧である。
    Pane { side: FocusedPane, path: String },
    /// 転送先を選ぶ画面の一覧である。
    Browser { path: String },
}

impl App {
    /// 選択画面の絞り込みに一致するホストを `(番号, ホスト)` で返す。
    pub(crate) fn ssh_matches(&self, filter: &str) -> Vec<(usize, &cian_lua::SshHost)> {
        let needle = filter.to_lowercase();
        self.config
            .ssh_hosts
            .iter()
            .enumerate()
            .filter(|(_, h)| {
                needle.is_empty()
                    || h.name.to_lowercase().contains(&needle)
                    || h.host.to_lowercase().contains(&needle)
            })
            .collect()
    }

    pub(crate) fn start_ssh(&mut self) {
        // 設定にホストが無い場合は、サーバーを手で入力する画面へ進む。
        if self.config.ssh_hosts.is_empty() {
            self.start_manual_ssh();
            return;
        }
        self.open_popup(Popup::SshHosts { cursor: 0, filter: String::new() });
    }

    /// SFTP の転送を始める。手元の側を [`App::scp_dir`] に記録し、SSH のホストとユーザーの選択画面を使う。
    /// `ssh_pick` は、`scp_dir` に値があれば選択の後に転送の処理へ進む。
    pub(crate) fn start_scp(&mut self, dir: ScpDir) {
        // シェルから呼ばれた場合は、最後に使ったファイルのペインを対象にする。
        let pane = self.effective_file_pane();
        let (locals, local_dir) = match dir {
            ScpDir::Upload => {
                // フォルダも送る対象に含める。ファイルだけに絞ると、フォルダを選んだ利用者に「選んでください」と通知してしまう。
                let files: Vec<PathBuf> = pane.target_paths();
                if files.is_empty() {
                    self.message = Some(tr(self.lang, "select something to upload", "アップロードするものを選んでください").into());
                    return;
                }
                (files, PathBuf::new())
            }
            ScpDir::Download | ScpDir::BrowsePane => (Vec::new(), pane.cwd.clone()),
        };
        self.scp_dir = Some((dir, locals, local_dir));
        // 設定にホストが無い場合は、サーバーを手で入力してもらう。
        if self.config.ssh_hosts.is_empty() {
            self.start_manual_ssh();
            return;
        }
        // シェルが設定済みのホストに接続中で、認証の情報もあれば、選択画面を出さずに接続先のサーバーを使う。
        if self.focused == FocusedPane::Shell {
            if let Some((idx, user)) = self.connected_shell_host() {
                self.scp_after_pick(idx, &user);
                return;
            }
        }
        self.open_popup(Popup::SshHosts { cursor: 0, filter: String::new() });
    }

    /// 選択中のシェルのペインの接続先を、設定のホストの番号とユーザー名で返す。シェルの題名の `user@host` から判定する。
    /// パスワードか鍵を設定に持つユーザーだけを対象にする。
    fn connected_shell_host(&self) -> Option<(usize, String)> {
        let title = self.shell.active_title()?;
        let user = title.split('@').next()?.trim();
        if user.is_empty() {
            return None;
        }
        let host = host_from_title(&title)?;
        let idx = self.config.ssh_hosts.iter().position(|h| {
            (h.host == host || h.name == host)
                && h.users.iter().any(|u| u.name == user && u.has_secret())
        })?;
        Some((idx, user.to_string()))
    }

    /// 転送で選んだホストとユーザーから接続の情報を作り、サーバー側の場所を選ぶ処理へ進む。
    pub(crate) fn scp_after_pick(&mut self, host_idx: usize, user: &str) {
        let Some(h) = self.config.ssh_hosts.get(host_idx) else { return };
        let Some(u) = h.users.iter().find(|u| u.name == user) else { return };
        if u.password.is_none() && u.password_cmd.is_none() && u.key_path().is_none() {
            // 2つの事柄をダッシュでつながず、2文に分ける（`tr()` の doc コメントの決まり）。
            self.message = Some(if self.lang == Lang::Ja {
                format!(
                    "{}@{} のパスワードも鍵も設定されていません。転送するには init.lua に設定してください",
                    u.name, h.name
                )
            } else {
                format!(
                    "no password or key set for {}@{}. a transfer needs one in init.lua",
                    u.name, h.name
                )
            });
            // 準備中の転送を取り消す。取り消さないと、次の `:ssh` が転送として扱われる。
            self.scp_dir = None;
            return;
        }
        // 鍵があればパスワードが無くても転送できる。`cian_scp::connect` は鍵を先に試すためである。
        // 空の文字列は、鍵が通らない場合に使うパスワードが無いことを表す。
        let target = cian_scp::Target {
            host: h.host.clone(),
            port: h.port.unwrap_or(22),
            user: u.name.clone(),
            password: u.password.clone().unwrap_or_default(),
            key: u.key_path(),
            key_pass: u.key_pass.clone(),
            host_keys: host_key_store(),
        };
        let label = format!("{}@{}", u.name, h.name);
        if let (None, Some(cmd)) = (&u.password, u.password_cmd.clone()) {
            let Some(dir) = self.scp_dir.take() else { return };
            let goal = SecretGoal::Scp { target: Box::new(target), dir, from: self.focused };
            self.wait_for_secret(cmd, label, goal);
            return;
        }
        self.scp_dispatch(target, label);
    }

    /// 接続先が決まった転送を始める。設定のホストと、手で入力した接続先の両方が使う。
    /// [`App::start_scp`] が記録した `scp_dir`（手元の側と向き）を取り出して使う。
    pub(crate) fn scp_dispatch(&mut self, target: cian_scp::Target, label: String) {
        let Some((dir, locals, _local_dir)) = self.scp_dir.take() else { return };
        match dir {
            ScpDir::Upload => {
                // 送る先のフォルダを、サーバーの一覧から選んでもらう。送る手元のファイルは `scp_pending` に置く。
                self.scp_pending = Some(ScpPending { target: target.clone(), label: label.clone(), locals });
                self.scp_target = Some((target, label.clone()));
                self.open_remote_browser(label, ".", BrowsePurpose::Upload);
            }
            ScpDir::Download => {
                // サーバーの一覧でファイルをマークしてもらい、続けて手元の保存先を選んでもらう。
                self.scp_target = Some((target, label.clone()));
                self.open_remote_browser(label, ".", BrowsePurpose::Download);
            }
            ScpDir::BrowsePane => {
                self.open_remote_pane(target, label);
            }
        }
    }

    /// 接続先を手で入力する画面を開く。サーバーとユーザー、パスワードの順に訊く。
    /// `for_scp` は転送の途中かを持ち、最後に転送を始めるかシェルで接続するかを決める。
    pub(crate) fn start_manual_ssh(&mut self) {
        let for_scp = self.scp_dir.is_some();
        self.open_popup(text_input(
            tr(self.lang, "manual connection: server", "接続先を入力：サーバー"),
            tr(self.lang, "user@host  (e.g. root@10.0.1.5, or deploy@web1:2222):", "user@host  (例: root@10.0.1.5、deploy@web1:2222):"),
            String::new(),
            InputKind::ManualSshTarget { for_scp },
        ));
    }

    /// 手入力の2段目として、`user@host:port` のパスワードを訊く。
    pub(crate) fn manual_ssh_password(&mut self, user: String, host: String, port: u16, for_scp: bool) {
        self.open_popup(text_input(
            tr(self.lang, "manual connection: password", "接続先を入力：パスワード"),
            trf!(self.lang, "password for {user}@{host} (blank = none):", "{user}@{host} のパスワード (空欄 = なし):"),
            String::new(),
            InputKind::ManualSshPass { user, host, port, for_scp },
        ));
    }

    /// 手入力の最後の段として、転送を始めるかシェルで接続する。
    /// シェルの場合は `ssh …` を入力し、パスワードを求められたら送る。
    pub(crate) fn manual_ssh_finish(&mut self, user: String, host: String, port: u16, password: String, for_scp: bool) {
        let label = format!("{user}@{host}");
        if for_scp {
            if password.is_empty() {
                self.message = Some(tr(self.lang, "a transfer needs a password", "転送にはパスワードが必要です").into());
                self.scp_dir = None;
                return;
            }
            // 手入力の接続では鍵を使わない。鍵の場所は `init.lua` に書く。
            let target = cian_scp::Target {
                host,
                port,
                user,
                password,
                key: None,
                key_pass: None,
                host_keys: host_key_store(),
            };
            self.scp_dispatch(target, label);
            return;
        }
        // シェルで接続する。コマンドを入力し、パスワードは `pending_auth` の監視が求められたときに送る。
        let mut cmd = format!("ssh {user}@{host}");
        if port != 22 {
            cmd.push_str(&format!(" -p {port}"));
        }
        self.popup = Popup::None;
        self.run_in_shell(cmd);
        if password.is_empty() {
            self.message = Some(format!("→ {label}"));
        } else {
            self.pending_auth = Some(PendingAuth { secret: password, deadline: Instant::now() + AUTH_WINDOW, at: None });
            self.message = Some(if self.lang == Lang::Ja {
                format!("→ {label}（パスワードの入力を求められたら送信します）")
            } else {
                format!("→ {label} (sending password on prompt)")
            });
        }
    }

    /// サーバーのファイル一覧を `cwd` で開き、一覧の取得を始める。
    pub(crate) fn open_remote_browser(&mut self, label: String, cwd: &str, purpose: BrowsePurpose) {
        self.open_popup(Popup::RemoteBrowser {
            label,
            cwd: cwd.to_string(),
            entries: Vec::new(),
            cursor: 0,
            scroll: 0,
            marked: std::collections::BTreeSet::new(),
            loading: true,
            purpose,
        });
        self.remote_ls_spawn(cwd.to_string());
    }

    /// サーバーのディレクトリ `path` の一覧を別スレッドで取得する。結果は [`App::poll_remote_ls`] が受け取る。
    fn remote_ls_spawn(&mut self, path: String) {
        let Some((target, _)) = self.scp_target.clone() else { return };
        let asked = path.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            // `list_dir` は `path` の絶対パスも返す。一覧の場所を絶対パスで持つと、親をたどって "/" まで上がれる。
            let _ = tx.send(cian_scp::list_dir(&target, &path));
        });
        self.remote_ls = Some((asked, rx));
    }

    /// 取得できたサーバーの一覧を画面に入れる。変化があった場合は true を返し、呼び出し元が描き直す。
    pub(crate) fn poll_remote_ls(&mut self) -> bool {
        let Some((asked, rx)) = &self.remote_ls else { return false };
        let asked = asked.clone();
        match rx.try_recv() {
            Ok(result) => {
                self.remote_ls = None;
                match result {
                    Ok((cwd_new, mut entries)) => {
                        // ファイルのペインと同じく、1つ上へ戻る ".." の行を足す。最上位では上が無いため足さない。
                        if cwd_new != "/" {
                            entries.insert(0, cian_scp::RemoteEntry { name: "..".into(), is_dir: true, size: 0, link: false });
                        }
                        if let Popup::RemoteBrowser { cwd, entries: es, cursor, scroll, loading, marked, .. } =
                            &mut self.popup
                        {
                            *cwd = cwd_new;
                            *es = entries;
                            *cursor = 0;
                            *scroll = 0;
                            *loading = false;
                            marked.clear();
                        }
                    }
                    Err(e) => {
                        if self.ask_about_host_key(&e, HostKeyRetry::Browser { path: asked }) {
                            return true;
                        }
                        self.popup = Popup::None;
                        self.scp_target = None;
                        self.message = Some(if self.lang == Lang::Ja {
                            format!("接続先の一覧を取得できません: {}", e)
                        } else {
                            format!("remote listing failed: {}", e)
                        });
                    }
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.remote_ls = None;
                true
            }
        }
    }

    /// `e` がホスト鍵の変更なら、確認のダイアログを開いて true を返す。認証の情報はまだ送っていない。
    fn ask_about_host_key(&mut self, e: &anyhow::Error, retry: HostKeyRetry) -> bool {
        let Some(changed) = cian_scp::host_key_changed(e) else { return false };
        let changed = Box::new(changed.clone());
        // 転送先を選ぶ画面は、確認の間だけ閉じる。接続する場合に、同じ画面を開き直すためである。
        let browser = match std::mem::replace(&mut self.popup, Popup::None) {
            p @ Popup::RemoteBrowser { .. } => Some(Box::new(p)),
            other => {
                self.popup = other;
                None
            }
        };
        self.open_popup(Popup::ConfirmHostKey { changed, retry, browser });
        true
    }

    /// ホスト鍵の確認に答える。`accept` が真なら、記録を新しい鍵に置き換えて、止めた接続をやり直す。
    pub(crate) fn answer_host_key(&mut self, accept: bool) {
        let Popup::ConfirmHostKey { changed, retry, browser } =
            std::mem::replace(&mut self.popup, Popup::None)
        else {
            return;
        };
        let target = match &retry {
            HostKeyRetry::Pane { side, .. } => self.remote_targets[Self::side_idx(*side)].as_ref().map(|(t, _)| t),
            HostKeyRetry::Browser { .. } => self.scp_target.as_ref().map(|(t, _)| t),
        };
        let refused = if !accept {
            Some(tr(self.lang, "not connected. the host key has changed", "接続していません。ホスト鍵が記録と違います").to_string())
        } else {
            target.and_then(|t| t.host_keys.accept(&changed).err()).map(|e| format!("✖ {e:#}"))
        };
        if let Some(why) = refused {
            if matches!(retry, HostKeyRetry::Browser { .. }) {
                self.scp_target = None;
            }
            self.message = Some(why);
            return;
        }
        match retry {
            HostKeyRetry::Pane { side, path } => self.remote_pane_ls_spawn(side, path),
            HostKeyRetry::Browser { path } => {
                if let Some(p) = browser {
                    self.popup = *p;
                }
                self.remote_ls_spawn(path);
            }
        }
    }

    /// カーソルの行を開く。ディレクトリは中へ入り、ファイルはダウンロードのマークを切り替えて次の行へ進む。
    pub(crate) fn remote_browser_enter(&mut self) {
        let (dir_to, is_dir_name) = {
            let Popup::RemoteBrowser { cwd, entries, cursor, purpose, .. } = &self.popup else { return };
            let Some(e) = entries.get(*cursor) else { return };
            if e.is_dir && e.name == ".." {
                // ".." の行では親へ上がる（`cwd` は絶対パスである）。
                (Some(parent_remote(cwd)), None)
            } else if e.is_dir {
                (Some(join_remote(cwd, &e.name)), None)
            } else if *purpose == BrowsePurpose::Upload {
                // アップロードではフォルダだけを選ぶため、ファイルの上では何もしない。
                (None, None)
            } else {
                (None, Some(e.name.clone()))
            }
        };
        if let Some(path) = dir_to {
            if let Popup::RemoteBrowser { loading, .. } = &mut self.popup {
                *loading = true;
            }
            self.remote_ls_spawn(path);
        } else if let Some(name) = is_dir_name {
            if let Popup::RemoteBrowser { marked, cursor, entries, .. } = &mut self.popup {
                if !marked.insert(name.clone()) {
                    marked.remove(&name);
                }
                *cursor = (*cursor + 1).min(entries.len().saturating_sub(1));
            }
        }
    }

    /// サーバーの一覧を、1つ上のディレクトリへ移す。
    pub(crate) fn remote_browser_parent(&mut self) {
        let parent = if let Popup::RemoteBrowser { cwd, .. } = &self.popup {
            parent_remote(cwd)
        } else {
            return;
        };
        if let Popup::RemoteBrowser { loading, .. } = &mut self.popup {
            *loading = true;
        }
        self.remote_ls_spawn(parent);
    }

    /// カーソルのファイルのマークを切り替える。ディレクトリにはマークを付けられない。
    pub(crate) fn remote_browser_mark(&mut self) {
        if let Popup::RemoteBrowser { entries, cursor, marked, .. } = &mut self.popup {
            if let Some(e) = entries.get(*cursor) {
                if !e.is_dir && !marked.insert(e.name.clone()) {
                    marked.remove(&e.name);
                }
            }
            *cursor = (*cursor + 1).min(entries.len().saturating_sub(1));
        }
    }

    // リモートペイン（SFTP でサーバーの中を表示し続けるペイン）の処理である。

    /// リモートペインを開く側を返す。シェルにフォーカスがある場合は、最後に使ったファイルのペインの側にする。
    fn remote_side(&self) -> FocusedPane {
        match self.focused {
            FocusedPane::Left | FocusedPane::Right => self.focused,
            _ => self.last_file_pane,
        }
    }

    fn side_idx(side: FocusedPane) -> usize {
        usize::from(matches!(side, FocusedPane::Right))
    }

    fn side_tabs_mut(&mut self, side: FocusedPane) -> &mut PaneTabs {
        if matches!(side, FocusedPane::Right) { &mut self.right } else { &mut self.left }
    }

    /// `target` をリモートペインとして開く。ログインしたディレクトリから始め、手元のペインと同じ操作で見られる。
    pub(crate) fn open_remote_pane(&mut self, target: cian_scp::Target, label: String) {
        let side = self.remote_side();
        self.remote_targets[Self::side_idx(side)] = Some((target, label.clone()));
        self.focus(side);
        self.message = Some(if self.lang == Lang::Ja {
            format!("⇅ {label} へ接続しています…")
        } else {
            format!("⇅ connecting to {label} …")
        });
        self.remote_pane_ls_spawn(side, ".".to_string());
    }

    /// `side` のリモートペインのために、`path` の一覧を別スレッドで取得する。
    /// 結果は [`App::poll_remote_pane_ls`] が受け取る。
    pub(crate) fn remote_pane_ls_spawn(&mut self, side: FocusedPane, path: String) {
        let Some((target, _)) = self.remote_targets[Self::side_idx(side)].clone() else { return };
        let asked = path.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(cian_scp::list_dir(&target, &path));
        });
        self.remote_pane_ls = Some((side, asked, rx));
    }

    /// 取得できた一覧をリモートペインに入れる。描き直しが要る場合は true を返す。
    pub(crate) fn poll_remote_pane_ls(&mut self) -> bool {
        let Some((side, asked, rx)) = &self.remote_pane_ls else { return false };
        let (side, asked) = (*side, asked.clone());
        match rx.try_recv() {
            Ok(result) => {
                self.remote_pane_ls = None;
                match result {
                    Ok((cwd, remotes)) => {
                        let label = self.remote_targets[Self::side_idx(side)]
                            .as_ref()
                            .map(|(_, l)| l.clone())
                            .unwrap_or_default();
                        // 先頭に ".." の行を置き（最上位を除く）、続けて一覧を入れる。各行はサーバー側の絶対パスを持つ。
                        let mut entries = Vec::with_capacity(remotes.len() + 1);
                        if cwd != "/" {
                            entries.push(cian_core::Entry::remote("..", parent_remote(&cwd), true, 0, true));
                        }
                        for e in remotes {
                            let full = join_remote(&cwd, &e.name);
                            entries.push(cian_core::Entry::remote(e.name, full, e.is_dir, e.size, false));
                        }
                        self.side_tabs_mut(side).active_mut().enter_remote(label, cwd, entries);
                        self.message = Some(tr(
                            self.lang,
                            "remote pane. Enter/l open, - up, c copy, m move, A/a/r/d write, Esc close",
                            "リモートペイン。Enter/l 開く、- 上へ、c コピー、m 移動、A/a/r/d 書き込み、Esc 閉じる",
                        ).into());
                    }
                    Err(e) => {
                        if self.ask_about_host_key(&e, HostKeyRetry::Pane { side, path: asked }) {
                            return true;
                        }
                        let e = e.to_string();
                        // 一覧を取得できなくても接続先は残す。接続先を消すと、ペインは表示されたまま全部のキーに反応しなくなる。
                        let first = e.lines().next().unwrap_or_default().to_string();
                        self.message = Some(format!("✖ {first}"));
                    }
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.remote_pane_ls = None;
                true
            }
        }
    }

    /// カーソルの行を開く。ディレクトリは中へ入り、`..` は上へ戻り、ファイルは一時ファイルに取得して表示する。
    /// 手元のペインの Enter と同じ動きにし、マウスを使わなくてもファイルを開けるようにする。
    pub(crate) fn remote_pane_enter(&mut self) {
        let side = self.remote_side();
        let path = {
            let Some(pane) = self.active_pane() else { return };
            let Some((_, cwd)) = pane.remote_view() else { return };
            let cwd = cwd.to_string();
            let Some(e) = pane.selected() else { return };
            if e.is_parent {
                parent_remote(&cwd)
            } else if e.is_dir {
                // `path` には、一覧の取得のときに作ったサーバー側の絶対パスが入っている。
                e.path.to_string_lossy().into_owned()
            } else {
                self.look_inside();
                return;
            }
        };
        self.message = Some(format!("⇅ {path} …"));
        self.remote_pane_ls_spawn(side, path);
    }

    /// リモートペインを、1つ上のディレクトリへ移す。
    pub(crate) fn remote_pane_parent(&mut self) {
        let side = self.remote_side();
        let Some(cwd) = self.active_pane().and_then(|p| p.remote_view()).map(|(_, c)| c.to_string())
        else {
            return;
        };
        self.remote_pane_ls_spawn(side, parent_remote(&cwd));
    }

    /// 指定した側で表示中のペインを返す（参照のみ）。
    pub(crate) fn side_pane(&self, side: FocusedPane) -> &Pane {
        if matches!(side, FocusedPane::Right) { self.right.active_ref() } else { self.left.active_ref() }
    }

    /// 指定した側で表示中のペインを、変更できる形で返す。
    pub(crate) fn side_pane_mut(&mut self, side: FocusedPane) -> &mut Pane {
        if matches!(side, FocusedPane::Right) { self.right.active_mut() } else { self.left.active_mut() }
    }

    /// `side` がリモートペインの場合に、表示中のサーバー側の絶対パスを返す。
    fn remote_cwd(&self, side: FocusedPane) -> Option<String> {
        self.side_pane(side).remote_view().map(|(_, p)| p.to_string())
    }

    /// リモートペインの `A`：新しいディレクトリの名前を訊く。手元のペインと同じキーを使う。
    pub(crate) fn remote_pane_mkdir(&mut self) {
        let side = self.focused;
        if self.remote_cwd(side).is_none() {
            return;
        }
        self.open_popup(text_input(
            tr(self.lang, "New remote folder", "リモート: 新規ディレクトリ"),
            tr(self.lang, "name:", "名前:"),
            String::new(),
            InputKind::RemoteMkdir { side },
        ));
    }

    /// リモートペインの `a`：新しい空のファイルの名前を訊く。
    pub(crate) fn remote_pane_touch(&mut self) {
        let side = self.focused;
        if self.remote_cwd(side).is_none() {
            return;
        }
        self.open_popup(text_input(
            tr(self.lang, "New remote file", "リモート: 新規ファイル"),
            tr(self.lang, "name:", "名前:"),
            String::new(),
            InputKind::RemoteTouch { side },
        ));
    }

    /// リモートペインの `r`：カーソルの項目の新しい名前を訊く。
    pub(crate) fn remote_pane_rename(&mut self) {
        let side = self.focused;
        let Some(e) = self.active_pane().and_then(|p| p.selected()) else { return };
        if e.is_parent {
            return;
        }
        let from = e.path.to_string_lossy().into_owned();
        let name = e.name.clone();
        self.open_popup(text_input(
            tr(self.lang, "Rename remote", "リモート: リネーム"),
            tr(self.lang, "new name:", "新しい名前:"),
            name,
            InputKind::RemoteRename { side, from },
        ));
    }

    /// リモートペインの `d`：確認を取ってから、カーソルの項目を削除する。
    pub(crate) fn remote_pane_delete(&mut self) {
        let side = self.focused;
        let Some(e) = self.active_pane().and_then(|p| p.selected()) else { return };
        if e.is_parent {
            return;
        }
        self.open_popup(Popup::ConfirmRemoteDelete {
            side,
            path: e.path.to_string_lossy().into_owned(),
            name: e.name.clone(),
            is_dir: e.is_dir,
        });
    }

    /// 確認が取れたサーバー側の削除を、別スレッドで実行する。
    pub(crate) fn confirm_remote_delete(&mut self) {
        if let Popup::ConfirmRemoteDelete { side, path, is_dir, .. } =
            std::mem::replace(&mut self.popup, Popup::None)
        {
            self.remote_mut_spawn(side, RemoteMut::Remove { path, is_dir });
        }
    }

    /// サーバー側の変更を別スレッドで実行する。[`App::poll_remote_mut`] が結果を受け取り、一覧を取り直す。
    pub(crate) fn remote_mut_spawn(&mut self, side: FocusedPane, op: RemoteMut) {
        let Some((target, _)) = self.remote_targets[Self::side_idx(side)].clone() else { return };
        let lang = self.lang;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let said = |en, ja| move |_| tr(lang, en, ja);
            let res: Result<&str, String> = match op {
                RemoteMut::Mkdir(p) => cian_scp::make_dir(&target, &p).map(said("created folder", "ディレクトリを作成しました")).map_err(|e| e.to_string()),
                RemoteMut::Touch(p) => cian_scp::make_file(&target, &p).map(said("created file", "ファイルを作成しました")).map_err(|e| e.to_string()),
                RemoteMut::Rename { from, to } => cian_scp::rename(&target, &from, &to).map(said("renamed", "リネームしました")).map_err(|e| e.to_string()),
                RemoteMut::Remove { path, is_dir } => cian_scp::remove(&target, &path, is_dir).map(said("deleted", "削除しました")).map_err(|e| e.to_string()),
            };
            let _ = tx.send(res.map(str::to_string));
        });
        self.remote_mut = Some((side, rx));
        self.message = Some(tr(self.lang, "remote: working…", "リモート: 実行中…").into());
    }

    /// サーバー側の変更の結果を受け取り、ペインの一覧を取り直す。描き直しが要る場合は true を返す。
    pub(crate) fn poll_remote_mut(&mut self) -> bool {
        let Some((side, rx)) = &self.remote_mut else { return false };
        let side = *side;
        match rx.try_recv() {
            Ok(res) => {
                self.remote_mut = None;
                match res {
                    Ok(what) => {
                        self.message = Some(if self.lang == Lang::Ja {
                            format!("接続先: {what}")
                        } else {
                            format!("remote: {what}")
                        });
                        if let Some(cwd) = self.remote_cwd(side) {
                            self.remote_pane_ls_spawn(side, cwd);
                        }
                    }
                    Err(e) => {
                        self.message = Some(if self.lang == Lang::Ja {
                            format!("接続先での操作に失敗しました: {e}")
                        } else {
                            format!("remote failed: {e}")
                        })
                    }
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.remote_mut = None;
                true
            }
        }
    }

    /// ホストをまたぐ移動の計画を作り、確認のダイアログを開く。移動はコピーした後に元を削除する。
    fn ask_remote_move(&mut self, active: FocusedPane, opp: FocusedPane, o_remote: bool) {
        let files: Vec<String> = self
            .side_pane(active)
            .target_paths()
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        if files.is_empty() {
            self.message = Some(tr(self.lang, "nothing to move", "移動する対象がありません").into());
            return;
        }
        let dst_dir = if o_remote {
            self.side_pane(opp).remote_view().map(|(_, p)| p.to_string())
        } else {
            Some(self.side_pane(opp).cwd.display().to_string())
        };
        let Some(dst_dir) = dst_dir else { return };
        let src_target = self.remote_targets[Self::side_idx(active)].clone();
        let dst_target = self.remote_targets[Self::side_idx(opp)].clone();
        let from = src_target.as_ref().map(|(_, l)| l.clone()).unwrap_or_else(|| "local".into());
        let to = dst_target.as_ref().map(|(_, l)| l.clone()).unwrap_or_else(|| "local".into());
        self.open_popup(Popup::ConfirmRemoteMove {
            plan: RemoteMovePlan {
                files,
                src_target: src_target.map(|(t, _)| t),
                dst_target: dst_target.map(|(t, _)| t),
                dst_dir,
            },
            from,
            to,
        });
    }

    /// コピーか移動の片側がリモートペインの場合に、SFTP の転送として実行して true を返す。
    /// 両側が手元の場合は false を返す。移動は確認を取り、サーバー間のコピーは手元を経由する。
    pub(crate) fn try_remote_pane_transfer(&mut self, is_move: bool) -> bool {
        let active = self.remote_side();
        let opp = if matches!(active, FocusedPane::Right) { FocusedPane::Left } else { FocusedPane::Right };
        let a_remote = self.side_pane(active).is_remote();
        let o_remote = self.side_pane(opp).is_remote();
        if !a_remote && !o_remote {
            return false; // 両側が手元の場合は通常のコピーに任せる
        }
        if is_move {
            self.ask_remote_move(active, opp, o_remote);
            return true;
        }
        if a_remote && !o_remote {
            // ダウンロード：リモートペインの対象を、手元のペインのフォルダに保存する。
            let files: Vec<String> =
                self.side_pane(active).target_paths().iter().map(|p| p.to_string_lossy().into_owned()).collect();
            if files.is_empty() {
                self.message = Some(tr(self.lang, "nothing to copy", "コピーする対象がありません").into());
                return true;
            }
            let local_dir = self.side_pane(opp).cwd.clone();
            if let Some((target, label)) = self.remote_targets[Self::side_idx(active)].clone() {
                self.scp_target = Some((target, label));
                self.start_remote_download(files, local_dir, None);
            }
            return true;
        }
        if !a_remote && o_remote {
            // アップロード：手元のペインの対象を、リモートペインのディレクトリに送る。
            let locals: Vec<PathBuf> = self.side_pane(active).target_paths();
            if locals.is_empty() {
                self.message = Some(tr(self.lang, "select something to upload", "アップロードするものを選んでください").into());
                return true;
            }
            let rcwd = self.side_pane(opp).remote_view().map(|(_, p)| p.to_string());
            if let (Some(rcwd), Some((target, label))) =
                (rcwd, self.remote_targets[Self::side_idx(opp)].clone())
            {
                self.scp_pending = Some(ScpPending { target, label, locals });
                self.run_scp_upload(rcwd);
                // 送信が終わったら一覧を取り直し、送ったファイルを表示する。
                self.remote_refresh = Some(opp);
            }
            return true;
        }
        // 両側がサーバーの場合は、手元のパソコンを経由してコピーする。SFTP にはサーバー間で直接送る機能が無い。
        // 社内のネットワークでは、サーバー同士が直接つながらない場合も多い。
        let files: Vec<String> = self
            .side_pane(active)
            .target_paths()
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        if files.is_empty() {
            self.message = Some(tr(self.lang, "nothing to copy", "コピーする対象がありません").into());
            return true;
        }
        let dst_dir = self.side_pane(opp).remote_view().map(|(_, p)| p.to_string());
        let src = self.remote_targets[Self::side_idx(active)].clone();
        let dst = self.remote_targets[Self::side_idx(opp)].clone();
        if let (Some(dst_dir), Some((s_target, _)), Some((d_target, d_label))) = (dst_dir, src, dst) {
            self.message = Some(format!(
                "{} → {} …",
                tr(self.lang, "copying via this machine", "このパソコンを経由してコピー"),
                d_label
            ));
            // コピーが終わったら、送った先の一覧を取り直す。
            self.remote_refresh = Some(opp);
            self.start_remote_to_remote(files, s_target, d_target, dst_dir);
        }
        true
    }

    /// サーバー間でファイルをコピーする。1件ずつ手元の一時ファイルに取得し、送った後に一時ファイルを削除する。
    /// 進み具合と終わりの通知を出し、途中で中止できるように、ファイル操作の別スレッドで実行する。
    pub(crate) fn start_remote_to_remote(
        &mut self,
        files: Vec<String>,
        src: cian_scp::Target,
        dst: cian_scp::Target,
        dst_dir: String,
    ) {
        let limit = self.transfer_limit;
        let lang = self.lang;
        self.start_op("copying", move |ctl| {
            let mut report = OpReport::default();
            let cancel = ctl.cancel;
            let total = files.len();
            let tmp_dir = std::env::temp_dir().join("cian-relay");
            let _ = std::fs::create_dir_all(&tmp_dir);
            for (i, remote) in files.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let fname = remote.rsplit('/').next().unwrap_or("file").to_string();
                let tmp = tmp_dir.join(&fname);
                // 1段目：送り元から手元の一時ファイルに取得する。
                let dl = {
                    let cur = format!("↓ {fname}");
                    let mut fwd = |done: u64, tot: u64| {
                        (ctl.on_progress)(&cian_core::progress::Progress {
                            bytes_done: done,
                            bytes_total: tot,
                            files_done: i,
                            files_total: total,
                            current: cur.clone(),
                        });
                    };
                    let mut sctl = cian_scp::Ctl { cancel, on_progress: &mut fwd, limit_bps: limit };
                    cian_scp::download(&src, remote, &tmp, &mut sctl)
                };
                if let Err(e) = dl {
                    report.note_error(trf!(lang, "{fname}: download: {e}", "{fname}: ダウンロードに失敗しました: {e}"));
                    let _ = std::fs::remove_file(&tmp);
                    continue;
                }
                // 2段目：手元の一時ファイルを、送り先のディレクトリへ送る。
                let dst_path = join_remote(&dst_dir, &fname);
                let up = {
                    let cur = format!("↑ {fname}");
                    let mut fwd = |done: u64, tot: u64| {
                        (ctl.on_progress)(&cian_core::progress::Progress {
                            bytes_done: done,
                            bytes_total: tot,
                            files_done: i,
                            files_total: total,
                            current: cur.clone(),
                        });
                    };
                    let mut sctl = cian_scp::Ctl { cancel, on_progress: &mut fwd, limit_bps: limit };
                    cian_scp::upload(&dst, &tmp, &dst_path, None, &mut sctl)
                };
                match up {
                    Ok(_) => report.ok += 1,
                    Err(e) => report.note_error(trf!(lang, "{fname}: upload: {e}", "{fname}: アップロードに失敗しました: {e}")),
                }
                let _ = std::fs::remove_file(&tmp);
            }
            let _ = std::fs::remove_dir_all(&tmp_dir);
            report.note = Some(tr(lang, "relayed via this machine", "この PC を経由して転送").to_string());
            report
        });
    }

    /// 確認が取れたホスト間の移動を実行する。1件ずつコピーし、成功したものだけ元を削除する。
    /// 別スレッドで動き、終わるとリモートペインの一覧を取り直す。
    pub(crate) fn confirm_remote_move(&mut self) {
        let Popup::ConfirmRemoteMove { plan, .. } =
            std::mem::replace(&mut self.popup, Popup::None)
        else {
            return;
        };
        // 元がサーバーの場合は減った側、手元の場合は送り先の側の一覧を取り直す。
        self.remote_refresh = Some(if plan.src_target.is_some() {
            self.remote_side()
        } else if matches!(self.focused, FocusedPane::Right) {
            FocusedPane::Left
        } else {
            FocusedPane::Right
        });
        let RemoteMovePlan { files, src_target, dst_target, dst_dir } = plan;
        let limit = self.transfer_limit;
        let lang = self.lang;
        self.start_op("moving", move |ctl| {
            let mut report = OpReport::default();
            let cancel = ctl.cancel;
            let total = files.len();
            let tmp_dir = std::env::temp_dir().join("cian-relay");
            let _ = std::fs::create_dir_all(&tmp_dir);
            for (i, src) in files.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let fname = src.trim_end_matches('/').rsplit(['/', '\\']).next().unwrap_or("file").to_string();
                // 送る向きに合わせてファイルを転送する。
                let moved: Result<(), String> = match (&src_target, &dst_target) {
                    (Some(s), Some(d)) => {
                        // サーバーからサーバー：手元の一時ファイルを経由する。
                        let tmp = tmp_dir.join(&fname);
                        let dl = {
                            let mut fwd = |done: u64, tot: u64| {
                                (ctl.on_progress)(&cian_core::progress::Progress { bytes_done: done, bytes_total: tot, files_done: i, files_total: total, current: format!("↓ {fname}") });
                            };
                            let mut sctl = cian_scp::Ctl { cancel, on_progress: &mut fwd, limit_bps: limit };
                            cian_scp::download(s, src, &tmp, &mut sctl)
                        };
                        let r = dl.map_err(|e| trf!(lang, "download: {e}", "ダウンロードに失敗しました: {e}")).and_then(|_| {
                            let dst_path = join_remote(&dst_dir, &fname);
                            let mut fwd = |done: u64, tot: u64| {
                                (ctl.on_progress)(&cian_core::progress::Progress { bytes_done: done, bytes_total: tot, files_done: i, files_total: total, current: format!("↑ {fname}") });
                            };
                            let mut sctl = cian_scp::Ctl { cancel, on_progress: &mut fwd, limit_bps: limit };
                            cian_scp::upload(d, &tmp, &dst_path, None, &mut sctl).map(|_| ()).map_err(|e| trf!(lang, "upload: {e}", "アップロードに失敗しました: {e}"))
                        });
                        let _ = std::fs::remove_file(&tmp);
                        r
                    }
                    (Some(s), None) => {
                        // サーバーから手元：手元のフォルダに取得する。
                        let dst = std::path::Path::new(&dst_dir).join(&fname);
                        let mut fwd = |done: u64, tot: u64| {
                            (ctl.on_progress)(&cian_core::progress::Progress { bytes_done: done, bytes_total: tot, files_done: i, files_total: total, current: format!("↓ {fname}") });
                        };
                        let mut sctl = cian_scp::Ctl { cancel, on_progress: &mut fwd, limit_bps: limit };
                        cian_scp::download(s, src, &dst, &mut sctl).map(|_| ()).map_err(|e| e.to_string())
                    }
                    (None, Some(d)) => {
                        // 手元からサーバー：サーバーのディレクトリへ送る。
                        let dst_path = join_remote(&dst_dir, &fname);
                        let mut fwd = |done: u64, tot: u64| {
                            (ctl.on_progress)(&cian_core::progress::Progress { bytes_done: done, bytes_total: tot, files_done: i, files_total: total, current: format!("↑ {fname}") });
                        };
                        let mut sctl = cian_scp::Ctl { cancel, on_progress: &mut fwd, limit_bps: limit };
                        cian_scp::upload(d, std::path::Path::new(src), &dst_path, None, &mut sctl).map(|_| ()).map_err(|e| e.to_string())
                    }
                    (None, None) => Err(tr(lang, "both ends local", "送り元と送り先の両方が手元にあります").into()),
                };
                // コピーに成功した場合だけ元を削除する。失敗したまま削除すると、ファイルが失われる。
                match moved {
                    Ok(()) => {
                        let del = match &src_target {
                            Some(s) => cian_scp::remove(s, src, false).map_err(|e| e.to_string()),
                            None => std::fs::remove_file(src).map_err(|e| e.to_string()),
                        };
                        match del {
                            Ok(()) => report.ok += 1,
                            Err(e) => report.note_error(trf!(lang, "{fname}: copied but source not removed: {e}", "{fname}: コピーしましたが、元を削除できません: {e}")),
                        }
                    }
                    Err(e) => report.note_error(format!("{fname}: {e}")),
                }
            }
            let _ = std::fs::remove_dir_all(&tmp_dir);
            report
        });
    }

    /// 比べる2つのうちサーバーにある方を別スレッドで取得し、差分を開く。呼び出し元が続きを行わないように true を返す。
    /// サーバーのディレクトリと、エディタの上限の 8MB を超えるファイルは断る。4MB を超える場合は先に確認する。
    pub(crate) fn start_remote_diff(&mut self, a: &cian_core::Entry, b: &cian_core::Entry) -> bool {
        let sides = [
            (crate::FocusedPane::Left, a),
            (crate::FocusedPane::Right, b),
        ];
        let mut jobs: Vec<(cian_scp::Target, String, std::path::PathBuf)> = Vec::new();
        let mut paths: Vec<std::path::PathBuf> = Vec::new();
        for (side, e) in sides {
            let Some((target, _)) = self.remote_targets[Self::side_idx(side)].clone() else {
                paths.push(e.path.clone());
                continue;
            };
            if e.is_dir {
                self.message = Some(tr(self.lang,
                    "a folder on the server cannot be compared. copy it here first",
                    "サーバのディレクトリは比べられません。先に手元へコピーしてください").into());
                return true;
            }
            if e.len > cian_core::grepedit::MAX_BYTES {
                let mb = cian_core::grepedit::MAX_BYTES / (1024 * 1024);
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
                    format!("{mb}MB を超えるので比べられません")
                } else {
                    format!("larger than {mb} MB. too big to compare")
                });
                return true;
            }
            if e.len > cian_scp::ASK_ABOVE_BYTES && !self.diff_fetch_agreed {
                self.diff_fetch_pending = Some((a.clone(), b.clone()));
                self.open_popup(crate::Popup::ConfirmFetchDiff {
                    name: e.name.clone(),
                    mb: e.len as f64 / 1024.0 / 1024.0,
                });
                return true;
            }
            let dir = std::env::temp_dir().join("cian-compare");
            let _ = std::fs::create_dir_all(&dir);
            let at = dir.join(format!("{}-{}", Self::side_idx(side), e.name));
            jobs.push((target, e.path.to_string_lossy().into_owned(), at.clone()));
            paths.push(at);
        }
        self.diff_fetch_agreed = false;
        let temps: Vec<std::path::PathBuf> = jobs.iter().map(|(_, _, at)| at.clone()).collect();
        let (tx, rx) = std::sync::mpsc::channel();
        let limit = self.transfer_limit;
        std::thread::spawn(move || {
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let mut prog = |_: u64, _: u64| {};
            let mut r = Ok(());
            for (target, remote, at) in jobs {
                let mut ctl = cian_scp::Ctl { cancel: &cancel, on_progress: &mut prog, limit_bps: limit };
                if let Err(e) = cian_scp::download(&target, &remote, &at, &mut ctl) {
                    r = Err(e.to_string());
                    break;
                }
            }
            let _ = tx.send(r);
        });
        self.remote_diff = Some(crate::RemoteDiff {
            rx,
            left: paths[0].clone(),
            right: paths[1].clone(),
            lname: a.name.clone(),
            rname: b.name.clone(),
            temps,
        });
        self.message = Some(tr(self.lang, "fetching to compare…", "比べるために取り寄せています…").into());
        true
    }

    /// 比較するファイルの取得が終わったら、差分を開く。処理の形は `poll_remote_view` と同じである。
    pub(crate) fn poll_remote_diff(&mut self) -> bool {
        let Some(rd) = &self.remote_diff else { return false };
        match rd.rx.try_recv() {
            Ok(result) => {
                let crate::RemoteDiff { left, right, lname, rname, temps, .. } =
                    self.remote_diff.take().unwrap();
                match result {
                    Ok(()) => {
                        self.message = None;
                        self.diff_temps = temps;
                        self.open_diff_paths(&left, &right, &lname, &rname);
                    }
                    Err(e) => {
                        for at in temps {
                            let _ = std::fs::remove_file(at);
                        }
                        self.message = Some(if self.lang == crate::theme::Lang::Ja {
                            format!("取り寄せに失敗しました: {e}")
                        } else {
                            format!("could not fetch it: {e}")
                        });
                    }
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.remote_diff = None;
                true
            }
        }
    }

    /// リモートペインの F3：カーソルのファイルを別スレッドで一時ファイルに取得し、届いたらビューアで開く。
    /// 取得を始めた場合は true を返し、呼び出し元は手元のビューアを開かない。
    pub(crate) fn remote_pane_view(&mut self) -> bool {
        let side = self.remote_side();
        let (remote_path, name) = {
            let Some(e) = self.side_pane(side).selected() else { return false };
            if e.is_dir || e.is_parent {
                return false;
            }
            (e.path.to_string_lossy().into_owned(), e.name.clone())
        };
        let Some((target, _)) = self.remote_targets[Self::side_idx(side)].clone() else { return false };
        // 一時ファイルの名前にはサーバー側のファイル名を使う。同じ名前のファイルを開くと上書きする。
        let base = std::path::Path::new(&name).file_name().map(|s| s.to_os_string()).unwrap_or_default();
        let temp = std::env::temp_dir().join("cian-remote").join(base);
        if let Some(dir) = temp.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // 一時ファイルの取得元を記録する。保存したときに元の場所へ送り返すためである。
        self.remote_edits.insert(temp.clone(), (target.clone(), remote_path.clone()));
        let (tx, rx) = std::sync::mpsc::channel();
        let temp_worker = temp.clone();
        let limit = self.transfer_limit;
        std::thread::spawn(move || {
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let mut prog = |_: u64, _: u64| {};
            let mut ctl = cian_scp::Ctl { cancel: &cancel, on_progress: &mut prog, limit_bps: limit };
            let r = cian_scp::download(&target, &remote_path, &temp_worker, &mut ctl)
                .map(|_| ())
                .map_err(|e| e.to_string());
            let _ = tx.send(r);
        });
        self.remote_view = Some(RemoteView { rx, temp, name: name.clone() });
        self.message = Some(if self.lang == Lang::Ja {
            format!("⇅ {name} を取得しています…")
        } else {
            format!("⇅ fetching {name} …")
        });
        true
    }

    /// 取得が終わったサーバーのファイルをビューアで開く。描き直しが要る場合は true を返す。
    pub(crate) fn poll_remote_view(&mut self) -> bool {
        let Some(rv) = &self.remote_view else { return false };
        match rv.rx.try_recv() {
            Ok(result) => {
                let RemoteView { temp, name, .. } = self.remote_view.take().unwrap();
                match result {
                    Ok(()) => {
                        self.message = None;
                        self.open_viewer_at(&temp, &name, 0);
                    }
                    Err(e) => {
                        self.message = Some(if self.lang == Lang::Ja {
                            format!("接続先のファイルを閲覧できません: {e}")
                        } else {
                            format!("remote view failed: {e}")
                        })
                    }
                }
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.remote_view = None;
                true
            }
        }
    }

    /// `local` がリモートペインから開いた一時ファイルの場合に、取得元へ送り返す。保存の後と外部エディタの終了後に呼ぶ。
    /// 開いているビューアに影響しないように、結果は `remote_mut` で受け取る。
    pub(crate) fn reupload_remote(&mut self, local: &std::path::Path) {
        let Some((target, remote)) = self.remote_edits.get(local).cloned() else { return };
        if self.remote_mut.is_some() {
            return; // サーバー側の操作は同時に1つだけ実行する
        }
        let local = local.to_path_buf();
        let lang = self.lang;
        let (tx, rx) = std::sync::mpsc::channel();
        let limit = self.transfer_limit;
        std::thread::spawn(move || {
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let mut prog = |_: u64, _: u64| {};
            let mut sctl = cian_scp::Ctl { cancel: &cancel, on_progress: &mut prog, limit_bps: limit };
            let r = cian_scp::upload(&target, &local, &remote, None, &mut sctl)
                .map(|_| tr(lang, "uploaded your edit to the server", "編集した内容をサーバーへ送信しました"))
                .map_err(|e| e.to_string());
            let _ = tx.send(r.map(str::to_string));
        });
        // アクティブなペインを記録する。リモートペインの場合は、`poll_remote_mut` が一覧を取り直す。
        self.remote_mut = Some((self.focused, rx));
        self.message =
            Some(tr(self.lang, "remote: uploading your edit…", "リモート: 編集をアップロード中…").into());
    }

    /// リモートペインを閉じ、手元のディレクトリの表示に戻す。
    pub(crate) fn leave_remote_pane(&mut self) {
        let side = self.remote_side();
        if let Some(p) = self.active_pane_mut() {
            let _ = p.leave_flat();
        }
        self.remote_targets[Self::side_idx(side)] = None;
    }

    /// 取得するファイルを決め、手元の保存先の選択へ進む。マークが無い場合はカーソルのファイルを使う。
    pub(crate) fn remote_browser_download(&mut self) {
        let files: Vec<String> = if let Popup::RemoteBrowser { cwd, entries, cursor, marked, .. } = &self.popup {
            if !marked.is_empty() {
                marked.iter().map(|n| join_remote(cwd, n)).collect()
            } else {
                match entries.get(*cursor).filter(|e| !e.is_dir) {
                    Some(e) => vec![join_remote(cwd, &e.name)],
                    None => Vec::new(),
                }
            }
        } else {
            return;
        };
        if files.is_empty() {
            self.message = Some(tr(self.lang, "mark a file (Space) or put the cursor on one", "ファイルをマーク（Space）するか、カーソルを合わせてください").into());
            return;
        }
        self.open_popup(Popup::LocalDest { files, cursor: 0 });
    }

    /// 表示中のサーバー側のディレクトリを送り先に決め、ファイルごとに権限を訊く処理へ進む。
    pub(crate) fn remote_browser_upload_here(&mut self) {
        let cwd = if let Popup::RemoteBrowser { cwd, purpose: BrowsePurpose::Upload, .. } = &self.popup {
            cwd.clone()
        } else {
            return;
        };
        self.scp_target = None; // 場所の選択は終わり、送信は `scp_pending` を使う
        self.scp_upload_modes.clear();
        self.prompt_upload_chmod(cwd, 0);
    }

    /// 送るファイルの権限を1件ずつ訊き、全部そろったら送信を始める。
    /// 前のファイルの権限を初期値に入れるため、同じ権限でよい場合は Enter を続けて押せばよい。
    pub(crate) fn prompt_upload_chmod(&mut self, remote: String, idx: usize) {
        let Some(p) = self.scp_pending.as_ref() else { return };
        let n = p.locals.len();
        if idx >= n {
            self.run_scp_upload(remote);
            return;
        }
        let fname = p.locals[idx]
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        // 初期値には前のファイルの権限を使う。1件目は 777 にする。
        let seed = self
            .scp_upload_modes
            .last()
            .and_then(|m| *m)
            .map(|m| format!("{m:o}"))
            .unwrap_or_else(|| "777".to_string());
        self.open_popup(text_input(
            trf!(self.lang, "upload chmod: {}/{}", "アップロードの権限：{}/{}", idx + 1, n),
            trf!(self.lang, "mode for {fname} (octal e.g. 777; blank = keep server default):", "{fname} の権限 (8進数。例: 777。空欄 = サーバーの既定):"),
            seed,
            InputKind::UploadChmod { remote, idx },
        ));
    }

    /// 記録したファイルを、訊いた権限を付けて別スレッドで送信する。
    pub(crate) fn run_scp_upload(&mut self, remote: String) {
        let Some(p) = self.scp_pending.take() else { return };
        let remote = remote.trim().to_string();
        if remote.is_empty() {
            self.message = Some(tr(self.lang, "cancelled (no remote path)", "中止しました（リモートパスなし）").into());
            return;
        }
        let ScpPending { target, label, locals, .. } = p;
        let modes = std::mem::take(&mut self.scp_upload_modes);
        let verify = self.verify_runtime.or(self.config.options.verify_transfers).unwrap_or(false);
        self.popup = Popup::None;
        self.message = Some(trf!(self.lang, "uploading {} …", "{} へアップロードしています…", label));
        let limit = self.transfer_limit;
        let lang = self.lang;
        self.start_op("uploading", move |ctl| {
            let mut report = OpReport::default();
            let cancel = ctl.cancel;
            // 選んだ項目を、送るファイルと先に作るフォルダに展開する。SFTP にはフォルダを丸ごと送る命令が無い。
            // `modes` は選んだ項目ごとに並ぶため、フォルダの権限を中の全部のファイルに使う。
            let mut jobs: Vec<(PathBuf, String, Option<u32>)> = Vec::new();
            let mut dirs: Vec<String> = Vec::new();
            for (i, local) in locals.iter().enumerate() {
                let mode = modes.get(i).copied().flatten();
                match cian_scp::plan_upload(local, remote.trim_end_matches('/')) {
                    Ok(plan) => {
                        dirs.extend(plan.dirs);
                        jobs.extend(plan.files.into_iter().map(|(from, to)| (from, to, mode)));
                    }
                    Err(e) => report.note_error(format!("{}: {}", local.display(), e)),
                }
            }
            // `plan_upload` は親のフォルダを先に並べて返す。既にあるフォルダの作成は失敗するが、止めずに続ける。
            for d in &dirs {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let _ = cian_scp::make_dir(&target, d);
            }
            let total = jobs.len();
            for (i, (local, dest, mode)) in jobs.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let (local, dest, mode) = (local, dest.clone(), *mode);
                let fname = local.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let cur = fname.clone();
                let mut fwd = |done: u64, tot: u64| {
                    (ctl.on_progress)(&cian_core::progress::Progress {
                        bytes_done: done,
                        bytes_total: tot,
                        files_done: i,
                        files_total: total,
                        current: cur.clone(),
                    });
                };
                let mut sctl = cian_scp::Ctl { cancel, on_progress: &mut fwd, limit_bps: limit };
                match cian_scp::upload(&target, local, &dest, mode, &mut sctl) {
                    Ok(via) => {
                        report.ok += 1;
                        report.note = Some(trf!(lang, "via {}", "{} で転送", via.label()));
                        // SFTP で送った場合だけ検証する。SCP で送ったファイルは、読み直してチェックサムを取れない。
                        if verify && via == cian_scp::Transport::Sftp {
                            if let Err(e) = verify_transfer(&target, &dest, local, cancel, lang) {
                                report.note_error(format!("{}: {}", fname, e));
                            } else {
                                report.note = Some(trf!(lang, "via {} ✓ verified", "{} で転送 ✓ 検証済み", via.label()));
                            }
                        }
                    }
                    Err(e) => report.note_error(format!("{}: {}", fname, e)),
                }
            }
            report
        });
    }

    /// 手元の保存先の選択肢を、表示名とフォルダの組で4つ返す。フォルダが `None` の項目はパスを入力する。
    pub(crate) fn local_dest_options(&self) -> Vec<(String, Option<PathBuf>)> {
        let desktop = dirs_desktop();
        vec![
            ("Left pane".into(), Some(self.left.active_ref().cwd.clone())),
            ("Right pane".into(), Some(self.right.active_ref().cwd.clone())),
            ("Desktop".into(), desktop),
            ("Type a path…".into(), None),
        ]
    }

    /// 選んだ保存先に取得する。「Type a path…」の場合はパスを入力してもらう。
    pub(crate) fn local_dest_pick(&mut self, cursor: usize) {
        let files = if let Popup::LocalDest { files, .. } = &self.popup { files.clone() } else { return };
        let opts = self.local_dest_options();
        let Some((_, dir)) = opts.get(cursor) else { return };
        match dir {
            Some(dir) => {
                // 左右のペインとデスクトップは、続けて権限を訊く。
                let dir = dir.clone();
                self.prompt_download_chmod(files, dir);
            }
            None => {
                self.open_popup(text_input(
                    tr(self.lang, "download to", "ダウンロード先"),
                    tr(self.lang, "local directory:", "手元のディレクトリ:"),
                    self.active_pane().map(|p| p.cwd.display().to_string()).unwrap_or_default(),
                    InputKind::LocalDestPath { files },
                ));
            }
        }
    }

    /// 取得したファイルに付ける権限を訊く。
    /// Windows では訊かない。NTFS には Unix の権限が無く、入力しても反映されないためである。
    pub(crate) fn prompt_download_chmod(&mut self, files: Vec<String>, dir: PathBuf) {
        if cfg!(windows) {
            self.start_remote_download(files, dir, None);
            return;
        }
        self.open_popup(text_input(
            tr(self.lang, "download: chmod", "ダウンロードの権限"),
            tr(self.lang, "mode for downloaded files (octal, e.g. 644; blank = keep):", "ダウンロードしたファイルの権限 (8進数。例: 644。空欄 = 変えない):"),
            String::new(),
            InputKind::DownloadChmod { files, dir },
        ));
    }

    /// サーバー側の `files` を別スレッドで `local_dir` に取得し、`mode` の権限を付ける。
    /// Windows では権限を付けない。
    pub(crate) fn start_remote_download(&mut self, files: Vec<String>, local_dir: PathBuf, mode: Option<u32>) {
        let Some((target, label)) = self.scp_target.take() else { return };
        let verify = self.verify_runtime.or(self.config.options.verify_transfers).unwrap_or(false);
        self.popup = Popup::None;
        if let Err(e) = std::fs::create_dir_all(&local_dir) {
            self.message = Some(if self.lang == Lang::Ja {
                format!("{} を作成できません: {}", local_dir.display(), e)
            } else {
                format!("cannot create {}: {}", local_dir.display(), e)
            });
            return;
        }
        self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("{} 件のファイルを {} から取得中…", files.len(), label)
        } else {
            format!("downloading {} file(s) from {} …", files.len(), label)
        });
        let limit = self.transfer_limit;
        let lang = self.lang;
        self.start_op("downloading", move |ctl| {
            let mut report = OpReport::default();
            let cancel = ctl.cancel;
            let total = files.len();
            for (i, remote) in files.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let fname = remote.rsplit('/').next().unwrap_or("download").to_string();
                let dest = local_dir.join(&fname);
                let cur = fname.clone();
                let mut fwd = |done: u64, tot: u64| {
                    (ctl.on_progress)(&cian_core::progress::Progress {
                        bytes_done: done,
                        bytes_total: tot,
                        files_done: i,
                        files_total: total,
                        current: cur.clone(),
                    });
                };
                let mut sctl = cian_scp::Ctl { cancel, on_progress: &mut fwd, limit_bps: limit };
                match cian_scp::download(&target, remote, &dest, &mut sctl) {
                    Ok(via) => {
                        // 権限を付けられなくても取得は成功として数え、権限の失敗の理由を結果に出す。
                        report.ok += 1;
                        if let Err(e) = chmod_local(&dest, mode) {
                            report.note_error(trf!(lang, "{}: downloaded, but chmod failed: {}", "{}: ダウンロードしましたが、権限を変えられません: {}", fname, e));
                        }
                        report.note = Some(trf!(lang, "via {}", "{} で転送", via.label()));
                        // 手元のファイルがサーバーのファイルと同じかを確かめる。SCP は読み直せないため、SFTP の場合だけ行う。
                        if verify && via == cian_scp::Transport::Sftp {
                            if let Err(e) = verify_transfer(&target, remote, &dest, cancel, lang) {
                                report.note_error(format!("{}: {}", fname, e));
                            } else {
                                report.note = Some(trf!(lang, "via {} ✓ verified", "{} で転送 ✓ 検証済み", via.label()));
                            }
                        }
                    }
                    Err(e) => report.note_error(format!("{}: {}", fname, e)),
                }
            }
            report
        });
    }

    /// `idx` 番目のホストに `user` で接続する。`ssh` を直接起動せず、シェルにコマンドを入力する。
    /// 利用者のシェルの設定とエージェントが使われ、接続が切れた後もタブが手元のシェルとして残る。
    pub(crate) fn ssh_connect(&mut self, idx: usize, user: &str) {
        let Some(h) = self.config.ssh_hosts.get(idx) else { return };
        let Some(u) = h.users.iter().find(|u| u.name == user) else { return };
        let cmd = cian_core::auth::ssh_command(&u.name, &h.host, h.port);
        let label = format!("{}@{}", u.name, h.name);
        let (secret, secret_cmd) = (u.password.clone(), u.password_cmd.clone());
        self.run_in_shell(cmd);
        // `ssh` を先に始め、パスワードは後から届ける。`ssh` は入力を待ち続け、監視は画面に出ている表示を調べるため、間に合う。
        if let (None, Some(secret_cmd)) = (&secret, secret_cmd) {
            self.wait_for_secret(secret_cmd, label, SecretGoal::Shell { at: None });
            return;
        }
        match secret {
            Some(s) => {
                self.pending_auth =
                    Some(PendingAuth { secret: s, deadline: Instant::now() + AUTH_WINDOW, at: None });
                self.message = Some(if self.lang == Lang::Ja {
                    format!("→ {}（パスワードの入力を求められたら送信します）", label)
                } else {
                    format!("→ {} (sending password on prompt)", label)
                });
            }
            None => self.message = Some(format!("→ {}", label)),
        }
    }

    /// ssh がパスワードを求めている場合に、預かったパスワードを送る。描き直しが要る場合は true を返す。
    /// パスワードは PTY にだけ書き、ログにも画面のメッセージにも出さない。
    pub(crate) fn poll_pending_auth(&mut self) -> bool {
        let Some(auth) = &self.pending_auth else { return false };
        if Instant::now() > auth.deadline {
            // 期限が過ぎた場合は送るのをやめる。鍵での接続、接続の拒否、判定できない表示が当てはまる。
            self.pending_auth = None;
            return false;
        }
        // コマンドがシェルに届くまでは、画面を調べない。
        if self.pending_shell_input.is_some() {
            return false;
        }
        // 別のシェルを選んでいる間は送らない。
        if auth.at.as_ref().is_some_and(|at| !self.is_active_shell(at)) {
            return false;
        }
        let asking = match self.shell.active_session() {
            Some(s) => match s.parser().lock() {
                Ok(p) => cian_core::auth::looks_like_password_prompt(&p.screen().contents()),
                Err(_) => false,
            },
            None => false,
        };
        if !asking {
            return false;
        }
        let Some(auth) = self.pending_auth.take() else { return false };
        if let Some(s) = self.shell.active_session_mut() {
            // Enter と同じ復帰文字（CR）で送る。パスワードの入力は、改行（`\n`）だけでは終わらない場合がある。
            let mut bytes = auth.secret.into_bytes();
            bytes.push(b'\r');
            s.write_input(&bytes);
        }
        true
    }
}

/// サーバー側のディレクトリと名前を、POSIX の `/` でつなぐ。
pub(crate) fn join_remote(cwd: &str, name: &str) -> String {
    match cwd {
        "." | "" => name.to_string(),
        "/" => format!("/{}", name),
        _ => format!("{}/{}", cwd.trim_end_matches('/'), name),
    }
}

/// 転送したファイルを SFTP で読み直し、手元のファイルとチェックサムを比べる。一致すれば `Ok(())` を返す。
/// 壊れた場合と検証できない場合は `Err(理由)` を返す。転送と同じ中止の指示で止まる。
fn verify_transfer(
    target: &cian_scp::Target,
    remote_path: &str,
    local_path: &std::path::Path,
    cancel: &std::sync::atomic::AtomicBool,
    lang: Lang,
) -> std::result::Result<(), String> {
    use cian_core::attrs::{hash_file, HashKind, Hasher};
    let kind = HashKind::Sha256;
    let local = match hash_file(local_path, kind, cancel) {
        Ok(Some(h)) => h,
        Ok(None) => return Err(tr(lang, "verify cancelled", "検証を中止しました").into()),
        Err(e) => return Err(trf!(lang, "verify: reading the local file failed: {}", "検証: 手元のファイルを読めません: {}", e)),
    };
    let mut hasher = Hasher::new(kind);
    if let Err(e) = cian_scp::remote_read(target, remote_path, cancel, &mut |b| hasher.update(b)) {
        return Err(trf!(lang, "verify unavailable: {}", "検証できません: {}", e));
    }
    let remote = hasher.finish();
    if remote == local {
        Ok(())
    } else {
        let short = |s: &str| s.chars().take(12).collect::<String>();
        Err(trf!(
            lang,
            "CHECKSUM MISMATCH: local {}… ≠ remote {}…",
            "チェックサムが一致しません: 手元 {}… ≠ サーバー {}…",
            short(&local),
            short(&remote)
        ))
    }
}

/// サーバー側のパスの親を返す。絶対パスは "/" まで上がり、ホームを表す "." は "." のまま返す。
fn parent_remote(cwd: &str) -> String {
    match cwd {
        "." | "" => ".".to_string(),
        "/" => "/".to_string(),
        _ => {
            let trimmed = cwd.trim_end_matches('/');
            match trimmed.rsplit_once('/') {
                Some(("", _)) => "/".to_string(),      // "/foo" は "/" になる
                Some((parent, _)) => parent.to_string(),
                None => ".".to_string(),                 // 相対パスの "foo" は "." になる
            }
        }
    }
}

/// 取得した手元のファイルに Unix の権限を付ける。`mode` が `None` の場合と Windows では何もしない。
#[cfg(unix)]
fn chmod_local(path: &std::path::Path, mode: Option<u32>) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(m) = mode {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(m))?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn chmod_local(_path: &std::path::Path, _mode: Option<u32>) -> std::io::Result<()> {
    Ok(())
}

/// 利用者のデスクトップのフォルダがあれば返す。
fn dirs_desktop() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
    let d = PathBuf::from(home).join("Desktop");
    d.is_dir().then_some(d)
}

#[cfg(test)]
mod tests {
    use super::{join_remote, parent_remote};

    #[test]
    fn remote_path_join_and_parent() {
        assert_eq!(join_remote(".", "docs"), "docs");
        assert_eq!(join_remote("/var", "log"), "/var/log");
        assert_eq!(join_remote("/", "etc"), "/etc");
        assert_eq!(join_remote("a/b", "c"), "a/b/c");

        assert_eq!(parent_remote("."), ".");
        assert_eq!(parent_remote("/"), "/");
        assert_eq!(parent_remote("/var/log"), "/var");
        assert_eq!(parent_remote("/var"), "/");     // 最上位まで上がる
        assert_eq!(parent_remote("a/b"), "a");
        assert_eq!(parent_remote("docs"), ".");     // 相対パスの1語はホームになる

        // ホーム（/home/userA）から /home、/ の順に上がれることを確かめる。
        // 失敗すると、利用者はホームより上のディレクトリを開けない。
        assert_eq!(parent_remote("/home/userA"), "/home");
        assert_eq!(parent_remote("/home"), "/");
        assert_eq!(parent_remote("/home/userA/"), "/home"); // 末尾の / があっても同じ結果になる
    }
}
