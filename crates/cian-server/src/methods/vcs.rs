//! エンジンが受け付ける要求のうち、バージョン管理（git と svn）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("branch", Session::on_branch),
    ("vcs", Session::on_vcs),
    ("log", Session::on_log),
    ("vcsdiff", Session::on_vcsdiff),
    ("stage", Session::on_stage),
    ("unstage", Session::on_stage),
    ("discard", Session::on_stage),
    ("svn", Session::on_svn),
    ("blame", Session::on_blame),
    ("aicommit", Session::on_aicommit),
    ("commit", Session::on_commit),
];

impl Session {
    // 現在のディレクトリより下のファイルを、1ファイル1行で返す。検索とは別の方法にする。
    // 検索は空の語を断る。ディレクトリは一覧では行になるが、ブランチの表示では不要な行になるためである。
    pub(super) fn on_branch(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let root = self.pane_mut(&which)?.cwd.clone();
        let stop = std::sync::atomic::AtomicBool::new(false);
        let query = cian_core::search::Query::new("");
        let mut entries = Vec::new();
        cian_core::search::search(&root, &query, &stop, &mut |h| {
            if !h.is_dir && entries.len() < 20_000 {
                entries.push(cian_core::Entry::flat(&h.rel, h.path, false));
            }
        });
        let found = entries.len();
        let pane = self.pane_mut(&which)?;
        pane.enter_flat("ブランチ", entries);
        Ok(serde_json::json!({
            "found": found,
            "pane": self.view(&which)?,
        }))
    }

    // git と svn を同じ方法で扱う。どちらを使うかは、利用者が選ぶものではなく、ディレクトリで決まるためである。
    pub(super) fn on_vcs(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (dir, paths) = {
            let pane = self.pane_mut(&which)?;
            (pane.cwd.clone(), pane.entries.iter().map(|e| e.path.clone()).collect::<Vec<_>>())
        };
        let git = cian_core::git::status(&dir);
        let svn = cian_core::svn::is_working_copy(&dir);
        // 行ごとの印は、パスの正規化を知っている `mark_for` を使ってエンジンが決め、行と同じ `path` の文字列で引けるようにする。
        // 変更を含むディレクトリには `~` を付ける。中に入らずに、次に見る場所が分かるためである。
        let mut marks = serde_json::Map::new();
        if let Some(g) = git.as_ref() {
            for p in &paths {
                if let Some(m) = g.mark_for(p) {
                    marks.insert(
                        p.display().to_string(),
                        serde_json::json!({
                            "badge": m.badge(),
                            "kind": format!("{m:?}").to_lowercase(),
                        }),
                    );
                }
            }
        }
        Ok(serde_json::json!({
            "marks": marks,
            "kind": if git.is_some() { Some("git") } else if svn { Some("svn") } else { None },
            "branch": git.as_ref().map(|g| g.branch.clone()),
            "root": git.as_ref().map(|g| g.root.display().to_string()),
            // 端末版が状態行に出す内容（ブランチ・先行・遅れ）を返す。ブランチ名だけでは、ウィンドウ版が残りを描けないためである。
            "ahead": git.as_ref().map(|g| g.ahead),
            "behind": git.as_ref().map(|g| g.behind),
            "changed": git.as_ref().map(|g| g.changed_count()),
        }))
    }

