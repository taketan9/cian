//! エンジンが受け付ける要求のうち、ペインの一覧・カーソル・マーク・タブ・履歴・絞り込み・並べ替えを処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("state", Session::on_state),
    ("list", Session::on_list),
    ("enter", Session::on_enter),
    ("parent", Session::on_parent),
    ("mark", Session::on_mark),
    ("markall", Session::on_markall),
    ("invert", Session::on_invert),
    ("setmarks", Session::on_setmarks),
    ("unmarkall", Session::on_unmarkall),
    ("tabnew", Session::on_tabnew),
    ("tabclose", Session::on_tabclose),
    ("tabgo", Session::on_tabgo),
    ("queue", Session::on_queue),
    ("markglob", Session::on_markglob),
    ("peekdir", Session::on_peekdir),
    ("peek", Session::on_peek),
    ("limit", Session::on_limit),
    ("switches", Session::on_switches),
    ("leaveflat", Session::on_leaveflat),
    ("back", Session::on_back),
    ("forward", Session::on_back),
    ("history", Session::on_history),
    ("complete", Session::on_complete),
    ("filter", Session::on_filter),
    ("mask", Session::on_mask),
    ("mirror", Session::on_mirror),
    ("hidden", Session::on_hidden),
    ("sort", Session::on_sort),
    ("find", Session::on_find),
    ("rank", Session::on_rank),
    ("reveal", Session::on_reveal),
    ("cancel", Session::on_cancel),
];

