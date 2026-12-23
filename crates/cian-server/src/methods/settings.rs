//! エンジンが受け付ける要求のうち、設定（init.lua の読み書き・ショートカット・ブックマーク・マクロ・テーマ）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("settings", Session::on_settings),
    ("remember", Session::on_remember),
    ("shortcuts", Session::on_shortcuts),
    ("shortcutedit", Session::on_shortcutedit),
    ("bookmark", Session::on_bookmark),
    ("macros", Session::on_macros),
    ("macrorun", Session::on_macrorun),
    ("settings_read", Session::on_settings_read),
    ("settings_snips_read", Session::on_settings_snips_read),
    ("settings_snips_write", Session::on_settings_snips_write),
    ("settings_keys_read", Session::on_settings_keys_read),
    ("settings_keys_write", Session::on_settings_keys_write),
    ("settings_hosts_read", Session::on_settings_hosts_read),
    ("settings_hosts_write", Session::on_settings_hosts_write),
    ("settings_write", Session::on_settings_write),
    ("where", Session::on_where),
    ("diag", Session::on_diag),
    ("themes", Session::on_themes),
    ("ime", Session::on_ime),
];

impl Session {
    // 画面で選んだ配色や文字の大きさなど、次の起動でも使う値を返す。値は、端末版と同じ `state.toml` に保存してある。
    pub(super) fn on_settings(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        // `load()` は呼ぶたびに設定ファイルを読むため、1回だけ呼ぶ。
        let cfg = cian_lua::load();
        Ok(serde_json::json!({
            "look": cian_lua::state_get("gui_look"),
            // 配色の実際の背景色と明暗である。ウィンドウを開いた直後の背景と、OS のタイトルバーを、配色に合わせるために使う。
            "ground": ground_of(),
            "style": cian_lua::state_get("gui_editor"),
            // `cian.ime{}` の設定があるかである。設定があれば、端末版と同じく、モードに合わせて IME を切り替える。
            "ime": cfg.ime.is_some(),
            // ウィンドウ版の文字の大きさ（ピクセル）である。端末版の `font_level`（端末の文字の大きさ）とは別の値である。
            "font": cian_lua::state_get("gui_font"),
            "view": cian_lua::state_get("gui_view"),
            "hints": cian_lua::state_get("gui_hints"),
            // ウィンドウ版の、2本の仕切りの位置である。
            "main_pct": cian_lua::state_get("gui_main_pct"),
            "panes_pct": cian_lua::state_get("gui_panes_pct"),
            "theme": cian_lua::state_get("theme"),
            "cfg": config_json(&cfg),
            // init.lua で利用者が割り当てたキーである。端末版も同じ一覧を読む。
            "keymaps": cfg.keymaps
                .iter()
                .map(|(spec, action)| serde_json::json!({ "key": spec, "action": action }))
                .collect::<Vec<_>>(),
            // 設定ファイルのエラー（文法の誤り・読めないキーの指定など）である。画面に表示する。
            "config_errors": cfg.errors,
            "where": cian_lua::config_read_path("state.toml")
                .map(|p| p.display().to_string()),
            // 使用中の OS で使える機能である。メニューに、使えない項目を表示しないために使う。
            "os": {
                "open_with": cian_core::os::open_with_supported(),
                "properties": cian_core::os::properties_supported(),
                "file_manager": cian_core::os::file_manager_name(),
            },
            // 同期した SharePoint のライブラリの場所である。メニューに、Office の2つの項目を表示するかどうかを決めるために使う。
            "sharepoint": cian_core::office::SyncMap::from_pairs(&cfg.sharepoint)
                .iter()
                .map(|m| m.local.display().to_string())
                .collect::<Vec<_>>(),
        }))
    }

    pub(super) fn on_remember(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let key = req.params["key"].as_str().unwrap_or("");
        let value = req.params["value"].as_str().unwrap_or("");
        // `theme` は端末版と共通のキーである。ウィンドウ版で選んだ配色を、端末版でも使うためである。
        if !matches!(key,
            "gui_look" | "gui_editor" | "gui_font" | "gui_view" | "gui_hints"
            | "gui_main_pct" | "gui_panes_pct"
            | "theme")
        {
            anyhow::bail!("保存できない項目です: {key}");
        }
        // 書けなかった場合は、失敗を返す。返さないと、選んだ配色が次の起動で元に戻る理由を、
        // 利用者が知る方法が無いためである。エラーは状態行に表示される。
        let where_ = cian_lua::state_set(key, value).map_err(anyhow::Error::msg)?;
        Ok(serde_json::json!({
            "key": key, "value": value, "wrote": where_.display().to_string(),
        }))
    }

    pub(super) fn on_shortcuts(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let path = cian_lua::config_read_path("shortcuts.lua");
        let nodes = path
            .as_ref()
            .filter(|p| p.exists())
            .and_then(|p| cian_lua::shortcuts::load(p).ok())
            .unwrap_or_default();
        fn flatten(nodes: &[cian_lua::shortcuts::Node], depth: usize, out: &mut Vec<serde_json::Value>) {
            for n in nodes {
                // フォルダの中も含めて、上から順に番号を付ける。ウィンドウ版が、編集する項目を番号で指定するために使う。
                let at = out.len();
                out.push(serde_json::json!({
                    "at": at,
                    "name": n.name,
                    "target": n.target,
                    "depth": depth,
                    "group": n.children.is_some(),
                }));
                if let Some(kids) = &n.children {
                    flatten(kids, depth + 1, out);
                }
            }
        }
        let mut rows = Vec::new();
        flatten(&nodes, 0, &mut rows);
        Ok(serde_json::json!({
            "where": path.map(|p| p.display().to_string()),
            "rows": rows,
        }))
    }

