//! エンジンが受け付ける要求のうち、シェルの端末（タブ・分割・入力・同期）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("shellopen", Session::on_shellopen),
    ("shelltab", Session::on_shellopen),
    ("shellsplit", Session::on_shellsplit),
    ("shellrename", Session::on_shellrename),
    ("shellsetratio", Session::on_shellsetratio),
    ("shellresizepane", Session::on_shellresizepane),
    ("shellfocus", Session::on_shellfocus),
    ("shellpaneclose", Session::on_shellpaneclose),
    ("shellinput", Session::on_shellinput),
    ("shellpanezoom", Session::on_shellpanezoom),
    ("shelllog", Session::on_shelllog),
    ("shellsync", Session::on_shellsync),
    ("shellsyncmember", Session::on_shellsyncmember),
    ("shellresize", Session::on_shellresize),
    ("shellscroll", Session::on_shellscroll),
    ("shellgo", Session::on_shellgo),
    ("shellclose", Session::on_shellclose),
    ("run", Session::on_run),
    ("each", Session::on_each),
    ("shellfilter", Session::on_shellfilter),
    ("sshshell", Session::on_sshshell),
];

impl Session {
    // ---- The shell ----
    pub(super) fn on_shellopen(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let rows = req.params["rows"].as_u64().unwrap_or(24) as u16;
        let cols = req.params["cols"].as_u64().unwrap_or(80) as u16;
        if req.method == "shellopen" && !self.tabs.is_empty() {
            for sh in &mut self.shells {
                sh.resize(rows, cols);
            }
            return Ok(self.shell_reply());
        }
        let cwd = self.pane_mut(&which)?.cwd.clone();
        let id = self.new_shell(&cwd, rows, cols)?;
        self.tabs.push(ShellTab {
            root: shell::Node::Leaf(id), focus: id,
            sync: false, zoom: false, name: String::new(),
            sync_members: Default::default(),
        });
        self.shell_at = self.tabs.len() - 1;
        Ok(self.shell_reply())
    }

    // Split the focused pane. Shift+F8 side by side, Shift+F9 stacked
    // — the terminal build's two keys.
    pub(super) fn on_shellsplit(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let down = req.params["down"].as_bool().unwrap_or(false);
        let rows = req.params["rows"].as_u64().unwrap_or(24) as u16;
        let cols = req.params["cols"].as_u64().unwrap_or(80) as u16;
        let Some(tab) = self.tabs.get(self.shell_at) else {
            anyhow::bail!("シェルが開いていません");
        };
        let at = tab.focus;
        let cwd = self.pane_mut(&which)?.cwd.clone();
        let fresh = self.new_shell(&cwd, rows, cols)?;
        let tab = &mut self.tabs[self.shell_at];
        if !tab.root.split_at(at, fresh, down) {
            anyhow::bail!("分割できませんでした");
        }
        tab.focus = fresh;
        Ok(self.shell_reply())
    }

    // Drag the border the focused pane sits against.
    // Name this tab for what it is doing. An empty name puts the
    // number back.
    pub(super) fn on_shellrename(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let name = arg(req, "name");
        // A tab strip is a row of short labels; a long one would push
        // every other tab off the strip it is supposed to help read.
        if name.chars().count() > 24 {
            anyhow::bail!("名前は 24 文字までです");
        }
        let at = req.params["tab"].as_u64().map(|v| v as usize).unwrap_or(self.shell_at);
        let Some(tab) = self.tabs.get_mut(at) else {
            anyhow::bail!("そのタブはありません");
        };
        tab.name = name;
        Ok(self.shell_reply())
    }

    // A divider dragged to a place, rather than nudged in a
    // direction. `id` is the first leaf of the split's near half, and
    // `ratio` is where the boundary landed as a fraction of the split.
    pub(super) fn on_shellsetratio(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let id = req.params["id"].as_u64().unwrap_or(0);
        let down = req.params["down"].as_bool().unwrap_or(false);
        let to = req.params["ratio"].as_f64().unwrap_or(0.5) as f32;
        let Some(tab) = self.tabs.get_mut(self.shell_at) else {
            anyhow::bail!("シェルが開いていません");
        };
        let moved = tab.root.set_ratio(id, down, to);
        let mut reply = self.shell_reply();
        reply["moved"] = serde_json::Value::Bool(moved);
        Ok(reply)
    }