impl Session {
    // Both panes as they stand. What the front end asks for on startup
    // and after anything that could have changed the world.
    pub(super) fn on_state(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::json!({
            "left": PaneView::of_side(&self.left),
            "right": PaneView::of_side(&self.right),
        }))
    }

    // Read a directory into a pane.
    pub(super) fn on_list(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let path = req.params["path"].as_str().map(|raw| {
            // `~` and relative paths resolve against the *pane*, not
            // against wherever the engine process happens to have been
            // started. `is_dir()` on a bare ".." answers for the
            // process's directory, which is a different place with the
            // same name.
            let p = std::path::PathBuf::from(shellexpand(raw));
            // A converted SharePoint address is absolute wherever it
            // means anything — but only Windows *knows* that
            // `\\host@SSL\…` is a root, so off Windows it would be
            // joined onto the pane's directory and the error would
            // name a path nobody typed.
            if p.is_absolute() || raw != cian_core::sharepoint::to_unc(raw) {
                p
            } else {
                self.pane_cwd(&which).join(p)
            }
        });
        // A SharePoint link that cannot become a path, said *before*
        // trying. "not a directory" would be true and useless — the
        // useful sentence is which kind of link it is and what to copy
        // instead. And a link that *is* right but will not open needs
        // the sign-in steps rather than a shrug.
        if let Some(raw) = req.params["path"].as_str() {
            if let Some(why) = cian_core::sharepoint::refuse(raw) {
                anyhow::bail!("{why}");
            }
        }
        let sp = req.params["path"]
            .as_str()
            .map(|raw| raw != cian_core::sharepoint::to_unc(raw))
            .unwrap_or(false);
        let pane = self.pane_mut(&which)?;
        if let Some(p) = path {
            if !p.is_dir() {
                if sp {
                    anyhow::bail!(
                        "{} を開けません{}",
                        p.display(),
                        cian_core::sharepoint::hint()
                    );
                }
                anyhow::bail!("{} はディレクトリではありません", p.display());
            }
            // `go_to`, not `Pane::new` — see its doc comment. Building
            // a fresh pane here discarded the history, the marks, the
            // sort and the hidden-file setting on every `:cd`, `z`,
            // `o`, `O`, and on every F5.
            pane.go_to(p)?;
        } else {
            pane.reload()?;
        }
        self.view(&which)
    }

    // Step into whatever the cursor is on, or out to the parent.
    pub(super) fn on_enter(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let at = req.params["cursor"].as_u64().map(|n| n as usize);
        let pane = self.pane_mut(&which)?;
        if let Some(n) = at {
            pane.cursor = n.min(pane.entries.len().saturating_sub(1));
        }
        // Inside an archive the rows are synthetic: their paths do
        // not exist on the disk, so the ordinary descent would look
        // for a directory that is not there. A directory row means
        // "list this prefix instead".
        if let Some((archive, sub)) = pane.archive_view() {
            let (archive, sub) = (archive.to_path_buf(), sub.to_string());
            let Some(row) = pane.entries.get(pane.cursor) else {
                anyhow::bail!("対象がありません");
            };
            if row.is_parent {
                return self.archive_up(&which, &archive, &sub);
            }
            if !row.is_dir {
                // The window reads members itself (Enter and F3 both route to the
                // extract-and-open path); reaching this line means an old front
                // end, so the message says what to do rather than "not yet".
                anyhow::bail!("アーカイブ内のファイルは F3 で開いてください");
            }
            let deeper = format!("{sub}{}/", row.name);
            let members = cian_core::archive::list(&archive)?;
            let rows = cian_core::archive::archive_rows(&archive, &members, &deeper);
            let pane = self.pane_mut(&which)?;
            pane.enter_archive(archive, deeper, rows);
            return self.view(&which);
        }
        let was = pane.cwd.clone();
        pane.enter_selected()?;
        let _ = was;
        self.view(&which)
    }

    pub(super) fn on_parent(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        if let Some((archive, sub)) = pane.archive_view() {
            let (archive, sub) = (archive.to_path_buf(), sub.to_string());
            return self.archive_up(&which, &archive, &sub);
        }
        pane.go_parent()?;
        self.view(&which)
    }

    // Marking. `at` is a row; without it the cursor's row is meant.
    pub(super) fn on_mark(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let at = req.params["at"].as_u64().map(|n| n as usize);
        let pane = self.pane_mut(&which)?;
        let row = at.unwrap_or(pane.cursor);
        pane.toggle_mark_at(row);
        // Marking walks down the list, the way it does everywhere else:
        // one keystroke marks and moves on.
        if at.is_none() && pane.cursor + 1 < pane.entries.len() {
            pane.cursor += 1;
        }
        self.view(&which)
    }

    pub(super) fn on_markall(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        mark_all(self.pane_mut(&which)?);
        self.view(&which)
    }

    pub(super) fn on_invert(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        for i in 0..pane.entries.len() {
            pane.toggle_mark_at(i);
        }
        self.view(&which)
    }

    // Exactly these, and nothing else, marked.
    //
    // Visual selection re-marks from its anchor on every move, so it
    // needs to *state* the set rather than toggle towards it —
    // toggling would make an overshoot permanent instead of something
    // you correct by moving back.
    pub(super) fn on_setmarks(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let want: std::collections::HashSet<String> = req.params["paths"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str()).map(str::to_string).collect())
            .unwrap_or_default();
        let pane = self.pane_mut(&which)?;
        pane.clear_marks();
        for i in 0..pane.entries.len() {
            if want.contains(&pane.entries[i].path.display().to_string()) {
                pane.set_mark_at(i);
            }
        }
        self.view(&which)
    }

    pub(super) fn on_unmarkall(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        pane.clear_marks();
        self.view(&which)
    }

    // ---- Tabs ----
    //
    // Each side keeps a list, and the active one *is* the pane
    // everywhere else. A new tab opens where you are standing, which
    // is what makes it useful: the reason to open one is almost always
    // "keep this, and go somewhere else for a moment".
    pub(super) fn on_tabnew(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let here = self.pane_mut(&which)?.cwd.clone();
        let fresh = Pane::new(here)?;
        let side = self.side_mut(&which)?;
        side.tabs.insert(side.at + 1, fresh);
        side.at += 1;
        Ok(serde_json::to_value(PaneView::of_side(side))?)
    }

    pub(super) fn on_tabclose(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let side = self.side_mut(&which)?;
        if side.tabs.len() <= 1 {
            anyhow::bail!("最後のタブは閉じられません");
        }
        side.tabs.remove(side.at);
        side.at = side.at.min(side.tabs.len() - 1);
        Ok(serde_json::to_value(PaneView::of_side(side))?)
    }

    pub(super) fn on_tabgo(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let side = self.side_mut(&which)?;
        let n = side.tabs.len();
        side.at = match req.params["at"].as_i64() {
            Some(at) => (at.rem_euclid(n as i64)) as usize,
            None => {
                let step = req.params["step"].as_i64().unwrap_or(1);
                ((side.at as i64 + step).rem_euclid(n as i64)) as usize
            }
        };
        Ok(serde_json::to_value(PaneView::of_side(side))?)
    }

    // What is running, and a way to stop one of them.
    pub(super) fn on_queue(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::json!({ "jobs": self.jobs.listing() }))
    }

    // Mark by pattern. `*.rs` is what a person types; it becomes a
    // glob rather than a regex, because that is what the asterisk
    // means to everyone who is not writing one.
    pub(super) fn on_markglob(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pattern = req.params["glob"].as_str().unwrap_or("*").to_string();
        let on = req.params["on"].as_bool().unwrap_or(true);
        let re = glob_to_regex(&pattern)?;
        let pane = self.pane_mut(&which)?;
        let hits: Vec<usize> = pane
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.is_parent && re.is_match(&e.name.to_lowercase()))
            .map(|(i, _)| i)
            .collect();
        for i in &hits {
            if on {
                pane.set_mark_at(*i);
            } else if pane.is_marked(*i) {
                pane.toggle_mark_at(*i);
            }
        }
        let n = hits.len();
        let mut reply = self.view(&which)?;
        reply["matched"] = serde_json::json!(n);
        Ok(reply)
    }

    // A directory's entries, read without walking into it.
    //
    // For `:preview`, which shows what the cursor is on — and the
    // cursor passes over folders. Every other listing method *moves* a
    // pane, which is exactly what a preview must not do.
    pub(super) fn on_peekdir(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let path = std::path::PathBuf::from(arg(req, "path"));
        if !path.is_dir() {
            anyhow::bail!("ディレクトリではありません");
        }
        let mut rows: Vec<(bool, String)> = std::fs::read_dir(&path)?
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                Some((e.file_type().ok()?.is_dir(), name))
            })
            // A glance, not a browser. cian-tui caps this at 500 for
            // the same reason (preview.rs `LIST_CAP`), and walking in
            // is one keypress away.
            .take(1000)
            .collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
        Ok(serde_json::json!({
            "entries": rows.iter().take(500).map(|(d, n)| serde_json::json!({
                "is_dir": d, "name": n,
            })).collect::<Vec<_>>(),
            "more": rows.len() > 500,
        }))
    }

    // The first or last lines of the selection, without opening it.
    pub(super) fn on_peek(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, is_dir) = self.selected(&which)?;
        if is_dir {
            anyhow::bail!("{name} はディレクトリです");
        }
        let n = req.params["n"].as_u64().unwrap_or(10) as usize;
        let end = if req.params["tail"].as_bool().unwrap_or(false) {
            cian_core::inspect::End::Tail
        } else {
            cian_core::inspect::End::Head
        };
        // 先頭だけ読む経路でも、**開くところで止まる。** 名前付き
        // パイプでは `File::open` が書く側を待つ（所見 S12）。
        if let Some(what) = cian_core::attrs::special(&path) {
            return Err(special_refusal(&path, what));
        }
        let rows = cian_core::inspect::peek(&path, end, n)?;
        Ok(serde_json::json!({ "name": name, "rows": rows }))
    }

    // The transfer speed ceiling. `:limit 2m`, `:limit 500k`,
    // `:limit off`; bare `:limit` says what it is.
    pub(super) fn on_limit(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let spec = arg(req, "spec");
        if !spec.is_empty() {
            self.limit_bps = if matches!(spec.as_str(), "off" | "none" | "0") {
                None
            } else {
                let (num, mul) = match spec.chars().last() {
                    Some('k' | 'K') => (&spec[..spec.len() - 1], 1024u64),
                    Some('m' | 'M') => (&spec[..spec.len() - 1], 1024 * 1024),
                    _ => (spec.as_str(), 1),
                };
                let n: u64 = num.trim().parse()
                    .map_err(|_| anyhow::anyhow!("読めません: {spec}（例 2m / 500k / off）"))?;
                Some(n * mul)
            };
        }
        Ok(serde_json::json!({ "bps": self.limit_bps }))
    }

    // The eighteen named palettes, from the same table the terminal
    // build reads. The window turns a spec into CSS properties; the
    // terminal turns it into ratatui colours; neither owns it.
    // The switches cian-tui keeps in its `T` menu and nowhere else.
    // Runtime-only in both builds: they are answers about *this
    // session*, and a verify that silently stayed on from last month
    // would be a surprise on the first big upload.
    pub(super) fn on_switches(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        if let Some(v) = req.params["verify"].as_bool() {
            self.verify_transfers = v;
        }
        if let Some(v) = req.params["cloud"].as_bool() {
            // Process-wide in cian-core, because every bulk reader
            // asks it — the search, the checksum sweep, the duplicate
            // finder. One flag rather than a parameter threaded
            // through all of them.
            cian_core::cloud::set_include(v);
        }
        Ok(serde_json::json!({
            "verify": self.verify_transfers,
            "cloud": cian_core::cloud::include(),
        }))
    }

    // Leave a flat listing and go back to the directory it came from.
    pub(super) fn on_leaveflat(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        if !pane.is_flat() {
            anyhow::bail!("一覧はもともとのディレクトリです");
        }
        pane.leave_flat()?;
        self.view(&which)
    }

    // Where this pane has been. Its own history, not a shared one —
    // the two panes are two places at once, which is the point of two.
    pub(super) fn on_back(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        let moved = if req.method == "back" { pane.go_back()? } else { pane.go_forward()? };
        if !moved {
            anyhow::bail!(
                "{}に履歴がありません",
                if req.method == "back" { "前" } else { "先" }
            );
        }
        self.view(&which)
    }

    pub(super) fn on_history(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        Ok(serde_json::json!({
            "cwd": pane.cwd.display().to_string(),
            "back": pane.history.iter().take(40)
                .map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "forward": pane.forward.iter().take(40)
                .map(|p| p.display().to_string()).collect::<Vec<_>>(),
        }))
    }

    // Tab on the window's `:` line. The same walk the terminal build
    // does (cian-core `path_completions`), so one Tab does not mean
    // two different things depending on which front end is open.
    pub(super) fn on_complete(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let word = req.params["word"].as_str().unwrap_or("").to_string();
        let cwd = self.pane_mut(&which)?.cwd.clone();
        Ok(serde_json::json!({
            "hits": cian_core::ops::path_completions(&cwd, &word),
        }))
    }

    // Narrow the listing to names containing this. Case-insensitive,
    // and it scopes everything downstream — marks, operations, the
    // count on the status line — because they all work off what is
    // shown rather than off what is there.
    pub(super) fn on_filter(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let text = req.params["text"].as_str().unwrap_or("").to_string();
        let pane = self.pane_mut(&which)?;
        if text.is_empty() {
            pane.clear_filter();
        } else {
            pane.set_filter(text);
        }
        self.view(&which)
    }

    // The standing mask (`:mask *.log`), which `filter` above is not:
    // that one is cleared by every `go_to`, and this one is the point
    // precisely because it is not.
    pub(super) fn on_mask(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let spec = req.params["text"].as_str().unwrap_or("").trim().to_string();
        if !spec.is_empty() && cian_core::mask_matcher(&spec).is_none() {
            anyhow::bail!("読めないマスクです: {spec}");
        }
        let pane = self.pane_mut(&which)?;
        pane.set_mask(spec);
        self.view(&which)
    }

    // `:mirror` の入り切りを切り替える。状態はエンジンが持つ。両方の
    // ペインを持っているのはエンジンで、ウィンドウ版は結果を描くだけである。
    pub(super) fn on_mirror(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        self.mirror = !self.mirror;
        Ok(serde_json::json!({ "on": self.mirror }))
    }

    pub(super) fn on_hidden(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        let now = !pane.show_hidden;
        pane.set_show_hidden(now);
        Ok(serde_json::json!({
            "pane": PaneView::of(pane),
            "showing": now,
        }))
    }

    pub(super) fn on_sort(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        use cian_core::{Sort, SortKey};
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let key = match req.params["key"].as_str().unwrap_or("name") {
            "size" => SortKey::Size,
            "date" | "modified" => SortKey::Modified,
            "ext" | "extension" => SortKey::Extension,
            _ => SortKey::Name,
        };
        let pane = self.pane_mut(&which)?;
        // The same key twice turns it round, which is what a column
        // heading does everywhere and what the hand expects — but a
        // caller that wants a *particular* order says so instead. The
        // cian view opens newest-first, and a toggle would have given
        // it oldest-first every second time you entered it.
        let reverse = match req.params["reverse"].as_bool() {
            Some(want) => want,
            None => pane.sort.key == key && !pane.sort.reverse,
        };
        pane.set_sort(Sort { key, reverse });
        Ok(serde_json::json!({
            "pane": PaneView::of(pane),
            "by": key.label(),
            "reverse": reverse,
        }))
    }

    // Everything under the pane's directory, walked on a worker.
    // The picker opens on nothing and fills in; it never waits.
    pub(super) fn on_find(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let root = match which.as_str() {
            "left" => self.left.get().cwd.clone(),
            _ => self.right.get().cwd.clone(),
        };
        self.find.start(root.clone(), self.out.clone());
        Ok(serde_json::json!({ "root": root.display().to_string() }))
    }

    // The best of what has been found so far, for what has been typed
    // so far. Ranked here so there is one fuzzy matcher and not two.
    pub(super) fn on_rank(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let query = req.params["query"].as_str().unwrap_or("");
        let limit = req.params["limit"].as_u64().unwrap_or(200) as usize;
        let rows: Vec<_> = self
            .find
            .rank(query, limit)
            .into_iter()
            .map(|h| {
                serde_json::json!({
                    "rel": h.rel,
                    "path": h.full.display().to_string(),
                    "is_dir": h.is_dir,
                })
            })
            .collect();
        Ok(serde_json::json!({ "rows": rows, "of": self.find.found() }))
    }

    // Take a pane to a found path — into it if it is a directory, to
    // its folder with the cursor on it if it is a file.
    pub(super) fn on_reveal(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let path = PathBuf::from(req.params["path"].as_str().unwrap_or(""));
        let (dir, name) = if path.is_dir() {
            (path.clone(), None)
        } else {
            (
                path.parent().map(|p| p.to_path_buf()).unwrap_or_default(),
                path.file_name().map(|s| s.to_string_lossy().into_owned()),
            )
        };
        let pane = self.pane_mut(&which)?;
        let was = pane.cwd.clone();
        *pane = Pane::new(dir)?;
        if let Some(n) = name {
            if let Some(i) = pane.entries.iter().position(|e| e.name == n) {
                pane.cursor = i;
            }
        }
        let _ = was;
        self.view(&which)
    }

    pub(super) fn on_cancel(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let op = req.params["op"].as_u64().unwrap_or(0);
        Ok(serde_json::json!({ "stopping": self.jobs.cancel(op) }))
    }
}