    // ブックマークを編集する（名前の変更・行き先の変更・削除・フォルダの追加）。
    pub(super) fn on_shortcutedit(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let path = cian_lua::config_write_path("shortcuts.lua")
            .ok_or_else(|| anyhow::anyhow!("設定の保存場所が分かりません"))?;
        let mut nodes = if path.exists() {
            cian_lua::shortcuts::load(&path).unwrap_or_default()
        } else {
            Vec::new()
        };
        let want = req.params["at"].as_u64().map(|v| v as usize);
        let value = arg(req, "value");
        // 一覧を作るときと同じ順に数え、番号の項目を探す。
        fn at_mut<'a>(
            nodes: &'a mut [cian_lua::shortcuts::Node],
            want: usize,
            seen: &mut usize,
        ) -> Option<&'a mut cian_lua::shortcuts::Node> {
            for n in nodes.iter_mut() {
                if *seen == want {
                    return Some(n);
                }
                *seen += 1;
                if let Some(kids) = n.children.as_mut() {
                    if let Some(found) = at_mut(kids, want, seen) {
                        return Some(found);
                    }
                }
            }
            None
        }
        fn remove_at(
            nodes: &mut Vec<cian_lua::shortcuts::Node>,
            want: usize,
            seen: &mut usize,
        ) -> bool {
            for i in 0..nodes.len() {
                if *seen == want {
                    nodes.remove(i);
                    return true;
                }
                *seen += 1;
                if nodes[i].children.is_some() {
                    let mut kids = nodes[i].children.take().unwrap_or_default();
                    let hit = remove_at(&mut kids, want, seen);
                    nodes[i].children = Some(kids);
                    if hit {
                        return true;
                    }
                }
            }
            false
        }
        let said = match req.params["do"].as_str().unwrap_or("") {
            "group" => {
                if value.is_empty() {
                    anyhow::bail!("名前を入力してください");
                }
                nodes.push(cian_lua::shortcuts::Node {
                    name: value.clone(), target: None, children: Some(Vec::new()),
                });
                format!("{value} を作りました")
            }
            "rename" => {
                if value.is_empty() {
                    anyhow::bail!("名前を入力してください");
                }
                let Some(at) = want else { anyhow::bail!("変更する行が指定されていません") };
                let Some(n) = at_mut(&mut nodes, at, &mut 0) else {
                    anyhow::bail!("その行はありません")
                };
                n.name = value.clone();
                format!("名前を {value} に変更しました")
            }
            "target" => {
                let Some(at) = want else { anyhow::bail!("変更する行が指定されていません") };
                let Some(n) = at_mut(&mut nodes, at, &mut 0) else {
                    anyhow::bail!("その行はありません")
                };
                if n.children.is_some() {
                    anyhow::bail!("まとめには行き先を設定できません");
                }
                n.target = Some(value.clone());
                format!("行き先を {value} に変更しました")
            }
            "delete" => {
                let Some(at) = want else { anyhow::bail!("削除する行が指定されていません") };
                if !remove_at(&mut nodes, at, &mut 0) {
                    anyhow::bail!("その行はありません");
                }
                "削除しました".to_string()
            }
            other => anyhow::bail!("対応していない操作です: {other}"),
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&path, cian_lua::shortcuts::to_lua(&nodes))?;
        Ok(serde_json::json!({ "said": said }))
    }

    pub(super) fn on_bookmark(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        // 指定の場所か、ペインの今の場所をブックマークに足す。`path` は、履歴の画面から登録する場合に指定される。
        let cwd = match req.params["path"].as_str() {
            Some(p) if !p.is_empty() => std::path::PathBuf::from(p),
            _ => self.pane_mut(&which)?.cwd.clone(),
        };
        let name = arg(req, "name");
        let name = if name.is_empty() {
            cwd.file_name().map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| cwd.display().to_string())
        } else {
            name
        };
        let path = cian_lua::config_write_path("shortcuts.lua")
            .ok_or_else(|| anyhow::anyhow!("設定の保存場所が分かりません"))?;
        let mut nodes = if path.exists() {
            cian_lua::shortcuts::load(&path).unwrap_or_default()
        } else {
            Vec::new()
        };
        let target = cwd.display().to_string();
        if nodes.iter().any(|n| n.target.as_deref() == Some(target.as_str())) {
            anyhow::bail!("既に登録されています");
        }
        nodes.push(cian_lua::shortcuts::Node::leaf(name.clone(), target.clone()));
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&path, cian_lua::shortcuts::to_lua(&nodes))?;
        Ok(serde_json::json!({ "name": name, "target": target }))
    }

    // マクロの一覧を返す。
    pub(super) fn on_macros(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        // `macro.lua` と `macro/*.lua` の両方を読む。どちらの置き方もできるためである。
        let (list, err) = cian_lua::macros::load_all();
        let path = cian_lua::config_read_path("macro.lua");
        Ok(serde_json::json!({
            "where": path.map(|p| p.display().to_string()),
            // 読めなかったファイルを返す。一覧に出ないマクロがある理由を、画面に表示するために使う。
            "error": err,
            "macros": list.iter().map(|m| serde_json::json!({
                "name": m.name,
                "panes": m.panes.len(),
                "script": m.is_script(),
                "sync": m.sync,
            })).collect::<Vec<_>>(),
        }))
    }

    pub(super) fn on_macrorun(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let want = req.params["name"].as_str().unwrap_or("").to_string();
        let rows = req.params["rows"].as_u64().unwrap_or(24) as u16;
        let cols = req.params["cols"].as_u64().unwrap_or(80) as u16;
        let (list, err) = cian_lua::macros::load_all();
        let Some(mac) = list.into_iter().find(|m| m.name == want) else {
            if let Some(e) = err {
                anyhow::bail!("{want} が見つかりません（{e}）");
            }
            anyhow::bail!("{want} というマクロはありません");
        };
        // スクリプトマクロは、シェルを使わず、エンジンの中で実行して結果を返す。
        if mac.is_script() {
            return self.run_script_macro(&mac, &which);
        }
        let cwd = self.pane_mut(&which)?.cwd.clone();
        // マクロが指定した配置で、シェルのペインを作る。`from` は、分割の元にするペインの番号（1から数える）である。
        let mut made: Vec<u64> = Vec::new();
        let mut root: Option<shell::Node> = None;
        let mut opened = 0usize;
        for step in &mac.panes {
            let id = self.new_shell(&cwd, rows, cols)?;
            match &mut root {
                None => root = Some(shell::Node::Leaf(id)),
                Some(tree) => {
                    let from = step
                        .from
                        .and_then(|n| made.get(n.saturating_sub(1)).copied())
                        .unwrap_or_else(|| *made.last().unwrap());
                    let down = matches!(step.dir, cian_lua::macros::Split::Down);
                    tree.split_at(from, id, down);
                }
            }
            made.push(id);
            let sh = self.shells.last().unwrap();
            // コマンドとスクリプトの手順をワーカーで実行する。`expect` はプロンプトが出るまで待つため、エンジンで実行すると、ほかの要求を処理できなくなる。
            let cmd = step.cmd.clone();
            let steps = step.steps.clone();
            let handle = sh.handle();
            std::thread::spawn(move || play_steps(&handle, cmd, &steps));
            opened += 1;
        }
        let Some(root) = root else {
            anyhow::bail!("{want} にはペインがありません");
        };
        let focus = made[0];
        // タブに、マクロの名前を付ける。
        self.tabs.push(ShellTab {
            root, focus, sync: mac.sync, zoom: mac.zoom, name: mac.name.clone(),
            sync_members: Default::default(),
        });
        self.shell_at = self.tabs.len() - 1;
        let mut reply = self.shell_reply();
        reply["name"] = serde_json::json!(mac.name);
        reply["opened"] = serde_json::json!(opened);
        Ok(reply)
    }

    /// スクリプトマクロ（Lua でファイルを操作するもの）を実行し、`cx.message` の文とエラーを返す。
    /// 途中で失敗した場合も、ファイルを変えていればペインを読み直す。失敗する前の操作は、取り消されずに残るためである。
    fn run_script_macro(&mut self, mac: &cian_lua::macros::Macro, which: &str) -> anyhow::Result<serde_json::Value> {
        let want = &mac.name;
        let Some(src) = mac.script.clone() else {
            anyhow::bail!("{want} に実行する処理（run）がありません")
        };
        let dir = self.pane_mut(which)?.cwd.clone();
        let other = self.other_cwd(which);
        let marked = self.targets(which).unwrap_or_default();
        let cursor = self.selected(which).ok().map(|(p, ..)| p);
        let ctx = cian_lua::macro_script::Ctx { dir, other, marked, cursor };
        let outcome = cian_lua::macro_script::run(&src, want, ctx);
        if outcome.touched {
            self.left.now().reload()?;
            self.right.now().reload()?;
        }
        Ok(serde_json::json!({
            "script": true,
            "messages": outcome.messages,
            "error": outcome.error,
            "left": PaneView::of(self.left.get()),
            "right": PaneView::of(self.right.get()),
        }))
    }

    // 設定画面に表示する項目と値を返す。値の正本は `init.lua` で、設定画面のための別のファイルは作らない。
    // 項目の表は `cian_lua::settings_schema` にあり、`Options` と1対1であることを試験が確かめる。
    pub(super) fn on_settings_read(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let (path, text, bad) = cian_lua::settings_edit::read_init();
        let rows: Vec<serde_json::Value> = cian_lua::settings_schema::fields()
            .iter()
            .map(|f| {
                use cian_lua::settings_schema::Kind;
                // 選択の欄は `(init.lua に書く値, 画面に出す名前)` の組を持つ。例えば `powershell.exe` を「Windows PowerShell」と表示する。
                let (kind, choices) = match f.kind {
                    Kind::Text => ("text", vec![]),
                    Kind::Path => ("path", vec![]),
                    Kind::Bool => ("bool", vec![]),
                    Kind::Int => ("int", vec![]),
                    Kind::List => ("list", vec![]),
                    Kind::Choice(c) => (
                        "choice",
                        c.iter()
                            .map(|(v, label)| {
                                serde_json::json!({ "value": v, "label": label })
                            })
                            .collect::<Vec<_>>(),
                    ),
                };
                use cian_lua::settings_schema::Applies;
                serde_json::json!({
                    "name": f.name,
                    "kind": kind,
                    "choices": choices,
                    // 既定が1つの値に決まる場合は、既定の値を返す。画面が、既定の値を選択した状態で表示するために使う。
                    "default_value": f.default_value,
                    "applies": match f.applies {
                        Applies::Both => "both",
                        Applies::Tui => "tui",
                        Applies::Gui => "gui",
                    },
                    "default": { "en": f.default_en, "ja": f.default_ja },
                    "category": { "en": f.category_en, "ja": f.category_ja },
                    "label": { "en": f.label_en, "ja": f.label_ja },
                    "help": { "en": f.help_en, "ja": f.help_ja },
                    // `init.lua` に実際に書いてある値を返す。読み込んだ後の値を返すと、書いていない項目も設定済みに見えるためである。
                    "written": cian_lua::settings_edit::get_option_in(&text, f.name),
                })
            })
            .collect();
        // AI の設定は `set_option` ではなく `cian.ai{…}` に書くため、別に読む。
        let ai: serde_json::Map<String, serde_json::Value> =
            ["endpoint", "model", "auth_mode", "api_version", "api_key", "api_base_url", "python"]
                .iter()
                .map(|k| {
                    (
                        (*k).to_string(),
                        match cian_lua::settings_edit::get_field_in(&text, "ai", k) {
                            Some(v) => serde_json::Value::String(v),
                            None => serde_json::Value::Null,
                        },
                    )
                })
                .collect();
        // 設定画面で変更できない設定（ブックマーク・マクロ・配色など）の変更方法を返す。画面に無いと、設定できないと誤解されるためである。
        // 実装とのずれは `scripts/settingscover.py` が数える。
        let elsewhere: Vec<serde_json::Value> = cian_lua::settings_schema::elsewhere()
            .iter()
            .map(|e| {
                let at = cian_lua::config_read_path(e.file);
                serde_json::json!({
                    "file": e.file,
                    "what": { "en": e.what_en, "ja": e.what_ja },
                    "how": { "en": e.how_en, "ja": e.how_ja },
                    "path": at.as_ref().map(|p| p.display().to_string()),
                    "exists": at.as_ref().map(|p| p.exists()).unwrap_or(false),
                })
            })
            .collect();
        Ok(serde_json::json!({
            "path": path.as_ref().map(|p| p.display().to_string()),
            "writes": cian_lua::config_write_path("init.lua").map(|p| p.display().to_string()),
            "portable": cian_lua::is_portable(),
            "elsewhere": elsewhere,
            "exists": path.as_ref().map(|p| p.exists()).unwrap_or(false),
            // Lua として読めない場合は理由を返し、設定画面は保存を止める。読めないまま保存すると、書いてある設定が失われるためである。
            "error": bad,
            "text": text,
            "fields": rows,
            "ai": ai,
        }))
    }

    // スニペット（`Ctrl+Shift+Enter`・`:snip` でシェルへ送るコマンド）の一覧を返す。
    // スニペットは `init.lua` にだけ書く。
    pub(super) fn on_settings_snips_read(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let (path, write_to) = cian_lua::settings_snips::snip_files();
        let text = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .or_else(|| {
                write_to.as_ref().and_then(|p| std::fs::read_to_string(p).ok())
            })
            .unwrap_or_default();
        Ok(serde_json::json!({
            "path": path.as_ref().map(|p| p.display().to_string()),
            "writes": write_to.as_ref().map(|p| p.display().to_string()),
            "error": cian_lua::settings_edit::syntax_error(&text),
            "snips": cian_lua::settings_snips::snips_in(&text)
                .iter()
                .map(|s| {
                    serde_json::json!({
                        "name": s.name,
                        "cmd": s.cmd,
                        "enter": s.enter,
                        "confirm": s.confirm,
                    })
                })
                .collect::<Vec<_>>(),
        }))
    }

    pub(super) fn on_settings_snips_write(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let (path, write_to) = cian_lua::settings_snips::snip_files();
        let Some(write_to) = write_to else {
            anyhow::bail!("書き込み先が分かりません");
        };
        let mut out = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .or_else(|| std::fs::read_to_string(&write_to).ok())
            .unwrap_or_default();
        if let Some(why) = cian_lua::settings_edit::syntax_error(&out) {
            anyhow::bail!("init.lua が Lua として読めません。直してから保存してください: {why}");
        }
        // `enter` と `confirm` がファイルに書いてあったかを調べる。書いてあった項目は、既定と同じ値でも書き戻すためである。
        let before = cian_lua::settings_snips::snips_in(&out);
        for change in req.params["snips"].as_array().cloned().unwrap_or_default() {
            let Some(name) = change["name"].as_str() else { continue };
            let row = change["row"].as_object().map(|r| {
                let s = |k: &str| r.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                let b = |k: &str, d: bool| {
                    r.get(k).and_then(|v| v.as_bool()).unwrap_or(d)
                };
                let was = before.iter().find(|x| x.name == name);
                cian_lua::settings_snips::Snip {
                    name: s("name"),
                    cmd: s("cmd"),
                    enter: b("enter", true),
                    confirm: b("confirm", false),
                    wrote_enter: was.map(|w| w.wrote_enter).unwrap_or(false),
                    wrote_confirm: was.map(|w| w.wrote_confirm).unwrap_or(false),
                }
            });
            if let Some(r) = &row {
                if r.name.trim().is_empty() || r.cmd.trim().is_empty() {
                    anyhow::bail!("名前とコマンドの両方を入力してください");
                }
            }
            out = cian_lua::settings_snips::set_snip_in(&out, name, row.as_ref());
        }
        if let Some(why) = cian_lua::settings_edit::syntax_error(&out) {
            anyhow::bail!("保存する内容が Lua として読めないため、保存しませんでした: {why}");
        }
        cian_lua::settings_edit::write_init(&write_to, &out)
            .map_err(|e| anyhow::anyhow!("{}: {e}", write_to.display()))?;
        Ok(serde_json::json!({
            "path": write_to.display().to_string(),
            "backup": write_to.with_extension("lua.bak").display().to_string(),
        }))
    }

    // 設定画面に表示する、キーを割り当てられる動作と、利用者の割り当ての一覧を返す。
    // 割り当てたキーは既定のキーより優先され、割り当てていないキーは既定のまま動作する。
    pub(super) fn on_settings_keys_read(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let (path, write_to) = cian_lua::settings_keymap::keymap_files();
        let text = path
            .as_ref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        let bound = cian_lua::settings_keymap::keymaps_in(&text);
        Ok(serde_json::json!({
            "path": path.as_ref().map(|p| p.display().to_string()),
            "writes": write_to.as_ref().map(|p| p.display().to_string()),
            "error": cian_lua::settings_edit::syntax_error(&text),
            "binds": cian_lua::settings_keymap::binds()
                .iter()
                .map(|b| {
                    serde_json::json!({
                        "action": b.action,
                        "label": { "en": b.label_en, "ja": b.label_ja },
                        // 利用者が割り当てたキーだけを返す。既定のキーは `keys.rs` にしか無く、複製すると食い違うためである。既定のキーは `?` で表示できる。
                        "key": bound
                            .iter()
                            .rev()
                            .find(|(_, a)| a == b.action)
                            .map(|(k, _)| k.clone()),
                    })
                })
                .collect::<Vec<_>>(),
        }))
    }

    pub(super) fn on_settings_keys_write(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let (path, write_to) = cian_lua::settings_keymap::keymap_files();
        let Some(write_to) = write_to else {
            anyhow::bail!("書き込み先が分かりません");
        };
        let fresh = path.is_none() && !write_to.exists();
        let mut out = match &path {
            Some(p) => std::fs::read_to_string(p).unwrap_or_default(),
            None => std::fs::read_to_string(&write_to)
                .unwrap_or_else(|_| cian_lua::settings_keymap::keymap_head()),
        };
        if let Some(why) = cian_lua::settings_edit::syntax_error(&out) {
            anyhow::bail!("設定が Lua として読めません。直してから保存してください: {why}");
        }
        let known: Vec<&str> =
            cian_lua::settings_keymap::binds().iter().map(|b| b.action).collect();
        for change in req.params["keys"].as_array().cloned().unwrap_or_default() {
            let Some(action) = change["action"].as_str() else { continue };
            if !known.contains(&action) {
                anyhow::bail!("対応していない動作です: {action}");
            }
            let key = change["key"].as_str().filter(|k| !k.trim().is_empty());
            // `cian.set_keymap` は、1文字か、修飾キーと1文字の組だけを受け付ける。ほかの指定は起動時に適用されないため、保存の前に断る。
            if let Some(k) = key {
                let last = k.rsplit('+').next().unwrap_or("");
                if last.chars().count() != 1 || k.ends_with('+') {
                    anyhow::bail!("このキーは割り当てられません（1文字か、修飾キー＋1文字）: {k}");
                }
            }
            out = cian_lua::settings_keymap::set_keymap_in(&out, action, key);
        }
        if let Some(why) = cian_lua::settings_edit::syntax_error(&out) {
            anyhow::bail!("保存する内容が Lua として読めないため、保存しませんでした: {why}");
        }
        cian_lua::settings_edit::write_init(&write_to, &out)
            .map_err(|e| anyhow::anyhow!("{}: {e}", write_to.display()))?;
        Ok(serde_json::json!({
            "path": write_to.display().to_string(),
            "backup": (!fresh)
                .then(|| write_to.with_extension("lua.bak").display().to_string()),
            "created": fresh,
        }))
    }

    // 設定画面に表示する SSH ホストの一覧を返す。`cian.ssh{…}` は、`init.lua` と `ssh.lua` のどちらにも書ける。
    // 保存するときは、既に書いてある方のファイルに書く。ホストの設定が、2つのファイルに分かれないようにするためである。
    pub(super) fn on_settings_hosts_read(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let (path, _, bad, rows) = cian_lua::settings_ssh::read_hosts();
        let write_to = cian_lua::settings_ssh::write_target();
        Ok(serde_json::json!({
            "path": path.as_ref().map(|p| p.display().to_string()),
            "writes": write_to.as_ref().map(|p| p.display().to_string()),
            "error": bad,
            // ファイルをほかの利用者も読めるかを返す。平文のパスワードが読まれる危険を、画面で警告するためである。Windows では確かめない。
            "world_readable": write_to
                .as_ref()
                .map(|p| cian_lua::settings_ssh::world_readable(p))
                .unwrap_or(false),
            "hosts": rows
                .iter()
                .map(|h| {
                    serde_json::json!({
                        "name": h.name,
                        "host": h.host,
                        "port": h.port,
                        "notes": h.notes,
                        // `users` は、書いてある文字のまま返す。画面は表示するだけで変更させない。鍵やパスワードの指定を失わないためである。
                        "users": h.users,
                    })
                })
                .collect::<Vec<_>>(),
        }))
    }

    // ホストを追加・変更・削除する。`row` が無ければ削除する。
    pub(super) fn on_settings_hosts_write(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let (path, text, bad, _) = cian_lua::settings_ssh::read_hosts();
        if let Some(why) = bad {
            anyhow::bail!("設定が Lua として読めません。直してから保存してください: {why}");
        }
        let Some(write_to) = cian_lua::settings_ssh::write_target() else {
            anyhow::bail!("書き込み先が分かりません");
        };
        // `cian.ssh{}` がどのファイルにも無い場合は、`ssh.lua` に書く。`ssh.lua` も無い場合は、先頭に説明を付けて新しく作る。
        let fresh = path.is_none() && !write_to.exists();
        let mut out = match path {
            Some(_) => text,
            None => std::fs::read_to_string(&write_to)
                .unwrap_or_else(|_| cian_lua::settings_ssh::ssh_head()),
        };
        for change in req.params["hosts"].as_array().cloned().unwrap_or_default() {
            let Some(name) = change["name"].as_str() else { continue };
            let row = change["row"].as_object().map(|r| {
                let s = |k: &str| {
                    r.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string()
                };
                cian_lua::settings_ssh::HostRow {
                    name: s("name"),
                    host: s("host"),
                    port: s("port"),
                    notes: s("notes"),
                    users: s("users"),
                }
            });
            if let Some(r) = &row {
                if r.name.trim().is_empty() || r.host.trim().is_empty() {
                    anyhow::bail!("名前とアドレスの両方を入力してください");
                }
            }
            out = cian_lua::settings_ssh::set_host_in(&out, name, row.as_ref());
        }
        // 保存の結果が Lua として読めない場合は、書かずに断る。
        if let Some(why) = cian_lua::settings_edit::syntax_error(&out) {
            anyhow::bail!("保存する内容が Lua として読めないため、保存しませんでした: {why}");
        }
        cian_lua::settings_edit::write_init(&write_to, &out)
            .map_err(|e| anyhow::anyhow!("{}: {e}", write_to.display()))?;
        // 新しく作った場合は、ほかの利用者が読めない権限に変える。パスワードを書けるファイルのためである。
        if fresh {
            cian_lua::settings_ssh::tighten(&write_to);
        }
        Ok(serde_json::json!({
            "path": write_to.display().to_string(),
            // 直前の内容を残した `.bak` の場所を返す。新しく作った場合は `.bak` が無いため返さない。
            "backup": (!fresh)
                .then(|| write_to.with_extension("lua.bak").display().to_string()),
            "created": fresh,
        }))
    }

    // 変更した項目の行だけを書き換えて保存する。ほかの行・説明・`if`・並び順は、元のまま残る。
    pub(super) fn on_settings_write(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let (path, text, bad) = cian_lua::settings_edit::read_init();
        if let Some(why) = bad {
            anyhow::bail!("init.lua が Lua として読めません。直してから保存してください: {why}");
        }
        let Some(write_to) = cian_lua::config_write_path("init.lua") else {
            anyhow::bail!("init.lua の書き込み先が分かりません");
        };
        let mut out = text;
        // `[{ "name": "tab_width", "value": "8" }]` の形で受け取る。value が null の場合は、行をコメントに戻す。
        for change in req.params["set"].as_array().cloned().unwrap_or_default() {
            let Some(name) = change["name"].as_str() else { continue };
            let Some(field) = cian_lua::settings_schema::fields()
                .iter()
                .find(|f| f.name == name)
            else {
                anyhow::bail!("対応していない設定です: {name}");
            };
            let lua = change["value"]
                .as_str()
                .and_then(|v| cian_lua::settings_schema::to_lua(field.kind, v));
            out = cian_lua::settings_edit::set_option_in(&out, name, lua.as_deref());
        }
        // AI の項目は、`endpoint` も鍵もすべて Lua の文字列のため、引用符で囲んで書く。
        for change in req.params["ai"].as_array().cloned().unwrap_or_default() {
            let Some(key) = change["key"].as_str() else { continue };
            let lua = change["value"].as_str().and_then(|v| {
                cian_lua::settings_schema::to_lua(
                    cian_lua::settings_schema::Kind::Text,
                    v,
                )
            });
            out = cian_lua::settings_edit::set_field_in(&out, "ai", key, lua.as_deref());
        }
        // 書き込む前に、Lua として読めるかを確かめる。読めない init.lua を保存しないためである。
        if let Some(why) = cian_lua::settings_edit::syntax_error(&out) {
            anyhow::bail!("保存する内容が Lua として読めないため、保存しませんでした: {why}");
        }
        cian_lua::settings_edit::write_init(&write_to, &out)
            .map_err(|e| anyhow::anyhow!("{}: {e}", write_to.display()))?;
        Ok(serde_json::json!({
            "path": write_to.display().to_string(),
            "backup": write_to.with_extension("lua.bak").display().to_string(),
            "was": path.map(|p| p.display().to_string()),
        }))
    }

    // cian が設定を読み書きする場所を返す（`:where`）。exe の隣のファイルが優先されるため、設定が適用されない場合の確認に使う。
    pub(super) fn on_where(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::json!({
            "config": cian_lua::config_read_path("init.lua").map(|p| p.display().to_string()),
            "state": cian_lua::config_read_path("state.toml").map(|p| p.display().to_string()),
            "shortcuts": cian_lua::config_read_path("shortcuts.lua").map(|p| p.display().to_string()),
            "macros": cian_lua::config_read_path("macro.lua").map(|p| p.display().to_string()),
            "writes": cian_lua::config_write_path("init.lua").map(|p| p.display().to_string()),
            // エンジンのビルドを返す。版番号は次の版まで変わらないため、`:version` は commit と時刻も表示する。
            "version": env!("CARGO_PKG_VERSION"),
            "commit": env!("CIAN_COMMIT"),
            "built_at": env!("CIAN_BUILT_AT").parse::<i64>().unwrap_or(0),
        }))
    }

    // `:log` の要求を処理する。ビルドと設定ファイルの場所を返し、診断のログを開始・停止する。`log` はコミットのログが使うため、名前は `diag` にする。
    // 設定ファイルの一覧は、端末版と同じ `cian_lua::CONFIG_FILES` から作る。
    pub(super) fn on_diag(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let action = req.params["action"].as_str().unwrap_or("").trim().to_string();
        let message = match action.as_str() {
            "" => None,
            "off" => Some(match cian_core::log::stop() {
                Some(p) => format!("log off — {}", p.display()),
                None => "the log was already off".to_string(),
            }),
            other => {
                let asked = (other != "on").then(|| std::path::PathBuf::from(other));
                Some(match cian_core::log::start(asked.as_deref()) {
                    Ok(p) => format!("log on → {}", p.display()),
                    Err(e) => format!("log: {e}"),
                })
            }
        };
        let files: Vec<serde_json::Value> = cian_lua::CONFIG_FILES
            .iter()
            .map(|name| {
                let p = cian_lua::config_read_path(name);
                serde_json::json!({
                    "name": name,
                    "path": p.as_ref().map(|p| p.display().to_string()),
                    "present": p.as_ref().map(|p| p.exists()).unwrap_or(false),
                })
            })
            .collect();
        // 同じ内容を、端末版と同じ名前のファイルに保存する。不具合を報告するときに、利用者がファイルを送れるようにするためである。
        let mut plain = vec![
            format!("cian {} ({})", env!("CARGO_PKG_VERSION"), env!("CIAN_COMMIT")),
            format!("portable: {}", cian_lua::is_portable()),
            format!(
                "log: {}",
                cian_core::log::destination()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "off".into())
            ),
            String::new(),
        ];
        for f in &files {
            plain.push(format!(
                "{}: {}{}",
                f["name"].as_str().unwrap_or(""),
                f["path"].as_str().unwrap_or("(unresolved)"),
                if f["present"].as_bool().unwrap_or(false) { "" } else { "  (not present)" },
            ));
        }
        // 時間のかかった要求も、保存するファイルに入れる。画面が固まったという
        // 報告を受けたときに、原因の要求を調べるためである。
        let slow: Vec<serde_json::Value> = self
            .slow
            .iter()
            .map(|(m, ms)| serde_json::json!({ "method": m, "ms": ms }))
            .collect();
        if slow.is_empty() {
            plain.push(String::new());
            plain.push(format!("slow requests (over {}ms): none", Session::SLOW_MS));
        } else {
            plain.push(String::new());
            plain.push(format!("slow requests (over {}ms), newest first:", Session::SLOW_MS));
            for (m, ms) in &self.slow {
                plain.push(format!("  {m}: {ms}ms"));
            }
        }
        let report_file = std::env::temp_dir().join("cian-state.txt");
        let saved = std::fs::write(&report_file, plain.join("\n") + "\n")
            .ok()
            .map(|()| report_file.display().to_string());

        Ok(serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "commit": env!("CIAN_COMMIT"),
            "built_at": env!("CIAN_BUILT_AT").parse::<i64>().unwrap_or(0),
            "portable": cian_lua::is_portable(),
            "saved": saved,
            "slow": slow,
            "files": files,
            // 実際のログの保存先を返す。指定された場所に書けない場合は、一時ディレクトリに書くためである。
            "log": cian_core::log::destination().map(|p| p.display().to_string()),
            "default_log": cian_core::log::default_path().display().to_string(),
            "exe_dir": cian_lua::exe_dir().map(|p| p.display().to_string()),
            "config_dir": cian_lua::user_config_dir().map(|p| p.display().to_string()),
            "home": std::env::var("HOME").ok(),
            "userprofile": std::env::var("USERPROFILE").ok(),
            "message": message,
        }))
    }

    pub(super) fn on_themes(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::json!({
            "now": cian_lua::state_get("theme"),
            // ペインの背景の候補を、端末版と同じ表から返す。先頭の `null` は、配色の背景に戻す選択肢である。
            "grounds": cian_core::theme::PANE_BG_PRESETS
                .iter()
                .map(|(name, rgb)| serde_json::json!({
                    "name": name,
                    "color": rgb.map(|c| format!("#{c:06x}")),
                }))
                .collect::<Vec<_>>(),
            "list": cian_core::theme::PRESETS
                .iter()
                .map(|(name, s)| serde_json::json!({
                    "name": name,
                    "light": s.is_light(),
                    "bg": format!("#{:06x}", s.bg),
                    "fg": format!("#{:06x}", s.fg),
                    "dim": format!("#{:06x}", s.dim),
                    "border": format!("#{:06x}", s.border),
                    "accent": format!("#{:06x}", s.accent),
                    "sel": format!("#{:06x}", s.sel),
                    "visual": format!("#{:06x}", s.visual),
                    "mark": format!("#{:06x}", s.mark),
                    "popup": format!("#{:06x}", s.popup),
                    "status": format!("#{:06x}", s.status),
                    "blue": format!("#{:06x}", s.blue),
                    "yellow": format!("#{:06x}", s.yellow),
                    "cyan": format!("#{:06x}", s.cyan),
                    "magenta": format!("#{:06x}", s.magenta),
                    "red": format!("#{:06x}", s.red),
                    "green": format!("#{:06x}", s.green),
                    "doc": format!("#{:06x}", s.doc),
                    // アクセントの色の上に置く文字の色である。端末版と同じ関数で決める。
                    "on_accent": format!("#{:06x}", cian_core::theme::readable_on(s.accent)),
                    "on_sel": format!("#{:06x}", cian_core::theme::readable_on(s.sel)),
                    "accent_dim": format!("#{:06x}", cian_core::theme::toward(s.accent, s.bg, 0.85)),
                }))
                .collect::<Vec<_>>(),
        }))
    }

    // IME を切り替える。ノーマルモードで IME が有効なままだと、`j` がかなになりカーソルが動かないためである。
    // `cian.ime{…}` が指定するツールを使う。`do` が `off` なら IME を切り、`restore` なら元に戻し、指定が無ければ今の状態を返す。
    pub(super) fn on_ime(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = cian_lua::load();
        let Some(ime) = cfg.ime else {
            anyhow::bail!("IME 連携が設定されていません（init.lua の cian.ime{{…}}）");
        };
        let run = |cmd: &str| -> anyhow::Result<String> {
            let out = cian_core::proc::shell(cmd).output()?;
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        };
        match req.params["do"].as_str().unwrap_or("") {
            // 今の入力ソースを記録してから、IME を使わない入力ソースへ切り替える。
            "off" => {
                let Some(off) = ime.off.clone() else {
                    anyhow::bail!("off の入力ソースが設定されていません（cian.ime{{ off = … }}）");
                };
                if let Some(q) = ime.query_cmd() {
                    let now = run(&q)?;
                    if !now.is_empty() && now != off {
                        self.ime_saved = Some(now);
                    }
                }
                if let Some(cmd) = ime.set_cmd(&off) {
                    run(&cmd)?;
                }
                Ok(serde_json::json!({ "off": true }))
            }
            // 文字を入力する場面で、記録しておいた入力ソースに戻す。
            "restore" => {
                if let Some(saved) = self.ime_saved.take() {
                    if let Some(cmd) = ime.set_cmd(&saved) {
                        run(&cmd)?;
                    }
                    return Ok(serde_json::json!({ "restored": saved }));
                }
                Ok(serde_json::json!({ "restored": serde_json::Value::Null }))
            }
            _ => Ok(serde_json::json!({
                "configured": true,
                "current": ime.query_cmd().and_then(|q| run(&q).ok()),
            })),
        }
    }
}