    pub(super) fn on_shellresizepane(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let wider = req.params["wider"].as_bool().unwrap_or(true);
        let down = req.params["down"].as_bool().unwrap_or(false);
        let Some(tab) = self.tabs.get_mut(self.shell_at) else {
            anyhow::bail!("シェルが開いていません");
        };
        let id = tab.focus;
        // Said rather than raised. "No inner split along this axis" is
        // not a failure — it is the case where the key means the
        // outer divider instead, which is what the terminal build
        // does with it (keys.rs `resize_split`). Bailing here made
        // the front end show an error for a key that had more to try.
        let moved = tab.root.resize(id, wider, down);
        let mut reply = self.shell_reply();
        reply["moved"] = serde_json::Value::Bool(moved);
        Ok(reply)
    }

    // Move the keyboard to the next pane of this tab.
    pub(super) fn on_shellfocus(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let step = req.params["step"].as_i64().unwrap_or(1);
        let at = req.params["at"].as_u64();
        let Some(tab) = self.tabs.get_mut(self.shell_at) else {
            anyhow::bail!("シェルが開いていません");
        };
        let mut ids = Vec::new();
        tab.root.leaves(&mut ids);
        match at.and_then(|n| ids.get(n as usize).copied()) {
            Some(id) => tab.focus = id,
            None if at.is_some() => anyhow::bail!("そのペインはありません"),
            None => {
                if let Some(now) = ids.iter().position(|id| *id == tab.focus) {
                    let n = ids.len() as i64;
                    tab.focus = ids[((now as i64 + step).rem_euclid(n)) as usize];
                }
            }
        }
        Ok(self.shell_reply())
    }

    // Close the focused pane; the last one closes the tab.
    pub(super) fn on_shellpaneclose(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        // Which pane: the focused one for Shift+F10, or a named one
        // when a shell has ended by itself. The same close either way
        // — a pane that is over is a pane that is over.
        let named = req.params["id"].as_u64();
        let owners: Vec<Vec<u64>> = self.tabs.iter().map(|t| {
            let mut ids = Vec::new();
            t.root.leaves(&mut ids);
            ids
        }).collect();
        // The rule, and why a miss is not "the focused tab", is in
        // `shell::tab_for_close` with its tests.
        let Some(at) = shell::tab_for_close(&owners, named, self.shell_at) else {
            if named.is_some() {
                // A pane that has already gone announcing that it has
                // gone. Nothing to do, and nothing to report.
                return Ok(self.shell_reply());
            }
            anyhow::bail!("シェルが開いていません");
        };
        if named.is_some() {
            self.shell_at = at;
        }
        let Some(tab) = self.tabs.get_mut(at) else {
            anyhow::bail!("シェルが開いていません");
        };
        let going = named.unwrap_or(tab.focus);
        if tab.root.close(going) {
            let mut ids = Vec::new();
            tab.root.leaves(&mut ids);
            tab.focus = ids[0];
            self.prune_shells();
            return Ok(self.shell_reply());
        }
        // It was the only pane: closing it closes the tab.
        self.tabs.remove(at);
        self.prune_shells();
        if self.tabs.is_empty() {
            return Ok(serde_json::json!({ "gone": true }));
        }
        self.shell_at = self.shell_at.min(self.tabs.len() - 1);
        Ok(self.shell_reply())
    }

