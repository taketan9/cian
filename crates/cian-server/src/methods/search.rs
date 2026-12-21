//! エンジンが受け付ける要求のうち、検索と比較（検索・一覧化・フォルダの比較）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("search", Session::on_search),
    ("panelize", Session::on_panelize),
    ("compare", Session::on_compare),
    ("diskdiff", Session::on_diskdiff),
];

impl Session {
    // Find by name, or grep inside files. One method: the two differ
    // by a mode, and the pattern language — bare text is a literal,
    // /re/ is a regex, /re/i ignores case — is the same for both, so
    // splitting them would be two doors onto one room.
    pub(super) fn on_search(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let needle = req.params["needle"].as_str().unwrap_or("").to_string();
        if needle.is_empty() {
            anyhow::bail!("探す文字列がありません");
        }
        let mode = match req.params["mode"].as_str() {
            Some("content") => cian_core::search::Mode::Content,
            _ => cian_core::search::Mode::Name,
        };
        let root = self.pane_mut(&which)?.cwd.clone();
        let query = cian_core::search::Query::parse(&needle, mode)
            .map_err(|e| anyhow::anyhow!(e))?;
        let stop = std::sync::atomic::AtomicBool::new(false);
        let mut hits = Vec::new();
        let outcome = cian_core::search::search(&root, &query, &stop, &mut |h| {
            if hits.len() < 2000 {
                hits.push(serde_json::json!({
                    "path": h.path.display().to_string(),
                    "rel": h.rel.display().to_string(),
                    "is_dir": h.is_dir,
                    "line": h.line.as_ref().map(|(n, t)| serde_json::json!({
                        "n": n,
                        "text": t.chars().take(400).collect::<String>(),
                    })),
                }));
            }
        });
        Ok(serde_json::json!({
            "root": root.display().to_string(),
            "needle": needle,
            "mode": if matches!(mode, cian_core::search::Mode::Content) { "content" } else { "name" },
            "truncated": matches!(outcome, cian_core::search::Outcome::Truncated),
            "hits": hits,
        }))
    }

    // Load a set of paths into a pane as if it were a listing.
    //
    // The terminal build calls it panelizing, and it is what makes a
    // search result useful rather than merely informative: the matches
    // become rows to mark and operate on with the keys already known.
    pub(super) fn on_panelize(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let paths: Vec<std::path::PathBuf> = paths_of(req);
        if paths.is_empty() {
            anyhow::bail!("読み込むものがありません");
        }
        let label = req.params["label"].as_str().unwrap_or("結果").to_string();
        let pane = self.pane_mut(&which)?;
        let root = pane.cwd.clone();
        let entries: Vec<cian_core::Entry> = paths
            .iter()
            .map(|p| {
                let rel = p.strip_prefix(&root).unwrap_or(p);
                cian_core::Entry::flat(rel, p.clone(), p.is_dir())
            })
            .collect();
        pane.enter_flat(label, entries);
        self.view(&which)
    }

