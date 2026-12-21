//! エンジンが受け付ける要求のうち、AI（会話・履歴・エラーの説明）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("ai", Session::on_ai),
    ("aihistory", Session::on_aihistory),
    ("aierror", Session::on_aierror),
];

impl Session {
    // ---- The AI, where a site has configured one ----
    //
    // The prompts are the terminal build's, word for word. Two front
    // ends asking the same model differently would give two different
    // answers to the same question, which is the kind of difference
    // nobody can debug.
    pub(super) fn on_ai(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = ai_config()?;
        if !cian_ai::available(&cfg) {
            anyhow::bail!("AI を利用できません（python・パッケージ・サインインのいずれか）");
        }
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (system, user) = match req.params["what"].as_str().unwrap_or("") {
            "cmd" => {
                let want = req.params["text"].as_str().unwrap_or("");
                if want.trim().is_empty() {
                    anyhow::bail!("やりたいことを書いてください");
                }
                // **Where is that shell, actually?** It starts as
                // whatever cian launched and then somebody runs `ssh`,
                // or `su`, or bash inside PowerShell — and the answer
                // is *pasted at that prompt*, so writing PowerShell
                // for a Linux server produces a line that cannot run
                // in the one place it is going to end up.
                //
                // The terminal build has read the title, the `ssh`
                // line in the scrollback and the prompt's shape since
                // it had a shell panel; this build read none of them
                // and sent `Platform: windows`. Both call
                // `cian_core::shellwhere` now.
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
                let known = |h: &str| {
                    hosts
                        .iter()
                        .find(|x| x.host == h || x.name == h)
                        .and_then(|x| x.notes.clone())
                };
                let target = cian_core::shellwhere::describe(
                    title.as_deref(),
                    screen.as_deref(),
                    known,
                    cian_core::aiprompt::os_name(),
                    &started,
                );
                // And what is in front of the person. "delete the old
                // logs" is unanswerable without the names, and "zip
                // these" means the marks.
                let (cwd, remote, listing, marked) = {
                    let pane = self.pane_mut(&which)?;
                    let cwd = pane.cwd.display().to_string();
                    // A remote pane is somebody else's disk, and a
                    // command typed at the local prompt cannot touch
                    // it. The prompt has a rule for this; it needs the
                    // fact to apply it to.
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
                (
                    cian_core::aiprompt::cmd(&target),
                    format!("{where_}\n\nIn the pane:\n{listing}{marks}\nTask: {want}"),
                )
            }
            "log" => {
                let (path, name, is_dir) = self.selected(&which)?;
                if is_dir {
                    anyhow::bail!("ログファイルを選んでください");
                }
                // A log's meaning is at its end — read the tail.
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
            other => anyhow::bail!("知らない AI 依頼: {other}"),
        };
        // The conversation so far, oldest first, as
        // `[{ "user": true, "text": "…" }, …]`. Absent for every
        // caller but a chat, which is every caller today — the window
        // has no chat surface yet, and this is the half of it that
        // does not depend on one. The terminal build hands the same
        // list to `cian_ai::chat_with`; a conversation that only one
        // front end remembers would be two programs again.
        // Images pasted into the chat, as base64 PNG. Written to
        // temp files because the helper wants paths — it reads them
        // and base64s them back into the request itself, which is
        // silly on this side of the pipe and exactly right on that
        // one: the terminal build hands it paths too, and one helper
        // taking two kinds of input would be the fork this project
        // keeps having to undo.
        let images: Vec<String> = req.params["images"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str())
                    .filter_map(cian_core::chatlog::from_base64)
                    .filter_map(|bytes| {
                        let dir = std::env::temp_dir().join("cian-paste");
                        std::fs::create_dir_all(&dir).ok()?;
                        // Named off the clock, not an index: the list
                        // is emptied on send, and an index would reuse
                        // the name of a file the helper may still be
                        // reading.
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
            .unwrap_or_default();
        let prior: Vec<cian_ai::Turn> = req.params["prior"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|t| {
                        Some(cian_ai::Turn {
                            user: t["user"].as_bool()?,
                            text: t["text"].as_str()?.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        // On a worker, and answered by an event.
        //
        // `chat` waits on a python subprocess talking to a server on
        // somebody else's network. Run here it would hold the whole
        // engine — every keystroke in the listing queued behind a
        // question about a log file. The first attempt did exactly
        // that and looked like a freeze.
        ai_in_background_with(self.out.clone(), cfg, system.to_string(), prior, user.to_string(), images, |answer| Ok(serde_json::json!({ "answer": answer })));
        Ok(serde_json::json!({ "asked": true }))
    }

    // ---- Bookmarks ----
    //
    // The terminal build's own `shortcuts.lua`, read the same way and
    // written back through the same renderer. A second bookmark list
    // would be the worst of the two-programs problems: the folders you
    // saved would depend on which one you saved them from.
    // ---- The AI chat history ----
    //
    // The same `ai_history.json` the terminal build reads and writes,
    // through the same `cian_core::chatlog`. **Not a second store.**
    // A window that remembered its own conversations and a terminal
    // that remembered its own would be two programs again, and this
    // is the one thing where that is not merely untidy: the reason to
    // look at a history is to find something you asked before, and
    // "before" does not know which build you were in.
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
                let one = all.get(at).ok_or_else(|| anyhow::anyhow!("そんな会話はありません"))?;
                Ok(serde_json::to_value(one)?)
            }
            "delete" => {
                let at = req.params["at"].as_u64().unwrap_or(0) as usize;
                if at >= all.len() {
                    anyhow::bail!("そんな会話はありません");
                }
                all.remove(at);
                cian_core::chatlog::save(
                    cian_lua::config_write_path("ai_history.json").as_deref(),
                    &all,
                );
                Ok(serde_json::json!({ "left": all.len() }))
            }
            // Archiving happens when a conversation is put away, which
            // is the window's decision — it knows when its sheet
            // closed. Re-read first: the terminal build may have
            // written since this list was loaded, and writing back a
            // stale copy is how one build's history eats the other's.
            "save" => {
                let one: cian_core::chatlog::Stored =
                    serde_json::from_value(req.params["chat"].clone())
                        .map_err(|e| anyhow::anyhow!("会話の形が読めません: {e}"))?;
                cian_core::chatlog::remember(&mut all, one);
                cian_core::chatlog::save(
                    cian_lua::config_write_path("ai_history.json").as_deref(),
                    &all,
                );
                Ok(serde_json::json!({ "kept": all.len() }))
            }
            other => anyhow::bail!("知らない履歴の操作: {other}"),
        }
    }

    // What just went wrong in the shell, explained.
    pub(super) fn on_aierror(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = ai_config()?;
        let Some(text) = self.shell_now().and_then(|sh| sh.contents()) else {
            anyhow::bail!("シェルが開いていません");
        };
        if text.trim().is_empty() {
            anyhow::bail!("シェルにまだ何もありません");
        }
        let body: String = text.chars().take(8_000).collect();
        let system = cian_core::aiprompt::shell_error(cian_core::aiprompt::os_name());
        ai_in_background(self.out.clone(), cfg, system.to_string(), body.to_string(), |answer| Ok(serde_json::json!({ "answer": answer })));
        Ok(serde_json::json!({ "asked": true }))
    }
}
