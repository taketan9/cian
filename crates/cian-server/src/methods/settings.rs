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
    // ---- What is remembered between sessions ----
    //
    // The terminal build's own state file, not a second one. A look
    // chosen in the window and not in the terminal would be two
    // programs wearing one name. `init.lua` stays untouched: it is
    // written by hand and read as code, and a program that rewrote it
    // would be reformatting somebody's comments.
    pub(super) fn on_settings(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        // Read once: `load()` opens and parses the files, and asking
        // it twice in one reply would be two answers to one question.
        let cfg = cian_lua::load();
        Ok(serde_json::json!({
        "look": cian_lua::state_get("gui_look"),
        // The palette's actual ground, and which way round it is.
        //
        // **`main.js` kept a table of three grounds and there are
        // eighteen palettes.** Fifteen of them opened the window on
        // hakuji's near-white and then repainted — a flash of the
        // wrong colour on every start, for anybody not using one of
        // the three that were written down. And the frame around it
        // is drawn by the OS: on Windows the title bar follows what
        // the app says its theme is, so a dark palette in a light
        // caption bar is the window disagreeing with itself.
        //
        // Answered from `cian_core::theme`, which is where the
        // palettes live, rather than from a copy kept somewhere else.
        // `is_light` reads the background's luminance rather than the
        // name — 宵闇 and 墨 are not dark because of how they are
        // spelled.
        "ground": ground_of(),
        "style": cian_lua::state_get("gui_editor"),
        // Whether `cian.ime{}` is configured at all.
        //
        // The terminal build herds the input method the moment it is
        // configured (`sync_ime` returns early only when `config.ime`
        // is None) — there is no switch to find. The window made you
        // type `:ime` first, so the same init.lua produced different
        // behaviour in the two builds, and the one place it matters
        // most is vim's normal mode.
        "ime": cfg.ime.is_some(),
        // Its own key, not `font_level`. That one is the terminal
        // emulator's point size, which cian-tui asks the emulator to
        // set because it cannot set it itself; this is a number of
        // pixels in a window this build owns. Same idea, different
        // number — and one key holding two meanings is a key that is
        // wrong for somebody.
        "font": cian_lua::state_get("gui_font"),
        "view": cian_lua::state_get("gui_view"),
        "hints": cian_lua::state_get("gui_hints"),
        // Where the two dividers were left. GUI-only keys: the
        // terminal build has `main_pct` and `panes_pct` too but does
        // not persist them, so there is nothing to share — only a
        // name to avoid colliding with.
        "main_pct": cian_lua::state_get("gui_main_pct"),
        "panes_pct": cian_lua::state_get("gui_panes_pct"),
        "theme": cian_lua::state_get("theme"),
        // What init.lua asked for. state.toml is where the app's own
        // choices live; these are the person's, and the window was
        // ignoring seventeen of the twenty settings cian-tui reads —
        // silently, which is the worst way to ignore a config.
        "cfg": {
            "home": cfg.options.home,
            "editor": cfg.options.editor,
            "shell": cfg.options.shell,
            "view": cfg.options.view,
            "key_hints": cfg.options.key_hints,
            "edit_style": cfg.options.edit_style,
            "show_hidden": cfg.options.show_hidden,
            "tab_width": cfg.options.tab_width,
            // `cian.font{ face = "…" }`. The window is the only front
            // end that can act on it: a terminal's face belongs to the
            // emulator. Passed through as written — which name is
            // actually found is the browser's answer, and `:version`
            // reports it.
            "font_face": cfg.font.as_ref().and_then(|f| f.face.clone()),
            "lang": cfg.options.lang,
            "notify": cfg.options.notify,
            "notify_min_secs": cfg.options.notify_min_secs,
            "preview": cfg.options.preview,
            "transfer_limit": cfg.options.transfer_limit,
            // What the context menu's launcher rows need to know
            // before it draws them. cian-tui asks the same three
            // questions in menu.rs (`if ai`, `if !snippets
            // .is_empty()`, `if !macros.is_empty()`) and leaves the
            // row out when the answer is no; the window offered all
            // three unconditionally, so on a machine with no init.lua
            // the menu opened with three rows that led nowhere.
            "ai": cfg.ai.is_some(),
            "snippets": !cfg.snippets.is_empty(),
            "ssh_hosts": !cfg.ssh_hosts.is_empty(),
            "macros": cian_lua::config_read_path("macro.lua")
                .as_ref()
                .filter(|p| p.exists())
                .and_then(|p| cian_lua::macros::load(p).ok())
                .map(|m| !m.is_empty())
                .unwrap_or(false),
        },
        // The keys the person bound in init.lua. The terminal build
        // reads the same list; a binding that works in one and not the
        // other would be two programs wearing one name.
        "keymaps": cfg.keymaps
            .iter()
            .map(|(spec, action)| serde_json::json!({ "key": spec, "action": action }))
            .collect::<Vec<_>>(),
        // What Lua itself refused — a syntax error, a key spec it
        // could not read. The terminal build shows these; without
        // them a typo in init.lua is a setting that silently is not
        // there, and the person goes looking in the wrong place.
        "config_errors": cfg.errors,
        "where": cian_lua::config_read_path("state.toml")
            .map(|p| p.display().to_string()),
        // What this platform will actually do, so the menu can leave
        // out a row that could only answer "not on this platform".
        // cian-tui asks the same question at the same place
        // (menu.rs `OsMenu`); the window was guessing from the user
        // agent, which knows the browser's platform, not the file
        // manager's.
        "os": {
            "open_with": cian_core::os::open_with_supported(),
            "properties": cian_core::os::properties_supported(),
            "file_manager": cian_core::os::file_manager_name(),
        },
        // Where the synced libraries live on this disk. The menu tests
        // a path against these before it offers the two Office rows —
        // the same prefix test `cloud_url` does, run where the menu is
        // built rather than over the pipe, because a menu is drawn on
        // a keystroke and cannot wait for an answer.
        "sharepoint": cian_core::office::SyncMap::from_pairs(&cfg.sharepoint)
            .iter()
            .map(|m| m.local.display().to_string())
            .collect::<Vec<_>>(),
    }))
    }

    pub(super) fn on_remember(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let key = req.params["key"].as_str().unwrap_or("");
        let value = req.params["value"].as_str().unwrap_or("");
        // `theme` is the terminal build's own key, deliberately: a
        // palette chosen in the window is the palette the terminal
        // opens with, because they are one program.
        if !matches!(key,
            "gui_look" | "gui_editor" | "gui_font" | "gui_view" | "gui_hints"
            | "gui_main_pct" | "gui_panes_pct"
            | "theme")
        {
            anyhow::bail!("覚えられない項目です: {key}");
        }
        // **書けなかったら、そう言う。** 通知なしに捨てていたので、
        // 「配色を選んでも次の起動で戻る」が起きたときに、
        // 書けていないのか読めていないのかが分からない
        // `ask()` は失敗をそのまま状態行に出す。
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
                // Its position in this very walk, so the window can
                // name a row back to the engine. Depth-first, and the
                // editing below walks it the same way — one order, so
                // "the third row" cannot mean two different nodes.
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

    // Edit the bookmarks: rename one, retarget one, delete one, or
    // add a folder. cian-tui does all of this from its shortcuts
    // popup (`a A d r p`), and the window could only ever append.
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
        // The same depth-first walk the listing above hands out, so a
        // row number means one node.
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
                    anyhow::bail!("名前を入れてください");
                }
                nodes.push(cian_lua::shortcuts::Node {
                    name: value.clone(), target: None, children: Some(Vec::new()),
                });
                format!("{value} を作りました")
            }
            "rename" => {
                if value.is_empty() {
                    anyhow::bail!("名前を入れてください");
                }
                let Some(at) = want else { anyhow::bail!("どれを直すか分かりません") };
                let Some(n) = at_mut(&mut nodes, at, &mut 0) else {
                    anyhow::bail!("その行はありません")
                };
                n.name = value.clone();
                format!("{value} に変えました")
            }
            "target" => {
                let Some(at) = want else { anyhow::bail!("どれを直すか分かりません") };
                let Some(n) = at_mut(&mut nodes, at, &mut 0) else {
                    anyhow::bail!("その行はありません")
                };
                if n.children.is_some() {
                    anyhow::bail!("まとめには行き先がありません");
                }
                n.target = Some(value.clone());
                format!("行き先を {value} に変えました")
            }
            "delete" => {
                let Some(at) = want else { anyhow::bail!("どれを消すか分かりません") };
                if !remove_at(&mut nodes, at, &mut 0) {
                    anyhow::bail!("その行はありません");
                }
                "削除しました".to_string()
            }
            other => anyhow::bail!("知らない操作: {other}"),
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&path, cian_lua::shortcuts::to_lua(&nodes))?;
        Ok(serde_json::json!({ "said": said }))
    }

    pub(super) fn on_bookmark(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        // A named place, or where the pane is standing. The history
        // screen bookmarks the row you are looking at, which is where
        // you notice that somewhere was worth keeping.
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
            anyhow::bail!("すでに登録されています");
        }
        nodes.push(cian_lua::shortcuts::Node::leaf(name.clone(), target.clone()));
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        std::fs::write(&path, cian_lua::shortcuts::to_lua(&nodes))?;
        Ok(serde_json::json!({ "name": name, "target": target }))
    }

    // ---- Macros ----
    //
    // A layout macro in the terminal build builds a *grid* of shell
    // panes. There are no splits here yet, so each pane becomes a
    // tab. That is a real reduction and it is said out loud rather
    // than papered over: the shells, their commands and their scripted
    // steps all run, and only the arrangement is lost.
    pub(super) fn on_macros(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        // `macro.lua` *and* `macro/*.lua`. This read only the first,
        // so anybody who had split their macros one-per-file — which
        // is what the shipped examples do — opened an empty launcher.
        let (list, err) = cian_lua::macros::load_all();
        let path = cian_lua::config_read_path("macro.lua");
        Ok(serde_json::json!({
            "where": path.map(|p| p.display().to_string()),
            // Said out loud: a file that would not parse is why the
            // list is short, and a short list with no reason sends
            // people looking in the wrong place.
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
        // A script macro is Lua that moves files about, not a shell
        // layout — so it runs here and answers with what it did,
        // rather than opening panels.
        //
        // **The window used to refuse it.** `macro.lua` is one file
        // holding both kinds, so half of somebody's macros worked and
        // half said "not yet" with no way to tell which was which
        // before pressing.
        if mac.is_script() {
            let Some(src) = mac.script.clone() else {
                anyhow::bail!("{want} に script がありません")
            };
            let dir = self.pane_mut(&which)?.cwd.clone();
            let other = self.other_cwd(&which);
            let marked = self.targets(&which).unwrap_or_default();
            let cursor = self.selected(&which).ok().map(|(p, ..)| p);
            let ctx = cian_lua::macro_script::Ctx { dir, other, marked, cursor };
            let outcome = cian_lua::macro_script::run(&src, &want, ctx);
            // Reloaded whatever happened: a macro that errored halfway
            // has still moved whatever it moved before that, and file
            // operations are not transactional.
            if outcome.touched {
                self.left.now().reload()?;
                self.right.now().reload()?;
            }
            return Ok(serde_json::json!({
                "script": true,
                "messages": outcome.messages,
                "error": outcome.error,
                "left": PaneView::of(self.left.get()),
                "right": PaneView::of(self.right.get()),
            }));
        }
        let cwd = self.pane_mut(&which)?.cwd.clone();
        // The layout the macro actually asked for. `from` names an
        // earlier pane to split off (1-based), so a macro can build a
        // grid rather than a row — which is the whole reason the field
        // exists.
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
            // The command and its scripted steps, on a worker: an
            // `expect` waits for a prompt, and waiting here would hold
            // the engine for as long as the login takes.
            let cmd = step.cmd.clone();
            let steps = step.steps.clone();
            let handle = sh.handle();
            std::thread::spawn(move || {
                if let Some(cmd) = cmd {
                    handle.write(cmd.as_bytes());
                    handle.write(cian_core::shellwhere::ENTER);
                }
                for s in &steps {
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
            });
            opened += 1;
        }
        let Some(root) = root else {
            anyhow::bail!("{want} にはペインがありません");
        };
        let focus = made[0];
        // A macro names its layout, and that name is exactly what the
        // tab is for — so it wears it.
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

    // ---- 設定画面 ----
    //
    // **正は `init.lua` ひとつ。** 画面はそれを読んで並べ、保存も
    // そこへ書く。設定ファイルを増やせば
    // 「どちらが勝つか」が生まれ、cian で最頻のバグ（設定を直したのに
    // 適用されない）に新しい発生源を足すことになる。
    //
    // 項目の表は `cian_lua::settings_schema`：`Options` と1対1で
    // あることを検査が見ているので、設定を足した日に取り残されない。
    pub(super) fn on_settings_read(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let (path, text, bad) = cian_lua::settings_edit::read_init();
        let rows: Vec<serde_json::Value> = cian_lua::settings_schema::fields()
            .iter()
            .map(|f| {
                use cian_lua::settings_schema::Kind;
// 選ぶ欄は `(init.lua に書く値, 画面に出す名前)`。**二つに分けて
// あるのはシェルのため。** 画面は「Windows PowerShell」、書くのは
// `powershell.exe`。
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
                    // 既定が**一つの値に決まる**なら、その値を返す。決まる
                    // ものに「（既定）」とは書かない。答えを持っているのに
                    // 何も表示しないのと同じになるためである。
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
                    // **ファイルに実際に書いてある字面を返す。** 読み込んだ
                    // あとの値ではない。そこには計算で埋めた既定が
                    // 混じっていて、何も書いていないのに「設定済み」
                    // と数えてしまう。
                    "written": cian_lua::settings_edit::get_option_in(&text, f.name),
                })
            })
            .collect();
        // AI はブロックなので別に読む。**既定はオフ**で、endpoint が
        // 書かれていなければ設定されていない。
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
        // **画面に出ないものは、無いことにされる。** cian が読む設定は
        // `Options` の 20 個だけではない。キー割当もブックマークも
        // マクロもテーマもある。画面が一言も触れなければ「設定画面に
        // 無い＝設定できない」と読まれるので、どこで直すかを出す。
        // 実装とずれないよう `scripts/settingscover.py` が数える。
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
            // Lua として読めないなら、その理由を返す。**設定画面は、この
            // ときに保存させない。** 壊れたファイルを既定値で塗り潰すのが、
            // 設定画面でいちばん高くつく失敗である。
            "error": bad,
            "text": text,
            "fields": rows,
            "ai": ai,
        }))
    }

    // ---- スニペット ----
    //
    // シェルへ送る一行に名前を付けたものである（`Ctrl+Shift+Enter` / `:snip`）。
    // **同梱の見本に一行も無い。** マニュアルは名前を挙げているのに
    // 書き方を知る手段が無かったので、この画面がその穴を埋める側になる。
    //
    // 分割ファイルは無いので、置き場は `init.lua` である。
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
        // **書いてあったものは、既定と同じでも書き戻す。** いま
        // ファイルにある姿を読んでから重ねる。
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
                    anyhow::bail!("名前とコマンドの両方が要ります");
                }
            }
            out = cian_lua::settings_snips::set_snip_in(&out, name, row.as_ref());
        }
        if let Some(why) = cian_lua::settings_edit::syntax_error(&out) {
            anyhow::bail!("書こうとした中身が Lua として読めません。保存しませんでした: {why}");
        }
        cian_lua::settings_edit::write_init(&write_to, &out)
            .map_err(|e| anyhow::anyhow!("{}: {e}", write_to.display()))?;
        Ok(serde_json::json!({
            "path": write_to.display().to_string(),
            "backup": write_to.with_extension("lua.bak").display().to_string(),
        }))
    }

    // ---- キー割当 ----
    //
    // 求められているのは、よくあるアプリケーションのように、アプリの
    // 中でキーマップの設定を見直せることである。できる。**押して決めさせる**ので、
    // 欄に綴りを打たせるわけではない（ウィンドウ版は `e.code` で物理キーを読む）。
    //
    // **足すのであって、置き換えるのではない。** `keys.rs` は人が明示的に
    // 縛ったキーだけを先に見て、無ければ既定に落ちる。画面もそう言う。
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
                        // **いま縛ってあるキー。** 既定のキーは出さない。
                        // 出すには `keys.rs` の巨大な match を写すことに
                        // なり、二つ目の真実ができて必ずずれる。既定は
                        // `?` のキー一覧が答える。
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
                anyhow::bail!("知らない動作です: {action}");
            }
            let key = change["key"].as_str().filter(|k| !k.trim().is_empty());
            // `cian.set_keymap` が受け取るのは「1文字」か「修飾+1文字」である。
            // 受け取らない綴りを書き込むと、起動時に苦情が出るだけで
            // **適用されない設定**になる。ここで断る。
            if let Some(k) = key {
                let last = k.rsplit('+').next().unwrap_or("");
                if last.chars().count() != 1 || k.ends_with('+') {
                    anyhow::bail!("このキーは割り当てられません（1文字か、修飾キー＋1文字）: {k}");
                }
            }
            out = cian_lua::settings_keymap::set_keymap_in(&out, action, key);
        }
        if let Some(why) = cian_lua::settings_edit::syntax_error(&out) {
            anyhow::bail!("書こうとした中身が Lua として読めません。保存しませんでした: {why}");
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

    // ---- SSH ホスト ----
    //
    // `cian.ssh{…}` は `init.lua` にも `ssh.lua` にも書ける。cian は
    // 後者を前者の直後に**同じ設定として**読む。だから設定画面が
    // いつも `init.lua` へ書くと、`ssh.lua` を使っている人に**二つ目の
    // 発生源**ができる。規則は「いま有効なブロックがある方に書く」。
    pub(super) fn on_settings_hosts_read(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let (path, _, bad, rows) = cian_lua::settings_ssh::read_hosts();
        let write_to = cian_lua::settings_ssh::write_target();
        Ok(serde_json::json!({
            "path": path.as_ref().map(|p| p.display().to_string()),
            "writes": write_to.as_ref().map(|p| p.display().to_string()),
            "error": bad,
            // **平文のパスワードを置いた人が、置いた直後に知れる。**
            // cian は起動時にも言うが、書く場所を見ているこの画面で
            // 言うほうが早い。Windows にはこの権限の考え方が無い。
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
                        // 字面のままである。画面は読めるように出すだけで
                        // 書き換えない。鍵やパスワードの形が
                        // 畳まれて失われる。
                        "users": h.users,
                    })
                })
                .collect::<Vec<_>>(),
        }))
    }

    // ホストを足す・直す・消す。`row` が無ければ消す。
    pub(super) fn on_settings_hosts_write(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let (path, text, bad, _) = cian_lua::settings_ssh::read_hosts();
        if let Some(why) = bad {
            anyhow::bail!("設定が Lua として読めません。直してから保存してください: {why}");
        }
        let Some(write_to) = cian_lua::settings_ssh::write_target() else {
            anyhow::bail!("書き込み先が分かりません");
        };
        // まだどこにも `cian.ssh{}` が無いなら、書き先の中身から始める
        // 行き先は `ssh.lua`（SSH ホストの置き場）で、まだ無ければ
        // 何のファイルかを書いた見出しから作る。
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
                    anyhow::bail!("名前とアドレスの両方が要ります");
                }
            }
            out = cian_lua::settings_ssh::set_host_in(&out, name, row.as_ref());
        }
        // **自分が壊した設定を置いていかない。**
        if let Some(why) = cian_lua::settings_edit::syntax_error(&out) {
            anyhow::bail!("書こうとした中身が Lua として読めません。保存しませんでした: {why}");
        }
        cian_lua::settings_edit::write_init(&write_to, &out)
            .map_err(|e| anyhow::anyhow!("{}: {e}", write_to.display()))?;
        // 作ったばかりなら、置ける権限で置く。**警告より先に、作る側が
        // 正しく作る。**
        if fresh {
            cian_lua::settings_ssh::tighten(&write_to);
        }
        Ok(serde_json::json!({
            "path": write_to.display().to_string(),
            // **無い控えの場所を言わない。** 新しく作った回は
            // 控えるものが無いので、`.bak` は作られていない。
            "backup": (!fresh)
                .then(|| write_to.with_extension("lua.bak").display().to_string()),
            "created": fresh,
        }))
    }

    // 保存。**元のファイルに重ねる。丸ごと書き直さない。**
    //
    // 受け取るのは変えるものだけである。画面が知らない行、手で足した行、
    // 説明、`if`、並び順は、触らないので残る。
    pub(super) fn on_settings_write(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let (path, text, bad) = cian_lua::settings_edit::read_init();
        if let Some(why) = bad {
            anyhow::bail!("init.lua が Lua として読めません。直してから保存してください: {why}");
        }
        let Some(write_to) = cian_lua::config_write_path("init.lua") else {
            anyhow::bail!("init.lua の書き込み先が分かりません");
        };
        let mut out = text;
        // `[{ "name": "tab_width", "value": "8" }]`：value が null
        // なら、その行をコメントに戻す。
        for change in req.params["set"].as_array().cloned().unwrap_or_default() {
            let Some(name) = change["name"].as_str() else { continue };
            let Some(field) = cian_lua::settings_schema::fields()
                .iter()
                .find(|f| f.name == name)
            else {
                anyhow::bail!("知らない設定です: {name}");
            };
            let lua = change["value"]
                .as_str()
                .and_then(|v| cian_lua::settings_schema::to_lua(field.kind, v));
            out = cian_lua::settings_edit::set_option_in(&out, name, lua.as_deref());
        }
        // AI のブロック。字面は画面が渡す型ではなく、ここで文字列と
        // して包む。endpoint も鍵も、Lua から見れば文字列である。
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
        // 書く前にもう一度読めるか見る。**自分が壊した init.lua を
        // 置いていかない。**
        if let Some(why) = cian_lua::settings_edit::syntax_error(&out) {
            anyhow::bail!("書こうとした中身が Lua として読めません。保存しませんでした: {why}");
        }
        cian_lua::settings_edit::write_init(&write_to, &out)
            .map_err(|e| anyhow::anyhow!("{}: {e}", write_to.display()))?;
        Ok(serde_json::json!({
            "path": write_to.display().to_string(),
            "backup": write_to.with_extension("lua.bak").display().to_string(),
            "was": path.map(|p| p.display().to_string()),
        }))
    }

    // Where cian reads and writes its settings — the question `:where`
    // exists to answer, because a portable copy beside the executable
    // wins and that is not where anybody looks first.
    pub(super) fn on_where(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::json!({
            "config": cian_lua::config_read_path("init.lua").map(|p| p.display().to_string()),
            "state": cian_lua::config_read_path("state.toml").map(|p| p.display().to_string()),
            "shortcuts": cian_lua::config_read_path("shortcuts.lua").map(|p| p.display().to_string()),
            "macros": cian_lua::config_read_path("macro.lua").map(|p| p.display().to_string()),
            "writes": cian_lua::config_write_path("init.lua").map(|p| p.display().to_string()),
            // Which build this is. The version number cannot say — it
            // moves once per release and builds happen all day — so
            // `:version` had no way to tell today's engine from last
            // week's, which is the first thing to establish when a fix
            // looks unapplied.
            "version": env!("CARGO_PKG_VERSION"),
            "commit": env!("CIAN_COMMIT"),
            "built_at": env!("CIAN_BUILT_AT").parse::<i64>().unwrap_or(0),
        }))
    }

    // What `:log` shows: "what is this build and where does it read
    // from", and turning the diagnostic log on and off without a
    // restart. The window used to need three commands to
    // ask this, and none of them could start a log at all.
    //
    // **Named `diag`, not `log`** — the op called `log` above is the
    // commit log, and the verb that opens that one is `:gitlog` now.
    // Two different things called log, one in each layer, is exactly
    // the confusion this change exists to end.
    //
    // The file list walks `cian_lua::CONFIG_FILES`, the same array the
    // terminal build renders, so the two answers cannot drift.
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
        // **The copy to send.** The terminal build writes the same
        // file under the same name, because the reason to open this
        // screen is that somebody asked what build you are on, and a
        // screenshot is a worse answer than a file.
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
        // 遅かった要求は、送ってもらう診断ログにも入れる。固まったという
        // 報告に、何が遅かったかが付いてくるようにするためである。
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
            // Where the lines are going — which is not always where
            // they were asked for: an unwritable path falls back to
            // the temp directory rather than to silence.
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
            // The fourteen pane grounds, from the same table cian-tui
            // reads. `null` is "whatever the theme says", and is first —
            // the way back is the same list as the way in.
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
                    // Derived here, by the terminal build's own rules, so
                    // the window is not left doing colour arithmetic that
                    // has to agree with somebody else's.
                    "on_accent": format!("#{:06x}", cian_core::theme::readable_on(s.accent)),
                    "on_sel": format!("#{:06x}", cian_core::theme::readable_on(s.sel)),
                    "accent_dim": format!("#{:06x}", cian_core::theme::toward(s.accent, s.bg, 0.85)),
                }))
                .collect::<Vec<_>>(),
        }))
    }

    // The input method, herded.
    //
    // The one thing a vim grammar cannot survive is an IME that stays
    // on in normal mode: `j` becomes かな and nothing moves. The
    // terminal build drives a helper (`macism`, `im-select`, cian-ime)
    // named in `cian.ime{…}`; the same helper works from here, and
    // the same three verbs cover it — off when keys become commands,
    // restore when they become text again, and the answer to "is this
    // even configured".
    pub(super) fn on_ime(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = cian_lua::load();
        let Some(ime) = cfg.ime else {
            anyhow::bail!("IME 連携が設定されていません（init.lua の cian.ime{{…}}）");
        };
        let run = |cmd: &str| -> anyhow::Result<String> {
            let out = cian_core::proc::quiet(if cfg!(windows) { "cmd" } else { "sh" })
                .args(if cfg!(windows) { ["/C", cmd] } else { ["-c", cmd] })
                .output()?;
            Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
        };
        match req.params["do"].as_str().unwrap_or("") {
            // Keys are about to be commands: remember what was on,
            // switch to the no-IME source.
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
            // Keys are text again: put back whatever was on.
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
