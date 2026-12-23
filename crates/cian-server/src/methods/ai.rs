//! エンジンが受け付ける要求のうち、AI（会話・履歴・エラーの説明）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("ai", Session::on_ai),
    ("aihistory", Session::on_aihistory),
    ("aierror", Session::on_aierror),
];

impl Session {
    // AI の機能は、設定で AI を指定した場合だけ動作する。プロンプトは端末版と同じ文を使う。
    // 前端ごとにプロンプトが違うと、同じ質問でも答えが変わり、原因を調べにくくなるためである。
    pub(super) fn on_ai(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = ai_config()?;
        if !cian_ai::available(&cfg) {
            anyhow::bail!("AI を利用できません（python・パッケージ・サインインのいずれかに問題があります）");
        }
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (system, user) = match req.params["what"].as_str().unwrap_or("") {
            "cmd" => self.ai_cmd_prompt(&which, req.params["text"].as_str().unwrap_or(""))?,
            "log" => {
                let (path, name, is_dir) = self.selected(&which)?;
                if is_dir {
                    anyhow::bail!("ログファイルを選択してください");
                }
                // ログは末尾に意味があるため、末尾だけを読む。
                let tail = read_tail(&path, 16_000);
                if tail.trim().is_empty() {
                    anyhow::bail!("{name} は空です");
                }
                (
                    cian_core::aiprompt::LOG
                        .to_string(),
                    tail,
                )
            }
            "text" => (
                req.params["system"].as_str().unwrap_or("Answer concisely.").to_string(),
                req.params["text"].as_str().unwrap_or("").to_string(),
            ),
            other => anyhow::bail!("対応していない AI の操作です: {other}"),
        };
        // それまでの会話（古い順）と貼り付けた画像を、質問と一緒に AI へ渡す。
        let images = pasted_images(&req.params["images"]);
        let prior = prior_turns(&req.params["prior"]);
        // 別のスレッドで問い合わせ、答えは通知で返す。AI の応答を待つ間に、エンジンが他の要求を止めないためである。
        ai_in_background_with(self.out.clone(), cfg, system.to_string(), prior, user.to_string(), images, |answer| Ok(serde_json::json!({ "answer": answer })));
        Ok(serde_json::json!({ "asked": true }))
    }

    /// AI にコマンドを作らせる際の、指示（system）と依頼（user）を作る。
    /// 依頼には、ペインの場所・ファイルの一覧・マークした名前と、利用者が入力した説明 `want` を入れる。
    fn ai_cmd_prompt(&mut self, which: &str, want: &str) -> anyhow::Result<(String, String)> {
        if want.trim().is_empty() {
            anyhow::bail!("やりたいことを入力してください");
        }
        // シェルの接続先（ssh の接続先や、su で切り替えたユーザー）を、タイトルと画面から読む。AI へのプロンプトに入れるためである。
        let (title, screen) = match self.shell_now() {
            Some(sh) => (sh.title(), sh.contents()),
            None => (None, None),
        };
        let started = self
            .shell_now()
            .map(|sh| sh.program.clone())
            .unwrap_or_else(cian_pty::default_shell);
        let started = std::path::Path::new(&started)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or(started.clone());
        let hosts = cian_lua::load().ssh_hosts;
        let target = cian_lua::describe_shell(&hosts, title.as_deref(), screen.as_deref(), &started);
        // ペインの一覧とマークも渡す。「選んだものを zip に」のような依頼には、ファイルの名前とマークが必要なためである。
        let (cwd, remote, listing, marked) = {
            let pane = self.pane_mut(which)?;
            let cwd = pane.cwd.display().to_string();
            // サーバのペインかどうかも渡す。サーバのファイルは手元のシェルでは操作できず、作るコマンドが変わるためである。
            let remote = pane
                .remote_view()
                .map(|(host, path)| format!("{host}:{path}"));
            let listing: String = pane
                .entries
                .iter()
                .filter(|e| !e.is_parent)
                .take(80)
                .map(|e| {
                    format!("{}{}\n", e.name, if e.is_dir { "/" } else { "" })
                })
                .collect();
            let marked: Vec<String> = pane
                .entries
                .iter()
                .filter(|e| !e.is_parent && pane.marks.contains(&e.path))
                .map(|e| e.name.clone())
                .collect();
            (cwd, remote, listing, marked)
        };
        let marks = if marked.is_empty() {
            String::new()
        } else {
            format!(
                "\nMarked right now ({} of them) — \"these\", \"the selected ones\" means exactly this set:\n{}",
                marked.len(),
                marked.join("\n")
            )
        };
        let where_ = match &remote {
            Some(at) => format!(
                "Pane: a REMOTE listing over SFTP at {at}. The shell is NOT on that machine."
            ),
            None => format!("Pane: local, {cwd}"),
        };
        Ok((
            cian_core::aiprompt::cmd(&target),
            format!("{where_}\n\nIn the pane:\n{listing}{marks}\nTask: {want}"),
        ))
    }