    pub(super) fn on_log(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let only_this = req.params["file"].as_bool().unwrap_or(false);
        let dir = self.pane_mut(&which)?.cwd.clone();
        let file = if only_this { self.selected(&which).ok().map(|(p, _, _)| p) } else { None };
        let (kind, commits) = if cian_core::git::status(&dir).is_some() {
            ("git", cian_core::git::log(&dir, file.as_deref(), 200))
        } else if cian_core::svn::is_working_copy(&dir) {
            ("svn", cian_core::svn::log(&dir, file.as_deref(), 200))
        } else {
            anyhow::bail!("git でも svn でもありません");
        };
        Ok(serde_json::json!({
            "kind": kind,
            "of": file.as_ref().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().into_owned()),
            "commits": commits.iter().map(|c| serde_json::json!({
                "hash": c.hash, "date": c.date, "author": c.author, "subject": c.subject,
            })).collect::<Vec<_>>(),
        }))
    }

    // 1つのファイルのコミット済みの内容との差分か、1つのコミットの差分を返す。
    pub(super) fn on_vcsdiff(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let dir = self.pane_mut(&which)?.cwd.clone();
        let is_git = cian_core::git::status(&dir).is_some();
        let text = match req.params["hash"].as_str() {
            Some(h) => if is_git {
                cian_core::git::show(&dir, h)
            } else {
                cian_core::svn::show(&dir, h)
            },
            None => {
                let (path, _, _) = self.selected(&which)?;
                if is_git {
                    cian_core::git::file_diff(&dir, &path)
                } else {
                    cian_core::svn::file_diff(&dir, &path)
                }
            }
        };
        let Some(text) = text else {
            anyhow::bail!("差分がありません");
        };
        Ok(serde_json::json!({
            "lines": text.lines().take(20_000).map(str::to_string).collect::<Vec<_>>(),
        }))
    }

    pub(super) fn on_stage(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let dir = self.pane_mut(&which)?.cwd.clone();
        if cian_core::git::status(&dir).is_none() {
            anyhow::bail!("git リポジトリではありません");
        }
        let paths = self.targets(&which)?;
        match req.method.as_str() {
            "stage" => cian_core::git::stage(&dir, &paths)?,
            "unstage" => cian_core::git::unstage(&dir, &paths)?,
            _ => cian_core::git::discard(&dir, &paths)?,
        }
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        Ok(serde_json::json!({
            "did": req.method,
            "count": paths.len(),
            "pane": self.view(&which)?,
        }))
    }

    // svn だけの3つの操作（git と共用しないもの）を扱う。
    pub(super) fn on_svn(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let dir = self.pane_mut(&which)?.cwd.clone();
        if !cian_core::svn::is_working_copy(&dir) {
            anyhow::bail!("svn の作業コピーではありません");
        }
        let paths = self.targets(&which).unwrap_or_default();
        let what = req.params["what"].as_str().unwrap_or("");
        // svn の3つの操作は `()` を返すため、表示する文はエンジンが作る。
        let said = match what {
            "update" => {
                cian_core::svn::update(&dir)?;
                "svn update を実行しました".to_string()
            }
            "commit" => {
                let msg = req.params["message"].as_str().unwrap_or("");
                if msg.trim().is_empty() {
                    anyhow::bail!("コミットメッセージを入力してください");
                }
                cian_core::svn::commit(&dir, &paths, msg)?;
                format!("{} 件を svn commit しました", paths.len())
            }
            "resolve" => {
                cian_core::svn::resolve(&dir, &paths)?;
                format!("{} 件を解決済みにしました", paths.len())
            }
            other => anyhow::bail!("対応していない svn の操作です: {other}"),
        };
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        Ok(serde_json::json!({
            "said": said,
            "pane": self.view(&which)?,
        }))
    }

    // 開いているファイルの各行を、最後に変更した人を返す。
    pub(super) fn on_blame(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let dir = self.pane_mut(&which)?.cwd.clone();
        let path = match self.open.as_ref() {
            Some((p, ..)) => p.clone(),
            None => self.selected(&which)?.0,
        };
        let lines = if cian_core::git::status(&dir).is_some() {
            cian_core::git::blame(&dir, &path)
        } else {
            cian_core::svn::blame(&dir, &path)
        };
        let Some(lines) = lines else {
            anyhow::bail!("blame の情報を取得できませんでした");
        };
        Ok(serde_json::json!({
            "lines": lines.iter().map(|b| serde_json::json!({
                "hash": b.hash, "author": b.author, "date": b.date,
            })).collect::<Vec<_>>(),
        }))
    }

    // ステージした差分から、AI がコミットのメッセージの案を作る。プロンプトは端末版と同じ文を使う。
    pub(super) fn on_aicommit(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let cfg = ai_config()?;
        let dir = self.pane_cwd(&which);
        let Some(diff) = cian_core::git::staged_diff(&dir) else {
            anyhow::bail!("git リポジトリではありません");
        };
        if diff.trim().is_empty() {
            anyhow::bail!("ステージした変更がありません。先に `git add` か :stage を実行してください");
        }
        let diff: String = diff.chars().take(12_000).collect();
        let system = cian_core::aiprompt::COMMIT;
        ai_in_background(self.out.clone(), cfg, system.to_string(), diff.to_string(), |answer| Ok(serde_json::json!({ "answer": answer })));
        Ok(serde_json::json!({ "asked": true }))
    }

    // 利用者が承認したメッセージで、コミットを実行する。
    pub(super) fn on_commit(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let message = arg(req, "message");
        if message.is_empty() {
            anyhow::bail!("コミットメッセージを入力してください");
        }
        let dir = self.pane_cwd(&which);
        cian_core::git::commit(&dir, &message)?;
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        Ok(serde_json::json!({ "committed": true, "pane": self.view(&which)? }))
    }
}