    pub(super) fn on_shellinput(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let text = req.params["text"].as_str().unwrap_or("").to_string();
        let Some(tab) = self.tabs.get(self.shell_at) else {
            anyhow::bail!("シェルが開いていません");
        };
        // With sync on, every pane of this tab hears it.
        let targets: Vec<u64> = if tab.sync {
            let mut ids = Vec::new();
            tab.root.leaves(&mut ids);
            // The chosen members if any are set, otherwise every pane.
            if !tab.sync_members.is_empty() {
                ids.retain(|i| tab.sync_members.contains(i));
            }
            ids
        } else {
            vec![tab.focus]
        };
        for id in targets {
            if let Some(sh) = self.shells.iter().find(|s| s.id == id) {
                sh.write(text.as_bytes());
            }
        }
        Ok(serde_json::json!({}))
    }

    // Type into every pane of this tab at once, or stop.
    pub(super) fn on_shellpanezoom(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some(tab) = self.tabs.get_mut(self.shell_at) else {
            anyhow::bail!("シェルが開いていません");
        };
        tab.zoom = !tab.zoom;
        let on = tab.zoom;
        let mut reply = self.shell_reply();
        reply["zoom"] = serde_json::json!(on);
        Ok(reply)
    }

    // Write everything this pane shows (and will show) to a file.
    pub(super) fn on_shelllog(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let name = arg(req, "name");
        let dir = self.pane_cwd(req.params["pane"].as_str().unwrap_or("left"));
        let Some(sh) = self.shell_now() else {
            anyhow::bail!("シェルが開いていません");
        };
        if sh.is_logging() {
            let was = sh.log_path();
            sh.stop_log();
            return Ok(serde_json::json!({
                "stopped": was.map(|p| p.display().to_string()),
            }));
        }
        if name.is_empty() {
            anyhow::bail!("ログの名前がありません");
        }
        let at = dir.join(name);
        sh.start_log(&at)?;
        Ok(serde_json::json!({ "logging": at.display().to_string() }))
    }

    pub(super) fn on_shellsync(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some(tab) = self.tabs.get_mut(self.shell_at) else {
            anyhow::bail!("シェルが開いていません");
        };
        tab.sync = req.params["on"].as_bool().unwrap_or(!tab.sync);
        let on = tab.sync;
        // A fresh sync is all panes; the subset is chosen after.
        if !on {
            tab.sync_members.clear();
        }
        let mut reply = self.shell_reply();
        reply["sync"] = serde_json::json!(on);
        Ok(reply)
    }

    // Put this pane in the sync group, or take it out. With nobody
    // chosen the group is every pane, so the first pane picked is the
    // one that *narrows* it — cian-tui's `toggle_sync_member`.
    pub(super) fn on_shellsyncmember(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some(tab) = self.tabs.get_mut(self.shell_at) else {
            anyhow::bail!("シェルが開いていません");
        };
        let id = tab.focus;
        if !tab.sync_members.insert(id) {
            tab.sync_members.remove(&id);
        }
        let n = tab.sync_members.len();
        let mut reply = self.shell_reply();
        reply["members"] = serde_json::json!(n);
        Ok(reply)
    }

    pub(super) fn on_shellresize(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        // Each pane gets the size of *its* box, not the panel's — a
        // pane that thinks it is full width wraps its output at the
        // wrong column, which is the classic broken-split look.
        let (rows, cols) = (
            req.params["rows"].as_u64().unwrap_or(24) as f32,
            req.params["cols"].as_u64().unwrap_or(80) as f32,
        );
        for tab in &self.tabs {
            let mut places = Vec::new();
            tab.root.places(0.0, 0.0, 1.0, 1.0, &mut places);
            for (id, _, _, w, h) in places {
                if let Some(sh) = self.shells.iter_mut().find(|s| s.id == id) {
                    sh.resize(
                        ((rows * h) as u16).max(2),
                        ((cols * w) as u16).max(20),
                    );
                }
            }
        }
        Ok(serde_json::json!({}))
    }

    pub(super) fn on_shellscroll(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let lines = req.params["lines"].as_i64();
        let Some(sh) = self.shell_now() else {
            anyhow::bail!("シェルが開いていません");
        };
        match lines {
            Some(n) => sh.scroll(n as isize),
            None => sh.to_bottom(),
        }
        Ok(self.shell_reply())
    }