    // ---- Left against right ----
    //
    // One method for both, because `=` is one key. What is under the
    // two cursors decides: two files are compared line by line, two
    // directories recursively. Asking the window to work out which
    // would put the decision where the files are not.
    pub(super) fn on_compare(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        // **前の比較の複製は、次を始める前に捨てる。** ウィンドウが閉じ損ねても
        // 溜まり続けないようにする。サーバから落としたものが一時領域に
        // 残るのは、大きさの話ではなく中身の話だ。`=` はここから始まり、
        // すぐ後ろの `twofiles` は**いま落としたものを使い回す**ので、
        // 同じものを二度落とすことにはならない。
        self.drop_fetched();
        let ok = req.params["ok"].as_bool().unwrap_or(false);
        let (lp0, ln, ld) = self.selected("left")?;
        let (rp0, rn, rd) = self.selected("right")?;
        if ld != rd {
            anyhow::bail!("{ln} と {rn} は種類が違います");
        }
        // ディレクトリ同士はそのまま（サーバのものは `here_or_fetched`
        // が断る。階層を SFTP で辿るのは桁が違う）。**上限は両方に
        // 掛ける。** `=` は差分を取った後で並べる画面へ進むので、
        // 一覧のときだけ落とせても、そのあと必ず断られる。
        let (lp, rp) = if ld {
            self.both_sides_are_here("比べられません")?;
            (lp0, rp0)
        } else {
            let cap = Some(cian_core::grepedit::MAX_BYTES);
            let l = match self.here_or_fetched("left", ok, cap)? {
                Ok(p) => p,
                Err(len) => return Ok(big(&ln, len)),
            };
            let r = match self.here_or_fetched("right", ok, cap)? {
                Ok(p) => p,
                Err(len) => return Ok(big(&rn, len)),
            };
            (l, r)
        };
        let stop = std::sync::atomic::AtomicBool::new(false);
        if ld {
            let d = cian_core::dirdiff::compare(&lp, &rp, &stop, &mut |_| {});
            let rows: Vec<_> = d.entries.iter().take(5000).map(|e| serde_json::json!({
                "rel": e.rel.display().to_string(),
                "is_dir": e.is_dir,
                "status": match e.status {
                    cian_core::dirdiff::Status::OnlyLeft => "left",
                    cian_core::dirdiff::Status::OnlyRight => "right",
                    cian_core::dirdiff::Status::Differ => "differ",
                },
            })).collect();
            return Ok(serde_json::json!({
                "kind": "dirs",
                "left": lp.display().to_string(),
                "right": rp.display().to_string(),
                "truncated": d.truncated,
                "rows": rows,
            }));
        }
        // With an encoding named, both sides are decoded that way
        // before being compared — cian-tui's `e` on this screen. Two
        // Shift_JIS files read as UTF-8 differ on every line that
        // holds a Japanese character, which is a comparison that says
        // nothing about the files.
        let d = match req.params["enc"].as_str() {
            Some("utf8") => cian_core::diff::diff_files_with_encoding(
                &lp, &rp, cian_core::viewer::TextEncoding::Utf8)?,
            Some("sjis") => cian_core::diff::diff_files_with_encoding(
                &lp, &rp, cian_core::viewer::TextEncoding::ShiftJis)?,
            Some("utf16le") => cian_core::diff::diff_files_with_encoding(
                &lp, &rp, cian_core::viewer::TextEncoding::Utf16Le)?,
            Some("utf16be") => cian_core::diff::diff_files_with_encoding(
                &lp, &rp, cian_core::viewer::TextEncoding::Utf16Be)?,
            _ => cian_core::diff::diff_files(&lp, &rp)?,
        };
        // Folded to three lines of context. The whole file is right
        // for a file being read and wrong for a difference being
        // looked at: the point is what changed, and pages of identical
        // lines between two changes hide it.
        // …but not always: cian-tui's `f` unfolds them, for the times
        // the question is "what is around this change" rather than
        // "what changed". The window could only ever see the folded
        // view, so that key had nothing to toggle.
        let folded = if req.params["folded"].as_bool().unwrap_or(true) {
            cian_core::diff::fold(&d.rows, 3)
        } else {
            d.rows.clone()
        };
        let rows: Vec<_> = folded.iter().take(20_000).map(|r| match r {
            cian_core::diff::Row::Same { left, right } => serde_json::json!({
                "kind": "same", "ln": left.no, "rn": right.no,
                "left": left.text, "right": right.text,
            }),
            cian_core::diff::Row::Changed { left, right } => serde_json::json!({
                "kind": "changed", "ln": left.no, "rn": right.no,
                "left": left.text, "right": right.text,
            }),
            cian_core::diff::Row::Removed { left } => serde_json::json!({
                "kind": "removed", "ln": left.no, "left": left.text,
            }),
            cian_core::diff::Row::Added { right } => serde_json::json!({
                "kind": "added", "rn": right.no, "right": right.text,
            }),
            cian_core::diff::Row::Skipped { lines } => serde_json::json!({
                "kind": "skipped", "lines": lines,
            }),
        }).collect();
        Ok(serde_json::json!({
            "kind": "files",
            "left": ln, "right": rn,
            // The paths as well as the names: `>` and `<` copy one
            // side over the other and need somewhere to copy to.
            "left_path": lp.display().to_string(),
            "right_path": rp.display().to_string(),
            "added": d.added, "removed": d.removed, "changed": d.changed,
            "truncated": d.truncated,
            "summary": cian_core::diff::summary(&d),
            "rows": rows,
        }))
    }

    // Read a file by path rather than by cursor.
    //
    // For a member extracted from an archive: the listing is inside
    // the archive, so the row's path names nothing on this disk and
    // the ordinary read cannot find it.
    // Which lines of what is on screen differ from what is on disk.
    //
    // **Neither build had this.** The editor knew it was dirty — one
    // bit, for the whole file — and a person who has been typing for
    // ten minutes wants to know *where*. Every other editor draws it
    // in the gutter and it is the cheapest orientation there is.
    //
    // Asked of the engine rather than worked out in the window,
    // because `cian_core::diff` is where lines are compared and a
    // second comparison written in JavaScript would disagree with the
    // first one eventually — the diff panel, the F7 hop and this would
    // then be three opinions about the same two files.
    pub(super) fn on_diskdiff(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let path = std::path::PathBuf::from(arg(req, "path"));
        let now: Vec<String> = req.params["lines"]
            .as_array()
            .map(|a| {
                a.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect()
            })
            .unwrap_or_default();
        // A file that is not there yet — a new buffer, or one deleted
        // under us — is every line new rather than an error. The
        // gutter is orientation, and refusing to draw it is worse
        // than drawing "all of this is unsaved".
        let disk = match cian_core::grepedit::read_text(&path) {
            Ok(text) => text.lines,
            Err(_) => Vec::new(),
        };
        let (_, mine) = cian_core::diff::marks(&disk, &now);
        Ok(serde_json::json!({
            "marks": mine
                .iter()
                .map(|m| match m {
                    cian_core::diff::Mark::Same => "same",
                    cian_core::diff::Mark::Changed => "changed",
                    cian_core::diff::Mark::Only => "new",
                })
                .collect::<Vec<_>>(),
        }))
    }
}
