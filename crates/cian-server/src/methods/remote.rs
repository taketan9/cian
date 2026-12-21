//! エンジンが受け付ける要求のうち、リモート（SSH の接続・SFTP の一覧と転送）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("sshhosts", Session::on_sshhosts),
    ("connect", Session::on_connect),
    ("connectdone", Session::on_connectdone),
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

    // Connecting, on a worker. **The handshake is the longest wait
    // in here that a person starts on purpose**, and the engine
    // answers one request at a time: a server that accepts the
    // connection and then says nothing held the whole window for the
    // full 20 seconds of `cian_scp::HANDSHAKE` (所見 S4). On a
    // managed network — a sleeping host, a firewall that drops rather
    // than refuses — that is not a rare case.
    //
    // So the call returns an operation number, and the answer arrives
    // as a `connected` event. The connection itself is *not* adopted
    // by the worker: the pane and the stored credentials belong to
    // this thread, so the worker leaves its result in `connects` and
    // `connectdone` installs it here.
    pub(super) fn on_connect(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        // Named now, used at `connectdone`: a pane that does not
        // exist should be said so before twenty seconds of
        // handshake, not after.
        self.pane_mut(&which)?;
        // Either spelled out, or named from the config. The named form
        // resolves the stored password (or names `password_cmd`) here,
        // so the secret exists in the engine and nowhere else.
        let (base, secret) = if let Some(hi) = req.params["preset_host"].as_u64() {
            let cfg = cian_lua::load();
            let h = cfg
                .ssh_hosts
                .get(hi as usize)
                .ok_or_else(|| anyhow::anyhow!("そのホストはありません"))?;
            let u = h
                .users
                .get(req.params["preset_user"].as_u64().unwrap_or(0) as usize)
                .ok_or_else(|| anyhow::anyhow!("そのユーザはありません"))?;
            // A key-only login has no password here, and that is not
            // a hole to be filled by asking: `cian_scp::connect` offers
            // the key first. Whatever the window did send (a retry
            // after the key was refused) is used as the fallback.
            //
            // **`password_cmd` is not run here.** It is a command
            // someone else wrote — a password manager that puts up a
            // prompt, a `vault` that waits on the network — and
            // running it on this thread is the same freeze as the
            // handshake, with no limit on it at all. It goes to the
            // worker, with a deadline.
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
                    // Typed by hand: a key would have to be typed too,
                    // and the place to keep one is `init.lua`.
                    key: req.params["key"].as_str().map(std::path::PathBuf::from),
                    key_pass: req.params["key_pass"].as_str().map(str::to_string),
                },
                Secret::Given(req.params["password"].as_str().unwrap_or("").to_string()),
            )
        };
        if base.host.is_empty() || base.user.is_empty() {
            anyhow::bail!("ホストとユーザが要ります");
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

    // Install a connection the worker finished making.
    //
    // Separate because the pane and the stored credentials are this
    // thread's, and because the window may have given up in the
    // meantime — a pane that turned into a server's five seconds
    // after the person pressed Esc is worse than a slow connect.
    // Nothing is adopted unless the window comes back and asks.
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
            anyhow::bail!("このペインはサーバに繋がっていません");
        };
        let (label, here) = {
            let pane = self.pane_mut(&which)?;
            let Some((h, p)) = pane.remote_view() else {
                anyhow::bail!("このペインはサーバを表示していません");
            };
            (h.to_string(), p.to_string())
        };
        // A named path, or the row under the cursor, or one level up.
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

    // Copy across when one of the two panes is a server.
    //
    // `c` is `c` either way: the difference between a copy and an
    // upload is which pane you are standing in, and making it a
    // separate command would be asking the person to know something
    // the program already knows.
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
        // Server to server, by way of this machine.
        //
        // cian-tui does exactly this (`start_remote_to_remote`,
        // ssh.rs:695): download to a temporary, upload to the far
        // side, delete the temporary. There is no server-to-server
        // SFTP, and on a segmented corporate network the two hosts
        // usually cannot reach each other anyway — the machine in the
        // middle is the only route there is.
        if up && down {
            let from_target = self.remotes.get(&from).cloned()
                .ok_or_else(|| anyhow::anyhow!("送り元がサーバではありません"))?;
            let to_target = self.remotes.get(to).cloned()
                .ok_or_else(|| anyhow::anyhow!("送り先がサーバではありません"))?;
            let dest = self.pane_mut(to)?.remote_view().map(|(_, p)| p.to_string())
                .ok_or_else(|| anyhow::anyhow!("転送先が分かりません"))?;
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
                // The temporary goes whether or not it arrived: it is
                // somebody's file sitting in /tmp otherwise.
                let _ = std::fs::remove_file(&hop);
                match step {
                    Ok(()) => ok += 1,
                    Err(e) => errors.push(format!("{name}: {e}")),
                }
            }
            out.event("done", serde_json::json!({
                "op": op, "ok": ok, "skipped": 0, "ms": 0,
                "errors": errors.clone(), "cancelled": false,
            }));
            self.transfer_op += 1;
            return Ok(serde_json::json!({
                "direction": "relay",
                "op": op,
                "ok": ok,
                "errors": errors,
                "left": PaneView::of(self.left.get()),
                "right": PaneView::of(self.right.get()),
            }));
        }
        let dest = if up {
            self.pane_mut(to)?.remote_view().map(|(_, p)| p.to_string())
                .ok_or_else(|| anyhow::anyhow!("転送先が分かりません"))?
        } else {
            self.pane_mut(to)?.cwd.display().to_string()
        };
        let stop = std::sync::atomic::AtomicBool::new(false);
        let (mut ok, mut errors) = (0usize, Vec::new());
        // The same progress the local operations report, so a transfer
        // uses the bar that is already on screen rather than sitting
        // silent until it finishes. `on_progress` was a `noop` here
        // from the beginning: cian-scp has always counted the bytes
        // and nobody was listening to them.
        //
        // `op` is 0 — the bar is told about this one by the reply, and
        // the job queue is untouched: SFTP does not go through it, and
        // rebuilding the queue around a transfer I cannot test would
        // put the local copies at risk to move a progress bar.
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
                // A remote row's `path` is the remote absolute path.
                cian_scp::download(
                    &target,
                    &p.display().to_string(),
                    &std::path::Path::new(&dest).join(&name),
                    &mut ctl,
                ).map(|_| ())
            };
            match r {
                Ok(()) => {
                    // Read it back and compare checksums, when asked.
                    // cian-tui's `verify_transfer`: the local file
                    // hashed here, the remote one streamed through the
                    // same hasher, so a truncated upload is caught
                    // rather than reported as a success.
                    if self.verify_transfers {
                        let remote = if up {
                            cian_scp::remote_join(&dest, &name)
                        } else {
                            p.display().to_string()
                        };
                        let local = if up {
                            p.clone()
                        } else {
                            std::path::Path::new(&dest).join(&name)
                        };
                        match verify_transfer(&target, &remote, &local, &stop) {
                            Ok(()) => ok += 1,
                            Err(e) => errors.push(format!("{name}: {e}")),
                        }
                    } else {
                        ok += 1;
                    }
                }
                Err(e) => errors.push(format!("{name}: {e}")),
            }
        }
        // Both sides may have changed; re-read whichever is local.
        for which in ["left", "right"] {
            if !self.remotes.contains_key(which) {
                let _ = self.pane_mut(which).map(|p| p.reload());
            }
        }
        out.event("done", serde_json::json!({
            "op": op, "ok": ok, "skipped": 0, "ms": 0,
            "errors": errors.clone(), "cancelled": false,
        }));
        self.transfer_op += 1;
        Ok(serde_json::json!({
            "direction": if up { "up" } else { "down" },
            "op": op,
            "ok": ok,
            "errors": errors,
            "left": PaneView::of(self.left.get()),
            "right": PaneView::of(self.right.get()),
        }))
    }

    // Making, renaming and removing on the server.
    //
    // The same keys as here — `a`, `A`, `r`, `d` — because the rows
    // look the same and behave the same. The one difference is stated
    // rather than hidden: a remote delete is a delete, since SFTP has
    // no trash to put anything in.
    pub(super) fn on_remoteop(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let Some(target) = self.remotes.get(&which).cloned() else {
            anyhow::bail!("このペインはサーバに繋がっていません");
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
                    // The row knows whether it was a directory; SFTP
                    // needs telling, because rmdir and unlink are two
                    // calls and picking the wrong one just fails.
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
                format!("{gone} 件を消しました")
            }
            // Move *within* the server: SFTP's rename does it, and
            // it is the same call as a rename — the difference is
            // only whether the new name has a directory in front of
            // it. Crossing hosts is the transfer path above, not this.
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
                format!("{moved} 件を {to_dir} へ移しました")
            }
            other => anyhow::bail!("知らないリモート操作: {other}"),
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

    // Read a file that lives on the server: downloaded to a
    // temporary and opened from there, exactly the archive-member
    // arrangement — everything downstream works on a path, and the
    // engine remembers where the copy came from so Ctrl+S can put it
    // back. A temporary that has forgotten its origin can only be lost.
    // 比べるために落とした複製を片付ける。**閉じたら消す。** ウィンドウが
    // 並べた画パネルを閉じるとき、単体のリモート表示を閉じるときに呼ぶ。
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
            anyhow::bail!("このペインはサーバに繋がっていません");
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

    // Put the edited copy back where it came from.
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

    // Local files up to the pane's remote directory — what a paste or
    // a desktop drop means when the pane is a server.
    pub(super) fn on_uploadpaths(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let Some(target) = self.remotes.get(&which).cloned() else {
            anyhow::bail!("このペインはサーバに繋がっていません");
        };
        let dest = {
            let pane = self.pane_mut(&which)?;
            pane.remote_view()
                .map(|(_, p)| p.to_string())
                .ok_or_else(|| anyhow::anyhow!("転送先が分かりません"))?
        };
        let paths: Vec<std::path::PathBuf> = if req.method == "uploadclip" {
            // The window never sees what the register holds; the
            // register is here.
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
            anyhow::bail!("送るものがありません");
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
        // Re-list so the uploads appear where they landed.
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