    pub(super) fn on_shellgo(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        if self.tabs.is_empty() {
            anyhow::bail!("シェルが開いていません");
        }
        let n = self.tabs.len() as i64;
        self.shell_at = match req.params["at"].as_i64() {
            Some(at) => at.rem_euclid(n) as usize,
            None => (self.shell_at as i64 + req.params["step"].as_i64().unwrap_or(1))
                .rem_euclid(n) as usize,
        };
        Ok(self.shell_reply())
    }

    pub(super) fn on_shellclose(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        if self.tabs.is_empty() {
            return Ok(serde_json::json!({ "gone": true }));
        }
        self.tabs.remove(self.shell_at);
        self.prune_shells();
        if self.tabs.is_empty() {
            return Ok(serde_json::json!({ "gone": true }));
        }
        self.shell_at = self.shell_at.min(self.tabs.len() - 1);
        Ok(self.shell_reply())
    }

    // Run a command in the shell, in this pane's directory.
    //
    // `%` is the selection, `%f` the file, `%d` the directory — the
    // terminal build's substitutions, so a command that works there
    // works here.
    pub(super) fn on_run(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let line = req.params["line"].as_str().unwrap_or("").to_string();
        if line.trim().is_empty() {
            anyhow::bail!("コマンドがありません");
        }
        let cwd = self.pane_mut(&which)?.cwd.clone();
        let paths = self.targets(&which).unwrap_or_default();
        let quoted: Vec<String> = paths.iter().map(|p| quote(&p.display().to_string())).collect();
        let file = paths.first().map(|p| quote(&p.display().to_string())).unwrap_or_default();
        let text = line
            .replace("%d", &quote(&cwd.display().to_string()))
            .replace("%f", &file)
            .replace('%', &quoted.join(" "));
        self.write_command(&text)?;
        Ok(serde_json::json!({ "sent": text }))
    }

    // One command per marked file. `{}` is the path — the terminal
    // build's `:each`.
    pub(super) fn on_each(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let line = req.params["line"].as_str().unwrap_or("").to_string();
        if !line.contains("{}") {
            anyhow::bail!("{{}} がありません（例: :each grep -l foo {{}}）");
        }
        let paths = self.targets(&which)?;
        for p in &paths {
            let one = line.replace("{}", &quote(&p.display().to_string()));
            self.write_command(&one)?;
        }
        Ok(serde_json::json!({ "ran": paths.len() }))
    }

    pub(super) fn on_shellfilter(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((path, file, _)) = self.open.as_ref() else {
            anyhow::bail!("開いているファイルがありません");
        };
        let line = req.params["cmd"].as_str().unwrap_or("").trim().to_string();
        if line.is_empty() {
            anyhow::bail!("コマンドがありません");
        }
        let lines: Vec<String> = lines_of(req).unwrap_or_else(|| file.lines.clone());
        // UTF-16 is the exception: nothing reads it on a pipe.
        let enc = match file.encoding {
            cian_core::viewer::TextEncoding::Utf16Le
            | cian_core::viewer::TextEncoding::Utf16Be => {
                cian_core::viewer::TextEncoding::Utf8
            }
            other => other,
        };
        let input = enc.encode(&(lines.join("\n") + "\n"));
        // The shell the panel below uses, read the same way it is read
        // there (main.rs:575) — a pipe typed here does what the same
        // pipe does down there.
        let shell = cian_pty::split_command(
            &cian_lua::load().options.shell.unwrap_or_else(cian_pty::default_shell),
        );
        let cwd = path.parent().unwrap_or(std::path::Path::new(".")).to_path_buf();
        let done = cian_core::proc::shell_filter(&shell, &line, &input, &cwd)?;
        if done.code != 0 {
            return Ok(serde_json::json!({
                "ok": false,
                "code": done.code,
                "err": done.err.lines().next().unwrap_or_default(),
            }));
        }
        let out = enc.decode(&done.out);
        let mut got: Vec<String> = out.split('\n').map(str::to_string).collect();
        // A command's output ends in a newline; that is the end of the
        // last line, not an empty line after it.
        if got.last().is_some_and(|l| l.is_empty()) {
            got.pop();
        }
        Ok(serde_json::json!({ "ok": true, "lines": got, "took": lines.len() }))
    }

