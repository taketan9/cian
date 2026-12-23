//! エンジンが受け付ける要求のうち、リモート（SSH の接続・SFTP の一覧と転送）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("sshhosts", Session::on_sshhosts),
    ("connect", Session::on_connect),
    ("connectdone", Session::on_connectdone),
    ("hostkeyaccept", Session::on_hostkeyaccept),
    ("remotelist", Session::on_remotelist),
    ("transfer", Session::on_transfer),
    ("remoteop", Session::on_remoteop),
    ("dropfetched", Session::on_dropfetched),
    ("remoteview", Session::on_remoteview),
    ("remotesave", Session::on_remotesave),
    ("uploadpaths", Session::on_uploadpaths),
    ("uploadclip", Session::on_uploadpaths),
    ("disconnect", Session::on_disconnect),
];

impl Session {
    pub(super) fn on_sshhosts(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = cian_lua::load();
        Ok(serde_json::json!({
            "hosts": cfg.ssh_hosts.iter().enumerate().map(|(i, h)| serde_json::json!({
                "at": i,
                "name": h.name,
                "host": h.host,
                "port": h.port.unwrap_or(22),
                "users": h.users.iter().enumerate()
                    .map(|(j, u)| ssh_user_row(j, u)).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        }))
    }

    // 接続をワーカーで始め、操作の番号を返す。接続には最大20秒かかり、エンジンで待つとほかの要求を処理できないためである。
    // 結果は `connected` の通知で届く。ワーカーは接続を `connects` に置き、`connectdone` がペインに設定する。
    pub(super) fn on_connect(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        // ペインの指定が正しいかを、接続の前に確かめる。接続を待った後でエラーにしないためである。
        self.pane_mut(&which)?;
        let host_keys = cian_scp::HostKeyStore(cian_lua::host_key_files());
        // 接続先は、入力された値か、設定のホストの番号で受け取る。設定のホストのパスワードは、ウィンドウ版に渡さずにエンジンが読む。
        let (base, secret) = if let Some(hi) = req.params["preset_host"].as_u64() {
            let cfg = cian_lua::load();
            let h = cfg
                .ssh_hosts
                .get(hi as usize)
                .ok_or_else(|| anyhow::anyhow!("そのホストはありません"))?;
            let u = h
                .users
                .get(req.params["preset_user"].as_u64().unwrap_or(0) as usize)
                .ok_or_else(|| anyhow::anyhow!("そのユーザーはありません"))?;
            // 鍵だけの設定ではパスワードが無い。`cian_scp::connect` が先に鍵を試し、サーバが鍵を拒否した場合に、入力されたパスワードを使う。
            // `password_cmd` は時間の上限を付けてワーカーで実行する。要求を処理するスレッドで実行すると、コマンドが終わらない場合にウィンドウ版が止まるためである。
            let secret = match (&u.password, &u.password_cmd) {
                (Some(p), _) => Secret::Given(p.clone()),
                (None, Some(cmd)) => Secret::FromCommand(cmd.clone()),
                (None, None) => Secret::Given(
                    req.params["password"].as_str().unwrap_or("").to_string(),
                ),
            };
            (
                cian_scp::Target {
                    host: h.host.clone(),
                    port: h.port.unwrap_or(22),
                    user: u.name.clone(),
                    password: String::new(),
                    key: u.key_path(),
                    key_pass: u.key_pass.clone(),
                    host_keys: host_keys.clone(),
                },
                secret,
            )
        } else {
            (
                cian_scp::Target {
                    host: req.params["host"].as_str().unwrap_or("").to_string(),
                    port: req.params["port"].as_u64().unwrap_or(22) as u16,
                    user: req.params["user"].as_str().unwrap_or("").to_string(),
                    password: String::new(),
                    // 接続先を入力した場合は、鍵のパスも入力された値を使う。
                    key: req.params["key"].as_str().map(std::path::PathBuf::from),
                    key_pass: req.params["key_pass"].as_str().map(str::to_string),
                    host_keys,
                },
                Secret::Given(req.params["password"].as_str().unwrap_or("").to_string()),
            )
        };
        if base.host.is_empty() || base.user.is_empty() {
            anyhow::bail!("ホストとユーザーを入力してください");
        }
        let start = req.params["path"].as_str().unwrap_or(".").to_string();
        let label = format!("{}@{}", base.user, base.host);
        let op = self.jobs.next_op();
        connect_in_background(
            op,
            base,
            secret,
            start,
            label.clone(),
            Arc::clone(&self.connects),
            self.out.clone(),
        );
        Ok(serde_json::json!({ "connecting": true, "op": op, "who": label }))
    }

    // 利用者が認めたホスト鍵で、記録を置き換える。ウィンドウ版は、確認の画面に出した鍵をそのまま送り返す。
    pub(super) fn on_hostkeyaccept(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let text = |k: &str| req.params[k].as_str().unwrap_or("").to_string();
        let port = req.params["port"].as_u64().and_then(|p| u16::try_from(p).ok());
        let Some(port) = port else { anyhow::bail!("ポートは 0 から 65535 の数字で指定してください") };
        let changed = cian_scp::HostKeyChanged {
            host: text("host"),
            port,
            recorded: Vec::new(),
            now: String::new(),
            key: text("key"),
        };
        cian_scp::HostKeyStore(cian_lua::host_key_files()).accept(&changed)?;
        Ok(serde_json::json!({ "accepted": true }))
    }

    // ワーカーが終えた接続を、ウィンドウ版が `connectdone` を送った場合だけペインに設定する。
    // 待つ間に利用者が Esc で中止した場合に、後からペインがサーバの表示に切り替わるのを防ぐためである。
    pub(super) fn on_connectdone(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let op = req.params["op"].as_u64().unwrap_or(0);
        let Some(made) = self.connects.lock().unwrap().remove(&op) else {
            anyhow::bail!("その接続は見つかりません");
        };
        let Made { target, label, resolved, entries, .. } = made;
        self.remotes.insert(which.clone(), target);
        let rows = remote_rows(&resolved, &entries);
        let pane = self.pane_mut(&which)?;
        pane.enter_remote(label.clone(), resolved.clone(), rows);
        Ok(serde_json::json!({
            "host": label,
            "path": resolved,
            "pane": self.view(&which)?,
        }))
    }

    pub(super) fn on_remotelist(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let Some(target) = self.remotes.get(&which).cloned() else {
            anyhow::bail!("このペインはサーバに接続していません");
        };
        let (label, here) = {
            let pane = self.pane_mut(&which)?;
            let Some((h, p)) = pane.remote_view() else {
                anyhow::bail!("このペインはサーバを表示していません");
            };
            (h.to_string(), p.to_string())
        };
        // 指定のパス・カーソル位置のディレクトリ・1つ上の階層のどれかを開く。
        let want = match req.params["path"].as_str() {
            Some(p) => p.to_string(),
            None if req.params["up"].as_bool().unwrap_or(false) => {
                cian_scp::remote_parent(&here)
            }
            None => {
                let (path, _, is_dir) = self.selected(&which)?;
                if !is_dir {
                    anyhow::bail!("ディレクトリではありません");
                }
                path.display().to_string()
            }
        };
        let (resolved, entries) = cian_scp::list_dir(&target, &want)?;
        let rows = remote_rows(&resolved, &entries);
        let pane = self.pane_mut(&which)?;
        pane.enter_remote(label, resolved.clone(), rows);
        Ok(serde_json::json!({
            "path": resolved,
            "pane": self.view(&which)?,
        }))
    }

    // 片方のペインがサーバの場合に、反対側へコピーする。送信か受信かは、アクティブなペインがどちらかで決まる。
    pub(super) fn on_transfer(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let from = req.params["pane"].as_str().unwrap_or("left").to_string();
        let to = if from == "left" { "right" } else { "left" };
        let paths = self.targets(&from)?;
        if paths.is_empty() {
            anyhow::bail!("対象がありません");
        }
        let up = self.remotes.contains_key(to);
        let down = self.remotes.contains_key(&from);
        let target = self.remotes.get(if up { to } else { &from }).cloned();
        let Some(target) = target else {
            anyhow::bail!("どちらのペインもサーバではありません");
        };
        // サーバからサーバへは、手元の PC を経由して送る。サーバ同士が直接接続できない場合があるためである。
        if up && down {
            return self.relay_transfer(&from, to, &paths);
        }
        let dest = if up {
            self.pane_mut(to)?.remote_view().map(|(_, p)| p.to_string())
                .ok_or_else(|| anyhow::anyhow!("転送先のディレクトリが分かりません"))?
        } else {
            self.pane_mut(to)?.cwd.display().to_string()
        };
        let stop = std::sync::atomic::AtomicBool::new(false);
        let (mut ok, mut errors) = (0usize, Vec::new());
        // ローカルの操作と同じ形で進捗を通知し、転送中も画面の進捗バーを動かす。
        // ジョブの列には入れないため、番号は `transfer_op` を使う。
        let out = self.out.clone();
        let total_files = paths.len();
        let op = self.transfer_op;
        out.event("progress", serde_json::json!({
            "op": op, "done": 0, "total": total_files,
            "bytes": 0, "bytes_total": 0, "ms": 0, "path": "",
        }));
        for (i, p) in paths.iter().enumerate() {
            let name = p.file_name().map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string());
            let started = std::time::Instant::now();
            let shown = p.display().to_string();
            let out2 = out.clone();
            let mut report = |done: u64, total: u64| {
                out2.event("progress", serde_json::json!({
                    "op": op, "done": i, "total": total_files,
                    "bytes": done, "bytes_total": total,
                    "ms": started.elapsed().as_millis() as u64,
                    "path": shown,
                }));
            };
            let mut ctl = cian_scp::Ctl {
                cancel: &stop,
                on_progress: &mut report,
                limit_bps: self.limit_bps,
            };
            let r = if up {
                cian_scp::upload(&target, p, &cian_scp::remote_join(&dest, &name), None, &mut ctl)
                    .map(|_| ())
            } else {
                // サーバのペインでは、項目の `path` はサーバの絶対パスである。
                cian_scp::download(
                    &target,
                    &p.display().to_string(),
                    &std::path::Path::new(&dest).join(&name),
                    &mut ctl,
                ).map(|_| ())
            };
            match r {
                // ベリファイが有効な場合は、サーバのファイルを読み直してチェックサムを比べる。途中で切れた転送を、成功と表示しないためである。
                Ok(()) if self.verify_transfers => {
                    let (remote, local) = if up {
                        (cian_scp::remote_join(&dest, &name), p.clone())
                    } else {
                        (p.display().to_string(), std::path::Path::new(&dest).join(&name))
                    };
                    match verify_transfer(&target, &remote, &local, &stop) {
                        Ok(()) => ok += 1,
                        Err(e) => errors.push(format!("{name}: {e}")),
                    }
                }
                Ok(()) => ok += 1,
                Err(e) => errors.push(format!("{name}: {e}")),
            }
        }
        // 転送でファイルが増減した可能性があるため、ローカルのペインを読み直す。
        for which in ["left", "right"] {
            if !self.remotes.contains_key(which) {
                let _ = self.pane_mut(which).map(|p| p.reload());
            }
        }
        Ok(self.transfer_done(if up { "up" } else { "down" }, ok, errors))
    }

    /// 転送が終わったことを画面に通知し、次の転送の番号へ進め、返事（向き・成功の数・失敗・両ペイン）を作る。
    fn transfer_done(&mut self, direction: &str, ok: usize, errors: Vec<String>) -> serde_json::Value {
        let op = self.transfer_op;
        self.out.event("done", serde_json::json!({
            "op": op, "ok": ok, "skipped": 0, "ms": 0,
            "errors": errors.clone(), "cancelled": false,
        }));
        self.transfer_op += 1;
        serde_json::json!({
            "direction": direction,
            "op": op,
            "ok": ok,
            "errors": errors,
            "left": PaneView::of(self.left.get()),
            "right": PaneView::of(self.right.get()),
        })
    }

    /// サーバからサーバへ、手元の一時フォルダを経由して送る（取得してから送信し、一時ファイルを消す）。
    fn relay_transfer(&mut self, from: &str, to: &str, paths: &[std::path::PathBuf]) -> anyhow::Result<serde_json::Value> {
        let from_target = self.remotes.get(from).cloned()
            .ok_or_else(|| anyhow::anyhow!("送り元がサーバではありません"))?;
        let to_target = self.remotes.get(to).cloned()
            .ok_or_else(|| anyhow::anyhow!("送り先がサーバではありません"))?;
        let dest = self.pane_mut(to)?.remote_view().map(|(_, p)| p.to_string())
            .ok_or_else(|| anyhow::anyhow!("転送先のディレクトリが分かりません"))?;
        let relay = std::env::temp_dir().join("cian-relay");
        std::fs::create_dir_all(&relay)?;
        let stop = std::sync::atomic::AtomicBool::new(false);
        let out = self.out.clone();
        let op = self.transfer_op;
        let (mut ok, mut errors) = (0usize, Vec::new());
        for (i, p) in paths.iter().enumerate() {
            let name = p.file_name().map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string());
            let hop = relay.join(&name);
            let started = std::time::Instant::now();
            let shown = p.display().to_string();
            let out2 = out.clone();
            let mut report = |done: u64, total: u64| {
                out2.event("progress", serde_json::json!({
                    "op": op, "done": i, "total": paths.len(),
                    "bytes": done, "bytes_total": total,
                    "ms": started.elapsed().as_millis() as u64,
                    "path": shown,
                }));
            };
            let mut ctl = cian_scp::Ctl {
                cancel: &stop, on_progress: &mut report, limit_bps: self.limit_bps,
            };
            let step = cian_scp::download(
                &from_target, &p.display().to_string(), &hop, &mut ctl,
            ).map(|_| ()).and_then(|()| {
                cian_scp::upload(
                    &to_target, &hop, &cian_scp::remote_join(&dest, &name), None, &mut ctl,
                ).map(|_| ())
            });
            // 届いたかどうかに関わらず、一時ファイルを消す。利用者のファイルを、一時ディレクトリに残さないためである。
            let _ = std::fs::remove_file(&hop);
            match step {
                Ok(()) => ok += 1,
                Err(e) => errors.push(format!("{name}: {e}")),
            }
        }
        Ok(self.transfer_done("relay", ok, errors))
    }

    // サーバのファイルの作成・名前の変更・削除・移動をする。
    // SFTP にはゴミ箱が無いため、削除したファイルは元に戻せない。
    pub(super) fn on_remoteop(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let Some(target) = self.remotes.get(&which).cloned() else {
            anyhow::bail!("このペインはサーバに接続していません");
        };
        let here = {
            let pane = self.pane_mut(&which)?;
            let Some((_, p)) = pane.remote_view() else {
                anyhow::bail!("このペインはサーバを表示していません");
            };
            p.to_string()
        };
        let what = req.params["what"].as_str().unwrap_or("");
        let name = arg(req, "name");
        let said = match what {
            "mkdir" | "touch" => {
                if name.is_empty() {
                    anyhow::bail!("名前が空です");
                }
                let at = cian_scp::remote_join(&here, &name);
                if what == "mkdir" {
                    cian_scp::make_dir(&target, &at)?;
                } else {
                    cian_scp::make_file(&target, &at)?;
                }
                format!("{name} を作りました")
            }
            "rename" => {
                if name.is_empty() {
                    anyhow::bail!("名前が空です");
                }
                let (from, was, _) = self.selected(&which)?;
                let from = from.display().to_string();
                cian_scp::rename(&target, &from, &cian_scp::remote_join(&here, &name))?;
                format!("{was} → {name}")
            }
            "delete" => {
                let paths = self.targets(&which)?;
                if paths.is_empty() {
                    anyhow::bail!("対象がありません");
                }
                let mut gone = 0usize;
                for p in &paths {
                    let path = p.display().to_string();
                    // ディレクトリかどうかを一覧から調べて渡す。SFTP では、ディレクトリとファイルで削除の命令が違うためである。
                    let is_dir = self
                        .pane_mut(&which)?
                        .entries
                        .iter()
                        .find(|e| e.path == *p)
                        .map(|e| e.is_dir)
                        .unwrap_or(false);
                    cian_scp::remove(&target, &path, is_dir)?;
                    gone += 1;
                }
                format!("{gone} 件を削除しました")
            }
            // サーバの中での移動は、SFTP の rename で行う。新しい名前に、移動先のディレクトリを付けて渡す。
            "move" => {
                let to_dir = arg(req, "to");
                if to_dir.is_empty() {
                    anyhow::bail!("移動先が空です");
                }
                let paths = self.targets(&which)?;
                if paths.is_empty() {
                    anyhow::bail!("対象がありません");
                }
                let mut moved = 0usize;
                for p in &paths {
                    let from = p.display().to_string();
                    let name = from.rsplit('/').next().unwrap_or(&from).to_string();
                    cian_scp::rename(
                        &target,
                        &from,
                        &cian_scp::remote_join(&to_dir, &name),
                    )?;
                    moved += 1;
                }
                format!("{moved} 件を {to_dir} へ移動しました")
            }
            other => anyhow::bail!("対応していないリモート操作です: {other}"),
        };
        let (_, entries) = cian_scp::list_dir(&target, &here)?;
        let label = format!("{}@{}", target.user, target.host);
        let rows = remote_rows(&here, &entries);
        let pane = self.pane_mut(&which)?;
        pane.enter_remote(label, here, rows);
        let mut reply = self.view(&which)?;
        reply["said"] = serde_json::json!(said);
        Ok(reply)
    }

    // 比べるために取得した一時ファイルを削除する。ウィンドウ版が、比較の画面か、サーバのファイルの表示を閉じたときに呼ぶ。
    pub(super) fn on_dropfetched(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        self.drop_fetched();
        if let Some((_, _, at)) = self.remote_member.take() {
            let _ = std::fs::remove_file(at);
        }
        Ok(serde_json::json!({ "dropped": true }))
    }

    pub(super) fn on_remoteview(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let Some(target) = self.remotes.get(&which).cloned() else {
            anyhow::bail!("このペインはサーバに接続していません");
        };
        let (rpath, name, is_dir) = self.selected(&which)?;
        if is_dir {
            anyhow::bail!("{name} はディレクトリです");
        }
        let remote_path = rpath.display().to_string();
        let dir = std::env::temp_dir().join(format!("cian-remote-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let at = dir.join(&name);
        let stop = std::sync::atomic::AtomicBool::new(false);
        let mut noop = |_: u64, _: u64| {};
        let mut ctl = cian_scp::Ctl { cancel: &stop, on_progress: &mut noop, limit_bps: self.limit_bps };
        cian_scp::download(&target, &remote_path, &at, &mut ctl)?;
        self.remote_member = Some((target, remote_path, at.clone()));
        Ok(serde_json::json!({ "path": at.display().to_string(), "name": name }))
    }

    // サーバから取得して編集したファイルを、取得元のサーバへ書き戻す。
    pub(super) fn on_remotesave(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((target, remote_path, at)) = self.remote_member.clone() else {
            anyhow::bail!("サーバから開いたファイルがありません");
        };
        if let Some(lines) = lines_of(req) {
            let original = cian_core::grepedit::read_text(&at)?;
            let file = cian_core::grepedit::TextFile { lines, ..original };
            cian_core::grepedit::write_text(&at, &file)?;
        }
        let stop = std::sync::atomic::AtomicBool::new(false);
        let mut noop = |_: u64, _: u64| {};
        let mut ctl = cian_scp::Ctl { cancel: &stop, on_progress: &mut noop, limit_bps: self.limit_bps };
        cian_scp::upload(&target, &at, &remote_path, None, &mut ctl)?;
        let name = remote_path.rsplit('/').next().unwrap_or(&remote_path).to_string();
        Ok(serde_json::json!({ "saved": name }))
    }

    // ローカルのファイルを、ペインが表示しているサーバのディレクトリへ送る。貼り付けと、デスクトップからのドロップで使う。
    pub(super) fn on_uploadpaths(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let Some(target) = self.remotes.get(&which).cloned() else {
            anyhow::bail!("このペインはサーバに接続していません");
        };
        let dest = {
            let pane = self.pane_mut(&which)?;
            pane.remote_view()
                .map(|(_, p)| p.to_string())
                .ok_or_else(|| anyhow::anyhow!("転送先のディレクトリが分かりません"))?
        };
        let paths: Vec<std::path::PathBuf> = if req.method == "uploadclip" {
            // 貼り付けの対象は、エンジンが保持している。
            let held = self.clip.clone()
                .ok_or_else(|| anyhow::anyhow!("クリップボードは空です"))?;
            if !cian_core::clip::survives(held.op) {
                self.clip = None;
            }
            held.paths
        } else {
            paths_of(req)
        };
        if paths.is_empty() {
            anyhow::bail!("送信するファイルがありません");
        }
        let stop = std::sync::atomic::AtomicBool::new(false);
        let (mut ok, mut errors) = (0usize, Vec::new());
        for p in &paths {
            let name = p.file_name().map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string());
            let mut noop = |_: u64, _: u64| {};
            let mut ctl = cian_scp::Ctl { cancel: &stop, on_progress: &mut noop, limit_bps: self.limit_bps };
            match cian_scp::upload(&target, p, &cian_scp::remote_join(&dest, &name), None, &mut ctl) {
                Ok(_) => ok += 1,
                Err(e) => errors.push(format!("{name}: {e}")),
            }
        }
        // 送ったファイルが一覧に出るように、サーバのディレクトリを読み直す。
        let (resolved, entries) = cian_scp::list_dir(&target, &dest)?;
        let label = format!("{}@{}", target.user, target.host);
        let rows = remote_rows(&resolved, &entries);
        let pane = self.pane_mut(&which)?;
        pane.enter_remote(label, resolved, rows);
        let mut reply = self.view(&which)?;
        reply["ok"] = serde_json::json!(ok);
        reply["errors"] = serde_json::json!(errors);
        Ok(reply)
    }

    pub(super) fn on_disconnect(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        self.remotes.remove(&which);
        let pane = self.pane_mut(&which)?;
        let home = pane.cwd.clone();
        *pane = Pane::new(home)?;
        self.view(&which)
    }
}
