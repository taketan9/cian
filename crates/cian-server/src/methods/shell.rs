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

    // フォーカスのあるペインを分割する。端末版と同じく、Shift+F8 で左右に、Shift+F9 で上下に分ける。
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

    // タブに名前を付ける。空の名前を指定すると、番号の表示に戻る。
    pub(super) fn on_shellrename(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let name = arg(req, "name");
        // 長い名前を付けると、ほかのタブを表示する幅が足りなくなるため、長さを制限する。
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

    // 仕切りを、ドラッグされた位置へ動かす。`id` は仕切りの左か上の最初のペイン、`ratio` は分割した範囲の中での位置の割合である。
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
        // 動かせる仕切りが無い場合は、エラーにせず `moved` を false にして返す。
        let moved = tab.root.resize(id, wider, down);
        let mut reply = self.shell_reply();
        reply["moved"] = serde_json::Value::Bool(moved);
        Ok(reply)
    }

    // キーボードの入力先を、タブの次のペインへ移す。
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

    // フォーカスのあるペインを閉じる。最後のペインを閉じるとタブも閉じる。
    pub(super) fn on_shellpaneclose(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        // 閉じるペインは、Shift+F10 ではフォーカスのあるペイン、シェルが終了した場合は `id` で指定されたペインである。
        let named = req.params["id"].as_u64();
        let owners: Vec<Vec<u64>> = self.tabs.iter().map(|t| {
            let mut ids = Vec::new();
            t.root.leaves(&mut ids);
            ids
        }).collect();
        // ペインが見つからない場合に、フォーカスのタブを閉じてはいけない。理由は `shell::tab_for_close` の説明にある。
        let Some(at) = shell::tab_for_close(&owners, named, self.shell_at) else {
            if named.is_some() {
                // 既に閉じたペインの、終了の通知が後から届いた場合である。何もしない。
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
        // 最後のペインだった場合は、ペインを閉じるとタブも閉じる。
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
        // シンクロ入力が有効な場合は、タブの全ペインに入力を送る。
        let targets: Vec<u64> = if tab.sync {
            let mut ids = Vec::new();
            tab.root.leaves(&mut ids);
            // 対象のペインを選んである場合は、選んだペインだけに送る。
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

    // フォーカスのあるペインの、拡大と解除を切り替える。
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

    // ペインの今の画面と以後の出力を、ファイルに記録する。記録中にもう一度呼ぶと止める。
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
            anyhow::bail!("ログの名前を入力してください");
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
        // シンクロ入力を切ったときは、選んだ対象も消す。次に始めた直後は、全ペインが対象になる。
        if !on {
            tab.sync_members.clear();
        }
        let mut reply = self.shell_reply();
        reply["sync"] = serde_json::json!(on);
        Ok(reply)
    }

    // フォーカスのあるペインを、シンクロ入力の対象に入れるか、対象から外す。1つも選んでいない場合は、全ペインが対象である。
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
        // 各ペインには、パネルではなくペイン自身の枠の大きさを渡す。パネル全体の幅を渡すと、出力がペインの幅で折り返されないためである。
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

    // ペインのディレクトリで、シェルのコマンドを実行する。置き換えは端末版と同じで、`%` は選択、`%f` はファイル、`%d` はディレクトリである。
    pub(super) fn on_run(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let line = req.params["line"].as_str().unwrap_or("").to_string();
        if line.trim().is_empty() {
            anyhow::bail!("コマンドを入力してください");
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

    // マークした各ファイルに、コマンドを1つずつ実行する（端末版の `:each`）。`{}` はパスに置き換える。
    pub(super) fn on_each(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let line = req.params["line"].as_str().unwrap_or("").to_string();
        if !line.contains("{}") {
            anyhow::bail!("ファイル名を入れる位置に {{}} を書いてください（例: :each grep -l foo {{}}）");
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
            anyhow::bail!("コマンドを入力してください");
        }
        let lines: Vec<String> = lines_of(req).unwrap_or_else(|| file.lines.clone());
        // UTF-16 のファイルは UTF-8 に変換して渡す。UTF-16 の入力を扱えるコマンドが、ほとんど無いためである。
        let enc = match file.encoding {
            cian_core::viewer::TextEncoding::Utf16Le
            | cian_core::viewer::TextEncoding::Utf16Be => {
                cian_core::viewer::TextEncoding::Utf8
            }
            other => other,
        };
        let input = enc.encode(&(lines.join("\n") + "\n"));
        // シェルパネルと同じシェルで実行する。パイプなどの書き方が、シェルパネルで入力した場合と同じ動作になるためである。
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
        // 出力の末尾の改行によってできる、空の最後の行を取り除く。
        if got.last().is_some_and(|l| l.is_empty()) {
            got.pop();
        }
        Ok(serde_json::json!({ "ok": true, "lines": got, "took": lines.len() }))
    }

    // `:ssh`・Shift+S・メニューの「SSH接続」は、ホストへのシェルのセッションをペインに開く（端末版の `App::ssh_connect` と同じ）。
    // ホストのファイルの一覧をペインに表示するコマンドは、`:sftp` である。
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
            .ok_or_else(|| anyhow::anyhow!("そのユーザーはありません"))?;
        let line = cian_core::auth::ssh_command(&u.name, &h.host, h.port);
        let label = format!("{}@{}", u.name, h.name);
        if let Some(sh) = self.shell_now() {
            sh.begin_ssh()?;
        }
        // パスワードは `ssh` を実行する前に用意する。後から用意すると、`password_cmd` が遅い場合に、入力の要求に間に合わないためである。
        let secret = match (&u.password, &u.password_cmd) {
            (Some(p), _) => Some(p.clone()),
            // 失敗した場合は、端末版と同じく、パスワードを用意せずに接続する。利用者がシェルで入力できるためである。
            (None, Some(cmd)) => cian_lua::run_password_cmd(cmd).ok(),
            (None, None) => None,
        };
        // シェルパネルが開いていない場合は、エラーにせず、新しく開いて接続する。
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
            anyhow::bail!("シェルを開けませんでした");
        }
        self.write_command(&line)?;
        let keyed = secret.is_none();
        if let Some(secret) = secret {
            let Some(sh) = self.shell_now() else {
                anyhow::bail!("シェルを開けませんでした");
            };
            sh.arm_auth(secret);
        }
        let mut reply = self.shell_reply();
        reply["ran"] = serde_json::json!(line);
        reply["who"] = serde_json::json!(label);
        reply["keyed"] = serde_json::json!(keyed);
        Ok(reply)
    }
}