    // ---- A server, in this pane ----
    //
    // Not a separate window or a transfer dialog: the rows are rows,
    // and `c`/`m` across to the other pane are an upload or a
    // download. That is the terminal build's arrangement and the
    // reason it is worth having at all.
    // The hosts init.lua declares, for the Shift+S picker. Names
    // only — whether a password is stored is a yes or a no, never the
    // password itself. Secrets do not travel to the window.
    // `:ssh` / Shift+S / メニューの「SSH接続」 — a **shell session on
    // the host**, which is what the terminal build has always meant by
    // it (`App::ssh_connect`, ssh.rs). The window used to answer the
    // same word by opening an SFTP listing in a pane, so the two
    // builds disagreed about what `:ssh` *was*: one gave you a prompt
    // on the far machine, the other gave you its files. Reported after
    // the first Windows session — "本来はシェルパネルでSSHするはずだ",
    // and quite right.
    //
    // The files are still one key away, and now under their own name:
    // `:sftp` opens a host from `init.lua` in the pane.
    pub(super) fn on_sshshell(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let rows = req.params["rows"].as_u64().unwrap_or(24) as u16;
        let cols = req.params["cols"].as_u64().unwrap_or(80) as u16;
        let cfg = cian_lua::load();
        let h = cfg
            .ssh_hosts
            .get(req.params["host"].as_u64().unwrap_or(0) as usize)
            .ok_or_else(|| anyhow::anyhow!("そのホストはありません"))?;
        let u = h
            .users
            .get(req.params["user"].as_u64().unwrap_or(0) as usize)
            .ok_or_else(|| anyhow::anyhow!("そのユーザはありません"))?;
        let line = cian_core::auth::ssh_command(&u.name, &h.host, h.port);
        let label = format!("{}@{}", u.name, h.name);
        // Resolved before the command is sent, so a slow `password_cmd`
        // cannot make us miss the prompt — the terminal build learned
        // this the same way.
        let secret = match (&u.password, &u.password_cmd) {
            (Some(p), _) => Some(p.clone()),
            (None, Some(cmd)) => {
                let out = cian_core::proc::quiet(if cfg!(windows) { "cmd" } else { "sh" })
                    .args(if cfg!(windows) { ["/C", cmd.as_str()] } else { ["-c", cmd.as_str()] })
                    .output()?;
                Some(String::from_utf8_lossy(&out.stdout).trim_end().to_string())
            }
            (None, None) => None,
        };
        // A panel that is not open yet is opened, rather than an error
        // saying so: "connect to this host" is not a request that
        // becomes invalid because no shell happens to be running.
        if self.tabs.is_empty() {
            let cwd = self.pane_mut(&which)?.cwd.clone();
            let id = self.new_shell(&cwd, rows, cols)?;
            self.tabs.push(ShellTab {
                root: shell::Node::Leaf(id), focus: id,
                sync: false, zoom: false, name: String::new(),
                sync_members: Default::default(),
            });
            self.shell_at = self.tabs.len() - 1;
        }
        if self.shell_now().is_none() {
            anyhow::bail!("シェルが開けませんでした");
        }
        self.write_command(&line)?;
        if let Some(secret) = secret {
            let Some(sh) = self.shell_now() else {
                anyhow::bail!("シェルが開けませんでした");
            };
            sh.arm_auth(secret);
        }
        let mut reply = self.shell_reply();
        reply["ran"] = serde_json::json!(line);
        reply["who"] = serde_json::json!(label);
        reply["keyed"] = serde_json::json!(u.password.is_none() && u.password_cmd.is_none());
        Ok(reply)
    }
}