    // AI の会話の履歴は、端末版と同じ `ai_history.json` を `cian_core::chatlog` で読み書きする。
    // 前端ごとに履歴を分けると、もう片方の前端で行った会話を探せなくなるためである。
    pub(super) fn on_aihistory(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let path = cian_lua::config_read_path("ai_history.json");
        let mut all = cian_core::chatlog::load(path.as_deref());
        match req.params["do"].as_str().unwrap_or("list") {
            "list" => Ok(serde_json::json!({
                "chats": all
                    .iter()
                    .enumerate()
                    .map(|(at, c)| serde_json::json!({
                        "at": at,
                        "title": cian_core::chatlog::title_of(&c.log),
                        "turns": c.log.len(),
                        "skin": c.skin.as_ref().map(|s| s.title.clone()),
                    }))
                    .collect::<Vec<_>>(),
            })),
            "load" => {
                let at = req.params["at"].as_u64().unwrap_or(0) as usize;
                let one = all.get(at).ok_or_else(|| anyhow::anyhow!("その会話は見つかりません"))?;
                Ok(serde_json::to_value(one)?)
            }
            "delete" => {
                let at = req.params["at"].as_u64().unwrap_or(0) as usize;
                if at >= all.len() {
                    anyhow::bail!("その会話は見つかりません");
                }
                all.remove(at);
                cian_core::chatlog::save(
                    cian_lua::config_write_path("ai_history.json").as_deref(),
                    &all,
                );
                Ok(serde_json::json!({ "left": all.len() }))
            }
            // 会話を保存する。端末版が書いた履歴を上書きで消さないように、書き込む前に履歴のファイルを読み直してある。
            "save" => {
                let one: cian_core::chatlog::Stored =
                    serde_json::from_value(req.params["chat"].clone())
                        .map_err(|e| anyhow::anyhow!("会話の内容を読めません: {e}"))?;
                cian_core::chatlog::remember(&mut all, one);
                cian_core::chatlog::save(
                    cian_lua::config_write_path("ai_history.json").as_deref(),
                    &all,
                );
                Ok(serde_json::json!({ "kept": all.len() }))
            }
            other => anyhow::bail!("対応していない履歴の操作です: {other}"),
        }
    }

    // シェルの画面を AI に渡し、直前に失敗したコマンドの原因を説明させる。
    pub(super) fn on_aierror(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = ai_config()?;
        let Some(text) = self.shell_now().and_then(|sh| sh.contents()) else {
            anyhow::bail!("シェルが開いていません");
        };
        if text.trim().is_empty() {
            anyhow::bail!("シェルにまだ何も表示されていません");
        }
        let body: String = text.chars().take(8_000).collect();
        let system = cian_core::aiprompt::shell_error(cian_core::aiprompt::os_name());
        ai_in_background(self.out.clone(), cfg, system.to_string(), body.to_string(), |answer| Ok(serde_json::json!({ "answer": answer })));
        Ok(serde_json::json!({ "asked": true }))
    }
}

/// 会話に貼り付けた画像（base64 の PNG）を一時ファイルに書き、パスの一覧を返す。
/// AI の補助プログラムには、画像をパスで渡すためである。補助プログラムが読んでいる画像を上書きしないように、名前に時刻を入れる。
fn pasted_images(v: &serde_json::Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str())
                .filter_map(cian_core::chatlog::from_base64)
                .filter_map(|bytes| {
                    let dir = std::env::temp_dir().join("cian-paste");
                    std::fs::create_dir_all(&dir).ok()?;
                    let at = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()?
                        .as_nanos();
                    let path = dir.join(format!("{at}.png"));
                    std::fs::write(&path, bytes).ok()?;
                    Some(path.to_string_lossy().into_owned())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// それまでの会話（`[{ "user": true, "text": "…" }, …]`）を、AI に渡す形にする。
fn prior_turns(v: &serde_json::Value) -> Vec<cian_ai::Turn> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|t| {
                    Some(cian_ai::Turn { user: t["user"].as_bool()?, text: t["text"].as_str()?.to_string() })
                })
                .collect()
        })
        .unwrap_or_default()
}