/// レイアウトマクロで開いた1つのシェルで、コマンドと、続く手順（送信・待機・文字が表示されるまでの待機）を順に実行する。
/// 待つ手順がありエンジンを止めてしまうため、別のスレッドで呼ぶ。
fn play_steps(handle: &shell::Handle, cmd: Option<String>, steps: &[cian_lua::macros::Step]) {
    if let Some(cmd) = cmd {
        handle.write(cmd.as_bytes());
        handle.write(cian_core::shellwhere::ENTER);
    }
    for s in steps {
        match s {
            cian_lua::macros::Step::Send(line) => {
                handle.write(line.as_bytes());
                handle.write(cian_core::shellwhere::ENTER);
            }
            cian_lua::macros::Step::Wait(secs) => {
                std::thread::sleep(std::time::Duration::from_secs_f64(*secs));
            }
            cian_lua::macros::Step::Expect { text, timeout } => {
                handle.wait_for(text, *timeout);
            }
        }
    }
}

/// init.lua に利用者が書いた設定のうち、ウィンドウ版が読むものを画面に送る形にする。
/// `ai`・`snippets`・`ssh_hosts`・`macros` は、設定があるかだけを送る。メニューに項目を表示するかを決めるためである。
fn config_json(cfg: &cian_lua::Config) -> serde_json::Value {
    serde_json::json!({
        "home": cfg.options.home,
        "editor": cfg.options.editor,
        "shell": cfg.options.shell,
        "view": cfg.options.view,
        "key_hints": cfg.options.key_hints,
        "edit_style": cfg.options.edit_style,
        "show_hidden": cfg.options.show_hidden,
        "tab_width": cfg.options.tab_width,
        // `cian.font{ face = "…" }` である。書かれた名前をそのまま渡す。実際に使われた書体は `:version` が表示する。
        "font_face": cfg.font.as_ref().and_then(|f| f.face.clone()),
        "lang": cfg.options.lang,
        "notify": cfg.options.notify,
        "notify_min_secs": cfg.options.notify_min_secs,
        "preview": cfg.options.preview,
        "transfer_limit": cfg.options.transfer_limit,
        "ai": cfg.ai.is_some(),
        "snippets": !cfg.snippets.is_empty(),
        "ssh_hosts": !cfg.ssh_hosts.is_empty(),
        "macros": cian_lua::config_read_path("macro.lua")
            .as_ref()
            .filter(|p| p.exists())
            .and_then(|p| cian_lua::macros::load(p).ok())
            .map(|m| !m.is_empty())
            .unwrap_or(false),
    })
}
